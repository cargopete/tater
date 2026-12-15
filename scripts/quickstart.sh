#!/bin/sh
# Runs the README quickstart exactly as written, times it, and checks it prints what the README says.
# Then does the README's "now break it" step. scripts/smoke.sh runs this on clean machines.
#
# INSTALL  replaces the README's install line, to try a build that is not released yet

set -eu

limit=300
readme=$(cd "$(dirname "$0")/.." && pwd)/README.md

fail() {
  echo "quickstart: $*" >&2
  exit 1
}

if command -v tato >/dev/null 2>&1; then
  fail "this is not a clean machine, it already has $(command -v tato)"
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"

# The first sh block under the Quickstart heading.
awk '/^## Quickstart$/ { q = 1 } b && /^```$/ { exit } b { print } q && /^```sh$/ { b = 1 }' "$readme" >steps
case $(sed -n 1p steps) in
  "curl "*"/install.sh | sh") ;;
  *) fail "the README quickstart no longer starts with the install line" ;;
esac
if [ -n "${INSTALL:-}" ]; then
  { echo "$INSTALL" && sed 1d steps; } >steps.local
  mv steps.local steps
fi
sed 's/^/$ /' steps

start=$(date +%s)
sh -eu steps >log 2>&1 || { cat log && fail "the quickstart failed"; }
under=$(($(date +%s) - start + 1))
cat log

sed -n 's/^tato .* # //p' steps >promised
[ -s promised ] || fail "the README quickstart promises no output, so there is nothing to check"
while IFS= read -r line; do
  grep -qF -- "$line" log || fail "the README promises this and it was not printed: $line"
done <promised
[ "$under" -le "$limit" ] || fail "that took about ${under}s, and the promise is five minutes"

PATH=$HOME/.local/bin:$PATH
cd hello-tot
mv main.tato original
sed '/^fn greet/s/ uses {io}//' original >main.tato
tato check main.tato >../broken 2>&1 && fail "an undeclared effect passed the checker"
grep -F 'error[E0301]' ../broken
tato fix main.tato
cmp main.tato original

echo "quickstart: nothing installed to a tested hello-tot in under ${under}s on $(uname -sm), $(tato --version)"
