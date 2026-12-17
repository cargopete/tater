#!/bin/sh
set -eu
cd "$(dirname "$0")/../.."
cargo build --quiet --bin tato --example demo-fix-loop
export TATO_BIN="$PWD/target/debug/tato"
for job in raft-demo nuthatch-demo; do
    target/debug/examples/demo-fix-loop --fast --job "$job" "$@"
done
