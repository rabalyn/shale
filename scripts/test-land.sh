#!/bin/bash
# Tests scripts/land.sh on a throwaway remote and clone (spec FORGE-011). The cargo checks are
# replaced by LAND_CHECK_CMD, so the test is about merging, refusing and pushing.
#   bash scripts/test-land.sh
set -u
# the person's own settings must not leak into the test (DEV-025)
unset SHALE_TEX_MIRROR SHALE_TEX_INSTALL_REPOSITORY SHALE_TEX_ENV_REPOSITORY SHALE_ENV_TESTS_ALL
LAND="$(cd "$(dirname "$0")" && pwd)/land.sh"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
FAILED=0
N=0
export GIT_CONFIG_GLOBAL="$TMP/gitconfig"
git config --global user.email t@example.com
git config --global user.name test
git config --global commit.gpgsign false
git config --global init.defaultBranch main

# the test lock and the build slots are the test's own, not the machine's (FORGE-031)
export SHALE_TEST_LOCK="$TMP/test.lock" SHALE_BUILD_SLOTS_DIR="$TMP/slots"
mkdir -p "$SHALE_BUILD_SLOTS_DIR"

git init -q --bare "$TMP/remote.git"
git clone -q "$TMP/remote.git" "$TMP/work" 2>/dev/null
cd "$TMP/work" || exit 1
printf 'one\n' > a.txt
# the coverage check (DEV-128): the scripts it runs in the merged tree, a baseline, and a stand-in `cargo llvm-cov` that
# answers with the lcov file in FAKE_LCOV (80 % unless a test says otherwise; the limit is 59.50 %) and logs its calls
SRCDIR="$(cd "$(dirname "$LAND")/.." && pwd)"
mkdir -p scripts .forgejo/scripts
cp "$SRCDIR/scripts/coverage-check.sh" scripts/
cp "$SRCDIR/.forgejo/scripts/check-coverage.sh" "$SRCDIR/.forgejo/scripts/test-check-coverage.sh" .forgejo/scripts/
printf '60.00\n' > .forgejo/coverage-baseline
mkdir "$TMP/bin"
cat > "$TMP/bin/cargo" <<'CARGO'
#!/bin/sh
echo "$*" >> "$FAKE_LOG"
[ "$1" = llvm-cov ] || { echo "unexpected cargo $*" >&2; exit 9; }
shift
case "$1" in
  --version) [ -z "${FAKE_NO_LLVMCOV:-}" ] || { echo "error: no such command: llvm-cov" >&2; exit 101; }; echo "cargo-llvm-cov 0.9.1" ;;
  show-env) echo "export CARGO_LLVM_COV_TARGET_DIR=\"${CARGO_TARGET_DIR:-target}\""; echo "export CARGO_TARGET_DIR=\"${CARGO_TARGET_DIR:-target}\"" ;;
  report)
    shift
    out=""
    while [ $# -gt 0 ]; do [ "$1" = --output-path ] && out=$2; shift; done
    if [ -n "$out" ]; then cp "$FAKE_LCOV" "$out"; else echo "table of the coverage per file"; fi ;;
esac
CARGO
chmod +x "$TMP/bin/cargo"
lcov_total() { printf 'SF:src/big.rs\nLF:10000\nLH:%s\nend_of_record\n' "$1" > "$TMP/lcov"; export FAKE_LCOV="$TMP/lcov"; }
lcov_total 8000
export PATH="$TMP/bin:$PATH" FAKE_LOG="$TMP/cargo.log"
: > "$FAKE_LOG"
git add -A && git commit -q -m "Start (Refs #1)" && git push -q origin main

# branch <name> <file> <text>: a branch from main with one commit, pushed
branch() {
  git checkout -q -b "$1" origin/main
  printf '%s\n' "$3" > "$2"
  git add "$2" && git commit -q -m "$1 (Refs #1)"
  git push -q origin "$1"
  git checkout -q --detach
}

# expect <name> <0|1> <needle> <args>…: runs land.sh, checks the exit code and the output
expect() {
  local name=$1 code=$2 needle=$3
  shift 3
  N=$((N + 1))
  OUT=$(bash "$LAND" "$@" 2>&1)
  GOT=$?
  if [ "$GOT" = "$code" ] && printf '%s' "$OUT" | grep -Fq -- "$needle"; then
    echo "ok $N - $name"
  else
    echo "not ok $N - $name (exit $GOT): $OUT"
    FAILED=1
  fi
}
# FORGE-015: the history of landings and the file of the running one
LANDDIR="$TMP/work/.git/land"
last_hist() { tail -n 1 "$LANDDIR/history.tsv"; }
# hist_is <result> <branch> <failed step>: the last line of history.tsv says so (start and end are
# numbers, the load a number or empty) and `current` is gone
hist_is() {
  last_hist | awk -F'\t' -v r="$1" -v b="$2" -v f="$3" '$1 ~ /^[0-9]+$/ && $2 ~ /^[0-9]+$/ && $2 >= $1 && $3 == b && $4 == r && $5 == f && ($6 == "" || $6 ~ /^[0-9.]+$/) { ok = 1 } END { exit !ok }' && [ ! -e "$LANDDIR/current" ] && [ ! -e "$LANDDIR/current.tmp" ]
}
hist_has() { last_hist | awk -F'\t' -v s="$1" '{ for (i = 7; i <= NF; i++) if ($i ~ ("^" s "=[0-9]+$")) ok = 1 } END { exit !ok }'; }
main_is() { git fetch -q origin; [ "$(git rev-parse origin/main)" = "$1" ]; }
check() {
  N=$((N + 1))
  if eval "$2"; then echo "ok $N - $1"; else echo "not ok $N - $1"; FAILED=1; fi
}

# FORGE-011, #451: without cargo-nextest the landing stops at the start, with the install command,
# before it merges or builds anything (the fake cargo knows no `nextest`)
FAKEBIN="$TMP/fakebin"
mkdir -p "$FAKEBIN"
printf '#!/bin/sh\necho "error: no such command: nextest" >&2\nexit 101\n' > "$FAKEBIN/cargo"
chmod +x "$FAKEBIN/cargo"
branch nonextest n.txt n
before=$(git rev-parse origin/main)
PATH="$FAKEBIN:$PATH" expect "forge_011: a missing cargo-nextest stops the landing and names the install command" 2 "cargo install cargo-nextest --locked" nonextest
check "forge_011: a missing cargo-nextest lands nothing and starts no landing" "main_is $before && [ ! -e \"$TMP/work/.git/land/worktree\" ]"

export LAND_CHECK_CMD=true
# the lines-of-code report of DEV-045 is replaced too: it changes nothing unless a test says so
export LAND_REPORT_CMD=true
branch feature-b b.txt b
branch feature-c c.txt c
expect "two branches land in the order given" 0 "landed feature-c" feature-b feature-c
check "history: a landing has its steps, merge and push included" 'hist_is landed feature-c "" && hist_has merge && hist_has push'
check "main holds both, as merge commits" '[ "$(git show origin/main:b.txt)" = b ] && [ "$(git show origin/main:c.txt)" = c ] && git log -1 --format=%s origin/main | grep -Fq "Merge branch '"'"'feature-c'"'"' (landed locally, FORGE-011)"'
expect "a landed branch is not landed twice" 0 "already on origin/main" feature-b
check "history: nothing to land is recorded" 'hist_is nothing feature-b ""'

branch clash-1 a.txt left
git checkout -q -b clash-2 origin/main && printf 'right\n' > a.txt && git commit -qam "clash-2 (Refs #1)" && git checkout -q --detach
expect "the first of two clashing branches lands" 0 "landed clash-1" clash-1
before=$(git rev-parse origin/main)
expect "a conflict is refused and named" 1 "a.txt" clash-2
check "a conflict leaves main as it was" "main_is $before"
check "history: a conflict is recorded" 'hist_is conflict clash-2 "" && hist_has merge'
expect "an unknown name is an error landing" 1 "no branch or commit named nope0" nope0
check "history: an unknown name is recorded as error" 'hist_is error nope0 ""'
export LAND_CHECK_CMD='test -f "$(git rev-parse --path-format=absolute --git-common-dir)/land/current" && test "$CARGO_INCREMENTAL" = 0'
branch running r.txt r
expect "current exists while the checks run, which keep no compiler state (#1850)" 0 "landed running" running
export LAND_CHECK_CMD=true
before=$(git rev-parse origin/main)

branch broken d.txt d
export LAND_CHECK_CMD=false
expect "a failing check pushes nothing" 1 "a check failed for broken" broken
check "main is unchanged after a failing check" "main_is $before"
check "history: a failing check names its step" 'hist_is failed broken false && hist_has false'
# a failing step is not hidden by a passing one after it (the bug that landed a red tree), with or without keep-going
export LAND_CHECK_CMD=$'false\ntrue'
expect "a failing step is not hidden by a passing one after it" 1 "check failed: false" broken
check "main is unchanged after a failing step" "main_is $before"
expect "forge_011: --fail-fast stops at the first failing step" 1 "check failed: false" --fail-fast broken
check "forge_011: --fail-fast: only the steps that ran are recorded" 'hist_is failed broken false && ! hist_has true'

# FORGE-024, #859: every failure in one run. Two failing steps and a passing one between them: all three run,
# the summary names both failed steps with their logs, the failed tests and the failed podman suites
export LAND_CHECK_CMD=$'echo "        FAIL [   0.010s] (1/3) shale::bin/shale mod_a::t_one"; echo "     FAIL [   0.010s] shale::bin/shale mod_b::t_two"; echo "        FAIL [   0.010s] (3/3) shale::bin/shale mod_a::t_one"; false\ntrue\necho "FAILED suites: mail_env tex_install+tex_import" >&2; false'
expect "forge_024: a landing with two failing steps runs every step and reports both" 1 "2 steps, 2 tests, 3 podman suites" broken
check "forge_024: main is unchanged after a landing with several failures" "main_is $before"
failed_step_starts_with() { last_hist | awk -F'\t' -v p="$1" '$4 == "failed" && index($5, p) == 1 { ok = 1 } END { exit !ok }'; }
check "forge_024: the passing step between the failures ran" 'failed_step_starts_with "echo" && hist_has true'
check "forge_024: the summary names both failed steps, each with its log file" '[ "$(printf "%s" "$OUT" | grep -c "failed step: ")" = 2 ] && printf "%s" "$OUT" | grep -Eq "failed step: .*FAILED suites.* \(log: .*/land/logs/03-.*\.log\)"'
check "forge_024: the summary names each failed test once, with the log it was found in" '[ "$(printf "%s" "$OUT" | grep -c "failed test: ")" = 2 ] && printf "%s" "$OUT" | grep -Eq "failed test: shale::bin/shale mod_b::t_two \(log: .*/land/logs/01-"'
check "forge_024: the failed tests, suites and steps are written, each file of the branch" '[ "$(cat "$LANDDIR/failed-tests.txt")" = "# broken
shale::bin/shale mod_a::t_one
shale::bin/shale mod_b::t_two" ] && [ "$(cat "$LANDDIR/failed-suites.txt")" = "# broken
mail_env
tex_install
tex_import" ] && [ "$(sed -n 1p "$LANDDIR/failed-steps.txt")" = "# broken" ] && [ "$(grep -vc "^#" "$LANDDIR/failed-steps.txt")" = 2 ]'
check "forge_024: the log file of a step holds its output" 'grep -Fq "mod_b::t_two" "$LANDDIR"/logs/01-*.log'
export LAND_CHECK_CMD='test -f d.txt'
expect "the checks run in the merged tree" 0 "landed broken" broken

# DEV-098, #882: --coverage-report lists the new lines without a hit and never fails the landing
git checkout -q -b cov1 origin/main
mkdir -p src && printf 'a\nb\nc\nd\n' > src/cov.rs
git add src/cov.rs && git commit -q -m "cov1 (Refs #1)" && git push -q origin cov1 && git checkout -q --detach
export LAND_CHECK_CMD=true
export LAND_COVERAGE_CMD='printf "SF:%s/src/cov.rs\nDA:1,3\nDA:2,0\nDA:3,0\nDA:4,1\nend_of_record\n" "$PWD" > "$LAND_COVERAGE_LCOV"'
expect "dev_098: --coverage-report names the lines of the change that no test ran" 0 "src/cov.rs: 2-3 (2 of 4)" --coverage-report cov1
branch cov2 c2.txt c2
export LAND_COVERAGE_CMD='echo "instrumented run broke" >&2; exit 1'
expect "dev_098: a failing instrumented run does not fail the landing" 0 "landed cov2" --coverage-report cov2
check "dev_098: the failed instrumented run is said, not hidden" 'printf "%s" "$OUT" | grep -Fq "no lcov file was written"'
unset LAND_COVERAGE_CMD

# spec: FORGE-011
# FORGE-011, #1171: the three build folders can be set from outside; a stand-in cargo records the folder it was given
FAKE6="$TMP/fakebin6"
mkdir -p "$FAKE6" "$TMP/ext/t" "$TMP/ext/c" "$TMP/ext/l"
for d in t c l; do echo keep > "$TMP/ext/$d/sentinel"; done
cat > "$FAKE6/cargo" <<'FAKEEND'
#!/bin/sh
case "$1 $2" in "llvm-cov --version") exit 0 ;; esac
case "$1" in
  record) echo "$CARGO_TARGET_DIR" >> "$FAKE_TD_REC" ;;
  llvm-cov) echo "cov $CARGO_TARGET_DIR" >> "$FAKE_TD_REC" ;;
