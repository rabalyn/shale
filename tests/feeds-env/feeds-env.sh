#!/bin/sh
# Helper for Shale's feeds test environment (DEV-179, DEV-180, DEV-181, #1350): GoToSocial 0.22.6 as the Mastodon server
# (social.shale.test), a front that fills only the gaps listed in gaps.json, a Bluesky stand-in (bsky.shale.test), a seed
# of invented people, and the entries a recording needs to sign in. Usage:
#   feeds-env.sh up | down | reset | status | logs | seed | signin | token <user> | code <authorize-url> <user> | now
#   up      make the test CA (setup-certs.sh), start the stack, wait until GoToSocial answers through the front, make the accounts
#           (GoToSocial's own admin command), seed once, write the sign-in entries (signin)
#   down    stop and remove the containers of this project (the data stays in the volumes and the data folder)
#   reset   down, delete this project's volumes and its state and out folders (the next up seeds again); refuses a data folder
#           that this script did not make (no marker file)
#   status  show the containers          logs   follow their log
#   seed    seed the content (once: a second run finds it and does nothing)
#   signin  make an access token of anna and tom through GoToSocial's own sign-in forms and write, into <data folder>/out/:
#           accounts.toml (the [[social_accounts]] entries for Shale's config.toml, Mastodon and Bluesky) and fake-secrets/<key>
#           (the secret entries for the pretend secret-tool of tests/ui-env, FAKE_SECRET_DIR; the attributes as src/secrets.rs
#           uses them: application shale-addon/shale, server social:<length of the address>:<address>:<handle>, user secret)
#   token <user>   print the access token of a seeded account (anna tom grace mira harbourpost) for scripts: one line on standard output
#   code <url> <user>   print the code that the sign-in page for <url> (the address Shale's "Open sign-in page in browser" opens, in
#           the fence an xdg-open stand-in can write it to a file) shows, so that Shale's real sign-in dialog can be shown
#   now     print the date-time to put in SHALE_FAKE_NOW for a recording: one hour after the day of seeding (the seeded posts are
#           hours before that day; the notifications are made at the seeding)
# Settings (environment; the defaults are the stack's own): SHALE_FEEDS_ENV_PROJECT (compose project name, shale-feeds-env; it must begin with shale-feeds-, else exit 2),
# SHALE_FEEDS_ENV_PORT (HTTPS on 127.0.0.1, 19443), SHALE_FEEDS_ENV_DIR (certificates, state and written values, tests/feeds-env/data),
# SHALE_FEEDS_ENV_COMPOSE (e.g. "docker compose"). Two copies with other values never share containers, volumes or files.
# GoToSocial's rate limit and throttling are OFF for the stack. up, down, reset, seed and signin take the machine-wide lock of the
# podman stacks (tests/env-lock.sh, DEV-034).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
cd "$here"

PROJECT=${SHALE_FEEDS_ENV_PROJECT:-shale-feeds-env}
PORT=${SHALE_FEEDS_ENV_PORT:-19443}
DIR=${SHALE_FEEDS_ENV_DIR:-$here/data}
# reset deletes the project's volumes: the name must be one of this stack's (a prefix and plain characters), never another project's
case $PROJECT in
  shale-feeds-*[!a-z0-9-]* | shale-feeds-) echo "SHALE_FEEDS_ENV_PROJECT must be shale-feeds- and lower-case letters, digits or - (got '$PROJECT')" >&2; exit 2 ;;
  shale-feeds-*) ;;
  *) echo "SHALE_FEEDS_ENV_PROJECT must begin with shale-feeds- (got '$PROJECT'): reset deletes the volumes of the project" >&2; exit 2 ;;
esac
MARKER=$DIR/.shale-feeds-env
export SHALE_FEEDS_ENV_PROJECT="$PROJECT" SHALE_FEEDS_ENV_PORT="$PORT" SHALE_FEEDS_ENV_DIR="$DIR"

if [ -n "${SHALE_FEEDS_ENV_COMPOSE:-}" ]; then
  COMPOSE=$SHALE_FEEDS_ENV_COMPOSE
elif command -v podman-compose >/dev/null 2>&1; then
  COMPOSE=podman-compose
elif command -v docker >/dev/null 2>&1; then
  COMPOSE="docker compose"
else
  COMPOSE=
fi
compose() {
  [ -n "$COMPOSE" ] || { echo "neither podman-compose nor docker compose was found" >&2; exit 1; }
  # shellcheck disable=SC2086 # COMPOSE is a command and its words
  $COMPOSE -p "$PROJECT" -f compose.yaml "$@"
}

usage() {
  echo "usage: $0 up | down | reset | status | logs | seed | signin | token <user> | code <authorize-url> <user> | now" >&2
  exit 2
}

# no container started below may keep the lock's file descriptor (7)
case "${1:-}" in up|down|reset|seed|signin) . ../env-lock.sh; . ../env-up.sh; shale_env_lock ;; esac

url() { printf 'https://social.shale.test:%s' "$PORT"; }
# curl_front <args>: curl against the front with the stack's own CA
curl_front() { curl -q -sS --cacert "$DIR/certs/ca.crt" --resolve "social.shale.test:$PORT:127.0.0.1" "$@"; }

# the data folder is ours: made by this script (marker file), or new/empty
claim_dir() {
  if [ -e "$DIR" ] && [ ! -f "$MARKER" ]; then
    if [ -d "$DIR" ] && [ -z "$(ls -A "$DIR" 2>/dev/null)" ]; then :; else
      echo "$DIR is not a folder of this stack (no $MARKER): not touching it" >&2
      exit 1
    fi
  fi
  mkdir -p "$DIR/state" "$DIR/out"
  : > "$MARKER"
}

