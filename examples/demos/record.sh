#!/bin/sh
# Renders a demo's demo.gif from its demo.tape: examples/demos/record.sh arena
# Needs vhs, ffmpeg and gifsicle (brew install vhs gifsicle).
set -e
cd "$(dirname "$0")/../.."
for name in "$@"; do
  gif=examples/demos/$name/demo.gif
  vhs --quiet "examples/demos/$name/demo.tape"
  # Text gets by with few colours, a picture does not.
  if [ "$name" = million-tots ]; then colors=96; else colors=48; fi
  # gifsicle warns that --lossy works best on its own input; the result is fine.
  gifsicle -O3 --lossy=40 --colors $colors "$gif" -o "$gif.tmp" 2>/dev/null
  mv "$gif.tmp" "$gif"
  printf '%s: %s KB, %.0f s\n' "$gif" "$(($(wc -c <"$gif") / 1024))" \
    "$(ffprobe -v error -show_entries stream=duration -of default=nw=1:nk=1 "$gif")"
done