esac
exit 0
FAKEEND
chmod +x "$FAKE6/cargo"
branch tdir1 td1.txt td1
export FAKE_TD_REC="$TMP/td.rec"
: > "$FAKE_TD_REC"
PATH="$FAKE6:$PATH" LAND_CHECK_CMD='cargo record' LAND_TARGET_DIR="$TMP/ext/t" LAND_COV_TARGET_DIR="$TMP/ext/c" LAND_LINT_TARGET_DIR="$TMP/ext/l" expect "forge_011: a landing with the three build folders set from outside passes (#1171)" 0 "landed tdir1" --coverage-report tdir1
check "forge_011: the checks built in LAND_TARGET_DIR, the instrumented run in LAND_COV_TARGET_DIR (#1171)" 'grep -Fxq "$TMP/ext/t" "$FAKE_TD_REC" && grep -Fxq "cov $TMP/ext/c" "$FAKE_TD_REC"'
check "forge_011: nothing in the folders from outside was removed, and the defaults were not made (#1171)" 'for d in t c l; do [ "$(cat "$TMP/ext/$d/sentinel")" = keep ] || exit 1; done; [ ! -e "$LANDDIR/target-cov" ]'
check "forge_011: the lint folder is read from LAND_LINT_TARGET_DIR with the old default (#1171)" 'grep -Fq "CARGO_TARGET_DIR=\"\${LAND_LINT_TARGET_DIR:-\$HOME_DIR/target-lint}\"" "$LAND"'

# DEV-047, #685: the checks see the user's folders of the XDG standard as fresh empty ones, and a
# landing fails when something writes a `shale` folder into them
branch xdg1 x1.txt x1
export LAND_CHECK_CMD='case "$XDG_CONFIG_HOME" in */land/xdg-sandbox/config) ;; *) exit 1;; esac; [ -z "$(find "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_CACHE_HOME" "$XDG_STATE_HOME" -mindepth 1 ! -name containers)" ]'
expect "dev_047: the checks run with empty user folders of their own" 0 "landed xdg1" xdg1
branch xdg2 x2.txt x2
before=$(git rev-parse origin/main)
export LAND_CHECK_CMD='mkdir -p "$XDG_CONFIG_HOME/shale" && echo "vault = \"/tmp/x\"" > "$XDG_CONFIG_HOME/shale/config.toml"'
expect "dev_047: a check that writes the user's settings folder fails the landing" 1 "the tests wrote into the user's own folders" xdg2
check "dev_047: and names what it wrote, and pushes nothing" "main_is $before"
export LAND_CHECK_CMD='mkdir -p "$XDG_DATA_HOME/shale-dev/other"'
expect "dev_047: a folder of another name (shale-dev) is not the app's" 0 "landed xdg2" xdg2
# rootless podman's folders are linked into the sandbox when they exist, and only then
mkdir -p "$TMP/fakehome/.local/share/containers" "$TMP/fakehome/.config/containers"
branch xdg3 x3.txt x3
export LAND_CHECK_CMD='[ "$(readlink "$XDG_DATA_HOME/containers")" = "$FAKEHOME/.local/share/containers" ] && [ "$(readlink "$XDG_CONFIG_HOME/containers")" = "$FAKEHOME/.config/containers" ]'
FAKEHOME="$TMP/fakehome" HOME="$TMP/fakehome" XDG_DATA_HOME= XDG_CONFIG_HOME= expect "dev_047: the podman folders of the real user are linked into the sandbox" 0 "landed xdg3" xdg3
branch xdg4 x4.txt x4
export LAND_CHECK_CMD='[ ! -e "$XDG_DATA_HOME/containers" ] && [ ! -e "$XDG_CONFIG_HOME/containers" ]'
mkdir -p "$TMP/emptyhome"
HOME="$TMP/emptyhome" XDG_DATA_HOME= XDG_CONFIG_HOME= expect "dev_047: without podman folders nothing is linked" 0 "landed xdg4" xdg4
# the temp folders of finished test processes are removed, one of a live process is kept
branch xdg5 x5.txt x5
mkdir -p "$TMP/tmpdir"
export LAND_CHECK_CMD='mkdir -p "$TMPDIR/shale-test-home-2000000000" "$TMPDIR/shale-test-home-2000000000-1" "$TMPDIR/shale-test-home-$LIVE_PID" "$TMPDIR/shale-test-home-$LIVE_PID-1"'
TMPDIR="$TMP/tmpdir" LIVE_PID=$$ expect "dev_047: the landing with test homes in the temp folder lands" 0 "landed xdg5" xdg5
check "dev_047: the test home of a finished process is removed, the one of a live process stays" '[ ! -e "$TMP/tmpdir/shale-test-home-2000000000" ] && [ ! -e "$TMP/tmpdir/shale-test-home-2000000000-1" ] && [ -d "$TMP/tmpdir/shale-test-home-$$" ] && [ -d "$TMP/tmpdir/shale-test-home-$$-1" ]'

# a home whose process is in another PID namespace (its name says a process that `kill -0` does not find) is told by the
# lock the process holds on `.alive` (#808): the locked one stays, the one with a free lock goes
if command -v flock >/dev/null 2>&1; then
  branch xdg6 x6.txt x6
  mkdir -p "$TMP/tmpdir2"
  export LAND_CHECK_CMD='mkdir -p "$TMPDIR/shale-test-home-2000000002-1" "$TMPDIR/shale-test-home-2000000003-1" && : > "$TMPDIR/shale-test-home-2000000002-1/.alive" && : > "$TMPDIR/shale-test-home-2000000003-1/.alive" && { flock "$TMPDIR/shale-test-home-2000000002-1/.alive" sleep 60 >/dev/null 2>&1 & echo $! > "$TMPDIR/holder.pid"; } && sleep 1'
  TMPDIR="$TMP/tmpdir2" expect "dev_047: the landing with a locked and a free test home lands" 0 "landed xdg6" xdg6
  kill "$(cat "$TMP/tmpdir2/holder.pid")" 2>/dev/null
  check "dev_047: the test home whose lock is held stays, the one whose lock is free is removed" '[ -d "$TMP/tmpdir2/shale-test-home-2000000002-1" ] && [ ! -e "$TMP/tmpdir2/shale-test-home-2000000003-1" ]'
fi

export LAND_CHECK_CMD=true
branch moved e.txt e
git checkout -q moved && printf 'e2\n' > e.txt && git commit -qam "moved again (Refs #1)" && git checkout -q --detach
git fetch -q origin
git checkout -q -b diverged origin/main && printf 'x\n' > x.txt && git add x.txt && git commit -qm "x (Refs #1)" && git push -q origin diverged
git reset -q --hard origin/main && printf 'y\n' > y.txt && git add y.txt && git commit -qm "y (Refs #1)" && git checkout -q --detach
expect "of a local branch and its remote copy the newer one lands" 0 "landed moved" moved
check "the local commit that was not pushed is on main" '[ "$(git show origin/main:e.txt)" = e2 ]'
expect "a branch that differs locally and remotely is refused" 1 "have both moved" diverged
expect "an unknown name is refused" 1 "no branch or commit named nope" nope
# the local main follows a landing (ADR-0018): its checkout is fast-forwarded when clean
git worktree add -q "$TMP/main-wt" main 2>/dev/null || git worktree add -q "$TMP/main-wt" -b main origin/main
git -C "$TMP/main-wt" reset -q --hard origin/main
git -C "$TMP/main-wt" reset -q --hard HEAD~1
branch follow f.txt f
expect "a landing fast-forwards the clean checkout of local main" 0 "local main is now" follow
check "the checkout of main has the landed file" '[ "$(cat "$TMP/main-wt/f.txt")" = f ] && [ "$(git rev-parse main)" = "$(git rev-parse origin/main)" ]'
branch dirty g.txt g
printf 'changed\n' > "$TMP/main-wt/a.txt"
mainwas=$(git rev-parse main)
expect "a checkout of main with changes is left and named" 0 "has uncommitted changes" dirty
check "local main did not move, the change is kept" '[ "$(git rev-parse main)" = "$mainwas" ] && [ "$(cat "$TMP/main-wt/a.txt")" = changed ]'
git -C "$TMP/main-wt" checkout -q -- a.txt
git -C "$TMP/main-wt" merge -q --ff-only origin/main
printf 'own\n' > "$TMP/main-wt/own.txt" && git -C "$TMP/main-wt" add own.txt && git -C "$TMP/main-wt" commit -qm "own (Refs #1)"
branch other h.txt h
mainwas=$(git rev-parse main)
expect "a local main with commits of its own is left and named" 0 "has commits that are not on origin/main" other
check "local main keeps its own commit" '[ "$(git rev-parse main)" = "$mainwas" ]'
git worktree remove --force "$TMP/main-wt"
git branch -q -f main origin/main~1
branch nocheckout i.txt i
expect "a local main that is not checked out anywhere moves as a ref" 0 "local main is now" nocheckout
check "the ref of local main is the landed commit" '[ "$(git rev-parse main)" = "$(git rev-parse origin/main)" ]'
check "no landing worktree is left behind" '! git worktree list | grep -Fq land/worktree'

# DEV-045: the lines-of-code report is made on the checked merge, committed on top of it and pushed with it
branch rep1 r1.txt r1
LAND_REPORT_CMD='mkdir -p docs && printf "report of the tree\n" > docs/loc-report.md' expect "dev_045: a changed report is made in the merged tree and committed" 0 "committed the lines-of-code report" rep1
check "dev_045: the report commit is on top of the merge, with its message, and is pushed" '[ "$(git log -1 --format=%s origin/main)" = "no-issue: lines-of-code report for rep1 (DEV-045)" ] && [ "$(git log -1 --format=%s origin/main^)" = "Merge branch '"'"'rep1'"'"' (landed locally, FORGE-011)" ] && [ "$(git log -1 --format=%P origin/main | wc -w)" = 1 ] && [ "$(git show origin/main:r1.txt)" = r1 ] && git show origin/main:docs/loc-report.md | grep -Fq "report of the tree"'
check "dev_045: the report is a step of the landing's record" 'hist_is landed rep1 "" && hist_has "lines-of-code report .DEV-045."'
check "dev_045: the local main follows to the report commit" '[ "$(git rev-parse main)" = "$(git rev-parse origin/main)" ]'
branch rep2 r2.txt r2
before=$(git rev-parse origin/main)
LAND_REPORT_CMD='mkdir -p docs && printf "report of the tree\n" > docs/loc-report.md' expect "dev_045: a report that did not change adds no commit" 0 "nothing to commit" rep2
check "dev_045: the landing of an unchanged report ends in the merge commit" '[ "$(git log -1 --format=%s origin/main)" = "Merge branch '"'"'rep2'"'"' (landed locally, FORGE-011)" ] && [ "$(git log -1 --format=%P origin/main | wc -w)" = 2 ] && git merge-base --is-ancestor "$before" origin/main'
branch rep3 r3.txt r3
before=$(git rev-parse origin/main)
LAND_REPORT_CMD='echo "no report today" >&2; exit 3' expect "dev_045: a failing report command fails the landing and is named" 1 "check failed: lines-of-code report (DEV-045)" rep3
check "dev_045: nothing is pushed when the report fails" "main_is $before"
check "dev_045: the failed landing is recorded with the report step" 'hist_is failed rep3 "lines-of-code report (DEV-045)"'
expect "dev_045: the same branch lands when the report works again" 0 "landed rep3" rep3

# DEV-046: the chart and its counts go into the same commit
branch rep1b r1b.txt r1b
LAND_REPORT_CMD='mkdir -p docs && printf "report 2\n" > docs/loc-report.md && printf "<svg/>\n" > docs/loc-history.svg && printf "# loc-history rules=1\n" > docs/loc-history.tsv' expect "dev_046: the report, the chart and the counts are committed together" 0 "committed the lines-of-code report" rep1b
check "dev_046: all three files are in the one report commit, which is pushed" '[ "$(git log -1 --format=%s origin/main)" = "no-issue: lines-of-code report for rep1b (DEV-045)" ] && [ "$(git show --name-only --format= origin/main | sort | tr "\n" " ")" = "docs/loc-history.svg docs/loc-history.tsv docs/loc-report.md " ]'
branch rep1c r1c.txt r1c
LAND_REPORT_CMD='printf "<svg/>\nmore\n" > docs/loc-history.svg' expect "dev_046: a changed chart alone makes a report commit" 0 "committed the lines-of-code report" rep1c
check "dev_046: a changed chart alone is committed on top of the merge" '[ "$(git show --name-only --format= origin/main)" = docs/loc-history.svg ]'
branch rep1d r1d.txt r1d
# the break: take docs/loc-features.tsv out of the file list of report() in land.sh
LAND_REPORT_CMD='printf "# loc-features rules=2\n" > docs/loc-features.tsv' expect "dev_245: the lines per feature are committed with the report" 0 "committed the lines-of-code report" rep1d
check "dev_245: the lines per feature are committed with the report" '[ "$(git show --name-only --format= origin/main)" = docs/loc-features.tsv ]'

