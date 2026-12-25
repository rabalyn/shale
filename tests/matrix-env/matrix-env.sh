#!/bin/sh
# Helper for Shale's Matrix test environment (DEV-177, #1349): a real Synapse (SQLite) with seeded users, rooms and history, for the guide
# videos and the UI tests in the fence of tests/ui-env. Nothing in it reaches another server. Usage: ./matrix-env.sh <verb>
#   up                make the test CA and certificate (setup-certs.sh), the secrets and the configuration, start Synapse and the pretend
#                     sign-in provider, wait until both answer, seed what needs no encryption (the first time; a second `up` changes nothing)
#   down              stop and remove the containers (the data stays in the volume)
#   reset             down, and delete the volume and the seeding tool's sessions (the next up makes a fresh Synapse and seeds it again)
#   status            show the containers
#   logs              follow the log
#   token <user>      print an access token of a seeded user (anna, tom, grace) for a script: a new device, made through Synapse's own
#                     login with the password that `up` made for the user (the same shared secret made the user); the token is the only output
#   e2ee [binary]     what needs a real client (DEV-178): the end-to-end encrypted room, cross-signing and the key backup of anna, with
#                     `matrix-seed seed-stack` (the binary: the argument, else $SHALE_MATRIX_SEED_BIN)
#   bulk <binary> <args>  the encrypted rooms of the large seeding of the memory measurement (#1448): `matrix-seed seed-bulk <args>` with this stack's folders
#   responder [binary] the other device of anna (`matrix-seed verify-responder`): runs until it has verified a new device of anna
# Environment (a second copy of the stack shares nothing with the first, DEV-177): SHALE_MATRIX_ENV_PROJECT (compose project and volume name,
# begins with shale-matrix-, default shale-matrix-env), SHALE_MATRIX_ENV_PORT (the TLS port, the same on 127.0.0.1 and in the fence; default 18448), SHALE_MATRIX_ENV_OIDC_PORT
# (the pretend provider, default the TLS port + 32), SHALE_MATRIX_ENV_PUBLIC_PORT (the port of the public address, default the TLS port; another one is a second listener inside the container, 443 for an address without a port), SHALE_MATRIX_ENV_DIR (the folder of certs/ and .work/, default this folder),
# SHALE_MATRIX_ENV_DATA (an absolute folder on disk for Synapse's data instead of the volume <project>-data: a large seeding, #1448; `reset` empties it when it holds the
# marker of this script), SHALE_MATRIX_STACK_NOW (the frozen clock of the history, tests/matrix-env/README.md), SHALE_MATRIX_ENV_COMPOSE (e.g. "docker compose").
# up, down and reset take the machine-wide lock of the podman stacks (tests/env-lock.sh, DEV-034).
set -eu
cd "$(dirname "$0")"
here=$(pwd)

if [ -n "${SHALE_MATRIX_ENV_COMPOSE:-}" ]; then
  COMPOSE=$SHALE_MATRIX_ENV_COMPOSE
elif command -v podman-compose >/dev/null 2>&1; then
  COMPOSE=podman-compose
elif command -v docker >/dev/null 2>&1; then
  COMPOSE="docker compose"
else
  echo "neither podman-compose nor docker compose was found" >&2
  exit 1
fi

PROJECT=${SHALE_MATRIX_ENV_PROJECT:-shale-matrix-env}
PORT=${SHALE_MATRIX_ENV_PORT:-18448}
# `reset` deletes the volume <project>-data, so a project of another kind is never taken: its data would go
case $PROJECT in
  *[!a-z0-9_-]*) echo "SHALE_MATRIX_ENV_PROJECT must be lower case letters, digits, - and _" >&2; exit 2 ;;
  shale-matrix-?*) ;;
  *) echo "SHALE_MATRIX_ENV_PROJECT must begin with shale-matrix- (reset deletes the project's volume)" >&2; exit 2 ;;
