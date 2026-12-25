#!/usr/bin/env bun
/** Benchmark `cep --serve` throughput and latency (keep-alive + concurrency). */
import http from "node:http";
import { dirname, join, resolve } from "node:path";

const SCRIPT_DIR = dirname(resolve(import.meta.path));
const RUST_DIR = resolve(SCRIPT_DIR, "..");
const CEP_BIN = join(RUST_DIR, "target", "release", "cep");
const PATHS = ["/cep/01001001", "/cep/50100001", "/cep/86130387", "/exists/01001001"];

function median(values: number[]): number {
  const s = [...values].sort((a, b) => a - b);
  const mid = Math.floor(s.length / 2);
  return s.length % 2 === 0 ? (s[mid - 1]! + s[mid]!) / 2 : s[mid]!;
}

function parseArgs(argv: string[]) {
  let port = 18089;
  let workers = 4;
  let requests = 1000;
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === "--port") port = Number(argv[++i]);
    else if (a === "--workers") workers = Number(argv[++i]);
    else if (a === "--requests") requests = Number(argv[++i]);
  }
  return { port, workers, requests };
}

function doRequest(port: number, path: string, agent?: http.Agent): Promise<number> {
  return new Promise((resolvePromise, reject) => {
    const t0 = Bun.nanoseconds();
    const req = http.request(
      {
        host: "127.0.0.1",
        port,
        path,
        method: "GET",
        agent,
        headers: agent ? { Connection: "keep-alive" } : undefined,
        timeout: 5000,
      },
      (res) => {
        res.resume();
        res.on("end", () => {
          const t1 = Bun.nanoseconds();
          if (res.statusCode !== 200) {
            reject(new Error(`Unexpected status ${res.statusCode} for ${path}`));
            return;
          }
          resolvePromise((t1 - t0) / 1e6);
        });
      },
    );
    req.on("error", reject);
    req.on("timeout", () => req.destroy(new Error(`Timeout for ${path}`)));
    req.end();
  });
}

async function runWorker(port: number, count: number): Promise<number[]> {
  const agent = new http.Agent({ keepAlive: true, maxSockets: 1 });
  const latencies: number[] = [];
  try {
    for (let i = 0; i < count; i++) {
      const path = PATHS[i % PATHS.length]!;
      latencies.push(await doRequest(port, path, agent));
    }
  } finally {
    agent.destroy();
  }
  return latencies;
}

async function waitForServer(port: number): Promise<void> {
  for (let i = 0; i < 50; i++) {
    try {
      await doRequest(port, "/health");
      return;
    } catch {
      await Bun.sleep(50);
    }
  }
  throw new Error("Server did not start in time");
}

async function main(): Promise<void> {
  const args = parseArgs(process.argv.slice(2));

  const proc = Bun.spawn(
    [
      CEP_BIN,
      "--serve",
      "--host", "127.0.0.1",
      "--port", String(args.port),
      "--workers", String(args.workers),
    ],
    { stdout: "ignore", stderr: "ignore" },
  );

  try {
    await waitForServer(args.port);

    const perWorker = Math.max(1, Math.floor(args.requests / args.workers));
    const total = perWorker * args.workers;
    const t0 = Bun.nanoseconds();
    const results = await Promise.all(
      Array.from({ length: args.workers }, () => runWorker(args.port, perWorker)),
    );
    const elapsed = (Bun.nanoseconds() - t0) / 1e9;
    const allLat = results.flat().sort((a, b) => a - b);
    const rps = total / elapsed;
    const p50 = median(allLat);
    const p95 = allLat[Math.floor(0.95 * (allLat.length - 1))]!;
    const p99 = allLat[Math.floor(0.99 * (allLat.length - 1))]!;

    console.log(`cep --serve (${args.workers} workers, ${total} reqs, keep-alive):`);
    console.log(`  Throughput: ${Math.round(rps).toLocaleString("en-US")} req/s (${elapsed.toFixed(3)}s)`);
    console.log(`  Latência:   p50=${p50.toFixed(3)} ms | p95=${p95.toFixed(3)} ms | p99=${p99.toFixed(3)} ms`);
  } finally {
    proc.kill();
    await proc.exited;
  }
}

main();
