#!/bin/bash
# The checks of scripts/released-shape-ids.sh (SHAPE-004, #1912) on a small repository of its own.
#   bash scripts/test-released-shape-ids.sh
set -u
SRC="$(cd "$(dirname "$0")" && pwd)/released-shape-ids.sh"
W=$(mktemp -d)
trap 'rm -rf "$W"' EXIT
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.com GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.com
S=crates/shale-addon-drawio/shapes
L=$S/released-ids.txt
mkdir -p "$W/repo/$S/it/net/deeper"
cd "$W/repo" || exit 1
git init -q -b main
printf 'x\n' > "$S/it/set.toml"
printf 'x\n' > "$S/it/net/family.toml"
printf 'x\n' > "$S/it/net/switch.toml"
printf 'x\n' > "$S/it/net/router.toml"
printf 'x\n' > "$S/it/net/.hidden.toml"
printf 'x\n' > "$S/it/net/deeper/far.toml"
printf '# the head\r\n# released with: none\r\n' > "$L"
git add -A && git commit -qm start && git tag -a v0.1.0 -m x

N=0; FAILED=0
check() { # <name> <condition>
  N=$((N + 1))
  if eval "$2"; then echo "ok $N - shape_004: $1"; else echo "not ok $N - shape_004: $1: $OUT"; FAILED=1; fi
}
OUT=""
run() { OUT=$(bash "$SRC" "$@" 2>&1); RC=$?; }
want() { printf '# the head\n# released with: %s\n' "$1"; shift; printf '%s\n' "$@"; }
# refused with <text>, the list as it was and nothing left beside it
refused() { # <name> <text> <args…>
  local name=$1 text=$2 before
  shift 2
  before=$(cat "$L" 2>/dev/null; ls "$S")
  run "$@"
  check "$name" '[ "$RC" = 1 ] && command grep -Fq -- "$text" <<< "$OUT" && [ "$(cat "$L" 2>/dev/null; ls "$S")" = "$before" ]'
}

# the break: take `$3 != "family.toml"`, `NF == 3` or the test for hidden names out of `ids_of`
run list
check "list: the shapes alone, sorted" '[ "$RC" = 0 ] && [ "$OUT" = "$(printf "it/net/router\nit/net/switch")" ]'
# the break: let `added` write the list
run added HEAD
check "added says how many ids a release would add" '[ "$RC" = 0 ] && command grep -Fq "2 would be added" <<< "$OUT"'
check "...and changes nothing" '[ -z "$(git status --porcelain)" ]'
# the break: write `sort -u "$WORK/files"` alone without the header lines
run write 0.2.0
check "the first release writes all ids, the head kept, the version named" '[ "$RC" = 0 ] && [ "$(cat "$L")" = "$(want 0.2.0 it/net/router it/net/switch)" ]'
check "...the file is readable by all" '[ "$(stat -c %a "$L")" = 644 ]'
git add -A && git commit -qm "release 0.2.0" && git tag -a v0.2.0 -m x

# a later release: the switch is renamed and keeps its id, a camera is new
git mv "$S/it/net/switch.toml" "$S/it/net/switch-24.toml"
printf 'x\n' > "$S/it/net/camera.toml"
git add -A && git commit -qm change
# the break: write `sort -u "$WORK/files"` without "$WORK/listed"
run write 0.3.0
check "a later release adds the new ids and keeps the one whose shape became an alias" '[ "$RC" = 0 ] && [ "$(cat "$L")" = "$(want 0.3.0 it/net/camera it/net/router it/net/switch it/net/switch-24)" ]'
git checkout -q -- "$L"

# the break: take `check_lost` out of `gather`
sed -i '/^it\/net\/router$/d' "$L"
refused "a list that lost a released id is refused and the id named" "lost ids that v0.2.0 released: it/net/router" write 0.3.0
git checkout -q -- "$L"
# the break: take `[ -n "$there" ] || return 0` out of `check_lost`
git tag -d v0.2.0 >/dev/null
git rm -q "$L" && git commit -qm "no list" && git tag -a v0.2.0 -m x
git revert -n HEAD >/dev/null && git commit -qm "list again"
run write 0.3.0
check "a release tag from before the list existed is fine" '[ "$RC" = 0 ]'
git checkout -q -- "$L"

# the break: take `|| die` off the git call named here
REAL_GIT=$(command -v git)
mkdir "$W/stub"
printf '#!/bin/sh\ncase " $* " in ${BREAK_GIT:-}) echo "fatal: broken for the test" >&2; exit 128 ;; esac\nexec "%s" "$@"\n' "$REAL_GIT" > "$W/stub/git"
chmod +x "$W/stub/git"
git tag -d v0.2.0 >/dev/null && git tag -a v0.2.0 -m x
OLD_PATH=$PATH
export PATH="$W/stub:$PATH"
export BREAK_GIT='* tag --list *'
refused "a failing git tag stops it" "git tag failed" write 0.3.0
export BREAK_GIT='* ls-tree --name-only refs/tags/*'
refused "a failing git ls-tree of the tag is no missing list" "git ls-tree of v0.2.0 failed" write 0.3.0
export BREAK_GIT='* show refs/tags/*'
refused "a failing git show of the tag's list stops it" "at v0.2.0 failed" write 0.3.0
export PATH=$OLD_PATH
unset BREAK_GIT

# the break: take the matching line of `gather` or `write` out
printf 'x\n' > "$S/it/net/Bad_Name.toml"
refused "a shape file with another character is refused" "has a name outside a-z0-9-/: it/net/Bad_Name" write 0.3.0
rm "$S/it/net/Bad_Name.toml"
printf 'it/net/a b\n' >> "$L"
refused "an id of the list with another character is refused" "has a name outside a-z0-9-/: it/net/a b" write 0.3.0
git checkout -q -- "$L"
refused "a pre-release is not the version of a release" "is not the version of a release" write 0.3.0-rc.1
mv "$L" "$W/list"
refused "a missing list is refused and not made" "is missing or cannot be read" write 0.3.0
mkdir "$L"
refused "a list that cannot be read is refused" "is missing or cannot be read" write 0.3.0
rmdir "$L"
mv "$W/list" "$L"
find "$S" -name '*.toml' ! -name set.toml ! -name family.toml -delete
refused "no shapes at all is refused" "no shapes found" write 0.3.0
git checkout -q -- "$S"

[ "$FAILED" = 0 ] && echo "all $N checks passed"
exit "$FAILED"