# the TeX Live mirror (DEV-025, #371): the check command prints what it sees of the variables
branch tex1 t1.txt t1
export LAND_CHECK_CMD='echo "seen install=[${SHALE_TEX_INSTALL_REPOSITORY-unset}] env=[${SHALE_TEX_ENV_REPOSITORY-unset}]"'
expect "dev_025: no mirror set: the default line is printed and neither variable is exported" 0 "seen install=[unset] env=[unset]" tex1
check "dev_025: the default line names the variable and the file" 'printf "%s" "$OUT" | grep -Fq "TeX Live: the default repository (no mirror set: SHALE_TEX_MIRROR or $LANDDIR/tex-mirror)"'
branch tex2 t2.txt t2
SHALE_TEX_MIRROR=https://texlive.example.test/tlnet/ expect "dev_025: SHALE_TEX_MIRROR is exported as both variables, the trailing / trimmed" 0 "seen install=[https://texlive.example.test/tlnet] env=[https://texlive.example.test/tlnet]" tex2
check "dev_025: the mirror line says where it is from" 'printf "%s" "$OUT" | grep -Fq "TeX Live: the mirror https://texlive.example.test/tlnet (from SHALE_TEX_MIRROR)"'
branch tex3 t3.txt t3
printf '# the homelab\n\n  http://file.example.test/tlnet  \nhttps://second.example.test/tlnet\n' > "$LANDDIR/tex-mirror"
expect "dev_025: the first line of the file that is no comment is used" 0 "seen install=[http://file.example.test/tlnet] env=[http://file.example.test/tlnet]" tex3
check "dev_025: the mirror line names the file" 'printf "%s" "$OUT" | grep -Fq "(from $LANDDIR/tex-mirror)"'
branch tex4 t4.txt t4
SHALE_TEX_MIRROR=https://var.example.test/tlnet expect "dev_025: the variable wins over the file" 0 "seen install=[https://var.example.test/tlnet]" tex4
branch tex5 t5.txt t5
SHALE_TEX_INSTALL_REPOSITORY=https://mine.example.test/x expect "dev_025: a SHALE_TEX_INSTALL_REPOSITORY set by the person is kept and said so" 0 "seen install=[https://mine.example.test/x] env=[http://file.example.test/tlnet]" tex5
check "dev_025: the kept variable is named" 'printf "%s" "$OUT" | grep -Fq "SHALE_TEX_INSTALL_REPOSITORY is set already, left as it is"'
branch tex6 t6.txt t6
SHALE_TEX_ENV_REPOSITORY=https://mine.example.test/y expect "dev_025: a SHALE_TEX_ENV_REPOSITORY set by the person is kept" 0 "seen install=[http://file.example.test/tlnet] env=[https://mine.example.test/y]" tex6
before=$(git rev-parse origin/main)
SHALE_TEX_MIRROR=ftp://nope.example.test/tlnet expect "dev_025: a mirror that is no http(s) URL exits 2" 2 "must start with https:// or http://" tex6
check "dev_025: a bad mirror lands nothing" "main_is $before"
printf 'texlive.example.test/tlnet\n' > "$LANDDIR/tex-mirror"
expect "dev_025: a bad mirror in the file exits 2 and names the file" 2 "(from $LANDDIR/tex-mirror) must start" tex6
rm -f "$LANDDIR/tex-mirror"
export LAND_CHECK_CMD=true

# FORGE-032, #830: the tests are built and run as two steps (history.tsv has `nextest build=` and `nextest run=`), and the
# JUnit report of the run is kept as the latest one, with a line for the trend; the report script reads it
export LAND_NEXTEST_BUILD_CMD='echo building-the-tests'
export LAND_NEXTEST_RUN_CMD='mkdir -p "$CARGO_TARGET_DIR/nextest/land" && printf "%s\n" "<testsuites><testsuite name=\"shale\">" "<testcase name=\"mail::imap::slow_one\" classname=\"shale\" time=\"41.5\"></testcase>" "<testcase name=\"calendar::quick\" classname=\"shale\" time=\"0.25\"></testcase>" "</testsuite></testsuites>" > "$CARGO_TARGET_DIR/nextest/land/junit.xml"; echo running-the-tests'
branch nx1 nx1.txt nx1
expect "forge_032: the tests are built, then run" 0 "landed nx1" nx1
check "forge_032: the landing output names both steps" 'printf "%s" "$OUT" | grep -Fq -- "-- nextest build" && printf "%s" "$OUT" | grep -Fq -- "-- nextest run" && printf "%s" "$OUT" | grep -Fq building-the-tests'
check "forge_032: history.tsv has the build and the run time as two fields" 'hist_has "nextest build" && hist_has "nextest run"'
check "forge_032: the build comes before the run" 'last_hist | awk -F"\t" "{ for (i = 7; i <= NF; i++) { if (\$i ~ /^nextest build=/) b = i; if (\$i ~ /^nextest run=/) r = i } } END { exit !(b && r && b < r) }"'
check "forge_032: the JUnit report of the run is kept in the land folder" 'grep -Fq mail::imap::slow_one "$LANDDIR/test-junit.xml"'
check "forge_032: the landing output has the totals and the slow test" 'printf "%s" "$OUT" | grep -Fq "tests: 2" && printf "%s" "$OUT" | grep -Fq "mail::imap::slow_one"'
check "forge_032: the trend file has one line with the branch, count and slowest test" '[ "$(wc -l < "$LANDDIR/test-times.tsv")" = 1 ] && awk -F"\t" "\$2 == \"nx1\" && \$3 == 2 && \$6 == 41.5 && \$7 == \"mail::imap::slow_one\" { ok = 1 } END { exit !ok }" "$LANDDIR/test-times.tsv"'
branch nx2 nx2.txt nx2
export LAND_NEXTEST_RUN_CMD='exit 1'
before=$(git rev-parse origin/main)
expect "forge_032: failing tests fail the landing" 1 "check failed: nextest run" nx2
check "forge_032: failing tests land nothing and the history names the step" "main_is $before && hist_is failed nx2 'nextest run'"
unset LAND_NEXTEST_BUILD_CMD LAND_NEXTEST_RUN_CMD

# FORGE-031, #829: the run of the tests takes the machine-wide test lock (scripts/test-lock.sh), the compile does not;
# the holder is written to <lock>.who while it runs; history.tsv gets `ctx[<step>]=lock:…,slots:…` fields appended
export LAND_NEXTEST_BUILD_CMD='echo building-the-tests'
export LAND_NEXTEST_RUN_CMD='cat "$SHALE_TEST_LOCK.who" > "$TMP_WHO"; echo running-the-tests'
export TMP_WHO="$TMP/who.seen"
branch lk1 lk1.txt lk1
printf '%s %s /somewhere :: cargo build\n' "$$" "$(date +%H:%M:%S)" > "$SHALE_BUILD_SLOTS_DIR/slot1.who"
: > "$SHALE_BUILD_SLOTS_DIR/slot2.who"
expect "forge_031: the tests run with the test lock free" 0 "landed lk1" lk1
check "forge_031: the .who line has pid, ISO time, directory and command while the tests run" 'grep -Eq "^[0-9]+ [0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9:]+[+-][0-9:]+ .+ :: .*sh -c" "$TMP_WHO"'
check "forge_031: the .who line is gone when they end" '[ ! -e "$SHALE_TEST_LOCK.who" ]'
check "forge_031: history.tsv appends ctx fields (lock free, the build slots in use counted) after the step fields" 'last_hist | awk -F"\t" "{ for (i = 7; i <= NF; i++) { if (\$i ~ /^ctx\[nextest run\]=lock:no,slots:1\$/) c = i; if (\$i ~ /^nextest run=[0-9]+\$/) r = i } } END { exit !(c && r && r < c) }"'
rm -f "$SHALE_BUILD_SLOTS_DIR/slot1.who"
branch lk2 lk2.txt lk2
N=$((N + 1))
(exec 6>>"$SHALE_TEST_LOCK"; flock 6; printf '%s 2026-12-01T09:00:00+01:00 /other/work :: cargo nextest run --locked\n' "$BASHPID" > "$SHALE_TEST_LOCK.who"; sleep 6) 8>&- 9>&- &
HOLDER=$!
sleep 1
# the timeout kills `land.sh` but not the test run it started, so that run never removes its temp folder: it is in the test's own
# folder, removed when the test ends, and not in the temp folder of whoever runs this script (DEV-055)
mkdir -p "$TMP/tmpdir-lk2"
OUT=$(TMPDIR="$TMP/tmpdir-lk2" timeout 4 bash "$LAND" lk2 2>&1); GOT=$?
if [ "$GOT" = 124 ] && printf '%s' "$OUT" | grep -Fq "building-the-tests" && printf '%s' "$OUT" | grep -Fq "test-lock: waiting for the test run of" && ! printf '%s' "$OUT" | grep -Fq running-the-tests; then
  echo "ok $N - forge_031: while another test run holds the lock, the tests wait, the compile does not, and the holder is named"
else
  echo "not ok $N - forge_031: a held test lock is waited for (exit $GOT): $OUT"; FAILED=1
fi
check "forge_031: the message names the holder's command and directory" 'printf "%s" "$OUT" | grep -Fq "/other/work :: cargo nextest run --locked"'
wait "$HOLDER" 2>/dev/null
sleep 1 # the run the timeout left behind takes the lock now, runs its two commands and ends
rm -f "$SHALE_TEST_LOCK.who"
before=$(git rev-parse origin/main)
git fetch -q origin
(exec 6>>"$SHALE_TEST_LOCK"; flock 6; sleep 2) 8>&- 9>&- &
HOLDER=$!
sleep 0.5
expect "forge_031: when the other run ends, the waiting tests run and the landing lands" 0 "landed lk2" lk2
wait "$HOLDER" 2>/dev/null
check "forge_031: the step that waited has lock:yes in the history" 'last_hist | tr "\t" "\n" | grep -Fxq "ctx[nextest run]=lock:yes,slots:0"'
check "forge_031: the build step is not under the lock (lock:yes comes from the run only)" 'last_hist | tr "\t" "\n" | grep -Eq "^nextest build=[0-9]+$"'
unset LAND_NEXTEST_BUILD_CMD LAND_NEXTEST_RUN_CMD TMP_WHO
# FORGE-024, #859: --check-only merges and checks like a landing but pushes nothing; --rerun-failed runs only the failed
# tests and suites. The re-run uses the real nextest step, which calls scripts/check-temp-leftovers.sh: a stub is landed first.
git checkout -q -b rr0 origin/main && mkdir -p scripts && printf 'exit 0\n' > scripts/check-temp-leftovers.sh && git add scripts && git commit -qm "stub (Refs #1)" && git push -q origin rr0 && git checkout -q --detach
expect "forge_024: the stub for the re-run lands" 0 "landed rr0" rr0
branch chk1 k1.txt k1
before=$(git rev-parse origin/main)
mainref=$(git rev-parse main)
histlines=$(wc -l < "$LANDDIR/history.tsv")
export LAND_CHECK_CMD=$'echo "        FAIL [   0.010s] (1/3) a::bin/a t1"; echo "        FAIL [   0.010s] (2/3) a::bin/a t2"; echo "        FAIL [   0.010s] (3/3) a::bin/a t3"; false\ntrue\necho "FAILED suites: mail_env tex_install+tex_import" >&2; false'
LAND_REPORT_CMD='mkdir -p docs && printf "report\n" > docs/loc-report.md' expect "forge_024: --check-only with two failing steps reports both and says nothing was pushed" 1 "2 steps, 3 tests, 3 podman suites" --check-only chk1
check "forge_024: --check-only names the check and pushes nothing" 'printf "%s" "$OUT" | grep -Fq "the check of chk1 failed; nothing was pushed" && main_is $before && [ "$(git rev-parse main)" = "$mainref" ]'
check "forge_024: --check-only ran the step after the first failure, with logs of its own" 'printf "%s" "$OUT" | grep -Fq "land/check-logs/" && [ -f "$LANDDIR/check-logs/02-true.log" ] && [ ! -e "$LANDDIR/check-worktree" ]'
check "forge_024: --check-only leaves the history of landings alone and keeps its own" '[ "$(wc -l < "$LANDDIR/history.tsv")" = "$histlines" ] && [ -s "$LANDDIR/check-history.tsv" ]'
check "forge_024: the record of the check is of its branch" '[ "$(sed -n 1p "$LANDDIR/failed-tests.txt")" = "# chk1" ] && [ "$(grep -vc "^#" "$LANDDIR/failed-tests.txt")" = 3 ]'
export LAND_CHECK_CMD=true
LAND_REPORT_CMD='mkdir -p docs && printf "report\n" > docs/loc-report.md' expect "forge_024: --check-only of a good branch passes" 0 "all checks passed; nothing was pushed" --check-only chk1
check "forge_024: a passing --check-only pushes nothing, makes no report commit and clears the record" 'main_is $before && [ "$(git rev-parse main)" = "$mainref" ] && [ "$(grep -vc "^#" "$LANDDIR/failed-tests.txt")" = 0 ]'
expect "forge_024: --check-only of a landed branch has nothing to check" 0 "already on origin/main" --check-only rr0
expect "forge_024: --check-only takes exactly one branch" 2 "exactly one branch" --check-only chk1 rr0
# the lock: a check never waits for a landing (it has a lock of its own), and a landing never waits for a check
N=$((N + 1))
if (exec 7>"$LANDDIR/lock"; flock 7; timeout 20 bash "$LAND" --check-only chk1 7>&- > "$TMP/chk-lock.out" 2>&1; [ $? = 0 ] && grep -Fq "all checks passed" "$TMP/chk-lock.out" && ! grep -Fq "waiting" "$TMP/chk-lock.out"); then
  echo "ok $N - forge_024: a check does not wait while a landing holds the landing lock"