wait_ready() {
  i=0
  until curl_front -f -o /dev/null "$(url)/readyz" 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -lt "${1:-180}" ] || { echo "GoToSocial did not answer through the front (see: $0 logs)" >&2; exit 1; }
    sleep 1
  done
}

user_name() {
  case "${1:-}" in anna|tom|grace|mira|harbourpost) ;; *) echo "unknown user '${1:-}' (anna tom grace mira harbourpost)" >&2; exit 2 ;; esac
}

PASSWORD=Quay-lantern-77-ferry-orchard
# make_accounts: the five invented accounts, with GoToSocial's own admin command (a second run finds them made)
make_accounts() {
  for u in anna tom grace mira harbourpost; do
    if ! out=$(compose exec -T gotosocial /gotosocial/gotosocial admin account create --username "$u" --email "$u@example.test" --password "$PASSWORD" 2>&1 7>&-); then
      case $out in
        *"already in use"*) ;;
        *) printf '%s\n' "$out" >&2; echo "the account $u could not be made" >&2; exit 1 ;;
      esac
    fi
    # an account that is confirmed already stays so; one that is not shows at the sign-in of the seed
    compose exec -T gotosocial /gotosocial/gotosocial admin account confirm --username "$u" >/dev/null 2>&1 7>&- || true
  done
}

# secret_key <server> <handle>: the file name of the pretend secret-tool (a checksum of the attributes, like tests/ui-env/secret-tool)
secret_key() {
  printf '%s\n' application shale-addon/shale server "social:${#1}:$1:$2" user secret | cksum | cut -d ' ' -f 1
}

# put_account <network> <server> <handle> <display name> <secret> [scopes]: one config entry and one secret entry
put_account() {
  net=$1 server=$2 handle=$3 name=$4 secret=$5
  {
    printf '[[social_accounts]]\nid = "%s:%s"\nnetwork = "%s"\nserver = "%s"\nhandle = "%s"\ndisplay_name = "%s"\n' "$net" "$handle" "$net" "$server" "$handle" "$name"
    [ -z "${6:-}" ] || printf 'scopes = "%s"\n' "$6"
    printf '\n'
  } >> "$DIR/out/accounts.toml"
  printf '%s' "$secret" > "$DIR/out/fake-secrets/$(secret_key "$server" "$handle")"
}

# run_seed: the seed inside the front container; SHALE_FEEDS_NO_BACKDATE (post at the time of seeding, no past dates) is read there,
# so it is passed in with -e (a variable of this shell does not reach a process of the container by itself)
run_seed() {
  compose exec -T -e "SHALE_FEEDS_NO_BACKDATE=${SHALE_FEEDS_NO_BACKDATE:-}" front python3 /app/seed.py seed 7>&-
}

signin() {
  claim_dir
  rm -rf "$DIR/out/fake-secrets" "$DIR/out/accounts.toml"
  mkdir -p "$DIR/out"
  mkdir -m 0700 "$DIR/out/fake-secrets"
  : > "$DIR/out/accounts.toml"
  for pair in "anna:Anna Vogt" "tom:Tom Berger"; do
    u=${pair%%:*}
    tok=$(compose exec -T front python3 /app/seed.py token "$u" 7>&-) || { echo "could not sign in $u" >&2; exit 1; }
    put_account mastodon "https://social.shale.test" "$u@social.shale.test" "${pair#*:}" "$tok" "read write"
    put_account bluesky "https://bsky.shale.test" "$u.bsky.shale.test" "${pair#*:}" "tcvw-3mpa-qk7n-hd2x"
  done
  echo "wrote $DIR/out/accounts.toml (for config.toml) and $DIR/out/fake-secrets/ (for FAKE_SECRET_DIR)"
}

case "${1:-}" in
  up)
    claim_dir
    ./setup-certs.sh "$DIR"
    # shellcheck disable=SC2086 # COMPOSE is a command and its words
    shale_env_limited "${COMPOSE%% *}" "$PROJECT" $COMPOSE -p "$PROJECT" -f compose.yaml up -d 7>&-
    wait_ready 180
    make_accounts
    run_seed
    signin
    echo "Feeds test environment is up: Mastodon $(url) (anna, tom: password in this script), Bluesky https://bsky.shale.test. See tests/feeds-env/README.md."
    ;;
  down) compose down 7>&- ;;
  reset)
    [ ! -e "$DIR" ] || [ -f "$MARKER" ] || { echo "$DIR is not a folder of this stack (no $MARKER): not touching it" >&2; exit 1; }
    compose down -v 7>&-
    rm -rf "$DIR/state" "$DIR/out"
    ;;
  status) compose ps ;;
  logs) compose logs -f ;;
  seed) claim_dir; run_seed ;;
  signin) signin ;;
  token) user_name "${2:-}"; [ $# -eq 2 ] || usage; compose exec -T front python3 /app/seed.py token "$2" ;;
  code)
    [ $# -eq 3 ] || usage
    user_name "$3"
    case $2 in https://social.shale.test/oauth/authorize\?*) ;; *) echo "the address must be https://social.shale.test/oauth/authorize?…" >&2; exit 2 ;; esac
    compose exec -T front python3 /app/seed.py code "$2" "$3"
    ;;
  now)
    [ -f "$DIR/state/seeded-at" ] || { echo "not seeded yet (feeds-env.sh up)" >&2; exit 1; }
    date -u -d "$(head -n 1 "$DIR/state/seeded-at") UTC + 1 hour" +%Y-%m-%dT%H:%M:%S
    ;;
  *) usage ;;
esac
