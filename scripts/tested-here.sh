#!/bin/bash
# The proof that the heavy checks ran on the owner's computer for what a tag holds (FORGE-042, ADR-0094). Forgejo runs only light
# checks; the full one (`scripts/land.sh --check-only --release --all-tests`: every test, every env suite, the coverage) records the
# tree it passed in `<git dir>/land/passed-trees.tsv` (FORGE-034) and `coverage-passed.tsv` (DEV-128). Run in the repository.
#
#   scripts/tested-here.sh message <commit>   what the release scripts put into the annotated tag: the newest commit in the history of
#                                             <commit> whose tree passed in full; exit 1 when there is none, or when something else
#                                             than the files the tag script writes changed since then
#   scripts/tested-here.sh check <tag>        the Forgejo job `tested-here`: the tag names a tested commit, it is an ancestor, and only
#                                             those files differ. No record is read: it exists only on the computer that tagged
#
# TESTED_TREES names another record file (the tests).
set -euo pipefail
LIB_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
FULL="scripts/land.sh --check-only --release --all-tests <branch>"

die() { echo "tested-here.sh: $*" >&2; exit 1; }
RAW="" # the list of changed files, removed on every way out
trap 'rm -f "$RAW"' EXIT

# a file that holds the version of Shale (release-lib.sh set_version), without that version
normalised() { # <commit> <path>
  case $2 in
    Cargo.lock) git show "$1:$2" | awk '/^name = "shale(-[^"]*)?"$/ { on = 1; print; next } on && /^version = "[^"]*"$/ { print "version = \"0\""; on = 0; next } { print }' ;;
    *) git show "$1:$2" | sed '0,/^version = "[^"]*"$/s//version = "0"/' ;;
  esac
}

# only_ids_added <tested> <tagged> <path>: the released shape ids (released-shape-ids.sh, SHAPE-004). A release adds ids and writes
# its version into the `# released with:` line; no other line is removed, changed or added
only_ids_added() {
  local old new bad
  old=$(git show "$1:$3") || die "git show of $3 at ${1:0:12} failed, nothing was checked"
  new=$(git show "$2:$3") || die "git show of $3 at ${2:0:12} failed, nothing was checked"
  bad=$(awk 'NR == FNR { new[$0]; next } !/^# released with: / && !($0 in new) { print; exit }' <(printf '%s\n' "$new") <(printf '%s\n' "$old")) \
    || die "awk failed, nothing was checked"
  [ -z "$bad" ] || die "$3 changed since the tested commit ${1:0:12}: \"$bad\" was removed or changed, a release only adds ids"
  bad=$(awk 'NR == FNR { old[$0]; next } !($0 in old) && !/^[a-z0-9\/-]+$/ && !/^# released with: [0-9]+\.[0-9]+\.[0-9]+$/ { print; exit }' \
    <(printf '%s\n' "$old") <(printf '%s\n' "$new")) || die "awk failed, nothing was checked"
  [ -z "$bad" ] || die "$3 changed since the tested commit ${1:0:12}: \"$bad\" was added and is no shape id"
  command grep -q '^# released with: ' <<< "$new" || die "$3 changed since the tested commit ${1:0:12}: the \"# released with:\" line is gone"
}

# owner_accepted <tested> <tagged> <path>: the one exception (owner, 1 Jan 2027, #1962): zbus 5.19.2 -> 5.19.3 (RUSTSEC-2026-0752) came after
# the full check of 0.10.0 without another one. It holds only for that tested tree, for exactly these two packages and for the files of this rule
ACCEPTED_TREE=94c83a07edc69cc8a9c9786c0fd84b05ece1603f
owner_accepted() {
  local want have
  [ "$(git rev-parse "$1^{tree}")" = "$ACCEPTED_TREE" ] || return 1
  case $3 in
    scripts/tested-here.sh | scripts/test-tested-here.sh | docs/spec/engineering.md) return 0 ;;
    Cargo.lock)
      want=$(normalised "$1" "$3" | sed -e '/^name = "zbus\(_macros\)\?"$/{n;s/"5\.19\.2"/"5.19.3"/}' \
        -e 's/ab2f4ff70bd33dde7eeb4f4cc8d227d919fdbb45227c26ea72e4e343fb9ffd7b/02fe17943936ef422f1e867126531aff27e0380c0d7e4485deb083601536085b/' \
        -e 's/c7c03dd632319a517712c52b4839b3ea69b4fe702dc4d695886db808dc5307bd/3d49a8f2c32a21402df58d0ac294716baf057c957baddef07664074211a2c7cf/') || return 1
      have=$(normalised "$2" "$3") || return 1
      [ -n "$want" ] && [ "$want" = "$have" ] ;;
    *) return 1 ;;
  esac
}

