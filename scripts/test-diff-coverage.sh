#!/bin/bash
# Tests scripts/diff-coverage.sh (spec DEV-098, #882) on a throwaway repository and a tiny lcov file: added, changed, removed
# and renamed files, a file lcov does not list, lines without a record, a file outside src/.
#   bash scripts/test-diff-coverage.sh
set -u
SCRIPT="$(cd "$(dirname "$0")" && pwd)/diff-coverage.sh"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
FAILED=0
N=0
check() { # check <name> <command>
  N=$((N + 1))
  if eval "$2"; then echo "ok $N - $1"; else echo "not ok $N - $1"; FAILED=1; fi
}
export GIT_CONFIG_GLOBAL="$TMP/gitconfig"
git config --global user.email t@example.com
git config --global user.name test
git config --global commit.gpgsign false
git init -q "$TMP/repo"
cd "$TMP/repo" || exit 1
mkdir -p src/sub
seq 1 10 | sed 's/^/old /' > src/changed.rs
seq 1 6 | sed 's/^/gone /' > src/removed.rs
seq 1 6 | sed 's/^/ren /' > src/before.rs
printf 'x\n' > src/other.rs
git add -A && git commit -q -m base
BASE=$(git rev-parse HEAD)
# changed.rs: lines 3 and 7 changed, a line added at the end (11); added.rs new (4 lines); removed.rs deleted;
# before.rs renamed to sub/after.rs with line 2 changed; unlisted.rs new, not in lcov; notes.txt outside src/
sed -i -e '3s/.*/new 3/' -e '7s/.*/new 7/' src/changed.rs
echo "new 11" >> src/changed.rs
printf 'a\nb\nc\nd\n' > src/added.rs
git rm -q src/removed.rs
git mv src/before.rs src/sub/after.rs
sed -i '2s/.*/ren changed/' src/sub/after.rs
printf 'u\n' > src/unlisted.rs
printf 'n\n' > notes.txt
git add -A && git commit -q -m change

cat > "$TMP/lcov.info" <<LCOV
TN:
SF:/somewhere/else/src/changed.rs
DA:1,5
DA:3,0
DA:7,2
DA:11,0
end_of_record
SF:$TMP/repo/src/added.rs
DA:1,1
DA:2,0
DA:3,0
DA:4,0
end_of_record
SF:/build/src/sub/after.rs
DA:1,1
DA:2,0
DA:3,1
end_of_record
SF:/build/src/other.rs
DA:1,0
end_of_record
LCOV
OUT=$(bash "$SCRIPT" "$TMP/lcov.info" "$BASE" HEAD 2>&1); RC=$?
echo "$OUT" | sed 's/^/# /'
check "dev_098: the exit status is 0 although lines were not run" '[ "$RC" = 0 ]'
check "dev_098: a changed file lists its changed lines without a hit" 'echo "$OUT" | grep -Fq "src/changed.rs: 3, 11 (2 of 3)"'
check "dev_098: an added file lists its lines without a hit, as a range" 'echo "$OUT" | grep -Fq "src/added.rs: 2-4 (3 of 4)"'
check "dev_098: a renamed file is read under its new name, only its changed line counts" 'echo "$OUT" | grep -Fq "src/sub/after.rs: 2 (1 of 1)"'
check "dev_098: a file the change did not touch is not listed, though lcov has a miss there" '! echo "$OUT" | grep -Fq "other.rs"'
check "dev_098: a deleted file adds nothing" '! echo "$OUT" | grep -Fq "removed.rs"'
check "dev_098: a changed file lcov does not list is named as without data" 'echo "$OUT" | grep -Fq "no coverage data" && echo "$OUT" | grep -Fq "src/unlisted.rs"'
check "dev_098: a file outside src/ is ignored" '! echo "$OUT" | grep -Fq "notes.txt"'
check "dev_098: the total counts only measured lines" 'echo "$OUT" | grep -Fq "6 of 8 new or changed measured lines"'
OUT=$(bash "$SCRIPT" "$TMP/lcov.info" "$BASE" "$BASE" 2>&1); RC=$?
check "dev_098: an empty diff reports 0 of 0" '[ "$RC" = 0 ] && echo "$OUT" | grep -Fq "0 of 0"'
OUT=$(bash "$SCRIPT" "$TMP/missing.info" "$BASE" 2>&1); RC=$?
check "dev_098: a missing lcov file is a usage error (2)" '[ "$RC" = 2 ]'
OUT=$(bash "$SCRIPT" 2>&1); RC=$?
check "dev_098: no arguments is a usage error (2)" '[ "$RC" = 2 ]'

[ "$FAILED" = 0 ] && echo "all passed" || { echo "FAILED"; exit 1; }
