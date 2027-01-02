#!/bin/bash
# The rule tests about the workflows and release scripts (BUILD-084, FORGE-025, FORGE-026, BUILD-016...) and the shell tests of the
# scripts, without a build of `shale`:
# only serde_yaml, toml and libc are built by cargo (test-dir, outside the workspace, by rustc), each test file is one `rustc --test`. The Forgejo job `checks` runs this
# (ADR-0094); `cargo test` runs the same files with everything else. Needs jq. Cargo's messages go to the log.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
export CARGO_MANIFEST_DIR="$PWD"
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT
messages="$OUT/cargo.json"
# one call each: cargo 1.100 panics when `libc` is named beside another package
# `toml@1`: the one of Cargo.toml, another crate brings an older one
for lib in serde_yaml toml@1 libc; do cargo build --locked -p "$lib" --message-format=json-render-diagnostics >> "$messages"; done
rlib() { jq -r --arg name "$1" 'select(.reason == "compiler-artifact" and .target.name == $name) | .filenames[] | select(endswith(".rlib"))' "$messages" | tail -n 1; }
externs=()
for lib in serde_yaml toml libc; do
  file=$(rlib "$lib")
  [ -n "$file" ] || { echo "workflow-rules.sh: cargo built no library $lib" >&2; exit 1; }
  externs+=(--extern "$lib=$file")
done
# every folder that holds a library cargo built: rustc finds the dependencies of the three there
while IFS= read -r dir; do externs+=(-L "dependency=$dir"); done < <(jq -r 'select(.reason == "compiler-artifact") | .filenames[] | select(endswith(".rlib") or endswith(".so") or endswith(".rmeta")) | sub("/[^/]*$"; "")' "$messages" | sort -u)
rustc --edition 2021 --crate-type rlib --crate-name test_dir crates/test-dir/src/lib.rs "${externs[@]}" --out-dir "$OUT"
externs+=(--extern "test_dir=$OUT/libtest_dir.rlib")
# these two drive podman, X11 programs and 50 GB of free disk: the full check on the owner's computer runs them (FORGE-042), a small
# container without podman cannot
skip=()
if ! command -v podman >/dev/null 2>&1; then
  skip=(--skip dev_011_test_env_tests_script_passes --skip dev_201_test_perf_memory_script_passes)
  echo "no podman here: test-env-tests.sh and test-perf-memory.sh are left out, the full check runs them"
fi
failed=0
for name in workflow_rules release_downloads release_scripts matrix_feature; do
  echo "== $name"
  rustc --edition 2021 --test "tests/$name.rs" "${externs[@]}" -o "$OUT/$name"
  # release_scripts runs the shell tests of the scripts too
  "$OUT/$name" "${skip[@]}" || failed=1
done
exit "$failed"
