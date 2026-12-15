#!/bin/sh
# Builds the release binary for one target as dist/tato-<target>, with its SHA-256 beside it.
#
#   scripts/package.sh aarch64-apple-darwin

set -eu

target=$1
cd "$(dirname "$0")/.."
cargo build --release --locked --target "$target"
mkdir -p dist
cp "${CARGO_TARGET_DIR:-target}/$target/release/tato" "dist/tato-$target"
cd dist
if command -v sha256sum >/dev/null 2>&1; then
  sha256sum "tato-$target" >"tato-$target.sha256"
else
  shasum -a 256 "tato-$target" >"tato-$target.sha256"
fi
cat "tato-$target.sha256"
