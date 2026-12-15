#!/bin/sh
# One tot, one reply, for TATO_TOT_CMD: prompt on stdin, one JSON event per line on stdout.
# Tools, personal settings and memory are off, so the model sees the prompt and nothing else.
claude -p --safe-mode --tools "" --strict-mcp-config --no-session-persistence \
  --system-prompt "$TOT_SYSTEM" --model "$TOT_MODEL" --effort "$TOT_EFFORT" \
  --output-format stream-json --include-partial-messages --verbose |
  jq --unbuffered -c '
    if .type == "stream_event" and .event.type == "message_start" then {model: .event.message.model}
    elif .type == "stream_event" and .event.delta.type? == "text_delta" then {text: .event.delta.text}
    elif .type == "result" then {out_tokens: .usage.output_tokens}
    else empty end'
