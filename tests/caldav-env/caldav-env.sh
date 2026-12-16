#!/bin/sh
# Helper for Shale's CalDAV test environment. Usage: ./caldav-env.sh up | down | reset | status | logs | change-event <calendar> <title> <new title>
#   up      make the certificates (first time), start the containers, wait until they answer
#   down    stop and remove the containers (the calendars stay in the volume)
#   reset   down, and delete the volume too (the next up seeds the calendars again)
#   status  show the containers
#   logs    follow the containers' logs
#   change-event <calendar> <title> <new title>   what another CalDAV client does (DEV-107, #961): the event of <calendar> (work, private
#           or moves) titled exactly <title> gets the title <new title> on the server, with a PUT that holds its current ETag, so Shale's
#           copy is now out of date (a conflict, CAL-004). The titles hold letters, digits, space and . : _ - only. Exit 1 when the stack
#           is not up, no event has that title, or the server refuses. The UI test runner calls it for a scenario's `server` key (DEV-106).
# up, down, reset and change-event take the machine-wide lock of the podman stacks (tests/env-lock.sh, DEV-034): two checkouts take turns.
# SHALE_CALDAV_ENV_COMPOSE overrides the compose command, e.g. SHALE_CALDAV_ENV_COMPOSE="docker compose".
set -eu
cd "$(dirname "$0")"

if [ -n "${SHALE_CALDAV_ENV_COMPOSE:-}" ]; then
  COMPOSE=$SHALE_CALDAV_ENV_COMPOSE
elif command -v podman-compose >/dev/null 2>&1; then
  COMPOSE=podman-compose
elif command -v docker >/dev/null 2>&1; then
  COMPOSE="docker compose"
else
  echo "neither podman-compose nor docker compose was found" >&2
  exit 1
fi

# A second copy for the large seeding of the memory measurement (#1448): SHALE_CALDAV_ENV_PROJECT (default shale-caldav-env, must begin with shale-caldav-:
# `reset` deletes the project's volume), SHALE_CALDAV_ENV_PORT (published on 127.0.0.1, default 15232) and SHALE_CALDAV_ENV_DATA (an absolute folder on disk
# for /data instead of the volume). Without them nothing differs from before. `change-event` has its own SHALE_CALDAV_ENV_URL for a copy.
PROJECT=${SHALE_CALDAV_ENV_PROJECT:-shale-caldav-env}
case $PROJECT in
  *[!a-z0-9_-]*) echo "SHALE_CALDAV_ENV_PROJECT must be lower case letters, digits, - and _" >&2; exit 2 ;;
  shale-caldav-?*) ;;
  *) echo "SHALE_CALDAV_ENV_PROJECT must begin with shale-caldav- (reset deletes the project's volume)" >&2; exit 2 ;;
