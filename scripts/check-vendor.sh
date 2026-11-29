#!/bin/sh
# Checks that vendor/ (the patched crates of Cargo.toml's [patch.crates-io]) is what vendor/CHECKSUMS
# says: every file's sha256, no file added, none removed or changed (FORGE-029). A change of a vendored
# crate is therefore always visible in a diff of vendor/CHECKSUMS, which a reviewer reads.
#   sh scripts/check-vendor.sh [--update] [ROOT]
# --update writes vendor/CHECKSUMS again (after a deliberate change of vendor/); ROOT is the folder
# that holds vendor/ (default: this repository). Lines of CHECKSUMS that start with # are notes.
set -eu

update=0
if [ "${1:-}" = "--update" ]; then
  update=1
  shift
fi
root=${1:-$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)}
cd "$root"
[ -d vendor ] || { echo "error: no vendor/ folder in $root" >&2; exit 1; }

if command -v sha256sum >/dev/null 2>&1; then
  sum() { sha256sum "$@"; }
else
  sum() { shasum -a 256 "$@"; }
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM

# a link could point out of vendor/ and is never expected there
if [ -n "$(find vendor -type l | head -n 1)" ]; then
  echo "error: vendor/ holds a symbolic link:" >&2
  find vendor -type l >&2
  exit 1
fi

find vendor -type f ! -path vendor/CHECKSUMS | LC_ALL=C sort >"$tmp/files"
while IFS= read -r f; do
  sum "$f"
done <"$tmp/files" >"$tmp/actual"

if [ "$update" = 1 ]; then
  { grep '^#' vendor/CHECKSUMS 2>/dev/null || true; cat "$tmp/actual"; } >"$tmp/new"
  cat "$tmp/new" >vendor/CHECKSUMS
  echo "vendor/CHECKSUMS written ($(wc -l <"$tmp/actual" | tr -d ' ') files)."
  exit 0
fi

[ -f vendor/CHECKSUMS ] || { echo "error: vendor/CHECKSUMS is missing (sh scripts/check-vendor.sh --update)" >&2; exit 1; }
grep -v '^#' vendor/CHECKSUMS >"$tmp/expected" || true
if cmp -s "$tmp/expected" "$tmp/actual"; then
  echo "vendor/ matches vendor/CHECKSUMS ($(wc -l <"$tmp/actual" | tr -d ' ') files)."
  exit 0
fi
echo "error: vendor/ is not what vendor/CHECKSUMS lists (added, removed or changed files):" >&2
diff "$tmp/expected" "$tmp/actual" | grep '^[<>]' | head -n 20 >&2 || true
echo "A deliberate change of a vendored crate: sh scripts/check-vendor.sh --update, and say why in the commit." >&2
exit 1