else
  echo "not ok $N - forge_024: a check does not wait while a landing holds the landing lock"; FAILED=1
fi
N=$((N + 1))
if (exec 7>"$LANDDIR/check-lock"; flock 7; timeout 20 bash "$LAND" chk1 7>&- > "$TMP/land-lock.out" 2>&1; [ $? = 0 ] && grep -Fq "landed chk1" "$TMP/land-lock.out" && ! grep -Fq "waiting" "$TMP/land-lock.out"); then
  echo "ok $N - forge_024: a landing does not wait while a check holds the check lock"
else
  echo "not ok $N - forge_024: a landing does not wait while a check holds the check lock"; FAILED=1
fi

# --rerun-failed, with a fake cargo (nextest) and a fake podman-suites script that record what they were asked to run
FAKE2="$TMP/fakebin2"
mkdir -p "$FAKE2"
cat > "$FAKE2/cargo" <<'EOF'
#!/bin/sh
[ "$1 $2" = "nextest --version" ] && exit 0
if [ "$1 $2" = "nextest run" ]; then
  # the compile step of the split (FORGE-032) comes first: not a run of tests
  case $* in *--no-run*) echo build >> "$FAKE_REC.build"; exit 0 ;; esac
  printf '%s\n' "$*" >> "$FAKE_REC"
  case $* in *"test(=t2)"*) if [ "$FAKE_T2" = fail ]; then echo "        FAIL [   0.010s] (1/1) a::bin/a t2"; exit 100; fi ;; esac
  exit 0
fi
exit 0
EOF
chmod +x "$FAKE2/cargo"
cat > "$TMP/fake-env-tests.sh" <<'EOF'
#!/bin/sh
printf 'suites=%s install=%s import=%s\n' "$SHALE_ENV_TESTS_SUITES" "$SHALE_ENV_TESTS_TEX_INSTALL" "$SHALE_ENV_TESTS_TEX_IMPORT" >> "$FAKE_REC"
if [ "$FAKE_SUITE" = fail ]; then echo "FAILED suites: mail_env" >&2; exit 1; fi
EOF
branch rer1 rr1.txt rr1
export LAND_CHECK_CMD=$'echo "        FAIL [   0.010s] (1/3) a::bin/a t1"; echo "        FAIL [   0.010s] (2/3) a::bin/a t2"; echo "        FAIL [   0.010s] (3/3) a::bin/a t3"; false\necho "FAILED suites: mail_env tex_install+tex_import" >&2; false\necho "other step failed" >&2; false'
bash "$LAND" --check-only rer1 > "$TMP/rer-check.out" 2>&1
export LAND_CHECK_CMD=true
export FAKE_REC="$TMP/rec.txt"
: > "$FAKE_REC"
before=$(git rev-parse origin/main)
PATH="$FAKE2:$PATH" FAKE_T2=fail FAKE_SUITE=fail LAND_ENV_TESTS_SH="$TMP/fake-env-tests.sh" expect "forge_024: --rerun-failed fails while a test and a suite still fail" 1 "5 steps, 1 tests, 1 podman suites" --rerun-failed rer1
check "forge_024: the re-run asks nextest once, for exactly the failed tests, each as its binary and its name" '[ "$(grep -c "^nextest run" "$FAKE_REC")" = 1 ] && grep -Fq -- "-E (binary_id(=a::bin/a) & test(=t1)) | (binary_id(=a::bin/a) & test(=t2)) | (binary_id(=a::bin/a) & test(=t3))" "$FAKE_REC"'
check "forge_032: the re-run compiles the tests first, as its own step, before the run" '[ "$(grep -c build "$FAKE_REC.build")" = 1 ]'
check "forge_024: the re-run runs only the suites that failed (the TeX downloads as flags)" 'grep -Fxq "suites=mail_env install=yes import=yes" "$FAKE_REC" && [ "$(wc -l < "$FAKE_REC")" = 2 ]'
check "forge_024: the re-run pushed nothing; its record keeps what still fails and the steps it did not run" 'main_is $before && [ "$(grep -v "^#" "$LANDDIR/failed-tests.txt")" = "a::bin/a t2" ] && [ "$(grep -v "^#" "$LANDDIR/failed-suites.txt")" = "mail_env" ] && grep -Fq "other step failed" "$LANDDIR/failed-steps.txt"'
# with --no-env-tests the suite is not run, so it stays recorded; the test passes now
: > "$FAKE_REC"
PATH="$FAKE2:$PATH" FAKE_T2=pass LAND_ENV_TESTS_SH="$TMP/fake-env-tests.sh" expect "forge_024: --rerun-failed --no-env-tests: what ran again passed" 0 "SKIPPED (--no-env-tests): the failed real-server suites did not run: mail_env" --rerun-failed --no-env-tests rer1
check "forge_024: the test that passed is gone from the record, the suite that did not run stays" '[ "$(grep -vc "^#" "$LANDDIR/failed-tests.txt")" = 0 ] && [ "$(grep -v "^#" "$LANDDIR/failed-suites.txt")" = "mail_env" ] && [ "$(grep -c "^nextest run" "$FAKE_REC")" = 1 ] && grep -Fq -- "-E (binary_id(=a::bin/a) & test(=t2))" "$FAKE_REC" && ! grep -Fq "t1" "$FAKE_REC"'
: > "$FAKE_REC"
PATH="$FAKE2:$PATH" FAKE_SUITE=pass LAND_ENV_TESTS_SH="$TMP/fake-env-tests.sh" expect "forge_024: --rerun-failed with no failed test runs only the suite" 0 "still recorded as failed, not run again: 3 steps, 0 tests, 0 podman suites" --rerun-failed rer1
check "forge_024: no nextest run when no test is recorded; the suite ran with its flags off" '[ "$(grep -c "^nextest" "$FAKE_REC")" = 0 ] && grep -Fxq "suites=mail_env install=no import=no" "$FAKE_REC"'
check "forge_024: --rerun-failed of a branch with another record is refused" 'bash "$LAND" --rerun-failed chk1 > "$TMP/rer2.out" 2>&1; [ $? = 2 ] && grep -Fq "not of chk1" "$TMP/rer2.out"'
# a failed nextest step that named no test (a build error) cannot be confirmed by a re-run: it stays recorded
FAKE3="$TMP/fakebin3"
mkdir -p "$FAKE3"
printf '#!/bin/sh\necho "error: could not compile" >&2\nexit 101\n' > "$FAKE3/cargo"
chmod +x "$FAKE3/cargo"
branch rer2 rr2.txt rr2
LAND_CHECK_CMD='cargo nextest run' PATH="$FAKE3:$PATH" bash "$LAND" --check-only rer2 > "$TMP/rer3-check.out" 2>&1
expect "forge_024: --rerun-failed keeps a failed nextest step that named no test" 0 "still recorded as failed, not run again: 1 steps, 0 tests, 0 podman suites" --rerun-failed rer2
check "forge_024: that step is still in the record" 'grep -Fxq "cargo nextest run" "$LANDDIR/failed-steps.txt"'
rm -f "$LANDDIR/failed-tests.txt"
expect "forge_024: --rerun-failed without a record asks for --check-only first" 2 "run scripts/land.sh --check-only rer1 first" --rerun-failed rer1
export LAND_CHECK_CMD=true

# BUILD-055, #1045: the nextest steps test only the add-on crates a change touches (`env-tests.sh packages`), everything for any
# other change, for --release and for --all-tests; --rerun-failed selects the same way. The test hooks print the selection
# land.sh exports as LAND_NEXTEST_PACKAGES. The selection script and its map come from the merged tree, so put them on main.
git checkout -q -b pk-seed origin/main
mkdir -p .forgejo/scripts tests
cp "$(dirname "$LAND")/../.forgejo/scripts/env-tests.sh" .forgejo/scripts/env-tests.sh
cp "$(dirname "$LAND")/../tests/env-lock.sh" tests/env-lock.sh
printf 'a tests/a-env/ addon_caldav::env_tests package(shale) & test(/^addon_a::/)\n' > .forgejo/scripts/addon-envs.map
git add -A && git commit -q -m "the selection script and a map (Refs #1045)"
git push -q origin pk-seed:main
git checkout -q --detach
# branch_files <name> <file>…: a branch from main with one commit that touches the files, pushed
branch_files() {
  local name=$1 f
  shift
  git checkout -q -b "$name" origin/main
  for f in "$@"; do mkdir -p "$(dirname "$f")"; printf '%s\n' "$name" >> "$f"; done
  git add -A && git commit -q -m "$name (Refs #1)"
  git push -q origin "$name"
  git checkout -q --detach
}
export LAND_NEXTEST_BUILD_CMD='echo "build-packages=[$LAND_NEXTEST_PACKAGES] filter=[$LAND_NEXTEST_FILTER]"'
export LAND_NEXTEST_RUN_CMD='echo "run-packages=[$LAND_NEXTEST_PACKAGES] filter=[$LAND_NEXTEST_FILTER]"'
git fetch -q origin
branch_files pk1 crates/shale-addon-a/src/lib.rs tests/a-env/x.sh
expect "build_055: a change only in an add-on crate and its env dir tests only that crate and its host-side tests in shale (build and run)" 0 "build-packages=[-p shale-addon-a -p shale] filter=[package(shale-addon-a) | (package(shale) & test(/^addon_a::/))]" --check-only pk1
check "build_055: the run step has the same selection" 'printf "%s" "$OUT" | grep -Fq "run-packages=[-p shale-addon-a -p shale] filter=[package(shale-addon-a) | (package(shale) & test(/^addon_a::/))]"'
branch_files pk2 crates/shale-addon-a/src/lib.rs src/core_file.rs
expect "build_055: an add-on crate and a core file together test everything" 0 "build-packages=[--workspace] filter=[]" --check-only pk2
branch_files pk3 crates/shale-addon-a/src/lib.rs
expect "build_055: --release tests everything for an add-on-only change" 0 "build-packages=[--workspace] filter=[]" --check-only --release pk3
expect "build_055: --all-tests tests everything for an add-on-only change" 0 "build-packages=[--workspace] filter=[]" --check-only --all-tests pk3
expect "build_055: the same branch without a switch tests the add-on crate and its host-side tests" 0 "build-packages=[-p shale-addon-a -p shale] filter=[package(shale-addon-a) | (package(shale) & test(/^addon_a::/))]" --check-only pk3
# --rerun-failed: record a failed test of the add-on-only branch, then run it again
unset LAND_NEXTEST_BUILD_CMD LAND_NEXTEST_RUN_CMD
LAND_CHECK_CMD=$'echo "     FAIL [   0.010s] shale-addon-a::lib mod_a::t_one"; false' bash "$LAND" --check-only pk3 > "$TMP/pk3-check.out" 2>&1
export LAND_CHECK_CMD=true
export LAND_NEXTEST_BUILD_CMD='echo "build-packages=[$LAND_NEXTEST_PACKAGES] filter=[$LAND_NEXTEST_FILTER]"'
export LAND_NEXTEST_RUN_CMD='echo "run-packages=[$LAND_NEXTEST_PACKAGES] filter=[$LAND_NEXTEST_FILTER]"'
expect "build_055: --rerun-failed of an add-on-only branch selects its packages and keeps its own exact filter" 0 "build-packages=[-p shale-addon-a -p shale] filter=[]" --rerun-failed pk3
LAND_CHECK_CMD=$'echo "     FAIL [   0.010s] shale-addon-a::lib mod_a::t_one"; false' bash "$LAND" --check-only pk3 > "$TMP/pk3-check.out" 2>&1
export LAND_CHECK_CMD=true
expect "build_055: --rerun-failed --all-tests selects everything" 0 "build-packages=[--workspace] filter=[]" --rerun-failed --all-tests pk3
unset LAND_NEXTEST_BUILD_CMD LAND_NEXTEST_RUN_CMD
rm -f "$LANDDIR/failed-tests.txt"
# FORGE-042: --all-tests reaches env-tests.sh (every suite), and the record says that the check was a full one
export LAND_CHECK_CMD='echo "all-suites=${SHALE_ENV_TESTS_ALL:-no}"'
branch_files f42a f42a.txt
expect "forge_042: --check-only --all-tests asks for every suite" 0 "all-suites=yes" --check-only --all-tests f42a
check "forge_042: ...and records a full check" '[ "$(tail -n 1 "$LANDDIR/passed-trees.tsv" | cut -f8)" = yes ]'
SHALE_ENV_TESTS_ALL=yes expect "forge_042: without --all-tests nothing inherited asks for them" 0 "all-suites=no" --check-only f42a
check "forge_042: ...and the record says it was not a full one" '[ "$(tail -n 1 "$LANDDIR/passed-trees.tsv" | cut -f8)" = no ]'
branch_files f42b f42b.txt
bash "$LAND" --check-only f42b > "$TMP/f42.out" 2>&1
expect "forge_042: a check without --all-tests does not count for a landing with it" 0 "landed f42b" --all-tests f42b
check "forge_042: that landing ran the checks" 'printf "%s" "$OUT" | grep -Fq "all-suites=yes" && ! printf "%s" "$OUT" | grep -Fq "SKIPPED: the checks"'

