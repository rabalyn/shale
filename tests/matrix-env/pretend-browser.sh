#!/bin/sh
# The pretend browser of the Matrix test stack (DEV-177, #1349). The fence of the UI tests has no browser: Shale starts `xdg-open <address>` for
# its sign-in (src/opener.rs), and this script, mounted as /usr/local/bin/xdg-open, does what a person's browser does with that address: it
# follows the redirects with curl and a cookie jar, picks the account on the pretend provider's page (seed/provider.py) and ends at the answer
# of Shale on this computer (http://127.0.0.1:<port>/?...), which it fetches like a browser so that Shale's listener gets it.
#
# Usage: pretend-browser.sh <address>      (exactly one)
# It refuses every address that is not of the stack: the host must be one of SHALE_MATRIX_PRETEND_HOSTS (default `matrix.shale.test`), on the
# first address and on every redirect; the only other place it goes to is the loopback answer of Shale (127.0.0.1 or localhost), once, at the end.
# Environment:
#   SHALE_MATRIX_PRETEND_USER    the local part of the account it picks (default `anna`)
#   SHALE_MATRIX_PRETEND_CA      the stack's CA file (default /certs/matrix/ca.crt)
#   SHALE_MATRIX_PRETEND_HOSTS   the host names of the stack (default `matrix.shale.test`)
#   SHALE_MATRIX_PRETEND_LOCAL   `1`: the stack's names are on this computer's 127.0.0.1 (a run on the host, a test): curl --connect-to
# Exit: 0 Shale's listener took the answer, 1 the sign-in did not end (the message names a host and a path, never a query), 2 a refused address
# or a wrong call. It prints nothing on success.
set -eu

user=${SHALE_MATRIX_PRETEND_USER:-anna}
ca=${SHALE_MATRIX_PRETEND_CA:-/certs/matrix/ca.crt}
hosts=${SHALE_MATRIX_PRETEND_HOSTS:-matrix.shale.test}
max_pages=30
[ -f "$ca" ] || ca=

die() { echo "pretend-browser: $*" >&2; exit "${2:-1}"; }

[ $# -eq 1 ] || die "usage: $0 <address>" 2
case $user in '' | *[!a-z0-9._-]*) die "SHALE_MATRIX_PRETEND_USER is not a local part" 2 ;; esac

# host_of <address>: the host of an http(s) address, empty when it is none (a user name in it, no host, another scheme)
host_of() {
  case $1 in
    http://* | https://*) ;;
    *) return 0 ;;
  esac
  rest=${1#*://}
  auth=${rest%%[/?#]*}
  case $auth in *@* | *\[* | '') return 0 ;; esac
  printf '%s\n' "${auth%%:*}" | tr '[:upper:]' '[:lower:]'
}

# where <address>: host and path for a message
where() { printf '%s%s' "$(host_of "$1")" "$(printf '%s' "${1#*://}" | sed -e 's/^[^/?#]*//' -e 's/[?#].*//')"; }

is_loopback() { case $1 in 127.0.0.1 | localhost) return 0 ;; *) return 1 ;; esac; }

is_stack_host() {
  for h in $hosts; do [ "$1" = "$h" ] && return 0; done
  return 1
}

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT HUP INT TERM
umask 077

# fetch <address>: one GET with the cookie jar, no redirect followed; sets status and location, the page is $tmp/body
fetch() {
  set -- "$1"
  connect=
  if [ "${SHALE_MATRIX_PRETEND_LOCAL:-}" = 1 ] && is_stack_host "$(host_of "$1")"; then connect="$(host_of "$1")::127.0.0.1:"; fi
  # shellcheck disable=SC2086 # --connect-to and its value are two words, or none
  curl -sS --max-time 30 --proto '=http,https' --proto-redir '=http,https' -A "Mozilla/5.0 (X11; Linux x86_64) Shale-test" \
    ${SHALE_MATRIX_PRETEND_LOCAL:+${connect:+--connect-to "$connect"}} \
    ${ca:+--cacert "$ca"} -b "$tmp/jar" -c "$tmp/jar" -D "$tmp/head" -o "$tmp/body" "$1" || die "curl failed at $(where "$1")"
  status=$(sed -n 's/^HTTP\/[0-9.]* \([0-9][0-9][0-9]\).*/\1/p' "$tmp/head" | tail -n 1)
  location=$(sed -n 's/^[Ll][Oo][Cc][Aa][Tt][Ii][Oo][Nn]: *//p' "$tmp/head" | tail -n 1 | tr -d '\r')
}

# absolute <base> <location>: the address a Location names
absolute() {
  case $2 in
    http://* | https://*) printf '%s\n' "$2" ;;
    /*) printf '%s%s\n' "$(printf '%s' "$1" | sed -E 's#^([a-z]+://[^/?#]+).*#\1#')" "$2" ;;
    *) die "a redirect to a relative address at $(where "$1")" ;;
  esac
}

# answer <address>: the answer for Shale: a browser opens it and Shale's listener replies; the end of the sign-in
answer() {
  fetch "$1"
  [ "$status" = 200 ] || die "the listener on this computer answered ${status:-nothing}"
  exit 0
}

# hrefs: every link of the page, one a line, HTML escapes undone
hrefs() { grep -o 'href="[^"]*"' "$tmp/body" | sed -e 's/^href="//' -e 's/"$//' -e 's/&amp;/\&/g'; }

url=$1
h=$(host_of "$url")
[ -n "$h" ] && is_stack_host "$h" || die "refused: $(where "$url") is not an address of the Matrix test stack" 2

i=0
while [ "$i" -lt "$max_pages" ]; do
  i=$((i + 1))
  fetch "$url"
  case $status in
    30[1278])
      [ -n "$location" ] || die "a redirect without a place at $(where "$url")"
      next=$(absolute "$url" "$location")
      nh=$(host_of "$next")
      if is_loopback "$nh"; then answer "$next"; fi
      is_stack_host "$nh" || die "refused: a redirect to $(where "$next"), which is not of the Matrix test stack" 2
      url=$next
      ;;
    200)
      # the account chooser of the pretend provider, or the confirmation page of Synapse (no password is typed anywhere)
      next=$(hrefs | grep -E "[?&]user=$user(&|\$)" | head -n 1)
      [ -n "$next" ] || next=$(hrefs | grep 'loginToken=' | head -n 1)
      [ -n "$next" ] || die "no way forward at $(where "$url") (the account $user is not offered)"
      next=$(absolute "$url" "$next")
      nh=$(host_of "$next")
      if is_loopback "$nh"; then answer "$next"; fi
      is_stack_host "$nh" || die "refused: a link to $(where "$next"), which is not of the Matrix test stack" 2
      url=$next
      ;;
    *) die "${status:-no answer} at $(where "$url")" ;;
  esac
done
die "no end after $max_pages pages, the last was $(where "$url")"
