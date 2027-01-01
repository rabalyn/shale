#!/bin/bash
# Tests scripts/release-test-parts.sh and the two release steps of scripts/land.sh that use it (spec FORGE-011, FORGE-034; #1908,
# #1911): a stand-in `shale` test program, a stand-in cargo that starts the runner variable as cargo does, a stand-in rustc and a
# throwaway remote. Nothing is built.
#   bash scripts/test-release-test-parts.sh
set -u
SRC="$(cd "$(dirname "$0")/.." && pwd)"
LAND="$SRC/scripts/land.sh"
RUNNER="$SRC/scripts/release-test-parts.sh"
# nothing of the person's or of an outer release run may reach the test (DEV-025)
unset SHALE_RELEASE_TEST_PARTS SHALE_RELEASE_TEST_ARG_LIMIT SHALE_PARTS_REPORT SHALE_PARTS_RUNNER SHALE_PARTS_RUNNER_VAR SHALE_PARTS_ROOT
unset CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER CARGO_PKG_NAME LAND_CHECK_CMD SHALE_ENV_TESTS_ALL
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
FAILED=0
N=0
check() {
  N=$((N + 1))
  if eval "$2"; then echo "ok $N - $1"; else echo "not ok $N - $1"; FAILED=1; fi
}

# ---- the stand-ins ----
# The stand-in test program: `$S/list` holds its test names. `--list` prints them; with `--exact` it writes down what it was
# started with and prints a libtest result. `$S/fail` and `$S/ignored`: names that fail or are ignored. `$S/mode<N>` changes
# the N-th start: short, silent (no result), child (a result of a child only), exit0 (a failure with status 0), kill, hang.
export S="$TMP/s"
mkdir -p "$S" "$TMP/progs" "$TMP/bin"
cat > "$TMP/progs/shale-0123456789abcdef" <<'PROG'
#!/bin/bash
if [ "${1:-} ${2:-}" = "--list --format" ]; then
  case ${LISTMODE:-} in
    error) echo "boom" >&2; exit 3 ;;
    empty) exit 0 ;;
    strange) sed 's/$/: test/' "$S/list"; echo "2 tests, 0 benchmarks" ;;
    bench) sed 's/$/: test/' "$S/list"; echo "x::y: benchmark" ;;
    twice) sed 's/$/: test/' "$S/list"; head -n 1 "$S/list" | sed 's/$/: test/' ;;
    *) sed 's/$/: test/' "$S/list" ;;
  esac
  exit 0
fi
mkdir "$S/busy" 2>/dev/null || echo overlap >> "$S/overlap"
call=$(($(cat "$S/calls" 2>/dev/null || echo 0) + 1))
echo "$call" > "$S/calls"
printf '%s\n' "$@" > "$S/args$call"
env > "$S/env$call"
exact=no
names=()
for a; do
  if [ "$exact" = yes ]; then names+=("$a"); elif [ "$a" = --exact ]; then exact=yes; fi
done
printf '%s\n' "${names[@]}" > "$S/names$call"
[ -z "${SLOW:-}" ] || sleep 0.2
pass=0 fail=0 ign=0 failed=()
for n in "${names[@]}"; do
  if grep -Fxq -- "$n" "$S/fail" 2>/dev/null; then fail=$((fail + 1)); failed+=("$n")
  elif grep -Fxq -- "$n" "$S/ignored" 2>/dev/null; then ign=$((ign + 1))
  else pass=$((pass + 1)); fi
done
mode=$(cat "$S/mode$call" 2>/dev/null)
rmdir "$S/busy"
result() { echo; echo "test result: $1. $2 passed; $3 failed; $4 ignored; 0 measured; 0 filtered out; finished in 0.00s"; }
printf '\nrunning %s tests\n' "${#names[@]}"
case $mode in
  short) result ok $((pass - 1)) 0 "$ign"; exit 0 ;;
  silent) exit 0 ;;
  child) echo "running 1 test"; result ok 1 0 0; kill -9 $$ ;;
  kill) kill -9 $$ ;;
  exit0) result FAILED $((pass - 1)) 1 "$ign"; exit 0 ;;
  hang)
    trap 'echo got-term >> "$S/term"; exit 143' TERM
    : > "$S/hanging"
    for ((i = 0; i < 600; i++)); do sleep 0.1; done ;;
