#!/bin/sh
# Helper for Shale's Paperless-ngx test environment (DMS-006). Usage: ./paperless-env.sh up [office] | seed | down | reset | status | logs
#   up      start Paperless-ngx 3.x with Valkey (SQLite, OCR off), wait until the API answers, seed the documents (DMS-007)
#   up office  the same with Tika and Gotenberg too (DMS-008: about 2 GB more images, for Office uploads; opt-in, never in the env-test run)
#   seed    run the seed again against the running stack: it adds what is missing and changes nothing else
#   down    stop and remove the containers (the documents stay in the volumes)
#   reset   down, and delete the volumes too (the next up seeds everything again)
#   status  show the containers
#   logs    follow the containers' logs
# up, seed, down and reset take the machine-wide lock of the podman stacks (tests/env-lock.sh, DEV-034), and up the time limit of
# tests/env-up.sh (DEV-095, SHALE_ENV_UP_TIMEOUT, 180 s by default: the first start with the images already pulled needs about that;
# set it higher on a cold machine). SHALE_PAPERLESS_ENV_COMPOSE overrides the compose command, e.g. "docker compose".
set -eu
cd "$(dirname "$0")"
PORT=18100

if [ -n "${SHALE_PAPERLESS_ENV_COMPOSE:-}" ]; then
  COMPOSE=$SHALE_PAPERLESS_ENV_COMPOSE
elif command -v podman-compose >/dev/null 2>&1; then
  COMPOSE=podman-compose
elif command -v docker >/dev/null 2>&1; then
  COMPOSE="docker compose"
else
  echo "neither podman-compose nor docker compose was found" >&2
  exit 1
fi

# waits until the API answers (401 or 403 without a sign-in is an answer: Django is up; /api/ itself only redirects); gives up after $1 seconds.
# The first start runs the migrations and takes a minute or two.
wait_for_api() { # seconds
  i=0
  while [ "$i" -lt "$1" ]; do
    code=$(curl -s -o /dev/null -w '%{http_code}' --max-time 5 -H 'Accept: application/json; version=10' "http://127.0.0.1:$PORT/api/documents/?page_size=1" 2>/dev/null || true)
    case "$code" in 200|401|403) return 0 ;; esac
    i=$((i + 3))
    sleep 3
  done
  return 1
}

# no container started below may keep the lock's file descriptor (7): a daemon that outlived the script would hold the lock
case "${1:-}" in up|seed|down|reset) . ../env-lock.sh; . ../env-up.sh; shale_env_lock ;; esac

# down, reset and status always name the profile `office`: they also handle the Tika and Gotenberg containers of an earlier `up office`
case "${1:-}" in
  up)
    # shellcheck disable=SC2086 # COMPOSE is a command and its words
    if [ "${2:-}" = office ]; then
      PAPERLESS_ENV_OFFICE=1
      export PAPERLESS_ENV_OFFICE
      shale_env_limited "${COMPOSE%% *}" shale-paperless-env $COMPOSE --profile office -f compose.yaml up -d 7>&-
    else
      shale_env_limited "${COMPOSE%% *}" shale-paperless-env $COMPOSE -f compose.yaml up -d 7>&-
    fi
    wait_for_api 300 || { echo "Paperless-ngx did not answer on 127.0.0.1:$PORT within 300 s (see: $0 logs)" >&2; exit 1; }
    python3 seed_paperless.py "http://127.0.0.1:$PORT"
    echo "Paperless-ngx test environment is up on http://127.0.0.1:$PORT. See tests/paperless-env/README.md for the account."
    ;;
  seed)
    wait_for_api 30 || { echo "Paperless-ngx does not answer on 127.0.0.1:$PORT: start it with '$0 up'" >&2; exit 1; }
    python3 seed_paperless.py "http://127.0.0.1:$PORT"
    ;;
  # shellcheck disable=SC2086
  down) $COMPOSE --profile office -f compose.yaml down 7>&- ;;
  reset) $COMPOSE --profile office -f compose.yaml down -v 7>&- ;;
  status) $COMPOSE --profile office -f compose.yaml ps ;;
  logs) $COMPOSE --profile office -f compose.yaml logs -f ;;
  *)
    echo "usage: $0 up [office] | seed | down | reset | status | logs" >&2
    exit 2
    ;;
esac
