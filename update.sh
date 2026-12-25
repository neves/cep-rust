#!/bin/sh
set -eu

if [ $# -lt 1 ]; then
  echo "Uso: ./update.sh /caminho/para/cep3.bin" >&2
  exit 1
fi

root=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
cep3=$1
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
bun scripts/generate_bitmap.ts
cargo build --release
