#!/bin/sh
# Helper for Shale's mail test environment. Usage: ./mail-env.sh up | down | reset | revoke | oauth-token | status | logs
#   up      make the certificates (first time), start the containers, wait until they answer
#   down    stop and remove the containers (the mail stays in the volume)
#   reset   down, and delete the volume too (the next up seeds the mailboxes again)
#   revoke  restart the OAuth2 provider: it forgets its signing key and refresh tokens, so every
#           token handed out before is dead (to try "the sign-in was revoked" by hand)
#   oauth-token USER [CLIENT_ID]
#           sign USER in at the provider without a browser (the login form is posted by curl, as the page would) and print
#           the provider's answer: a JSON object with an access token and a refresh token, both only good on this stack
#           (#956, DEV-115). Needs the stack running; takes no lock and changes nothing on the stack.
#   status  show the containers
#   logs    follow the containers' logs
# up, down, reset and revoke take the machine-wide lock of the podman stacks (tests/env-lock.sh, DEV-034): two checkouts take turns.
# SHALE_MAIL_ENV_COMPOSE overrides the compose command, e.g. SHALE_MAIL_ENV_COMPOSE="docker compose".
set -eu
cd "$(dirname "$0")"

if [ -n "${SHALE_MAIL_ENV_COMPOSE:-}" ]; then
  COMPOSE=$SHALE_MAIL_ENV_COMPOSE
elif command -v podman-compose >/dev/null 2>&1; then
  COMPOSE=podman-compose
elif command -v docker >/dev/null 2>&1; then
  COMPOSE="docker compose"
else
  echo "neither podman-compose nor docker compose was found" >&2
  exit 1
fi

# A second copy for the large seeding of the memory measurement (#1448): SHALE_MAIL_ENV_PROJECT (default shale-mail-env, must begin with shale-mail-: `reset`
# deletes the project's volume), SHALE_MAIL_ENV_PORT_OFFSET (added to every published port, default 0) and SHALE_MAIL_ENV_DATA (an absolute folder on disk
# for /srv/vmail instead of the volume). Without them nothing differs from before.
PROJECT=${SHALE_MAIL_ENV_PROJECT:-shale-mail-env}
case $PROJECT in
  *[!a-z0-9_-]*) echo "SHALE_MAIL_ENV_PROJECT must be lower case letters, digits, - and _" >&2; exit 2 ;;
  shale-mail-?*) ;;
  *) echo "SHALE_MAIL_ENV_PROJECT must begin with shale-mail- (reset deletes the project's volume)" >&2; exit 2 ;;
