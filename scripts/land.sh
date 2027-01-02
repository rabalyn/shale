#!/bin/bash
# Lands branches on `main` locally (FORGE-011, ADR-0016): for each branch, in the order given,
# it merges the branch into the current `origin/main` in a worktree of its own, runs the checks
# there and pushes `main` only when all of them pass. One landing at a time: a lock in the git
# folder makes a second `land.sh` (another agent) wait.
#
#   scripts/land.sh [--release] [--all-tests] [--no-env-tests] [--coverage-report] [--skip-coverage] [--fail-fast] [--recheck] <branch>…
#   scripts/land.sh --check-only [--release] [--all-tests] [--no-env-tests] [--coverage-report] [--skip-coverage] [--fail-fast] <branch>
#   scripts/land.sh --rerun-failed [--all-tests] [--no-env-tests] <branch>
#
# Every failure in one run (FORGE-024, #859): the checks below all run even after one failed (keep-going,
# for a landing and a check alike; --fail-fast stops at the first failure as before). The output of each
# step is also kept in a log file (`<git dir>/land/logs/`, `check-logs/` for a check), and a run that
# failed ends with a summary of every failed step, test and podman suite with the log of each, and writes
# `failed-tests.txt` (`<nextest binary id> <test>` per line), `failed-suites.txt` and `failed-steps.txt` in
# `<git dir>/land/`, each starting with `# <branch>`. A landing still pushes `main` only when every check
# passed. --check-only is the check for a batch branch (`dev/<name>`): it merges the branch into the current
# `origin/main` in a worktree of its own, exactly as a landing does (so its result holds for the landing,
# and a conflict is reported the same way), runs every check and says the result, but never makes the
# lines-of-code commit, never pushes and never moves the local `main`. It has a lock, a worktree and a
# sandbox of its own, so a landing never waits for it (they share only the build folder, which cargo
# locks while it builds). --rerun-failed merges again (the branch may have been fixed since) and runs only
# the tests of `failed-tests.txt` (nextest filterset `binary_id(=ID) & test(=NAME)` for each, exact) and the
# podman suites of `failed-suites.txt`, then updates the files; other failed steps (fmt, clippy, …) are
# listed, not run again: fix them and run --check-only. It needs the record of the same branch.
# The `cargo test --release` step (#1083) records the failed tests it can name from the libtest output as `release:<target> <test>` lines
# of `failed-tests.txt` (`<target>` is the cargo flag of the failed test binary with `=` for its space: `release:-p=shale=--bin=shale`,
# `release:--lib`, `release:--test=name`); --rerun-failed runs them again with `cargo test --release --locked <target> -- --exact <test>…`.
# That step (#1908, #1911) runs with --no-fail-fast and with scripts/release-test-parts.sh as cargo's runner: `shale`'s tests run
# in SHALE_RELEASE_TEST_PARTS (default 6) processes one after another, and the step `every release test ran (#1908)` after it is red
# unless every test program cargo built ran to its end (and every part of `shale`), each failure has a name, and cargo came to its end.
#
# The coverage check (DEV-128, #979; DEV-010): the CI job `coverage` fails a release at the very end when the total line coverage is more
# than 0.5 points below `.forgejo/coverage-baseline`, so a landing and a --check-only measure it first, with the options of the CI job
# (scripts/coverage-check.sh). It runs when the change touches `*.rs`, a Cargo.toml or Cargo.lock, and is not needed for documents or
# scripts only. It is not measured again when scripts/coverage-check.sh finds a passed record for the same code (a pass makes a record,
# keyed by a hash of the code that ignores the version of the package, so a version bump, the changelog and documents keep it valid).
# A change that only touches add-on crates (BUILD-055) has no total of the whole program, so it skips the check with a note and leaves no
# record: the release scripts then ask for a run of scripts/coverage-check.sh. The first steps are the cheap ones: cargo-llvm-cov must be
# installed (else the step fails with the install command, no silent skip) and `.forgejo/scripts/test-check-coverage.sh` passes. Then the
# instrumented test run (`cargo nextest run` in the environment of `cargo llvm-cov show-env --sh`, target folder `<git dir>/land/target-cov`
# as it is; the profile file name is show-env's without `%p`: one pooled file per test binary and merge slot, not one per test process)
# REPLACES the normal `nextest run` step, so the tests run once, and the ratchet (`coverage-check.sh report --in-env`) is checked directly
# after it, before the real-server suites are waited for. Never two compiles at once: the instrumented build comes first and, only when
# real-server suites will run (they need the normal binaries), the normal `nextest build` after it; the suites start then, beside the run. LAND_COVERAGE_MODE=separate keeps the normal step and
# runs the instrumented one before it. A failed instrumented run fails the ratchet step too (no total of a failed run), so a --rerun-failed
# never records the tree as passed. The test times of the instrumented run are not kept (FORGE-026). --skip-coverage leaves the check out
# and says so; it is for the owner's word only, and a tree checked with it does not count for a landing without it (passed-trees.tsv, column 7).
#
# --coverage-report (DEV-098, #882): after the tests, one more step runs them again instrumented (`cargo llvm-cov nextest --lcov`, its
# own target folder LAND_COV_TARGET_DIR, default `<git dir>/land/target-cov`) and lists the lines the change added or changed in `src/**/*.rs` that no test ran
# (`scripts/diff-coverage.sh`). A report only: the step never fails a landing or a check, it is skipped with a note when
# `cargo llvm-cov` is missing, and the normal nextest step stays as it is (the instrumented run is an extra run, so it is opt-in).
# LAND_COVERAGE_CMD replaces the llvm-cov command (it must write the lcov file named by $LAND_COVERAGE_LCOV; the test of this script).
# The same tree is not checked twice (FORGE-034, #1047): a passing --check-only (and a --rerun-failed of the same merged tree after which
# no failure is recorded any more) appends the merged tree's hash, its flags (--release, env tests) and the time to
# `<git dir>/land/passed-trees.tsv` (last 50 lines; column 8 says whether it ran --all-tests, which the release scripts need as the
# proof of a full check, FORGE-042). A landing whose merge has the same tree, flags at least as strict and a
# record younger than LAND_PASSED_MAX_AGE seconds (default 43200, 12 h: some tests depend on the date) skips the checks, says so
# and still makes the lines-of-code report, merges and pushes. --recheck runs the checks anyway.
#
# The real-server suites run beside the other checks (FORGE-035, #1047): once the nextest step passed, `env-tests.sh run` starts in
# the background (output only in its step log, printed whole at the end) while the foreground runs the guide check, the
# clippy variants (with their own target folder LAND_LINT_TARGET_DIR, default `<git dir>/land/target-lint`) and the cross-check.
# It is waited for before the benchmark tests and the release tests, which compile the whole program again (12 to 13 GB, #1936). Only when MemAvailable is at least LAND_OVERLAP_MIN_MEM_GIB GiB (default 12); LAND_OVERLAP=no runs them
# at the end as before. --fail-fast or an interrupt stops the background job with TERM; an interrupted
# run (INT, TERM) removes its worktree only when the checks have ended and the suites have taken their servers down.
#
# The nextest steps test the cargo packages `.forgejo/scripts/env-tests.sh packages <base> HEAD` names (BUILD-055, #1045): only the
# add-on crates (and their mapped env dirs) when nothing else changed, else the whole workspace; --release and --all-tests
# (a release check, BUILD-013) test the whole workspace without asking, and so does --rerun-failed with --all-tests. --all-tests also
# runs every real-server suite with the TeX install and template import (SHALE_ENV_TESTS_ALL=yes, FORGE-042).
#
# A branch is a local branch if one has the name, else `origin/<branch>`, else any commit.
# The checks: every new commit names an issue (FORGE-008), a changed or removed property test changes
# its spec row too or a commit says `rule-unchanged: ID why` (DEV-043), no added `.rs` line matches a failing evasion pattern
# (`.ok();`, `cfg!(test)`, `#[allow(`, `#[coverage(off)]`, a bare `#[ignore]`) without a `pattern-ok: reason` comment or commit line
# (DEV-060; `let _ =` and `_ =>` are only listed for review), every top-level module in a feature set of `tools/loc-report/featuresets.toml` (DEV-063), `cargo fmt --check` (also of `tools/matrix-seed`, whose clippy runs when the change touches it), clippy with
# `-D warnings` for Linux (also with `--features bench`), and for macOS and Windows (`scripts/cross-check.sh`, the one check that
# only leaves a note when it fails, FORGE-043), the Word schemas of the docx tests fetched into their cache (`scripts/validate-docx.sh --fetch`, DEV-036), `cargo nextest run --locked --no-fail-fast` (#451; cargo-nextest is required, a landing without it stops at the start; `--test-threads` from RUST_TEST_THREADS or the cargo config's [env], because nextest does not read it itself; also `cargo test --features bench bench::` when the change touches the harness or its features, `scripts/bench-tests-wanted.sh` (BUILD-035, #449, #1047), or with --release, and also `cargo test --release` with --release, CHAT-008), and the real-server
# suites of tests/caldav-env, tests/mail-env, tests/forgejo-env, tests/zammad-env, tests/forge-env and tests/xwiki-env, the LuaLaTeX suite of tests/tex-env, the Playwright suite of the browser extension (tests/ext-env, no network at test time) and the suite `matrix_env` against the
# Matrix test stack on the homelab (CHAT-240; no podman stack, the LAN and ~/.config/shale-test/matrix-env.env), each only when the
# change touches its code or environment (`.forgejo/scripts/env-tests.sh suites`, #447); --no-env-tests skips them and
# says so. When they passed, a last step makes the lines-of-code report (DEV-045, `cargo run -q --locked
# --example loc_report -- --out docs/loc-report.md`) and, when `docs/loc-report.md`, `docs/loc-history.svg`,
# `docs/loc-history.tsv` (the chart per tag and its counts, DEV-046) or `docs/loc-features.tsv` (the lines per
# feature, DEV-245) changed, commits them on
# top of the merge as `no-issue: lines-of-code report for <branch> (DEV-045)`; it is pushed with the merge.
# After the tests, `scripts/userguide-site.sh --check` builds the user guide as a website with its own settings (DEV-062, #831: the
# program's site export and Hugo, offline, no Pagefind; it says so and passes when `hugo` is missing).
# The checks (and the podman suites) run with XDG_CONFIG_HOME, XDG_DATA_HOME, XDG_CACHE_HOME and
# XDG_STATE_HOME pointed at a fresh empty folder in `<git dir>/land/xdg-sandbox` (with `containers` in its data and config
# folders linked to the real ones when they exist: rootless podman keeps its images there), and a last step fails the landing when
# a `shale` folder is in it (DEV-047, #685): tests never touch the owner's real settings, data, cache or secrets. Afterwards the
# `shale-test-home-<pid>` folders the test processes made in the temp folder (and whose process is gone) are removed.
# A report that cannot be made fails the landing like a failed check. A merge conflict is not resolved here: merge `origin/main` into the branch, resolve
# it there and run land.sh again. After the push the local branch `main` is fast-forwarded to
# the landed commit (in the worktree that has it checked out, when that one is clean), so new
# sessions start from it; when it has commits of its own or its checkout has changes, it is left
# as it is and the script says why (ADR-0018).
#
# The worktree and the build folder stay in `<git dir>/land/`, so the next landing builds only
# what changed. The build folders can be set from outside (#1171): LAND_TARGET_DIR (default `<git dir>/land/target`),
# LAND_COV_TARGET_DIR (`.../target-cov`) and LAND_LINT_TARGET_DIR (`.../target-lint`); land.sh never deletes them. Environment, for the test of this script: LAND_REMOTE (default origin),
# LAND_CHECK_CMD (a shell command run in the worktree instead of the checks above; the user's-folders check still follows),
# LAND_ENV_TESTS_SH (the script `run` of the podman suites, default .forgejo/scripts/env-tests.sh; the test of --rerun-failed),
# LAND_ENV_SUITES (a suite list: with LAND_CHECK_CMD, `$LAND_ENV_TESTS_SH run` runs with it as the real-server suites, started in the
# background before the check lines like the real ones; the test of FORGE-035),
# LAND_REPORT_CMD (a shell command run in the worktree instead of the report command of DEV-045),
# SHALE_LAND_LOCK_HELD=<pid of the parent> (the parent holds the lock already: release scripts).
#
# A TeX Live mirror (DEV-025, #371): the real TeX Live install test and the TeX test image take TeX
# Live from the public default unless a local setting names a mirror of `tlnet`: the environment
# variable SHALE_TEX_MIRROR (a URL), else the first line of `<git dir>/land/tex-mirror` that is not
# empty or a `#` comment. The file is in the git folder, so it is never committed and every worktree
# shares it. The URL starts with https:// or http:// (else exit 2); a trailing / is dropped. It is
# passed on as SHALE_TEX_INSTALL_REPOSITORY and SHALE_TEX_ENV_REPOSITORY (not when the person set
# those already). The line "TeX Live: …" at the start says which one is used. CI does not read it.
set -euo pipefail

