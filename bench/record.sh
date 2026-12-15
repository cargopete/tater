#!/bin/sh
# Record one-shot replies with the `claude` CLI: ./record.sh MODEL [record options]
# Any command that reads a prompt on stdin works: see `python -m tatobench record --help`.
# Every call costs tokens on whatever account the CLI is signed in to.
set -eu
cd "$(dirname "$0")"
model=$1
shift
# No tools, no project files, no user settings: the model sees the prompt and nothing it could cheat from.
exec .venv/bin/python -m tatobench record --model "$model" "$@" -- \
  claude -p --model "$model" --output-format json --tools "" --safe-mode --strict-mcp-config \
  --disable-slash-commands --no-session-persistence \
  --system-prompt "You write programs. Reply with one fenced code block and nothing else."
