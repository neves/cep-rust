#!/usr/bin/env bun
/** Benchmark `cep` (exists & lookup) against Rust `noop` and append history to JSONL. */
import { appendFileSync, existsSync, mkdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";

const SCRIPT_DIR = dirname(resolve(import.meta.path));
const RUST_DIR = resolve(SCRIPT_DIR, "..");
const NOOP_SRC = join(RUST_DIR, "examples", "noop.rs");
const NOOP_BIN = join(RUST_DIR, "target", "release", "noop");
const CEP_BIN = join(RUST_DIR, "target", "release", "cep");
const HISTORY_PATH = join(RUST_DIR, "bench_history.jsonl");
const DEFAULT_CEPS = ["01001001", "50100000", "86130386"];

interface Metrics {
  median_ms: number;
  p95_ms: number;
  min_ms: number;
  max_ms: number;
  rss_median_kib: number;
  rss_max_kib: number;
}

interface BenchRecord {
  timestamp: string;
  git: string;
  version: string;
  runs: number;
  warmups: number;
  size_bytes: { noop: number; cep: number; delta_vs_noop: number };
  noop: Metrics;
  exists: Metrics;
  lookup: Metrics;
  delta_vs_noop: {
    exists_median_ms: number;
    lookup_median_ms: number;
    exists_rss_kib: number;
    lookup_rss_kib: number;
  };
}

function round(n: number, decimals: number): number {
  const f = 10 ** decimals;
  return Math.round(n * f) / f;
}

function median(values: number[]): number {
  const s = [...values].sort((a, b) => a - b);
  const mid = Math.floor(s.length / 2);
  return s.length % 2 === 0 ? (s[mid - 1]! + s[mid]!) / 2 : s[mid]!;
}

function ensureNoop(): void {
  if (existsSync(NOOP_BIN)) return;
  mkdirSync(dirname(NOOP_BIN), { recursive: true });
  const proc = Bun.spawnSync(
    [
      "rustc",
      "-C", "opt-level=z",
      "-C", "lto=yes",
      "-C", "codegen-units=1",
      "-C", "strip=symbols",
      "-C", "panic=abort",
      NOOP_SRC,
      "-o", NOOP_BIN,
    ],
    { stdout: "inherit", stderr: "inherit" },
  );
  if (proc.exitCode !== 0) {
    throw new Error(`Failed to compile noop (exit ${proc.exitCode})`);
  }
}

function gitRevision(): string {
  const env = {
    ...process.env,
    GIT_CONFIG_GLOBAL: process.env.GIT_CONFIG_GLOBAL ?? "/dev/null",
    GIT_CONFIG_NOSYSTEM: process.env.GIT_CONFIG_NOSYSTEM ?? "1",
  };
  try {
    const shaProc = Bun.spawnSync(["git", "rev-parse", "--short", "HEAD"], {
      cwd: RUST_DIR,
      env,
      stdout: "pipe",
      stderr: "ignore",
    });
    if (shaProc.exitCode !== 0) return "unknown";
    const sha = shaProc.stdout.toString().trim();
    const dirtyProc = Bun.spawnSync(["git", "status", "--porcelain"], {
      cwd: RUST_DIR,
      env,
      stdout: "pipe",
      stderr: "ignore",
    });
    return dirtyProc.stdout.toString().trim() ? `${sha}-dirty` : sha;
  } catch {
    return "unknown";
  }
}

function cepVersion(): string {
  const proc = Bun.spawnSync([CEP_BIN, "--version"], { stdout: "pipe", stderr: "ignore" });
  if (proc.exitCode !== 0) throw new Error("Failed to read cep --version");
  return proc.stdout.toString().trim();
}

function measureRssKib(cmd: string[]): number {
  const mac = process.platform === "darwin";
  const flags = mac ? ["-l"] : ["-f", "%M maximum resident set size"];
  const proc = Bun.spawnSync(["/usr/bin/time", ...flags, ...cmd], {
    stdout: "ignore",
    stderr: "pipe",
  });
  if (proc.exitCode !== 0) {
    throw new Error(`Non-zero exit measuring RSS for ${cmd.join(" ")}`);
  }
  const stderr = proc.stderr.toString();
  const match = stderr.match(/(\d+)\s+maximum resident set size/);
  if (!match) throw new Error("Cannot parse RSS from /usr/bin/time");
  return Number(match[1]) / (mac ? 1024 : 1);
}

function measure(
  path: string,
  prefix: string[],
  ceps: string[],
  warmups: number,
  runs: number,
  passCep: boolean,
): Metrics {
  const cmdFor = (i: number) => (passCep ? [path, ...prefix, ceps[i % ceps.length]!] : [path]);

  for (let i = 0; i < warmups; i++) {
    Bun.spawnSync(cmdFor(i), { stdout: "ignore", stderr: "ignore" });
  }

  const times: number[] = [];
  for (let i = 0; i < runs; i++) {
    const cmd = cmdFor(i);
    const t0 = Bun.nanoseconds();
    const proc = Bun.spawnSync(cmd, { stdout: "ignore", stderr: "ignore" });
    const t1 = Bun.nanoseconds();
    if (proc.exitCode !== 0) {
      throw new Error(`Non-zero exit for ${cmd.join(" ")}`);
    }
    times.push((t1 - t0) / 1e6);
  }

  const rssRuns = Math.min(runs, 10);
  const rssKib: number[] = [];
  for (let i = 0; i < rssRuns; i++) {
    rssKib.push(measureRssKib(cmdFor(i)));
  }

  const sorted = [...times].sort((a, b) => a - b);
  const p95 = sorted[Math.floor(0.95 * (sorted.length - 1))]!;
  return {
    median_ms: round(median(times), 3),
    p95_ms: round(p95, 3),
    min_ms: round(Math.min(...times), 3),
    max_ms: round(Math.max(...times), 3),
    rss_median_kib: round(median(rssKib), 1),
    rss_max_kib: round(Math.max(...rssKib), 1),
  };
}

function loadLastEntry(path: string): BenchRecord | null {
  if (!existsSync(path)) return null;
  const lines = readFileSync(path, "utf8")
    .split("\n")
    .map((l) => l.trim())
    .filter(Boolean);
  return lines.length > 0 ? (JSON.parse(lines[lines.length - 1]!) as BenchRecord) : null;
}

function fmtDelta(cur: number, prev: number, unit: string, decimals = 2): string {
  const d = cur - prev;
  const sign = d > 0 ? "+" : "";
  return `${sign}${d.toFixed(decimals)} ${unit}`;
}

function localIsoTimestamp(): string {
  const d = new Date();
  const offMin = -d.getTimezoneOffset();
  const sign = offMin >= 0 ? "+" : "-";
  const abs = Math.abs(offMin);
  const pad = (n: number) => String(n).padStart(2, "0");
  return (
    `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}` +
    `T${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}` +
    `${sign}${pad(Math.floor(abs / 60))}:${pad(abs % 60)}`
  );
}

function parseArgs(argv: string[]) {
  let build = false;
  let warmups = 4;
  let runs = 44;
  let history = HISTORY_PATH;
  let noRecord = false;

  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === "--build") build = true;
    else if (a === "--no-record") noRecord = true;
    else if (a === "--warmups") warmups = Number(argv[++i]);
    else if (a === "--runs") runs = Number(argv[++i]);
    else if (a === "--history") history = argv[++i]!;
  }
  return { build, warmups, runs, history, noRecord };
}

