#!/bin/sh
# Copies the first-party add-on helpers of a build next to the program they ship with (EXT-106, EXT-083): every
# `shale-source-<id>` (`shale-source-<id>.exe` with --exe) of <from> that has its manifest `shale-source-<id>.toml` beside it
# (the crate's build puts that file next to the helper, crates/shale-addon-<id>/build.rs), together with that manifest and the data folders
# `shale-source-<id>.<dir>/` beside them (EXT-272), into <to>.
# The host reads the manifest from there, so a helper without one is an error, and so is a build with no helper at all.
#
#   sh scripts/ship-helpers.sh [--exe] <from> <to>
#
# `--exe` is for a Windows build, whose helpers end in `.exe`. A POSIX `sh` script that runs on any system, so the packaging
# scripts and their tests share it; no `install -D` (BSD install, macOS).
set -eu

exe=""
if [ "${1:-}" = --exe ]; then
  exe=.exe
  shift
fi
[ $# -eq 2 ] || { echo "usage: ship-helpers.sh [--exe] <from> <to>" >&2; exit 2; }
from=$1
to=$2
[ -d "$from" ] || { echo "ship-helpers.sh: no folder $from" >&2; exit 1; }
mkdir -p "$to"
found=0
for manifest in "$from"/shale-source-*.toml; do
  [ -f "$manifest" ] || continue
  name=$(basename "$manifest" .toml)
  [ -f "$from/$name$exe" ] || { echo "ship-helpers.sh: $manifest has no helper $name$exe beside it" >&2; exit 1; }
  cp "$from/$name$exe" "$to/$name$exe"
  chmod 755 "$to/$name$exe"
  cp "$manifest" "$to/$name.toml"
  chmod 644 "$to/$name.toml"
  # the data folders of the add-on (`<name>.<dir>/`, EXT-272: the template sets of the LaTeX add-on): copied whole, the old copy first
  for data in "$from/$name".*; do
    [ -d "$data" ] || continue
    rm -rf "$to/$(basename "$data")"
    cp -R "$data" "$to/"
  done
  found=$((found + 1))
done
# a helper binary without its manifest is a build that did not run the crate's build step
for helper in "$from"/shale-source-*; do
  [ -f "$helper" ] || continue
  case $helper in
    *.toml | *.d | *.pdb | *.dSYM) continue ;;
  esac
  name=$(basename "$helper" "$exe")
  [ -f "$from/$name.toml" ] || { echo "ship-helpers.sh: $helper has no manifest $name.toml beside it" >&2; exit 1; }
done
[ "$found" -gt 0 ] || { echo "ship-helpers.sh: no add-on helper with a manifest in $from" >&2; exit 1; }
echo "ship-helpers.sh: $found helper(s) copied to $to"