esac
case $PORT in '' | *[!0-9]*) echo "SHALE_MATRIX_ENV_PORT must be a port number" >&2; exit 2 ;; esac
OIDC_PORT=${SHALE_MATRIX_ENV_OIDC_PORT:-$((PORT + 32))}
case $OIDC_PORT in '' | *[!0-9]*) echo "SHALE_MATRIX_ENV_OIDC_PORT must be a port number" >&2; exit 2 ;; esac
# the port Synapse tells a client to use (its public address), when it is not the TLS port: a second listener in the container, not published. 443 gives the address
# without a port, which `shale matrix-signin` needs (its broker is granted port 443 only, the memory measurement, #1448)
PUBLIC_PORT=${SHALE_MATRIX_ENV_PUBLIC_PORT:-$PORT}
case $PUBLIC_PORT in '' | *[!0-9]*) echo "SHALE_MATRIX_ENV_PUBLIC_PORT must be a port number" >&2; exit 2 ;; esac
DIR=${SHALE_MATRIX_ENV_DIR:-$here}
case $DIR in /*) ;; *) echo "SHALE_MATRIX_ENV_DIR must be an absolute path" >&2; exit 2 ;; esac
WORK=$DIR/.work
DATA=${SHALE_MATRIX_ENV_DATA:-}
case $DATA in '' | /*) ;; *) echo "SHALE_MATRIX_ENV_DATA must be an absolute path" >&2; exit 2 ;; esac
export SHALE_MATRIX_ENV_DATA=${DATA:-matrixdata}
export SHALE_MATRIX_ENV_PROJECT=$PROJECT SHALE_MATRIX_ENV_PORT=$PORT SHALE_MATRIX_ENV_OIDC_PORT=$OIDC_PORT SHALE_MATRIX_ENV_DIR=$DIR
MARKER=.shale-matrix-env
HOST=matrix.shale.test
PUBLIC=https://$HOST:$PUBLIC_PORT
[ "$PUBLIC_PORT" != 443 ] || PUBLIC=https://$HOST
export SHALE_MATRIX_ENV_PUBLIC=$PUBLIC

# the lock before anything that changes a stack; no container started below keeps its file descriptor (7)
case "${1:-}" in up | down | reset) . ../env-lock.sh; . ../env-up.sh; shale_env_lock ;; esac

compose() { $COMPOSE -p "$PROJECT" -f "$here/compose.yaml" "$@"; }

# a folder of written values that this script did not make is never used or deleted
guard_dir() {
  if [ -e "$WORK" ] && [ ! -f "$WORK/$MARKER" ]; then
    echo "$WORK exists and was not made by matrix-env.sh (no $MARKER in it): not touching it" >&2
    exit 1
  fi
}

# secret <name>: a file of 64 random hex digits, once
secret() {
  [ -f "$WORK/secrets/$1" ] || openssl rand -hex 32 > "$WORK/secrets/$1"
}

users() { sed -n 's/.*"localpart": *"\([a-z0-9]*\)".*/\1/p' "$here/seed/users.json"; }

# the files Synapse and the seeding read: secrets, the signing key, the application service, the configuration with this copy's ports
make_work() {
  guard_dir
  umask 077
  mkdir -p "$WORK/secrets" "$WORK/config"
  printf '%s\n' "$PROJECT" > "$WORK/$MARKER"
  for name in registration_shared_secret macaroon_secret_key form_secret oidc_client_secret as_token hs_token; do secret "$name"; done
  for u in $(users); do
    [ -f "$WORK/secrets/password-$u" ] || openssl rand -hex 16 > "$WORK/secrets/password-$u"
  done
  if [ ! -f "$WORK/secrets/shale.test.signing.key" ]; then
    # `ed25519 <id> <the 32 byte seed, base64 without padding>`: the file Synapse's own tool writes
    printf 'ed25519 a_%s %s\n' "$(head -c 256 /dev/urandom | tr -dc 'A-Za-z' | head -c 4)" "$(head -c 32 /dev/urandom | base64 | tr -d '=\n')" > "$WORK/secrets/shale.test.signing.key"
  fi
  # no url: this application service receives nothing, the seeding script only acts as it
  printf "id: shale-seed\nurl: null\nas_token: %s\nhs_token: %s\nsender_localpart: shaleseed\nrate_limited: false\nnamespaces:\n  users:\n    - exclusive: false\n      regex: '@.*:shale\\\\.test'\n" "$(cat "$WORK/secrets/as_token")" "$(cat "$WORK/secrets/hs_token")" > "$WORK/secrets/appservice.yaml"
  sed -e "s/18480/$OIDC_PORT/g" -e "s/18448/$PORT/g" "$here/synapse/homeserver.yaml" > "$WORK/config/homeserver.yaml"
  if [ "$PUBLIC_PORT" != "$PORT" ]; then
    sed -i -e "s|^public_baseurl:.*|public_baseurl: \"$PUBLIC/\"|" \
      -e "/^listeners:/a\\  - {port: $PUBLIC_PORT, type: http, tls: true, bind_addresses: [\"0.0.0.0\"], resources: [{names: [client], compress: false}]}" "$WORK/config/homeserver.yaml"
  fi
  cp "$here/synapse/log.config" "$WORK/config/log.config"
  # private to the user: the container reads them as root of its user namespace, which is this user with rootless podman
}

# what `matrix-seed` is told (DEV-178): this stack's values, a login with passwords, never the ones of ~/.config
write_seed_env() {
  f=$WORK/matrix-env.env
  {
    echo "# Written by matrix-env.sh (DEV-177): the test values of THIS stack for tools/matrix-seed in password mode (DEV-178)."
    echo "SHALE_MATRIX_TEST_HOMESERVER=https://127.0.0.1:$PORT"
    echo "SHALE_MATRIX_TEST_SERVER_NAME=shale.test"
    echo "SHALE_MATRIX_TEST_LOGIN=password"
    set -- ALICE BOB CAROL
    for u in $(users | head -n 3); do
      echo "SHALE_MATRIX_TEST_${1}_USER=$u"
      echo "SHALE_MATRIX_TEST_${1}_PASSWORD=$(cat "$WORK/secrets/password-$u")"
      shift
    done
  } > "$f"
  chmod 600 "$f"
}

