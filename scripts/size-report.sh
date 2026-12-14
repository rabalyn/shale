#!/bin/bash
# The binary size report (BUILD-045, #697): what occupies the Linux release binary. Builds the
# profile `size-report` (the release profile with the symbols kept, no LTO, so the linker map can
# attribute every byte to a crate) with a linker map and runs `examples/size_report.rs` on it. It
# writes docs/size-report.md, docs/size-pie.svg, docs/size-history.tsv and docs/size-history.svg
# in the folder it measures; the history has one row per version. scripts/make-tag.sh and
# scripts/make-release.sh run it before the version commit (FORGE-013, FORGE-014), so a tag carries
# the report of its version.
#
#   scripts/size-report.sh [--root DIR] [--date YYYY-MM-DD] [--dist-bin FILE | --no-dist] [VERSION]
#
# VERSION defaults to the one in Cargo.toml, the date to today. --root is the checkout to measure
# (default: the one this script is in). CARGO_TARGET_DIR is respected (default: target/ of the
# checkout); the map is kept in `<target>/size-report-files/`, so a second run with nothing changed
# only parses it. The report also states the program that is really shipped (BUILD-067, #1118): after
# the map build the script builds it as .github/workflows/build.yml does (`cargo build --profile dist
# --locked`, the default linker, the same target folder: fat LTO, one codegen unit, so it
# takes long, 10 minutes and more, and needs several GB of memory) and the report gives its size and
# its gzip size against the goal of 100 MB. --dist-bin FILE hands in a dist binary that exists (no
# second build; a folder is the target folder of the dist build with every program in it, a file is `shale`
# alone and the helpers are not measured); --no-dist (or SHALE_SIZE_REPORT_DIST=skip) builds none, and the report says "not
# measured". SHALE_SIZE_REPORT_DIST=FILE is --dist-bin FILE. Needs Linux (lld, the default linker of rustc 1.100 on x86_64; on aarch64 an `ld.lld` on PATH; the maps are linked with lld whatever the cargo config of the caller says, #1235) and, for the size of the
# stripped binary, `strip`. The report also lists the heavy dependencies (BUILD-068, #1118): the script
# writes the dependency graph (`cargo metadata --format-version 1 --locked --filter-platform
# x86_64-unknown-linux-gnu`, default features, like the build) to `<target>/size-report-files/deps.json`
# and passes it as `--deps`. The report is about every program that is shipped (BUILD-069): `shale` and
# each helper program of an add-on, a workspace member with a binary `shale-source-*` (EXT-106), which
# the example reads from that graph (`--list-programs`), so a new add-on needs no change here. Each
# program has a map of its own (`cargo rustc --profile size-report --locked -p <package> --bin <name>`,
# `<target>/size-report-files/<name>.map`) and a shipped file in the dist build, whose bytes are in the report.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
DATE=$(date +%F)
VERSION=""
# what to do about the shipped program: build it (default), skip it, or use a binary that exists
DIST_MODE=build
DIST_BIN=""
case ${SHALE_SIZE_REPORT_DIST:-} in
  "") ;;
  skip) DIST_MODE=skip ;;
  *) DIST_MODE=given; DIST_BIN=$SHALE_SIZE_REPORT_DIST ;;
esac
while [ $# -gt 0 ]; do
  case $1 in
    --root) shift; ROOT=$(cd "${1:?--root needs a folder}" && pwd) ;;
    --date) shift; DATE=${1:?--date needs a date} ;;
    --dist-bin) shift; DIST_MODE=given; DIST_BIN=${1:?--dist-bin needs a file} ;;
    --no-dist) DIST_MODE=skip; DIST_BIN="" ;;
    -h|--help) sed -n '2,/^set -euo/{/^#/p}' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    -*) echo "size-report.sh: unknown option $1" >&2; exit 2 ;;
    *) [ -z "$VERSION" ] || { echo "size-report.sh: one version only" >&2; exit 2; }; VERSION=$1 ;;
  esac
  shift
done
[ "$(uname -s)" = Linux ] || { echo "size-report.sh: the report measures the Linux build; this is $(uname -s)" >&2; exit 1; }
cd "$ROOT"
[ -n "$VERSION" ] || VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
TARGET=${CARGO_TARGET_DIR:-target}
mkdir -p "$TARGET"
TARGET=$(cd "$TARGET" && pwd)
export CARGO_TARGET_DIR=$TARGET
DIR=$TARGET/size-report-files
MAP=$DIR/shale.map
BIN=$TARGET/size-report/shale
mkdir -p "$DIR"
# the report reads lld's map, so the map builds name their linker themselves (#1235): the caller's
# RUSTFLAGS are dropped, and the flags of the target are set in the environment, which replaces the
# `[target.*] rustflags` of any cargo config (a ~/.cargo/config.toml with `-fuse-ld=mold` is what ended
# the build of 0.9.0 with "the map has no sections", and an empty variable does not hide it: cargo
# then reads the config)
unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS
case $(uname -m) in
  x86_64)
    FLAGS_VAR=CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS
    # rustc 1.100 links this target with rust-lld by itself (its gcc-ld folder), no ld.lld is needed
    DIST_FLAGS="-C link-arg=-fuse-ld=lld" ;;
  aarch64|arm64)
    FLAGS_VAR=CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS
    # rustc's default here is the system linker (bfd); the cc driver finds lld only as `ld.lld` on PATH
    command -v ld.lld >/dev/null 2>&1 || { echo "size-report.sh needs lld (ld.lld) on $(uname -m): install lld" >&2; exit 1; }
    DIST_FLAGS="-C link-arg=-fuse-ld=bfd" ;;
  *) echo "size-report.sh: no linker setting for $(uname -m)" >&2; exit 1 ;;
