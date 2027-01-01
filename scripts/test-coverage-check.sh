#!/bin/bash
# Tests scripts/coverage-check.sh (DEV-128, DEV-010, #979) with a stand-in `cargo` that answers `cargo llvm-cov …` and writes the lcov
# file given in FAKE_LCOV: the measurement, the ratchet, the record of a pass, the fingerprint of the code and the missing tool. No cargo build.
#   bash scripts/test-coverage-check.sh
set -u
SRC="$(cd "$(dirname "$0")/.." && pwd)"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
FAILED=0
N=0
# independent of the caller's environment: run inside a coverage measurement, the stand-in cargo would delete the real profile data.
# Everything coverage-check.sh or the stand-in cargo reads is unset; the tests set what they need themselves.
unset CARGO_TARGET_DIR CARGO_LLVM_COV_TARGET_DIR CARGO_LLVM_COV_BUILD_DIR COVERAGE_TARGET_DIR LLVM_PROFILE_FILE CARGO_LLVM_COV CARGO_LLVM_COV_SHOW_ENV \
  RUSTC_WRAPPER RUSTFLAGS COVERAGE_RUNNER FAKE_NO_LLVMCOV FAKE_FAIL_BUILD FAKE_FAIL_CLEAN FAKE_LCOV COVERAGE_RECORD
export GIT_CONFIG_GLOBAL="$TMP/gitconfig"
git config --global user.email t@example.com
git config --global user.name test
git config --global commit.gpgsign false
git config --global init.defaultBranch main

# the stand-in cargo also takes the `build` and `test` of `run` (BUILD-084); FAKE_FAIL_BUILD makes the build fail
# the stand-in cargo behaves like cargo-llvm-cov 0.9.1 where it matters here: `show-env` names the target folder as it is (no subfolder) and
# a profile file `<workspace>-%p-%28m.profraw` in it; `clean --workspace` removes old profile data and the programs
# (here the files of `debug/`) of that folder, and fails with FAKE_FAIL_CLEAN; `report` reads every `*.profraw` of CARGO_LLVM_COV_TARGET_DIR,
# else of `<target>/llvm-cov-target`, fails when there is none, and counts an old program (`debug/old-*`) that is there as lines never run
mkdir "$TMP/bin"
cat > "$TMP/bin/cargo" <<'CARGO'
#!/bin/sh
echo "$*" >> "$FAKE_LOG"
base=${CARGO_TARGET_DIR:-target}
# `build` and `test` of `run`, only in the environment of show-env (else nothing would be instrumented): the test leaves a profile file
case "$1" in
  build | test)
    [ -n "${RUSTFLAGS:-}" ] || { echo "cargo $1 without the instrumented environment" >&2; exit 9; }
    echo "$1 in $base" >> "$FAKE_LOG.dirs"
    mkdir -p "$base"
    if [ "$1" = build ] && [ -n "${FAKE_FAIL_BUILD:-}" ]; then echo "build broke" >&2; exit 101; fi
    [ "$1" != test ] || touch "$base/shale-1.profraw"
    exit 0 ;;
