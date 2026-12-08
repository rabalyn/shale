#!/bin/bash
# The coverage check of DEV-010 and DEV-099 (#979): the measurement of the CI job `coverage` and its ratchet, run locally, and the
# record that a check passed, which the release scripts and land.sh read. The CI job calls this script, so the options of the
# measurement are in one place and the local check cannot drift away from CI.
#
#   scripts/coverage-check.sh [run]               measure (tests under `cargo llvm-cov`, as CI does), print the table, check the ratchet
#   scripts/coverage-check.sh report [--lcov F]   the same from profile data that is there already (`cargo llvm-cov nextest --no-report`
#                                                 in land.sh); F (default lcov.info) is the lcov file it writes
#   scripts/coverage-check.sh with-env [--fresh] -- CMD…
#                                                 run CMD in the instrumented environment of `cargo llvm-cov show-env` (land.sh runs
#                                                 `cargo nextest run` in it); the profile data is one pooled file per test binary
#                                                 (`shale-%m.profraw`, no `%p`: nextest starts a process per test); --fresh clears old data
#   scripts/coverage-check.sh require-tool        fail with the install command when cargo-llvm-cov is missing
#   scripts/coverage-check.sh fingerprint [REF]   the content hash of the code a measurement covers, of the working tree or of REF
#   scripts/coverage-check.sh passed [REF]        exit 0 and say so when a passed check is recorded for the code of REF (default: the
#                                                 working tree), exit 1 and name the command to run when not
#
# The ratchet is .forgejo/scripts/check-coverage.sh with .forgejo/coverage-baseline: the total, the limit (baseline minus 0.5
# points), the distance to it, a warning below 0.2 points above the limit (CI runs on arm64 in a container, its number differs a
# little) and, when it fails, the files with the most uncovered lines. A pass is recorded in `<git dir>/land/coverage-passed.tsv`
# (COVERAGE_RECORD names another file; the last 50 lines are kept): fingerprint, total, limit, unix time, branch, commit, runner.
# The fingerprint is a hash of the code the measurement depends on: every `*.rs`, every Cargo.toml and Cargo.lock, rust-toolchain*,
# and .forgejo/coverage-baseline, but not the version of the package `shale` in the root Cargo.toml and in Cargo.lock. So a
# version bump, a changelog or any documentation change keeps a record valid, and any change of code or of the baseline does not.
# The CI job is the reference: this check runs the tests in the same way (`cargo llvm-cov`, which uses `cargo test`) unless land.sh
# measures with nextest, which runs the same tests, and the total can differ from the arm64 CI run by a few hundredths of a point.
# COVERAGE_TARGET_DIR names the cargo target folder of the measurement (land.sh: `<git dir>/land/target-cov`; the data goes to its
# subfolder `llvm-cov-target`), else CARGO_TARGET_DIR as it is.
# Exit status: 0 passed, 1 below the limit (or no record), 2 a bad call, 3 cargo-llvm-cov is missing.
set -euo pipefail

cd "$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# the one place of the options CI and the local check share (DEV-010, #1121: test code in `*_tests/` folders is not counted)
IGNORE_REGEX='_tests/'
BASELINE=.forgejo/coverage-baseline
INSTALL="cargo install cargo-llvm-cov --version 0.9.1 --locked && rustup component add llvm-tools-preview"

[ -z "${COVERAGE_TARGET_DIR:-}" ] || export CARGO_TARGET_DIR=$COVERAGE_TARGET_DIR
common_dir() { git rev-parse --path-format=absolute --git-common-dir; }
record_file() { printf '%s' "${COVERAGE_RECORD:-$(common_dir)/land/coverage-passed.tsv}"; }

require_tool() {
  if ! cargo llvm-cov --version >/dev/null 2>&1; then
    echo "coverage-check.sh: cargo-llvm-cov is missing (the coverage check of DEV-010 needs it): install it with: $INSTALL" >&2
    exit 3
  fi
}

