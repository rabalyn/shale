#!/bin/bash
# Tests scripts/test-lock.sh, the machine-wide test lock (spec FORGE-031, #829): the lock file, the .who line, waiting
# with the holder named, release on exit and on TERM, the nested call, `probe`, `slots`. Uses a lock and a slot folder of
# its own. Linux (flock).
#   bash scripts/test-test-lock.sh
set -u
LOCKSH="$(cd "$(dirname "$0")" && pwd)/test-lock.sh"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
FAILED=0
N=0
check() { # check <name> <command>
  N=$((N + 1))
  if eval "$2"; then echo "ok $N - $1"; else echo "not ok $N - $1"; FAILED=1; fi
}
export SHALE_TEST_LOCK="$TMP/sub/test.lock" SHALE_BUILD_SLOTS_DIR="$TMP/slots"
unset SHALE_TEST_LOCK_HELD
WHO="$SHALE_TEST_LOCK.who"

check "forge_031: probe says no when the lock file does not exist yet" '[ "$(sh "$LOCKSH" probe)" = no ]'
OUT=$(sh "$LOCKSH" run -- sh -c 'cat "$SHALE_TEST_LOCK.who"; exit 7' 2>"$TMP/err"); RC=$?
check "forge_031: run makes the lock folder and returns the command's exit status" '[ "$RC" = 7 ] && [ -f "$SHALE_TEST_LOCK" ]'
check "forge_031: the .who line while it runs: pid, ISO time, directory :: command" 'printf "%s" "$OUT" | grep -Eq "^[0-9]+ [0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9:]+[+-][0-9:]+ .+ :: sh -c "'
check "forge_031: the .who line is removed when the command ends" '[ ! -e "$WHO" ]'
check "forge_031: nobody waited: nothing is said" '! grep -q waiting "$TMP/err"'

# a holder: its .who and the lock
sh "$LOCKSH" run -- sleep 4 &
HOLDER=$!
sleep 1
check "forge_031: probe says yes while a run holds the lock" '[ "$(sh "$LOCKSH" probe)" = yes ]'
check "forge_031: who prints the holder's line" 'sh "$LOCKSH" who | grep -Eq ":: sleep 4$"'
START=$SECONDS
OUT=$(sh "$LOCKSH" run -- echo second 2>&1); RC=$?
check "forge_031: a second run waits for the first, names its command, and then runs (rc $RC, $((SECONDS - START)) s)" '[ "$RC" = 0 ] && printf "%s" "$OUT" | grep -Fq "waiting for the test run of" && printf "%s" "$OUT" | grep -Fq ":: sleep 4" && printf "%s" "$OUT" | grep -Fq second && [ $((SECONDS - START)) -ge 2 ]'
wait "$HOLDER" 2>/dev/null
check "forge_031: the lock is free again" '[ "$(sh "$LOCKSH" probe)" = no ] && [ ! -e "$WHO" ]'

# TERM releases the lock and removes the .who line
sh "$LOCKSH" run -- sleep 30 &
HOLDER=$!
sleep 1
kill -TERM "$HOLDER"
wait "$HOLDER" 2>/dev/null
check "forge_031: a run ended by TERM leaves neither the .who line nor the lock" '[ ! -e "$WHO" ] && [ "$(sh "$LOCKSH" probe)" = no ]'

# a command's own children do not keep the lock (a daemon started by the tests)
sh "$LOCKSH" run -- sh -c 'sleep 3 & echo started' >/dev/null
check "forge_031: a background process of the command does not keep the lock after the run" '[ "$(sh "$LOCKSH" probe)" = no ]'

# a stale .who (its process is gone) names nobody
printf '999999 2026-12-01T00:00:00+00:00 /gone :: cargo test\n' > "$WHO"
check "forge_031: a .who line of a dead process is ignored by who" '[ -z "$(sh "$LOCKSH" who)" ]'
OUT=$(sh "$LOCKSH" run -- echo ok 2>&1)
check "forge_031: a stale .who does not stop a run, and is replaced and removed" 'printf "%s" "$OUT" | grep -Fq ok && [ ! -e "$WHO" ]'

# a call from a holder's command does not wait for its own parent
OUT=$(timeout 10 sh "$LOCKSH" run -- sh "$LOCKSH" run -- echo nested 2>&1); RC=$?
check "forge_031: a nested run under a holder does not wait for it" '[ "$RC" = 0 ] && printf "%s" "$OUT" | grep -Fq nested'

# the build slots in use: .who files of live processes
mkdir -p "$SHALE_BUILD_SLOTS_DIR"
check "forge_031: slots counts none in an empty folder" '[ "$(sh "$LOCKSH" slots)" = 0 ]'
printf '%s 10:00:00 /x :: cargo build\n' "$$" > "$SHALE_BUILD_SLOTS_DIR/slot1.who"
printf '999999 10:00:00 /x :: cargo build\n' > "$SHALE_BUILD_SLOTS_DIR/slot2.who"
: > "$SHALE_BUILD_SLOTS_DIR/slot3.who"
check "forge_031: slots counts the live holders only (a dead pid and an empty .who are free)" '[ "$(sh "$LOCKSH" slots)" = 1 ]'
check "forge_031: slots says ? without the folder" '[ "$(SHALE_BUILD_SLOTS_DIR="$TMP/none" sh "$LOCKSH" slots)" = "?" ]'
sh "$LOCKSH" bogus >/dev/null 2>&1; RC=$?
check "forge_031: an unknown command exits 2" '[ "$RC" = 2 ]'

[ "$FAILED" = 0 ] && echo "all passed" || { echo "FAILED"; exit 1; }
