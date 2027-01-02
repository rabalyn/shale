#!/bin/sh
# Tests .forgejo/scripts/check-added-patterns.sh on a throwaway git repository (spec DEV-060).
#   sh .forgejo/scripts/test-check-added-patterns.sh
set -u
HERE="$(cd "$(dirname "$0")" && pwd)"
CHECK="$HERE/check-added-patterns.sh"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP" "$STUB"' EXIT
FAILED=0
N=0
# a stand-in git, first in PATH: it fails only for the calls that match BREAK_GIT, a shell pattern over " <args> "
REAL_GIT=$(command -v git)
STUB=$(mktemp -d)
printf '#!/bin/sh\ncase " $* " in ${BREAK_GIT:-}) echo "fatal: broken for the test" >&2; exit 128 ;; esac\nexec "%s" "$@"\n' "$REAL_GIT" > "$STUB/git"
chmod +x "$STUB/git"
# broken <name> <pattern> <call named in the message> <base> <head>: the check stops with exit 2
broken() {
  N=$((N + 1))
  OUT=$(PATH="$STUB:$PATH" BREAK_GIT="$2" sh "$CHECK" "$4" "$5" 2>&1)
  CODE=$?
  if [ "$CODE" = 2 ] && printf '%s' "$OUT" | grep -Fq -- "git $3 failed" && printf '%s' "$OUT" | grep -Fq "broken for the test"; then
    echo "ok $N - $1"
  else
    echo "not ok $N - $1 (exit $CODE): $OUT"
    FAILED=1
  fi
}

cd "$TMP" || exit 1
git init -q -b main .
git config user.email t@example.com
git config user.name test
git config commit.gpgsign false
mkdir -p src tests vendor

printf 'fn base() {}\n' > src/a.rs
printf 'fn old() {}\n' > src/old.rs
printf 'fn gone() { let _ = 1; }\n' > src/gone.rs
printf 'fn lib() {}\nfn more() {}\n' > src/moved.rs
git add -A
git commit -q -m base
BASE=$(git rev-parse HEAD)

# case <name> <pass|fail> <needle> <commit message>: the files are written by the caller after `fresh`
fresh() { git reset -q --hard "$BASE"; }
finish() {
  git add -A
  git commit -q --allow-empty -m "$1"
  OUT=$(sh "$CHECK" "$BASE" HEAD 2>&1)
  CODE=$?
}
expect() { # <name> <exit code> <needle>
  N=$((N + 1))
  if [ "$CODE" = "$2" ] && printf '%s' "$OUT" | grep -Fq -- "$3"; then
    echo "ok $N - $1"
  else
    echo "not ok $N - $1 (exit $CODE, wanted $2 with '$3'): $OUT"
    FAILED=1
  fi
}
# on <path> <content> <rule>: a line added to a file is reported (or not, with rule "-")
line() { # <name> <rule or -> <path> <line of code> [message]
  fresh
  mkdir -p "$(dirname "$3")"
  printf 'fn x() {}\n%s\n' "$4" > "$3"
  finish "${5:-add}"
  case "$2" in
    -) expect "$1" 0 "passed"; case $OUT in *"[let-underscore]"* | *"[wildcard-arm]"*) echo "not ok - $1 reported"; FAILED=1 ;; esac ;;
    let-underscore | wildcard-arm) expect "$1" 0 "For review, not failing:"; N=$((N - 0)); expect "$1 (and is listed)" 0 "$3:2: [$2]" ;;
    *) expect "$1" 1 "$3:2: [$2]" ;;
  esac
}

# every rule hits
line "DEV-060 let-underscore hits" let-underscore src/a.rs '    let _ = foo();'
line "DEV-060 let-underscore with a type hits" let-underscore src/a.rs '    let _: Vec<u8> = foo();'
line "DEV-060 ok-discard hits" ok-discard src/a.rs '    foo().ok();'
line "DEV-060 wildcard-arm hits" wildcard-arm src/a.rs '        _ => {}'
line "DEV-060 wildcard-arm after a pattern hits" wildcard-arm src/a.rs '    match x { 1 => 2, _ => 3 }'
line "DEV-060 a bare ignore-test hits" ignore-test src/a.rs '#[ignore]'
line "DEV-060 ignore with an empty reason hits" ignore-test src/a.rs '#[ignore = ""]'
line "DEV-060 ignore with a reason is fine" - src/a.rs '#[ignore = "needs podman"]'
line "DEV-060 cfg!(test) hits" cfg-test-branch src/a.rs '    if cfg!(test) { f() }'
line "DEV-060 cfg!(debug_assertions) hits" cfg-test-branch src/a.rs '    if cfg!(debug_assertions) { f() }'
line "DEV-060 allow hits" allow-attr src/a.rs '#[allow(dead_code)]'
line "DEV-060 inner allow hits" allow-attr src/a.rs '#![allow(unused)]'
line "DEV-060 expect hits" allow-attr src/a.rs '#[expect(clippy::all)]'
line "DEV-060 coverage(off) hits" coverage-off src/a.rs '#[coverage(off)]'
line "DEV-060 Command::new is not a rule here (BUILD-043)" - src/a.rs '    let c = Command::new("git");'

