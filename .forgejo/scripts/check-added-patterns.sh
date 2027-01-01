#!/bin/sh
# Fails when the commits BASE..HEAD add a line that matches an evasion pattern (spec DEV-060): a way
# to make a check pass or a warning vanish without fixing the cause. Only the lines the diff adds to
# `.rs` files are looked at (`git diff -U0`, a renamed file contributes only its really added lines,
# a deleted file nothing; the third-party code in `vendor/` is not looked at); old code is not
# judged. Every rule is lexical (git, sh, grep, sed, awk).
#   sh .forgejo/scripts/check-added-patterns.sh <base> <head>
#
# Failing rules (exit 1):
#   ok-discard       a statement `....ok();` (not when assigned or returned: `let v = x.ok();`)
#   cfg-test-branch  `cfg!(test)` and `cfg!(debug_assertions)`
#   allow-attr       `#[allow(`, `#![allow(`, `#[expect(`, `#![expect(`
#   coverage-off     `#[coverage(off)]`
#   ignore-test      a bare `#[ignore]` (`#[ignore = "reason"]` with a reason is fine)
# Report-only rules (listed "for review, not failing", never change the exit code):
#   let-underscore   `let _ = ...` and `let _: T = ...`  (`let _x =` is not a hit)
#   wildcard-arm     a match arm `_ => ...`
# Lines that are only a comment are not checked, and the text after a ` //` is not either. Strings
# are not parsed: a rare false hit is answered with an escape hatch. Test code is not checked for
# `ok-discard` and the report-only rules: test-only files (under a `tests/` folder, `tests.rs`,
# `*_tests.rs`, `testdata.rs`, `test_dir.rs`), files with `#![cfg(test)]`, and items behind
# `#[cfg(test)]` (`mod tests { ... }`; found as `production_lines` of tests/no_console_window.rs
# does: an item ends at the first line that closes it at the indent of its first line). The other
# rules apply everywhere. (`Command::new` is BUILD-043's, checked by tests/no_console_window.rs.)
#
# Escape hatches (for both levels), both need a reason:
#   - a comment `// pattern-ok: <reason>` on the line or on the line directly above it
#   - a line `pattern-ok: <rule-id> <path> <reason>` in a commit message of BASE..HEAD: the rule
#     is allowed in that whole file
# Exit 0: nothing failing. 1: failing findings. 2: usage error, or git failed.
set -u
# A git call that fails must not read as "nothing to check".
stop() { echo "error: git $1 failed, nothing was checked" >&2; exit 2; }
BASE="${1:-}"
HEAD_REV="${2:-}"
[ -n "$HEAD_REV" ] || { echo "usage: check-added-patterns.sh <base> <head>" >&2; exit 2; }
git rev-parse -q --verify "$BASE^{commit}" >/dev/null || { echo "error: $BASE is not a commit here" >&2; exit 2; }
git rev-parse -q --verify "$HEAD_REV^{commit}" >/dev/null || { echo "error: $HEAD_REV is not a commit here" >&2; exit 2; }

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
TAB=$(printf '\t')
git log --format=%B "$BASE..$HEAD_REV" > "$TMP/messages" || stop log

