#!/bin/sh
# The README quickstart on clean machines: fresh containers on Linux, an empty HOME and a bare PATH on macOS.
#
#   scripts/smoke.sh dist   with the binaries in dist/, from scripts/package.sh
#   scripts/smoke.sh        with the published release, exactly as the README says

set -eu

cd "$(dirname "$0")/.."
port=8017

# In a container: an image, then what someone using it would already have installed.
container() {
  echo "== $1"
  docker run --rm --network host -v "$PWD:/repo:ro" -e INSTALL -e TATO_BASE_URL "$1" sh -ec "$2 /repo/scripts/quickstart.sh"
}

if [ $# -gt 0 ]; then
  python3 -m http.server "$port" --bind 127.0.0.1 --directory "$1" >/dev/null 2>&1 &
  trap 'kill $!' EXIT
  curl -fs --retry 20 --retry-connrefused --retry-delay 1 -o /dev/null "http://127.0.0.1:$port/" || {
    echo "smoke: could not serve $1 on port $port" >&2
    exit 1
  }
  export TATO_BASE_URL="http://127.0.0.1:$port"
fi

if [ "$(uname -s)" = Darwin ]; then
  home=$(mktemp -d)
  env -i HOME="$home" PATH=/usr/bin:/bin:/usr/sbin:/sbin TATO_BASE_URL="${TATO_BASE_URL:-}" \
    INSTALL="${TATO_BASE_URL:+sh "$PWD/install.sh"}" scripts/quickstart.sh
  rm -rf "$home"
else
  if [ $# -gt 0 ]; then
    export INSTALL="sh /repo/install.sh"
    container alpine "" # no curl here, so this is the wget path
  fi
  container debian:stable-slim "apt-get -qq update; apt-get -qq install -y curl >/dev/null;"
fi
