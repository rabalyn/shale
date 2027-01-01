#!/bin/bash
# The checks of scripts/tested-here.sh (FORGE-042) on a small repository of its own, with a stand-in coverage-check.sh.
set -u
SRC="$(cd "$(dirname "$0")" && pwd)/tested-here.sh"
W=$(mktemp -d)
trap 'rm -rf "$W"' EXIT
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.com GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.com
export TESTED_TREES="$W/passed-trees.tsv"
mkdir -p "$W/bin" "$W/repo/src" "$W/repo/docs/changelog-pending" "$W/repo/crates/shale-addon-x"
cp "$SRC" "$W/bin/"
printf '#!/bin/bash\n[ -z "${NO_COVERAGE:-}" ] || { echo "no passed coverage check"; exit 1; }\necho "coverage check passed for this code: 94.50 %% (limit 94.16 %%), 1 min ago"\n' > "$W/bin/coverage-check.sh"
cd "$W/repo" || exit 1
git init -q -b main
printf '[workspace.package]\nversion = "1.0.0"\n' > Cargo.toml
printf '[[package]]\nname = "serde"\nversion = "1.0.0"\n\n[[package]]\nname = "shale"\nversion = "1.0.0"\n' > Cargo.lock
printf 'name = "x"\nversion = "1.0.0"\n' > crates/shale-addon-x/manifest.toml
echo 'fn main() {}' > src/main.rs
echo entry > docs/changelog-pending/I1.md
echo log > CHANGELOG.md
IDS=crates/shale-addon-drawio/shapes/released-ids.txt
mkdir -p "$(dirname "$IDS")"
printf '# head\n# released with: 1.0.0\nit/net/switch\n' > "$IDS"
git add -A && git commit -qm tested
TESTED=$(git rev-parse HEAD)
record() { printf '%s\t%s\t%s\t1800000000\tdev\tabc\t%s\t%s\n' "$(git rev-parse "$TESTED^{tree}")" "$1" "$2" "$3" "$4" > "$TESTED_TREES"; }

N=0; FAILED=0
ok() { N=$((N + 1)); echo "ok $N - forge_042: $1"; }
nok() { N=$((N + 1)); FAILED=1; echo "not ok $N - forge_042: $1: $2"; }
expect() { # <name> <exit status> <text> <command...>
  local name=$1 want=$2 text=$3 out rc=0
  shift 3
  out=$("$@" 2>&1) || rc=$?
  if [ "$rc" = "$want" ] && command grep -Fq -- "$text" <<< "$out"; then ok "$name"; else nok "$name" "exit $rc: $out"; fi
}
T="$W/bin/tested-here.sh"
# a commit on top of the tested one with the given change, tagged with the message of the tested commit
tagged() { # <tag> <shell commands that change files>
  git checkout -q -B "$1" "$TESTED"
  eval "$2"
  git add -A && git commit -qm "$1"
  git tag -a "$1" -m "Shale $1" -m "$MESSAGE"
}

record yes yes yes yes
MESSAGE=$(bash "$T" message "$TESTED")
expect "the message names the tested commit" 0 "Tested-Commit: $TESTED" bash "$T" message "$TESTED"
expect "...its coverage" 0 "Coverage: 94.50 % (limit 94.16 %)" bash "$T" message "$TESTED"

BUMP='sed -i s/1.0.0/1.0.1/ Cargo.toml crates/shale-addon-x/manifest.toml; sed -i "/shale/{n;s/1.0.0/1.0.1/}" Cargo.lock; git rm -q docs/changelog-pending/I1.md; mkdir -p docs; echo new >> CHANGELOG.md; echo loc > docs/loc-report.md; echo loc > docs/loc-features.tsv'
# the break (DEV-245): take docs/loc-features.tsv out of the report files in tested-here.sh
tagged v1 "$BUMP"
expect "the version bump of a tag is allowed" 0 "passed the full check" bash "$T" check v1
expect "...also in the message before the tag" 0 "Tested-Commit: $TESTED" bash "$T" message v1
# the break: take the line with ACCEPTED_TREE out of `owner_accepted`
tagged z1 "mkdir -p scripts; echo x > scripts/tested-here.sh"
expect "the accepted library update (#1962) holds for no other tested state" 1 "scripts/tested-here.sh changed" bash "$T" check z1
# the released shape ids (SHAPE-004): a release adds ids and names its version, nothing else
# the break: take the branch of released-ids.txt out of `only_tag_script_changes`
tagged i1 "$BUMP; sed -i 's/^# released with: .*/# released with: 1.0.1/' $IDS; echo it/net/router >> $IDS"
expect "added shape ids are allowed" 0 "passed the full check" bash "$T" check i1
expect "...also before the tag" 0 "Tested-Commit: $TESTED" bash "$T" message i1
# the break: in `only_ids_added`, take out the first awk (the lines that are gone)
tagged i2 "$BUMP; sed -i '/switch/d' $IDS; echo it/net/router >> $IDS"
expect "a removed shape id is refused and named" 1 '"it/net/switch" was removed or changed' bash "$T" check i2
expect "...already before the tag" 1 "released-ids.txt changed" bash "$T" message i2
tagged i3 "$BUMP; sed -i 's/switch/switch-2/' $IDS"
expect "a changed shape id is refused and named" 1 '"it/net/switch" was removed or changed' bash "$T" check i3
# the break: in `only_ids_added`, take out the second awk (the lines that are new)
tagged i4 "$BUMP; echo '# hello' >> $IDS"
expect "an added line that is no id is refused" 1 '"# hello" was added and is no shape id' bash "$T" check i4
# the break: take the `grep -q '^# released with: '` out of `only_ids_added`
tagged i5 "$BUMP; sed -i '/^# released with/d' $IDS"
expect "a list without its released-with line is refused" 1 'line is gone' bash "$T" check i5
# the break: take `[ "$status" = M ]` of the list out
tagged i6 "$BUMP; git rm -q $IDS"
expect "a removed list is refused" 1 "released-ids.txt was added or removed" bash "$T" check i6
tagged v2 "$BUMP; echo '// more' >> src/main.rs"
expect "a changed source file is refused and named" 1 "src/main.rs changed" bash "$T" check v2
expect "...already before the tag" 1 "src/main.rs changed" bash "$T" message v2
tagged v3 "$BUMP; sed -i '/serde/{n;s/1.0.0/1.0.9/}' Cargo.lock"
expect "a changed dependency in Cargo.lock is refused and named" 1 "Cargo.lock changed in more than the version" bash "$T" check v3
tagged v4 "echo other > docs/changelog-pending/I2.md"
expect "an added pending entry is refused" 1 "docs/changelog-pending/I2.md changed" bash "$T" check v4

