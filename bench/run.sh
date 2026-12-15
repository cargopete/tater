#!/bin/sh
# tato-bench: install the pinned tools, build tato, then measure. Arguments go to `tatobench run`:
#   ./run.sh            everything, about three minutes
#   ./run.sh --fast     a small subset, for CI
set -eu
cd "$(dirname "$0")"

if [ ! -x .venv/bin/python ]; then
  "${PYTHON:-python3.14}" -m venv .venv
fi
.venv/bin/python -m pip install --quiet --disable-pip-version-check -r requirements.txt
if [ ! -d node_modules ] || [ package-lock.json -nt node_modules/.package-lock.json ]; then
  npm ci --silent --no-audit --no-fund
fi
cargo build --quiet --release --locked --manifest-path ../Cargo.toml

if [ "${1:-}" = "setup" ]; then
  exit 0
fi
exec .venv/bin/python -m tatobench run "$@"
