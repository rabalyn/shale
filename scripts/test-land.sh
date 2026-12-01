#!/bin/bash
# Tests scripts/land.sh on a throwaway remote and clone (spec FORGE-011). The cargo checks are
# replaced by LAND_CHECK_CMD, so the test is about merging, refusing and pushing.
#   bash scripts/test-land.sh
set -u
# the person's own settings must not leak into the test (DEV-025)
unset SHALE_TEX_MIRROR SHALE_TEX_INSTALL_REPOSITORY SHALE_TEX_ENV_REPOSITORY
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

# the test lock and the build slots are the test's own, not the machine's (FORGE-025)
export SHALE_TEST_LOCK="$TMP/test.lock" SHALE_BUILD_SLOTS_DIR="$TMP/slots"
mkdir -p "$SHALE_BUILD_SLOTS_DIR"

git init -q --bare "$TMP/remote.git"
git clone -q "$TMP/remote.git" "$TMP/work" 2>/dev/null
cd "$TMP/work" || exit 1
printf 'one\n' > a.txt
git add a.txt && git commit -q -m "Start (Refs #1)" && git push -q origin main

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
export LAND_CHECK_CMD='test -f "$(git rev-parse --path-format=absolute --git-common-dir)/land/current"'
branch running r.txt r
expect "current exists while the checks run" 0 "landed running" running
export LAND_CHECK_CMD=true
before=$(git rev-parse origin/main)

branch broken d.txt d
export LAND_CHECK_CMD=false
expect "a failing check pushes nothing" 1 "a check failed for broken" broken
check "main is unchanged after a failing check" "main_is $before"
check "history: a failing check names its step" 'hist_is failed broken false && hist_has false'
# a failing step stops the checks even when a later one passes (the bug that landed a red tree)
export LAND_CHECK_CMD=$'false\ntrue'
expect "a failing step is not hidden by a passing one after it" 1 "check failed: false" broken
check "main is unchanged after a failing step" "main_is $before"
check "history: only the steps that ran are recorded" 'hist_is failed broken false && ! hist_has true'
export LAND_CHECK_CMD='test -f d.txt'
expect "the checks run in the merged tree" 0 "landed broken" broken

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

# FORGE-024, #830: the tests are built and run as two steps (history.tsv has `nextest build=` and `nextest run=`), and the
# JUnit report of the run is kept as the latest one, with a line for the trend; the report script reads it
export LAND_NEXTEST_BUILD_CMD='echo building-the-tests'
export LAND_NEXTEST_RUN_CMD='mkdir -p "$CARGO_TARGET_DIR/nextest/land" && printf "%s\n" "<testsuites><testsuite name=\"shale\">" "<testcase name=\"mail::imap::slow_one\" classname=\"shale\" time=\"41.5\"></testcase>" "<testcase name=\"calendar::quick\" classname=\"shale\" time=\"0.25\"></testcase>" "</testsuite></testsuites>" > "$CARGO_TARGET_DIR/nextest/land/junit.xml"; echo running-the-tests'
branch nx1 nx1.txt nx1
expect "forge_024: the tests are built, then run" 0 "landed nx1" nx1
check "forge_024: the landing output names both steps" 'printf "%s" "$OUT" | grep -Fq -- "-- nextest build" && printf "%s" "$OUT" | grep -Fq -- "-- nextest run" && printf "%s" "$OUT" | grep -Fq building-the-tests'
check "forge_024: history.tsv has the build and the run time as two fields" 'hist_has "nextest build" && hist_has "nextest run"'
check "forge_024: the build comes before the run" 'last_hist | awk -F"\t" "{ for (i = 7; i <= NF; i++) { if (\$i ~ /^nextest build=/) b = i; if (\$i ~ /^nextest run=/) r = i } } END { exit !(b && r && b < r) }"'
check "forge_024: the JUnit report of the run is kept in the land folder" 'grep -Fq mail::imap::slow_one "$LANDDIR/test-junit.xml"'
check "forge_024: the landing output has the totals and the slow test" 'printf "%s" "$OUT" | grep -Fq "tests: 2" && printf "%s" "$OUT" | grep -Fq "mail::imap::slow_one"'
check "forge_024: the trend file has one line with the branch, count and slowest test" '[ "$(wc -l < "$LANDDIR/test-times.tsv")" = 1 ] && awk -F"\t" "\$2 == \"nx1\" && \$3 == 2 && \$6 == 41.5 && \$7 == \"mail::imap::slow_one\" { ok = 1 } END { exit !ok }" "$LANDDIR/test-times.tsv"'
branch nx2 nx2.txt nx2
export LAND_NEXTEST_RUN_CMD='exit 1'
before=$(git rev-parse origin/main)
expect "forge_024: failing tests fail the landing" 1 "check failed: nextest run" nx2
check "forge_024: failing tests land nothing and the history names the step" "main_is $before && hist_is failed nx2 'nextest run'"
unset LAND_NEXTEST_BUILD_CMD LAND_NEXTEST_RUN_CMD