# near misses do not hit
line "DEV-060 let _x is fine" - src/a.rs '    let _x = foo();'
line "DEV-060 let _ == is not an assignment" - src/a.rs '    if let Some(_) = foo() {}'
line "DEV-060 _x => is fine" - src/a.rs '        _x => {}'
line "DEV-060 a name ending in an underscore is fine" - src/a.rs '        x_ => {}'
line "DEV-060 .ok()? is fine" - src/a.rs '    let v = foo().ok()?;'
line "DEV-060 .ok() as a value is fine" - src/a.rs '    let v = foo().ok();'
line "DEV-060 a // comment line is not checked" - src/a.rs '    // let _ = foo(); #[allow(x)]'
line "DEV-060 a /// doc line is not checked" - src/a.rs '/// `_ => 1` and #[ignore]'
line "DEV-060 a //! line is not checked" - src/a.rs '//! cfg!(test)'
line "DEV-060 a trailing comment is not checked" - src/a.rs '    foo(); // let _ = bar();'
line "DEV-060 #[cfg(test)] is fine" - src/a.rs '#[cfg(test)]'
line "DEV-060 program::command is fine" - src/a.rs '    program::command("git");'
line "DEV-060 vendor/ is not looked at" - vendor/x/src/a.rs '#[allow(dead_code)]'

# test files: three rules are off, the others stay on
line "DEV-060 let _ in tests/ is fine" - tests/t.rs '    let _ = foo();'
line "DEV-060 _ => in x_tests.rs is fine" - src/x_tests.rs '        _ => {}'
line "DEV-060 let _ in test_dir.rs is fine" - src/test_dir.rs '    let _ = foo();'
line "DEV-060 ok-discard in tests.rs is fine" - src/tests.rs '    foo().ok();'
line "DEV-060 #[ignore] in tests/ still hits" ignore-test tests/t.rs '#[ignore]'
line "DEV-060 #[allow] in x_tests.rs still hits" allow-attr src/x_tests.rs '#[allow(dead_code)]'
line "DEV-060 cfg!(test) in tests.rs still hits" cfg-test-branch src/tests.rs 'let b = cfg!(test);'

# escape hatches
fresh
printf 'fn x() {}\n    foo().ok(); // pattern-ok: the error is logged by the callee\n' > src/a.rs
finish add
expect "DEV-060 same-line pattern-ok passes" 0 "passed"

fresh
printf 'fn x() {}\n    // pattern-ok: the error is logged by the callee\n    foo().ok();\n' > src/a.rs
finish add
expect "DEV-060 pattern-ok on the line above passes" 0 "passed"

fresh
printf 'fn x() {}\n    // pattern-ok: the error is logged\n\n    foo().ok();\n' > src/a.rs
finish add
expect "DEV-060 pattern-ok two lines above does not count" 1 "src/a.rs:4: [ok-discard]"

fresh
printf 'fn x() {}\n    foo().ok(); // pattern-ok:\n' > src/a.rs
finish add
expect "DEV-060 same-line pattern-ok without a reason does not count" 1 "[ok-discard]"

fresh
printf 'fn x() {}\n    // pattern-ok:   \n    foo().ok();\n' > src/a.rs
finish add
expect "DEV-060 pattern-ok above without a reason does not count" 1 "[ok-discard]"

# the comment above may be old (not in the diff)
fresh
printf '    // pattern-ok: kept on purpose\n    foo();\n' > src/a.rs
git add -A; git commit -q -m "comment"
OLD=$(git rev-parse HEAD)
printf '    // pattern-ok: kept on purpose\n    foo().ok();\n' > src/a.rs
git add -A; git commit -q -m "edit"
OUT=$(sh "$CHECK" "$OLD" HEAD 2>&1); CODE=$?
expect "DEV-060 an unchanged pattern-ok line above counts" 0 "passed"

