#!/bin/sh
set -e
cd "$(dirname "$0")/../../.."
cargo build --release --quiet --example demo-million-tots --features jit,tots
exec target/release/examples/demo-million-tots "$@"
