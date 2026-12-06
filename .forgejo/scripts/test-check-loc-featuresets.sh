#!/bin/sh
# Tests .forgejo/scripts/check-loc-featuresets.sh on throwaway trees (spec DEV-063).
#   sh .forgejo/scripts/test-check-loc-featuresets.sh
set -u
HERE="$(cd "$(dirname "$0")" && pwd)"
CHECK="$HERE/check-loc-featuresets.sh"
REPO="$(cd "$HERE/../.." && pwd)"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
FAILED=0
N=0

# tree <main.rs text> <featuresets.toml text>: a fresh tree in $TMP/t
tree() {
  rm -rf "$TMP/t"
  mkdir -p "$TMP/t/src" "$TMP/t/tools/loc-report"
  printf '%s\n' "$1" > "$TMP/t/src/main.rs"
  printf '%s\n' "$2" > "$TMP/t/tools/loc-report/featuresets.toml"
}
# expect <name> <exit code> <needle in the output, or - for none>
expect() {
  N=$((N + 1))
  OUT=$(sh "$CHECK" "$TMP/t" 2>&1); CODE=$?
  if [ "$CODE" != "$2" ]; then echo "not ok $N - $1: exit $CODE, wanted $2: $OUT"; FAILED=1; return; fi
  if [ "$3" != "-" ]; then
    case $OUT in
      *"$3"*) ;;
      *) echo "not ok $N - $1: the output lacks '$3': $OUT"; FAILED=1; return ;;
    esac
  fi
  echo "ok $N - $1"
}

SETS='[[set]]
name = "A"
features = ["alpha", "beta"]

[[set]]
name = "B"
features = [
    "gamma", # a comment, "not_a_name"
    "delta",
]'

tree 'mod alpha;
mod beta;
mod gamma;
mod delta;' "$SETS"
expect "DEV-063 a complete tree passes" 0 "complete (4 modules)"

tree 'mod alpha;
mod beta;
mod gamma;
mod delta;
mod fresh;' "$SETS"
expect "DEV-063 a module in no set fails and is named" 1 'the module `fresh`'
expect "DEV-063 the message names the file to edit" 1 "tools/loc-report/featuresets.toml"
expect "DEV-063 the message says what to add" 1 'add "fresh"'

tree 'mod alpha;
mod beta;
mod gamma;
pub mod delta;
pub(crate) mod fresh_pub;
pub(super) mod fresher;' "$SETS"
expect "DEV-063 pub(crate) mod is found" 1 'the module `fresh_pub`'
expect "DEV-063 pub(super) mod is found" 1 'the module `fresher`'

tree '#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod alpha;
mod beta;
mod gamma;
mod delta;
#[cfg(test)]
mod alpha_tests;
#[cfg(all(test, unix))]
mod unix_tests;
#[cfg(test)]
// the fixtures of a test
mod fixtures;' "$SETS"
expect "DEV-063 a module behind cfg(test) needs no set" 0 "complete (4 modules)"

tree 'mod alpha;
mod beta;
mod gamma;
mod delta;
#[cfg(windows)]
mod only_windows;
#[cfg(feature = "bench")]
mod bench;
#[cfg(any(test, target_os = "macos"))]
mod mac_or_test;
#[cfg(not(test))]
mod not_test;' "$SETS"
expect "DEV-063 other conditions leave a module in the app" 1 'the module `only_windows`'
expect "DEV-063 cfg(feature) is a module of the app" 1 'the module `bench`'
expect "DEV-063 cfg(any(test, ..)) is a module of the app" 1 'the module `mac_or_test`'
expect "DEV-063 cfg(not(test)) is a module of the app" 1 'the module `not_test`'

tree 'mod alpha;
// the doc of beta
mod beta;
mod gamma;
mod delta;
mod inline_mod { }
#[cfg(test)]
mod tests { mod nested; }' "$SETS"
expect "DEV-063 a module with a body and nested ones are not top-level declarations" 0 "complete (4 modules)"

tree 'mod alpha;
mod beta;
mod gamma;
mod delta;' '[[set]]
name = "A"
features = ["alpha", "beta", "gamma", "delta", "ghost"]'
expect "DEV-063 a name that is no module fails and is named" 1 '"ghost", which is no module'

tree 'mod alpha;
mod beta;
mod gamma;
mod delta;
#[cfg(test)]
mod shared_tests;' '[[set]]
name = "A"
features = ["alpha", "beta", "gamma", "delta", "shared_tests"]'
expect "DEV-063 a module only for tests is no feature" 1 '"shared_tests", which is no module'

tree 'mod alpha;' "$SETS"
expect "DEV-063 a name of a module that main.rs does not declare fails" 1 '"beta", which is no module'

tree 'mod alpha;
mod fresh;
mod fresher;' '[[set]]
name = "A"
features = ["alpha"]'
OUT=$(sh "$CHECK" "$TMP/t" 2>&1); N=$((N + 1))
if [ "$(printf '%s\n' "$OUT" | grep -c '^error:')" = 2 ]; then echo "ok $N - DEV-063 every missing module is reported at once"; else echo "not ok $N - not both modules: $OUT"; FAILED=1; fi

tree 'mod alpha;
mod beta;' '[[set]]
name = "A"
features = ["main", "alpha"]
[[set]]
name = "B"
features = ["beta", "alpha"]'
expect "DEV-063 main is a feature, a name in two sets fails" 1 '"alpha" twice'

# the toml comment with a quoted word is no feature
tree 'mod alpha;
mod not_a_name;' '[[set]]
name = "A"
features = [
    "alpha", # "not_a_name"
]'
expect "DEV-063 a quoted word in a comment is no feature" 1 'the module `not_a_name`'

rm -rf "$TMP/t"
mkdir -p "$TMP/t"
N=$((N + 1))
OUT=$(sh "$CHECK" "$TMP/t" 2>&1); CODE=$?
if [ "$CODE" = 2 ]; then echo "ok $N - DEV-063 a folder without the files exits 2"; else echo "not ok $N - exit $CODE: $OUT"; FAILED=1; fi

tree '// nothing' "$SETS"
expect "DEV-063 a main.rs without modules exits 2" 2 "no module found"

# this repository: complete, as DEV-044 wants
N=$((N + 1))
OUT=$(sh "$CHECK" "$REPO" 2>&1); CODE=$?
if [ "$CODE" = 0 ]; then echo "ok $N - DEV-063 this repository's feature sets are complete"; else echo "not ok $N - this repository: $OUT"; FAILED=1; fi

[ "$FAILED" = 0 ] && echo "all $N checks passed"
exit "$FAILED"
