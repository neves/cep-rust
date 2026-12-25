#!/usr/bin/env bun
/** Build a 3-level POPCNT-ranked exact bitmap (blk=8/512) of existing CEPs. */
import { parseArgs } from "util";

const { values } = parseArgs({
  args: Bun.argv.slice(2),
  options: { check: { type: "boolean" } },
});
const dataDir = `${import.meta.dir}/../data`;

const CHECKPOINT_WORDS = 16; // 1 u32 rank checkpoint per 16 u64 words (1024 bits)
const L0_WORDS = Math.floor((100_000_000 + 8 * 64 * 64 - 1) / (8 * 64 * 64)); // 3052

function readVarint(buf: Uint8Array, p: number): [number, number] {
  let n = 0;
  let shift = 0;
  while (true) {
    if (p >= buf.length || shift > 49) throw new Error("Invalid row varint");
    const b = buf[p++]!;
    n += (b & 127) * 2 ** shift;
    if (b < 128) return [n, p];
    shift += 7;
  }
}

function popcount64(x: bigint): number {
  let count = 0;
  let v = x;
  while (v !== 0n) {
    v &= v - 1n;
    count++;
  }
  return count;
}

function buildCheckpoints(words: bigint[]): number[] {
  const cps: number[] = [];
  let acc = 0;
  for (let i = 0; i < words.length; i++) {
    if (i % CHECKPOINT_WORDS === 0) cps.push(acc);
    acc += popcount64(words[i]!);
  }
  return cps;
}

async function main(): Promise<void> {
  const ridxBuf = await Bun.file(`${dataDir}/rows.idx`).bytes();
  const ridx = new DataView(
    ridxBuf.buffer,
    ridxBuf.byteOffset,
    ridxBuf.byteLength,
  );
  const rblob = await Bun.file(`${dataDir}/rows.zst`).bytes();

  const l2Map = new Map<number, number>();
  let totalCeps = 0;

  const bucketCount = Math.floor(ridxBuf.byteLength / 4) - 1;
  for (let b = 0; b < bucketCount; b++) {
    const s = ridx.getUint32(b * 4, true);
    const e = ridx.getUint32((b + 1) * 4, true);
    if (s === e) continue;

    const raw = Bun.zstdDecompressSync(rblob.subarray(s, e));
    const [runs, start] = readVarint(raw, 0);
    let q = start;
    let num = b * 100_000;

    for (let r = 0; r < runs; r++) {
      [, q] = readVarint(raw, q);
      let cnt: number;
      [cnt, q] = readVarint(raw, q);
      for (let i = 0; i < cnt; i++) {
        let d: number;
        [d, q] = readVarint(raw, q);
        num += d;
        [, q] = readVarint(raw, q);
        [, q] = readVarint(raw, q);
        const g1 = num >>> 3;
        l2Map.set(g1, (l2Map.get(g1) ?? 0) | (1 << (num & 7)));
        totalCeps++;
      }
    }
  }

  const l1Map = new Map<number, bigint>();
  const sortedG1 = [...l2Map.keys()].sort((a, b) => a - b);
  for (const g1 of sortedG1) {
    const g0 = g1 >>> 6;
    const b1 = BigInt(g1 & 63);
    l1Map.set(g0, (l1Map.get(g0) ?? 0n) | (1n << b1));
  }

  const l0Words = new Array<bigint>(L0_WORDS).fill(0n);
  const l1Words: bigint[] = [];
  const l2Bytes: number[] = [];

  const sortedG0 = [...l1Map.keys()].sort((a, b) => a - b);
  for (const g0 of sortedG0) {
    const w0 = g0 >>> 6;
    const b0 = BigInt(g0 & 63);
    l0Words[w0] = l0Words[w0]! | (1n << b0);
    const l1Word = l1Map.get(g0)!;
    l1Words.push(l1Word);
    const baseG1 = g0 << 6;
    for (let b1 = 0; b1 < 64; b1++) {
      if ((l1Word >> BigInt(b1)) & 1n) {
        l2Bytes.push(l2Map.get(baseG1 + b1)!);
      }
    }
  }

  const r0 = buildCheckpoints(l0Words);
  const r1 = buildCheckpoints(l1Words);

  const totalBytes =
    5 * 4 +
    r0.length * 4 +
    r1.length * 4 +
    l0Words.length * 8 +
    l1Words.length * 8 +
    l2Bytes.length;
  const out = new ArrayBuffer(totalBytes);
  const view = new DataView(out);
  let off = 0;

  for (const n of [
    l0Words.length,
    l1Words.length,
    r0.length,
    r1.length,
    l2Bytes.length,
  ]) {
    view.setUint32(off, n, true);
    off += 4;
  }
  for (const n of r0) {
    view.setUint32(off, n, true);
    off += 4;
  }
  for (const n of r1) {
    view.setUint32(off, n, true);
    off += 4;
  }
  for (const w of l0Words) {
    view.setBigUint64(off, w, true);
    off += 8;
  }
  for (const w of l1Words) {
    view.setBigUint64(off, w, true);
    off += 8;
  }
  new Uint8Array(out, off).set(l2Bytes);

  const bitmap = Bun.file(`${dataDir}/bitmap.bin`);
  if (values.check) {
    if (!Bun.deepEquals(await bitmap.bytes(), new Uint8Array(out))) {
      throw new Error("bitmap.bin does not match the indexed CEPs");
    }
  } else {
    await Bun.write(bitmap, out);
  }

  console.log(`CEPs indexed: ${totalCeps.toLocaleString("en-US")}`);
  console.log(
    `bitmap.bin total: ${totalBytes.toLocaleString("en-US")} bytes (${(totalBytes / 1024 / 1024).toFixed(3)} MiB)`,
  );
}

await main();