# FORGE-034, #1047: a landing does not repeat a check that passed on the same tree. The check command counts its runs.
export F34_COUNT="$TMP/f34-count"
: > "$F34_COUNT"
f34_runs() { wc -l < "$F34_COUNT" | tr -d ' '; }
f34_ran() { [ "$(f34_runs)" = "$1" ]; }
export LAND_CHECK_CMD='echo run >> "$F34_COUNT"'
PASSED="$LANDDIR/passed-trees.tsv"
branch f34a f34a.txt a
bash "$LAND" --check-only f34a > "$TMP/f34.out" 2>&1
check "forge_034: a passing --check-only ran the checks and recorded its tree, flags, time, branch and commit" 'f34_ran 1 && rec=$(tail -n 1 "$PASSED") && [ "$(printf "%s" "$rec" | cut -f1 | grep -Ec "^[0-9a-f]{40}$")" = 1 ] && [ "$(printf "%s" "$rec" | cut -f2,3,5 | tr "\t" " ")" = "no yes f34a" ] && [ "$(printf "%s" "$rec" | cut -f4 | grep -Ec "^[0-9]+$")" = 1 ] && [ "$(printf "%s" "$rec" | cut -f6 | grep -Ec "^[0-9a-f]{40}$")" = 1 ]'
check "forge_034: a full --check-only wrote last-check.tsv" '[ "$(cut -f1-3 "$LANDDIR/last-check.tsv")" = "$(printf "f34a\tno\tyes")" ] && [ "$(cut -f4 "$LANDDIR/last-check.tsv" | grep -Ec "^[0-9a-f]{40}$")" = 1 ]'
before=$(git rev-parse origin/main)
expect "forge_034: the landing of the same tree skips the checks and says so" 0 "-- SKIPPED: the checks: the merged tree " f34a
check "forge_034: the skipped landing ran no check, names the branch and the option, pushed, and has the step in its history" 'f34_ran 1 && printf "%s" "$OUT" | grep -Fq "passed --check-only of f34a 0 min ago (FORGE-034; --recheck runs them anyway)" && ! main_is $before && hist_is landed f34a "" && last_hist | tr "\t" "\n" | grep -Eq "^checks skipped: same tree passed \(FORGE-034\)=[0-9]+$"'
# origin/main moved in between: another tree
branch f34b f34b.txt b
bash "$LAND" --check-only f34b > "$TMP/f34.out" 2>&1
branch f34x f34x.txt x
bash "$LAND" f34x > "$TMP/f34.out" 2>&1
n=$(f34_runs)
expect "forge_034: when origin/main moved (another tree) the checks run" 0 "landed f34b" f34b
check "forge_034: the moved landing ran the checks and did not skip" 'f34_ran $((n + 1)) && ! printf "%s" "$OUT" | grep -Fq "SKIPPED: the checks"'
branch f34c f34c.txt c
bash "$LAND" --check-only f34c > "$TMP/f34.out" 2>&1
n=$(f34_runs)
expect "forge_034: --recheck runs the checks anyway" 0 "landed f34c" --recheck f34c
check "forge_034: --recheck ran the checks" 'f34_ran $((n + 1)) && ! printf "%s" "$OUT" | grep -Fq "SKIPPED: the checks"'
branch f34d f34d.txt d
bash "$LAND" --check-only f34d > "$TMP/f34.out" 2>&1
awk -F'\t' -v OFS='\t' '{ $4 = 1000 } 1' "$PASSED" > "$PASSED.new" && mv "$PASSED.new" "$PASSED"
n=$(f34_runs)
expect "forge_034: a record older than the maximum age is not trusted" 0 "landed f34d" f34d
check "forge_034: the old record's landing ran the checks" 'f34_ran $((n + 1))'
branch f34e f34e.txt e
bash "$LAND" --check-only --no-env-tests f34e > "$TMP/f34.out" 2>&1
n=$(f34_runs)
expect "forge_034: a check without the suites does not count for a landing with them" 0 "landed f34e" f34e
check "forge_034: that landing ran the checks" 'f34_ran $((n + 1))'
branch f34f f34f.txt f
bash "$LAND" --check-only f34f > "$TMP/f34.out" 2>&1
n=$(f34_runs)
expect "forge_034: a stricter check (with the suites) counts for a landing without them" 0 "-- SKIPPED: the checks" --no-env-tests f34f
check "forge_034: that landing ran no check" 'f34_ran $n'
branch f34g f34g.txt g
bash "$LAND" --check-only f34g > "$TMP/f34.out" 2>&1
n=$(f34_runs)
expect "forge_034: a check without --release does not count for a landing with --release" 0 "landed f34g" --release f34g
check "forge_034: the --release landing ran the checks" 'f34_ran $((n + 1))'
# LAND_PASSED_MAX_AGE: a fresh record is too old for a maximum of 0 once a second has passed
branch f34m f34m.txt m
bash "$LAND" --check-only f34m > "$TMP/f34.out" 2>&1
n=$(f34_runs)
sleep 1
LAND_PASSED_MAX_AGE=0 expect "forge_034: LAND_PASSED_MAX_AGE sets the maximum age" 0 "landed f34m" f34m
check "forge_034: the landing with a maximum age of 0 ran the checks" 'f34_ran $((n + 1))'
# a failed check-only records nothing
branch f34h f34h.txt h
lines=$(wc -l < "$PASSED")
LAND_CHECK_CMD='false' bash "$LAND" --check-only f34h > "$TMP/f34.out" 2>&1
check "forge_034: a failed --check-only records no tree" '[ "$(wc -l < "$PASSED")" = "$lines" ] && ! grep -Fq "f34h" "$PASSED"'
# only the last 50 lines are kept
for i in $(seq 1 55); do printf 'tree%s\tno\tno\t1000\tb\tc\n' "$i" >> "$PASSED"; done
branch f34n f34n.txt n
bash "$LAND" --check-only f34n > "$TMP/f34.out" 2>&1
check "forge_034: only the last 50 records are kept" '[ "$(wc -l < "$PASSED")" = 50 ] && [ "$(tail -n 1 "$PASSED" | cut -f5)" = f34n ]'
# a --rerun-failed that leaves no failure recorded makes the tree good, with the flags of the full check
FAKE4="$TMP/fakebin4"
mkdir -p "$FAKE4"
cat > "$FAKE4/cargo" <<'FAKEEND'
#!/bin/sh
[ "$1 $2" = "nextest --version" ] && exit 0
case $* in *--no-run*) exit 0 ;; esac
case $* in *" -E "*) exit 0 ;; esac
echo "        FAIL [   0.010s] (1/1) a::bin/a t1"
exit 100
FAKEEND
printf '#!/bin/sh\necho "FAILED suites: mail_env" >&2\nexit 1\n' > "$FAKE4/real-server"
chmod +x "$FAKE4/cargo" "$FAKE4/real-server"
branch f34r f34r.txt r
PATH="$FAKE4:$PATH" LAND_CHECK_CMD=$'cargo nextest run\nreal-server suites podman' bash "$LAND" --check-only f34r > "$TMP/f34.out" 2>&1
lines=$(grep -c "f34r" "$PASSED")
check "forge_034: the failed check recorded no tree, but its flags" '[ "$lines" = 0 ] && [ "$(cut -f1-3 "$LANDDIR/last-check.tsv")" = "$(printf "f34r\tno\tyes")" ]'
: > "$FAKE_REC"
PATH="$FAKE4:$PATH" FAKE_SUITE=pass LAND_ENV_TESTS_SH="$TMP/fake-env-tests.sh" expect "forge_034: --rerun-failed clears the records" 0 "all checks passed; nothing was pushed" --rerun-failed f34r
check "forge_034: the rerun that left no record recorded the tree with the flags of the full check" '[ "$(grep -vc "^#" "$LANDDIR/failed-steps.txt")" = 0 ] && [ "$(tail -n 1 "$PASSED" | cut -f2,3,5 | tr "\t" " ")" = "no yes f34r" ]'
n=$(f34_runs)
expect "forge_034: the landing after that rerun skips the checks" 0 "-- SKIPPED: the checks" f34r
check "forge_034: and ran none" 'f34_ran $n'
# a rerun that still leaves a failed step records nothing
branch f34s f34s.txt s
PATH="$FAKE4:$PATH" LAND_CHECK_CMD=$'cargo nextest run\nfalse' bash "$LAND" --check-only f34s > "$TMP/f34.out" 2>&1
PATH="$FAKE4:$PATH" bash "$LAND" --rerun-failed f34s > "$TMP/f34.out" 2>&1
check "forge_034: a rerun after which a failed step is still recorded records no tree" '! grep -Fq "f34s" "$PASSED"'
# a rerun of another tree (origin/main moved after the full check) records nothing, so the landing runs its checks
branch f34t f34t.txt t
PATH="$FAKE4:$PATH" LAND_CHECK_CMD=$'cargo nextest run\nreal-server suites podman' bash "$LAND" --check-only f34t > "$TMP/f34.out" 2>&1
git fetch -q origin && git checkout -q --detach origin/main && printf 'y\n' > f34y.txt && git add f34y.txt && git commit -qm "f34y (Refs #1)" && git push -q origin HEAD:main
PATH="$FAKE4:$PATH" FAKE_SUITE=pass LAND_ENV_TESTS_SH="$TMP/fake-env-tests.sh" expect "forge_034: the rerun of another tree passes" 0 "all checks passed; nothing was pushed" --rerun-failed f34t
check "forge_034: a rerun of another tree records nothing" '! grep -Fq "f34t" "$PASSED"'
n=$(f34_runs)
expect "forge_034: the landing after that rerun runs its checks" 0 "landed f34t" f34t
check "forge_034: and did not skip them" 'f34_ran $((n + 1)) && ! printf "%s" "$OUT" | grep -Fq "SKIPPED: the checks"'
# #1079: a failed landing (not only a --check-only) leaves last-check.tsv, so a passing --rerun-failed makes its tree good and the next landing skips the checks
branch f34u f34u.txt u
PATH="$FAKE4:$PATH" LAND_CHECK_CMD=$'cargo nextest run\nreal-server suites podman' expect "forge_034: a landing whose checks fail" 1 "a check failed for f34u" f34u
check "forge_034: the failed landing wrote last-check.tsv with its flags and recorded no tree" '[ "$(cut -f1-3 "$LANDDIR/last-check.tsv")" = "$(printf "f34u\tno\tyes")" ] && ! grep -Fq "f34u" "$PASSED"'
: > "$FAKE_REC"
PATH="$FAKE4:$PATH" FAKE_SUITE=pass LAND_ENV_TESTS_SH="$TMP/fake-env-tests.sh" expect "forge_034: --rerun-failed after the failed landing passes" 0 "all checks passed; nothing was pushed" --rerun-failed f34u
check "forge_034: the rerun recorded the tree of the failed landing" '[ "$(tail -n 1 "$PASSED" | cut -f2,3,5 | tr "\t" " ")" = "no yes f34u" ]'
n=$(f34_runs)
expect "forge_034: the landing after the rerun of a failed landing skips the checks" 0 "-- SKIPPED: the checks" f34u
check "forge_034: and ran none" 'f34_ran $n'
# #1083: the failed tests of the `cargo test --release` step are recorded as release tests and run again by --rerun-failed
FAKE5="$TMP/fakebin5"
mkdir -p "$FAKE5"
cat > "$FAKE5/cargo" <<'FAKEEND'
#!/bin/sh
[ "$1 $2" = "nextest --version" ] && exit 0
case $* in *--no-run*) exit 0 ;; esac
case $* in *" -- --exact "*) printf '%s\n' "$*" >> "$FAKE_REL_REC"; exit 0 ;; esac
case $FAKE_REL in
  one)
    printf 'running 3 tests\ntest tests::ok ... ok\ntest tests::flaky ... FAILED\n\nfailures:\n\n---- tests::flaky stdout ----\nthread panicked\n    not a name\n\nfailures:\n    tests::flaky\n\ntest result: FAILED. 2 passed; 1 failed\n'
    echo 'error: test failed, to rerun pass `-p shale --bin shale`' >&2 ;;
  two)
    printf 'running 4 tests\n..FF\nfailures:\n\n---- a::b stdout ----\n\nfailures:\n    a::b\n    c::d\n\ntest result: FAILED. 2 passed; 2 failed\n'
    echo 'error: test failed, to rerun pass `--test shale_it`' >&2 ;;
  *) echo "error: could not compile \`shale\`" >&2 ;;
