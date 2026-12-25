#!/usr/bin/env bun
/** Generate a self-contained offline HTML report from bench_history.jsonl. */
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";

const SCRIPT_DIR = dirname(resolve(import.meta.path));
const RUST_DIR = resolve(SCRIPT_DIR, "..");
const DEFAULT_HISTORY = join(RUST_DIR, "bench_history.jsonl");
const DEFAULT_OUT = join(RUST_DIR, "target", "bench_report.html");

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

function parseArgs(argv: string[]) {
  let history = DEFAULT_HISTORY;
  let out = DEFAULT_OUT;
  let open = false;
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === "--history") history = resolve(argv[++i]!);
    else if (a === "--out") out = resolve(argv[++i]!);
    else if (a === "--open") open = true;
  }
  return { history, out, open };
}

function loadRecords(path: string): BenchRecord[] {
  if (!existsSync(path)) {
    throw new Error(`History file not found: ${path}`);
  }
  return readFileSync(path, "utf8")
    .split("\n")
    .map((l) => l.trim())
    .filter(Boolean)
    .map((l) => JSON.parse(l) as BenchRecord);
}

function escapeHtml(s: string): string {
  return s
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

function buildHtml(records: BenchRecord[]): string {
  const payload = JSON.stringify(records).replaceAll("</", "<\\/");
  const latest = records[records.length - 1]!;
  const first = records[0]!;
  const sizeDelta = latest.size_bytes.cep - first.size_bytes.cep;
  const sizeDeltaStr = `${sizeDelta >= 0 ? "+" : ""}${sizeDelta.toLocaleString("en-US")} B`;

  return `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width,initial-scale=1">
  <title>cep-rust Benchmark History</title>
  <style>
    :root {
      color-scheme: light dark;
      --bg: #f6f7f9;
      --card: #ffffff;
      --text: #16181d;
      --muted: #667085;
      --border: #e4e7ec;
      --grid: #eaecf0;
    }
    @media (prefers-color-scheme: dark) {
      :root {
        --bg: #0e1116;
        --card: #161b22;
        --text: #e6edf3;
        --muted: #8b949e;
        --border: #30363d;
        --grid: #21262d;
      }
    }
    * { box-sizing: border-box; }
    body {
      margin: 0;
      padding: 2rem;
      font-family: system-ui, -apple-system, sans-serif;
      background: var(--bg);
      color: var(--text);
    }
    .wrap { max-width: 1120px; margin: 0 auto; }
    header { margin-bottom: 1.5rem; }
    h1 { margin: 0 0 0.25rem; font-size: 1.5rem; }
    .sub { color: var(--muted); font-size: 0.9rem; }
    .kpis {
      display: grid;
      grid-template-columns: repeat(auto-fit, minmax(180px, 1fr));
      gap: 0.75rem;
      margin-bottom: 1.5rem;
    }
    .kpi, .card {
      background: var(--card);
      border: 1px solid var(--border);
      border-radius: 10px;
      padding: 1rem 1.2rem;
    }
    .kpi .label { font-size: 0.78rem; color: var(--muted); margin-bottom: 0.3rem; }
    .kpi .value { font-size: 1.25rem; font-weight: 600; font-variant-numeric: tabular-nums; }
    .kpi .note { font-size: 0.75rem; color: var(--muted); margin-top: 0.2rem; }
    .grid {
      display: grid;
      grid-template-columns: repeat(auto-fit, minmax(460px, 1fr));
      gap: 1rem;
      margin-bottom: 1.5rem;
    }
    .card h2 { margin: 0 0 0.5rem; font-size: 1rem; }
    .legend { display: flex; flex-wrap: wrap; gap: 0.9rem; font-size: 0.8rem; color: var(--muted); margin-bottom: 0.5rem; }
    .legend span { display: inline-flex; align-items: center; gap: 0.35rem; }
    .swatch { width: 10px; height: 10px; border-radius: 2px; display: inline-block; }
    svg { width: 100%; height: auto; display: block; overflow: visible; }
    table { width: 100%; border-collapse: collapse; font-size: 0.82rem; font-variant-numeric: tabular-nums; }
    th, td { text-align: right; padding: 0.45rem 0.6rem; border-bottom: 1px solid var(--border); }
    th:first-child, td:first-child, th:nth-child(2), td:nth-child(2) { text-align: left; }
    th { color: var(--muted); font-weight: 600; }
    .table-wrap { overflow-x: auto; }
    .tip {
      position: fixed;
      pointer-events: none;
      background: var(--text);
      color: var(--bg);
      padding: 0.4rem 0.6rem;
      border-radius: 6px;
      font-size: 0.75rem;
      line-height: 1.35;
      opacity: 0;
      transition: opacity 0.1s;
      white-space: pre;
      z-index: 10;
    }
  </style>
</head>
<body>
  <div class="wrap">
    <header>
      <h1>cep-rust Benchmark History</h1>
      <div class="sub">${records.length} runs · ${escapeHtml(first.timestamp)} → ${escapeHtml(latest.timestamp)} · latest: ${escapeHtml(latest.version)} (${escapeHtml(latest.git)})</div>
    </header>

    <section class="kpis">
      <div class="kpi">
        <div class="label">Latest cep Binary</div>
        <div class="value">${(latest.size_bytes.cep / 1024 / 1024).toFixed(2)} MiB</div>
        <div class="note">${sizeDeltaStr} vs first run</div>
      </div>
      <div class="kpi">
        <div class="label">Δ exists vs noop</div>
        <div class="value">${latest.delta_vs_noop.exists_median_ms >= 0 ? "+" : ""}${latest.delta_vs_noop.exists_median_ms.toFixed(3)} ms</div>
        <div class="note">raw median: ${latest.exists.median_ms.toFixed(3)} ms</div>
      </div>
      <div class="kpi">
        <div class="label">Δ lookup vs noop</div>
        <div class="value">${latest.delta_vs_noop.lookup_median_ms >= 0 ? "+" : ""}${latest.delta_vs_noop.lookup_median_ms.toFixed(3)} ms</div>
        <div class="note">raw median: ${latest.lookup.median_ms.toFixed(3)} ms</div>
      </div>
      <div class="kpi">
        <div class="label">Median RSS (lookup / exists)</div>
        <div class="value">${latest.lookup.rss_median_kib.toFixed(0)} / ${latest.exists.rss_median_kib.toFixed(0)} KiB</div>
        <div class="note">noop: ${latest.noop.rss_median_kib.toFixed(0)} KiB</div>
      </div>
    </section>

    <section class="grid">
      <div class="card"><h2>Median Latency (ms)</h2><div id="chart-latency"></div></div>
      <div class="card"><h2>Delta vs noop (ms)</h2><div id="chart-delta"></div></div>
      <div class="card"><h2>Binary Size (MiB)</h2><div id="chart-size"></div></div>
      <div class="card"><h2>Median RSS (KiB)</h2><div id="chart-rss"></div></div>
    </section>

    <section class="card table-wrap">
      <h2>All Runs</h2>
      <table id="runs-table">
        <thead>
          <tr>
            <th>Timestamp</th><th>Git</th><th>Size (B)</th>
            <th>noop (ms)</th><th>exists (ms)</th><th>lookup (ms)</th>
            <th>Δ exists (ms)</th><th>Δ lookup (ms)</th>
            <th>RSS exists (KiB)</th><th>RSS lookup (KiB)</th>
          </tr>
        </thead>
        <tbody></tbody>
      </table>
    </section>
  </div>
  <div id="tip" class="tip"></div>

  <script>
    const RECORDS = ${payload};
    const tip = document.getElementById("tip");
    const NS = "http://www.w3.org/2000/svg";

    function el(tag, attrs = {}) {
      const node = document.createElementNS(NS, tag);
      for (const [k, v] of Object.entries(attrs)) node.setAttribute(k, String(v));
      return node;
    }

    function renderLineChart(containerId, series, unit, decimals = 2) {
      const host = document.getElementById(containerId);
      const legend = document.createElement("div");
      legend.className = "legend";
      for (const s of series) {
        const item = document.createElement("span");
        const sw = document.createElement("i");
        sw.className = "swatch";
        sw.style.background = s.color;
        item.appendChild(sw);
        item.appendChild(document.createTextNode(s.name));
        legend.appendChild(item);
      }
      host.appendChild(legend);

      const W = 520, H = 220, pad = { l: 52, r: 16, t: 12, b: 28 };
      const allVals = series.flatMap((s) => s.values);
      let minV = Math.min(...allVals), maxV = Math.max(...allVals);
      if (minV === maxV) { minV -= 1; maxV += 1; }
      const margin = (maxV - minV) * 0.1;
      minV -= margin;
      maxV += margin;

      const xFor = (i) =>
        RECORDS.length === 1
          ? (pad.l + (W - pad.r)) / 2
          : pad.l + (i / (RECORDS.length - 1)) * (W - pad.l - pad.r);
      const yFor = (v) => pad.t + ((maxV - v) / (maxV - minV)) * (H - pad.t - pad.b);

      const svg = el("svg", { viewBox: \`0 0 \${W} \${H}\` });

      for (let t = 0; t <= 4; t++) {
        const v = minV + ((maxV - minV) * t) / 4;
        const y = yFor(v);
        svg.appendChild(el("line", { x1: pad.l, x2: W - pad.r, y1: y, y2: y, stroke: "var(--grid)", "stroke-width": 1 }));
        const lbl = el("text", { x: pad.l - 8, y: y + 4, "text-anchor": "end", fill: "var(--muted)", "font-size": 10 });
        lbl.textContent = v.toFixed(decimals);
        svg.appendChild(lbl);
      }

      const xTicks = RECORDS.length <= 8 ? RECORDS.map((_, i) => i) : [0, Math.floor((RECORDS.length - 1) / 2), RECORDS.length - 1];
      for (const i of xTicks) {
        const lbl = el("text", { x: xFor(i), y: H - 8, "text-anchor": "middle", fill: "var(--muted)", "font-size": 10 });
        lbl.textContent = RECORDS[i].timestamp.slice(11, 16);
        svg.appendChild(lbl);
      }

      for (const s of series) {
        const d = s.values.map((v, i) => \`\${i === 0 ? "M" : "L"}\${xFor(i).toFixed(1)},\${yFor(v).toFixed(1)}\`).join(" ");
        svg.appendChild(el("path", { d, fill: "none", stroke: s.color, "stroke-width": 2, "stroke-linejoin": "round" }));
        s.values.forEach((v, i) => {
          const r = RECORDS[i];
          const dot = el("circle", { cx: xFor(i), cy: yFor(v), r: 3.5, fill: s.color, style: "cursor:pointer" });
          dot.addEventListener("mouseenter", () => {
            tip.textContent = \`\${s.name}: \${v.toFixed(decimals)} \${unit}\\n\${r.timestamp}\\ngit: \${r.git}\`;
            tip.style.opacity = "1";
          });
          dot.addEventListener("mousemove", (e) => {
            tip.style.left = \`\${e.clientX + 12}px\`;
            tip.style.top = \`\${e.clientY - 12}px\`;
          });
          dot.addEventListener("mouseleave", () => { tip.style.opacity = "0"; });
          svg.appendChild(dot);
        });
      }

      host.appendChild(svg);
    }

    renderLineChart("chart-latency", [
      { name: "cep (lookup)", color: "#2563eb", values: RECORDS.map((r) => r.lookup.median_ms) },
      { name: "cep --exists", color: "#16a34a", values: RECORDS.map((r) => r.exists.median_ms) },
      { name: "noop", color: "#94a3b8", values: RECORDS.map((r) => r.noop.median_ms) },
    ], "ms", 3);

    renderLineChart("chart-delta", [
      { name: "Δ lookup", color: "#2563eb", values: RECORDS.map((r) => r.delta_vs_noop.lookup_median_ms) },
      { name: "Δ exists", color: "#16a34a", values: RECORDS.map((r) => r.delta_vs_noop.exists_median_ms) },
    ], "ms", 3);

    renderLineChart("chart-size", [
      { name: "cep binary", color: "#7c3aed", values: RECORDS.map((r) => r.size_bytes.cep / 1024 / 1024) },
    ], "MiB", 3);

    renderLineChart("chart-rss", [
      { name: "lookup", color: "#2563eb", values: RECORDS.map((r) => r.lookup.rss_median_kib) },
      { name: "exists", color: "#16a34a", values: RECORDS.map((r) => r.exists.rss_median_kib) },
      { name: "noop", color: "#94a3b8", values: RECORDS.map((r) => r.noop.rss_median_kib) },
    ], "KiB", 0);

    const tbody = document.querySelector("#runs-table tbody");
    for (const r of [...RECORDS].reverse()) {
      const tr = document.createElement("tr");
      const cells = [
        r.timestamp,
        r.git,
        r.size_bytes.cep.toLocaleString("en-US"),
        r.noop.median_ms.toFixed(3),
        r.exists.median_ms.toFixed(3),
        r.lookup.median_ms.toFixed(3),
        (r.delta_vs_noop.exists_median_ms >= 0 ? "+" : "") + r.delta_vs_noop.exists_median_ms.toFixed(3),
        (r.delta_vs_noop.lookup_median_ms >= 0 ? "+" : "") + r.delta_vs_noop.lookup_median_ms.toFixed(3),
        r.exists.rss_median_kib.toFixed(0),
        r.lookup.rss_median_kib.toFixed(0),
      ];
      for (const c of cells) {
        const td = document.createElement("td");
        td.textContent = c;
        tr.appendChild(td);
      }
      tbody.appendChild(tr);
    }
  </script>
</body>
</html>
`;
}

function main(): void {
  const args = parseArgs(process.argv.slice(2));
  const records = loadRecords(args.history);
  if (records.length === 0) {
    throw new Error(`No benchmark entries found in ${args.history}`);
  }
  mkdirSync(dirname(args.out), { recursive: true });
  writeFileSync(args.out, buildHtml(records), "utf8");
  console.log(`Report generated (${records.length} runs): ${args.out}`);
  if (args.open) {
    Bun.spawnSync(["open", args.out], { stdout: "ignore", stderr: "ignore" });
  }
}

main();
