#!/bin/bash
# The released ids of the shipped shape sets (SHAPE-004, #1912): crates/shale-addon-drawio/shapes/released-ids.txt. A drawing holds the
# id of a shape, so an id that was in a release stays in this list, and the check of the shipped sets (SHAPE-028) wants it to be a shape
# or an alias still. Ids are only added. make-release.sh writes it into the release commit; tested-here.sh knows that change. Linux only,
# like the release scripts.
#
#   scripts/released-shape-ids.sh list              in the root of the work tree: the ids of the shape files as the loader makes them
#                                                   (<set>/<family>/<shape>), sorted
#   scripts/released-shape-ids.sh write <version>   the list becomes its ids and those of the files, `# released with: <version>`
#   scripts/released-shape-ids.sh added <ref>       how many ids a release of <ref> would add to its list; changes nothing (--dry-run)
#
# `write` and `added` refuse, with nothing changed: no shape found, a list that is missing or cannot be read, a name outside a-z0-9-/,
# a list that lost an id of the list of the newest release tag, and a git call that fails.
set -euo pipefail
export LC_ALL=C

SHAPES=crates/shale-addon-drawio/shapes
LIST=$SHAPES/released-ids.txt
WORK="" # a folder for the working files, and the new list beside the old one: both removed on every way out
NEW=""
trap '[ -z "$WORK" ] || rm -rf "$WORK"; [ -z "$NEW" ] || rm -f "$NEW"' EXIT

die() { echo "released-shape-ids.sh: $*" >&2; exit 1; }

# the paths below $SHAPES on stdin → the ids of the shapes: what the loader reads (shapes/load.rs), so set.toml (one level up),
# family.toml, hidden names and folders further down are no shapes
ids_of() { awk -F/ 'NF == 3 && $3 ~ /\.toml$/ && $3 != "family.toml" && !/(^|\/)\./ { sub(/\.toml$/, ""); print }'; }

paths_in_tree() { find "$SHAPES" -mindepth 3 -maxdepth 3 -type f -printf '%P\n'; }

# the ids of a list: without comments, empty lines, spaces and the CR of a Windows checkout
ids_in_list() { sed -e 's/^[[:space:]]*//' -e 's/[[:space:]]*$//' -e '/^$/d' -e '/^#/d' "$1"; }

check_names() { # <file of ids> <where they come from>
  local bad
  bad=$(awk '!/^[a-z0-9\/-]+$/ { print; exit }' "$1") || die "awk failed, nothing was changed"
  [ -z "$bad" ] || die "$2 has a name outside a-z0-9-/: $bad"
}

# no id of the list of the newest release tag may be gone from the list in $WORK/listed; a tag from before the list existed has none
check_lost() {
  local tags newest there lost
  tags=$(git tag --list 'v*') || die "git tag failed, nothing was changed"
  newest=$(sed -n 's/^v\([0-9][0-9]*\.[0-9][0-9]*\.[0-9][0-9]*\)$/\1/p' <<< "$tags" | sort -t. -k1,1n -k2,2n -k3,3n | tail -n 1)
  [ -n "$newest" ] || return 0
  # an empty answer is "not there"; a failed call is not
  there=$(git ls-tree --name-only "refs/tags/v$newest" -- "$LIST") || die "git ls-tree of v$newest failed, nothing was changed"
  [ -n "$there" ] || return 0
  git show "refs/tags/v$newest:$LIST" > "$WORK/tag" || die "git show of $LIST at v$newest failed, nothing was changed"
  ids_in_list "$WORK/tag" | sort -u > "$WORK/released"
  lost=$(comm -23 "$WORK/released" "$WORK/listed") || die "comm failed, nothing was changed"
  [ -z "$lost" ] || die "$LIST lost ids that v$newest released: $(tr '\n' ' ' <<< "$lost")"
}

# $WORK/paths (the shape files) and $WORK/list (the list as it is) → $WORK/files, $WORK/listed, and every refusal
gather() {
  ids_of < "$WORK/paths" | sort -u > "$WORK/files"
  tr -d '\r' < "$WORK/list" > "$WORK/unix"
  ids_in_list "$WORK/unix" | sort -u > "$WORK/listed"
  [ -s "$WORK/files" ] || die "no shapes found below $SHAPES"
  check_names "$WORK/files" "$SHAPES"
  check_names "$WORK/listed" "$LIST"
  check_lost
}

to_root() {
  local top
  top=$(git rev-parse --show-toplevel) || die "not in a work tree"
  cd "$top" || die "cannot enter $top"
  WORK=$(mktemp -d) || die "mktemp failed"
}

write() { # <version>
  [[ $1 =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "$1 is not the version of a release (x.y.z)"
  to_root
  [ -f "$LIST" ] && [ -r "$LIST" ] || die "$LIST is missing or cannot be read"
  cat -- "$LIST" > "$WORK/list" || die "$LIST cannot be read"
  paths_in_tree > "$WORK/paths" || die "find failed, nothing was changed"
  gather
  NEW=$(mktemp "$LIST.XXXXXX") || die "mktemp failed"
  {
    # the comment head stays as it is: tested-here.sh refuses a removed or changed line
    sed -n -e '/^# released with:/d' -e '/^#/p' "$WORK/unix"
    echo "# released with: $1"
    sort -u "$WORK/files" "$WORK/listed"
  } > "$NEW"
  chmod 644 "$NEW"
  mv -f -- "$NEW" "$LIST"
  NEW=""
  echo "released shape ids: $(comm -23 "$WORK/files" "$WORK/listed" | wc -l) added to $LIST"
}

added() { # <ref>
  local there
  to_root
  there=$(git ls-tree --name-only "$1" -- "$LIST") || die "git ls-tree of $1 failed"
  [ -n "$there" ] || die "$LIST is missing in $1"
  git show "$1:$LIST" > "$WORK/list" || die "git show of $LIST at $1 failed"
  git -c core.quotepath=off ls-tree -r --name-only "$1" -- "$SHAPES" > "$WORK/all" || die "git ls-tree of $1 failed"
  sed -n "s|^$SHAPES/||p" "$WORK/all" > "$WORK/paths"
  gather
  echo "released shape ids: $(comm -23 "$WORK/files" "$WORK/listed" | wc -l) would be added to $LIST"
}

case ${1:-} in
  list) paths_in_tree | ids_of | sort -u ;;
  write) write "${2:?a version}" ;;
  added) added "${2:?a commit}" ;;
  *) echo "usage: scripts/released-shape-ids.sh list | write <version> | added <ref>" >&2; exit 2 ;;
esac