# only_tag_script_changes <tested> <tagged>: names the first file that the tag script (or the landing) does not write
only_tag_script_changes() {
  local meta path _old mode status before after
  # a file, not `< <(…)`: a git that fails there would read as "no difference"
  RAW=$(mktemp) || die "mktemp failed"
  git diff --raw -z --no-renames "$1" "$2" > "$RAW" || die "git diff --raw failed, nothing was checked"
  while IFS= read -r -d '' meta && IFS= read -r -d '' path; do
    read -r _old mode _ _ status <<< "$meta"
    if [ "$mode" != 120000 ] && [ "$status" = M ] && owner_accepted "$1" "$2" "$path"; then
      echo "$path: accepted by the owner for this tested state (#1962)" >&2
      continue
    fi
    case $mode in 100644 | 000000) ;; *) die "$path is not a plain file in $2" ;; esac
    if [[ $path == Cargo.toml || $path == Cargo.lock || $path =~ ^crates/[^/]+/manifest\.toml$ ]]; then
      before="" after=""
      if [ "$status" = M ]; then
        # two failed reads would be "" = "": look at each
        before=$(normalised "$1" "$path") || die "git show of $path at ${1:0:12} failed, nothing was checked"
        after=$(normalised "$2" "$path") || die "git show of $path at ${2:0:12} failed, nothing was checked"
      fi
      [ "$status" = M ] && [ "$before" = "$after" ] \
        || die "$path changed in more than the version of Shale since the tested commit ${1:0:12}"
    elif [[ $path == crates/shale-addon-drawio/shapes/released-ids.txt ]]; then
      [ "$status" = M ] || die "$path was added or removed since the tested commit ${1:0:12}: a release only adds ids to it"
      only_ids_added "$1" "$2" "$path"
    elif [[ $path =~ ^docs/changelog-pending/[^/]+\.md$ ]]; then
      [ "$status" = D ] || die "$path changed since the tested commit ${1:0:12}: a tag only removes pending entries"
    else
      case $path in
        CHANGELOG.md | docs/loc-report.md | docs/loc-history.svg | docs/loc-history.tsv | docs/loc-features.tsv) ;;
        docs/size-report.md | docs/size-pie.svg | docs/size-history.svg | docs/size-history.tsv | docs/size-programs.tsv) ;;
        docs/perf/index.html | docs/perf/results/v*.json | docs/perf/results-worst/v*.json | docs/perf/compare/v*) ;;
        *) die "$path changed since the tested commit ${1:0:12}: it was not tested in this form" ;;
      esac
    fi
  done < "$RAW"
}

message() { # <commit>
  local commit records found tested tree when out
  commit=$(git rev-parse --verify -q "$1^{commit}") || die "no commit $1"
  records=${TESTED_TREES:-$(git rev-parse --path-format=absolute --git-common-dir)/land/passed-trees.tsv} || die "git rev-parse --git-common-dir failed"
  [ -s "$records" ] || die "no full check is recorded ($records): run $FULL"
  # columns: tree, release, env suites, time, branch, merged commit, coverage (yes|skip), all tests
  found=$(git log -n 1000 --format='%H %T' "$commit" | awk -v f="$records" '
    BEGIN { while ((getline l < f) > 0) { split(l, c, "\t"); if (c[2] == "yes" && c[3] == "yes" && c[7] != "skip" && c[8] == "yes") at[c[1]] = c[4] } }
    ($2 in at) && !done { print $1, $2, at[$2]; done = 1 }') || die "git log failed, nothing was checked"
  [ -n "$found" ] || die "no commit in the history of ${commit:0:12} passed a full check: run $FULL"
  read -r tested tree when <<< "$found"
  only_tag_script_changes "$tested" "$commit"
  out=$(bash "$LIB_DIR/coverage-check.sh" passed "$tested") || die "$out"
  [[ $out =~ :\ ([0-9.]+)\ %\ \(limit\ ([0-9.]+)\ %\) ]] || die "the coverage record could not be read: $out"
  printf 'Tested-Commit: %s\nTested-Tree: %s\nTested-At: %s\nTested: release, all tests, env suites, coverage\nCoverage: %s %% (limit %s %%)\n' \
    "$tested" "$tree" "$(date -u -d "@$when" +%Y-%m-%dT%H:%M:%SZ)" "${BASH_REMATCH[1]}" "${BASH_REMATCH[2]}"
}

check() { # <tag>
  local tag=$1 body commit tested tree
  [ "$(git cat-file -t "refs/tags/$tag" 2>/dev/null)" = tag ] || die "$tag is not an annotated tag: it names no tested commit"
  body=$(git cat-file tag "refs/tags/$tag") || die "git cat-file failed, nothing was checked"
  tested=$(sed -n 's/^Tested-Commit: \([0-9a-f]\{40\}\)$/\1/p' <<< "$body")
  [[ $tested =~ ^[0-9a-f]{40}$ ]] || die "$tag has no record of a full check (no single Tested-Commit line): it was not made by make-tag.sh or make-release.sh"
  for line in Tested-Tree Tested-At Tested Coverage; do
    command grep -q "^$line: ." <<< "$body" || die "$tag: the record has no $line line"
  done
  commit=$(git rev-parse "refs/tags/$tag^{commit}") || die "git rev-parse of $tag failed, nothing was checked"
  git merge-base --is-ancestor "$tested" "$commit" 2>/dev/null || die "the tested commit $tested is not an ancestor of $tag"
  tree=$(sed -n 's/^Tested-Tree: //p' <<< "$body")
  [ "$(git rev-parse "$tested^{tree}")" = "$tree" ] || die "$tag: the recorded tree is not the tree of $tested"
  only_tag_script_changes "$tested" "$commit"
  echo "$tag: ${tested:0:12} passed the full check on the owner's computer; since then only the files of the tag script changed"
}

case ${1:-} in
  message) message "${2:?a commit}" ;;
  check) check "${2:?a tag}" ;;
  *) echo "usage: scripts/tested-here.sh message <commit> | check <tag>" >&2; exit 2 ;;
esac