# curl_hs <curl arguments…>: the stack's TLS address, checked against the stack's own CA, by the name on the certificate
curl_hs() { curl -q -sf --cacert "$DIR/certs/ca.crt" --resolve "$HOST:$PORT:127.0.0.1" "$@"; }

wait_up() {
  i=0
  until curl_hs -o /dev/null "https://$HOST:$PORT/health" 2>/dev/null && curl -q -sf -o /dev/null "http://127.0.0.1:$OIDC_PORT/healthz" 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -lt 120 ] || { echo "Synapse or its pretend sign-in provider did not answer on 127.0.0.1:$PORT / $OIDC_PORT (see: $0 logs)" >&2; exit 1; }
    sleep 1
  done
}

seed_tool() { # <binary> <subcommand…>
  bin=${1:-${SHALE_MATRIX_SEED_BIN:-}}
  [ -n "$bin" ] && [ -x "$bin" ] || { echo "no matrix-seed binary: give it as the argument or in SHALE_MATRIX_SEED_BIN (cargo build --manifest-path tools/matrix-seed/Cargo.toml)" >&2; exit 1; }
  shift
  [ -f "$WORK/matrix-env.env" ] || { echo "run '$0 up' first" >&2; exit 1; }
  SSL_CERT_FILE=$DIR/certs/ca.crt "$bin" --env-file "$WORK/matrix-env.env" --config-dir "$WORK/seed-config" --state-dir "$WORK/seed-state" "$@"
}

case "${1:-}" in
  up)
    SHALE_MATRIX_ENV_DIR=$DIR ./setup-certs.sh
    make_work
    if [ -n "$DATA" ]; then
      if [ -e "$DATA" ] && [ ! -f "$DATA/$MARKER" ] && [ -n "$(ls -A "$DATA" 2>/dev/null)" ]; then echo "$DATA is not empty and was not made by matrix-env.sh (no $MARKER in it): not touching it" >&2; exit 1; fi
      mkdir -p "$DATA"
      printf '%s\n' "$PROJECT" > "$DATA/$MARKER"
    fi
    # shellcheck disable=SC2086 # COMPOSE is a command and its words
    shale_env_limited "${COMPOSE%% *}" "$PROJECT" $COMPOSE -p "$PROJECT" -f "$here/compose.yaml" up -d 7>&-
    wait_up
    compose exec -T -e "SHALE_MATRIX_STACK_NOW=${SHALE_MATRIX_STACK_NOW:-}" synapse python -I /seed/seed.py 7>&- || { echo "the seeding failed (see: $0 logs)" >&2; exit 1; }
    write_seed_env
    echo "Matrix test environment is up: https://$HOST:$PORT (127.0.0.1:$PORT; users: $(users | tr '\n' ' '), server name shale.test). See tests/matrix-env/README.md."
    ;;
  down) compose down 7>&- ;;
  reset)
    guard_dir
    compose down -v 7>&-
    rm -rf "$WORK/seed-config" "$WORK/seed-state"
    # a data folder on disk is emptied only when this script made it (its marker); the folder stays
    if [ -n "$DATA" ] && [ -f "$DATA/$MARKER" ]; then find "$DATA" -mindepth 1 -delete; fi
    ;;
  status) compose ps ;;
  logs) compose logs -f ;;
  token)
    [ $# -eq 2 ] || { echo "usage: $0 token <user>" >&2; exit 2; }
    case $2 in '' | *[!a-z0-9]*) echo "not a seeded user: $2" >&2; exit 2 ;; esac
    [ -f "$WORK/secrets/password-$2" ] || { echo "not a seeded user: $2 (known: $(users | tr '\n' ' '))" >&2; exit 2; }
    printf '{"type":"m.login.password","identifier":{"type":"m.id.user","user":"%s"},"password":"%s","initial_device_display_name":"token"}' "$2" "$(cat "$WORK/secrets/password-$2")" \
      | curl_hs -H 'Content-Type: application/json' --data-binary @- "https://$HOST:$PORT/_matrix/client/v3/login" \
      | sed -n 's/.*"access_token" *: *"\([^"]*\)".*/\1/p' | grep . || { echo "the server gave no token (is the stack up?)" >&2; exit 1; }
    ;;
  e2ee) shift; seed_tool "${1:-}" seed-stack ;;
  bulk) shift; bin=${1:-}; [ $# -gt 0 ] && shift; seed_tool "$bin" seed-bulk "$@" ;;
  responder) shift; seed_tool "${1:-}" verify-responder --user alice ;;
  *)
    echo "usage: $0 up | down | reset | status | logs | token <user> | e2ee [matrix-seed binary] | bulk <matrix-seed binary> --plan FILE | responder [matrix-seed binary]" >&2
    exit 2
    ;;
esac
