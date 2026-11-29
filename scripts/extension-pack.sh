#!/bin/sh
# Packs the web clipper's browser extension (extension/) for the stores and for download (BUILD-048, #620, ADR-0036).
#   scripts/extension-pack.sh [--out DIR] [--label LABEL]
#
# Writes, into DIR (default: the current folder):
#   shale-web-clipper-LABEL-chromium.zip   the extension as it is in extension/, files and the folder vendor/ (with the `key` of its manifest, which
#                                          fixes the ID `gnledefjkhlpbppbhegggahkpcmopolp` that Shale's native-messaging
#                                          manifests name, CLIP-013): for the Chrome Web Store, or unpacked in a browser
#   shale-web-clipper-LABEL-firefox.zip    the same without the `key` (it is a Chromium field; the Firefox ID is
#                                          `browser_specific_settings.gecko.id`): for addons.mozilla.org
#   shale-web-clipper-LABEL.crx            only when $SHALE_EXTENSION_KEY names the owner's private key (a PEM file):
#                                          the Chromium zip signed as a CRX3 (scripts/extension-crx.mjs, needs `node`)
# LABEL defaults to the version of the extension's manifest. Both zips are the same bytes on every run (sorted names, one
# fixed time, no extra attributes), so a second pack of the same files can be compared with `sha256sum`.
#
# The private key stays with the owner (ADR-0036): it is given from outside, as a path in $SHALE_EXTENSION_KEY, and is
# only read by extension-crx.mjs; this script never copies, prints or logs it, and CI never has it. A key that is not the
# pair of the `key` in the manifest stops the script (the extension would get another ID). The folder to pack is
# $SHALE_EXTENSION_SRC (default: extension/ of this checkout; the tests use another).
#
# The store accounts, the uploads and the signing by the stores belong to the owner:
#   Chrome Web Store: upload the -chromium.zip in the developer dashboard (a new version needs a higher manifest `version`).
#   addons.mozilla.org: upload the -firefox.zip (listed, or unlisted for a signed file for download).
set -eu

SRC="$(cd "$(dirname "$0")/.." && pwd)"
EXT="${SHALE_EXTENSION_SRC:-$SRC/extension}"
OUT=.
LABEL=""

die() { echo "error: $*" >&2; exit 1; }

while [ $# -gt 0 ]; do
  case "$1" in
    --out) shift; OUT=${1:-}; [ -n "$OUT" ] || die "--out needs a folder" ;;
    --label) shift; LABEL=${1:-}; [ -n "$LABEL" ] || die "--label needs a name" ;;
    -h|--help) sed -n '2,/^set -eu/{/^#/p}' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) die "unknown argument $1 (usage: scripts/extension-pack.sh [--out DIR] [--label LABEL])" ;;
  esac
  shift
done

[ -f "$EXT/manifest.json" ] || die "$EXT/manifest.json is not there"
VERSION=$(sed -n 's/^  "version": "\([^"]*\)",$/\1/p' "$EXT/manifest.json" | head -n 1)
[ -n "$VERSION" ] || die "the manifest has no \"version\" line (two spaces, \"version\": \"x.y.z\",)"
# a store takes one to four numbers separated by dots, none with a leading zero
printf '%s\n' "$VERSION" | grep -Eq '^(0|[1-9][0-9]{0,8})(\.(0|[1-9][0-9]{0,8})){0,3}$' || die "the manifest version $VERSION is not one to four numbers (x.y.z)"
[ -n "$LABEL" ] || LABEL=$VERSION
case "$LABEL" in *[!A-Za-z0-9._-]*|"") die "the label $LABEL has characters outside A-Z a-z 0-9 . _ -" ;; esac

command -v zip >/dev/null 2>&1 || die "zip is missing"
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
STAGE=$(mktemp -d)
trap 'rm -rf "$STAGE"' EXIT

# stage: the files of the extension only (no hidden file, no folder that is not part of it), one fixed time
cp -R "$EXT" "$STAGE/chromium"
find "$STAGE/chromium" -name '.*' -not -path "$STAGE/chromium" -exec rm -rf {} +
find "$STAGE/chromium" -mindepth 1 -type d -not -path "$STAGE/chromium/vendor" | grep -q . && die "extension/ has a folder besides vendor/: the store packages are flat, so the extension is too (only vendor/, the libraries it ships, is a folder)"
cp -R "$STAGE/chromium" "$STAGE/firefox"
# the `key` is one line of the pretty-printed manifest and not the last member, so the rest stays valid JSON
grep -v '^  "key": ' "$STAGE/chromium/manifest.json" > "$STAGE/firefox/manifest.json"
grep -q '"key"' "$STAGE/firefox/manifest.json" && die "the key of the manifest is not on a line of its own"
[ "$(grep -c '"key"' "$STAGE/chromium/manifest.json")" = 1 ] || die "the manifest has no \"key\" (the extension would get an ID of the store's choosing)"

# the same bytes every time: names sorted by byte, 2000-01-01 00:00 UTC, no extra fields (-X)
pack() {
  dir=$1 file=$2
  find "$dir" -type f -exec touch -d '2000-01-01 00:00:00 UTC' {} +
  (cd "$dir" && find . -type f | sed 's|^\./||' | LC_ALL=C sort | TZ=UTC zip -X -q -@ "$file")
  unzip -tq "$file" >/dev/null || die "$file is not a zip"
}
pack "$STAGE/chromium" "$OUT/shale-web-clipper-$LABEL-chromium.zip"
pack "$STAGE/firefox" "$OUT/shale-web-clipper-$LABEL-firefox.zip"
echo "version $VERSION"
echo "$OUT/shale-web-clipper-$LABEL-chromium.zip"
echo "$OUT/shale-web-clipper-$LABEL-firefox.zip"

if [ -n "${SHALE_EXTENSION_KEY:-}" ]; then
  [ -r "$SHALE_EXTENSION_KEY" ] || die "SHALE_EXTENSION_KEY names a file that cannot be read"
  command -v node >/dev/null 2>&1 || die "node is missing (it makes the CRX)"
  MANIFEST_KEY=$(sed -n 's/^  "key": "\(.*\)",$/\1/p' "$EXT/manifest.json")
  ID=$(node "$SRC/scripts/extension-crx.mjs" "$SHALE_EXTENSION_KEY" "$OUT/shale-web-clipper-$LABEL-chromium.zip" "$OUT/shale-web-clipper-$LABEL.crx" "$MANIFEST_KEY") || die "the CRX was not made"
  echo "$OUT/shale-web-clipper-$LABEL.crx (ID $ID)"
fi
