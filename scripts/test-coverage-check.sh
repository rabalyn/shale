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
export GIT_CONFIG_GLOBAL="$TMP/gitconfig"
git config --global user.email t@example.com
git config --global user.name test
git config --global commit.gpgsign false
git config --global init.defaultBranch main

# the stand-in cargo: `llvm-cov --version` (fails with FAKE_NO_LLVMCOV), `llvm-cov --locked --no-report` (the tests), `llvm-cov report`
# (the lcov file from FAKE_LCOV, or a table) and `llvm-cov show-env` (the instrumented environment, as the real one prints it)
mkdir "$TMP/bin"
cat > "$TMP/bin/cargo" <<'CARGO'
#!/bin/sh
echo "$*" >> "$FAKE_LOG"
[ "$1" = llvm-cov ] || { echo "unexpected cargo $*" >&2; exit 9; }
shift
case "$1" in
  --version) [ -z "${FAKE_NO_LLVMCOV:-}" ] || { echo "error: no such command: llvm-cov" >&2; exit 101; }; echo "cargo-llvm-cov 0.9.1" ;;
  --locked) : ;;
  show-env) echo "export CARGO_TARGET_DIR=\"${CARGO_TARGET_DIR:-target}/llvm-cov-target\""; echo "export RUSTFLAGS=\"-C instrument-coverage\"" ;;
  report)
    shift
    out=""
    while [ $# -gt 0 ]; do [ "$1" = --output-path ] && out=$2; shift; done
    if [ -n "$out" ]; then cp "$FAKE_LCOV" "$out"; else echo "table of the coverage per file"; fi ;;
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
check "dev_128: the measurement runs the tests and the reports with the ignore regex of #1121" 'grep -Fq "llvm-cov --locked --no-report" "$FAKE_LOG" && [ "$(grep -c -- "--ignore-filename-regex _tests/" "$FAKE_LOG")" = 2 ]'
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

# with-env: the instrumented environment, one pooled profile file per binary
mkdir -p "$TMP/tgt/llvm-cov-target"
touch "$TMP/tgt/llvm-cov-target/old-1.profraw" "$TMP/tgt/llvm-cov-target/old.profdata"
OUT=$(COVERAGE_TARGET_DIR="$TMP/tgt" bash scripts/coverage-check.sh with-env --fresh -- sh -c 'echo "profile=$LLVM_PROFILE_FILE target=$CARGO_TARGET_DIR flags=$RUSTFLAGS"' 2>&1)
check "dev_128: with-env pools the profile files without the process id" 'printf "%s" "$OUT" | grep -Fq "profile=$TMP/tgt/llvm-cov-target/shale-%m.profraw target=$TMP/tgt/llvm-cov-target flags=-C instrument-coverage"'
check "dev_128: with-env --fresh removes old profile data" '[ ! -e "$TMP/tgt/llvm-cov-target/old-1.profraw" ] && [ ! -e "$TMP/tgt/llvm-cov-target/old.profdata" ]'
lcov 5000
expect "dev_128: report from existing profile data checks the ratchet" 1 "Limit: 69.50 %" report --lcov "$TMP/out.lcov"
check "dev_128: report writes the lcov file it was given" '[ -s "$TMP/out.lcov" ]'
expect "dev_128: an unknown subcommand is a bad call" 2 "usage:" nonsense

echo "$N tests"
exit "$FAILED"