esac
exit 101
FAKEEND
chmod +x "$FAKE5/cargo"
export FAKE_REL_REC="$TMP/rel-rec.txt"
: > "$FAKE_REL_REC"
export LAND_CHECK_CMD=$'echo run >> "$F34_COUNT"\ncargo test --release'
export F34_COUNT="$TMP/f34-count"
branch f83v f83v.txt v
PATH="$FAKE5:$PATH" FAKE_REL=one expect "forge_034: a landing whose release test fails" 1 "a check failed for f83v" --release f83v
check "forge_034: the failed release test is recorded as a release test of its binary, the step stays recorded, no nextest test" '[ "$(grep -v "^#" "$LANDDIR/failed-tests.txt")" = "release:-p=shale=--bin=shale tests::flaky" ] && grep -Fxq "cargo test --release" "$LANDDIR/failed-steps.txt"'
n=$(f34_runs)
PATH="$FAKE5:$PATH" expect "forge_034: --rerun-failed runs exactly the failed release test and passes" 0 "all checks passed; nothing was pushed" --rerun-failed f83v
check "forge_034: the rerun ran cargo test --release for that binary with --exact and that name only" '[ "$(wc -l < "$FAKE_REL_REC")" = 1 ] && grep -Fxq "test -q --release --locked -p shale --bin shale -- --exact tests::flaky" "$FAKE_REL_REC" && f34_ran $n'
check "forge_034: the rerun cleared the release test and the step, and recorded the tree with the flags of the landing" '[ "$(grep -vc "^#" "$LANDDIR/failed-tests.txt")" = 0 ] && [ "$(grep -vc "^#" "$LANDDIR/failed-steps.txt")" = 0 ] && [ "$(tail -n 1 "$PASSED" | cut -f2,3,5 | tr "\t" " ")" = "yes yes f83v" ]'
expect "forge_034: the landing after the release rerun skips the checks" 0 "-- SKIPPED: the checks" --release f83v
check "forge_034: and ran none" 'f34_ran $n'
# two tests of an integration test file; a rerun that still fails keeps them recorded
branch f83w f83w.txt w
PATH="$FAKE5:$PATH" FAKE_REL=two expect "forge_034: a landing whose release step fails in an integration test" 1 "a check failed for f83w" --release f83w
check "forge_034: both names are recorded with the integration test as target" '[ "$(grep -v "^#" "$LANDDIR/failed-tests.txt" | tr "\n" ";")" = "release:--test=shale_it a::b;release:--test=shale_it c::d;" ]'
: > "$FAKE_REL_REC"
PATH="$FAKE5:$PATH" expect "forge_034: the rerun runs both names in one run of that test file" 0 "all checks passed" --rerun-failed f83w
check "forge_034: with --test and both names" '[ "$(wc -l < "$FAKE_REL_REC")" = 1 ] && grep -Fxq "test -q --release --locked --test shale_it -- --exact a::b c::d" "$FAKE_REL_REC"'
# a release step that fails without a test (a build error) stays a failed step and cannot be rerun
branch f83x f83x.txt x
PATH="$FAKE5:$PATH" FAKE_REL=none expect "forge_034: a landing whose release step does not compile" 1 "a check failed for f83x" --release f83x
check "forge_034: no test is recorded, the step is" '[ "$(grep -vc "^#" "$LANDDIR/failed-tests.txt")" = 0 ] && grep -Fxq "cargo test --release" "$LANDDIR/failed-steps.txt"'
: > "$FAKE_REL_REC"
PATH="$FAKE5:$PATH" expect "forge_034: --rerun-failed has nothing to run for it" 0 "nothing to run again" --rerun-failed f83x
check "forge_034: it ran nothing, kept the step and recorded no tree" '[ ! -s "$FAKE_REL_REC" ] && grep -Fxq "cargo test --release" "$LANDDIR/failed-steps.txt" && ! grep -Fq "f83x" "$PASSED"'
unset F34_COUNT
export LAND_CHECK_CMD=true

# FORGE-035, #1047: the real-server suites run beside the other checks. A fake suites script marks its start and end and prints three lines
FS="$TMP/fake-suites.sh"
cat > "$FS" <<'FAKEEND'
#!/bin/sh
touch "$SUITES_MARK.start"
if [ "$FAKE_SUITES" = hang ]; then
  trap 'kill $SP 2>/dev/null; touch "$SUITES_MARK.term"; exit 143' TERM
  sleep 30 &
  SP=$!
  wait $SP
  exit 0
fi
# a stop that takes a second, as taking the servers down does; it needs a file of the check worktree
if [ "$FAKE_SUITES" = slowstop ]; then
  trap 'trap "" TERM; kill $SP 2>/dev/null; sleep 1; if [ -e a.txt ]; then touch "$SUITES_MARK.down"; else touch "$SUITES_MARK.no-tree"; fi; exit 143' TERM
  sleep 60 &
  SP=$!
  wait $SP
  exit 0
fi
# the servers are being taken down when the signal comes: the command that does it must not get it
if [ "$FAKE_SUITES" = downing ]; then
  trap 'exit 143' TERM
  sh -c 'sleep 2; [ -e a.txt ] && touch "$SUITES_MARK.down"'
  exit 0
fi
# ends only after a clippy ran beside it (at most 60 s)
case "$FAKE_SUITES" in gate*)
  i=0; while [ ! -e "$SUITES_MARK.clippy" ] && [ "$i" -lt 600 ]; do i=$((i + 1)); sleep 0.1; done
  [ -e "$SUITES_MARK.clippy" ] || echo "NO-CLIPPY-BESIDE" ;;
esac
echo "SUITE-LINE-1 $SHALE_ENV_TESTS_SUITES"
# a failed TeX compile: `run` writes its log into the folder it was given (#976); a passing run with `texempty` leaves it empty
case "$FAKE_SUITES" in texfail) mkdir -p "$SHALE_TEX_FAILED_LOGS"; echo "luatex log of a failed compile" > "$SHALE_TEX_FAILED_LOGS/doc.log" ;; texempty) mkdir -p "$SHALE_TEX_FAILED_LOGS" ;; esac
sleep 1
echo "SUITE-LINE-2"
echo "SUITE-LINE-3"
touch "$SUITES_MARK.done"
if [ "$FAKE_SUITES" = fail ] || [ "$FAKE_SUITES" = texfail ] || [ "$FAKE_SUITES" = gatefail ]; then echo "FAILED suites: mail_env" >&2; exit 1; fi
exit 0
FAKEEND
export SUITES_MARK="$TMP/suites-mark"
f35_clean() { rm -f "$SUITES_MARK".start "$SUITES_MARK".done "$SUITES_MARK".term "$SUITES_MARK".down "$SUITES_MARK".no-tree "$SUITES_MARK".late "$SUITES_MARK".clippy; }
WAIT_START='for i in $(seq 1 100); do [ -e "$SUITES_MARK.start" ] && break; sleep 0.1; done'
LINE_OVERLAP="$WAIT_START"$'; [ -e "$SUITES_MARK.start" ] && [ ! -e "$SUITES_MARK.done" ] && echo CHECK-OVERLAPPED'
f35_clean
branch f35a f35a.txt a
LAND_ENV_TESTS_SH="$FS" LAND_ENV_SUITES=mail_env LAND_OVERLAP_MIN_MEM_GIB=0 LAND_CHECK_CMD="$LINE_OVERLAP"$'\necho CHECK-AFTER' expect "forge_035: the suites run beside the check lines and the landing succeeds" 0 "landed f35a" f35a
check "forge_035: the suites were started before a check line that needs them running, and still ran when it ended" 'printf "%s" "$OUT" | grep -Fq "CHECK-OVERLAPPED" && printf "%s" "$OUT" | grep -Fq "real-server suites (podman): started in the background (FORGE-035), log "'
check "forge_035: their output is printed once, unbroken, after the check lines, with the suite list" '[ "$(printf "%s\n" "$OUT" | grep -c "SUITE-LINE")" = 3 ] && [ "$(printf "%s\n" "$OUT" | grep -n "SUITE-LINE" | cut -d: -f1 | paste -sd" ")" = "$(printf "%s\n" "$OUT" | grep -n "SUITE-LINE-1" | cut -d: -f1 | awk "{ print \$1, \$1+1, \$1+2 }")" ] && printf "%s\n" "$OUT" | grep -Fq "SUITE-LINE-1 mail_env" && [ "$(printf "%s\n" "$OUT" | grep -nx CHECK-AFTER | cut -d: -f1)" -lt "$(printf "%s\n" "$OUT" | grep -n SUITE-LINE-1 | cut -d: -f1)" ]'
check "forge_035: the suites have a step in the history and a log with their output" 'last_hist | tr "\t" "\n" | grep -Eq "^real-server suites \(podman\)=[0-9]+$" && grep -Fq "SUITE-LINE-3" "$LANDDIR"/logs/*real-server*.log'
# a failing suite and a failing check line: one summary with both
f35_clean
branch f35b f35b.txt b
LAND_ENV_TESTS_SH="$FS" LAND_ENV_SUITES=mail_env LAND_OVERLAP_MIN_MEM_GIB=0 FAKE_SUITES=fail LAND_CHECK_CMD="$LINE_OVERLAP"$'\nfalse' expect "forge_035: a failing suite and a failing check line fail the landing with one summary" 1 "1 podman suites" f35b
check "forge_035: one summary names the suite and both failed steps; the record has them" '[ "$(printf "%s\n" "$OUT" | grep -c "== failures of")" = 1 ] && printf "%s" "$OUT" | grep -Fq "failed podman suite: mail_env" && printf "%s" "$OUT" | grep -Fq "failed step: real-server suites (podman)" && [ "$(grep -v "^#" "$LANDDIR/failed-suites.txt")" = mail_env ] && grep -Fxq "real-server suites (podman)" "$LANDDIR/failed-steps.txt" && grep -Fxq false "$LANDDIR/failed-steps.txt"'
# spec: FORGE-035 (#976): the LuaLaTeX logs of a failed tex_env compile outlive the landing, in a folder of their own per run
# below the land folder, and the failure summary names it; the next landing does not overwrite them
f35_clean
branch f35t f35t.txt t
LAND_ENV_TESTS_SH="$FS" LAND_ENV_SUITES=tex_env LAND_OVERLAP_MIN_MEM_GIB=0 FAKE_SUITES=texfail LAND_CHECK_CMD=true expect "forge_035: a failing tex_env run fails the landing" 1 "failed podman suite: mail_env" f35t
tex1=$(ls -d "$LANDDIR"/tex-failed-logs/*/ 2>/dev/null)
check "forge_035: the failed compile's log is kept in a folder of this run, and the summary and the output name it" '[ "$(printf "%s\n" "$tex1" | wc -l)" = 1 ] && [ -f "${tex1}doc.log" ] && printf "%s" "$OUT" | grep -Fq "LuaLaTeX logs of the failed compiles (tex_env): ${tex1%/}" && printf "%s" "$OUT" | grep -Fq "kept in ${tex1%/}"'
f35_clean
branch f35u f35u.txt u
LAND_ENV_TESTS_SH="$FS" LAND_ENV_SUITES=tex_env LAND_OVERLAP_MIN_MEM_GIB=0 FAKE_SUITES=texfail LAND_CHECK_CMD=true expect "forge_035: a second failing run" 1 "failed podman suite" f35u
check "forge_035: the next failing run keeps the first run's logs and adds its own folder" '[ "$(ls -d "$LANDDIR"/tex-failed-logs/*/ | wc -l)" = 2 ] && [ -f "${tex1}doc.log" ]'
f35_clean
branch f35v f35v.txt v
LAND_ENV_TESTS_SH="$FS" LAND_ENV_SUITES=tex_env LAND_OVERLAP_MIN_MEM_GIB=0 FAKE_SUITES=texempty LAND_CHECK_CMD=true expect "forge_035: a run with no failed compile lands" 0 "landed f35v" f35v
check "forge_035: its empty log folder is removed, the kept ones stay, and nothing is announced" '[ "$(ls -d "$LANDDIR"/tex-failed-logs/*/ | wc -l)" = 2 ] && ! printf "%s" "$OUT" | grep -Fq "LuaLaTeX logs"'
# LAND_OVERLAP=no: after the check lines
f35_clean
branch f35c f35c.txt c
LAND_ENV_TESTS_SH="$FS" LAND_ENV_SUITES=mail_env LAND_OVERLAP=no LAND_CHECK_CMD='[ ! -e "$SUITES_MARK.start" ] && echo CHECK-BEFORE-SUITES' expect "forge_035: LAND_OVERLAP=no runs the suites after the check lines" 0 "real-server suites (podman): run after the other checks (LAND_OVERLAP=no)" f35c
check "forge_035: with LAND_OVERLAP=no the check line ran before the suites started, and their output is there" 'printf "%s" "$OUT" | grep -Fq CHECK-BEFORE-SUITES && ! printf "%s" "$OUT" | grep -Fq "started in the background" && printf "%s" "$OUT" | grep -Fq SUITE-LINE-3'
# too little memory
if [ -r /proc/meminfo ]; then
  f35_clean
  branch f35d f35d.txt d
  LAND_ENV_TESTS_SH="$FS" LAND_ENV_SUITES=mail_env LAND_OVERLAP_MIN_MEM_GIB=100000 LAND_CHECK_CMD='[ ! -e "$SUITES_MARK.start" ] && echo CHECK-BEFORE-SUITES' expect "forge_035: too little memory runs the suites after the check lines and says why" 0 "run after the other checks (only " f35d
  check "forge_035: the reason names the setting and the check line ran first" 'printf "%s" "$OUT" | grep -Fq "LAND_OVERLAP_MIN_MEM_GIB=100000" && printf "%s" "$OUT" | grep -Fq CHECK-BEFORE-SUITES && printf "%s" "$OUT" | grep -Fq SUITE-LINE-3'
