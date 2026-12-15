#!/bin/sh
# Rewrites the generated blocks in index.html from a real run of tato, so the page cannot drift from the compiler.
# Usage: site/transcript.sh [path/to/tato]   (needs `tato new`, from #37)
set -eu

TATO=$(command -v "${1:-tato}") || { echo "tato not found; pass its path" >&2; exit 1; }
SITE=$(cd "$(dirname "$0")" && pwd)
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

raw="$WORK/hero.txt"
: > "$raw"
run() {
  printf '$ %s\n' "$*" >> "$raw"
  if [ "$1" = tato ]; then shift; "$TATO" "$@"; else "$@"; fi >> "$raw" 2>&1 || true
}

cd "$WORK"
run tato new hello-tot
cd hello-tot
cp main.tato "$WORK/main.tato"
run tato run main.tato
run tato test main.tato
printf '# delete " uses {io}" from greet\n' >> "$raw"
sed 's/^fn greet(name: Text) -> Result<Tot, Text> uses {io} {$/fn greet(name: Text) -> Result<Tot, Text> {/' main.tato > edited
if cmp -s edited main.tato; then echo "greet no longer matches; update the edit in transcript.sh" >&2; exit 1; fi
mv edited main.tato
run tato check main.tato
run tato fix main.tato
run tato check main.tato
cmp -s main.tato "$WORK/main.tato" || { echo "tato fix did not restore main.tato" >&2; exit 1; }

esc='function esc(s) { gsub(/&/, "\\&amp;", s); gsub(/</, "\\&lt;", s); gsub(/>/, "\\&gt;", s); return s }'

awk "$esc"'
BEGIN { print "<pre class=\"term-body\">" }
/^\$ / { print "<span class=\"p\">$</span> " esc(substr($0, 3)); next }
/^# / { print "<span class=\"c\">" esc($0) "</span>"; next }
/^error\[/ { match($0, /^error\[[A-Z0-9]+\]/); print "<span class=\"e\">" substr($0, 1, RLENGTH) "</span>" esc(substr($0, RLENGTH + 1)); next }
/= fix|^ok:|test result: ok|\.\.\. ok$/ { print "<span class=\"ok\">" esc($0) "</span>"; next }
{ print "<span class=\"o\">" esc($0) "</span>" }
END { print "</pre>" }' "$raw" | sed '$!N;s/\n<\/pre>/<\/pre>/;P;D' > "$WORK/hero.html"

awk "$esc"'
BEGIN { print "<pre class=\"term-body code\">" }
{
  line = esc($0)
  if (line ~ /^ *\/\/\//) line = "<span class=\"c\">" line "</span>"
  else {
    gsub(/"[^"]*"/, "<span class=\"s\">&</span>", line)
    gsub(/uses [{][a-z, ]*[}]/, "<span class=\"u\">&</span>", line)
    if (match(line, /^ *(machine|rule|fn|test|states|initial|final|on|never|requires|ensures|let|match) /)) {
      line = "<span class=\"k\">" substr(line, 1, RLENGTH - 1) "</span>" substr(line, RLENGTH)
    }
  }
  printf "<span class=\"ln\">%2d</span>%s\n", NR, line
}
END { print "</pre>" }' "$WORK/main.tato" | sed '$!N;s/\n<\/pre>/<\/pre>/;P;D' > "$WORK/main.html"

splice() {
  awk -v m="$1" -v f="$2" '
    $0 ~ "<!-- " m ":start -->" { print; while ((getline l < f) > 0) print l; skip = 1; next }
    $0 ~ "<!-- " m ":end -->" { skip = 0 }
    !skip { print }' "$SITE/index.html" > "$WORK/index.html"
  mv "$WORK/index.html" "$SITE/index.html"
}
splice hero "$WORK/hero.html"
splice main "$WORK/main.html"
echo "updated $SITE/index.html from $("$TATO" --version)"
