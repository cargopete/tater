#!/bin/sh
# Installs tato from a GitHub release, provided the binary matches the SHA-256 published beside it.
#
#   curl -fsSL https://raw.githubusercontent.com/cargopete/tato/main/install.sh | sh
#
# TATO_VERSION      the release to install, such as v0.1.0 (default: the latest)
# TATO_INSTALL_DIR  the directory to install into (default: ~/.local/bin)
# TATO_BASE_URL     fetch tato-<target> and tato-<target>.sha256 from here instead of GitHub

set -eu

repo=https://github.com/cargopete/tato
from_source="With a Rust toolchain: cargo install --locked --git $repo --bin tato"

die() {
  echo "tato was not installed: $*" >&2
  exit 1
}

target() {
  os=$(uname -s)
  arch=$(uname -m)
  # A shell under Rosetta reports x86_64 on Apple silicon.
  if [ "$os $arch" = "Darwin x86_64" ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null)" = 1 ]; then
    arch=arm64
  fi
  case "$os $arch" in
    "Darwin arm64") echo aarch64-apple-darwin ;;
    "Darwin x86_64") echo x86_64-apple-darwin ;;
    "Linux x86_64") echo x86_64-unknown-linux-musl ;;
    "Linux aarch64" | "Linux arm64") echo aarch64-unknown-linux-musl ;;
    *) die "there is no release binary for $os on $arch. $from_source" ;;
  esac
}

fetch() {
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL --proto-redir =https -o "$2" "$1"
  elif command -v wget >/dev/null 2>&1; then
    wget -qO "$2" "$1"
  else
    die "it needs curl or wget"
  fi
}

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then
    sum=$(sha256sum <"$1")
  elif command -v shasum >/dev/null 2>&1; then
    sum=$(shasum -a 256 <"$1")
  else
    die "it needs sha256sum or shasum to check the download"
  fi
  echo "${sum%% *}"
}

main() {
  dir=${TATO_INSTALL_DIR:-$HOME/.local/bin}
  file=tato-$(target)
  if [ -n "${TATO_BASE_URL:-}" ]; then
    url=$TATO_BASE_URL/$file
  elif [ -n "${TATO_VERSION:-}" ]; then
    url=$repo/releases/download/v${TATO_VERSION#v}/$file
  else
    url=$repo/releases/latest/download/$file
  fi

  mkdir -p "$dir" || die "cannot create $dir"
  # Beside the destination, so the last step is a rename: an existing tato is replaced whole or not at all.
  tmp=$(mktemp -d "$dir/.tato-install.XXXXXX") || die "cannot write to $dir"
  trap 'rm -rf "$tmp"' EXIT
  trap 'exit 1' HUP INT TERM

  fetch "$url" "$tmp/tato" || die "could not download $url. $from_source"
  fetch "$url.sha256" "$tmp/sha256" || die "there is no checksum at $url.sha256"
  want=$(cut -d' ' -f1 <"$tmp/sha256")
  case $want in
    *[!0-9a-f]*) want= ;;
  esac
  [ ${#want} -eq 64 ] || die "$url.sha256 is not a SHA-256"
  got=$(sha256 "$tmp/tato")
  [ "$got" = "$want" ] || die "checksum mismatch for $file: expected $want, got $got"

  chmod +x "$tmp/tato"
  version=$("$tmp/tato" --version) || die "$file does not run on this machine. $from_source"
  mv -f "$tmp/tato" "$dir/tato"
  echo "installed $version to $dir/tato"

  if [ "$(command -v tato)" != "$dir/tato" ]; then
    printf '\nPut it first on your PATH, here and in your shell profile:\n\n  export PATH="%s:%s"\n' "$dir" "\$PATH"
  fi
  printf '\nThen: tato new hello-tot\n'
}

main "$@"