fi
# --fail-fast with a failing check line stops the background job
f35_clean
branch f35e f35e.txt e
t0=$(date +%s)
LAND_ENV_TESTS_SH="$FS" LAND_ENV_SUITES=mail_env LAND_OVERLAP_MIN_MEM_GIB=0 FAKE_SUITES=hang LAND_CHECK_CMD="$WAIT_START"$'; false' expect "forge_035: --fail-fast with a failing check line fails the landing" 1 "check failed: " --fail-fast f35e
check "forge_035: --fail-fast sent TERM to the background suites, quickly, and left no process behind" '[ -e "$SUITES_MARK.term" ] && [ $(($(date +%s) - t0)) -lt 25 ] && ! pgrep -f "$FS" >/dev/null && last_hist | tr "\t" "\n" | grep -Eq "^real-server suites \(podman\)=[0-9]+$"'
# #1936: a stopped check waits until the suites took their servers down, and only then removes the worktree they do it from.
# stopped <branch> <mode> <check lines> <file to wait for>: a check that gets TERM (the script alone, not its children)
stopped() {
  f35_clean
  branch "$1" "$1.txt" "$1"
  LAND_ENV_TESTS_SH="$FS" LAND_ENV_SUITES=mail_env LAND_OVERLAP_MIN_MEM_GIB=0 FAKE_SUITES="$2" LAND_CHECK_CMD="$3" bash "$LAND" --check-only "$1" > "$TMP/$1.out" 2>&1 &
  local pid=$! i=0
  while [ ! -e "$4" ] && [ "$i" -lt 600 ]; do i=$((i + 1)); sleep 0.1; done
  kill -TERM "$pid"
  wait "$pid"
  GOT=$?
  OUT=$(cat "$TMP/$1.out")
}
ended_clean() { [ "$GOT" = 143 ] && [ -e "$SUITES_MARK.down" ] && [ ! -e "$SUITES_MARK.no-tree" ] && [ ! -e "$LANDDIR/check-worktree" ] && ! pgrep -f "$FS" >/dev/null; }
stopped f35k slowstop "$WAIT_START"$'; sleep 20; touch "$SUITES_MARK.late"' "$SUITES_MARK.start"
# the break: remove the two `trap 'on_signal …'` lines of land.sh
check "forge_035: a stopped check waits for the suites to take their servers down, then removes the worktree (#1936)" 'ended_clean && printf "%s" "$OUT" | grep -Fq "land.sh: stopped; waiting"'
# the break: run the checks of in_worktree in the foreground (no `&`); without the STOP in stop_tree it fails now and then
check "forge_035: ...and the step that ran was stopped, not waited for" '[ ! -e "$SUITES_MARK.late" ]'
# the break: empty SUITES_PID before the `wait` in suites_wait_bg
stopped f35l slowstop 'touch "$SUITES_MARK.late"' "$SUITES_MARK.late"
check "forge_035: the same when the check only waits for the suites" ended_clean
# the break: drop the case of $ENV_TESTS_SH in stop_tree
stopped f35m downing "$WAIT_START"$'; sleep 20' "$SUITES_MARK.start"
check "forge_035: a take-down that is going on is not ended by the stop" ended_clean
# a job in the background ignores SIGINT; what runs in the check worktree must not. Shown with the report command: the list of
# checks sets a trap of its own for INT, which hides it there
# the break: drop `trap - INT` in in_worktree
branch f35n f35n.txt n
# a caller that ignores SIGINT itself hands that on to everything here, so nothing can be told
if sh -c 'kill -INT $$'; then echo "SKIPPED: forge_035: what runs in the check worktree does not ignore SIGINT (this test was started with SIGINT ignored)"; else
LAND_CHECK_CMD=true LAND_REPORT_CMD='kill -INT $$; echo SIGINT-WAS-IGNORED' expect "forge_035: what runs in the check worktree does not ignore SIGINT" 1 "the lines-of-code report failed for f35n" f35n
fi
unset SUITES_MARK
export LAND_CHECK_CMD=true

# DEV-128, #979: the coverage check of a landing and a --check-only, with the stand-ins above. The stand-in test run counts its runs.
export COV_RUNS="$TMP/cov-runs"
: > "$COV_RUNS"
export LAND_CHECK_CMD=true LAND_NEXTEST_BUILD_CMD=true
export LAND_NEXTEST_RUN_CMD='echo run >> "$COV_RUNS"; echo running-the-tests'
cov_runs() { wc -l < "$COV_RUNS" | tr -d ' '; }
cov_calls() { grep -c "llvm-cov" "$FAKE_LOG" | tr -d ' '; }
branch_files() { # name file... (as above; defined here again for this part)
  local name=$1
  shift
  git checkout -q -b "$name" origin/main
  for f in "$@"; do mkdir -p "$(dirname "$f")"; printf '%s\n' "$name" >> "$f"; done
  git add -A && git commit -q -m "$name (Refs #1)"
  git push -q origin "$name"
  git checkout -q --detach
}
branch_files cv1 src/cov_one.rs
: > "$FAKE_LOG"
lcov_total 8000
expect "dev_128: a change of Rust code is measured, the total and the limit are printed" 0 "Limit: 59.50 %, distance to the limit: +20.50 points" --check-only cv1
check "dev_128: the instrumented run replaced the normal tests, they ran once" '[ "$(cov_runs)" = 1 ] && printf "%s" "$OUT" | grep -Fq "coverage check (DEV-128): measuring (replace"'
check "dev_128: the ratchet ran directly after the tests, before the later checks" 'printf "%s" "$OUT" | grep -n -e "-- nextest run" -e "-- coverage ratchet" -e "-- the tests left the user" | cut -d: -f2 | tr "\n" "|" | grep -Fq "nextest run|-- coverage ratchet (DEV-010, DEV-128)|-- the tests left"'
check "dev_128: the cheap checks ran first" 'printf "%s" "$OUT" | grep -n -e "cargo-llvm-cov is installed" -e "-- nextest run" | head -n 1 | grep -Fq "cargo-llvm-cov is installed"'
expect "dev_128: the same code is not measured again" 0 "not measured again: coverage check passed for this code" --check-only cv1
check "dev_128: ...but its tests still ran" '[ "$(cov_runs)" = 2 ]'
branch_files cv2 src/cov_two.rs
lcov_total 5000
expect "dev_128: a total below the limit fails the check" 1 "Coverage fell more than 0.5 points below the baseline" --check-only cv2
check "dev_128: ...and names the step and the worst file" 'printf "%s" "$OUT" | grep -Fq "failed step: coverage ratchet" && printf "%s" "$OUT" | grep -Fq "uncovered lines  src/big.rs"'
lcov_total 5960
expect "dev_128: a total just above the limit passes with the warning" 0 "WARNING: the total is only +0.1" --check-only cv2
branch_files cv3 src/cov_three.rs
lcov_total 8000
cv3_rc=0
FAKE_NO_LLVMCOV=1 bash "$LAND" --check-only cv3 > "$TMP/cv3.out" 2>&1 || cv3_rc=$?
N=$((N + 1))
if [ "$cv3_rc" = 1 ] && grep -Fq "cargo install cargo-llvm-cov --version 0.9.1 --locked" "$TMP/cv3.out" && grep -Fq "failed step: cargo-llvm-cov is installed" "$TMP/cv3.out"; then echo "ok $N - dev_128: a missing cargo-llvm-cov fails with the install command"; else echo "not ok $N - dev_128: a missing cargo-llvm-cov fails with the install command: $(cat "$TMP/cv3.out")"; FAILED=1; fi
check "dev_128: ...and the normal tests still ran" 'grep -Fq "running-the-tests" "$TMP/cv3.out"'
before=$(cov_calls)
branch cvd cvd.txt docs-only
expect "dev_128: a change without Rust code skips the check" 0 "not needed, the change touches no Rust code" --check-only cvd
check "dev_128: ...and does not call llvm-cov" '[ "$(cov_calls)" = "$before" ]'
branch_files cva crates/shale-addon-a/src/lib.rs
expect "dev_128: a change only in an add-on crate skips the check with a note" 0 "touches only add-on crates (BUILD-055)" --check-only cva
before=$(cov_calls)
expect "dev_128: --skip-coverage leaves the check out and says so" 0 "SKIPPED (--skip-coverage, only with the owner's word)" --check-only --skip-coverage cv3
check "dev_128: ...without a call of llvm-cov" '[ "$(cov_calls)" = "$before" ]'
expect "dev_128: a tree checked with --skip-coverage does not count for a landing without it" 0 "coverage check (DEV-128): measuring" cv3
check "dev_128: ...it is measured and lands" 'printf "%s" "$OUT" | grep -Fq "landed cv3" && ! printf "%s" "$OUT" | grep -Fq "SKIPPED: the checks"'
branch_files cv4 src/cov_four.rs
LAND_NEXTEST_RUN_CMD='exit 1' bash "$LAND" --check-only cv4 > "$TMP/cv4.out" 2>&1
check "dev_128: a failed test run gives no total, so no coverage record and no pass" 'grep -Fq "no total: the instrumented test run failed" "$TMP/cv4.out" && grep -Fq "failed step: coverage ratchet" "$TMP/cv4.out"'
: > "$COV_RUNS"
branch_files cv5 src/cov_five.rs
LAND_COVERAGE_MODE=separate bash "$LAND" --check-only cv5 > "$TMP/cv5.out" 2>&1
check "dev_128: the separate mode measures before the normal tests, which run too" '[ "$(cov_runs)" = 2 ] && grep -n -e "-- coverage run (instrumented" -e "-- coverage ratchet" -e "-- nextest run" "$TMP/cv5.out" | cut -d: -f2 | tr "\n" "|" | grep -Fq "coverage run (instrumented, DEV-128)|-- coverage ratchet (DEV-010, DEV-128)|-- nextest run"'
branch_files cv7 src/cov_seven.rs
bash "$LAND" --check-only cv7 > "$TMP/cv6-none.out" 2>&1
check "dev_128: without real-server suites only the instrumented build is made" 'grep -Fq -- "-- coverage build (instrumented, DEV-128)" "$TMP/cv6-none.out" && ! grep -Fq -- "-- nextest build" "$TMP/cv6-none.out"'
branch_files cv6 src/cov_six.rs
export SUITES_MARK="$TMP/suites-mark"
f35_clean
LAND_ENV_TESTS_SH="$FS" LAND_ENV_SUITES=mail_env LAND_OVERLAP_MIN_MEM_GIB=0 bash "$LAND" --check-only cv6 > "$TMP/cv6.out" 2>&1
check "dev_128: ...in that order (the stand-in starts the suites at the start; the real run starts them after the normal build)" 'awk "/^-- coverage build \(instrumented/ { a = NR } /^-- nextest build/ { b = NR } /started in the background/ { c = NR } /^-- nextest run/ { d = NR } /^-- coverage ratchet/ { e = NR } END { exit !(a && b && c && d && e && a < b && b < d && d < e) }" "$TMP/cv6.out"'
f35_clean

# #1837: a change whose list of names is far more than a pipe holds (64 KB). The first name is the one that counts; with a pipe
# into `grep -q` git is killed there and the pipeline reads as "no match".
# long_branch <name> <first file>: that file and 3000 more that sort after it
long_branch() {
  local name=$1 first=$2 pad i
  pad=$(printf '%090d' 0)
  git checkout -q -b "$name" origin/main
  mkdir -p "$(dirname "$first")" zz
  printf '%s\n' "$name" > "$first"
  for ((i = 1000; i < 4000; i++)); do : > "zz/$pad-$i"; done
  git add -A && git commit -q -m "$name (Refs #1)"
  git push -q origin "$name"
  git checkout -q --detach
}
long_branch big1 src/big_first.rs
# the break: pipe `git diff --name-only` into `grep -Eq` again in coverage_plan of land.sh
expect "dev_128: a very large change of Rust code is measured, not taken as one without" 0 "coverage check (DEV-128): measuring" --check-only big1
# a git that cannot list the changed files; everything else it does as ever
GITFAIL="$TMP/gitfail"
mkdir -p "$GITFAIL"
printf '#!/bin/sh\n[ "$1 $2" != "diff --name-only" ] || { echo "fatal: no list" >&2; exit 128; }\nexec "%s" "$@"\n' "$(command -v git)" > "$GITFAIL/git"
chmod +x "$GITFAIL/git"
# the break: drop the `|| { ...; return 1; }` of the list in coverage_plan
PATH="$GITFAIL:$PATH" expect "dev_128: a list of changed files that cannot be read stops the landing" 1 "git could not list the changed files" --check-only big1
unset LAND_NEXTEST_BUILD_CMD LAND_NEXTEST_RUN_CMD COV_RUNS