fresh
printf 'fn x() {}\n    foo().ok();\n' > src/a.rs
finish "add

pattern-ok: ok-discard src/a.rs the result is checked elsewhere"
expect "DEV-060 commit message pattern-ok passes" 0 "passed"

fresh
printf 'fn x() {}\n    foo().ok();\n' > src/a.rs
finish "add

pattern-ok: ok-discard src/a.rs"
expect "DEV-060 commit message pattern-ok without a reason does not count" 1 "[ok-discard]"

fresh
printf 'fn x() {}\n    foo().ok();\n' > src/a.rs
finish "add

pattern-ok: let-underscore src/a.rs wrong rule"
expect "DEV-060 commit message pattern-ok for another rule does not count" 1 "[ok-discard]"

fresh
printf 'fn x() {}\n    foo().ok();\n' > src/a.rs
finish "add

pattern-ok: ok-discard src/b.rs wrong file"
expect "DEV-060 commit message pattern-ok for another file does not count" 1 "[ok-discard]"

fresh
printf 'fn x() {}\n    foo().ok();\n#[ignore]\n' > src/a.rs
finish "add

pattern-ok: ok-discard src/a.rs only this rule"
expect "DEV-060 a commit message hatch allows one rule only" 1 "[ignore-test]"

# the hatches silence the report-only level too
fresh
printf 'fn x() {}\n    let _ = foo(); // pattern-ok: logged\n' > src/a.rs
finish add
expect "DEV-060 a hatch silences a report-only finding" 0 "passed"
fresh
printf 'fn x() {}\n    let _ = foo();\n' > src/a.rs
finish "add

pattern-ok: let-underscore src/a.rs logged"
N=$((N + 1))
case $OUT in *"[let-underscore]"*) echo "not ok $N - a commit hatch silences a report-only finding"; FAILED=1 ;; *) echo "ok $N - DEV-060 a commit hatch silences a report-only finding" ;; esac

# summary, levels and test code in files
fresh
printf 'fn x() {}\n    let _ = a();\n    let _ = b();\n#[ignore]\n    foo().ok();\n#[ignore]\n' > src/a.rs
finish add
expect "DEV-060 a summary counts the failing rule" 1 "ignore-test: 2"
expect "DEV-060 a failure says how to justify" 1 "pattern-ok: <rule-id> <path>"
expect "DEV-060 report-only findings are counted under their heading" 1 "For review, not failing:"
expect "DEV-060 report-only count per rule" 1 "let-underscore: 2"

fresh
cat > src/m.rs <<'RS'
fn prod() {}
#[cfg(test)]
mod tests {
    fn helper() {
        match x {
            1 => { let _ = f(); }
            _ => {}
        }
        foo().ok();
    }
    #[allow(dead_code)]
    fn two() {}
}
fn after() {
    let _ = g();
}
RS
finish "mod tests"
expect "DEV-060 test code in a cfg(test) mod: report-only rules skipped, code after it checked" 1 "src/m.rs:15: [let-underscore]"
N=$((N + 1))
case $OUT in *"src/m.rs:7:"* | *"src/m.rs:8:"* | *"src/m.rs:10:"*) echo "not ok $N - test mod hit reported: $OUT"; FAILED=1 ;; *) echo "ok $N - DEV-060 nested braces in a test mod stay inside it" ;; esac
expect "DEV-060 allow-attr still hits inside a test mod" 1 "src/m.rs:11: [allow-attr]"

fresh
printf '#![cfg(test)]\nfn t() { let _ = f(); foo().ok(); }\n#[ignore]\n' > src/ct.rs
finish "cfg test file"
expect "DEV-060 a #![cfg(test)] file skips ok-discard and report-only" 1 "src/ct.rs:3: [ignore-test]"
N=$((N + 1))
case $OUT in *"src/ct.rs:2:"*) echo "not ok $N - cfg(test) file hit: $OUT"; FAILED=1 ;; *) echo "ok $N - DEV-060 a #![cfg(test)] file has no line 2 finding" ;; esac

fresh
printf '#[cfg(test)]\nfn helper() { foo().ok(); }\nfn p() { foo().ok(); }\n' > src/h.rs
finish "one line item"
expect "DEV-060 a one-line cfg(test) item ends there" 1 "src/h.rs:3: [ok-discard]"

# old lines, deleted and renamed files, other files
fresh
printf 'fn old() {}\nfn new() {}\n' > src/old.rs
finish add
expect "DEV-060 a diff without a pattern passes" 0 "passed"

