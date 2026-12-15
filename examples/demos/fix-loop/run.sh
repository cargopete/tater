#!/bin/sh
# Offline by default: replays recorded replies and runs tato for real. See README.md for --live.
set -e
cd "$(dirname "$0")/../../.."
cargo build --release --quiet --bin tato --example demo-fix-loop
exec target/release/examples/demo-fix-loop "$@"
