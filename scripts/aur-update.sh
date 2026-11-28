#!/bin/sh
# Bumps packaging/aur/shale-bin (BUILD-026, raba/shale#337) to a released version: pkgver, pkgrel=1,
# the sha256 of the Linux download (checked against its signature, FORGE-027), and a fresh .SRCINFO.
# Usage: scripts/aur-update.sh [VERSION]   (default: the version in Cargo.toml)
# It never touches the AUR: publishing is the owner's step, printed at the end.
set -eu

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
dir=$root/packaging/aur/shale-bin
repo=rabalyn/shale

case "${1:-}" in
  -h | --help)
    echo "usage: scripts/aur-update.sh [VERSION]"
    exit 0
    ;;
esac

ver=${1:-}
if [ -z "$ver" ]; then
  ver=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml" | head -n 1)
fi
case "$ver" in
  *[!0-9.]* | '')
    echo "error: '$ver' is not a released version like 1.2.3 (no pre-release part)" >&2
    exit 2
    ;;
  [0-9]*.[0-9]*.[0-9]*) ;;
  *)
    echo "error: '$ver' is not a version like 1.2.3" >&2
    exit 2
    ;;
esac

if ! command -v makepkg >/dev/null 2>&1; then
  echo "error: makepkg is needed to write .SRCINFO (run this on Arch Linux)" >&2
  exit 1
fi

archive=shale-$ver-linux-x86_64.tar.gz
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM

# fetch NAME: the release's file into $tmp, by gh or else by curl; true when it is there
fetch() {
  if command -v gh >/dev/null 2>&1; then
    gh release download "v$ver" -R "$repo" -p "$1" -D "$tmp" >/dev/null 2>&1 || true
  fi
  if [ ! -s "$tmp/$1" ] && command -v curl >/dev/null 2>&1; then
    curl -fsSL -o "$tmp/$1" "https://github.com/$repo/releases/download/v$ver/$1" 2>/dev/null || true
  fi
  [ -s "$tmp/$1" ]
}

# The checksum comes from the signed archive itself, never from the unsigned .sha256 file alone: the
# archive is downloaded, its signature (scripts/sign-release.sh, UPD-022) is checked against the key
# built into Shale, and the .sha256 file has to agree (FORGE-027).
for f in "$archive.sha256" "$archive" "$archive.sig"; do
  fetch "$f" || {
    echo "error: release v$ver or its file $f was not found on GitHub ($repo)" >&2
    [ "$f" != "$archive.sig" ] || echo "       (a release has its signatures only after the owner ran scripts/sign-release.sh)" >&2
    exit 1
  }
done

listed=$(awk '{print $1; exit}' "$tmp/$archive.sha256")
case "$listed" in
  *[!0-9a-f]*) listed= ;;
esac
if [ "${#listed}" -ne 64 ]; then
  echo "error: $archive.sha256 does not start with a sha256 checksum" >&2
  exit 1
fi

if ! command -v ssh-keygen >/dev/null 2>&1; then
  echo "error: ssh-keygen is needed to check the signature of the download" >&2
  exit 1
fi
pub=$root/src/update/release-signing.pub
printf 'shale %s\n' "$(awk 'NF >= 2 { print $1 " " $2; exit }' "$pub")" >"$tmp/allowed_signers"
if ! ssh-keygen -Y verify -f "$tmp/allowed_signers" -I shale -n "shale-release/$archive" -s "$tmp/$archive.sig" <"$tmp/$archive" >/dev/null 2>&1; then
  echo "error: the signature of $archive is not valid for the release key built into Shale: nothing is written" >&2
  exit 1
fi

if command -v sha256sum >/dev/null 2>&1; then
  sum=$(sha256sum "$tmp/$archive" | awk '{print $1}')
else
  sum=$(shasum -a 256 "$tmp/$archive" | awk '{print $1}')
fi
if [ "$sum" != "$listed" ]; then
  echo "error: $archive does not match its .sha256 file: nothing is written" >&2
  exit 1
fi

# No `sed -i`: BSD sed (macOS) takes the next word as a backup suffix. The edit goes through a temp
# file and `cat >` writes it back, which keeps the mode of PKGBUILD; on a sed failure nothing is written.
sed -e "s/^pkgver=.*/pkgver=$ver/" -e "s/^pkgrel=.*/pkgrel=1/" -e "s/^sha256sums=.*/sha256sums=('$sum')/" "$dir/PKGBUILD" >"$tmp/PKGBUILD.new"
cat "$tmp/PKGBUILD.new" >"$dir/PKGBUILD"
(cd "$dir" && makepkg --printsrcinfo >.SRCINFO)

echo "shale-bin is now $ver-1 (sha256 $sum)."
echo "Next, to publish it on the AUR (your step, this script never does it):"
echo "  git clone ssh://aur@aur.archlinux.org/shale-bin.git /path/to/aur-shale-bin"
echo "  cp $dir/PKGBUILD $dir/.SRCINFO /path/to/aur-shale-bin/"
echo "  cd /path/to/aur-shale-bin && git add PKGBUILD .SRCINFO && git commit -m 'Update to $ver' && git push"
