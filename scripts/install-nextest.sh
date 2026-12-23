#!/bin/sh
# Installs the cargo-nextest that GitHub's test jobs run with (BUILD-082, .github/workflows/tests.yml): the
# pinned release from GitHub, checked against the SHA-256 that is written here (so a changed file on the
# release page is not trusted), like scripts/install-hugo.sh.
#
#   scripts/install-nextest.sh [folder]     the folder for the program, /usr/local/bin if left out
#   scripts/install-nextest.sh --print-url  only prints the download URL (SHALE_OS and SHALE_ARCH override
#                                           `uname -s` and `uname -m`, for the test of the choice)
set -eu

VERSION=0.9.152
os=${SHALE_OS:-$(uname -s)}
arch=${SHALE_ARCH:-$(uname -m)}
base="https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-${VERSION}"

case "$os" in
  Linux)
    case "$arch" in
      x86_64 | amd64)
        target=x86_64-unknown-linux-gnu
        sha256=d039b43c3e0958441b6ad0a39c8884d018b3d2e8fb9928f209074b1100b5e17a
        ;;
      aarch64 | arm64)
        target=aarch64-unknown-linux-gnu
        sha256=ca1f81a5b86533eb45ab97e0064aa88e925e53aab9a698ca6331a7cad1f85f07
        ;;
      *)
        echo "No cargo-nextest release is known for Linux $arch (x86_64 and aarch64 are supported)." >&2
        exit 1
        ;;
    esac
    ;;
  Darwin)
    target=universal-apple-darwin
    sha256=2fadf57df4243e691f088ee3bff4f4ab9af16da0c95a1db84b5cb1685e098a76
    ;;
  MINGW* | MSYS* | CYGWIN*)
    case "$arch" in
      x86_64 | amd64)
        target=x86_64-pc-windows-msvc
        sha256=0384fc89a5a547d4fd5e183fcc101d31dba2837feafd8e64d5ea003a0ddb1941
        ;;
      aarch64 | arm64)
        target=aarch64-pc-windows-msvc
        sha256=dfdfc60a235866dbd5330102194e8f9f4fe06a2c34f6810b79c3c7e768c718e3
        ;;
      *)
        echo "No cargo-nextest release is known for Windows $arch (x86_64 and aarch64 are supported)." >&2
        exit 1
        ;;
    esac
    ;;
  *)
    echo "No cargo-nextest release is known for $os." >&2
    exit 1
    ;;
esac
name="cargo-nextest-${VERSION}-${target}.tar.gz"

if [ "${1:-}" = "--print-url" ]; then
  echo "$base/$name"
  exit 0
fi
dest=${1:-/usr/local/bin}

# macOS has no sha256sum
if command -v sha256sum >/dev/null 2>&1; then
  check() { sha256sum -c -; }
else
  check() { shasum -a 256 -c -; }
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

curl -fsSL -o "$tmp/$name" "$base/$name"
(cd "$tmp" && echo "$sha256  $name" | check)

exe=cargo-nextest
case "$target" in
  *windows*) exe=cargo-nextest.exe ;;
esac
tar -xzf "$tmp/$name" -C "$tmp" "$exe"
mkdir -p "$dest"
install -m 0755 "$tmp/$exe" "$dest/$exe"
"$dest/$exe" nextest --version
