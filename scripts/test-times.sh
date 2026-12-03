#!/bin/sh
# Where does the test time go? (spec FORGE-032, #830). Reads the nextest JUnit report that `scripts/land.sh`
# keeps as the latest per landing (`<git common dir>/land/test-junit.xml`) and prints
#   - the number of tests, the sum of their times, the wall time of `nextest run` (from the last line of
#     `history.tsv`) and sum/wall (the average number of tests that ran at the same time),
#   - the slowest tests,
#   - the time per area (the first path segments of the test name, `mail::imap`; a name without `::` is a
#     test of an integration-test binary: its area is the binary),
#   - the tests over the slow threshold.
# Dependency-free: POSIX sh and awk. Usage:
#   scripts/test-times.sh [--junit FILE] [--history FILE] [--top N] [--slow SECONDS] [--depth N]
#                         [--brief] [--trend-line BRANCH]
#   --junit FILE        the report (default: <git common dir>/land/test-junit.xml)
#   --history FILE      history.tsv for the wall time (default: next to the report)
#   --wall SECONDS      the wall time of `nextest run` when it is not the last one in history.tsv (land.sh
#                       passes its own: the line of the running landing is not written yet)
#   --top N             the N slowest tests (default 25)
#   --slow SECONDS      the threshold of "slow" (default 30, the `slow-timeout` of the land profile in
#                       .config/nextest.toml)
#   --depth N           the path segments that make an area (default 1)
#   --brief             only the totals and the slow tests (what land.sh prints after the tests)
#   --trend-line BRANCH print one tab-separated line for `test-times.tsv`, the trend file of land.sh:
#                       unix time, branch, tests, sum of test times, wall time, slowest time, slowest test
set -eu
export LC_ALL=C

junit=""
history=""
wall=""
top=25
slow=30
depth=1
brief=no
trend=""
while [ $# -gt 0 ]; do
  case $1 in
    --junit) junit=${2:?--junit needs a file}; shift 2 ;;
    --history) history=${2:?--history needs a file}; shift 2 ;;
    --wall) wall=${2:?--wall needs a number}; shift 2 ;;
    --top) top=${2:?--top needs a number}; shift 2 ;;
    --slow) slow=${2:?--slow needs a number}; shift 2 ;;
    --depth) depth=${2:?--depth needs a number}; shift 2 ;;
    --brief) brief=yes; shift ;;
    --trend-line) trend=${2:?--trend-line needs a branch name}; shift 2 ;;
    -h|--help) sed -n '2,24p' "$0"; exit 0 ;;
    *) echo "test-times.sh: unknown argument $1" >&2; exit 2 ;;
  esac
done
for n in "$top" "$depth"; do
  case $n in ''|*[!0-9]*|0) echo "test-times.sh: --top and --depth need a positive whole number" >&2; exit 2 ;; esac
done
case $slow in ''|*[!0-9.]*) echo "test-times.sh: --slow needs a number of seconds" >&2; exit 2 ;; esac

if [ -z "$junit" ]; then
  common=$(git rev-parse --path-format=absolute --git-common-dir 2>/dev/null) || { echo "test-times.sh: not in a git checkout: name the report with --junit" >&2; exit 2; }
  junit="$common/land/test-junit.xml"
fi
[ -f "$junit" ] || { echo "test-times.sh: no JUnit report at $junit (a landing writes it after its nextest run)" >&2; exit 1; }
[ -n "$history" ] || history="$(dirname "$junit")/history.tsv"

work=$(mktemp -d "${TMPDIR:-/tmp}/test-times-XXXXXX")
trap 'rm -rf "$work"' EXIT

# one line per test: seconds, area, name (the attributes of every <testcase>; XML escapes undone)
awk -v depth="$depth" '
function attr(s, key,    p, q, v) {
  p = index(s, " " key "=\"")
  if (p == 0) return ""
  v = substr(s, p + length(key) + 3)
  q = index(v, "\"")
  v = substr(v, 1, q - 1)
  gsub(/&lt;/, "<", v); gsub(/&gt;/, ">", v); gsub(/&quot;/, "\"", v); gsub(/&apos;/, "\047", v); gsub(/&amp;/, "\\&", v)
  return v
}
/<testcase / {
  name = attr($0, "name"); cls = attr($0, "classname"); t = attr($0, "time")
  if (name == "") next
  if (index(name, "::") > 0) {
    n = split(name, seg, "::"); area = seg[1]
    for (i = 2; i <= depth && i < n; i++) area = area "::" seg[i]
  } else {
    area = cls
  }
  printf "%s\t%s\t%s\n", t + 0, area, name
}' "$junit" > "$work/tests.tsv"

count=$(wc -l < "$work/tests.tsv" | tr -d ' ')
if [ "$count" = 0 ]; then
  echo "test-times.sh: $junit has no test cases" >&2
  exit 1
fi
sum=$(awk -F'\t' '{ s += $1 } END { printf "%.1f", s }' "$work/tests.tsv")
sort -t'	' -k1,1 -g -r "$work/tests.tsv" > "$work/sorted.tsv"
slowest_secs=$(head -n 1 "$work/sorted.tsv" | cut -f1)
slowest_name=$(head -n 1 "$work/sorted.tsv" | cut -f3)

# wall time of the last `nextest run` of history.tsv (the field `nextest run=<seconds>`), empty when unknown
if [ -z "$wall" ] && [ -s "$history" ]; then
  wall=$(awk -F'\t' '{ for (i = 7; i <= NF; i++) if ($i ~ /^nextest run=[0-9]+$/) w = substr($i, 13) } END { if (w != "") print w }' "$history")
fi

if [ -n "$trend" ]; then
  printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$(date +%s)" "$trend" "$count" "$sum" "${wall:-}" "$slowest_secs" "$slowest_name"
  exit 0
fi

echo "Test times from $junit"
printf 'tests: %s   sum of the test times: %s s' "$count" "$sum"
if [ -n "$wall" ] && [ "$wall" -gt 0 ]; then
  awk -v s="$sum" -v w="$wall" 'BEGIN { printf "   wall time of nextest run: %d s   sum / wall: %.1f tests at the same time on average\n", w, s / w }'
else
  printf '   (no wall time: no "nextest run=" in %s)\n' "$history"
fi

over=$(awk -F'\t' -v t="$slow" '$1 > t' "$work/sorted.tsv")
echo
if [ -n "$over" ]; then
  echo "Tests over $slow s:"
  printf '%s\n' "$over" | awk -F'\t' '{ printf "  %8.3f s  %s\n", $1, $3 }'
else
  echo "No test is over $slow s."
fi
[ "$brief" = no ] || exit 0

echo
echo "The $top slowest tests:"
head -n "$top" "$work/sorted.tsv" | awk -F'\t' '{ printf "  %8.3f s  %s\n", $1, $3 }'

echo
echo "Time per area (first $depth path segment(s) of the test name), largest first:"
awk -F'\t' '{ n[$2]++; s[$2] += $1; total += $1 }
  END { for (a in s) printf "%.3f\t%d\t%.1f\t%s\n", s[a], n[a], (total > 0 ? 100 * s[a] / total : 0), a }' "$work/tests.tsv" |
  sort -t'	' -k1,1 -g -r | head -n 30 | awk -F'\t' '{ printf "  %8.1f s  %5d tests  %5.1f %%  %s\n", $1, $2, $3, $4 }'
