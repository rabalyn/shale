#!/bin/sh
# Helper for Shale's NetBox test environment. Usage: ./netbox-env.sh up | seed | uneven | down | reset | status | logs
#   up      start NetBox 4.7 with PostgreSQL and Valkey, wait until it answers, seed the data and the tokens
#   seed    run the seed again against the running stack: it adds what is missing and makes the test tokens anew
#   uneven  add the uneven inventory of seed_uneven.py to the running stack (up does not)
#   down    stop and remove the containers and the tokens file (the data stays in the volumes)
#   reset   down, and delete the volumes too (the next up seeds everything again)
#   status  show the containers
#   logs    follow the containers' logs
# up, seed, uneven, down and reset take the machine-wide lock of the podman stacks (tests/env-lock.sh, DEV-034), and up the time limit of
# tests/env-up.sh (DEV-095, SHALE_ENV_UP_TIMEOUT, 180 s by default for starting the containers). The first start runs the database
# migrations of NetBox, which takes several minutes; the script waits for them apart from that limit (SHALE_NETBOX_ENV_WAIT, 900 s).
# SHALE_NETBOX_ENV_COMPOSE overrides the compose command, e.g. "docker compose".
set -eu
cd "$(dirname "$0")"
PORT=18120
WORK=.work
URL="http://127.0.0.1:$PORT"

if [ -n "${SHALE_NETBOX_ENV_COMPOSE:-}" ]; then
  COMPOSE=$SHALE_NETBOX_ENV_COMPOSE
elif command -v podman-compose >/dev/null 2>&1; then
  COMPOSE=podman-compose
elif command -v docker >/dev/null 2>&1; then
  COMPOSE="docker compose"
else
  echo "neither podman-compose nor docker compose was found" >&2
  exit 1
fi

# waits until the login page is served (NetBox is up and migrated); gives up after $1 seconds
wait_for_netbox() { # seconds
  i=0
  while [ "$i" -lt "$1" ]; do
    code=$(curl -s -o /dev/null -w '%{http_code}' --max-time 10 "$URL/login/" 2>/dev/null || true)
    [ "$code" = 200 ] && return 0
    i=$((i + 3))
    sleep 3
  done
  return 1
}

# the data and the tokens (python), then the one token the API cannot make: one that has run out already
seed() {
  mkdir -p "$WORK"
  python3 seed_netbox.py "$URL" "$WORK/tokens.env"
  # shellcheck disable=SC2086 # COMPOSE is a command and its words
  $COMPOSE -f compose.yaml exec -T netbox /opt/netbox/venv/bin/python /opt/netbox/netbox/manage.py shell -c \
    "import datetime; from django.utils import timezone; from users.models import Token; n = Token.objects.filter(description='shale-seed expired').update(expires=timezone.now() - datetime.timedelta(days=1)); assert n == 1, n" 7>&-
}

# no container started below may keep the lock's file descriptor (7): a daemon that outlived the script would hold the lock
case "${1:-}" in uneven|up|seed|down|reset) . ../env-lock.sh; . ../env-up.sh; shale_env_lock ;; esac

case "${1:-}" in
  up)
    # shellcheck disable=SC2086
    shale_env_limited "${COMPOSE%% *}" shale-netbox-env $COMPOSE -f compose.yaml up -d 7>&-
    wait_for_netbox "${SHALE_NETBOX_ENV_WAIT:-900}" || { echo "NetBox did not answer on 127.0.0.1:$PORT in time (see: $0 logs)" >&2; exit 1; }
    seed
    echo "NetBox test environment is up on $URL. See tests/netbox-env/README.md for the accounts."
    ;;
  seed)
    wait_for_netbox 30 || { echo "NetBox does not answer on 127.0.0.1:$PORT: start it with '$0 up'" >&2; exit 1; }
    seed
    ;;
  uneven)
    wait_for_netbox 30 || { echo "NetBox does not answer on 127.0.0.1:$PORT: start it with '$0 up'" >&2; exit 1; }
    python3 seed_uneven.py "$URL"
    ;;
  # shellcheck disable=SC2086
  down) $COMPOSE -f compose.yaml down 7>&-; rm -rf "$WORK" ;;
  # shellcheck disable=SC2086
  reset) $COMPOSE -f compose.yaml down -v 7>&-; rm -rf "$WORK" ;;
  # shellcheck disable=SC2086
  status) $COMPOSE -f compose.yaml ps ;;
  # shellcheck disable=SC2086
  logs) $COMPOSE -f compose.yaml logs -f ;;
  *)
    echo "usage: $0 up | seed | uneven | down | reset | status | logs" >&2
    exit 2
    ;;
esac
