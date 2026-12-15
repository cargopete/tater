#!/bin/sh
# Offline by default: replays recorded replies and compiles, verifies and scores them for real. See README.md for --live.
set -e
cd "$(dirname "$0")/../../.."
cargo build --release --quiet --bin tato --example demo-arena
exec target/release/examples/demo-arena "$@"
