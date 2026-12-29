#!/bin/sh
# Helper for Shale's Zammad test environment (ZAM-088). Usage: ./zammad-env.sh up | down | reset | status | tokens
#   up      fetch the official zammad-docker-compose at a pinned commit (first time), start Zammad 7.2.2 with
#           Postgres, Redis, Memcached, Elasticsearch and a mail sink, seed the fictional tickets, make the tokens
#   down    stop and remove the containers (the data stays in the volumes, the tokens stay in .work/)
#   reset   down, and delete the volumes and the tokens (the next up seeds everything again)
#   status  show the containers and whether the tokens exist (never their values)
#   tokens  print the path of the file with the tokens (.work/tokens.env, mode 600, ignored by git: ZAM-090)
# up, down and reset take the machine-wide lock of the podman stacks (tests/env-lock.sh, DEV-034).
# SHALE_ZAMMAD_ENV_COMPOSE overrides the compose command, SHALE_ZAMMAD_ENV_ENGINE (podman, docker) the engine.
# Based on dev/zammad-dev.sh of the owner's zammad-export (MIT, see LICENSE-zammad-export).
set -eu
cd "$(dirname "$0")"
HERE=$(pwd)
WORK="$HERE/.work"
[ -z "${SHALE_ZAMMAD_ENV_DIR:-}" ] || WORK="$SHALE_ZAMMAD_ENV_DIR/.work"
# zammad-docker-compose at the commit of Zammad 7.2.2
REF=b51cba16ab6d753efcb6676a30afaf97753b72cb
PORT=18095
PROJECT=shale-zammad-env
ENGINE=${SHALE_ZAMMAD_ENV_ENGINE:-podman}
# A second copy for the large seeding of the memory measurement (#1448): SHALE_ZAMMAD_ENV_PROJECT (must begin with shale-zammad-: `reset` deletes the
# project's volumes), SHALE_ZAMMAD_ENV_PORT (on 127.0.0.1) and SHALE_ZAMMAD_ENV_DIR (the folder of .work/, with the tokens and the clone of the compose
# project). Without them nothing differs from before.
PROJECT=${SHALE_ZAMMAD_ENV_PROJECT:-$PROJECT}
PORT=${SHALE_ZAMMAD_ENV_PORT:-$PORT}
case $PROJECT in
  *[!a-z0-9_-]*) echo "SHALE_ZAMMAD_ENV_PROJECT must be lower case letters, digits, - and _" >&2; exit 2 ;;
  shale-zammad-?*) ;;
  *) echo "SHALE_ZAMMAD_ENV_PROJECT must begin with shale-zammad- (reset deletes the project's volumes)" >&2; exit 2 ;;
