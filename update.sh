#!/bin/sh
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
cep3=${1:-"$root/../cep-client/.pages/cep3-f4987a07b436647b47a7.bin"}
case "$cep3" in
  /*) ;;
  *) cep3="$PWD/$cep3" ;;
esac
if [ ! -f "$cep3" ]; then
  echo "Base CEP3 não encontrada: $cep3" >&2
  exit 1
fi
cd "$root"
cargo run --release --example measure -- "$cep3"
python3 scripts/generate_bitmap.py
cargo build --release
