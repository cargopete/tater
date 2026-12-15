#!/bin/sh
# Needs the tots runtime and the JIT from branch pete/cranelift-tots. Everything here is computed on your machine.
set -e
cd "$(dirname "$0")/../../.."
# cargo stops at a feature it does not know, and without that branch it knows neither.
if grep -q '^jit = ' Cargo.toml; then features=jit,tots; else features=; fi
cargo build --release --quiet --example demo-million-tots --features "$features"
exec target/release/examples/demo-million-tots "$@"
