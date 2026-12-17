#!/bin/sh
# Builds the C ABI library and the example, then checks that the C program prints exactly what
# `tato check --json` prints on a broken and a clean file.
set -eu
cd "$(dirname "$0")/../.."
cargo build --locked --release --features ffi
cc -Iexamples/embed examples/embed/check.c target/release/libtato.a -lpthread -ldl -lm -o target/embed-check
for f in tests/golden/shop.tato examples/shop.tato; do
  ./target/release/tato check "$f" --json > target/embed-want.ndjson || true
  target/embed-check "$f" > target/embed-got.ndjson || true
  diff -u target/embed-want.ndjson target/embed-got.ndjson
done
echo "C example matches tato check --json"
