#!/bin/sh
# DEV-003 ratchet: fails when the total line coverage of an lcov file is more than 0.5 points
# below the number stored in the repository. Usage: check-coverage.sh <lcov.info> <baseline-file>
# The baseline file holds one number (percent, e.g. 61.37); raise it by hand, see docs/coverage.md.
# It prints the total, the limit (baseline minus the tolerance) and the distance to it (DEV-010, #979); a total
# less than 0.2 points above the limit gets a warning (the CI job runs on arm64 in a container, its number
# differs a little from a local run); below the limit, and in that narrow band, it lists the files with the most
# uncovered lines. Exit status: 0 passed, 1 below the limit, 2 a bad call or file.
set -eu
lcov=${1:?usage: check-coverage.sh <lcov.info> <baseline-file>}
baseline_file=${2:?usage: check-coverage.sh <lcov.info> <baseline-file>}
tolerance=0.5
margin=0.2

baseline=$(tr -d ' \n' < "$baseline_file")
case $baseline in
  ''|*[!0-9.]*) echo "$baseline_file does not hold a number: '$baseline'" >&2; exit 2 ;;
esac

# LF = instrumented lines, LH = hit lines, summed over all files
total=$(awk -F: '/^LF:/ { lf += $2 } /^LH:/ { lh += $2 } END { if (lf == 0) { print "none" } else { printf "%.2f", 100 * lh / lf } }' "$lcov")
if [ "$total" = none ]; then echo "no lines in $lcov" >&2; exit 2; fi

limit=$(awk -v b="$baseline" -v tol="$tolerance" 'BEGIN { printf "%.2f", b - tol }')
distance=$(awk -v t="$total" -v l="$limit" 'BEGIN { printf "%+.2f", t - l }')
echo "Total line coverage: $total % (baseline $baseline %, tolerance $tolerance points)"
echo "Limit: $limit %, distance to the limit: $distance points"

# the files with the most uncovered lines (LF - LH per SF record)
worst_files() {
  awk -F: '
    /^SF:/ { sub(/^SF:/, ""); f = $0 }
    /^LF:/ { lf = $2 }
    /^LH:/ { if (lf - $2 > 0) printf "%d\t%s\n", lf - $2, f }
  ' "$lcov" | sort -t "$(printf '\t')" -k1,1nr -k2 | head -n 10 | awk -F'\t' '{ printf "  %6d uncovered lines  %s\n", $1, $2 }'
}

if awk -v t="$total" -v l="$limit" 'BEGIN { exit !(t + 0 < l + 0) }'; then
  echo "Coverage fell more than $tolerance points below the baseline: add tests, or (only with a reason) lower $baseline_file." >&2
  echo "The files with the most uncovered lines:" >&2
  worst_files >&2
  exit 1
fi
if awk -v t="$total" -v l="$limit" -v m="$margin" 'BEGIN { exit !(t + 0 < l + m) }'; then
  echo "WARNING: the total is only $distance points above the limit (less than $margin): the CI run on arm64 in a container measures a little differently and may fail. Add tests first."
  echo "The files with the most uncovered lines:"
  worst_files
fi
if awk -v t="$total" -v b="$baseline" 'BEGIN { exit !(t >= b + 1) }'; then
  echo "Coverage is 1 point or more above the baseline: raise $baseline_file to $total (docs/coverage.md)."
fi