esac
OFFSET=${SHALE_MAIL_ENV_PORT_OFFSET:-0}
case $OFFSET in '' | *[!0-9]*) echo "SHALE_MAIL_ENV_PORT_OFFSET must be a number" >&2; exit 2 ;; esac
case ${SHALE_MAIL_ENV_DATA:-/} in /*) ;; *) echo "SHALE_MAIL_ENV_DATA must be an absolute path" >&2; exit 2 ;; esac
export SHALE_MAIL_ENV_PROJECT=$PROJECT SHALE_MAIL_ENV_P_OAUTH=$((18080 + OFFSET)) SHALE_MAIL_ENV_P_IMAPS=$((10993 + OFFSET)) SHALE_MAIL_ENV_P_IMAP=$((10143 + OFFSET)) \
  SHALE_MAIL_ENV_P_SUBMISSIONS=$((10465 + OFFSET)) SHALE_MAIL_ENV_P_SUBMISSION=$((10587 + OFFSET)) SHALE_MAIL_ENV_P_MAILPIT=$((18025 + OFFSET))
[ -z "${SHALE_MAIL_ENV_DATA:-}" ] || export SHALE_MAIL_ENV_DATA

wait_for() { # host port seconds
  i=0
  while [ "$i" -lt "$3" ]; do
    if (exec 3<>"/dev/tcp/$1/$2") 2>/dev/null; then return 0; fi
    # /dev/tcp is not in every sh: fall back to a tool
    if command -v nc >/dev/null 2>&1 && nc -z "$1" "$2" 2>/dev/null; then return 0; fi
    i=$((i + 1))
    sleep 1
  done
  return 1
}

# waits until IMAPS answers with a real IMAP greeting through TLS (an open port is not enough: the
# published port accepts connections before Dovecot listens behind it); gives up after $1 seconds
wait_for_imap() { # seconds
  i=0
  while [ "$i" -lt "$1" ]; do
    greeting=$(printf 'a logout\r\n' | timeout 5 openssl s_client -quiet -connect 127.0.0.1:$SHALE_MAIL_ENV_P_IMAPS 2>/dev/null | head -n 1 || true)
    case "$greeting" in "* OK"*) return 0 ;; esac
    i=$((i + 1))
    sleep 1
  done
  return 1
}

# no container started below may keep the lock's file descriptor (7): a daemon that outlived the script would hold the lock
case "${1:-}" in up|down|reset|revoke) . ../env-lock.sh; . ../env-up.sh; shale_env_lock ;; esac

case "${1:-}" in
  up)
    ./setup-certs.sh
    # shellcheck disable=SC2086 # COMPOSE is a command and its words
    shale_env_limited "${COMPOSE%% *}" "$PROJECT" $COMPOSE -p "$PROJECT" -f compose.yaml up -d 7>&-
    wait_for 127.0.0.1 "$SHALE_MAIL_ENV_P_IMAPS" 90 || { echo "Dovecot did not come up on 127.0.0.1:10993 (see: $0 logs)" >&2; exit 1; }
    wait_for 127.0.0.1 "$SHALE_MAIL_ENV_P_OAUTH" 90 || { echo "the OAuth2 provider did not come up on 127.0.0.1:18080 (see: $0 logs)" >&2; exit 1; }
    wait_for 127.0.0.1 "$SHALE_MAIL_ENV_P_MAILPIT" 90 || { echo "the mail sink (Mailpit) did not come up on 127.0.0.1:18025 (see: $0 logs)" >&2; exit 1; }
    echo "Mail test environment is up. See tests/mail-env/README.md for the accounts."
    ;;
  down) $COMPOSE -p "$PROJECT" -f compose.yaml down 7>&- ;;
  reset) $COMPOSE -p "$PROJECT" -f compose.yaml down -v 7>&- ;;
  revoke)
    # Dovecot and the sink share the provider's network, so they are stopped first and started last
    $COMPOSE -p "$PROJECT" -f compose.yaml stop dovecot mailpit oauth 7>&-
    $COMPOSE -p "$PROJECT" -f compose.yaml start oauth 7>&-
    wait_for 127.0.0.1 "$SHALE_MAIL_ENV_P_OAUTH" 60 || { echo "the OAuth2 provider did not come back" >&2; exit 1; }
    $COMPOSE -p "$PROJECT" -f compose.yaml start mailpit 7>&-
    $COMPOSE -p "$PROJECT" -f compose.yaml start dovecot 7>&-
    wait_for 127.0.0.1 "$SHALE_MAIL_ENV_P_IMAPS" 60 || { echo "Dovecot did not come back" >&2; exit 1; }
    wait_for 127.0.0.1 "$SHALE_MAIL_ENV_P_MAILPIT" 60 || { echo "the mail sink did not come back" >&2; exit 1; }
    wait_for_imap 30 || { echo "Dovecot did not greet with IMAP within 30 s (see: $0 logs)" >&2; exit 1; }
    echo "The provider was restarted: all tokens it handed out are invalid now."
    ;;
  oauth-token)
    user=${2:?usage: $0 oauth-token USER [CLIENT_ID]}
    client=${3:-shale-mail-env}
    # the provider writes the address it was asked at into the token as the issuer, and Dovecot asks it at http://localhost:18080:
    # so this asks at that name too (curl is told where it is), never at 127.0.0.1
    base=http://localhost:18080/default
    redirect=http%3A%2F%2F127.0.0.1%3A1%2F
    headers=$(curl -sS --max-time 20 -o /dev/null -D - --resolve localhost:18080:127.0.0.1 \
      --data-urlencode "username=$user" --data-urlencode "claims=" \
      "$base/authorize?client_id=$client&response_type=code&redirect_uri=$redirect&scope=openid%20mail%20offline_access&state=seed") \
      || { echo "the OAuth2 provider did not answer on localhost:18080 (is the stack up? $0 up)" >&2; exit 1; }
    code=$(printf '%s\n' "$headers" | tr -d '\r' | sed -n 's/^[Ll]ocation: .*[?&]code=\([^&]*\).*/\1/p' | head -n 1)
    [ -n "$code" ] || { echo "the provider's login page gave no code" >&2; exit 1; }
    curl -sS --max-time 20 --resolve localhost:18080:127.0.0.1 \
      --data-urlencode grant_type=authorization_code --data-urlencode "code=$code" --data-urlencode "client_id=$client" \
      --data-urlencode "redirect_uri=http://127.0.0.1:1/" "$base/token"
    echo
    ;;
  status) $COMPOSE -p "$PROJECT" -f compose.yaml ps ;;
  logs) $COMPOSE -p "$PROJECT" -f compose.yaml logs -f ;;
  *)
    echo "usage: $0 up | down | reset | revoke | oauth-token USER [CLIENT_ID] | status | logs" >&2
    exit 2
    ;;
esac
