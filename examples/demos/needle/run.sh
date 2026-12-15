#!/bin/sh
# Everything here is computed on your machine: no recordings, no network.
set -e
cd "$(dirname "$0")/../../.."
cargo build --release --quiet --bin tato --example demo-needle
exec target/release/examples/demo-needle "$@"
