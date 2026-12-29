#!/bin/sh
# Tests for check-coverage.sh (DEV-003, DEV-010, DEV-128): the ratchet's pass and fail cases.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# 2 files: 80 of 100 and 40 of 100 lines hit: 60.00 % in total
printf 'SF:a.rs\nLF:100\nLH:80\nend_of_record\nSF:b.rs\nLF:100\nLH:40\nend_of_record\n' > "$tmp/lcov.info"
fail=0
expect() { # name expected-status baseline
  echo "$3" > "$tmp/baseline"
  status=0
  sh "$here/check-coverage.sh" "$tmp/lcov.info" "$tmp/baseline" >/dev/null 2>&1 || status=$?
  if [ "$status" -ne "$2" ]; then echo "FAIL: $1 (exit $status, wanted $2)"; fail=1; else echo "ok: $1"; fi
}
expect "equal to the baseline passes" 0 60.00
expect "0.5 below the baseline passes" 0 60.50
expect "more than 0.5 below the baseline fails" 1 60.51
expect "above the baseline passes" 0 50
expect "a baseline that is no number is an error" 2 abc
# DEV-010 (#979): the output names the limit and the distance, warns close to the limit and lists the worst files
out() { echo "$1" > "$tmp/baseline"; sh "$here/check-coverage.sh" "$tmp/lcov.info" "$tmp/baseline" 2>&1 || true; }
has() { # name needle text
  if printf '%s' "$3" | grep -Fq -- "$2"; then echo "ok: $1"; else echo "FAIL: $1 (no '$2' in: $3)"; fail=1; fi
}
hasnt() {
  if printf '%s' "$3" | grep -Fq -- "$2"; then echo "FAIL: $1 ('$2' in: $3)"; fail=1; else echo "ok: $1"; fi
}
o=$(out 60.00)
has "the limit is printed" "Limit: 59.50 %" "$o"
has "the distance to the limit is printed" "distance to the limit: +0.50 points" "$o"
o=$(out 60.40)
has "less than 0.2 points above the limit warns" "WARNING: the total is only +0.10 points above the limit" "$o"
has "the warning lists the files too" "uncovered lines  b.rs" "$o"
has "the warning names the arm64 difference" "arm64" "$o"
o=$(out 50)
hasnt "far above the limit does not warn" "WARNING" "$o"
o=$(out 60.60)
has "below the limit names the distance" "distance to the limit: -0.10 points" "$o"
has "below the limit lists the files with the most uncovered lines" "60 uncovered lines  b.rs" "$o"
case $o in *"60 uncovered lines  b.rs"*"20 uncovered lines  a.rs"*) echo "ok: the worst file comes first" ;; *) echo "FAIL: order of the files: $o"; fail=1 ;; esac
printf 'SF:a.rs\nend_of_record\n' > "$tmp/lcov.info"
expect "an lcov file without lines is an error" 2 60
exit "$fail"