esac
[ "$1" = llvm-cov ] || { echo "unexpected cargo $*" >&2; exit 9; }
shift
case "$1" in
  --version) [ -z "${FAKE_NO_LLVMCOV:-}" ] || { echo "error: no such command: llvm-cov" >&2; exit 101; }; echo "cargo-llvm-cov 0.9.1" ;;
  show-env)
    echo "export CARGO_LLVM_COV_TARGET_DIR=\"$base\""
    echo "export CARGO_TARGET_DIR=\"$base\""
    echo "export LLVM_PROFILE_FILE=\"$base/$(basename "$PWD")-%p-%28m.profraw\""
    echo "export RUSTFLAGS=\"-C instrument-coverage\"" ;;
  report)
    shift
    dir=${CARGO_LLVM_COV_TARGET_DIR:-$base/llvm-cov-target}
    ls "$dir"/*.profraw > /dev/null 2>&1 || { echo "error: failed to merge profile data: not found *.profraw files in $dir" >&2; exit 1; }
    out=""
    while [ $# -gt 0 ]; do [ "$1" = --output-path ] && out=$2; shift; done
    if [ -z "$out" ]; then echo "table of the coverage per file"; exit 0; fi
    cp "$FAKE_LCOV" "$out"
    for old in "$dir"/debug/old-*; do
      [ ! -e "$old" ] || printf 'SF:src/gone.rs\nLF:10000\nLH:0\nend_of_record\n' >> "$out"
    done ;;
  clean)
    [ -z "${FAKE_FAIL_CLEAN:-}" ] || { echo "error: clean broke" >&2; exit 101; }
    dir=${CARGO_LLVM_COV_TARGET_DIR:-$base}
    rm -rf "$dir"/*.profraw "$dir"/*.profdata "$dir/debug" ;;
  *) echo "unexpected cargo llvm-cov $*" >&2; exit 9 ;;
esac
CARGO
chmod +x "$TMP/bin/cargo"
export PATH="$TMP/bin:$PATH" FAKE_LOG="$TMP/cargo.log" COVERAGE_RECORD="$TMP/record.tsv"

mkdir "$TMP/work"
cd "$TMP/work" || exit 1
git init -q .
mkdir -p scripts .forgejo/scripts src docs
cp "$SRC/scripts/coverage-check.sh" scripts/
cp "$SRC/.forgejo/scripts/check-coverage.sh" .forgejo/scripts/
printf '60.00\n' > .forgejo/coverage-baseline
printf '[package]\nname = "shale"\nversion = "0.3.0"\n\n[dependencies]\nother = { version = "9.9.9" }\n' > Cargo.toml
printf '[[package]]\nname = "other"\nversion = "9.9.9"\n\n[[package]]\nname = "shale"\nversion = "0.3.0"\n' > Cargo.lock
printf 'fn main() {}\n' > src/main.rs
printf 'notes\n' > docs/a.md
git add -A && git commit -q -m "Start (Refs #1)"

lcov() { # total hit lines out of 10000: FAKE_LCOV with one big and one small file
  printf 'SF:src/big.rs\nLF:%s\nLH:%s\nend_of_record\nSF:src/small.rs\nLF:10\nLH:10\nend_of_record\n' 10000 "$1" > "$TMP/lcov"
  export FAKE_LCOV="$TMP/lcov"
}
check() {
  N=$((N + 1))
  if eval "$2"; then echo "ok $N - $1"; else echo "not ok $N - $1"; FAILED=1; fi
}
# expect <name> <code> <needle> <args>…
expect() {
  local name=$1 code=$2 needle=$3
  shift 3
  N=$((N + 1))
  OUT=$(bash scripts/coverage-check.sh "$@" 2>&1)
  GOT=$?
  if [ "$GOT" = "$code" ] && printf '%s' "$OUT" | grep -Fq -- "$needle"; then echo "ok $N - $name"; else echo "not ok $N - $name (exit $GOT): $OUT"; FAILED=1; fi
}
records() { [ -f "$COVERAGE_RECORD" ] && wc -l < "$COVERAGE_RECORD" || echo 0; }

# the limit is 59.50 %
expect "dev_128: no record before any check" 1 "no passed coverage check is recorded" passed
lcov 8000
expect "dev_128: a total above the limit passes and prints total, limit and distance" 0 "distance to the limit: +20.52" run
check "dev_128: the pass is recorded" '[ "$(records)" = 1 ]'
check "dev_128: the two reports of the measurement have the ignore regex of #1121" '[ "$(grep -c -- "--ignore-filename-regex _tests/" "$FAKE_LOG")" = 2 ] && grep -Fq "llvm-cov report --lcov --output-path lcov.info" "$FAKE_LOG"'
# spec: BUILD-084: clean, then the programs on their own, then the tests, then the report; one of each, and no `cargo llvm-cov` run of its own
steps() { grep -v -e '^llvm-cov --version' -e '^llvm-cov show-env' "$FAKE_LOG" | sed 's/ --ignore-filename-regex.*//; s/ --output-path.*//' | paste -sd,; }
check "dev_128: run cleans, builds the programs, then runs the tests, then reports (BUILD-084)" \
  '[ "$(steps)" = "llvm-cov clean --workspace,build --locked --bins --examples,test --locked --tests,llvm-cov report --lcov,llvm-cov report" ]'
check "dev_128: build and tests work in llvm-cov-target, the folder of cargo llvm-cov" '[ "$(paste -sd, "$FAKE_LOG.dirs")" = "build in $TMP/work/target/llvm-cov-target,test in $TMP/work/target/llvm-cov-target" ]'
: > "$FAKE_LOG"
FAKE_FAIL_BUILD=1 bash scripts/coverage-check.sh run > /dev/null 2>&1
check "dev_128: a failing build of the programs ends the check before any test and records nothing" '[ "$(records)" = 1 ] && ! grep -q "^test " "$FAKE_LOG"'
expect "dev_128: the passed record is found for the same code" 0 "coverage check passed for this code" passed
lcov 5000
expect "dev_128: a total below the limit fails and names the worst files" 1 "uncovered lines  src/big.rs" run
check "dev_128: a failed check records nothing" '[ "$(records)" = 1 ]'
lcov 5950
expect "dev_128: a total just above the limit passes with the warning" 0 "WARNING: the total is only +0.0" run
check "dev_128: ...and is recorded" '[ "$(records)" = 2 ]'