esac
# the maps: lld
MAP_FLAGS="-C link-arg=-fuse-ld=lld"
# the shipped build gets the linker that build.yml's build gets (rustc's default: lld on x86_64, the
# system linker on aarch64), never one the caller's cargo config names (mold)
# every cargo call of the script (metadata, the example, the map builds) gets these flags, so the
# `[target.*]` flags of the caller (an exported CARGO_TARGET_*_RUSTFLAGS, a cargo config) reach none of them (#1319)
export "$FLAGS_VAR=$MAP_FLAGS"
cargo_dist() { env "$FLAGS_VAR=$DIST_FLAGS" cargo "$@"; }
# the dependency graph of the build (BUILD-068): what each dependency of shale pulls in, and which helper
# programs the workspace has (BUILD-069)
DEPS_FILE=$DIR/deps.json
cargo metadata --format-version 1 --locked --filter-platform x86_64-unknown-linux-gnu > "$DEPS_FILE"
[ -s "$DEPS_FILE" ] || { echo "size-report.sh: cargo metadata wrote no dependency graph $DEPS_FILE" >&2; exit 1; }
# cargo does not link again when nothing changed, so a deleted map is not written again: make it
[ -e "$MAP" ] || cargo clean -q -p shale --profile size-report
echo "size report: building the profile size-report with a linker map ($MAP)"
cargo rustc --profile size-report --locked --bin shale -- -C "link-arg=-Wl,-Map=$MAP"
[ -s "$MAP" ] || { echo "size-report.sh: the linker made no map $MAP" >&2; exit 1; }
STRIPPED=()
if command -v strip >/dev/null 2>&1; then
  strip -o "$DIR/shale.stripped" "$BIN"
  STRIPPED=(--stripped "$DIR/shale.stripped")
fi
# a map for every helper program (BUILD-069): `package<TAB>binary` per line
LIST=$(cargo run -q --locked --example size_report -- --list-programs --deps "$DEPS_FILE")
PROGRAMS=()
HELPER_MAPS=()
while IFS=$'\t' read -r PKG NAME; do
  [ -n "$NAME" ] || continue
  HMAP=$DIR/$NAME.map
  [ -e "$HMAP" ] || cargo clean -q -p "$PKG" --profile size-report
  echo "size report: building the helper $NAME with a linker map ($HMAP)"
  cargo rustc --profile size-report --locked -p "$PKG" --bin "$NAME" -- -C "link-arg=-Wl,-Map=$HMAP"
  [ -s "$HMAP" ] || { echo "size-report.sh: the linker made no map $HMAP" >&2; exit 1; }
  PROGRAMS+=("$NAME")
  HELPER_MAPS+=(--helper-map "$NAME=$HMAP")
done <<< "$LIST"
DIST=()
case $DIST_MODE in
  given)
    [ -e "$DIST_BIN" ] || { echo "size-report.sh: no such file $DIST_BIN" >&2; exit 1; }
    if [ -d "$DIST_BIN" ]; then
      DIST_BIN=$(cd "$DIST_BIN" && pwd)
      [ -f "$DIST_BIN/shale" ] || { echo "size-report.sh: no shale in the folder $DIST_BIN" >&2; exit 1; }
      DIST=(--dist "$DIST_BIN/shale")
      for NAME in ${PROGRAMS[@]+"${PROGRAMS[@]}"}; do
        [ ! -f "$DIST_BIN/$NAME" ] || DIST+=(--helper-dist "$NAME=$DIST_BIN/$NAME")
      done
    else
      [ -f "$DIST_BIN" ] || { echo "size-report.sh: no such file $DIST_BIN" >&2; exit 1; }
      DIST_BIN=$(cd "$(dirname "$DIST_BIN")" && pwd)/$(basename "$DIST_BIN")
      DIST=(--dist "$DIST_BIN")
    fi ;;
  build)
    # the shipped build, exactly as build.yml makes it (the linker it gets: DIST_FLAGS above)
    echo "size report: building the profile dist (fat LTO, this takes long)"
    cargo_dist build --profile dist --locked
    DIST=(--dist "$TARGET/dist/shale")
    for NAME in ${PROGRAMS[@]+"${PROGRAMS[@]}"}; do
      DIST+=(--helper-dist "$NAME=$TARGET/dist/$NAME")
    done ;;
esac
cargo run -q --locked --example size_report -- --root "$ROOT" --map "$MAP" --deps "$DEPS_FILE" --bin "$BIN" ${HELPER_MAPS[@]+"${HELPER_MAPS[@]}"} ${STRIPPED[@]+"${STRIPPED[@]}"} ${DIST[@]+"${DIST[@]}"} \
  --version "$VERSION" --date "$DATE" --out docs/size-report.md
echo "size report: docs/size-report.md for $VERSION"
