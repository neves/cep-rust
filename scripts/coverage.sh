#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT_DIR="${COVERAGE_DIR:-$ROOT/target/coverage}"
# Prefer the LLVM tools shipped with the active Rust toolchain.
host=$(rustc -vV | sed -n 's/^host: //p')
rust_bin="$(rustc --print sysroot)/lib/rustlib/$host/bin"
if [[ -n "${LLVM_BIN:-}" ]]; then
  BIN_DIR="$LLVM_BIN"
elif [[ -x "$rust_bin/llvm-profdata" ]]; then
  BIN_DIR="$rust_bin"
elif [[ -x /opt/homebrew/opt/llvm/bin/llvm-profdata ]]; then
  BIN_DIR="/opt/homebrew/opt/llvm/bin"
else
  BIN_DIR="$(dirname "$(command -v llvm-profdata)")"
fi

PROFDATA="$BIN_DIR/llvm-profdata"
COV="$BIN_DIR/llvm-cov"

if [[ "${1:-}" == "--tool-version" ]]; then
  echo "$BIN_DIR"
  "$PROFDATA" --version
  "$COV" --version
  exit
fi

mkdir -p "$OUT_DIR"
rm -f "$OUT_DIR"/*.profraw "$OUT_DIR"/coverage.profdata

# Keep concurrent builds with other feature sets from replacing the profiled CLI.
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}/instrumented"
export RUSTFLAGS="${RUSTFLAGS:-} -C instrument-coverage"
export LLVM_PROFILE_FILE="$OUT_DIR/coverage-%p-%m.profraw"

echo "Usando LLVM em: $BIN_DIR"
"$PROFDATA" --version | head -n 1

cd "$ROOT"

# Collect only the exact executables produced for this run (no stale binaries).
BINS_FILE="$OUT_DIR/bins.txt"
cargo test --locked --workspace --offline --tests --no-run --message-format=json \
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

cargo test --locked --workspace --offline --tests

"$PROFDATA" merge -sparse "$OUT_DIR"/*.profraw -o "$OUT_DIR/coverage.profdata"

OBJECTS=()
while IFS= read -r bin; do
  [[ -n "$bin" && -x "$bin" ]] && OBJECTS+=("--object" "$bin")
done < "$BINS_FILE"

# Measure workspace sources regardless of where Cargo stores dependencies.
COV_ARGS=(
  --instr-profile="$OUT_DIR/coverage.profdata"
  "${OBJECTS[@]}"
  --sources "$ROOT/src" "$ROOT"/crates/*/src
)

"$COV" report "${COV_ARGS[@]}"
# JavaScript template literals must reach Bun without shell expansion.
# shellcheck disable=SC2016
"$COV" export --summary-only "${COV_ARGS[@]}" \
  | bun -e '
const data = JSON.parse(await new Response(Bun.stdin.stream()).text()).data[0];
const errors = [];
if (!data.totals.lines.count) errors.push("Nenhuma linha instrumentada");

for (const f of data.files) {
  for (const metric of ["regions", "functions", "lines"]) {
    const m = f.summary[metric];
    const missed = m.count - m.covered;
    if (missed > 0) {
      errors.push(`${f.filename}: ${metric} ${m.percent.toFixed(2)}% (${missed} missed)`);
    }
  }
}

if (errors.length > 0) {
  console.error("Cobertura abaixo do mínimo exigido:");
  for (const e of errors) console.error(`  - ${e}`);
  process.exit(1);
}

console.log("Cobertura OK: 100.00% das regiões, funções e linhas do workspace");
'