# the record is by the content of the code
# shellcheck disable=SC2034 # used in the eval of check
before=$(bash scripts/coverage-check.sh fingerprint)
sed -i 's/^version = "0.3.0"/version = "0.4.0-rc.1"/' Cargo.toml
awk '/^name = "shale"$/ { on = 1; print; next } on && /^version = / { print "version = \"0.4.0-rc.1\""; on = 0; next } { print }' Cargo.lock > Cargo.lock.new && mv Cargo.lock.new Cargo.lock
printf 'more notes\n' >> docs/a.md
printf '## [Unreleased]\n' > CHANGELOG.md
git add -A && git commit -q -m "Version 0.4.0-rc.1 (Refs #1)"
check "dev_128: a version bump, a changelog and a document leave the fingerprint alone" '[ "$(bash scripts/coverage-check.sh fingerprint)" = "$before" ] && [ "$(bash scripts/coverage-check.sh fingerprint HEAD)" = "$before" ]'
expect "dev_128: so the record of the code before the bump holds" 0 "coverage check passed for this code" passed HEAD
sed -i 's/9\.9\.9/9.9.8/' Cargo.lock
check "dev_128: another dependency version in Cargo.lock changes it" '[ "$(bash scripts/coverage-check.sh fingerprint)" != "$before" ]'
git checkout -q Cargo.lock
printf 'fn main() { println!("x"); }\n' > src/main.rs
git add -A && git commit -q -m "Code (Refs #1)"
expect "dev_128: a change of Rust code needs a new check" 1 "no passed coverage check is recorded" passed HEAD
check "dev_128: the working tree and the commit give one fingerprint" '[ "$(bash scripts/coverage-check.sh fingerprint)" = "$(bash scripts/coverage-check.sh fingerprint HEAD)" ]'
printf '59.00\n' > .forgejo/coverage-baseline
git add -A && git commit -q -m "Baseline (Refs #1)"
lcov 8000
bash scripts/coverage-check.sh run > /dev/null 2>&1
printf '70.00\n' > .forgejo/coverage-baseline
git add -A && git commit -q -m "Baseline (Refs #1)"
expect "dev_128: another baseline needs a new check" 1 "no passed coverage check is recorded" passed HEAD

# the missing tool is an error with the install command, never a silent pass
export FAKE_NO_LLVMCOV=1
expect "dev_128: a missing cargo-llvm-cov is an error with the install command" 3 "cargo install cargo-llvm-cov --version 0.9.1 --locked" run
expect "dev_128: require-tool says so as well" 3 "cargo-llvm-cov is missing" require-tool
expect "dev_128: with-env needs the tool too" 3 "cargo-llvm-cov is missing" with-env -- true
unset FAKE_NO_LLVMCOV

# `run` cleans old profile data first, so old data is not mixed into the total
lcov 8000
mkdir -p tgt/llvm-cov-target
touch tgt/llvm-cov-target/old-run.profraw
CARGO_TARGET_DIR=tgt bash scripts/coverage-check.sh run > /dev/null 2>&1
check "dev_128: run removes the old profile data before it measures" '[ ! -e tgt/llvm-cov-target/old-run.profraw ] && [ -e tgt/llvm-cov-target/shale-1.profraw ]'
rm -rf tgt

