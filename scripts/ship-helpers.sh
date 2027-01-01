#!/bin/sh
# Copies the first-party add-on helpers of a build next to the program they ship with (EXT-106, EXT-083): every
# `shale-source-<id>` (`shale-source-<id>.exe` with --exe) of <from> that has its manifest `shale-source-<id>.toml` beside it
# (the crate's build puts that file next to the helper, crates/shale-addon-<id>/build.rs), together with that manifest, the data folders
# `shale-source-<id>.<dir>/` (EXT-272, the language files of EXT-581 among them) and the data files `shale-source-<id>.<file>.json` and
# `.txt` (an icon pack and its licences, EXT-572) beside them, into <to>.
# The host reads the manifest from there, so a helper without one is an error, and so is a build with no helper at all.
# What a manifest names must be in <from>, and a file not empty: the language files of `languages`, the `file` and `licences` of
# `[icon_pack]` and the folder of `[catalogue]`'s `dir`. This is checked before the helper is copied; a name that is not a plain
# file name in quotes, or one of these tables written inline or with dotted keys, is an error too.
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

# What the manifest $1 names beside its helper: a line `f <name>` for a file, `d <name>` for a folder, the names without
# `shale-source-<id>.`. Exit 1 with the line it cannot use.
named() {
  awk -v q="'" '
    function bad() { print; failed = 1; exit 1 }
    function plain(s) { if (s == "" || s == "." || index(s, "..") || s ~ /[\/\\:]/) bad(); return s }
    function blank(s) { sub(/^[ \t]+/, "", s); return s }
    function quoted(s,   c, n) {
      s = blank(s); c = substr(s, 1, 1); s = substr(s, 2); n = index(s, c)
      if ((c != "\"" && c != q) || !n || substr(s, n + 1) !~ /^[ \t]*(#.*)?$/) bad()
      return plain(substr(s, 1, n - 1))
    }
    # one line of the array of `languages`, which may span several
    function tags(s,   c, n) {
      while (s != "") {
        c = substr(s, 1, 1); s = substr(s, 2)
        if (c == "\"" || c == q) {
          n = index(s, c); if (!n) bad()
          print "f i18n/" plain(substr(s, 1, n - 1)) ".ftl"; s = substr(s, n + 1)
        } else if (c == "]") { list = 0; return }
        else if (c == "#") return
        else if (c !~ /[ \t,]/) bad()
      }
    }
    { sub(/\r$/, "") }
    list { tags($0); next }
    /^[ \t]*\[/ { table = $0; sub(/#.*/, "", table); gsub(/[][ \t"]/, "", table); gsub(q, "", table); next }
    /^[ \t]*#/ || !index($0, "=") { next }
    { key = substr($0, 1, index($0, "=") - 1); gsub(/[ \t"]/, "", key); gsub(q, "", key); value = substr($0, index($0, "=") + 1) }
    table == "" && key == "languages" { value = blank(value); if (substr(value, 1, 1) != "[") bad(); list = 1; tags(substr(value, 2)); next }
    table == "" && key ~ /^(icon_pack|catalogue)(\.|$)/ { bad() }
    table == "icon_pack" && (key == "file" || key == "licences") { print "f " quoted(value) }
    table == "catalogue" && key == "dir" { print "d " quoted(value) }
    END { if (list && !failed) { print "a languages list without its end"; exit 1 } }
  ' "$1"
}

found=0
for manifest in "$from"/shale-source-*.toml; do
  [ -f "$manifest" ] || continue
  name=$(basename "$manifest" .toml)
  [ -f "$from/$name$exe" ] || { echo "ship-helpers.sh: $manifest has no helper $name$exe beside it" >&2; exit 1; }
  needed=$(named "$manifest") || { echo "ship-helpers.sh: $manifest: cannot use the name in: $(printf '%s\n' "$needed" | tail -n 1)" >&2; exit 1; }
  while read -r kind part; do
    [ -n "$kind" ] || continue
    if [ "$kind" = d ]; then
      [ -d "$from/$name.$part" ]
    else
      [ -f "$from/$name.$part" ] && [ -s "$from/$name.$part" ]
    fi || { echo "ship-helpers.sh: $manifest names $name.$part, which is missing or empty in $from" >&2; exit 1; }
  done <<EOF
$needed
EOF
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
  # the data files of the add-on, never executable
  for data in "$from/$name".*.json "$from/$name".*.txt; do
    [ -f "$data" ] || continue
    cp "$data" "$to/$(basename "$data")"
    chmod 644 "$to/$(basename "$data")"
  done
  found=$((found + 1))
done
# a helper binary without its manifest is a build that did not run the crate's build step
for helper in "$from"/shale-source-*; do
  [ -f "$helper" ] || continue
  case $helper in
    *.toml | *.json | *.txt | *.d | *.pdb | *.dSYM) continue ;;
  esac
  name=$(basename "$helper" "$exe")
  [ -f "$from/$name.toml" ] || { echo "ship-helpers.sh: $helper has no manifest $name.toml beside it" >&2; exit 1; }
done
[ "$found" -gt 0 ] || { echo "ship-helpers.sh: no add-on helper with a manifest in $from" >&2; exit 1; }
echo "ship-helpers.sh: $found helper(s) copied to $to"
