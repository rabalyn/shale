#!/bin/sh
# Whether a change needs the benchmark tests (`cargo test --features bench bench::`, BUILD-035,
# #449, #1047). Usage: bench-tests-wanted.sh <base> <head>; prints "yes" or "no" for the change
# from <base> to <head>. Yes when it touches the harness: `src/bench/`, `benches/`,
# `scripts/bench*.sh` (this script too) or `rust-toolchain.toml`; or when the diff of `Cargo.toml`,
# `src/main.rs` or `scripts/land.sh` adds or removes a line that names `bench` (any case: the
# feature, the module, the land step). `Cargo.lock` alone never says yes. scripts/land.sh runs the
# tests on yes and always with --release; the bench clippy step runs on every landing, so a change
# elsewhere that breaks the harness' build is still caught.
set -eu
cd "$(dirname "$0")/.."
# a failing git must not read as "no" (#1837)
changed=$(git diff --name-only "$1" "$2") || { echo "bench-tests-wanted.sh: git could not list the changed files" >&2; exit 1; }
if printf '%s\n' "$changed" | grep -E '^(src/bench/|benches/|scripts/bench[^/]*\.sh$|rust-toolchain\.toml$)' >/dev/null; then
  echo yes
  exit 0
fi
for f in Cargo.toml src/main.rs scripts/land.sh; do
  lines=$(git diff -U0 "$1" "$2" -- "$f") || { echo "bench-tests-wanted.sh: git could not show the diff of $f" >&2; exit 1; }
  if printf '%s\n' "$lines" | grep -E '^[+-]' | grep -Ev '^(\+\+\+|---)' | grep -i bench >/dev/null; then
    echo yes
    exit 0
  fi
done
echo no