REMOTE=${LAND_REMOTE:-origin}
LAND_SCRIPTS=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
RELEASE=no
ALL_TESTS=no
ENV_TESTS=yes
# the cargo packages the nextest steps test (BUILD-055): everything, until run_checks or run_rerun narrows it to the add-on crates a change touches
NEXTEST_PKGS=(--workspace)
# and the filterset that goes with the add-on selection (`env-tests.sh filter`, the host-side tests of the add-ons): empty = none
NEXTEST_FILTER=
COVERAGE_REPORT=no
# the coverage check of DEV-128 (#979): COVERAGE yes, or skip (--skip-coverage); COV_ACTIVE: this run measures; COV_REPLACE: the
# instrumented run is the `nextest run` step; NEXTEST_WRAP, NEXTEST_BUILD_WRAP: the command words that put a nextest run, and the
# build of its tests, into the instrumented environment
COVERAGE=yes
COV_ACTIVE=no
COV_REPLACE=no
COV_MODE=${LAND_COVERAGE_MODE:-replace}
NEXTEST_WRAP=()
NEXTEST_BUILD_WRAP=()
MODE=land
RECHECK=no
KEEP_GOING=yes
BRANCHES=()
for a in "$@"; do
  case $a in
    --release) RELEASE=yes ;;
    --all-tests) ALL_TESTS=yes ;;
    --no-env-tests) ENV_TESTS=no ;;
    --coverage-report) COVERAGE_REPORT=yes ;;
    --skip-coverage) COVERAGE=skip ;;
    --recheck) RECHECK=yes ;;
    --check-only) MODE=check ;;
    --rerun-failed) MODE=rerun ;;
    --keep-going) KEEP_GOING=yes ;;
    --fail-fast) KEEP_GOING=no ;;
    -h|--help) sed -n '2,/^set -euo/{/^#/p}' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    -*) echo "land.sh: unknown option $a" >&2; exit 2 ;;
    *) BRANCHES+=("$a") ;;
  esac
