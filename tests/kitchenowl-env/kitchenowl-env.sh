#!/bin/sh
# Helper for Shale's KitchenOwl test environment. Usage: ./kitchenowl-env.sh up | seed | down | reset | status | logs
#   up      start KitchenOwl 0.9.1, wait until it answers, make the accounts, the data and the test tokens
#   seed    run the seed again against the running stack: it adds what is missing and makes the test tokens anew
#   down    stop and remove the container and the tokens file (the data stays in the volume)
#   reset   down, and delete the volume too (the next up seeds everything again)
#   status  show the container
#   logs    follow the container's log
# up, seed, down and reset take the machine-wide lock of the podman stacks (tests/env-lock.sh, DEV-034), and up the time limit of
# tests/env-up.sh (DEV-095, SHALE_ENV_UP_TIMEOUT, 180 s by default for starting the container). The first start makes the database;
# the script waits for it apart from that limit (SHALE_KITCHENOWL_ENV_WAIT, 120 s).
# SHALE_KITCHENOWL_ENV_COMPOSE overrides the compose command, e.g. "docker compose".
set -eu
cd "$(dirname "$0")"
PORT=18145
WORK=.work
URL="http://127.0.0.1:$PORT"

if [ -n "${SHALE_KITCHENOWL_ENV_COMPOSE:-}" ]; then
  COMPOSE=$SHALE_KITCHENOWL_ENV_COMPOSE
elif command -v podman-compose >/dev/null 2>&1; then
  COMPOSE=podman-compose
elif command -v docker >/dev/null 2>&1; then
  COMPOSE="docker compose"
else
  echo "neither podman-compose nor docker compose was found" >&2
  exit 1
fi

# waits until the server answers its health check; gives up after $1 seconds
wait_for_kitchenowl() { # seconds
  i=0
  while [ "$i" -lt "$1" ]; do
    body=$(curl -s --max-time 10 "$URL/api/health/8M4F88S8ooi4sMbLBfkkV7ctWwgibW6V" 2>/dev/null || true)
    case $body in *'"msg":"OK"'* | *'"msg": "OK"'*) return 0 ;; esac
    i=$((i + 1))
    sleep 1
  done
  return 1
}

# the accounts, the data and the tokens
seed() {
  mkdir -p "$WORK"
  python3 seed_kitchenowl.py "$URL" "$WORK/tokens.env"
}

# no container started below may keep the lock's file descriptor (7): a daemon that outlived the script would hold the lock
case "${1:-}" in up|seed|down|reset) . ../env-lock.sh; . ../env-up.sh; shale_env_lock ;; esac

# the compose command may have two words
# shellcheck disable=SC2086
case "${1:-}" in
  up)
    shale_env_limited "${COMPOSE%% *}" shale-kitchenowl-env $COMPOSE -f compose.yaml up -d 7>&-
    wait_for_kitchenowl "${SHALE_KITCHENOWL_ENV_WAIT:-120}" || { echo "KitchenOwl did not answer on 127.0.0.1:$PORT in time (see: $0 logs)" >&2; exit 1; }
    seed
    echo "KitchenOwl test environment is up on $URL. See tests/kitchenowl-env/README.md for the accounts."
    ;;
  seed)
    wait_for_kitchenowl 30 || { echo "KitchenOwl does not answer on 127.0.0.1:$PORT: start it with '$0 up'" >&2; exit 1; }
    seed
    ;;
  down) $COMPOSE -f compose.yaml down 7>&-; rm -rf "$WORK" ;;
  reset)
    $COMPOSE -f compose.yaml down -v 7>&-
    # podman-compose can make a volume with an explicit name without the project's label, which `down -v` then leaves
    "${COMPOSE%%[- ]*}" volume rm -f shale-kitchenowl-env-data 7>&- >/dev/null 2>&1 || true
    rm -rf "$WORK"
    ;;
  status) $COMPOSE -f compose.yaml ps ;;
  logs) $COMPOSE -f compose.yaml logs -f ;;
  *)
    echo "usage: $0 up | seed | down | reset | status | logs" >&2
    exit 2
    ;;
esac
