#!/bin/bash
# Diff coverage, a REPORT only (DEV-098, #882): lists the lines a change added or changed in `src/**/*.rs` that the tests never ran.
#   scripts/diff-coverage.sh <lcov-file> <base> [<head>]
# It reads the lcov file of a test run of <head> (`cargo llvm-cov nextest --lcov --output-path …`; default head HEAD) and
# `git diff -U0 -M <base> <head> -- 'src/*.rs'`, and prints per file the new or changed lines whose line has a `DA:<line>,0`
# record. Lines lcov has no record for (comments, blank lines, signatures, `use`) are not code that can run and are not
# listed; a changed file that lcov does not list at all is named separately ("no coverage data"). The path of a file in the
# lcov file may be absolute: it matches when it equals the diff's path or ends with `/<path>`. Deleted files and pure
# renames add no lines. It never fails because of what it finds: the exit status is 0 (2 for a bad call or an unreadable
# diff or lcov file), so a caller can run it as a report step. `land.sh --coverage-report` does.
set -u
if [ $# -lt 2 ] || [ $# -gt 3 ]; then
  echo "usage: scripts/diff-coverage.sh <lcov-file> <base> [<head>]" >&2
  exit 2
fi
LCOV=$1
BASE=$2
HEAD=${3:-HEAD}
[ -r "$LCOV" ] || { echo "diff-coverage: cannot read $LCOV" >&2; exit 2; }
DIFF=$(mktemp "${TMPDIR:-/tmp}/diff-coverage-XXXXXX") || exit 2
trap 'rm -f "$DIFF"' EXIT
git diff -U0 --no-color -M "$BASE" "$HEAD" -- 'src/*.rs' > "$DIFF" || { echo "diff-coverage: git diff $BASE $HEAD failed" >&2; exit 2; }

awk '
  function flush_range(   s) {
    if (rs == "") return
    s = (rs == re) ? rs : rs "-" re
    out = (out == "" ? s : out ", " s)
    rs = ""
  }
  FNR == NR {
    if ($0 ~ /^\+\+\+ /) {
      cur = ""
      if ($0 ~ /^\+\+\+ b\//) {
        cur = substr($0, 7)
        if (!(cur in known)) { known[cur] = 1; order[++nf] = cur }
      }
    } else if (cur != "" && $0 ~ /^@@ /) {
      if (match($0, /\+[0-9]+(,[0-9]+)?/)) {
        spec = substr($0, RSTART + 1, RLENGTH - 1)
        n = split(spec, p, ",")
        c = p[1] + 0; d = (n > 1) ? p[2] + 0 : 1
        for (l = c; l < c + d; l++) chg[cur, l] = 1
      }
    }
    next
  }
  /^SF:/ {
    path = substr($0, 4); cur = ""
    for (i = 1; i <= nf; i++) {
      f = order[i]
      if (path == f || (length(path) > length(f) && substr(path, length(path) - length(f)) == "/" f)) { cur = f; listed[f] = 1; break }
    }
    next
  }
  /^DA:/ && cur != "" {
    split(substr($0, 4), da, ",")
    l = da[1] + 0; h = da[2] + 0
    if ((cur, l) in chg) {
      if (!((cur, l) in hit)) measured[cur]++
      if (!((cur, l) in hit) || h > hit[cur, l]) hit[cur, l] = h
      if (l > maxl[cur]) maxl[cur] = l
    }
    next
  }
  END {
    for (i = 1; i <= nf; i++) {
      f = order[i]
      if (!(f in listed)) { nodata = (nodata == "" ? f : nodata ", " f); continue }
      m = measured[f] + 0; u = 0; out = ""; rs = ""
      for (l = 1; l <= maxl[f]; l++) {
        if (!((f, l) in hit)) continue
        if (hit[f, l] == 0) {
          u++
          if (rs == "") { rs = l; re = l } else if (l == re + 1) re = l; else { flush_range(); rs = l; re = l }
        } else flush_range()
      }
      flush_range()
      tm += m; tu += u
      if (u > 0) lines[++nl] = f ": " out " (" u " of " m ")"
    }
    printf "diff coverage (a report, it never fails): %d of %d new or changed measured lines in src/ were not run by the tests\n", tu, tm
    for (i = 1; i <= nl; i++) print "  " lines[i]
    if (nodata != "") print "  no coverage data (not in the lcov file: test-only, not compiled or not instrumented): " nodata
  }
' "$DIFF" "$LCOV"
exit 0
