#!/bin/sh
set -eu

if [ "$#" -ne 1 ] || [ ! -f "$1" ] || [ ! -s "$1" ]; then
  echo "Uso: ./update.sh /caminho/para/cep.bin" >&2
  exit 1
fi

case "$1" in
  /*) source_file=$1 ;;
  *) source_file=$PWD/$1 ;;
esac
cd "$(dirname "$0")"
tmp=$(mktemp -d data/.update.XXXXXX)
restore() {
  if [ -f "$tmp/previous" ]; then
    mv -f "$tmp/previous" data/cep.bin
  fi
  rm -rf "$tmp"
}
trap restore EXIT
trap 'exit 1' INT TERM
cp "$source_file" "$tmp/new"
chmod 644 "$tmp/new"
cp data/cep.bin "$tmp/previous"
mv -f "$tmp/new" data/cep.bin
./scripts/check-data.sh
cargo build --locked --release
trap - EXIT
rm -rf "$tmp"
