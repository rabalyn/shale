#!/bin/sh
# Tests .forgejo/scripts/security-result.sh (spec BUILD-009, BUILD-021) with made-up output of
# `cargo audit --json`. Needs jq.
#   sh .forgejo/scripts/test-security-result.sh
set -u
SCRIPT="$(cd "$(dirname "$0")" && pwd)/security-result.sh"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
FAILED=0
N=0

check() { # check <name> <wanted exit: 0|1> <got exit> <text that must be in the output> <output>
  N=$((N + 1))
  got=0
  [ "$3" = 0 ] || got=1
  case "$5" in
    *"$4"*) [ "$got" = "$2" ] && { echo "ok $N - $1"; return; } ;;
  esac
  echo "not ok $N - $1 (exit $3): $5"
  FAILED=1
}

echo '{"vulnerabilities":{"count":0,"list":[]},"warnings":{"unmaintained":[{"kind":"unmaintained"}]}}' >"$TMP/clean.json"
echo '{"vulnerabilities":{"count":1,"list":[{"advisory":{"id":"RUSTSEC-0000-0000"}}]},"warnings":{}}' >"$TMP/found.json"
: >"$TMP/empty.json"
echo 'error: the database could not be fetched' >"$TMP/broken.json"
echo '{"error":"no list"}' >"$TMP/other.json"

audit_case() { # audit_case <name> <wanted exit> <status> <file> <text>
  out=$(sh "$SCRIPT" audit "$3" "$TMP/$4" 2>&1)
  check "$1" "$2" "$?" "$5" "$out"
}
audit_case "warnings alone" 0 0 clean.json "status=0"
audit_case "a vulnerability is handed on, the job stays green" 0 1 found.json "status=1"
audit_case "a listed vulnerability counts whatever the exit status says" 0 0 found.json "status=1"
audit_case "no output" 1 1 empty.json "wrote no result"
audit_case "no output and exit 0" 1 0 empty.json "wrote no result"
audit_case "text instead of JSON" 1 1 broken.json "wrote no result"
audit_case "JSON of another shape" 1 0 other.json "wrote no result"
audit_case "a missing file" 1 0 none.json "wrote no result"
audit_case "exit 1 without a vulnerability" 1 1 clean.json "lists no vulnerability"
audit_case "another exit status" 1 2 clean.json "did not run to its end"
audit_case "no exit status" 1 "" clean.json "did not run to its end"

# the result that is handed on is the output itself
sh "$SCRIPT" audit 1 "$TMP/found.json" | sed -n 's/^json=//p' | base64 -d | gzip -dc >"$TMP/back.json"
cmp -s "$TMP/found.json" "$TMP/back.json"
check "the result unpacks to the output" 0 "$?" "" ""
out=$(sh "$SCRIPT" audit 1 "$TMP/broken.json" 2>/dev/null)
check "a broken run hands on nothing" 1 "$?" "" "$out"
[ -z "$out" ] || { echo "not ok - a broken run printed an output: $out"; FAILED=1; }

verdict_case() { # verdict_case <name> <wanted exit> <audit> <status> <has result> <report> <text>
  out=$(AUDIT_RESULT="$3" AUDIT_STATUS="$4" AUDIT_HAS_RESULT="$5" REPORT_RESULT="$6" sh "$SCRIPT" verdict 2>&1)
  check "$1" "$2" "$?" "$7" "$out"
}
verdict_case "no vulnerability, reported" 0 success 0 true success "No vulnerability"
verdict_case "a vulnerability" 1 success 1 true success "found a vulnerability"
verdict_case "a vulnerability that was not reported" 1 success 1 true failure "the job report: failure"
verdict_case "the report failed" 1 success 0 true failure "were not reported"
verdict_case "the report was skipped" 1 success 0 true skipped "were not reported"
verdict_case "no report result" 1 success 0 true "" "were not reported"
verdict_case "the audit failed" 1 failure "" false skipped "did not succeed"
verdict_case "the audit was cancelled" 1 cancelled 0 true success "did not succeed"
verdict_case "no audit result" 1 "" 0 true success "did not succeed"
verdict_case "nothing handed on" 1 success "" false skipped "handed on no result"
verdict_case "an empty flag" 1 success 0 "" success "handed on no result"
verdict_case "no status" 1 success "" true success "unexpected status"
verdict_case "an unexpected status" 1 success 2 true success "unexpected status"

out=$(sh "$SCRIPT" 2>&1)
check "without a mode" 1 "$?" "usage:" "$out"

exit "$FAILED"