# The lines "<path><TAB><hash>" of the files a measurement depends on, of REF ($1, empty: the working tree). The package version
# is cut out of the root Cargo.toml and out of the `shale` entry of Cargo.lock (what scripts/release-lib.sh set_version changes).
CODE_FILES='\.rs$|(^|/)Cargo\.(toml|lock)$|(^|/)rust-toolchain|^\.forgejo/coverage-baseline$'
content() { # <ref|""> <path>
  if [ -n "$1" ]; then git show "$1:$2"; else cat -- "$2"; fi
}
normalised() { # <ref|""> <path>: the content, without the version of the package shale
  case $2 in
    Cargo.toml) content "$1" "$2" | sed '0,/^version = ".*"/s//version = "0"/' ;;
    Cargo.lock) content "$1" "$2" | awk '/^name = "shale"$/ { on = 1; print; next } on && /^version = / { print "version = \"0\""; on = 0; next } { print }' ;;
    *) return 1 ;;
  esac
}
fingerprint() { # [ref]
  local ref=${1:-} sum path meta
  {
    if [ -n "$ref" ]; then
      git -c core.quotepath=off ls-tree -r "$ref" | RE="$CODE_FILES" awk -F'\t' '$2 ~ ENVIRON["RE"] && $1 !~ /^160000/' | while IFS=$'\t' read -r meta path; do
        if normalised "$ref" "$path" >/dev/null 2>&1; then sum=$(normalised "$ref" "$path" | git hash-object --stdin); else sum=${meta##* }; fi
        printf '%s\t%s\n' "$path" "$sum"
      done
    else
      git -c core.quotepath=off ls-files | RE="$CODE_FILES" awk '$0 ~ ENVIRON["RE"]' | while IFS= read -r path; do
        [ -f "$path" ] || continue
        if normalised "" "$path" >/dev/null 2>&1; then sum=$(normalised "" "$path" | git hash-object --stdin); else sum=$(git hash-object -- "$path"); fi
        printf '%s\t%s\n' "$path" "$sum"
      done
    fi
  } | LC_ALL=C sort | git hash-object --stdin
}

# The ratchet over an lcov file, and the record of a pass.
judge() { # <lcov> <runner>
  local lcov=$1 runner=$2 rc=0 total limit
  sh .forgejo/scripts/check-coverage.sh "$lcov" "$BASELINE" || rc=$?
  [ "$rc" = 0 ] || return "$rc"
  total=$(awk -F: '/^LF:/ { lf += $2 } /^LH:/ { lh += $2 } END { printf "%.2f", 100 * lh / lf }' "$lcov")
  limit=$(awk -v b="$(tr -d ' \n' < "$BASELINE")" 'BEGIN { printf "%.2f", b - 0.5 }')
  record "$total" "$limit" "$runner"
}
record() { # total limit runner: never fails the check
  {
    local f
    f=$(record_file)
    mkdir -p "$(dirname "$f")"
    printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$(fingerprint)" "$1" "$2" "$(date +%s)" "$(git rev-parse --abbrev-ref HEAD 2>/dev/null || echo '?')" "$(git rev-parse --short HEAD 2>/dev/null || echo '?')" "$3" >> "$f"
    tail -n 50 "$f" > "$f.tmp" && mv -f "$f.tmp" "$f"
  } 2>/dev/null || echo "note: the pass could not be recorded"
}

report() { # [lcov out] [runner]
  local lcov=${1:-lcov.info} runner=${2:-cargo-test}
  cargo llvm-cov report --lcov --output-path "$lcov" --ignore-filename-regex "$IGNORE_REGEX"
  cargo llvm-cov report --ignore-filename-regex "$IGNORE_REGEX"
  judge "$lcov" "$runner"
}

passed() { # [ref]
  local ref=${1:-} fp f line
  fp=$(fingerprint "$ref")
  f=$(record_file)
  if [ -s "$f" ]; then
    line=$(awk -F'\t' -v fp="$fp" '$1 == fp { l = $0 } END { if (l != "") print l }' "$f")
    if [ -n "$line" ]; then
      IFS=$'\t' read -r _ total limit when branch commit runner <<< "$line"
      echo "coverage check passed for this code: $total % (limit $limit %), $((($(date +%s) - when) / 60)) min ago on $branch at $commit ($runner)"
      return 0
    fi
  fi
  echo "no passed coverage check is recorded for this code (${ref:-the working tree}, DEV-124): run scripts/coverage-check.sh in a checkout of that commit (about 15 minutes), or scripts/land.sh --check-only on a branch with it (the main orchestrator)"
  return 1
}

cmd=${1:-run}
[ $# -eq 0 ] || shift
case $cmd in
  run)
    require_tool
    # exactly what the CI job measures: the tests under cargo llvm-cov, then the table and the lcov file
    cargo llvm-cov --locked --no-report
    report lcov.info cargo-test
    ;;
  report)
    lcov=lcov.info
    if [ "${1:-}" = --lcov ]; then lcov=${2:?--lcov needs a file}; fi
    require_tool
    report "$lcov" "${COVERAGE_RUNNER:-nextest}"
    ;;
  with-env)
    fresh=no
    if [ "${1:-}" = --fresh ]; then fresh=yes; shift; fi
    [ "${1:-}" = -- ] && shift
    [ $# -gt 0 ] || { echo "usage: scripts/coverage-check.sh with-env [--fresh] -- CMD…" >&2; exit 2; }
    require_tool
    show=$(cargo llvm-cov show-env --export-prefix) || { echo "coverage-check.sh: cargo llvm-cov show-env failed" >&2; exit 2; }
    eval "$show"
    # CARGO_TARGET_DIR is now the folder of the instrumented build; the profile data of the run is pooled per test binary
    export LLVM_PROFILE_FILE="$CARGO_TARGET_DIR/${COVERAGE_PROFILE_NAME:-shale-%m.profraw}"
    if [ "$fresh" = yes ]; then rm -f "$CARGO_TARGET_DIR"/*.profraw "$CARGO_TARGET_DIR"/*.profdata; fi
    exec "$@"
    ;;
  require-tool) require_tool ;;
  fingerprint) fingerprint "${1:-}" ;;
  passed) passed "${1:-}" ;;
  -h|--help) sed -n '2,/^set -euo/{/^#/p}' "$0" | sed 's/^# \{0,1\}//' ;;
  *) echo "usage: scripts/coverage-check.sh [run|report [--lcov FILE]|with-env [--fresh] -- CMD…|require-tool|fingerprint [REF]|passed [REF]]" >&2; exit 2 ;;
esac