# raw findings: path <TAB> line <TAB> rule <TAB> text
git -c core.quotepath=off diff -U0 -M --src-prefix=a/ --dst-prefix=b/ --diff-filter=AMR "$BASE" "$HEAD_REV" -- '*.rs' ':(exclude)vendor' > "$TMP/diff" || stop diff
awk '
function is_test(p,   n) {
  n = p; sub(/^.*\//, "", n)
  return (p ~ /(^|\/)tests\//) || n == "tests.rs" || n ~ /_tests\.rs$/ || n == "testdata.rs" || n == "test_dir.rs"
}
function hit(rule) { printf "%s\t%d\t%s\t%s\n", path, cur, rule, line }
/^diff --git / { header = 1; next }
header && /^\+\+\+ / { path = substr($0, 7); sub(/\t.*$/, "", path); skip = ($0 ~ /^\+\+\+ \/dev\/null/); tst = is_test(path); next }
/^@@ / { header = 0; s = $0; sub(/^@@ -[0-9,]+ \+/, "", s); sub(/[ ,].*$/, "", s); ln = s + 0; next }
/^\+/ && !skip {
  cur = ln; ln++
  line = substr($0, 2)
  sub(/^[ \t]+/, "", line); sub(/[ \t]+$/, "", line)
  if (line ~ /^\/\//) next
  code = line; sub(/[ \t]\/\/.*$/, "", code)
  if (!tst && code ~ /(^|[^A-Za-z0-9_])let[ \t]+_[ \t]*(:[^=]*)?=([^=]|$)/) hit("let-underscore")
  if (!tst && code ~ /[.]ok[(][)];/ && code !~ /^(let|return|break)[ \t]/ && code !~ /[^=!<>]=[^=>]/) hit("ok-discard")
  if (!tst && code ~ /(^|[^A-Za-z0-9_])_[ \t]*=>/) hit("wildcard-arm")
  if (code ~ /#[[]ignore[ \t]*[]]/ || code ~ /#[[]ignore[ \t]*=[ \t]*""/) hit("ignore-test")
  if (code ~ /cfg!\((test|debug_assertions)\)/) hit("cfg-test-branch")
  if (code ~ /#!?[[](allow|expect)[(]/) hit("allow-attr")
  if (code ~ /#[[]coverage[(]off[)][]]/) hit("coverage-off")
}' "$TMP/diff" | sort -t "$TAB" -k1,1 -k2,2n > "$TMP/raw"

: > "$TMP/found"
if [ -s "$TMP/raw" ]; then
  cut -f1 "$TMP/raw" | sort -u > "$TMP/paths"
  while IFS= read -r f; do
    git show "$HEAD_REV:$f" > "$TMP/cur" || stop show
    awk -F '\t' -v P="$f" -v RAW="$TMP/raw" -v MSG="$TMP/messages" '
      function ind(x) { match(x, /^[ \t]*/); return RLENGTH }
      function opens(x,   t) { t = x; return gsub(/[[({]/, "", t) - gsub(/[])}]/, "", x) }
      function closer(x) { sub(/^[ \t]+/, "", x); return x ~ /^[])}]/ }
      { L[NR] = $0 }
      END {
        # test code: whole file with #![cfg(test)], else the items behind #[cfg(test)]
        for (i = 1; i <= NR; i++) if (L[i] ~ /^[ \t]*#!\[cfg\(test\)\][ \t]*$/) for (k = 1; k <= NR; k++) T[k] = 1
        for (i = 1; i <= NR; i++) {
          t = L[i]; sub(/^[ \t]+/, "", t)
          if (t ~ /^#\[cfg\(test\)\]/ || t ~ /^#\[cfg\(all\(test/) {
            f = i + 1
            while (f <= NR && L[f] ~ /^[ \t]*#\[/) f++
            if (f > NR) { for (k = i; k <= NR; k++) T[k] = 1; break }
            if (opens(L[f]) == 0) e = f
            else {
              n = ind(L[f]); e = NR
              for (k = f + 1; k <= NR; k++) if (ind(L[k]) == n && closer(L[k])) { e = k; break }
            }
            for (k = i; k <= e; k++) T[k] = 1
            i = e
          }
        }
        while ((getline m < MSG) > 0) {
          n = split(m, w, /[ \t]+/)
          if (w[1] == "pattern-ok:" && n >= 4 && w[3] == P) allow[w[2]] = 1
        }
        while ((getline r < RAW) > 0) {
          split(r, c, "\t")
          if (c[1] != P || (c[3] in allow)) continue
          n = c[2] + 0
          if (c[3] == "ok-discard" && (n in T)) continue
          if ((c[3] == "let-underscore" || c[3] == "wildcard-arm") && (n in T)) continue
          if (L[n] ~ /\/\/[ \t]*pattern-ok:[ \t]*[^ \t]/) continue
          if (n > 1 && L[n - 1] ~ /^[ \t]*\/\/[ \t]*pattern-ok:[ \t]*[^ \t]/) continue
          lvl = (c[3] == "let-underscore" || c[3] == "wildcard-arm") ? "R" : "F"
          print lvl "\t" c[1] ":" c[2] ": [" c[3] "] " c[4]
        }
      }' "$TMP/cur" >> "$TMP/found"
  done < "$TMP/paths"
fi

sed -n "s/^F$TAB//p" "$TMP/found" > "$TMP/fail"
sed -n "s/^R$TAB//p" "$TMP/found" > "$TMP/review"
count() { sed -n 's/^[^:]*:[0-9]*: \[\([a-z-]*\)\].*/\1/p' "$1" | sort | uniq -c | awk '{ print "  " $2 ": " $1 }'; }
if [ -s "$TMP/review" ]; then
  echo "For review, not failing:"
  cat "$TMP/review"
  count "$TMP/review"
fi
if [ ! -s "$TMP/fail" ]; then
  echo "Added-pattern check passed (no added line of a .rs file matches a failing evasion pattern)."
  exit 0
fi
cat "$TMP/fail"
echo "--"
count "$TMP/fail"
cat >&2 <<'HINT'
error: the commits add lines that match an evasion pattern (spec DEV-060). Fix the cause, or justify the line:
  - a comment on the line or directly above it:   // pattern-ok: <why this is right here>
  - or a line in a commit message of the change:   pattern-ok: <rule-id> <path> <why>   (allows the rule in that whole file)
HINT
exit 1