# the same with the real list of checks (no LAND_CHECK_CMD): every script it runs is a stand-in on main, cargo does nothing
REAL="$TMP/realbin"
mkdir -p "$REAL"
printf '#!/bin/sh\nexit 0\n' > "$REAL/cargo"
chmod +x "$REAL/cargo"
git checkout -q -b stubs origin/main
mkdir -p scripts .forgejo/scripts
for f in scripts/validate-docx.sh scripts/userguide-site.sh scripts/cross-check.sh scripts/check-temp-leftovers.sh .forgejo/scripts/check-commit-issues.sh .forgejo/scripts/check-property-rules.sh .forgejo/scripts/check-added-patterns.sh .forgejo/scripts/check-loc-featuresets.sh; do printf 'exit 0\n' > "$f"; done
printf 'echo no\n' > scripts/bench-tests-wanted.sh
printf '[ -z "${FAKE_SUITES_FAIL:-}" ] || [ "$1" != suites ] || exit 3\nexit 0\n' > .forgejo/scripts/env-tests.sh
git add -A && git commit -q -m "stubs (Refs #1)" && git push -q origin stubs && git checkout -q --detach
LAND_CHECK_CMD=true bash "$LAND" stubs > "$TMP/stubs.out" 2>&1
check "the stand-in scripts are on main" 'git fetch -q origin && git cat-file -e origin/main:scripts/userguide-site.sh'
long_branch big2 tools/matrix-seed/first.rs
# the break: pipe `git diff --name-only` into `grep -q` again in front of the matrix-seed clippy
LAND_CHECK_CMD= PATH="$REAL:$PATH" expect "forge_011: a very large change of tools/matrix-seed gets its clippy" 0 "-- cargo clippy (tools/matrix-seed)" --check-only --skip-coverage big2
# the break: drop the `|| { ...; return 1; }` of the list in front of the matrix-seed clippy
LAND_CHECK_CMD= PATH="$GITFAIL:$REAL:$PATH" expect "forge_011: ...and a list that cannot be read stops the landing there" 1 "git could not list the changed files" --check-only --skip-coverage big2
# the break: drop the `|| { ...; return 1; }` after `env-tests.sh suites`
LAND_CHECK_CMD= FAKE_SUITES_FAIL=1 PATH="$REAL:$PATH" expect "forge_011: a script that cannot name the suites stops the landing" 1 "could not name the real-server suites" --check-only --skip-coverage big2

# DEV-128, #1907: the instrumented build cleans the programs of earlier builds, the run of its tests does not. The real list of checks,
# with a cargo that writes down every clean and nextest call, `*` for one in the instrumented environment
CLEANBIN="$TMP/cleanbin"
mkdir -p "$CLEANBIN"
cat > "$CLEANBIN/cargo" <<'CARGO'
#!/bin/sh
mark=${CARGO_LLVM_COV_TARGET_DIR:+*}
case "$*" in
  "llvm-cov clean --workspace") echo "clean$mark" >> "$FAKE_SEQ" ;;
  "nextest run "*" --no-run "*) echo "build$mark" >> "$FAKE_SEQ" ;;
  "nextest run "*) echo "run$mark" >> "$FAKE_SEQ" ;;
esac
[ "$1" != llvm-cov ] || exec "$LLVM_COV_CARGO" "$@"
exit 0
CARGO
chmod +x "$CLEANBIN/cargo"
export FAKE_SEQ="$TMP/seq.txt" LLVM_COV_CARGO="$TMP/bin/cargo"
lcov_total 8000
seq_of() { paste -sd' ' "$FAKE_SEQ"; }
# clean_check <branch> <mode>: a check of a new Rust change; a caller that measures itself must not mark the calls
clean_check() {
  branch_files "$1" "src/$1.rs"
  : > "$FAKE_SEQ"
  env -u CARGO_LLVM_COV_TARGET_DIR LAND_CHECK_CMD= LAND_COVERAGE_MODE="$2" PATH="$CLEANBIN:$PATH" bash "$LAND" --check-only "$1" > "$TMP/$1.out" 2>&1
}
clean_check cln1 replace
# the break: `--fresh` in place of `--clean` in NEXTEST_BUILD_WRAP of land.sh, or `--clean` in NEXTEST_WRAP
check "dev_128: one clean, before the instrumented build, none before its run" '[ "$(seq_of)" = "clean* build* run*" ]'
clean_check cln2 separate
# the break: the same
check "dev_128: ...the same in the separate mode, and the normal build and run clean nothing" '[ "$(seq_of)" = "clean* build* run* build run" ]'
unset FAKE_SEQ LLVM_COV_CARGO

# FORGE-043 (ADR-0095): a failed macOS and Windows clippy is a note; every other check still stops. The stand-in of
# cross-check.sh fails while FAKE_CROSS_FAIL is set, the fake cargo's clippy while FAKE_CLIPPY_FAIL is.
printf '#!/bin/sh\n[ -z "${FAKE_CLIPPY_FAIL:-}" ] || [ "$1" != clippy ] || { echo "error: clippy says no" >&2; exit 101; }\nexit 0\n' > "$REAL/cargo"
git checkout -q -b cross-stub origin/main
printf '[ -z "${FAKE_CROSS_FAIL:-}" ] || { echo "error: no Windows"; exit 7; }\nexit 0\n' > scripts/cross-check.sh
git add -A && git commit -q -m "a stand-in that can fail (Refs #1813)" && git push -q origin cross-stub && git checkout -q --detach
LAND_CHECK_CMD=true bash "$LAND" cross-stub > "$TMP/cross-stub.out" 2>&1
git fetch -q origin
branch cr1 cr1.txt cr1
LAND_CHECK_CMD= FAKE_CROSS_FAIL=1 PATH="$REAL:$PATH" expect "forge_043: a failed cross-check alone lets a full check pass" 0 "checked cr1 merged" --check-only --skip-coverage cr1
cross_log=$(printf '%s\n' "$OUT" | sed -n 's/^land.sh: note: .*FAILED for cr1 .*; log: //p')
check "forge_043: the failure is said again after the result, with the path of its log" '[ "$(printf "%s\n" "$OUT" | tail -n 1 | grep -Fc "cross-check.sh) FAILED for cr1 and stopped nothing")" = 1 ] && grep -Fq "error: no Windows" "$cross_log"'
check_hist() { tail -n 1 "$LANDDIR/check-history.tsv"; }
check "forge_043: the history holds it as a note, not as a failed step" 'check_hist | grep -Fq "$(printf "\tcr1\tchecked\t\t")" && check_hist | tr "\t" "\n" | grep -Fxq "note[cross-check]=failed"'
check "forge_043: the check is recorded as a passed tree, and no failed step is kept" '[ "$(tail -n 1 "$LANDDIR/passed-trees.tsv" | cut -f5)" = cr1 ] && ! grep -v "^#" "$LANDDIR/failed-steps.txt" | grep -q .'
before=$(git rev-parse origin/main)
branch cr2 cr2.txt cr2
LAND_CHECK_CMD= FAKE_CROSS_FAIL=1 PATH="$REAL:$PATH" expect "forge_043: a failed cross-check does not stop a landing" 0 "landed cr2" --skip-coverage cr2
check "forge_043: that landing pushed and said it" '! main_is $before && printf "%s" "$OUT" | grep -Fq "FAILED for cr2 and stopped nothing" && last_hist | grep -Fq "note[cross-check]=failed"'
before=$(git rev-parse origin/main)
passed=$(wc -l < "$LANDDIR/passed-trees.tsv")
branch cr3 cr3.txt cr3
LAND_CHECK_CMD= FAKE_CROSS_FAIL=1 FAKE_CLIPPY_FAIL=1 PATH="$REAL:$PATH" expect "forge_043: another failed step beside a failed cross-check still stops the landing" 1 "a check failed for cr3" --skip-coverage cr3
check "forge_043: nothing pushed or recorded as passed; the other step is the failed one, the cross-check is not among them" 'main_is $before && [ "$(wc -l < "$LANDDIR/passed-trees.tsv")" = "$passed" ] && grep -Fxq "cargo clippy" "$LANDDIR/failed-steps.txt" && ! grep -Fq "cross-check" "$LANDDIR/failed-steps.txt" && last_hist | grep -Fq "$(printf "\tcr3\tfailed\tcargo clippy\t")" && printf "%s" "$OUT" | grep -Fq "FAILED for cr3 and stopped nothing"'
branch cr4 cr4.txt cr4
LAND_CHECK_CMD= PATH="$REAL:$PATH" expect "forge_043: a green cross-check leaves no note" 0 "checked cr4 merged" --check-only --skip-coverage cr4
check "forge_043: neither on the screen nor in the history" '! printf "%s" "$OUT" | grep -Fq "stopped nothing" && check_hist | grep -Fq "$(printf "\tcr4\tchecked\t")" && ! check_hist | grep -Fq "note[cross-check]"'

# FORGE-035, #1936: the suites end before the program is compiled again with its tests (`--features bench`, `--release`), the clippy
# steps go on beside them. The real list of checks; the fake cargo writes down whether the suites had ended when a step began.
cat > "$REAL/cargo" <<'CARGO'
#!/bin/sh
ended=beside; [ ! -e "$SUITES_MARK.done" ] || ended=after
case "$*" in
  "clippy "*) echo "clippy $ended" >> "$FAKE_SEQ"; touch "$SUITES_MARK.clippy" ;;
  "test "*" --features bench "*--no-run) echo "bench $ended" >> "$FAKE_SEQ" ;;
  "test "*" --release "*--no-run*) echo "release $ended" >> "$FAKE_SEQ" ;;
esac
exit 0
CARGO
git checkout -q -b suites-stub origin/main
printf '[ "$1" != suites ] || echo mail_env\nexit 0\n' > .forgejo/scripts/env-tests.sh
git add -A && git commit -q -m "a stand-in that names a suite (Refs #1936)" && git push -q origin suites-stub && git checkout -q --detach
LAND_CHECK_CMD=true bash "$LAND" suites-stub > "$TMP/suites-stub.out" 2>&1
git fetch -q origin
export FAKE_SEQ="$TMP/order-seq.txt" SUITES_MARK="$TMP/order-mark"
# order_check <branch> <mode of the suites> <option>…: a check with --release
order_check() {
  local b=$1 mode=$2
  shift 2
  f35_clean
  : > "$FAKE_SEQ"
  branch "$b" "$b.txt" "$b"
  OUT=$(LAND_CHECK_CMD= LAND_ENV_TESTS_SH="$FS" LAND_OVERLAP_MIN_MEM_GIB=0 FAKE_SUITES="$mode" PATH="$REAL:$PATH" bash "$LAND" --check-only --release --skip-coverage "$@" "$b" 2>&1)
}
order_check so1 gate
# the break: drop `suites_before_big_build` in front of the bench step (both read `beside`)
check "forge_035: the suites ended before the bench tests and the release tests compile (#1936)" 'grep -Fxq "bench after" "$FAKE_SEQ" && grep -Fxq "release after" "$FAKE_SEQ" && ! grep -Eq "^(bench|release) beside" "$FAKE_SEQ"'
# the break: move `suites_before_big_build` in front of the clippy steps
check "forge_035: ...and clippy still ran beside them" 'grep -Fxq "clippy beside" "$FAKE_SEQ" && ! printf "%s" "$OUT" | grep -Fq NO-CLIPPY-BESIDE'
order_check so2 gatefail
# the break: `|| return 1` in place of the ANY_FAILED branch in suites_finish
check "forge_035: a red suite counts once and the later steps still run" 'grep -Fxq "bench after" "$FAKE_SEQ" && grep -Fxq "release after" "$FAKE_SEQ" && [ "$(printf "%s\n" "$OUT" | grep -Fc "failed step: real-server suites (podman)")" = 1 ] && [ "$(grep -v "^#" "$LANDDIR/failed-suites.txt")" = mail_env ] && [ "$(grep -Fxc "real-server suites (podman)" "$LANDDIR/failed-steps.txt")" = 1 ]'
order_check so3 gatefail --fail-fast
# the break: drop `|| return 1` after suites_before_big_build
check "forge_035: with --fail-fast a red suite ends the list before the bench step" '[ -s "$FAKE_SEQ" ] && ! grep -Eq "^(bench|release)" "$FAKE_SEQ" && grep -Fxq "real-server suites (podman)" "$LANDDIR/failed-steps.txt"'
unset FAKE_SEQ SUITES_MARK
export LAND_CHECK_CMD=true

# the lock held by a release script (FORGE-011, #348): trusted only from the parent that names itself
LOCK="$(git rev-parse --path-format=absolute --git-common-dir)/land/lock"
branch locked j.txt j
N=$((N + 1))
if (exec 7>"$LOCK"; flock 7; SHALE_LAND_LOCK_HELD=bogus timeout 3 bash "$LAND" locked 8>&- 9>&- > "$TMP/wait.out" 2>&1; [ $? = 124 ] && grep -Fq "waiting" "$TMP/wait.out"); then
  echo "ok $N - a held lock is waited for, whatever SHALE_LAND_LOCK_HELD says"
else
  echo "not ok $N - a held lock is waited for, whatever SHALE_LAND_LOCK_HELD says"; FAILED=1
fi
N=$((N + 1))
if (exec 7>"$LOCK"; flock 7; SHALE_LAND_LOCK_HELD=$BASHPID bash "$LAND" locked 7>&- > "$TMP/held.out" 2>&1; [ $? = 0 ] && grep -Fq "landed locked" "$TMP/held.out"); then
  echo "ok $N - the parent that holds the lock lands without waiting for it"
else
  echo "not ok $N - the parent that holds the lock lands without waiting for it"; FAILED=1
fi

exit "$FAILED"
