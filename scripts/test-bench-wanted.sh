#!/bin/bash
# Tests scripts/bench-tests-wanted.sh (spec BUILD-035, #449) on a throwaway repository: which
# changed files make a landing run the benchmark tests.
#   bash scripts/test-bench-wanted.sh
set -u
SCRIPT="$(cd "$(dirname "$0")" && pwd)/bench-tests-wanted.sh"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
FAILED=0
N=0
export GIT_CONFIG_GLOBAL="$TMP/gitconfig"
git config --global user.email t@example.com
git config --global user.name test
git config --global commit.gpgsign false
git config --global init.defaultBranch main

# the script finds the repository from its own folder, so it runs from a copy in the throwaway one
git init -q "$TMP/repo"
cd "$TMP/repo" || exit 1
mkdir scripts
cp "$SCRIPT" scripts/bench-tests-wanted.sh
git add -A && git commit -q -m start

# case <wanted: yes|no> <file>…: one commit that changes the files, and the answer for it
case_() {
  local want=$1 got
  shift
  for f in "$@"; do mkdir -p "$(dirname "$f")"; printf '# %s\n' "$RANDOM" >> "$f"; done
  git add -A && git commit -q -m change
  got=$(sh scripts/bench-tests-wanted.sh HEAD~1 HEAD)
  N=$((N + 1))
  if [ "$got" = "$want" ]; then echo "ok $N - $want: $*"; else echo "not ok $N - $want expected, got '$got': $*"; FAILED=1; fi
}

# line_case <wanted> <file> <line>: one commit that appends the line to the file, and the answer for it
line_case() {
  local want=$1 f=$2 got
  mkdir -p "$(dirname "$f")"
  printf '%s\n' "$3" >> "$f"
  git add -A && git commit -q -m change
  got=$(sh scripts/bench-tests-wanted.sh HEAD~1 HEAD)
  N=$((N + 1))
  if [ "$got" = "$want" ]; then echo "ok $N - $want: $f gets '$3'"; else echo "not ok $N - $want expected, got '$got': $f gets '$3'"; FAILED=1; fi
}

case_ yes src/bench/runner.rs
case_ yes src/bench/sub/deep.rs
case_ yes benches/x.rs
case_ yes scripts/bench.sh
case_ yes scripts/bench-compare.sh
case_ yes scripts/bench-tests-wanted.sh
case_ yes rust-toolchain.toml
case_ yes docs/a.md src/bench/mod.rs
# the files that define the build count only when a changed line names the harness (#1047)
case_ no Cargo.lock
line_case no Cargo.toml 'serde = "1"'
line_case yes Cargo.toml 'bench = []'
line_case yes Cargo.toml 'Bench-harness = "1"'
line_case no src/main.rs 'fn other() {}'
line_case yes src/main.rs 'mod bench;'
line_case no scripts/land.sh 'echo other'
line_case yes scripts/land.sh 's "cargo clippy --features bench" true'
case_ no Cargo.lock docs/a.md
case_ no src/editor/mod.rs
case_ no src/mainly.rs
case_ no src/benchmark_notes.rs
case_ no docs/spec/engineering.md README.md
case_ no scripts/test-land.sh scripts/make-tag.sh
case_ no tests/bench_scripts.rs
case_ no docs/Cargo.toml

# the break: let bench-tests-wanted.sh pipe `git diff` into grep again, so that a failing git answers "no"
got=$(sh scripts/bench-tests-wanted.sh no-such-commit HEAD 2>/dev/null); rc=$?
N=$((N + 1))
if [ "$rc" != 0 ] && [ "$got" != no ]; then echo "ok $N - a change that cannot be read is an error, not a \"no\""; else echo "not ok $N - a change that cannot be read is an error (exit $rc, '$got')"; FAILED=1; fi

exit "$FAILED"
