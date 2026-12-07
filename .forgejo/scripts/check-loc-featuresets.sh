#!/bin/sh
# Fails when a top-level module of the app is in no feature set of the lines-of-code report, or a
# feature set names a module that does not exist (spec DEV-063, #997). The same rule as the test
# `dev_044_the_report_of_this_repository_is_complete` (examples/loc_report.rs, DEV-044), without
# compiling: it reads `src/main.rs` and `tools/loc-report/featuresets.toml` with awk and takes a
# second. It names the module and the file to edit, so the lane that adds a module finds out at
# its own check, not in the late batch check.
#   sh .forgejo/scripts/check-loc-featuresets.sh [<repository root>]     (default: the current folder)
#
# A module counts when `src/main.rs` declares it at the top level as `mod name;` (also `pub mod`,
# `pub(crate) mod`) and the attributes right above it (comment lines between them are skipped) do
# not make it test code: `#[cfg(test)]` and `#[cfg(all(test, ...))]`, as DEV-044 reads them. Other
# conditions (`cfg(windows)`, `cfg(feature = "bench")`, `cfg(any(test, ...))`) leave it a module of
# the app. A feature of a set is such a module, or `main` (the file `src/main.rs` itself); any other
# name (a module only for tests, a module that is not there) is an error, and so is a name listed
# twice, as in DEV-044.
# Exit 0: complete. 1: a module without a set, or a wrong name in a set. 2: usage error.
set -u
ROOT="${1:-.}"
MAIN="$ROOT/src/main.rs"
TOML="$ROOT/tools/loc-report/featuresets.toml"
[ -f "$MAIN" ] || { echo "error: $MAIN not found" >&2; exit 2; }
[ -f "$TOML" ] || { echo "error: $TOML not found" >&2; exit 2; }

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

# the production modules of main.rs, one name per line
awk '
  /^[ \t]*#\[/ { attrs = attrs $0 "\n"; next }
  /^[ \t]*\/\// { next }
  {
    line = $0
    if (match(line, /^(pub(\([a-z]+\))?[ \t]+)?mod[ \t]+[A-Za-z0-9_]+[ \t]*;/)) {
      name = line
      sub(/^(pub(\([a-z]+\))?[ \t]+)?mod[ \t]+/, "", name); sub(/[ \t]*;.*$/, "", name)
      if (attrs !~ /#\[cfg\((test|all\(test)[,)]/) print name > PROD
    }
    attrs = ""
  }
' PROD="$TMP/prod" "$MAIN"
: >> "$TMP/prod"

# the names in the `features = [ ... ]` lists of the config, one per line
awk '
  /^[ \t]*features[ \t]*=/ { on = 1 }
  on {
    s = $0
    sub(/#.*$/, "", s)
    while (match(s, /"[^"]*"/)) { print substr(s, RSTART + 1, RLENGTH - 2); s = substr(s, RSTART + RLENGTH) }
    if ($0 ~ /\]/) on = 0
  }
' "$TOML" > "$TMP/listed"

if [ ! -s "$TMP/prod" ]; then
  echo "error: no module found in $MAIN (is it the app's main.rs?)" >&2
  exit 2
fi

sort -u "$TMP/prod" > "$TMP/prod.s"; sort -u "$TMP/listed" > "$TMP/listed.s"
{ cat "$TMP/prod.s"; echo main; } | sort -u > "$TMP/valid.s"
comm -23 "$TMP/prod.s" "$TMP/listed.s" > "$TMP/missing"
comm -13 "$TMP/valid.s" "$TMP/listed.s" > "$TMP/unknown"
sort "$TMP/listed" | uniq -d > "$TMP/twice"

if [ ! -s "$TMP/missing" ] && [ ! -s "$TMP/unknown" ] && [ ! -s "$TMP/twice" ]; then
  echo "Feature sets of the lines-of-code report are complete ($(wc -l < "$TMP/prod.s" | tr -d ' ') modules)."
  exit 0
fi
while IFS= read -r m; do
  echo "error: the module \`$m\` (src/main.rs) is in no feature set of the lines-of-code report: add \"$m\" to the \`features\` of a [[set]] in tools/loc-report/featuresets.toml (DEV-044)"
done < "$TMP/missing"
while IFS= read -r m; do
  echo "error: tools/loc-report/featuresets.toml names \"$m\", which is no module of src/main.rs (or only a module for tests): remove or rename it (DEV-044)"
done < "$TMP/unknown"
while IFS= read -r m; do
  echo "error: tools/loc-report/featuresets.toml names \"$m\" twice: a feature belongs to exactly one set (DEV-044)"
done < "$TMP/twice"
exit 1
