#!/bin/sh
# The README quickstart on clean machines: an empty HOME and a bare PATH on macOS, fresh containers on Linux.
#
#   scripts/smoke.sh dist   with the binaries in dist/, from scripts/package.sh
#   scripts/smoke.sh        with the published release, exactly as the README says

set -eu

dist=${1:+$(cd "$1" && pwd)}
cd "$(dirname "$0")/.."

if [ "$(uname -s)" = Darwin ]; then
  home=$(mktemp -d)
  trap 'rm -rf "$home"' EXIT
  env -i HOME="$home" PATH=/usr/bin:/bin:/usr/sbin:/sbin \
    INSTALL="${dist:+sh "$PWD/install.sh"}" TATO_BASE_URL="${dist:+file://$dist}" scripts/quickstart.sh
  exit
fi

# An image, then what someone using it would already have installed.
container() {
  echo "== $1"
  docker run --rm --network host -v "$PWD:/repo:ro" -e INSTALL -e TATO_BASE_URL "$1" sh -ec "$2 /repo/scripts/quickstart.sh"
}

if [ -n "$dist" ]; then
  # Over HTTP, because the wget in Alpine does not read file: URLs.
  url=http://127.0.0.1:8017
  python3 -m http.server 8017 --bind 127.0.0.1 --directory "$dist" >/dev/null 2>&1 &
  trap 'kill $!' EXIT
  curl -fs --retry 60 --retry-connrefused --retry-delay 1 -o /dev/null $url/ || {
    echo "smoke: could not serve $dist at $url" >&2
    exit 1
  }
  export INSTALL="sh /repo/install.sh" TATO_BASE_URL=$url
  container alpine "" # has wget and no curl
fi
container debian:stable-slim "apt-get -qq update; apt-get -qq install -y curl >/dev/null;"