# with-env: the environment of show-env, the target folder as it is, one pooled profile file per binary and merge slot
mkdir -p "$TMP/tgt"
touch "$TMP/tgt/old-1.profraw" "$TMP/tgt/old.profdata"
OUT=$(COVERAGE_TARGET_DIR="$TMP/tgt" bash scripts/coverage-check.sh with-env --fresh -- sh -c 'echo "profile=$LLVM_PROFILE_FILE target=$CARGO_TARGET_DIR flags=$RUSTFLAGS"; touch "${LLVM_PROFILE_FILE%/*}/made.profraw"' 2>&1)
check "dev_128: with-env pools the profile files: the name of show-env without the process id, with its merge slots, in the target folder" 'printf "%s" "$OUT" | grep -Fq "profile=$TMP/tgt/work-%28m.profraw target=$TMP/tgt flags=-C instrument-coverage"'
check "dev_128: with-env --fresh removes old profile data" '[ ! -e "$TMP/tgt/old-1.profraw" ] && [ ! -e "$TMP/tgt/old.profdata" ] && [ -e "$TMP/tgt/made.profraw" ]'
lcov 5000
export COVERAGE_TARGET_DIR="$TMP/tgt"
expect "dev_128: report --in-env finds the data that with-env made and checks the ratchet" 1 "Limit: 69.50 %" report --in-env --lcov "$TMP/out.lcov"
check "dev_128: report writes the lcov file it was given" '[ -s "$TMP/out.lcov" ]'
expect "dev_128: a report outside the environment looks in llvm-cov-target and finds nothing" 1 "not found *.profraw files in $TMP/tgt/llvm-cov-target" report --lcov "$TMP/out2.lcov"

# spec: DEV-128 (#1907): the programs of an earlier build count into the report; --clean removes them, --fresh keeps them
old_program() { mkdir -p "$TMP/tgt/debug" && touch "$TMP/tgt/debug/old-program"; }
lcov 8000
old_program
bash scripts/coverage-check.sh with-env --fresh -- sh -c 'touch "${LLVM_PROFILE_FILE%/*}/made.profraw"' > /dev/null 2>&1
# the break: run the clean of `--clean` for `--fresh` as well, in with-env of coverage-check.sh
check "dev_128: with-env --fresh keeps the programs" '[ -e "$TMP/tgt/debug/old-program" ]'
expect "dev_128: an old program in the folder lowers the total" 1 "uncovered lines  src/gone.rs" report --in-env --lcov "$TMP/out.lcov"
: > "$FAKE_LOG"
OUT=$(bash scripts/coverage-check.sh with-env --clean -- sh -c '[ ! -e "$CARGO_TARGET_DIR/debug/old-program" ] && echo cleaned-first; touch "${LLVM_PROFILE_FILE%/*}/made.profraw"' 2>&1)
# the break: drop the `cargo llvm-cov clean --workspace` line of with-env in coverage-check.sh
check "dev_128: with-env --clean cleans the workspace once, before the command" 'printf "%s" "$OUT" | grep -Fq cleaned-first && [ "$(grep -c "^llvm-cov clean --workspace$" "$FAKE_LOG")" = 1 ]'
# the break: the same
expect "dev_128: an old program does not change the total after with-env --clean" 0 "distance to the limit: +10.52" report --in-env --lcov "$TMP/out.lcov"
export FAKE_FAIL_CLEAN=1
# the break: append `|| true` to the clean of with-env in coverage-check.sh
expect "dev_128: a failing clean ends the check with its error" 101 "clean broke" with-env --clean -- touch "$TMP/ran"
check "dev_128: ...and the command does not run" '[ ! -e "$TMP/ran" ]'
unset FAKE_FAIL_CLEAN
unset COVERAGE_TARGET_DIR
expect "dev_128: an unknown subcommand is a bad call" 2 "usage:" nonsense

# spec: DEV-128
# the caller's measurement environment is left alone: this script, started with the variables of a measurement, keeps its profile data
if [ -z "${TEST_COVERAGE_CHECK_NESTED:-}" ]; then
  mkdir -p "$TMP/outer/llvm-cov-target"
  touch "$TMP/outer/llvm-cov-target/real.profraw" "$TMP/outer/real-1.profraw"
  TEST_COVERAGE_CHECK_NESTED=1 CARGO_TARGET_DIR="$TMP/outer" CARGO_LLVM_COV_TARGET_DIR="$TMP/outer" COVERAGE_TARGET_DIR="$TMP/outer" LLVM_PROFILE_FILE="$TMP/outer/real-%p.profraw" \
    bash "$SRC/scripts/test-coverage-check.sh" > "$TMP/nested.out" 2>&1
  NESTED=$?
  N=$((N + 1))
  if [ "$NESTED" = 0 ] && [ -e "$TMP/outer/llvm-cov-target/real.profraw" ] && [ -e "$TMP/outer/real-1.profraw" ]; then
    echo "ok $N - dev_128: the test ignores the caller's measurement environment and keeps its profile data"
  else
    echo "not ok $N - dev_128: the test ignores the caller's measurement environment (exit $NESTED): $(tail -5 "$TMP/nested.out")"
    FAILED=1
  fi
fi

echo "$N tests"
exit "$FAILED"
