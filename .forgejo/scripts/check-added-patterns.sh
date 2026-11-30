#!/bin/sh
# Fails when the commits BASE..HEAD add a line that matches an evasion pattern (spec DEV-060): a way
# to make a check pass or a warning vanish without fixing the cause. Only the lines the diff adds to
# `.rs` files are looked at (`git diff -U0`, a renamed file contributes only its really added lines,
# a deleted file nothing; the third-party code in `vendor/` is not looked at); old code is not judged. Every rule is lexical (git, sh, grep, sed, awk).
#   sh .forgejo/scripts/check-added-patterns.sh <base> <head>
#
# Rules (the ID is printed in the report):
#   let-underscore   `let _ = …` and `let _: T = …`  (a result thrown away; `let _x =` is fine)
#   ok-discard       a statement `….ok();` (not when assigned or returned: `let v = x.ok();`)
#   wildcard-arm     a match arm `_ => …`
#   ignore-test      `#[ignore`
#   cfg-test-branch  `cfg!(test)` and `cfg!(debug_assertions)`
#   allow-attr       `#[allow(`, `#![allow(`, `#[expect(`, `#![expect(`
#   coverage-off     `#[coverage(off)]`
#   subprocess       `Command::new(` (BUILD-043: use `program::command`; `src/program.rs` is exempt)
# Lines that are only a comment are not checked, and the text after a ` //` is not either. Strings
# are not parsed: a rare false hit is answered with an escape hatch. In test-only files (under a
# `tests/` folder, `tests.rs`, `*_tests.rs`, `testdata.rs`, `test_dir.rs`) `let-underscore`,
# `ok-discard`, `wildcard-arm` and `subprocess` are not checked (tests/no_console_window.rs allows
# `Command::new` there too); the other rules apply everywhere.
#
# Escape hatches, both need a reason:
#   - a comment `// pattern-ok: <reason>` on the line or on the line directly above it
#   - a line `pattern-ok: <rule-id> <path> <reason>` in a commit message of BASE..HEAD: the rule
#     is allowed in that whole file
# Exit 0: nothing found. 1: findings. 2: usage error.
set -u
BASE="${1:-}"
HEAD_REV="${2:-}"
[ -n "$HEAD_REV" ] || { echo "usage: check-added-patterns.sh <base> <head>" >&2; exit 2; }
git rev-parse -q --verify "$BASE^{commit}" >/dev/null || { echo "error: $BASE is not a commit here" >&2; exit 2; }
git rev-parse -q --verify "$HEAD_REV^{commit}" >/dev/null || { echo "error: $HEAD_REV is not a commit here" >&2; exit 2; }

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
TAB=$(printf '\t')
git log --format=%B "$BASE..$HEAD_REV" > "$TMP/messages"

# raw findings: path <TAB> line <TAB> rule <TAB> text
git -c core.quotepath=off diff -U0 -M --diff-filter=AMR "$BASE" "$HEAD_REV" -- '*.rs' ':(exclude)vendor' | awk '
function is_test(p,   n) {
  n = p; sub(/^.*\//, "", n)
  return (p ~ /(^|\/)tests\//) || n == "tests.rs" || n ~ /_tests\.rs$/ || n == "testdata.rs" || n == "test_dir.rs"
}
function hit(rule) { printf "%s\t%d\t%s\t%s\n", path, cur, rule, line }
/^\+\+\+ / { path = substr($0, 7); sub(/\t.*$/, "", path); skip = ($0 ~ /^\+\+\+ \/dev\/null/); tst = is_test(path); next }
/^@@ / { s = $0; sub(/^@@ -[0-9,]+ \+/, "", s); sub(/[ ,].*$/, "", s); ln = s + 0; next }
/^\+/ && !skip {
  cur = ln; ln++
  line = substr($0, 2)
  sub(/^[ \t]+/, "", line); sub(/[ \t]+$/, "", line)
  if (line ~ /^\/\//) next
  code = line; sub(/[ \t]\/\/.*$/, "", code)
  if (!tst && code ~ /(^|[^A-Za-z0-9_])let[ \t]+_[ \t]*(:[^=]*)?=([^=]|$)/) hit("let-underscore")
  if (!tst && code ~ /[.]ok[(][)];/ && code !~ /^(let|return|break)[ \t]/ && code !~ /[^=!<>]=[^=>]/) hit("ok-discard")
  if (!tst && code ~ /(^|[^A-Za-z0-9_])_[ \t]*=>/) hit("wildcard-arm")
  if (code ~ /#[[]ignore/) hit("ignore-test")
  if (code ~ /cfg!\((test|debug_assertions)\)/) hit("cfg-test-branch")
  if (code ~ /#!?[[](allow|expect)[(]/) hit("allow-attr")
  if (code ~ /#[[]coverage[(]off[)][]]/) hit("coverage-off")
  if (!tst && path != "src/program.rs" && code ~ /Command::new[(]/) hit("subprocess")
}' | sort -t "$TAB" -k1,1 -k2,2n > "$TMP/raw"

: > "$TMP/found"
if [ -s "$TMP/raw" ]; then
  cut -f1 "$TMP/raw" | sort -u > "$TMP/paths"
  while IFS= read -r f; do
    git show "$HEAD_REV:$f" > "$TMP/cur" 2>/dev/null || continue
    awk -F '\t' -v P="$f" -v RAW="$TMP/raw" -v MSG="$TMP/messages" '
      { L[NR] = $0 }
      END {
        while ((getline m < MSG) > 0) {
          n = split(m, w, /[ \t]+/)
          if (w[1] == "pattern-ok:" && n >= 4 && w[3] == P) allow[w[2]] = 1
        }
        while ((getline r < RAW) > 0) {
          split(r, c, "\t")
          if (c[1] != P || (c[3] in allow)) continue
          n = c[2] + 0
          if (L[n] ~ /\/\/[ \t]*pattern-ok:[ \t]*[^ \t]/) continue
          if (n > 1 && L[n - 1] ~ /^[ \t]*\/\/[ \t]*pattern-ok:[ \t]*[^ \t]/) continue
          print c[1] ":" c[2] ": [" c[3] "] " c[4]
        }
      }' "$TMP/cur" >> "$TMP/found"
  done < "$TMP/paths"
fi

if [ ! -s "$TMP/found" ]; then
  echo "Added-pattern check passed (no added line of a .rs file matches an evasion pattern)."
  exit 0
fi
cat "$TMP/found"
echo "--"
sed -n 's/^[^:]*:[0-9]*: \[\([a-z-]*\)\].*/\1/p' "$TMP/found" | sort | uniq -c | awk '{ print $2 ": " $1 }'
cat >&2 <<'HINT'
error: the commits add lines that match an evasion pattern (spec DEV-060). Fix the cause, or justify the line:
  - a comment on the line or directly above it:   // pattern-ok: <why this is right here>
  - or a line in a commit message of the change:   pattern-ok: <rule-id> <path> <why>   (allows the rule in that whole file)
HINT
exit 1