git checkout -q --orphan other && git commit -qm other && git tag -a v5 -m "Shale v5" -m "$MESSAGE"
expect "a tested commit that is no ancestor is refused" 1 "is not an ancestor" bash "$T" check v5
git checkout -q refs/heads/v1 && git tag -a v6 -m "Shale v6"
expect "a tag without a record is refused" 1 "has no record of a full check" bash "$T" check v6
git tag v7
expect "a tag that is not annotated is refused" 1 "not an annotated tag" bash "$T" check v7

for weak in "no yes yes yes" "yes no yes yes" "yes yes skip yes" "yes yes yes no"; do
  # shellcheck disable=SC2086
  record $weak
  expect "a check that was not full does not count ($weak)" 1 "passed a full check" bash "$T" message "$TESTED"
done
record yes yes yes yes
# a git call that fails stops the check: a stand-in git, first in PATH, fails only for the calls that match BREAK_GIT
REAL_GIT=$(command -v git)
mkdir "$W/stub"
printf '#!/bin/sh\ncase " $* " in ${BREAK_GIT:-}) echo "fatal: broken for the test" >&2; exit 128 ;; esac\nexec "%s" "$@"\n' "$REAL_GIT" > "$W/stub/git"
chmod +x "$W/stub/git"
broken() { # <name> <pattern> <text> <command...>
  local name=$1 pattern=$2 text=$3
  shift 3
  BREAK_GIT=$pattern PATH="$W/stub:$PATH" expect "$name" 1 "$text" "$@"
}
BREAK_GIT="" PATH="$W/stub:$PATH" expect "the stand-in git passes through" 0 "passed the full check" bash "$T" check v1
# the break: read `git diff --raw` through `< <(…)` again
broken "a failing git diff --raw stops the check" '* diff --raw *' "git diff --raw failed" bash "$T" check v1
# the break: compare the two `$(normalised …)` in the `[ ]` again
V1=$(git rev-parse 'refs/tags/v1^{commit}')
broken "a failing git show of the tested version file stops the check" "* show $TESTED:Cargo.toml " "git show of Cargo.toml at ${TESTED:0:12} failed" bash "$T" check v1
broken "a failing git show of the tagged version file stops the check" "* show $V1:Cargo.toml " "git show of Cargo.toml at ${V1:0:12} failed" bash "$T" check v1
I1=$(git rev-parse 'refs/tags/i1^{commit}')
# the break: take `|| die` off the `git show` calls of `only_ids_added`
broken "a failing git show of the tested id list stops the check" "* show $TESTED:$IDS " "git show of $IDS at ${TESTED:0:12} failed" bash "$T" check i1
broken "a failing git show of the tagged id list stops the check" "* show $I1:$IDS " "git show of $IDS at ${I1:0:12} failed" bash "$T" check i1
tagged v8 "$BUMP; echo 'edition = \"2024\"' >> Cargo.toml"
expect "more than the version in Cargo.toml is refused" 1 "Cargo.toml changed in more than the version" bash "$T" check v8
broken "...also when both reads fail" '* show *:Cargo.toml ' "git show of Cargo.toml" bash "$T" check v8
# the break: take `|| die` off the `found=` line
broken "a failing git log is named" '* log -n 1000 *' "git log failed" bash "$T" message "$TESTED"
# the break: take `|| die` off the `records=` line
TESTED_TREES="" broken "a failing git rev-parse of the git folder is named" '* --git-common-dir *' "git rev-parse --git-common-dir failed" bash "$T" message "$TESTED"
# the break: take `|| die` off the `body=` line
broken "a failing git cat-file of the tag is named" '* cat-file tag *' "git cat-file failed" bash "$T" check v1
# the break: take `|| die` off the `commit=` line of check()
broken "a failing git rev-parse of the tag is named" '* rev-parse refs/tags/v1^{commit} ' "git rev-parse of v1 failed" bash "$T" check v1
NO_COVERAGE=1 expect "without a coverage record there is no message" 1 "no passed coverage check" bash "$T" message "$TESTED"
rm "$TESTED_TREES"
expect "without any record there is no message" 1 "no full check is recorded" bash "$T" message "$TESTED"
exit "$FAILED"
