#!/bin/sh
# Helper for Shale's Immich test environment. Usage: ./immich-env.sh up | seed | down | reset | status | logs
#   up      start Immich 4.0 with PostgreSQL and Valkey, wait until it answers, upload the pictures and make the test keys
#   seed    run the seed again against the running stack: it adds what is missing and makes the test keys anew
#   down    stop and remove the containers and the tokens file (the pictures stay in the volumes)
#   reset   down, and delete the volumes too (the next up seeds everything again)
#   status  show the containers
#   logs    follow the containers' logs
# up, seed, down and reset take the machine-wide lock of the podman stacks (tests/env-lock.sh, DEV-034), and up the time limit of
# tests/env-up.sh (DEV-095, SHALE_ENV_UP_TIMEOUT, 180 s by default for starting the containers). The first start makes the database,
# which takes a while; the script waits for it apart from that limit (SHALE_IMMICH_ENV_WAIT, 600 s).
# SHALE_IMMICH_ENV_COMPOSE overrides the compose command, e.g. "docker compose".
set -eu
cd "$(dirname "$0")"
PORT=18130
WORK=.work
URL="http://127.0.0.1:$PORT"

if [ -n "${SHALE_IMMICH_ENV_COMPOSE:-}" ]; then
  COMPOSE=$SHALE_IMMICH_ENV_COMPOSE
elif command -v podman-compose >/dev/null 2>&1; then
  COMPOSE=podman-compose
elif command -v docker >/dev/null 2>&1; then
  COMPOSE="docker compose"
else
  echo "neither podman-compose nor docker compose was found" >&2
  exit 1
fi

# waits until the server answers its ping; gives up after $1 seconds
wait_for_immich() { # seconds
  i=0
  while [ "$i" -lt "$1" ]; do
    code=$(curl -s -o /dev/null -w '%{http_code}' --max-time 10 "$URL/api/server/ping" 2>/dev/null || true)
    [ "$code" = 200 ] && return 0
    i=$((i + 3))
    sleep 3
  done
  return 1
}

# the pictures and the keys; it waits until the server has read the pictures and made their small copies
seed() {
  mkdir -p "$WORK"
  python3 seed_immich.py "$URL" fixtures "$WORK/tokens.env"
}

# no container started below may keep the lock's file descriptor (7): a daemon that outlived the script would hold the lock
case "${1:-}" in up|seed|down|reset) . ../env-lock.sh; . ../env-up.sh; shale_env_lock ;; esac

case "${1:-}" in
  up)
    # shellcheck disable=SC2086
    shale_env_limited "${COMPOSE%% *}" shale-immich-env $COMPOSE -f compose.yaml up -d 7>&-
    wait_for_immich "${SHALE_IMMICH_ENV_WAIT:-600}" || { echo "Immich did not answer on 127.0.0.1:$PORT in time (see: $0 logs)" >&2; exit 1; }
    seed
    echo "Immich test environment is up on $URL. See tests/immich-env/README.md for the accounts."
    ;;
  seed)
    wait_for_immich 30 || { echo "Immich does not answer on 127.0.0.1:$PORT: start it with '$0 up'" >&2; exit 1; }
    seed
    ;;
  # shellcheck disable=SC2086
  down) $COMPOSE -f compose.yaml down 7>&-; rm -rf "$WORK" ;;
  reset)
    # shellcheck disable=SC2086
    $COMPOSE -f compose.yaml down -v 7>&-
    # podman-compose makes the volume of the pictures without the project's label, and `down -v` removes only those with it
    "${COMPOSE%%[- ]*}" volume rm -f shale-immich-env-data 7>&- >/dev/null 2>&1 || true
    rm -rf "$WORK"
    ;;
  # shellcheck disable=SC2086
  status) $COMPOSE -f compose.yaml ps ;;
  # shellcheck disable=SC2086
  logs) $COMPOSE -f compose.yaml logs -f ;;
  *)
    echo "usage: $0 up | seed | down | reset | status | logs" >&2
    exit 2
    ;;
esac