done
# --all-tests also runs every real-server suite, the heavy TeX ones included (env-tests.sh, FORGE-042: the only full run there is)
if [ "$ALL_TESTS" = yes ]; then export SHALE_ENV_TESTS_ALL=yes; else unset SHALE_ENV_TESTS_ALL; fi
if [ ${#BRANCHES[@]} -eq 0 ]; then
  echo "usage: scripts/land.sh [--release] [--all-tests] [--no-env-tests] [--coverage-report] [--skip-coverage] [--fail-fast] [--recheck] <branch>…" >&2
  echo "       scripts/land.sh --check-only [--release] [--all-tests] [--no-env-tests] [--coverage-report] [--skip-coverage] <branch>" >&2
  echo "       scripts/land.sh --rerun-failed [--all-tests] [--no-env-tests] <branch>" >&2
  exit 2
fi
if [ "$MODE" != land ] && [ ${#BRANCHES[@]} -ne 1 ]; then
  echo "land.sh: --check-only and --rerun-failed take exactly one branch" >&2
  exit 2
fi

# The main test step runs with cargo-nextest (FORGE-011, #451): no silent fallback to `cargo test`,
# so a missing tool stops the landing before anything is merged or built. (LAND_CHECK_CMD replaces
# the checks, so it needs no nextest.)
if [ -z "${LAND_CHECK_CMD:-}" ] && ! cargo nextest --version >/dev/null 2>&1; then
  echo "land.sh: cargo-nextest is missing: install it with: cargo install cargo-nextest --locked" >&2
  exit 2
fi

COMMON=$(git rev-parse --path-format=absolute --git-common-dir)
HOME_DIR="$COMMON/land"
mkdir -p "$HOME_DIR"
# A landing and a check (--check-only, --rerun-failed) share the build folder (cargo serializes its
# own builds there) and nothing else: each has a worktree, a sandbox of user folders, a lock, a
# record of the running step, a history and a folder of step logs of its own, so a check never
# waits for a landing nor a landing for a check (FORGE-024).
if [ "$MODE" = land ]; then P=""; else P="check-"; fi
WT="$HOME_DIR/${P}worktree"
LOCK_FILE="$HOME_DIR/${P}lock"
LOGS="$HOME_DIR/${P}logs"
FAILED_TESTS="$HOME_DIR/failed-tests.txt"
FAILED_SUITES="$HOME_DIR/failed-suites.txt"
FAILED_STEPS="$HOME_DIR/failed-steps.txt"
PASSED_TREES="$HOME_DIR/passed-trees.tsv"
LAST_CHECK="$HOME_DIR/last-check.tsv"
COV_TARGET="$HOME_DIR/target-cov"
COV_LCOV="$HOME_DIR/${P}coverage.lcov"
# the release tests (#1908, #1911): the programs cargo built, the runner's notes, cargo's output and exit status
REL_BUILT="$HOME_DIR/${P}release-built"
REL_REPORT="$HOME_DIR/${P}release-report"
REL_LOG="$HOME_DIR/${P}release-run.log"
REL_STATUS="$HOME_DIR/${P}release-run.status"
ENV_TESTS_SH=${LAND_ENV_TESTS_SH:-.forgejo/scripts/env-tests.sh}
# The three build folders can be set from outside (FORGE-011, #1171): LAND_TARGET_DIR (the build folder, default $HOME_DIR/target),
# LAND_COV_TARGET_DIR (the instrumented run of --coverage-report, default $HOME_DIR/target-cov) and LAND_LINT_TARGET_DIR (clippy and the
# cross-check, default $HOME_DIR/target-lint). land.sh never removes one of them or anything in it except the junit file of its own
# nextest run; whoever sets them owns them (they may be the build folders shared by whoever holds the build turn).
export CARGO_TARGET_DIR="${LAND_TARGET_DIR:-$HOME_DIR/target}"
# no kept compiler state: rustc 1.100.0 crashes on that of shale-addon-matrix ("encountered incremental compilation error", #1850)
export CARGO_INCREMENTAL=0
COV_TARGET_DIR="${LAND_COV_TARGET_DIR:-$HOME_DIR/target-cov}"

# The TeX Live mirror (DEV-025, #371): SHALE_TEX_MIRROR, else the file `tex-mirror` in $HOME_DIR.
# Nothing is exported when neither is set; a SHALE_TEX_INSTALL_REPOSITORY or
# SHALE_TEX_ENV_REPOSITORY the person set is left alone.
TEX_MIRROR_FILE="$HOME_DIR/tex-mirror"
tex_mirror=""
tex_mirror_from=""
if [ -n "${SHALE_TEX_MIRROR:-}" ]; then
  tex_mirror=$SHALE_TEX_MIRROR
  tex_mirror_from="SHALE_TEX_MIRROR"
elif [ -f "$TEX_MIRROR_FILE" ]; then
  tex_mirror=$(sed -e 's/\r$//' -e 's/^[[:space:]]*//' -e 's/[[:space:]]*$//' "$TEX_MIRROR_FILE" | awk 'NF && !/^#/ { print; exit }')
  [ -z "$tex_mirror" ] || tex_mirror_from=$TEX_MIRROR_FILE
fi
if [ -n "$tex_mirror" ]; then
  case $tex_mirror in
    https://?*|http://?*) ;;
    *) echo "land.sh: the TeX Live mirror (from $tex_mirror_from) must start with https:// or http://" >&2; exit 2 ;;
  esac
  tex_mirror=${tex_mirror%/}
  echo "TeX Live: the mirror $tex_mirror (from $tex_mirror_from)"
  for v in SHALE_TEX_INSTALL_REPOSITORY SHALE_TEX_ENV_REPOSITORY; do
    if [ -n "${!v:-}" ]; then
      echo "TeX Live: $v is set already, left as it is"
    else
      export "$v=$tex_mirror"
    fi
  done
else
  echo "TeX Live: the default repository (no mirror set: SHALE_TEX_MIRROR or $TEX_MIRROR_FILE)"
fi

# scripts/make-tag.sh and make-release.sh hold this lock for their whole run (FORGE-013, FORGE-014,
# #348) and start land.sh as their own child with SHALE_LAND_LOCK_HELD set to their PID: that is
# trusted only when it is this script's parent, so a stale or inherited value never skips the lock.
if [ "${SHALE_LAND_LOCK_HELD:-}" = "$PPID" ]; then
  echo "(the landing lock is held by the release script that started this)"
else
  exec 9>"$LOCK_FILE"
  if ! flock -n 9; then
    echo "Another landing is running; waiting for it…"
    flock 9
  fi
fi

remove_worktree() {
  if [ -e "$WT" ]; then git worktree remove --force "$WT" >/dev/null 2>&1 || rm -rf "$WT"; fi
  git worktree prune
}

# Statistics of the landing (FORGE-015, #368): `current` says what runs now (start, branch, step,
# step start; tab-separated, written atomically), `current.steps` collects `name<TAB>seconds<TAB>
# status` of every step (the checks run in a subshell, so it is a file), and when a branch's
# landing ends one line goes to `history.tsv`. None of this may fail a landing: errors are ignored.
CURRENT="$HOME_DIR/${P}current"
STEPS="$HOME_DIR/${P}current.steps"
# the log of a failed macOS and Windows clippy of this run (FORGE-043); a file, as the checks run in a subshell
CROSS_NOTE="$HOME_DIR/${P}current.cross-failed"
HISTORY="$HOME_DIR/${P}history.tsv"
CUR_BRANCH=""
CUR_START=0
RESULT=error
STEP_NAME=""
STEP_T0=0

write_current() {
  { printf '%s\t%s\t%s\t%s\n' "$CUR_START" "$CUR_BRANCH" "${1//$'\t'/ }" "$2" > "$CURRENT.tmp" && mv -f "$CURRENT.tmp" "$CURRENT"; } 2>/dev/null || true
}
# A step's line in $STEPS: name, seconds, status, the log file ("" for a step without one), and (FORGE-031) what
# else was busy when it started: `lock:<yes|no|?>,slots:<n|?>` (the test lock held by another run, the build
# slots in use), "" when unknown.
record_step() {
  { printf '%s\t%s\t%s\t%s\t%s\n' "${1//$'\t'/ }" "$(($(date +%s) - $2))" "$3" "${4:-}" "${5:-}" >> "$STEPS"; } 2>/dev/null || true
}
step_context() {
  local lock slots
  lock=$(sh "$LAND_SCRIPTS/test-lock.sh" probe 2>/dev/null) || lock='?'
  slots=$(sh "$LAND_SCRIPTS/test-lock.sh" slots 2>/dev/null) || slots='?'
  printf 'lock:%s,slots:%s' "${lock:-?}" "${slots:-?}"
}
STEP_CTX=""
begin_step() {
  STEP_NAME=$1
  STEP_CTX=$(step_context)
  STEP_T0=$(date +%s)
  write_current "$STEP_NAME" "$STEP_T0"
}
end_step() {
  [ -n "$STEP_NAME" ] || return 0
  record_step "$STEP_NAME" "$STEP_T0" "$1" "" "$STEP_CTX"
  STEP_NAME=""
}
start_landing() {
  CUR_BRANCH=$1
  CUR_START=$(date +%s)
  RESULT=error
  STEP_NAME=""
  { : > "$STEPS"; } 2>/dev/null || true
  rm -rf "$LOGS"
  mkdir -p "$LOGS"
  rm -f "$TEX_LOGS_KEPT_FILE" "$CROSS_NOTE"
}
finish_landing() {
  [ -n "$CUR_BRANCH" ] || return 0
  end_step 1
  {
    local end load failed fields
    end=$(date +%s)
    load=$(awk '{print $1}' /proc/loadavg 2>/dev/null || true)
    failed=""
    [ "$RESULT" = failed ] && failed=$(awk -F'\t' '$3 != 0 { print $1; exit }' "$STEPS" 2>/dev/null)
    fields=$(awk -F'\t' '{ printf "\t%s=%s", $1, $2 }' "$STEPS" 2>/dev/null)
    # appended after the step fields (FORGE-031): `ctx[<step>]=lock:<yes|no|?>,slots:<n|?>`, which no reader of
    # the `name=seconds` fields takes for a step, as it does not end in `=<digits>`
    fields="$fields$(awk -F'\t' '$5 != "" { printf "\tctx[%s]=%s", $1, $5 }' "$STEPS" 2>/dev/null)"
    # not a step either: `note[cross-check]=failed` (FORGE-043)
    [ ! -f "$CROSS_NOTE" ] || fields="$fields$(printf '\tnote[cross-check]=failed')"
    printf '%s\t%s\t%s\t%s\t%s\t%s%s\n' "$CUR_START" "$end" "$CUR_BRANCH" "$RESULT" "$failed" "$load" "$fields" >> "$HISTORY"
  } 2>/dev/null || true
  # said again at the end of the run, however it ends (FORGE-043)
  if [ -f "$CROSS_NOTE" ]; then
    echo "land.sh: note: the macOS and Windows clippy (scripts/cross-check.sh) FAILED for $CUR_BRANCH and stopped nothing (ADR-0095); log: $(cat "$CROSS_NOTE")" >&2
  fi
  CUR_BRANCH=""
  rm -f "$CURRENT" "$CURRENT.tmp" "$STEPS" "$CROSS_NOTE" 2>/dev/null || true
}
on_exit() {
  finish_landing
  remove_worktree
}
trap on_exit EXIT

# Runs the command in the check worktree, as a child that is waited for, so that a signal is answered at once and not only when the
# step that runs has ended (#1936). bash lets a job in the background ignore SIGINT and gives it no input: both are undone.
CHECKS_PID=""
in_worktree() {
  local rc=0
  (
    trap - INT
    set +e
    cd "$WT" && "$@"
  ) <&0 &
  CHECKS_PID=$!
  wait "$CHECKS_PID" || rc=$?
  CHECKS_PID=""
  return "$rc"
}

# TERM for the process and everything it started. `env-tests.sh run` alone gets it and not what it started: it stops its suites and
# takes its stacks down itself, and a `podman` ended in the middle of that would leave the stack up. A `tee` ends with its writer.
stop_tree() {
  local child children
  case "$(ps -o args= -p "$1" 2>/dev/null || true)" in
    *"$ENV_TESTS_SH run"*) kill -TERM "$1" 2>/dev/null || true; return 0 ;;
    "tee "*) return 0 ;;
  esac
  # held while its children are listed, so that none it starts in that moment is missed
  kill -STOP "$1" 2>/dev/null || return 0
  children=$(pgrep -P "$1" 2>/dev/null || true)
  kill -TERM "$1" 2>/dev/null || true
  kill -CONT "$1" 2>/dev/null || true
  for child in $children; do stop_tree "$child"; done
}

# INT or TERM: the checks are stopped and waited for (with them the real-server suites, which take their stacks down from the files
# of the check worktree, FORGE-035); only then on_exit removes the worktree. A second signal does not cut this short.
on_signal() {
  trap '' INT TERM
  if [ -n "$CHECKS_PID" ]; then
    echo "land.sh: stopped; waiting for the checks to end and for the real-server suites to take their servers down (FORGE-035)" >&2
    stop_tree "$CHECKS_PID"
    wait "$CHECKS_PID" 2>/dev/null || true
  fi
  exit "$1"
}
trap 'on_signal 130' INT
trap 'on_signal 143' TERM

# The log file of the next step $1 in $LOGS: numbered by the files there.
step_log_path() {
  printf '%s/%s-%s.log' "$LOGS" "$(printf '%02d' $(($(ls "$LOGS" 2>/dev/null | wc -l) + 1)))" "$(printf '%s' "$1" | tr -c 'A-Za-z0-9' '-' | cut -c1-50)"
}

# One check: its name, then the command. Its output goes to the screen and to a log file of its
# own in $LOGS (the summary of failures names it, FORGE-024). A failing one is reported with its
# name. Every step returns its own status, so this holds without `set -e`, which bash ignores in a
# function called from `if` (a failing `cargo test` once let a branch land).
step() {
  local name=$1 t0 rc=0 log ctx
  shift
  log=$(step_log_path "$name")
  echo "-- $name"
  ctx=$(step_context)
  t0=$(date +%s)
  write_current "$name" "$t0"
  { "$@" && :; } 2>&1 | tee "$log" && :
  rc=${PIPESTATUS[0]}
  record_step "$name" "$t0" "$rc" "$log" "$ctx"
  if [ "$rc" != 0 ]; then
    echo "land.sh: check failed: $name" >&2
    return 1
  fi
}

# A check of a list: when it fails the list goes on (keep-going, the default, FORGE-024), so that
# one run reports every failure; with --fail-fast it ends the list at the first failure. The list
# ends with a non-zero status when any check failed (ANY_FAILED).
ANY_FAILED=no
s() {
  step "$@" && return 0
  ANY_FAILED=yes
  [ "$KEEP_GOING" = yes ]
}

# The ONE check whose failure stops nothing (FORGE-043, ADR-0095: only Linux x86_64 is released for
# now): clippy for macOS and Windows. It takes no arguments, so no other step can use it, and it must
# not become one that takes a command. The step is recorded as run; the failure is kept in $CROSS_NOTE,
# said here and at the end, and written to the history as a note, so it counts in no list of failures.
cross_check_note() {
  local name="macOS and Windows clippy (scripts/cross-check.sh)" t0 rc=0 log ctx
  log=$(step_log_path "$name")
  echo "-- $name"
  ctx=$(step_context)
  t0=$(date +%s)
  write_current "$name" "$t0"
  { lint_cargo sh scripts/cross-check.sh && :; } 2>&1 | tee "$log" && :
  rc=${PIPESTATUS[0]}
  record_step "$name" "$t0" 0 "$log" "$ctx"
  if [ "$rc" != 0 ]; then
    { printf '%s\n' "$log" > "$CROSS_NOTE"; } 2>/dev/null || true
    echo "land.sh: note: $name failed; it does not stop a landing (ADR-0095); log: $log" >&2
  fi
}

# The checks run with the user's folders of the XDG standard (settings, data, cache, state) pointed
# at a fresh empty folder, and afterwards nothing may be in its `shale` folders (DEV-047, #685): a
# test or a program a test starts that wrote the owner's real settings, mail store or cache would
# write there instead and fail the landing. HOME stays (cargo and rustup need it). The unit tests
# are kept away from the real folders by `src/userdirs.rs` as well; this is the second net, for what
# bypasses it (a test that starts the real program, a new way to name a folder).
XDG_SANDBOX="$HOME_DIR/${P}xdg-sandbox"
no_user_folders_touched() {
  local d found=""
  for d in config data cache state; do
    [ ! -e "$XDG_SANDBOX/$d/shale" ] || found="$found $XDG_SANDBOX/$d/shale"
  done
  if [ -n "$found" ]; then
    echo "land.sh: the tests wrote into the user's own folders (they would have been the real ones):$found" >&2
    find $found -maxdepth 3 >&2
    return 1
  fi
}

# The tests are compiled first and run after (FORGE-026, #830), as two steps, so history.tsv has
# `nextest build=<s>` (compiling the test binaries) and `nextest run=<s>` (running them) and the
# first no longer hides in the second. LAND_NEXTEST_BUILD_CMD and LAND_NEXTEST_RUN_CMD replace the
# two cargo commands (run by `sh -c`; the test of this script).
# The test lock (FORGE-025, #829): the runs of the tests take the machine-wide test lock (scripts/test-lock.sh), so
# a landing never runs its tests next to another test run, and a lane's run waits for it. The compile stays
# outside: `nextest build` above, and `cargo test --no-run` before `cargo test`. Taken last, after the land lock
# and slot 3 (lock order in test-lock.sh). The real-server suites (podman) are not under it: they run with one
# or a few test threads and take minutes for their containers, which would keep the agents' runs waiting.
with_test_lock() {
  sh "$LAND_SCRIPTS/test-lock.sh" run -- "$@"
}
cargo_test_locked() {
  cargo test -q "$@" --no-run || return 1
  with_test_lock cargo test -q "$@"
}

# Compiles the release tests (outside the test lock) and writes the file names of the test programs cargo built into $REL_BUILT, from
# its JSON messages (only artifacts whose profile is a test one, and only when cargo says the build finished well). A list that
# cannot be read stays empty: the tests run, and the step `every release test ran` is red.
release_test_build() {
  local json="$REL_BUILT.json"
  cargo test -q --release --locked --no-run --message-format json-render-diagnostics > "$json" || { rm -f "$json"; return 1; }
  if command grep -q '"reason":"build-finished","success":true' "$json"; then
    sed -n -E '/"reason":"compiler-artifact"/{/"profile":\{[^{}]*"test":true/s/.*"executable":"(([^"\\]|\\.)*)".*/\1/p;}' "$json" | sed 's/\\\(.\)/\1/g' > "$REL_BUILT"
  fi
  rm -f "$json"
}

# The step `cargo test --release` (#1908, #1911): compile, then every test program and the doctests under the test lock, `shale`'s in
# parts by scripts/release-test-parts.sh as cargo's runner. A runner already set for the host is handed over and used by it.
release_test_run() {
  local host var rc runner_env=()
  rm -f "$REL_BUILT" "$REL_REPORT" "$REL_LOG" "$REL_STATUS"
  host=$(rustc -vV 2>/dev/null | sed -n 's/^host: //p')
  if [ -z "$host" ]; then
    echo "land.sh: rustc -vV names no host triple: the release tests cannot run in parts (#1908)" >&2
    return 1
  fi
  var=CARGO_TARGET_$(printf '%s' "$host" | tr 'a-z.-' 'A-Z__')_RUNNER
  release_test_build || return 1
  runner_env=("$var=scripts/release-test-parts.sh" "SHALE_PARTS_RUNNER_VAR=$var" "SHALE_PARTS_ROOT=$PWD" "SHALE_PARTS_REPORT=$REL_REPORT")
  [ -z "${!var+set}" ] || runner_env+=("SHALE_PARTS_RUNNER=${!var}")
  with_test_lock env -u SHALE_PARTS_RUNNER "${runner_env[@]}" cargo test -q --release --locked --no-fail-fast 2>&1 | tee "$REL_LOG"
  rc=${PIPESTATUS[0]}
  printf '%s\n' "$rc" > "$REL_STATUS"
  return "$rc"
}

# The step `every release test ran (#1908)`: compares the programs cargo built with the runner's notes and with cargo's closing
# list of failed targets. One line per thing that is wrong, each naming the program. It passes when tests failed by name and all ran.
release_all_ran() {
  local report=$REL_REPORT
  if [ ! -s "$REL_BUILT" ]; then
    echo "not all ran: the list of the test programs cargo built is missing or empty (a build error, or it could not be read)"
    return 1
  fi
  if [ ! -f "$REL_STATUS" ]; then
    echo "not all ran: the release tests never ran"
    return 1
  fi
  [ -f "$report" ] || report=/dev/null
  LC_ALL=C awk -v status="$(cat "$REL_STATUS")" '
    function base(p) { sub(/.*\//, "", p); return p }
    function bad(text) { print "not all ran: " text; wrong = 1 }
    FILENAME == ARGV[1] { p = base($0); if (!(p in built)) { built[p] = 1; order[++n] = p }; next }
    FILENAME == ARGV[2] {
      if (/^start /) starts[base($0)]++
      else if (/^end /) { p = base($0); ends[p]++; st[p] = $2; nm[p] = $3 }
      else if (/^parts /) parts = substr($0, 7)
      next
    }
    /^error: [0-9]+ targets? failed:$/ { closing = 1; inl = 1; targets = 0; docs = 0; doc = ""; next }
    inl && /^    `[^`]*`$/ {
      t = substr($0, 6, length($0) - 6)
      if (t ~ /--doc$/) { docs++; doc = doc " `" t "`" } else targets++
      next
    }
    { inl = 0 }
    END {
      for (i = 1; i <= n; i++) {
        p = order[i]
        if (!starts[p]) bad("never started: " p)
        else if (starts[p] != 1 || ends[p] != 1) bad("started " starts[p] " times and ended " ends[p] + 0 " times: " p)
        else {
          if (st[p] != 0) red++
          if (nm[p] != "named") bad("incomplete: " p " ended with exit status " st[p] " without a test result line of its own or without a name for each failure")
        }
      }
      if (parts !~ /^ok /) bad("the parts of shale: " (parts == "" ? "they never reported" : parts))
      if (status != 0 && !closing) bad("cargo did not come to its end: exit status " status " and no closing list of failed targets")
      else {
        if (docs) bad("a doctest failed and names no test:" doc)
        if (targets + 0 != red + 0) bad("cargo names " targets + 0 " failed programs, " red + 0 " programs were seen to fail")
      }
      if (!wrong) print "every release test ran: " n " programs, the parts of shale " parts
      exit wrong
    }' "$REL_BUILT" "$report" "$REL_LOG"
}

# The two steps of --release. The second runs also after a failed first one, and with --fail-fast: a program that did not run names
# no test, so only this step keeps such a tree from counting after a --rerun-failed (its name matches no pattern of `summarize`).
release_steps() {
  local rc=0
  s "cargo test --release" release_test_run || rc=1
  s "every release test ran (#1908)" release_all_ran || rc=1
  return $rc
}

nextest_build() {
  if [ -n "${LAND_NEXTEST_BUILD_CMD:-}" ]; then sh -c "$LAND_NEXTEST_BUILD_CMD"; else "${NEXTEST_BUILD_WRAP[@]}" cargo nextest run --locked --no-run "${NEXTEST_PKGS[@]}"; fi
}

# `cargo nextest run` with a temp folder of its own (TMPDIR), and a failure when a test left something in
# it (DEV-055, #751): every test folder is removed by its `test_dir::TestDir` guard. The one allowed
# leftover is `shale-test-home-<pid>` of `src/userdirs.rs` (it lives as long as its process, DEV-047):
# those are removed after the run, as every test process is gone then. The `land` profile of
# .config/nextest.toml writes the JUnit report with the time of every test and flags a slow one (FORGE-026).
nextest_in_private_tmp() {
  local test_tmp rc=0
  test_tmp=$(mktemp -d "${TMPDIR:-/tmp}/shale-land-tmp-XXXXXX") || return 1
  rm -f "$CARGO_TARGET_DIR/nextest/land/junit.xml" 2>/dev/null || true
  if [ -n "${LAND_NEXTEST_RUN_CMD:-}" ]; then
    with_test_lock env TMPDIR="$test_tmp" sh -c "$LAND_NEXTEST_RUN_CMD" || rc=1
  else
    with_test_lock env TMPDIR="$test_tmp" "${NEXTEST_WRAP[@]}" cargo nextest run --locked --no-fail-fast --profile land --status-level slow "${NEXTEST_PKGS[@]}" ${NEXTEST_FILTER:+-E "$NEXTEST_FILTER"} "$@" || rc=1
  fi
  sh "$LAND_SCRIPTS/clean-test-homes.sh" --grace 0 "$test_tmp"
  sh "$LAND_SCRIPTS/check-temp-leftovers.sh" "$test_tmp" || rc=1
  rm -rf "$test_tmp"
  return $rc
}

# After the tests (also after failing ones): keeps the JUnit report as the latest one (`test-junit.xml` in
# $HOME_DIR), prints the totals and the tests over the slow threshold, and adds a line to the trend file
# `test-times.tsv` (scripts/test-times.sh). The wall time is this landing's `nextest run`, from its step
# file (the landing's line in history.tsv is written when it ends). None of this fails a landing.
keep_test_times() {
  local junit="$CARGO_TARGET_DIR/nextest/land/junit.xml" kept="$HOME_DIR/test-junit.xml" wall
  if [ ! -s "$junit" ]; then
    echo "-- no JUnit report at $junit: no test times kept"
    return 0
  fi
  {
    cp "$junit" "$kept.tmp" && mv -f "$kept.tmp" "$kept"
    wall=$(awk -F'\t' '$1 == "nextest run" { w = $2 } END { if (w != "") print w }' "$STEPS")
    sh "$LAND_SCRIPTS/test-times.sh" --junit "$kept" --wall "${wall:-0}" --brief >&2
    sh "$LAND_SCRIPTS/test-times.sh" --junit "$kept" --wall "${wall:-0}" --trend-line "$CUR_BRANCH" >> "$HOME_DIR/test-times.tsv"
  } || true
}

# The test times of an instrumented run are not the trend of the normal one: they are not kept (DEV-128).
maybe_keep_times() {
  if [ "$COV_REPLACE" = yes ]; then echo "-- no test times kept: the tests ran instrumented (DEV-128)"; else keep_test_times; fi
}

# The tests as two steps (FORGE-032, #830): `nextest build` compiles the test binaries (outside the test lock), then the
# step $1 runs them under the machine-wide test lock (FORGE-031). The rest of the arguments go to `cargo nextest run`.
# When the compile fails the tests are not run: the list ends with a failure (and goes on after it unless --fail-fast).
# Only the full run (`nextest run`) keeps the test times, a run of a few tests again would spoil the trend.
nextest_steps() {
  local run_name=$1
  shift
  if step "nextest build" nextest_build; then
    # the binaries exist: the real-server suites start beside the tests (FORGE-035), not in a rerun of a few tests
    [ "$run_name" != "nextest run" ] || suites_maybe_start
    s "$run_name" nextest_in_private_tmp "$@" || { [ "$run_name" != "nextest run" ] || maybe_keep_times; return 1; }
    [ "$run_name" != "nextest run" ] || maybe_keep_times
  else
    ANY_FAILED=yes
    [ "$KEEP_GOING" = yes ] || return 1
    echo "-- $run_name did not run: the tests did not compile"
  fi
  return 0
}

# The coverage check (DEV-128, #979). The plan says whether this run measures (see the header), the start steps are the cheap ones that
# fail for sure, the run is `nextest_steps` with the two wraps in the instrumented environment, and the ratchet follows it directly.
coverage_plan() { # base
  local rec changed
  COV_ACTIVE=no
  COV_REPLACE=no
  if [ "$COVERAGE" = skip ]; then
    echo "-- SKIPPED (--skip-coverage, only with the owner's word): the coverage check (DEV-128) did not run; this tree does not count as covered"
    return 0
  fi
  # the whole list first (#1837): a pipe into `grep -q` kills git on a large change, and the pipeline then reads as "no match"
  changed=$(git diff --name-only "$1" HEAD) || { echo "land.sh: coverage check (DEV-128): git could not list the changed files since $1" >&2; return 1; }
  if ! command grep -Eq '\.rs$|(^|/)Cargo\.(toml|lock)$' <<<"$changed"; then
    echo "-- coverage check (DEV-128): not needed, the change touches no Rust code, Cargo.toml or Cargo.lock"
    return 0
  fi
  if rec=$(bash scripts/coverage-check.sh passed 2>&1); then
    echo "-- coverage check (DEV-128): not measured again: $rec"
    return 0
  fi
  if [ "${NEXTEST_PKGS[*]}" != "--workspace" ]; then
    echo "-- coverage check (DEV-128): SKIPPED, the change touches only add-on crates (BUILD-055): no total of the whole program is measured and no record is made; the release scripts then ask for scripts/coverage-check.sh"
    return 0
  fi
  COV_ACTIVE=yes
  [ "$COV_MODE" = separate ] || COV_REPLACE=yes
  echo "-- coverage check (DEV-128): measuring ($COV_MODE: $([ "$COV_REPLACE" = yes ] && echo 'the instrumented run is the test run' || echo 'an instrumented run before the normal tests'))"
}
coverage_start() { # base
  coverage_plan "$1" || return 1
  [ "$COV_ACTIVE" = yes ] || return 0
  if ! step "cargo-llvm-cov is installed (DEV-128)" bash scripts/coverage-check.sh require-tool; then
    ANY_FAILED=yes
    COV_ACTIVE=no
    COV_REPLACE=no
    [ "$KEEP_GOING" = yes ] || return 1
    return 0
  fi
  s "the coverage ratchet passes its own test (DEV-010)" sh -c 'o=$(sh .forgejo/scripts/test-check-coverage.sh 2>&1) || { printf "%s\n" "$o"; exit 1; }; echo "ok: the ratchet script passes its test"' || return 1
}
# the ratchet over the profile data of the instrumented run that is the step $1: no total when that run failed
coverage_ratchet() {
  if ! awk -F'\t' -v n="$1" '$1 == n && $3 == 0 { ok = 1 } END { exit !ok }' "$STEPS" 2>/dev/null; then
    echo "no total: the instrumented test run failed or did not run, and the coverage of a run with failing tests would be wrong; fix it, then run --check-only again"
    return 1
  fi
  COVERAGE_TARGET_DIR="$COV_TARGET" COVERAGE_RUNNER=nextest bash scripts/coverage-check.sh report --in-env --lcov "$COV_LCOV"
}
# `with-env` runs the command in the environment of `cargo llvm-cov show-env --sh`. The build cleans the programs of earlier
# builds and the profile data first (`--clean`, #1907: the report would count them); the run clears profile data only (`--fresh`),
# a clean there would remove the programs just built and compile them again under the test lock
coverage_wrap_on() {
  local env_of=(env COVERAGE_TARGET_DIR="$COV_TARGET" bash scripts/coverage-check.sh with-env)
  NEXTEST_BUILD_WRAP=("${env_of[@]}" --clean --)
  NEXTEST_WRAP=("${env_of[@]}" --fresh --)
}
coverage_wrap_off() { NEXTEST_WRAP=(); NEXTEST_BUILD_WRAP=(); }
# the tests of the checks (the arguments are the nextest options), with the coverage check around them
tests_with_coverage() {
  if [ "$COV_ACTIVE" = yes ] && [ "$COV_REPLACE" = no ]; then
    coverage_wrap_on
    nextest_steps "coverage run (instrumented, DEV-128)" "$@" || { coverage_wrap_off; return 1; }
    coverage_wrap_off
    s "coverage ratchet (DEV-010, DEV-128)" coverage_ratchet "coverage run (instrumented, DEV-128)" || return 1
    nextest_steps "nextest run" "$@" || return 1
  elif [ "$COV_REPLACE" = yes ]; then
    # never two compiles at once: the instrumented build first; the normal build only when the real-server suites need it (they compile
    # nothing themselves then), and they start after it, beside the instrumented run
    coverage_wrap_on
    if ! step "coverage build (instrumented, DEV-128)" nextest_build; then
      coverage_wrap_off
      ANY_FAILED=yes
      [ "$KEEP_GOING" = yes ] || return 1
      echo "-- nextest run did not run: the instrumented tests did not compile"
    else
      coverage_wrap_off
      if [ "$SUITES_STATE" != none ]; then
        if step "nextest build" nextest_build; then
          suites_maybe_start
        else
          ANY_FAILED=yes
          [ "$KEEP_GOING" = yes ] || return 1
        fi
      fi
      coverage_wrap_on
      s "nextest run" nextest_in_private_tmp "$@" || { coverage_wrap_off; return 1; }
      coverage_wrap_off
      maybe_keep_times
    fi
    s "coverage ratchet (DEV-010, DEV-128)" coverage_ratchet "nextest run" || return 1
  else
    nextest_steps "nextest run" "$@" || return 1
  fi
}

# The diff coverage report (DEV-098, #882): the tests again, instrumented, then the lines of the change without a hit. It
# returns 0 whatever happens (a report, never a failure), and says so when it cannot run.
diff_coverage_report() {
  local base=$1 lcov="$HOME_DIR/${P}diff-coverage.lcov" test_tmp
  if [ "$COV_ACTIVE" = yes ] && [ -s "$COV_LCOV" ]; then
    echo "-- the lcov file of the coverage check is used, the tests are not run again (DEV-128)"
    lcov=$COV_LCOV
  elif rm -f "$lcov" && [ -n "${LAND_COVERAGE_CMD:-}" ]; then
    LAND_COVERAGE_LCOV="$lcov" sh -c "$LAND_COVERAGE_CMD" || echo "note: the instrumented test run failed; the report uses what it wrote"
  elif ! cargo llvm-cov --version >/dev/null 2>&1; then
    echo "-- SKIPPED: the diff coverage report needs cargo-llvm-cov (cargo install cargo-llvm-cov --locked; rustup component add llvm-tools-preview)"
    return 0
  else
    test_tmp=$(mktemp -d "${TMPDIR:-/tmp}/shale-land-cov-XXXXXX") || return 0
    with_test_lock env TMPDIR="$test_tmp" CARGO_TARGET_DIR="$COV_TARGET_DIR" cargo llvm-cov nextest --locked --no-fail-fast "${NEXTEST_THREADS[@]}" --lcov --output-path "$lcov" || echo "note: the instrumented test run failed; the report uses what it wrote"
    rm -rf "$test_tmp"
  fi
  if [ -s "$lcov" ]; then
    bash "$LAND_SCRIPTS/diff-coverage.sh" "$lcov" "$base" HEAD || echo "note: the report could not be made"
  else
    echo "note: no lcov file was written, no report"
  fi
  return 0
}

# The checks of FORGE-011 on the merged tree in the current folder, then the check of the user's
# folders (DEV-047). Every test runs in the environment of XDG_SANDBOX.
checks() {
  # rootless podman keeps its images and its config in these two folders: the sandbox links to the
  # real ones (only when they exist, taken before the variables change) so the podman suites find them
  local real_data=${XDG_DATA_HOME:-$HOME/.local/share} real_config=${XDG_CONFIG_HOME:-$HOME/.config} rc=0
  rm -rf "$XDG_SANDBOX"
  mkdir -p "$XDG_SANDBOX/config" "$XDG_SANDBOX/data" "$XDG_SANDBOX/cache" "$XDG_SANDBOX/state"
  [ ! -d "$real_data/containers" ] || ln -s "$real_data/containers" "$XDG_SANDBOX/data/containers"
  [ ! -d "$real_config/containers" ] || ln -s "$real_config/containers" "$XDG_SANDBOX/config/containers"
  export XDG_CONFIG_HOME="$XDG_SANDBOX/config" XDG_DATA_HOME="$XDG_SANDBOX/data" XDG_CACHE_HOME="$XDG_SANDBOX/cache" XDG_STATE_HOME="$XDG_SANDBOX/state"
  touch "$XDG_SANDBOX/started"
  # a missing git-lfs or curl fails the dataflow driving tests here instead of skipping them (DEV-026, #419)
  export SHALE_REQUIRE_TOOLS=1
  # $2 is the list of checks: run_checks, or run_rerun for --rerun-failed
  ANY_FAILED=no
  "${2:-run_checks}" "$1" || rc=1
  s "the tests left the user's folders alone (DEV-047)" no_user_folders_touched || rc=1
  [ "$ANY_FAILED" = no ] || rc=1
  drop_test_homes
  return $rc
}

# Every test process makes its own folder `shale-test-home-<pid>-<n>` in the temp folder when it saves
# something (`src/userdirs.rs`) and removes it when it ends normally. After the checks, the ones made since
# they started and whose process is gone are removed by `scripts/clean-test-homes.sh`; a live one belongs to
# someone else's run, and it is told by the lock its process holds (right across PID namespaces, where
# `kill -0` is not; DEV-047, #808).
drop_test_homes() {
  sh "$LAND_SCRIPTS/clean-test-homes.sh" --grace 0 --newer "$XDG_SANDBOX/started" "${TMPDIR:-/tmp}"
}

# The real-server suites beside the other checks (FORGE-035, #1047). SUITES_CMD is their command (set by run_checks_list when they
# are wanted), SUITES_STATE says where they are: none (not wanted), pending (not started yet), started (in the background,
# SUITES_PID, output only in SUITES_LOG), late (to run at the end, in the foreground), done.
SUITES_CMD=()
SUITES_STATE=none
SUITES_PID=""
SUITES_LOG=""
SUITES_T0=0
SUITES_CTX=""
SUITES_NAME="real-server suites (podman)"

# The LuaLaTeX logs of failed compiles (the `tex_env` suite, #327, #976): `env-tests.sh run` writes them into the folder that
# SHALE_TEX_FAILED_LOGS names. A folder of this run below $HOME_DIR/${P}tex-failed-logs/ (a folder per run, named by the time and
# the process, so the next landing never reuses or overwrites it; the last 10 are kept); the one of a run that wrote no log is removed.
TEX_LOGS_ROOT="$HOME_DIR/${P}tex-failed-logs"
TEX_LOGS_RUN=""   # the folder of the run that is going on
# The folder that holds logs after this run, named in the failure summary: written to a file, because the checks run in a subshell
TEX_LOGS_KEPT_FILE="$HOME_DIR/${P}tex-failed-logs.kept"

# Sets TEX_LOGS_RUN to the folder of a new run (not created: `run` makes it).
tex_logs_new() {
  TEX_LOGS_RUN="$TEX_LOGS_ROOT/$(date +%Y%m%d-%H%M%S)-$$"
}

# After the suites ended: a folder with logs stays and is named, an empty one goes, and only the newest 10 folders are kept.
tex_logs_keep() {
  local d n=0
  [ -n "$TEX_LOGS_RUN" ] || return 0
  if [ -n "$(ls -A "$TEX_LOGS_RUN" 2>/dev/null)" ]; then
    printf '%s\n' "$TEX_LOGS_RUN" > "$TEX_LOGS_KEPT_FILE"
    echo "land.sh: the LuaLaTeX logs of the failed compiles are kept in $TEX_LOGS_RUN"
    while IFS= read -r d; do
      n=$((n + 1))
      if [ "$n" -gt 10 ]; then rm -rf "$d"; fi
    done < <(ls -1dt "$TEX_LOGS_ROOT"/*/ 2>/dev/null | sed 's:/$::')
  else
    rmdir "$TEX_LOGS_RUN" 2>/dev/null || true
  fi
  TEX_LOGS_RUN=""
}

# Whether the suites may run beside the other checks: LAND_OVERLAP=no says no, and so does less than
# LAND_OVERLAP_MIN_MEM_GIB (12) of MemAvailable. No /proc/meminfo: allowed. Prints the reason when not.
overlap_reason() {
  local kb need=${LAND_OVERLAP_MIN_MEM_GIB:-12}
  if [ "${LAND_OVERLAP:-yes}" = no ]; then echo "LAND_OVERLAP=no"; return 1; fi
  [ -r /proc/meminfo ] || return 0
  kb=$(awk '/^MemAvailable:/ { print $2; exit }' /proc/meminfo 2>/dev/null || true)
  case $kb in ''|*[!0-9]*) return 0 ;; esac
  if ! awk -v kb="$kb" -v g="$need" 'BEGIN { exit !(kb >= g * 1048576) }'; then
    echo "only $((kb / 1048576)) GiB of memory available, LAND_OVERLAP_MIN_MEM_GIB=$need"
    return 1
  fi
}

# Starts the command in the background: its output goes only to its step log (nothing on the screen); stdin and the landing lock are closed.
suites_start_bg() {
  SUITES_LOG=$(step_log_path "$SUITES_NAME")
  : > "$SUITES_LOG"
  SUITES_CTX=$(step_context)
  SUITES_T0=$(date +%s)
  echo "-- $SUITES_NAME: started in the background (FORGE-035), log $SUITES_LOG"
  "$@" < /dev/null > "$SUITES_LOG" 2>&1 9>&- &
  SUITES_PID=$!
  SUITES_STATE=started
}

# Waits for the background job (`stop` as the argument: sends it TERM first), prints its log in one piece and records its step like
# `step` does. Returns its status. Without a job it does nothing.
suites_wait_bg() {
  local rc=0 pid=$SUITES_PID
  [ -n "$pid" ] || return 0
  if [ "${1:-}" = stop ]; then kill -TERM "$pid" 2>/dev/null || true; fi
  wait "$pid" 2>/dev/null || rc=$?
  # only now: a signal during the wait above must still find the job (#1936)
  SUITES_PID=""
  SUITES_STATE="done"
  cat "$SUITES_LOG"
  record_step "$SUITES_NAME" "$SUITES_T0" "$rc" "$SUITES_LOG" "$SUITES_CTX"
  tex_logs_keep
  if [ "$rc" != 0 ]; then
    echo "land.sh: check failed: $SUITES_NAME" >&2
    return 1
  fi
}

# Called once the tests are compiled and passed (or at the start in the test of this script): starts the suites when they are
# wanted and memory allows, else says why they run at the end.
suites_maybe_start() {
  local reason
  [ "$SUITES_STATE" = pending ] || return 0
  if reason=$(overlap_reason); then
    suites_start_bg "${SUITES_CMD[@]}"
  else
    echo "-- $SUITES_NAME: run after the other checks ($reason)"
    SUITES_STATE=late
  fi
}

# At the end of the list: a job still running is waited for, one never started (the tests failed) runs now.
suites_finish() {
  if [ "$SUITES_STATE" = pending ]; then
    echo "-- $SUITES_NAME: run after the other checks (the tests did not pass)"
    SUITES_STATE=late
  fi
  if [ "$SUITES_STATE" = started ]; then
    suites_wait_bg || { ANY_FAILED=yes; [ "$KEEP_GOING" = yes ]; return; }
  elif [ "$SUITES_STATE" = late ]; then
    SUITES_STATE="done"
    local rc=0
    s "$SUITES_NAME" "${SUITES_CMD[@]}" || rc=1
    tex_logs_keep
    [ "$rc" = 0 ] || return 1
  fi
}

# Before a step that compiles the whole program again with its tests (12 to 13 GB for the optimised one): a job in the background is
# waited for, so that its servers are down (#1936); the release steps come after the benchmark step, so this one call covers both. One that has not started stays for the end. Returns like `s`.
suites_before_big_build() {
  [ "$SUITES_STATE" = started ] || return 0
  echo "-- $SUITES_NAME: waited for before the program is compiled again with its tests (FORGE-035)"
  suites_finish
}

# The clippy variants and the cross-check use a target folder of their own, so they never hold cargo's lock on the build folder
# that the suites' `cargo test` needs.
lint_cargo() {
  env CARGO_TARGET_DIR="${LAND_LINT_TARGET_DIR:-$HOME_DIR/target-lint}" "$@"
}

# The checks of FORGE-011 on the merged tree in the current folder; when the list ended early (--fail-fast) or land.sh is
# interrupted, the background job of the suites is stopped (FORGE-035): it never keeps running.
run_checks() {
  local rc=0
  SUITES_CMD=()
  SUITES_STATE=none
  SUITES_PID=""
  TEX_LOGS_RUN=""
  trap 'suites_wait_bg stop >/dev/null 2>&1 || true' EXIT
  trap 'trap "" INT TERM; suites_wait_bg stop >/dev/null 2>&1 || true; exit 130' INT TERM
  run_checks_list "$1" || rc=1
  suites_wait_bg stop || true
  trap - EXIT INT TERM
  return $rc
}

# The checks of FORGE-011 on the merged tree in the current folder. LAND_CHECK_CMD replaces them
# with its lines, each one a step run by `sh -c` (the test of this script).
run_checks_list() {
  local base=$1 line env_suites install_tests import_tests changed bench_wanted
  # the coverage check (DEV-128): its cheap steps come first; in the stand-in mode of the script test only with a stand-in test run
  if [ -z "${LAND_CHECK_CMD:-}" ]; then
    set_nextest_threads
    set_nextest_packages "$base"
    coverage_start "$base" || return 1
  elif [ -n "${LAND_NEXTEST_RUN_CMD:-}" ]; then
    set_nextest_packages "$base"
    coverage_start "$base" || return 1
  fi
  if [ -n "${LAND_CHECK_CMD:-}" ]; then
    # LAND_ENV_SUITES: the test hook of the suites beside the checks (FORGE-035), started before the check lines
    if [ -n "${LAND_ENV_SUITES:-}" ] && [ "$ENV_TESTS" = yes ]; then
      tex_logs_new
      SUITES_CMD=(env SHALE_ENV_TESTS_SUITES="$LAND_ENV_SUITES" SHALE_TEX_FAILED_LOGS="$TEX_LOGS_RUN" sh "$ENV_TESTS_SH" run)
      SUITES_STATE=pending
      suites_maybe_start
    fi
    while IFS= read -r line; do
      s "$line" sh -c "$line" || return 1
    done <<< "$LAND_CHECK_CMD"
    # the test of the nextest steps (FORGE-032): the same two steps with the commands of the test
    if [ -n "${LAND_NEXTEST_RUN_CMD:-}" ]; then
      tests_with_coverage || return 1
    fi
    if [ "$COVERAGE_REPORT" = yes ]; then s "diff coverage report (DEV-098, report only)" diff_coverage_report "$base"; fi
    suites_finish || return 1
    return 0
  fi
  s "commits name an issue (FORGE-008)" sh .forgejo/scripts/check-commit-issues.sh "$base" HEAD || return 1
  s "property tests change with their rule (DEV-043)" sh .forgejo/scripts/check-property-rules.sh "$base" HEAD || return 1
  s "added lines without evasion patterns (DEV-060)" sh .forgejo/scripts/check-added-patterns.sh "$base" HEAD || return 1
  s "every module is in a feature set of the report (DEV-063)" sh .forgejo/scripts/check-loc-featuresets.sh . || return 1
  s "cargo fmt --check" cargo fmt --check || return 1
  # the Matrix seeding tool is a crate of its own (tools/matrix-seed, not a workspace member): its format always, its clippy
  # (a build of the whole SDK) only when the change touches it
  s "cargo fmt --check (tools/matrix-seed)" cargo fmt --check --manifest-path tools/matrix-seed/Cargo.toml || return 1
  # the Word schemas the docx tests check against (DEV-036): without them those checks skip, so a landing
  # fetches them once into the cache (about 1 s; nothing to do after that) and stops when it cannot
  s "Word schemas (scripts/validate-docx.sh --fetch)" bash scripts/validate-docx.sh --fetch || return 1
  # only the suites the change touches (#447): CalDAV, mail, TeX export, or all of them for the CI files. They start in the
  # background once the tests compiled (`nextest build` passed, FORGE-035) and are waited for after the last check
  # a question that gets no answer stops the landing, never "not needed" (#1837; `set -e` is off here)
  env_suites=$(sh .forgejo/scripts/env-tests.sh suites "$base" HEAD) || { echo "land.sh: env-tests.sh could not name the real-server suites of the change" >&2; return 1; }
  if [ -n "$env_suites" ]; then
    if [ "$ENV_TESTS" = no ]; then
      echo "-- SKIPPED (--no-env-tests): the change touches CalDAV, mail, TeX export or the Matrix client, the real-server suites did not run"
    else
      # the real install of TeX Live is heavy: only when the change touches it
      install_tests=$(sh .forgejo/scripts/env-tests.sh install-wanted "$base" HEAD) || { echo "land.sh: env-tests.sh install-wanted failed" >&2; return 1; }
      # and so are the downloads of the template sets
      import_tests=$(sh .forgejo/scripts/env-tests.sh import-wanted "$base" HEAD) || { echo "land.sh: env-tests.sh import-wanted failed" >&2; return 1; }
      tex_logs_new
      SUITES_CMD=(env SHALE_ENV_TESTS_SUITES="$env_suites" SHALE_ENV_TESTS_TEX_INSTALL="$install_tests" SHALE_ENV_TESTS_TEX_IMPORT="$import_tests" SHALE_TEX_FAILED_LOGS="$TEX_LOGS_RUN" sh "$ENV_TESTS_SH" run)
      SUITES_STATE=pending
    fi
  fi
  # nextest runs all tests in one pool, ~30 % faster than libtest (#451); it does not read
  # RUST_TEST_THREADS (only NEXTEST_TEST_THREADS), so the thread budget is passed on: the variable,
  # else the `RUST_TEST_THREADS = "N"` of the cargo config's [env] (which only `cargo test` applies
  # to libtest, so this shell does not have it), else nextest's default (all cores)
  echo "-- the tests: compiled by 'nextest build' (the suites start then), run by 'nextest run' (no test leaves its temp folders, DEV-055; times in the JUnit report, FORGE-032)"
  tests_with_coverage "${NEXTEST_THREADS[@]}" || return 1
  if [ "$COVERAGE_REPORT" = yes ]; then s "diff coverage report (DEV-098, report only)" diff_coverage_report "$base"; fi
  # the user guide builds as a website with its own settings (DEV-062, #831): the program's site export and Hugo, offline, no Pagefind
  s "the guide builds as a website (DEV-062)" sh scripts/userguide-site.sh --check || return 1
  changed=$(git diff --name-only "$base" HEAD) || { echo "land.sh: git could not list the changed files since $base (tools/matrix-seed)" >&2; return 1; }
  if command grep -q '^tools/matrix-seed/' <<<"$changed"; then
    s "cargo clippy (tools/matrix-seed)" cargo clippy -q --all-targets --locked --manifest-path tools/matrix-seed/Cargo.toml --target-dir "$(sh .forgejo/scripts/env-tests.sh seed-target)" -- -D warnings || return 1
  fi
  s "cargo clippy" lint_cargo cargo clippy -q --all-targets --locked -- -D warnings || return 1
  # the benchmark harness is a cargo feature that no shipped build has: it must not rot (BUILD-035)
  s "cargo clippy --features bench" lint_cargo cargo clippy -q --all-targets --locked --features bench -- -D warnings || return 1
  # code used only from Linux-only `cfg` code is dead on macOS and Windows (BUILD-004, DEV-015)
  # only a note when it fails (FORGE-043)
  cross_check_note
  # its tests only when the change touches the harness or its features, and with --release (BUILD-035, #449, #1047)
  bench_wanted=$(sh scripts/bench-tests-wanted.sh "$base" HEAD) || { echo "land.sh: bench-tests-wanted.sh failed" >&2; return 1; }
  if [ "$RELEASE" = yes ] || [ "$bench_wanted" = yes ]; then
    suites_before_big_build || return 1
    s "cargo test --features bench bench::" cargo_test_locked --locked --features bench bench:: || return 1
  else
    echo "-- SKIPPED (the change touches neither the benchmark harness nor its features): cargo test --features bench bench:: did not run"
  fi
  if [ "$RELEASE" = yes ]; then
    release_steps || return 1
  fi
  suites_finish || return 1
}

# The packages the nextest steps test (BUILD-055, #1045): `.forgejo/scripts/env-tests.sh packages <base> HEAD`, which names the
# add-on crates when only they (and their env dirs) changed and `--workspace` for any other change. `--release` and
# `--all-tests` (and a release check, BUILD-013) test everything without asking.
set_nextest_packages() {
  local sel
  NEXTEST_PKGS=(--workspace)
  NEXTEST_FILTER=
  # the selection as a word list for the commands of the script test (LAND_NEXTEST_BUILD_CMD, LAND_NEXTEST_RUN_CMD)
  export LAND_NEXTEST_PACKAGES="${NEXTEST_PKGS[*]}" LAND_NEXTEST_FILTER=
  if [ "$RELEASE" = yes ] || [ "$ALL_TESTS" = yes ]; then return 0; fi
  sel=$(sh .forgejo/scripts/env-tests.sh packages "$1" HEAD) || return 0
  # shellcheck disable=SC2206
  [ -z "$sel" ] || NEXTEST_PKGS=($sel)
  # the host-side tests of the selected add-ons (BUILD-055): the run takes the filterset, not the whole `shale` package; a
  # rerun passes its own exact filter, so it keeps the packages only
  if [ "${2:-}" != packages-only ]; then NEXTEST_FILTER=$(sh .forgejo/scripts/env-tests.sh filter "$1" HEAD) || NEXTEST_FILTER=; fi
  export LAND_NEXTEST_PACKAGES="${NEXTEST_PKGS[*]}" LAND_NEXTEST_FILTER="$NEXTEST_FILTER"
  echo "-- the tests of: ${NEXTEST_PKGS[*]}${NEXTEST_FILTER:+ -E $NEXTEST_FILTER} (BUILD-055)"
}

# The thread budget of nextest (see run_checks): NEXTEST_THREADS is the argument list, empty or `--test-threads N`.
NEXTEST_THREADS=()
set_nextest_threads() {
  local threads=${RUST_TEST_THREADS:-}
  NEXTEST_THREADS=()
  if [ -z "$threads" ]; then
    threads=$(command grep -hs -m1 '^[[:space:]]*RUST_TEST_THREADS[[:space:]]*=' "${CARGO_HOME:-$HOME/.cargo}/config.toml" .cargo/config.toml | sed 's/[^0-9]//g' | head -n 1 || true)
  fi
  [ -z "$threads" ] || NEXTEST_THREADS=(--test-threads "$threads")
}

# The failed tests of one test binary again, as the `cargo test --release` step runs them (#1083): $1 is the target as
# recorded (`-p=shale=--bin=shale`, `--lib`, `--test=name`: the words of cargo's hint joined with `=`), the rest the exact test names. Compile first, run under the test lock.
release_tests_again() {
  local target=${1//=/ }
  shift
  # shellcheck disable=SC2086 # the target is one or two words
  cargo test -q --release --locked $target --no-run || return 1
  # shellcheck disable=SC2086
  with_test_lock cargo test -q --release --locked $target -- --exact "$@"
}

# --rerun-failed (FORGE-024): only the tests and the podman suites that the last run of this branch
# recorded as failed (`failed-tests.txt`, `failed-suites.txt`). A test is named by its nextest binary
# id and its name, and the filterset of nextest is exact for each: `binary_id(=ID) & test(=NAME)`.
run_rerun() {
  local id name filter="" n=0 suites="" install=no import=no sname rel_targets="" t
  while read -r id name; do
    [ -n "$name" ] || continue
    case $id in release:*) rel_targets="$rel_targets $id"; continue ;; esac
    filter="${filter:+$filter | }(binary_id(=$id) & test(=$name))"
    n=$((n + 1))
  done < <(grep -v '^#' "$FAILED_TESTS" 2>/dev/null || true)
  if [ -n "$filter" ]; then
    set_nextest_threads
    set_nextest_packages "$1" packages-only
    nextest_steps "cargo nextest run, the $n failed tests again (FORGE-024)" "${NEXTEST_THREADS[@]}" -E "$filter" || return 1
  fi
  # the failed tests of the `cargo test --release` step (#1083): one run per test binary, exact names
  for t in $(printf '%s\n' $rel_targets | sort -u); do
    local names=() cnt=0
    while read -r id name; do
      [ "$id" = "$t" ] && [ -n "$name" ] && { names+=("$name"); cnt=$((cnt + 1)); }
    done < <(grep -v '^#' "$FAILED_TESTS" 2>/dev/null || true)
    s "cargo test --release, the $cnt failed tests again, ${t#release:} (#1083)" release_tests_again "${t#release:}" "${names[@]}" || return 1
    n=$((n + cnt))
  done
  for sname in $(grep -v '^#' "$FAILED_SUITES" 2>/dev/null | tr '+' ' ' || true); do
    case $sname in
      tex_install) install=yes ;;
      tex_import) import=yes ;;
      *) suites="$suites $sname" ;;
    esac
  done
  # the two TeX downloads run with `tex_env`'s image: `run` takes them as flags next to a suite
  if [ -z "$suites" ] && { [ $install = yes ] || [ $import = yes ]; }; then suites=" tex_env"; fi
  if [ -n "$suites" ]; then
    if [ "$ENV_TESTS" = no ]; then
      echo "-- SKIPPED (--no-env-tests): the failed real-server suites did not run:$suites"
    else
      tex_logs_new
      s "real-server suites again (podman, FORGE-024)" env SHALE_ENV_TESTS_SUITES="${suites# }" SHALE_ENV_TESTS_TEX_INSTALL="$install" SHALE_ENV_TESTS_TEX_IMPORT="$import" SHALE_TEX_FAILED_LOGS="$TEX_LOGS_RUN" sh "$ENV_TESTS_SH" run || { tex_logs_keep; return 1; }
      tex_logs_keep
    fi
  fi
  if [ -z "$filter$suites$rel_targets" ]; then echo "-- nothing to run again: the last run recorded no failed test and no failed suite"; fi
}

# The lines-of-code report of DEV-045 on the checked merge in the current folder: made by the
# report command (LAND_REPORT_CMD replaces it, run by `sh -c` like LAND_CHECK_CMD), committed on top
# of the merge when docs/loc-report.md, docs/loc-history.svg, docs/loc-history.tsv (DEV-046) or
# docs/loc-features.tsv (DEV-245) differ from it. A failing command fails the landing. The chart counts the `v*` tags of this
# repository, which the landing worktree shares; a tag from the remote is there when `git fetch`
# below followed it (it does for tags on fetched history, which release tags are).
report() {
  local b=$1 cmd=${LAND_REPORT_CMD:-cargo run -q --locked --example loc_report -- --out docs/loc-report.md}
  local files=() f
  step "lines-of-code report (DEV-045)" sh -c "$cmd" || return 1
  for f in docs/loc-report.md docs/loc-history.svg docs/loc-history.tsv docs/loc-features.tsv; do
    [ ! -e "$f" ] || files+=("$f")
  done
  [ ${#files[@]} -eq 0 ] || git add -- "${files[@]}"
  if [ ${#files[@]} -eq 0 ] || git diff --cached --quiet -- "${files[@]}"; then
    echo "the lines-of-code report is current, nothing to commit"
  else
    git commit -q --no-verify -m "no-issue: lines-of-code report for $b (DEV-045)" -- "${files[@]}" || return 1
    echo "committed the lines-of-code report as $(git rev-parse --short HEAD)"
  fi
}

# The commit to land: of a local branch and `origin/<branch>` the newer one (the other is behind
# it); when both have commits of their own there is no answer, and the landing stops.
resolve() {
  local b=$1 local_ref="" remote_ref=""
  local_ref=$(git rev-parse --verify -q "refs/heads/$b^{commit}" || true)
  remote_ref=$(git rev-parse --verify -q "refs/remotes/$REMOTE/$b^{commit}" || true)
  if [ -n "$local_ref" ] && [ -n "$remote_ref" ]; then
    if git merge-base --is-ancestor "$remote_ref" "$local_ref"; then
      echo "$local_ref"
    elif git merge-base --is-ancestor "$local_ref" "$remote_ref"; then
      echo "$remote_ref"
    else
      echo "land.sh: $b and $REMOTE/$b have both moved; bring them together first" >&2
      return 1
    fi
  elif [ -n "$local_ref$remote_ref" ]; then
    echo "$local_ref$remote_ref"
  elif git rev-parse --verify -q "$b^{commit}" >/dev/null; then
    git rev-parse "$b^{commit}"
  else
    return 1
  fi
}

# Moves the local branch `main` up to the landed commit $1 (FORGE-011, ADR-0018). Never fails
# the landing: what it cannot do, it says.
update_local_main() {
  local new=$1 cur wt="" path="" line
  cur=$(git rev-parse -q --verify refs/heads/main) || return 0
  [ "$cur" = "$new" ] && return 0
  if ! git merge-base --is-ancestor "$cur" "$new"; then
    echo "note: local main has commits that are not on $REMOTE/main; it was left at $(git rev-parse --short "$cur")"
    return 0
  fi
  while IFS= read -r line; do
    case $line in
      "worktree "*) path=${line#worktree } ;;
      "branch refs/heads/main") wt=$path ;;
    esac
  done < <(git worktree list --porcelain)
  if [ -z "$wt" ]; then
    git update-ref refs/heads/main "$new" "$cur"
  elif [ -n "$(git -C "$wt" status --porcelain --untracked-files=no)" ]; then
    echo "note: local main was left at $(git rev-parse --short "$cur"): its checkout $wt has uncommitted changes"
    return 0
  elif ! git -C "$wt" merge -q --ff-only "$new" >/dev/null 2>&1; then
    echo "note: local main was left at $(git rev-parse --short "$cur"): the fast-forward in $wt failed (untracked files in the way?)"
    return 0
  fi
  echo "local main is now $(git rev-parse --short "$new")"
}

# The failures of the run that just ended (FORGE-024): the steps of $STEPS that failed, the tests
# that nextest named in their logs (`FAIL [ 1.2s] (3/9) <binary id> <test>`, also TIMEOUT and the
# signals), and the podman suites that env-tests.sh named (`FAILED suites: a b`). They go to the
# screen with the log file of each, and to the files failed-tests.txt (`<binary id> <test>` per
# line), failed-suites.txt and failed-steps.txt in the land folder, each starting with `# <branch>`
# (empty after a run that passed). A --rerun-failed run keeps what it did not run again.
ran_step() { awk -F'\t' -v p="$1" 'index($1, p) == 1 { ok = 1 } END { exit !ok }' "$STEPS" 2>/dev/null; }
failed_step() { awk -F'\t' -v p="$1" 'index($1, p) == 1 && $3 != 0 { ok = 1 } END { exit !ok }' "$STEPS" 2>/dev/null; }
write_record() { # file branch lines…
  local f=$1 b=$2
  shift 2
  { printf '# %s\n' "$b"; [ $# -eq 0 ] || printf '%s\n' "$@"; } > "$f"
}
# The failed tests of a `cargo test --release` log (#1083, #1911), one `release:<target> <test>` per line. cargo runs on after a
# failed program (--no-fail-fast) and names each one after its output: `error: test failed, to rerun pass `-p shale --bin shale``.
# The names since the line before belong to that target: the last `failures:` list of libtest (lines of 4 spaces and a path) of the
# program, or of each part of `shale` (scripts/release-test-parts.sh ends one with `== part 2 of 6: …`), and `test <name> ... FAILED`
# lines. A list is the last one of its program (`running N tests` drops an earlier one), so the lists of children and of
# `---- x stdout ----` texts are not taken. A doctest target (`--doc`: its names have spaces) names nothing, nor does a program
# that names no target (a build error): the step stays a failed step.
release_failures() { # log
  LC_ALL=C awk '
    function keep(   i) { for (i = 1; i <= n; i++) got[++m] = l[i]; n = 0; inl = 0 }
    /^== part [0-9]+ of [0-9]+: (ok|FAILED|incomplete) after [0-9]+ s/ { keep(); next }
    /^error: (test|doctest) failed, to rerun pass `[^`]*`/ {
      keep()
      t = $0; sub(/^[^`]*`/, "", t); sub(/`.*/, "", t)
      if (t !~ /--doc$/) { gsub(/ /, "=", t); for (i = 1; i <= m; i++) if (!printed[t, got[i]]++) print "release:" t " " got[i] }
      m = 0
      next
    }
    /^running [0-9]+ tests?[[:space:]]*$/ { n = 0; inl = 0; next }
    /^test [^[:space:]]+ \.\.\. FAILED[[:space:]]*$/ { got[++m] = $2; next }
    /^failures:[[:space:]]*$/ { n = 0; inl = 1; seen = 0; next }
    inl && /^    [^[:space:]]+[[:space:]]*$/ { x = $0; sub(/^    /, "", x); sub(/[[:space:]]+$/, "", x); l[++n] = x; seen = 1; next }
    inl && !seen && /^[[:space:]]*$/ { next }
    { inl = 0 }' "$1"
}
summarize() {
  local ran_ok=$2
  local b=$1 name secs rc log line ctx
  local step_lines=() test_lines=() test_logs=() suite_words=() step_names=() i old_tests old_suites old_release
  while IFS=$'\t' read -r name secs rc log ctx; do
    [ "$rc" != 0 ] || continue
    step_lines+=("$name"$'\t'"$log")
    step_names+=("$name")
    [ -f "$log" ] || continue
    while IFS= read -r line; do
      test_lines+=("$line")
      test_logs+=("$log")
    done < <(sed -n -E 's/^[[:space:]]*(FAIL|TIMEOUT|SIGABRT|SIGSEGV|SIGBUS|SIGILL|SIGFPE|SIGKILL|SIGTERM|ABORT|EXEC-FAIL|LEAK-FAIL)[[:space:]]+\[[^]]*\][[:space:]]+(\([[:space:]]*[0-9]+\/[[:space:]]*[0-9]+\)[[:space:]]+)?([^[:space:]]+)[[:space:]]+([^[:space:]]+)[[:space:]]*$/\3 \4/p' "$log")
    for line in $(sed -n 's/^FAILED suites://p' "$log" | tr '+' ' '); do suite_words+=("$line"); done
    case $name in
      "cargo test --release"*)
        while IFS= read -r line; do
          test_lines+=("$line")
          test_logs+=("$log")
        done < <(release_failures "$log")
        ;;
    esac
  done < "$STEPS"
  # unique tests, each with the log where it was first named
  local uniq_tests=() uniq_logs=() seen=$'\n'
  for i in "${!test_lines[@]}"; do
    case $seen in *$'\n'"${test_lines[$i]}"$'\n'*) continue ;; esac
    seen+="${test_lines[$i]}"$'\n'
    uniq_tests+=("${test_lines[$i]}")
    uniq_logs+=("${test_logs[$i]}")
  done
  local uniq_suites=() w
  for w in "${suite_words[@]}"; do
    case " ${uniq_suites[*]:-} " in *" $w "*) ;; *) uniq_suites+=("$w") ;; esac
  done
  if [ "$MODE" = rerun ]; then
    # what was not run again (or ended before it could name its failures) stays recorded
    # (the tests of the release step, `release:` lines, are told apart from nextest's, #1083)
    local new_nextest=0 new_release=0
    for i in "${!uniq_tests[@]}"; do
      case ${uniq_tests[$i]} in release:*) new_release=$((new_release + 1)) ;; *) new_nextest=$((new_nextest + 1)) ;; esac
    done
    if ! ran_step "cargo nextest run, the" || { failed_step "cargo nextest run, the" && [ "${new_nextest:-0}" -eq 0 ]; }; then
      while IFS= read -r line; do uniq_tests+=("$line"); uniq_logs+=("(not run again; recorded earlier)"); done < <(grep -v '^#' "$FAILED_TESTS" 2>/dev/null | command grep -v '^release:' || true)
    fi
    if ! ran_step "cargo test --release, the" || { failed_step "cargo test --release, the" && [ "${new_release:-0}" -eq 0 ]; }; then
      while IFS= read -r line; do uniq_tests+=("$line"); uniq_logs+=("(not run again; recorded earlier)"); done < <(grep '^release:' "$FAILED_TESTS" 2>/dev/null || true)
    fi
    if ! ran_step "real-server suites again" || { failed_step "real-server suites again" && [ ${#uniq_suites[@]} -eq 0 ]; }; then
      for w in $(grep -v '^#' "$FAILED_SUITES" 2>/dev/null | tr '+' ' ' || true); do uniq_suites+=("$w"); done
    fi
    # a failed step is dropped from the record only when its re-run took its place: the nextest step that
    # named failed tests (the tests are run again), the podman step that named failed suites. One that named
    # none (a build error, a crash) cannot be confirmed by a re-run and stays.
    old_tests=$(grep -v '^#' "$FAILED_TESTS" 2>/dev/null | command grep -vc '^release:' || true)
    old_release=$(grep -c '^release:' "$FAILED_TESTS" 2>/dev/null || true)
    old_suites=$(grep -vc '^#' "$FAILED_SUITES" 2>/dev/null || true)
    while IFS= read -r line; do
      case $line in
        "cargo nextest run"*) [ "${old_tests:-0}" -gt 0 ] && ran_step "cargo nextest run, the" && continue ;;
        "cargo test --release"*) [ "${old_release:-0}" -gt 0 ] && ran_step "cargo test --release, the" && continue ;;
        "nextest build"*) ran_step "nextest build" && continue ;;
        "real-server suites"*) [ "${old_suites:-0}" -gt 0 ] && ran_step "real-server suites again" && continue ;;
      esac
      step_names+=("$line"); step_lines+=("$line"$'\t'"(not run again)")
    done < <(grep -v '^#' "$FAILED_STEPS" 2>/dev/null || true)
  fi
  write_record "$FAILED_TESTS" "$b" "${uniq_tests[@]}"
  write_record "$FAILED_SUITES" "$b" "${uniq_suites[@]}"
  write_record "$FAILED_STEPS" "$b" "${step_names[@]}"
  if [ ${#step_lines[@]} -eq 0 ] && [ ${#uniq_tests[@]} -eq 0 ] && [ ${#uniq_suites[@]} -eq 0 ]; then
    return 0
  fi
  if [ "$ran_ok" = yes ]; then
    # a re-run that passed: what it did not run stays recorded, and a full check clears it
    echo "note: everything run again passed; still recorded as failed, not run again: ${#step_lines[@]} steps, ${#uniq_tests[@]} tests, ${#uniq_suites[@]} podman suites (in ${FAILED_STEPS%/*}): run scripts/land.sh --check-only $b after fixing them" >&2
    return 0
  fi
  {
    echo "== failures of $b: ${#step_lines[@]} steps, ${#uniq_tests[@]} tests, ${#uniq_suites[@]} podman suites"
    for line in "${step_lines[@]}"; do echo "  failed step: ${line%%$'\t'*} (log: ${line#*$'\t'})"; done
    for i in "${!uniq_tests[@]}"; do echo "  failed test: ${uniq_tests[$i]} (log: ${uniq_logs[$i]})"; done
    for w in "${uniq_suites[@]}"; do echo "  failed podman suite: $w"; done
    if [ -s "$TEX_LOGS_KEPT_FILE" ]; then echo "  LuaLaTeX logs of the failed compiles (tex_env): $(cat "$TEX_LOGS_KEPT_FILE")"; fi
    echo "The failed tests are in $FAILED_TESTS, the suites in $FAILED_SUITES, the steps in $FAILED_STEPS."
    echo "Run only them again with: scripts/land.sh --rerun-failed $b"
  } >&2
}

# The trees that passed a check (FORGE-034, #1047): `passed-trees.tsv` has one line per passing --check-only (or --rerun-failed that
# cleared every record): tree, release yes|no, env tests yes|no, unix time, branch, merged commit; the last 50 lines are kept.
# Writing never fails a run. A landing whose merge has the same tree skips the checks (see passed_tree_match).
record_passed_tree() { # branch release env [coverage: yes|skip, default this run's] [all tests: yes|no, default this run's]
  {
    local tree
    tree=$(git -C "$WT" rev-parse 'HEAD^{tree}') || return 0
    printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$tree" "$2" "$3" "$(date +%s)" "$1" "$(git -C "$WT" rev-parse HEAD)" "${4:-$COVERAGE}" "${5:-$ALL_TESTS}" >> "$PASSED_TREES"
    tail -n 50 "$PASSED_TREES" > "$PASSED_TREES.tmp" && mv -f "$PASSED_TREES.tmp" "$PASSED_TREES"
  } 2>/dev/null || true
}
# A --rerun-failed that passed and left no failure recorded makes the tree good as well, with the flags of the full check
# that made the records (last-check.tsv: branch, release, env, merged tree), but only when the rerun merged that same tree:
# a rerun re-runs just the failed tests, so for another tree (origin/main or the branch moved) the rest was never checked.
# Nothing is recorded for another branch, another tree or an old file without the tree.
record_rerun_tree() { # branch
  local lb lr le lt lc la f
  for f in "$FAILED_TESTS" "$FAILED_SUITES" "$FAILED_STEPS"; do
    ! command grep -qv '^#' "$f" 2>/dev/null || return 0
  done
  IFS=$'\t' read -r lb lr le lt lc la < "$LAST_CHECK" 2>/dev/null || return 0
  [ "$lb" = "$1" ] || return 0
  [ -n "$lt" ] && [ "$lt" = "$(git -C "$WT" rev-parse 'HEAD^{tree}' 2>/dev/null)" ] || return 0
  record_passed_tree "$1" "$lr" "$le" "${lc:-yes}" "${la:-no}"
}
# Whether the merged tree in $WT passed before, strictly enough and recently enough: prints "<age in seconds><TAB><branch>".
passed_tree_match() {
  local tree
  tree=$(git -C "$WT" rev-parse 'HEAD^{tree}' 2>/dev/null) || return 1
  [ -s "$PASSED_TREES" ] || return 1
  awk -F'\t' -v t="$tree" -v rel="$RELEASE" -v env="$ENV_TESTS" -v cov="$COVERAGE" -v all="$ALL_TESTS" -v now="$(date +%s)" -v max="${LAND_PASSED_MAX_AGE:-43200}" '
    $1 == t && ($2 == "yes" || rel != "yes") && ($3 == "yes" || env != "yes") && ($7 != "skip" || cov == "skip") && ($8 == "yes" || all != "yes") && now - $4 <= max { age = now - $4; b = $5; ok = 1 }
    END { if (ok) { print age "\t" b; exit 0 } exit 1 }' "$PASSED_TREES"
}

for b in "${BRANCHES[@]}"; do
  echo "== $b"
  if [ "$MODE" = rerun ]; then
    for f in "$FAILED_TESTS" "$FAILED_SUITES" "$FAILED_STEPS"; do
      if [ ! -f "$f" ]; then
        echo "land.sh: no record of failures ($f): run scripts/land.sh --check-only $b first" >&2
        exit 2
      fi
      if [ "$(head -n 1 "$f")" != "# $b" ]; then
        echo "land.sh: $f is the record of '$(head -n 1 "$f" | sed 's/^# //')', not of $b: run scripts/land.sh --check-only $b first" >&2
        exit 2
      fi
    done
  fi
  start_landing "$b"
  begin_step merge
  git fetch -q "$REMOTE"
  if ! ref=$(resolve "$b"); then
    echo "land.sh: no branch or commit named $b" >&2
    exit 1
  fi
  base=$(git rev-parse "refs/remotes/$REMOTE/main")
  if git merge-base --is-ancestor "$ref" "$base"; then
    echo "already on $REMOTE/main, nothing to land or to check"
    STEP_NAME=""
    RESULT=nothing
    finish_landing
    continue
  fi
  remove_worktree
  git worktree add -q --detach "$WT" "$base"
  if ! git -C "$WT" merge -q --no-ff --no-edit -m "Merge branch '$b' (landed locally, FORGE-011)" "$ref" >/dev/null 2>&1; then
    echo "land.sh: $b conflicts with $REMOTE/main in:" >&2
    git -C "$WT" diff --name-only --diff-filter=U | sed 's/^/  /' >&2
    echo "Merge $REMOTE/main into $b, resolve the conflict there and run land.sh again. $REMOTE/main is unchanged." >&2
    RESULT=conflict
    exit 1
  fi
  end_step 0
  checks_ok=yes
  if [ "$MODE" = rerun ]; then
    in_worktree checks "$base" run_rerun || checks_ok=no
  else
    if [ "$MODE" = land ] && [ "$RECHECK" = no ] && match=$(passed_tree_match); then
      echo "-- SKIPPED: the checks: the merged tree $(git -C "$WT" rev-parse --short 'HEAD^{tree}') passed --check-only of ${match#*$'\t'} $((${match%%$'\t'*} / 60)) min ago (FORGE-034; --recheck runs them anyway)"
      begin_step "checks skipped: same tree passed (FORGE-034)"
      end_step 0
    else
      { printf '%s\t%s\t%s\t%s\t%s\t%s\n' "$b" "$RELEASE" "$ENV_TESTS" "$(git -C "$WT" rev-parse 'HEAD^{tree}')" "$COVERAGE" "$ALL_TESTS" > "$LAST_CHECK"; } 2>/dev/null || true # a landing writes it too (#1079), so a --rerun-failed after a failed landing counts
      in_worktree checks "$base" || checks_ok=no
    fi
  fi
  summarize "$b" "$checks_ok"
  if [ "$checks_ok" = yes ]; then
    case $MODE in
      check) record_passed_tree "$b" "$RELEASE" "$ENV_TESTS" ;;
      rerun) record_rerun_tree "$b" ;;
    esac
  fi
  if [ "$checks_ok" = no ]; then
    if [ "$MODE" = land ]; then
      echo "land.sh: a check failed for $b; $REMOTE/main is unchanged." >&2
    else
      echo "land.sh: the check of $b failed; nothing was pushed." >&2
    fi
    RESULT=failed
    exit 1
  fi
  if [ "$MODE" != land ]; then
    echo "checked $b merged with $REMOTE/main ($(git -C "$WT" rev-parse --short HEAD)): all checks passed; nothing was pushed."
    RESULT=checked
    finish_landing
    continue
  fi
  if ! in_worktree report "$b"; then
    echo "land.sh: the lines-of-code report failed for $b; $REMOTE/main is unchanged." >&2
    RESULT=failed
    exit 1
  fi
  begin_step push
  if ! git -C "$WT" push -q "$REMOTE" HEAD:main; then
    echo "land.sh: $REMOTE/main moved while $b was checked (pushed by hand?); run land.sh again." >&2
    RESULT=failed
    exit 1
  fi
  end_step 0
  echo "landed $b as $(git -C "$WT" rev-parse --short HEAD) on $REMOTE/main"
  RESULT=landed
  update_local_main "$(git -C "$WT" rev-parse HEAD)"
  finish_landing
done