esac
PORT=${SHALE_CALDAV_ENV_PORT:-15232}
case $PORT in '' | *[!0-9]*) echo "SHALE_CALDAV_ENV_PORT must be a port number" >&2; exit 2 ;; esac
case ${SHALE_CALDAV_ENV_DATA:-/} in /*) ;; *) echo "SHALE_CALDAV_ENV_DATA must be an absolute path" >&2; exit 2 ;; esac
export SHALE_CALDAV_ENV_PROJECT=$PROJECT SHALE_CALDAV_ENV_PORT=$PORT
[ -z "${SHALE_CALDAV_ENV_DATA:-}" ] || export SHALE_CALDAV_ENV_DATA

wait_for() { # host port seconds
  i=0
  while [ "$i" -lt "$3" ]; do
    if (exec 3<>"/dev/tcp/$1/$2") 2>/dev/null; then return 0; fi
    if command -v nc >/dev/null 2>&1 && nc -z "$1" "$2" 2>/dev/null; then return 0; fi
    i=$((i + 1))
    sleep 1
  done
  return 1
}

# no container started below may keep the lock's file descriptor (7): a daemon that outlived the script would hold the lock
case "${1:-}" in up|down|reset|change-event) . ../env-lock.sh; . ../env-up.sh; shale_env_lock ;; esac

case "${1:-}" in
  up)
    ./setup-certs.sh
    # shellcheck disable=SC2086 # COMPOSE is a command and its words
    shale_env_limited "${COMPOSE%% *}" "$PROJECT" $COMPOSE -p "$PROJECT" -f compose.yaml up -d 7>&-
    wait_for 127.0.0.1 "$PORT" 90 || { echo "Radicale did not come up on 127.0.0.1:$PORT (see: $0 logs)" >&2; exit 1; }
    echo "CalDAV test environment is up. See tests/caldav-env/README.md for the account."
    ;;
  down) $COMPOSE -p "$PROJECT" -f compose.yaml down 7>&- ;;
  reset) $COMPOSE -p "$PROJECT" -f compose.yaml down -v 7>&- ;;
  change-event)
    [ $# -eq 4 ] || { echo "usage: $0 change-event <calendar> <title> <new title>" >&2; exit 2; }
    cal=$2 old=$3 new=$4
    case $cal in work | private | moves) ;; *) echo "change-event: the calendar is work, private or moves, not '$cal'" >&2; exit 2 ;; esac
    for title in "$old" "$new"; do
      case $title in
        '' | *[!A-Za-z0-9\ .:_-]*) echo "change-event: a title holds letters, digits, space and . : _ - only, and is not empty: '$title'" >&2; exit 2 ;;
      esac
    done
    ca=${SHALE_CALDAV_ENV_CA:-certs/ca.crt}
    [ -f "$ca" ] || { echo "change-event: no certificate authority at $ca (is the stack up?)" >&2; exit 1; }
    base=${SHALE_CALDAV_ENV_URL:-https://localhost:$PORT}
    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    dav() { curl -q -sS --cacert "$ca" -u shale:shale-test-pw "$@"; }
    query="<?xml version=\"1.0\"?><C:calendar-query xmlns:D=\"DAV:\" xmlns:C=\"urn:ietf:params:xml:ns:caldav\"><D:prop><D:getetag/></D:prop><C:filter><C:comp-filter name=\"VCALENDAR\"><C:comp-filter name=\"VEVENT\"><C:prop-filter name=\"SUMMARY\"><C:text-match collation=\"i;octet\">$old</C:text-match></C:prop-filter></C:comp-filter></C:comp-filter></C:filter></C:calendar-query>"
    dav -X REPORT -H 'Depth: 1' -H 'Content-Type: application/xml' --data "$query" "$base/shale/$cal/" >"$work/found" || { echo "change-event: the server does not answer at $base" >&2; exit 1; }
    # the addresses of the events whose title contains <title>; the one whose title is exactly <title> is changed
    for href in $(grep -o '<[^>]*href>[^<]*\.ics' "$work/found" | sed 's/.*>//'); do
      dav -D "$work/headers" -o "$work/event" "$base$href" || continue
      tr -d '\r' <"$work/event" >"$work/plain"
      grep -qx "SUMMARY:$old" "$work/plain" || continue
      etag=$(sed -n 's/^[Ee][Tt][Aa][Gg]: *//p' "$work/headers" | tr -d '\r')
      sed "s/^SUMMARY:.*/SUMMARY:$new/" "$work/plain" | awk '{ printf "%s\r\n", $0 }' >"$work/changed"
      code=$(dav -o "$work/answer" -w '%{http_code}' -X PUT -H "If-Match: $etag" -H 'Content-Type: text/calendar; charset=utf-8' --data-binary "@$work/changed" "$base$href") || code=000
      case $code in
        2??) echo "changed the event $href of $cal: '$old' is now '$new' on the server"; exit 0 ;;
        *) echo "change-event: the server answered $code to the change of $href" >&2; exit 1 ;;
      esac
    done
    echo "change-event: no event titled '$old' in $cal" >&2
    exit 1
    ;;
  status) $COMPOSE -p "$PROJECT" -f compose.yaml ps ;;
  logs) $COMPOSE -p "$PROJECT" -f compose.yaml logs -f ;;
  *)
    echo "usage: $0 up | down | reset | status | logs | change-event <calendar> <title> <new title>" >&2
    exit 2
    ;;
esac