# FORGE-025, #829: the run of the tests takes the machine-wide test lock (scripts/test-lock.sh), the compile does not;
# the holder is written to <lock>.who while it runs; history.tsv gets `ctx[<step>]=lock:…,slots:…` fields appended
export LAND_NEXTEST_BUILD_CMD='echo building-the-tests'
export LAND_NEXTEST_RUN_CMD='cat "$SHALE_TEST_LOCK.who" > "$TMP_WHO"; echo running-the-tests'
export TMP_WHO="$TMP/who.seen"
branch lk1 lk1.txt lk1
printf '%s %s /somewhere :: cargo build\n' "$$" "$(date +%H:%M:%S)" > "$SHALE_BUILD_SLOTS_DIR/slot1.who"
: > "$SHALE_BUILD_SLOTS_DIR/slot2.who"
expect "forge_025: the tests run with the test lock free" 0 "landed lk1" lk1
check "forge_025: the .who line has pid, ISO time, directory and command while the tests run" 'grep -Eq "^[0-9]+ [0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9:]+[+-][0-9:]+ .+ :: .*sh -c" "$TMP_WHO"'
check "forge_025: the .who line is gone when they end" '[ ! -e "$SHALE_TEST_LOCK.who" ]'
check "forge_025: history.tsv appends ctx fields (lock free, the build slots in use counted) after the step fields" 'last_hist | awk -F"\t" "{ for (i = 7; i <= NF; i++) { if (\$i ~ /^ctx\[nextest run\]=lock:no,slots:1\$/) c = i; if (\$i ~ /^nextest run=[0-9]+\$/) r = i } } END { exit !(c && r && r < c) }"'
rm -f "$SHALE_BUILD_SLOTS_DIR/slot1.who"
branch lk2 lk2.txt lk2
N=$((N + 1))
(exec 6>>"$SHALE_TEST_LOCK"; flock 6; printf '%s 2026-12-01T09:00:00+01:00 /other/work :: cargo nextest run --locked\n' "$BASHPID" > "$SHALE_TEST_LOCK.who"; sleep 6) 8>&- 9>&- &
HOLDER=$!
sleep 1
OUT=$(timeout 4 bash "$LAND" lk2 2>&1); GOT=$?
if [ "$GOT" = 124 ] && printf '%s' "$OUT" | grep -Fq "building-the-tests" && printf '%s' "$OUT" | grep -Fq "test-lock: waiting for the test run of" && ! printf '%s' "$OUT" | grep -Fq running-the-tests; then
  echo "ok $N - forge_025: while another test run holds the lock, the tests wait, the compile does not, and the holder is named"
else
  echo "not ok $N - forge_025: a held test lock is waited for (exit $GOT): $OUT"; FAILED=1
fi
check "forge_025: the message names the holder's command and directory" 'printf "%s" "$OUT" | grep -Fq "/other/work :: cargo nextest run --locked"'
wait "$HOLDER" 2>/dev/null
sleep 1 # the run the timeout left behind takes the lock now, runs its two commands and ends
rm -f "$SHALE_TEST_LOCK.who"
before=$(git rev-parse origin/main)
git fetch -q origin
(exec 6>>"$SHALE_TEST_LOCK"; flock 6; sleep 2) 8>&- 9>&- &
HOLDER=$!
sleep 0.5
expect "forge_025: when the other run ends, the waiting tests run and the landing lands" 0 "landed lk2" lk2
wait "$HOLDER" 2>/dev/null
check "forge_025: the step that waited has lock:yes in the history" 'last_hist | tr "\t" "\n" | grep -Fxq "ctx[nextest run]=lock:yes,slots:0"'
check "forge_025: the build step is not under the lock (lock:yes comes from the run only)" 'last_hist | tr "\t" "\n" | grep -Eq "^nextest build=[0-9]+$"'
unset LAND_NEXTEST_BUILD_CMD LAND_NEXTEST_RUN_CMD TMP_WHO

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