fresh
git rm -q src/gone.rs
finish drop
expect "DEV-060 a deleted file is ignored" 0 "passed"

fresh
git mv src/moved.rs src/renamed.rs
finish rename
expect "DEV-060 a renamed file with the same text passes" 0 "passed"

fresh
git mv src/moved.rs src/renamed.rs
printf 'fn lib() {}\nfn more() {}\n    let _ = z();\n' > src/renamed.rs
finish "rename and edit"
expect "DEV-060 a renamed file reports only its added line" 0 "src/renamed.rs:3: [let-underscore]"

fresh
printf 'let _ = 1; #[allow(x)]\n' > notes.md
printf 'let _ = 1;\n' > script.sh
finish "docs"
expect "DEV-060 a diff with no .rs change passes" 0 "passed"

fresh
finish "empty"
expect "DEV-060 an empty range passes" 0 "passed"

# the report names the line number of each finding, in order
fresh
printf 'fn a() {}\nfn b() {}\n    foo().ok();\n    foo().ok();\n' > src/a.rs
printf 'fn a() {}\n#[ignore]\n' > src/b.rs
finish add
expect "DEV-060 the report is sorted by path and line (a.rs:3 first)" 1 "src/a.rs:3: [ok-discard] foo().ok();"
FIRST=$(printf '%s\n' "$OUT" | sed -n 1p)
N=$((N + 1))
if [ "$FIRST" = "src/a.rs:3: [ok-discard] foo().ok();" ]; then echo "ok $N - DEV-060 the first finding is the first line of the first file"; else echo "not ok $N - order: $FIRST"; FAILED=1; fi

# an added line that starts with `++ ` is not a file header
# the break: take `header &&` off the `+++ ` rule of the script
fresh
printf 'fn x() {}\nconst D: &str = r"\n++ b/none.rs\n";\n    foo().ok();\n' > src/a.rs
finish "a diff in a string"
expect "DEV-060 an added line starting with ++ does not rename the file" 1 "src/a.rs:5: [ok-discard]"

# a git call that fails stops the check (the same range is a finding with nothing broken)
fresh
printf 'fn x() {}\n    foo().ok();\n' > src/a.rs
finish add
N=$((N + 1))
PATH="$STUB:$PATH" BREAK_GIT="" sh "$CHECK" "$BASE" HEAD >/dev/null 2>&1; CODE=$?
if [ "$CODE" = 1 ]; then echo "ok $N - DEV-060 the stand-in git passes through"; else echo "not ok $N - stand-in git exit $CODE"; FAILED=1; fi
# the break: take `|| stop log` off
broken "DEV-060 a failing git log stops the check" '* log *' log "$BASE" HEAD
# the break: pipe `git diff` into awk again
broken "DEV-060 a failing git diff stops the check" '* diff -U0 *' diff "$BASE" HEAD
# the break: take `|| stop show` off (or put `|| continue` back)
broken "DEV-060 a failing git show stops the check" '* show *' show "$BASE" HEAD

# a git config that changes the path prefixes does not hide files
# the break: take `--src-prefix=a/ --dst-prefix=b/` off the `git diff` call of the script
fresh
printf 'fn x() {}\n    foo().ok();\n' > src/a.rs
finish add
git config diff.noprefix true
OUT=$(sh "$CHECK" "$BASE" HEAD 2>&1); CODE=$?
git config --unset diff.noprefix
expect "DEV-060 diff.noprefix in the git config hides nothing" 1 "src/a.rs:2: [ok-discard]"

# usage errors
N=$((N + 1))
sh "$CHECK" 1234567890123456789012345678901234567890 HEAD >/dev/null 2>&1; CODE=$?
if [ "$CODE" = 2 ]; then echo "ok $N - DEV-060 an unknown base exits 2"; else echo "not ok $N - unknown base exit $CODE"; FAILED=1; fi
N=$((N + 1))
sh "$CHECK" HEAD 1234567890123456789012345678901234567890 >/dev/null 2>&1; CODE=$?
if [ "$CODE" = 2 ]; then echo "ok $N - DEV-060 an unknown head exits 2"; else echo "not ok $N - unknown head exit $CODE"; FAILED=1; fi
N=$((N + 1))
sh "$CHECK" HEAD >/dev/null 2>&1; CODE=$?
if [ "$CODE" = 2 ]; then echo "ok $N - DEV-060 a missing head exits 2"; else echo "not ok $N - usage exit $CODE"; FAILED=1; fi

[ "$FAILED" = 0 ] && echo "all $N checks passed"
exit "$FAILED"