esac
case $PORT in '' | *[!0-9]*) echo "SHALE_ZAMMAD_ENV_PORT must be a port number" >&2; exit 2 ;; esac
case ${SHALE_ZAMMAD_ENV_DIR:-/} in /*) ;; *) echo "SHALE_ZAMMAD_ENV_DIR must be an absolute path" >&2; exit 2 ;; esac

if [ -n "${SHALE_ZAMMAD_ENV_COMPOSE:-}" ]; then
  COMPOSE=$SHALE_ZAMMAD_ENV_COMPOSE
elif command -v podman-compose >/dev/null 2>&1; then
  COMPOSE=podman-compose
elif command -v docker >/dev/null 2>&1; then
  COMPOSE="docker compose"
else
  echo "neither podman-compose nor docker compose was found" >&2
  exit 1
fi

# every container started below must not keep the lock's file descriptor (7): a daemon that outlived the script would hold the lock
compose() { (cd "$WORK" && $COMPOSE -p "$PROJECT" -f compose.podman.yml "$@" </dev/null 7>&-); }
container() { printf '%s_%s_1' "$PROJECT" "$1"; }
# rails <file.rb>: runs a script in the rails container; its output is for the caller, errors are dropped
rails() {
  $ENGINE cp "$1" "$(container zammad-railsserver):/tmp/$(basename "$1")" 7>&-
  $ENGINE exec -e "ZAMMAD_FQDN=localhost:$PORT" "$(container zammad-railsserver)" bundle exec rails r "/tmp/$(basename "$1")" 2>/dev/null 7>&-
}

healthy() { # <service>
  if [ "$ENGINE" = podman ]; then
    podman healthcheck run "$(container "zammad-$1")" >/dev/null 2>&1 7>&-
  else
    [ "$($ENGINE inspect -f '{{.State.Health.Status}}' "$(container "zammad-$1")" 2>/dev/null)" = healthy ]
  fi
}

# waits until Zammad answers with its own page; gives up after $1 seconds
wait_for_zammad() {
  i=0
  while [ "$i" -lt "$1" ]; do
    if curl -fs -o /dev/null "http://127.0.0.1:$PORT/" 2>/dev/null; then return 0; fi
    i=$((i + 5))
    sleep 5
  done
  return 1
}

# the value of NAME in tokens.env (empty when missing); only used to test whether it is there, never printed
has_token() { grep -q "^$1=" "$WORK/tokens.env" 2>/dev/null; }
token_value() { sed -n "s/^$1=//p" "$WORK/tokens.env"; }

# waits until the background jobs of Zammad (search index, notifications, triggers) are through: the seed leaves
# hundreds, a new ticket would not be found by the search for minutes, and a job that runs later touches tickets
settle() {
  echo "waiting for Zammad's background jobs ..."
  i=0
  while [ "$i" -lt 120 ]; do
    due=$(rails "$HERE/jobs_due.rb" | sed -n 's/^JOBS_DUE=//p')
    [ "${due:-1}" -le 3 ] && return 0
    i=$((i + 1))
    sleep 5
  done
  echo "(the background jobs of Zammad are not through after 10 minutes; going on)" >&2
}

up() {
  python3 -c 'import yaml' 2>/dev/null || { echo "python3 with PyYAML is needed (podman-compose brings it)" >&2; exit 1; }
  mkdir -p "$WORK"
  if [ ! -d "$WORK/upstream" ]; then
    git clone -q https://github.com/zammad/zammad-docker-compose.git "$WORK/upstream"
  fi
  if [ "$(git -C "$WORK/upstream" rev-parse HEAD)" != "$REF" ]; then
    git -C "$WORK/upstream" fetch -q origin
    git -C "$WORK/upstream" checkout -q "$REF"
  fi
  python3 "$HERE/podmanize_compose.py" "$WORK/upstream/docker-compose.yml" "$WORK/compose.podman.yml"
  printf 'NGINX_EXPOSE_PORT=%s\nRESTART=no\nELASTICSEARCH_JAVA_OPTS=-Xms512m -Xmx512m\n' "$PORT" > "$WORK/.env"

  # a database of an earlier up without all the tokens would be seeded twice: start clean
  if $ENGINE volume exists "${PROJECT}_postgresql-data" 2>/dev/null && ! has_token AGENT_TOKEN; then
    echo "an earlier 'up' did not finish (data without tokens): run '$0 reset' first" >&2
    exit 1
  fi

  # podman-compose 1.x does not start services in dependency order (podmanize_compose.py removes
  # depends_on), so start them one by one: infrastructure, wait for health, Zammad.
  for s in zammad-postgresql zammad-redis zammad-memcached zammad-elasticsearch mailpit; do compose up -d "$s" >/dev/null; done
  echo "waiting for postgres/redis/memcached to become healthy ..."
  i=0
  while [ "$i" -lt 60 ]; do
    if healthy postgresql && healthy redis && healthy memcached; then break; fi
    i=$((i + 1))
    sleep 3
  done
  for s in init railsserver scheduler websocket nginx; do compose up -d "zammad-$s" >/dev/null; done

  echo "waiting for Zammad on http://127.0.0.1:$PORT ..."
  # a slow runner (ARM64, vfs storage) needs far longer than a laptop: SHALE_ZAMMAD_ENV_INIT_WAIT seconds (default 40 min)
  init_wait=${SHALE_ZAMMAD_ENV_INIT_WAIT:-2400}
  i=0
  state=""
  while [ "$((i * 5))" -lt "$init_wait" ]; do
    state=$($ENGINE inspect -f '{{.State.Status}} {{.State.ExitCode}}' "$(container zammad-init)" 2>/dev/null || true)
    if [ "$state" = "exited 0" ] && curl -fs -o /dev/null "http://127.0.0.1:$PORT/" 2>/dev/null; then break; fi
    # an init that already failed is not waited for
    case "$state" in "exited "[1-9]*) break ;; esac
    i=$((i + 1))
    sleep 5
  done
  if [ "$state" != "exited 0" ]; then
    echo "zammad-init did not finish: $state (see: $COMPOSE -p $PROJECT logs); last lines of its log:" >&2
    "$ENGINE" logs --tail 40 "$(container zammad-init)" >&2 || true
    exit 1
  fi

  # the tokens are made here, for this stack only, and stay in its folder (ZAM-090): readable by the user alone
  (umask 077; touch "$WORK/tokens.env")
  chmod 600 "$WORK/tokens.env"
  if ! has_token ADMIN_TOKEN; then
    rails "$HERE/bootstrap.rb" | grep '^ADMIN_TOKEN=' >> "$WORK/tokens.env"
    # the new user attribute is known to the server only after a restart
    $ENGINE restart "$(container zammad-railsserver)" >/dev/null 7>&-
    wait_for_zammad 300 || { echo "Zammad did not come back after the setup" >&2; exit 1; }
    # restarting the rails server stopped the containers that were started after it: start them again
    for s in scheduler websocket nginx; do compose up -d "zammad-$s" >/dev/null; done
  fi
  if ! has_token AGENT_TOKEN; then
    python3 "$HERE/seed_zammad.py" "http://127.0.0.1:$PORT" "$(token_value ADMIN_TOKEN)"
    # the jobs of the seed touch the tickets (updated_at) when they run: they must be through before the dates are set back
    settle
    rails "$HERE/finish_seed.rb" | grep '_TOKEN=' >> "$WORK/tokens.env"
  fi
  has_token AGENT_TOKEN && has_token NOAGENT_TOKEN && has_token CUSTOMER_TOKEN || { echo "the seed did not make all the tokens" >&2; exit 1; }
  settle
  echo "Zammad test environment is up on http://127.0.0.1:$PORT. See tests/zammad-env/README.md; the tokens are in $WORK/tokens.env"
}

case "${1:-}" in up|down|reset) . ../env-lock.sh; shale_env_lock ;; esac

case "${1:-}" in
  up) up ;;
  down) [ -f "$WORK/compose.podman.yml" ] && compose down || true ;;
  reset)
    [ -f "$WORK/compose.podman.yml" ] && compose down -v || true
    rm -f "$WORK/tokens.env"
    ;;
  status)
    if [ -f "$WORK/compose.podman.yml" ]; then compose ps; else echo "not started yet"; fi
    if has_token ADMIN_TOKEN && has_token AGENT_TOKEN; then echo "tokens: made ($WORK/tokens.env)"; else echo "tokens: none"; fi
    ;;
  tokens) echo "$WORK/tokens.env" ;;
  *)
    echo "usage: $0 up | down | reset | status | tokens" >&2
    exit 2
    ;;
esac
