#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT_DIR="${COVERAGE_DIR:-$ROOT/target/coverage}"
mkdir -p "$OUT_DIR"
rm -f "$OUT_DIR"/*.profraw "$OUT_DIR"/coverage.profdata

# Locate LLVM 23 tools (Apple xcrun llvm-profdata expects an older profraw version).
if [[ -n "${LLVM_BIN:-}" ]]; then
  BIN_DIR="$LLVM_BIN"
elif [[ -x /opt/homebrew/opt/llvm/bin/llvm-profdata ]]; then
  BIN_DIR="/opt/homebrew/opt/llvm/bin"
elif [[ -x /opt/homebrew/Cellar/llvm/23.1.6/bin/llvm-profdata ]]; then
  BIN_DIR="/opt/homebrew/Cellar/llvm/23.1.6/bin"
else
  BIN_DIR="$(dirname "$(command -v llvm-profdata)")"
fi

PROFDATA="$BIN_DIR/llvm-profdata"
COV="$BIN_DIR/llvm-cov"

export RUSTFLAGS="${RUSTFLAGS:-} -C instrument-coverage"
export LLVM_PROFILE_FILE="$OUT_DIR/coverage-%p-%m.profraw"

echo "Usando LLVM em: $BIN_DIR"
"$PROFDATA" --version | head -n 1

cd "$ROOT"

# Collect only the exact executables produced for this run (no stale binaries).
BINS_FILE="$OUT_DIR/bins.txt"
cargo test --offline --tests --no-run --message-format=json \
  | bun -e '
const text = await new Response(Bun.stdin.stream()).text();
const seen = new Set();
for (const line of text.split("\n")) {
  if (!line.trim()) continue;
  try {
    const msg = JSON.parse(line);
    if (msg.reason === "compiler-artifact" && msg.executable && !seen.has(msg.executable)) {
      seen.add(msg.executable);
      console.log(msg.executable);
    }
  } catch {}
}
' > "$BINS_FILE"

cargo test --offline --tests

"$PROFDATA" merge -sparse "$OUT_DIR"/*.profraw -o "$OUT_DIR/coverage.profdata"

OBJECTS=()
while IFS= read -r bin; do
  [[ -n "$bin" && -x "$bin" ]] && OBJECTS+=("--object" "$bin")
done < "$BINS_FILE"
if [[ -x "$ROOT/target/debug/cep" ]]; then
  OBJECTS+=("--object" "$ROOT/target/debug/cep")
fi

IGNORE_REGEX='(/\.cargo/|/tmp/cargo-home/|rustc/|/tests/|build\.rs|examples/)'

"$COV" report \
  --instr-profile="$OUT_DIR/coverage.profdata" \
  --ignore-filename-regex="$IGNORE_REGEX" \
  "${OBJECTS[@]}"

"$COV" export --summary-only \
  --instr-profile="$OUT_DIR/coverage.profdata" \
  --ignore-filename-regex="$IGNORE_REGEX" \
  "${OBJECTS[@]}" \
  | bun -e '
const data = JSON.parse(await new Response(Bun.stdin.stream()).text()).data[0];
const minTotalLines = 98.0;
const errors = [];

const totalLines = data.totals.lines.percent;
if (totalLines < minTotalLines) {
  errors.push(`TOTAL lines ${totalLines.toFixed(2)}% < ${minTotalLines.toFixed(2)}%`);
}

for (const f of data.files) {
  if (f.filename.includes("crates/cep-core/")) {
    for (const metric of ["regions", "functions", "lines"]) {
      const m = f.summary[metric];
      const missed = m.count - m.covered;
      if (missed > 0) {
        errors.push(`${f.filename}: ${metric} ${m.percent.toFixed(2)}% (${missed} missed)`);
      }
    }
  }
}

if (errors.length > 0) {
  console.error("Cobertura abaixo do mínimo exigido:");
  for (const e of errors) console.error(`  - ${e}`);
  process.exit(1);
}

console.log(`Cobertura OK: cep-core 100.00%, total lines ${totalLines.toFixed(2)}% (>= ${minTotalLines.toFixed(2)}%)`);
'
