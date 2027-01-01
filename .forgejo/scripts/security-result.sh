#!/bin/sh
# The two decisions of .forgejo/workflows/security.yml (spec BUILD-009, BUILD-021). Whatever is empty
# or unexpected fails: it is never read as a clean run.
#
#   security-result.sh audit <exit status of cargo audit> <its --json output>
#       prints the outputs of the job `audit`: status=1 when a vulnerability is listed, else status=0,
#       and json=<the output, gzipped, in base64>. Fails, and prints no output, when cargo audit did
#       not run to its end. A finding is not a failure here: Forgejo likely hands on no outputs of a
#       failed job, and the job `report` needs them.
#   security-result.sh verdict
#       fails the run. Reads AUDIT_RESULT, AUDIT_STATUS, AUDIT_HAS_RESULT and REPORT_RESULT.
set -u
fail() {
  echo "::error::$1" >&2
  exit 1
}

case "${1:-}" in
  audit)
    status=${2:-}
    json=${3:-}
    case "$status" in
      0 | 1) ;;
      *) fail "cargo audit did not run to its end (exit status '$status')" ;;
    esac
    # -s: an empty file is an array of nothing, which is refused like any other wrong shape
    count=$(jq -s 'if length == 1 and (.[0].vulnerabilities.list | type == "array") then .[0].vulnerabilities.list | length else error("not a result") end' "$json" 2>/dev/null) ||
      fail "cargo audit wrote no result (exit status $status)"
    found=1
    if [ "$count" = 0 ]; then
      [ "$status" = 0 ] || fail "cargo audit exited with $status and lists no vulnerability"
      found=0
    fi
    packed=$(gzip -9c "$json" | base64 | tr -d '\n')
    [ -n "$packed" ] || fail "the result of cargo audit could not be packed"
    printf 'status=%s\njson=%s\n' "$found" "$packed"
    ;;
  verdict)
    [ "${AUDIT_RESULT:-}" = success ] || fail "the job audit did not succeed (${AUDIT_RESULT:-no result}): the dependencies were not audited"
    [ "${AUDIT_HAS_RESULT:-}" = true ] || fail "the job audit handed on no result"
    case "${AUDIT_STATUS:-}" in
      0) ;;
      1) fail "cargo audit found a vulnerability (see the issues labelled security on GitHub; the job report: ${REPORT_RESULT:-no result})" ;;
      *) fail "the job audit handed on an unexpected status ('${AUDIT_STATUS:-}')" ;;
    esac
    [ "${REPORT_RESULT:-}" = success ] || fail "the findings were not reported (the job report: ${REPORT_RESULT:-no result})"
    echo "No vulnerability, and the findings are reported."
    ;;
  *) fail "usage: security-result.sh audit <status> <json> | verdict" ;;
esac