esac
if [ "$fail" = 0 ]; then result ok "$pass" 0 "$ign"; exit 0; fi
printf '\nfailures:\n\n'
printf -- '---- %s stdout ----\nthread panicked\n\n' "${failed[@]}"
# a test that started the program again: its own list and result land in the same output
printf 'running 1 test\n\nfailures:\n    child::not_a_name\n\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 9 filtered out\n'
printf '\nfailures:\n'
printf '    %s\n' "${failed[@]}"
result FAILED "$pass" "$fail" "$ign"
exit 101
PROG
# another test program: `$S/<file name>.mode` is fail (names `tests::red`), crash or nothing
cat > "$TMP/progs/other-1111111111111111" <<'PROG'
#!/bin/bash
me=${0##*/}
printf '%s\n' "$@" > "$S/$me.args"
env > "$S/$me.env"
echo "$me" >> "$S/others"
case $(cat "$S/$me.mode" 2>/dev/null) in
  fail)
    printf '\nrunning 2 tests\n\nfailures:\n    tests::red_%s\n\ntest result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out\n' "${me%-*}"
    exit 101 ;;
  crash) printf '\nrunning 2 tests\n'; kill -6 $$ ;;
esac
printf '\nrunning 2 tests\n\ntest result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n'
PROG
cp "$TMP/progs/other-1111111111111111" "$TMP/progs/third-2222222222222222"
chmod +x "$TMP/progs/"*
printf '%s\n' "shale shale-0123456789abcdef -p shale --bin shale" "addon other-1111111111111111 -p addon --lib" "addon third-2222222222222222 -p addon --test third" > "$TMP/plan"
export PROGS="$TMP/progs" PLAN="$TMP/plan"
# The stand-in cargo: the release run starts each program of the plan through the runner variable, goes on after a failure and
# ends with cargo's list of failed targets. `$S/skip` names programs it does not start, `$S/docfail` a failing doctest,
# `$S/cut` makes it stop with no closing list, `$S/json` changes the list of built programs.
cat > "$TMP/bin/cargo" <<'CARGO'
#!/bin/bash
[ "$1" != nextest ] || exit 0
held() { if flock -n "$SHALE_TEST_LOCK" true; then echo free; else echo held; fi; }
case "$*" in
  "test -q --release --locked --no-run --message-format json-render-diagnostics")
    echo "compile $(held)" >> "$S/locks"
    [ ! -e "$S/nobuild" ] || { echo "error: could not compile" >&2; exit 101; }
    mode=$(cat "$S/json" 2>/dev/null)
    [ "$mode" != empty ] || exit 0
    echo '{"reason":"compiler-artifact","target":{"name":"x","test":true},"profile":{"opt_level":"3","test":false},"filenames":[],"executable":"/target/release/shale-com","fresh":false}'
    while read -r pkg prog rest; do
      printf '{"reason":"compiler-artifact","target":{"name":"%s","test":true},"profile":{"opt_level":"3","test":true},"filenames":["x"],"executable":"%s/%s","fresh":true}\n' "$pkg" "$PROGS" "$prog"
    done < "$PLAN"
    [ "$mode" = unfinished ] || echo '{"reason":"build-finished","success":true}'
    exit 0 ;;
  "test -q --release --locked --no-fail-fast")
    echo "run $(held)" >> "$S/locks"
    failed=()
    while read -r pkg prog target <&3; do
      grep -Fxq -- "$prog" "$S/skip" 2>/dev/null && continue
      echo
      CARGO_PKG_NAME=$pkg $CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER "$PROGS/$prog" --quiet || { echo "error: test failed, to rerun pass \`$target\`"; failed+=("$target"); }
    done 3< "$PLAN"
    [ ! -e "$S/cut" ] || { echo "error: could not compile doctests"; exit 101; }
    if [ -e "$S/docfail" ]; then
      printf '\nrunning 1 test\nfailures:\n    src/lib.rs - f (line 1)\n\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out\n'
      echo 'error: doctest failed, to rerun pass `-p addon --doc`'
      failed+=("-p addon --doc")
    fi
    [ ${#failed[@]} -gt 0 ] || exit 0
    s=s; [ ${#failed[@]} != 1 ] || s=""
    echo "error: ${#failed[@]} target$s failed:"
    printf '    `%s`\n' "${failed[@]}"
    exit 101 ;;
  "test -q --release --locked "*" -- --exact "*) printf '%s\n' "$*" >> "$S/reruns" ;;
esac
exit 0
CARGO
printf '#!/bin/sh\n[ -e "$S/nohost" ] || echo "host: x86_64-unknown-linux-gnu"\n' > "$TMP/bin/rustc"
chmod +x "$TMP/bin/cargo" "$TMP/bin/rustc"
# a runner the person set, e.g. a memory cap: notes what it starts
printf '#!/bin/sh\necho "$1 $2" >> "$S/capped"\nshift\nexec "$@"\n' > "$TMP/bin/cap"
chmod +x "$TMP/bin/cap"

# 40 tests in modules of 1 to 7 tests, with a submodule
names() {
  local i m
  for m in a:3 b:7 b::sub:2 c:1 d:4 e:3 f:3 g:4 h:2 i:3 j:4 k:4; do
    for ((i = 1; i <= ${m##*:}; i++)); do echo "${m%:*}::t$i"; done
  done
}
fresh() { rm -rf "$S"; mkdir -p "$S"; names > "$S/list"; : > "$S/report"; }
STAND="$TMP/progs/shale-0123456789abcdef"
# runs the runner on the stand-in `shale` as cargo would; output in $OUT, status in $RC
run() {
  OUT=$(CARGO_PKG_NAME=shale SHALE_PARTS_REPORT="$S/report" TMPDIR="$TMP" bash "$RUNNER" "$STAND" --quiet 2>&1)
  RC=$?
}
parts_started() { cat "$S/calls" 2>/dev/null || echo 0; }
all_names() { local k; for ((k = 1; k <= $(parts_started); k++)); do cat "$S/names$k"; done; }
modules_of() { sed 's/::[^:]*$//' "$1" | LC_ALL=C sort -u; }
verdict() { grep '^parts ' "$S/report" | tail -n 1; }

# 1. every test in exactly one part, parts contiguous, no module cut, 6 parts by default, the variable
fresh
SLOW=1 run
# the break: `want=${SHALE_RELEASE_TEST_PARTS-1}`, or `first = cut[i] + 2` in the awk of the runner
check "forge_011: 6 parts by default, every listed test in exactly one, in sorted order" '[ "$RC" = 0 ] && [ "$(parts_started)" = 6 ] && [ "$(all_names)" = "$(LC_ALL=C sort "$S/list")" ]'
no_module_twice() { local k; [ "$( (for ((k = 1; k <= $(parts_started); k++)); do modules_of "$S/names$k"; done) | LC_ALL=C sort | uniq -d | wc -l)" = 0 ]; }
# the break: drop the `while (c < NR && m[c + 1] == m[c]) c++` of the awk
check "forge_011: no module is cut into two parts" 'no_module_twice'
# the break: run the parts in the background (`run_kept … &` and one `wait` after the loop)
check "forge_011: the parts run one after another" '[ ! -e "$S/overlap" ]'
# the break: add --include-ignored after --exact in the call of a part
check "forge_011: no part is asked to run ignored tests" '! cat "$S"/args* | grep -Eq -- "^--(include-)?ignored$"'
check "forge_011: the parts get cargo's own arguments, then --exact" '[ "$(head -n 2 "$S/args1" | tr "\n" " ")" = "--quiet --exact " ]'
check "forge_011: a heading and a result line with the time for every part, then the count over all" '[ "$(printf "%s\n" "$OUT" | grep -c "^== part [1-6] of 6: [0-9]* tests, a::\|^== part [1-6] of 6: [0-9]* tests, ")" = 6 ] && [ "$(printf "%s\n" "$OUT" | grep -c "^== part [1-6] of 6: ok after [0-9]* s$")" = 6 ] && printf "%s" "$OUT" | grep -Fxq "== shale: 40 tests listed, 40 passed + 0 failed + 0 ignored = 40 in 6 parts, all ran"'
check "forge_011: the report holds the verdict and the start and end of the program" '[ "$(cat "$S/report")" = "$(printf "start %s\nparts incomplete: the run of the parts did not end\nparts ok 40\nend 0 named %s" "$STAND" "$STAND")" ]'
fresh
SHALE_RELEASE_TEST_PARTS=3 run
check "forge_011: SHALE_RELEASE_TEST_PARTS sets the number" '[ "$RC" = 0 ] && [ "$(parts_started)" = 3 ] && [ "$(all_names | wc -l)" = 40 ] && no_module_twice'
for bad in 0 x -1 2.5 ""; do
  fresh
  SHALE_RELEASE_TEST_PARTS=$bad run
  # the break: drop the `[[ $want =~ … ]] || refuse` line
  check "forge_011: SHALE_RELEASE_TEST_PARTS='$bad' is refused with a message" '[ "$RC" = 101 ] && [ "$(parts_started)" = 0 ] && printf "%s" "$OUT" | grep -Fq "must be a whole number from 1 up" && verdict | grep -q "^parts incomplete"'
done
fresh
printf '%s\n' x::a y::a z::a > "$S/list"
run
# the break: `p = want` instead of `p = want < NR ? want : NR`
check "forge_011: fewer tests than parts give no empty part" '[ "$RC" = 0 ] && [ "$(parts_started)" = 3 ] && printf "%s" "$OUT" | grep -Fq "in 3 parts, all ran"'

# 2. ignored tests are counted as ignored
fresh
printf '%s\n' a::t2 d::t1 > "$S/ignored"
run
# the break: leave rtp_i out of `sum`
check "forge_011: ignored tests are counted, the sum matches the list" '[ "$RC" = 0 ] && printf "%s" "$OUT" | grep -Fq "40 tests listed, 38 passed + 0 failed + 2 ignored = 40" && [ "$(verdict)" = "parts ok 40" ]'

# 4. a part that did not account for all its tests is incomplete; the others still run
for mode in short silent child kill exit0; do
  fresh
  echo "$mode" > "$S/mode2"
  run
  # the break: drop the sum test `[ $((…)) = "$asked" ]` (short), `[ "$rtp_f" = 0 ]` (exit0), or set `state=ok` in the branch
  # without a result line (silent, child, kill)
  check "forge_011: a part that is '$mode' is incomplete, the other 5 run, the run is red" '[ "$RC" = 101 ] && [ "$(parts_started)" = 6 ] && printf "%s" "$OUT" | grep -q "^== part 2 of 6: incomplete after [0-9]* s (exit status [0-9]*; [0-9]* tests asked, " && printf "%s" "$OUT" | grep -Fq "NOT all ran" && verdict | grep -q "^parts incomplete: .*incomplete parts: 2$" && tail -n 1 "$S/report" | grep -q "^end 101 unnamed "'
done

# 5. a list that cannot be trusted
for mode in empty error strange bench twice; do
  fresh
  LISTMODE=$mode run
  # the break: drop the `|| refuse` of that check in the runner
  check "forge_011: a list that is '$mode' is red, no test is started" '[ "$RC" = 101 ] && [ "$(parts_started)" = 0 ] && printf "%s" "$OUT" | grep -Fq "release-test-parts: " && verdict | grep -q "^parts incomplete"'
done

# 9. names that do not fit on a command line
fresh
SHALE_RELEASE_TEST_ARG_LIMIT=40 run
# the break: drop the `[ -z "$big" ] || refuse` line
check "forge_011: too many bytes of names for one command line are refused, with what to raise" '[ "$RC" = 101 ] && [ "$(parts_started)" = 0 ] && printf "%s" "$OUT" | grep -Fq "raise SHALE_RELEASE_TEST_PARTS"'

# 8. other programs, a runner of the person, the environment
fresh
OUT=$(CARGO_PKG_NAME=addon SHALE_PARTS_REPORT="$S/report" bash "$RUNNER" "$TMP/progs/other-1111111111111111" --quiet "a b" -- -x 2>&1)
RC=$?
# the break: split every program (drop the CARGO_PKG_NAME test)
check "forge_011: another program gets its arguments unchanged, once, and is noted" '[ "$RC" = 0 ] && [ "$(cat "$S/others")" = other-1111111111111111 ] && [ "$(cat "$S/other-1111111111111111.args")" = "$(printf -- "--quiet\na b\n--\n-x")" ] && [ "$(cat "$S/report")" = "$(printf "start %s\nend 0 named %s" "$TMP/progs/other-1111111111111111" "$TMP/progs/other-1111111111111111")" ]'
fresh
echo crash > "$S/other-1111111111111111.mode"
OUT=$(CARGO_PKG_NAME=addon SHALE_PARTS_REPORT="$S/report" bash "$RUNNER" "$TMP/progs/other-1111111111111111" --quiet 2>&1)
RC=$?
# the break: `named=named` for every end of another program
check "forge_011: a crashed program keeps its exit status and is noted without a name" '[ "$RC" = 134 ] && grep -Fxq "end 134 unnamed $TMP/progs/other-1111111111111111" "$S/report"'
fresh
printf '#!/bin/sh\necho doc-ran "$@"\nexit 101\n' > "$TMP/rust_out"
chmod +x "$TMP/rust_out"
OUT=$(CARGO_PKG_NAME=shale SHALE_PARTS_REPORT="$S/report" bash "$RUNNER" "$TMP/rust_out" x 2>&1)
RC=$?
# the break: drop the `rust_out` line
check "forge_011: a doctest goes through unchanged and is not noted as a program" '[ "$RC" = 101 ] && [ "$OUT" = "doc-ran x" ] && [ ! -s "$S/report" ]'
fresh
run_env() { # program
  env CARGO_PKG_NAME=$1 CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER=scripts/release-test-parts.sh SHALE_PARTS_RUNNER_VAR=CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER \
    SHALE_PARTS_RUNNER="$TMP/bin/cap --cap" SHALE_PARTS_ROOT="$SRC" SHALE_PARTS_REPORT="$S/report" bash "$RUNNER" "$2" --quiet > /dev/null 2>&1
}
run_env shale "$STAND"
run_env addon "$TMP/progs/other-1111111111111111"
# the break: leave ${rtp_runner[@]} out of one of the three calls
check "forge_011: a runner already set starts the list, every part and every other program" '[ "$(grep -c "^--cap $STAND$" "$S/capped")" = 7 ] && grep -Fxq -- "--cap $TMP/progs/other-1111111111111111" "$S/capped"'
# the break: drop the `export "$rtp_var=$rtp_old"` or the unset of the SHALE_PARTS_ variables
check "forge_011: the program gets the environment as it was before" 'grep -Fxq "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER=$TMP/bin/cap --cap" "$S/env1" && grep -Fxq "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER=$TMP/bin/cap --cap" "$S/other-1111111111111111.env" && ! grep -q "^SHALE_PARTS_" "$S/env1" "$S/other-1111111111111111.env"'
fresh
CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER=scripts/release-test-parts.sh SHALE_PARTS_RUNNER_VAR=CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER run
check "forge_011: without a runner before, the program sees no runner variable" '[ "$RC" = 0 ] && ! grep -q "^CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER=" "$S/env1"'

# a TERM reaches the running part and no part is started after it
fresh
echo hang > "$S/mode1"
CARGO_PKG_NAME=shale SHALE_PARTS_REPORT="$S/report" TMPDIR="$TMP" bash "$RUNNER" "$STAND" --quiet > "$S/out" 2>&1 &
runner_pid=$!
for ((i = 0; i < 600; i++)); do [ -e "$S/hanging" ] && break; sleep 0.1; done
kill -TERM "$runner_pid"
wait "$runner_pid"
RC=$?
# the break: drop `[ -n "$rtp_stop" ]` in the loop over the parts, or the `kill` of on_signal
check "forge_011: TERM is passed to the part, no other part starts, the run is red" '[ "$RC" != 0 ] && [ -e "$S/term" ] && [ "$(parts_started)" = 1 ] && verdict | grep -q "^parts incomplete"'

# ---- the two steps of land.sh ----
export GIT_CONFIG_GLOBAL="$TMP/gitconfig"
git config --global user.email t@example.com
git config --global user.name test
git config --global commit.gpgsign false
git config --global init.defaultBranch main
export SHALE_TEST_LOCK="$TMP/test.lock" SHALE_BUILD_SLOTS_DIR="$TMP/slots"
mkdir -p "$SHALE_BUILD_SLOTS_DIR"
git init -q --bare "$TMP/remote.git"
git clone -q "$TMP/remote.git" "$TMP/work" 2>/dev/null
cd "$TMP/work" || exit 1
mkdir -p scripts .forgejo/scripts
cp "$RUNNER" scripts/
for f in scripts/validate-docx.sh scripts/userguide-site.sh scripts/cross-check.sh scripts/check-temp-leftovers.sh .forgejo/scripts/check-commit-issues.sh .forgejo/scripts/check-property-rules.sh .forgejo/scripts/check-added-patterns.sh .forgejo/scripts/check-loc-featuresets.sh .forgejo/scripts/env-tests.sh; do printf 'exit 0\n' > "$f"; done
printf 'echo no\n' > scripts/bench-tests-wanted.sh
git add -A && git commit -q -m "Start (Refs #1)" && git push -q origin main
export PATH="$TMP/bin:$PATH" LAND_REPORT_CMD=true
LANDDIR="$TMP/work/.git/land"
PASSED="$LANDDIR/passed-trees.tsv"
branch() {
  git checkout -q -b "$1" origin/main
  echo "$1" > "$1.txt"
  git add "$1.txt" && git commit -q -m "$1 (Refs #1)"
  git push -q origin "$1"
  git checkout -q --detach
}
# land <args>…: a release check; output in $OUT, status in $RC
land() {
  OUT=$(bash "$LAND" --skip-coverage "$@" 2>&1)
  RC=$?
}
recorded() { grep -v "^#" "$LANDDIR/$1" | tr "\n" ";"; }
passed_line() { [ -f "$PASSED" ] && cut -f5 "$PASSED" | grep -Fxq -- "$1"; }
STEP="every release test ran (#1908)"
ran_all() { printf '%s' "$OUT" | grep -Fq "every release test ran: 3 programs"; }
# red_check <branch> <needle>: a release check of a new branch whose second step is red with that line
red_check() {
  branch "$1"
  land --check-only --release "$1"
  [ "$RC" = 1 ] && printf '%s' "$OUT" | grep -Fq -- "$2" && recorded failed-steps.txt | grep -Fq "$STEP;" && ! passed_line "$1"
}

# 11. a release check that passes
fresh
branch ok1
land --check-only --release ok1
# the break: drop `release_steps` from run_checks_list
check "forge_011: a passing release check runs shale in 6 parts and records the tree" '[ "$RC" = 0 ] && ran_all && [ "$(parts_started)" = 6 ] && passed_line ok1'
# 10. one log, the compile outside the test lock, the run under it
# the break: drop `with_test_lock` in release_test_run
check "forge_011: the compile runs without the test lock, the tests under it" '[ "$(tr "\n" " " < "$S/locks")" = "compile free run held " ]'
check "forge_011: the step log holds every part heading and time" '[ "$(cat "$LANDDIR"/check-logs/*cargo_test*release*.log 2>/dev/null | grep -c "^== part [1-6] of 6: ok after")" = 6 ] || [ "$(printf "%s\n" "$OUT" | grep -c "^== part [1-6] of 6: ok after")" = 6 ]'

# 6. failures in parts 2 and 5: later parts run, both names recorded, the rerun runs them and clears both steps
fresh
SHALE_RELEASE_TEST_PARTS=6
LC_ALL=C sort "$S/list" > "$S/sorted"
run
one=$(sed -n 1p "$S/names2") two=$(sed -n 1p "$S/names5")
fresh
printf '%s\n' "$one" "$two" > "$S/fail"
branch two
land --check-only --release two
# the break: the old awk of release_failures, which keeps only the last `failures:` list of the log, or read the first
# `test result:` line in result_of (a child of a failing test prints one too)
check "forge_034: failures in two parts: all parts run and both names are recorded" '[ "$RC" = 1 ] && [ "$(parts_started)" = 6 ] && [ "$(recorded failed-tests.txt)" = "release:-p=shale=--bin=shale $one;release:-p=shale=--bin=shale $two;" ] && [ "$(recorded failed-steps.txt)" = "cargo test --release;" ] && ran_all'
: > "$S/reruns"
land --rerun-failed two
check "forge_034: the rerun runs exactly the two with --exact, clears the step and records the tree" '[ "$RC" = 0 ] && [ "$(cat "$S/reruns")" = "test -q --release --locked -p shale --bin shale -- --exact $one $two" ] && [ "$(recorded failed-steps.txt)" = "" ] && passed_line two'

# 7. a crash in one part and a named failure in another: the rerun passes, the second step stays
fresh
printf '%s\n' "$two" > "$S/fail"
echo kill > "$S/mode2"
branch crashed
land --check-only --release crashed
check "forge_034: a crash in one part keeps the second step red beside the named failure" '[ "$RC" = 1 ] && [ "$(recorded failed-tests.txt)" = "release:-p=shale=--bin=shale $two;" ] && [ "$(recorded failed-steps.txt)" = "cargo test --release;$STEP;" ]'
land --rerun-failed crashed
# the break: give the second step a name that begins with "cargo test --release"
check "forge_034: ...a passing rerun keeps it and records no tree" '[ "$(recorded failed-steps.txt)" = "$STEP;" ] && ! passed_line crashed'

# #1911: cargo goes on after a failed program; every failed program's tests are recorded with its own target
fresh
echo fail > "$S/other-1111111111111111.mode"
echo fail > "$S/third-2222222222222222.mode"
branch three
land --check-only --release three
# the break: drop --no-fail-fast, or `head -n 1` of the rerun lines in release_failures
check "forge_034: first and third program red, second green: all ran, both failures with their targets" '[ "$RC" = 1 ] && [ "$(wc -l < "$S/others")" = 2 ] && [ "$(recorded failed-tests.txt)" = "release:-p=addon=--lib tests::red_other;release:-p=addon=--test=third tests::red_third;" ] && ran_all'
: > "$S/reruns"
land --rerun-failed three
check "forge_034: ...and --rerun-failed runs both and records the tree" '[ "$RC" = 0 ] && [ "$(wc -l < "$S/reruns")" = 2 ] && passed_line three'

# a program that was built and never started
fresh
printf '%s\n' third-2222222222222222 > "$S/skip"
echo fail > "$S/other-1111111111111111.mode"
# the break: drop the `if (!starts[p])` line of release_all_ran
check "forge_034: a built program that never started keeps the second step red" 'red_check never "never started: third-2222222222222222"'
land --rerun-failed never
check "forge_034: ...and after a green rerun of the others the tree is still not recorded" '[ "$(recorded failed-steps.txt)" = "$STEP;" ] && ! passed_line never'

fresh
echo crash > "$S/third-2222222222222222.mode"
echo fail > "$S/other-1111111111111111.mode"
# the break: drop the `if (nm[p] != "named")` line
check "forge_034: a program that crashed without naming a test keeps the second step red" 'red_check crash "incomplete: third-2222222222222222 ended with exit status 134"'
land --rerun-failed crash
check "forge_034: ...also after a green rerun" '[ "$(recorded failed-steps.txt)" = "$STEP;" ] && ! passed_line crash'

fresh
: > "$S/docfail"
echo fail > "$S/other-1111111111111111.mode"
# the break: drop the `if (docs)` line
check "forge_034: a failed doctest names no test and keeps the second step red" 'red_check doc "a doctest failed and names no test: \`-p addon --doc\`" && [ "$(recorded failed-tests.txt)" = "release:-p=addon=--lib tests::red_other;" ]'
land --rerun-failed doc
check "forge_034: ...also after a green rerun" '[ "$(recorded failed-steps.txt)" = "$STEP;" ] && ! passed_line doc'

fresh
: > "$S/cut"
# the break: drop the `status != 0 && !closing` line
echo fail > "$S/other-1111111111111111.mode"
check "forge_034: a cargo that did not come to its end keeps the second step red" 'red_check cut "cargo did not come to its end"'

for mode in empty unfinished; do
  fresh
  echo "$mode" > "$S/json"
  # the break: drop the `[ ! -s "$REL_BUILT" ]` test, or the build-finished test of release_test_build
  check "forge_034: a list of built programs that is $mode is red" 'red_check "list-$mode" "the list of the test programs cargo built is missing or empty"'
done
fresh
: > "$S/nobuild"
check "forge_011: a build error makes both steps red, no test runs" 'red_check nobuild "the list of the test programs cargo built is missing or empty" && [ "$(parts_started)" = 0 ]'
fresh
: > "$S/nohost"
check "forge_011: no host triple is red with a message" 'red_check nohost "names no host triple"'
fresh
branch failfast
land --check-only --release --fail-fast failfast
check "forge_011: a --fail-fast release check still runs the second step" '[ "$RC" = 0 ] && ran_all'

exit "$FAILED"
