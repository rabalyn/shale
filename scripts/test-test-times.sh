#!/bin/bash
# Tests scripts/test-times.sh (spec FORGE-026, #830) on a fixture JUnit report in the format of nextest.
#   bash scripts/test-test-times.sh
set -u
SCRIPT="$(cd "$(dirname "$0")" && pwd)/test-times.sh"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
FAILED=0
N=0
check() { # check <name> <command>
  N=$((N + 1))
  if eval "$2"; then echo "ok $N - $1"; else echo "not ok $N - $1"; FAILED=1; fi
}

cat > "$TMP/junit.xml" <<'XML'
<?xml version="1.0" encoding="UTF-8"?>
<testsuites name="nextest-run" tests="6" failures="0" errors="0" uuid="u" timestamp="2026-12-01T08:00:00.000+00:00" time="12.0">
    <testsuite name="shale" tests="5" disabled="0" errors="0" failures="0">
        <testcase name="mail::imap::fetch_slow" classname="shale" timestamp="2026-12-01T08:00:00.000+00:00" time="40.500000">
        </testcase>
        <testcase name="mail::smtp::send" classname="shale" timestamp="2026-12-01T08:00:00.000+00:00" time="2.000000">
        </testcase>
        <testcase name="calendar::parse::weekly" classname="shale" timestamp="2026-12-01T08:00:00.000+00:00" time="0.250000">
        </testcase>
        <testcase name="calendar::parse::lt&lt;x&gt;" classname="shale" timestamp="2026-12-01T08:00:00.000+00:00" time="0.250000">
        </testcase>
        <testcase name="skipped_one" classname="shale" timestamp="2026-12-01T08:00:00.000+00:00" time="0.000000">
            <skipped/>
        </testcase>
    </testsuite>
    <testsuite name="shale::release_scripts" tests="1" disabled="0" errors="0" failures="0">
        <testcase name="forge_011_test_land_script_passes" classname="shale::release_scripts" timestamp="2026-12-01T08:00:00.000+00:00" time="31.000000">
        </testcase>
    </testsuite>
</testsuites>
XML
printf '100\t160\tb1\tlanded\t\t1.5\tmerge=5\tnextest build=70\tnextest run=20\tpush=2\n' > "$TMP/history.tsv"
printf '200\t260\tb2\tlanded\t\t1.5\tmerge=5\tnextest build=60\tnextest run=10\tpush=2\n' >> "$TMP/history.tsv"

OUT=$(sh "$SCRIPT" --junit "$TMP/junit.xml" --history "$TMP/history.tsv" 2>&1); RC=$?
check "forge_026: the report runs" '[ "$RC" = 0 ]'
check "forge_026: it counts the tests and sums their times" 'printf "%s" "$OUT" | grep -Fq "tests: 6" && printf "%s" "$OUT" | grep -Fq "sum of the test times: 74.0 s"'
check "forge_026: the wall time is the last nextest run of history.tsv, with sum / wall" 'printf "%s" "$OUT" | grep -Fq "wall time of nextest run: 10 s" && printf "%s" "$OUT" | grep -Fq "7.4 tests at the same time"'
check "forge_026: the slowest test is listed first" 'printf "%s" "$OUT" | awk "/slowest tests/ { f = 1; next } f && NF { print; exit }" | grep -Fq "mail::imap::fetch_slow"'
check "forge_026: the tests over 30 s are flagged, the others are not" 'printf "%s" "$OUT" | sed -n "/Tests over 30 s/,/^\$/p" | grep -Fq forge_011_test_land_script_passes && ! printf "%s" "$OUT" | sed -n "/Tests over 30 s/,/^\$/p" | grep -Fq mail::smtp::send'
check "forge_026: the time per area adds the tests of a module (mail 42.5 s, 2 tests)" 'printf "%s" "$OUT" | grep -Eq "^ +42\.5 s +2 tests .* mail$"'
check "forge_026: a test without :: is counted under its test binary" 'printf "%s" "$OUT" | grep -Eq "^ +31\.0 s +1 tests .* shale::release_scripts$"'
check "forge_026: XML escapes in a name are undone" 'printf "%s" "$OUT" | grep -Fq "lt<x>"'
OUT2=$(sh "$SCRIPT" --junit "$TMP/junit.xml" --history "$TMP/history.tsv" --depth 2 2>&1)
check "forge_026: --depth 2 splits mail into imap and smtp" 'printf "%s" "$OUT2" | grep -Eq "mail::imap$" && printf "%s" "$OUT2" | grep -Eq "mail::smtp$"'
OUT3=$(sh "$SCRIPT" --junit "$TMP/junit.xml" --history "$TMP/history.tsv" --top 1 --slow 100 2>&1)
check "forge_026: --top limits the list and --slow moves the threshold" 'printf "%s" "$OUT3" | grep -Fq "No test is over 100 s" && ! printf "%s" "$OUT3" | grep -Fq "mail::smtp::send  "'
OUT4=$(sh "$SCRIPT" --junit "$TMP/junit.xml" --history "$TMP/history.tsv" --brief 2>&1)
check "forge_026: --brief has the totals and the slow tests only" 'printf "%s" "$OUT4" | grep -Fq "tests: 6" && ! printf "%s" "$OUT4" | grep -Fq "Time per area"'
TREND=$(sh "$SCRIPT" --junit "$TMP/junit.xml" --history "$TMP/history.tsv" --trend-line feat 2>&1)
check "forge_026: --trend-line is one tab-separated line: time, branch, count, sum, wall, slowest time and test" 'printf "%s\n" "$TREND" | awk -F"\t" "NF == 7 && \$1 ~ /^[0-9]+\$/ && \$2 == \"feat\" && \$3 == 6 && \$4 == 74.0 && \$5 == 10 && \$6 == 40.5 && \$7 == \"mail::imap::fetch_slow\" { ok = 1 } END { exit !ok }"'
OUT5=$(sh "$SCRIPT" --junit "$TMP/junit.xml" --history "$TMP/none.tsv" --wall 37 2>&1)
check "forge_026: --wall wins and a missing history is no error" 'printf "%s" "$OUT5" | grep -Fq "wall time of nextest run: 37 s"'
OUT6=$(sh "$SCRIPT" --junit "$TMP/none.xml" 2>&1); RC6=$?
check "forge_026: a missing report says where it looked and exits 1" '[ "$RC6" = 1 ] && printf "%s" "$OUT6" | grep -Fq "no JUnit report at"'
sh "$SCRIPT" --top 0 --junit "$TMP/junit.xml" >/dev/null 2>&1; RC7=$?
check "forge_026: a bad number is refused with exit 2" '[ "$RC7" = 2 ]'

[ "$FAILED" = 0 ] && echo "all passed" || { echo "FAILED"; exit 1; }