function main(): void {
  const args = parseArgs(process.argv.slice(2));

  if (args.build) {
    const proc = Bun.spawnSync(["cargo", "build", "--release"], {
      cwd: RUST_DIR,
      stdout: "inherit",
      stderr: "inherit",
    });
    if (proc.exitCode !== 0) process.exit(proc.exitCode ?? 1);
  }

  ensureNoop();
  if (!existsSync(CEP_BIN)) {
    throw new Error(`Binary not found: ${CEP_BIN} (run with --build)`);
  }

  const noopSize = statSync(NOOP_BIN).size;
  const cepSize = statSync(CEP_BIN).size;

  const noopM = measure(NOOP_BIN, [], DEFAULT_CEPS, args.warmups, args.runs, false);
  const existsM = measure(CEP_BIN, ["--exists"], DEFAULT_CEPS, args.warmups, args.runs, true);
  const lookupM = measure(CEP_BIN, [], DEFAULT_CEPS, args.warmups, args.runs, true);

  const record: BenchRecord = {
    timestamp: localIsoTimestamp(),
    git: gitRevision(),
    version: cepVersion(),
    runs: args.runs,
    warmups: args.warmups,
    size_bytes: {
      noop: noopSize,
      cep: cepSize,
      delta_vs_noop: cepSize - noopSize,
    },
    noop: noopM,
    exists: existsM,
    lookup: lookupM,
    delta_vs_noop: {
      exists_median_ms: round(existsM.median_ms - noopM.median_ms, 3),
      lookup_median_ms: round(lookupM.median_ms - noopM.median_ms, 3),
      exists_rss_kib: round(existsM.rss_median_kib - noopM.rss_median_kib, 1),
      lookup_rss_kib: round(lookupM.rss_median_kib - noopM.rss_median_kib, 1),
    },
  };

  const prev = loadLastEntry(args.history);
  const signed = (n: number, dec: number) => `${n >= 0 ? "+" : ""}${n.toFixed(dec)}`;

  console.log(`=== Benchmark ${record.version} (${record.git}) — ${record.runs} runs ===`);
  console.log(
    `${"Mode".padEnd(14)} ${"Size (B)".padStart(12)} ${"Median".padStart(10)} ${"p95".padStart(10)} ${"RSS".padStart(10)} ${"Δ vs noop".padStart(22)}`,
  );
  console.log(
    `${"noop".padEnd(14)} ${noopSize.toLocaleString("en-US").padStart(12)} ${(noopM.median_ms.toFixed(2) + " ms").padStart(10)} ${(noopM.p95_ms.toFixed(2) + " ms").padStart(10)} ${(noopM.rss_median_kib.toFixed(0) + " KiB").padStart(10)} ${"-".padStart(22)}`,
  );
  console.log(
    `${"cep --exists".padEnd(14)} ${cepSize.toLocaleString("en-US").padStart(12)} ${(existsM.median_ms.toFixed(2) + " ms").padStart(10)} ${(existsM.p95_ms.toFixed(2) + " ms").padStart(10)} ${(existsM.rss_median_kib.toFixed(0) + " KiB").padStart(10)} ${`${signed(record.delta_vs_noop.exists_median_ms, 2)} ms / ${signed(record.delta_vs_noop.exists_rss_kib, 0)} KiB`.padStart(22)}`,
  );
  console.log(
    `${"cep (lookup)".padEnd(14)} ${cepSize.toLocaleString("en-US").padStart(12)} ${(lookupM.median_ms.toFixed(2) + " ms").padStart(10)} ${(lookupM.p95_ms.toFixed(2) + " ms").padStart(10)} ${(lookupM.rss_median_kib.toFixed(0) + " KiB").padStart(10)} ${`${signed(record.delta_vs_noop.lookup_median_ms, 2)} ms / ${signed(record.delta_vs_noop.lookup_rss_kib, 0)} KiB`.padStart(22)}`,
  );

  if (prev) {
    console.log(`\nvs anterior (${prev.timestamp} | ${prev.git}):`);
    console.log(`  Tamanho cep:        ${fmtDelta(cepSize, prev.size_bytes.cep, "B", 0)}`);
    console.log(
      `  Δ exists vs noop:   ${fmtDelta(record.delta_vs_noop.exists_median_ms, prev.delta_vs_noop.exists_median_ms, "ms")}`,
    );
    console.log(
      `  Δ lookup vs noop:   ${fmtDelta(record.delta_vs_noop.lookup_median_ms, prev.delta_vs_noop.lookup_median_ms, "ms")}`,
    );
    console.log(
      `  Δ RSS exists:       ${fmtDelta(record.delta_vs_noop.exists_rss_kib, prev.delta_vs_noop.exists_rss_kib, "KiB", 0)}`,
    );
    console.log(
      `  Δ RSS lookup:       ${fmtDelta(record.delta_vs_noop.lookup_rss_kib, prev.delta_vs_noop.lookup_rss_kib, "KiB", 0)}`,
    );
  }

  if (!args.noRecord) {
    appendFileSync(args.history, JSON.stringify(record) + "\n", "utf8");
    console.log(`\nRegistrado em: ${args.history}`);
  }
}

main();
