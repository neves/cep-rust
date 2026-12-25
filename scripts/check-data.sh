#!/usr/bin/env bash
set -euo pipefail

cargo test --locked --release --example measure
bun scripts/generate_bitmap.ts --check

# The original archive is distributed separately. Never write over the checkout.
if [[ -n "${CEP3_PATH:-}" ]]; then
  archive=$(realpath "$CEP3_PATH")
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  mkdir "$tmp/data"
  cargo build --locked --release --example measure --target-dir target
  generator="$PWD/target/release/examples/measure"
  (cd "$tmp" && "$generator" "$archive")
  for file in cities.zst names.zst names.idx rows.zst rows.idx; do
    cmp "data/$file" "$tmp/data/$file"
  done
else
  echo "Set CEP3_PATH to also compare against the original CEP3 archive."
fi
