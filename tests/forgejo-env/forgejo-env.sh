#!/bin/sh
# Helper for Shale's Forgejo test environment (SYNC-066): a real Forgejo (SQLite) on 127.0.0.1:13000 with a
# seeded administrator. Usage: ./forgejo-env.sh up | down | reset | status | logs
#   up      make the test CA and certificate (setup-certs.sh), start Forgejo and its TLS front, wait until both answer, make the
#           administrator and the seeded repository (the first time)
#   down    stop and remove the container (the data stays in the volume)
#   reset   down, and delete the volumes too (the next up makes a fresh Forgejo, with its seeded repository again)
#   status  show the container
#   logs    follow the container's log
#   runner-up <folder>   start a Forgejo Actions runner (runner.yaml, SITE-049, #665) whose /srv/www is <folder> and wait
#                        until Forgejo has it; the first time it builds the runner image (Debian with Node.js, git,
#                        git-lfs and curl; the jobs run in it, no nested containers); a running runner is replaced
#   job-log <owner/repo> print the log of the Actions jobs of that repository (needs zstd)
#   runner-down          stop and remove the runner (down and reset do it too)
#   add-key              what the person does on the server's web page "SSH keys": registers the public key that a window of the UI tests made
#                        for the account `shale` (DEV-170, #1034). It reads the one file
#                        $SHALE_UI_SERVER_DIR/home/.ssh/shale_*.pub (the folder of the window's requests, tests/ui/README.md) and takes
#                        nothing from the command line; the file must be one line `ssh-ed25519 <base64> [comment]`, else exit 2.
#                        Exit 1 when the server does not take it. It takes the machine-wide lock like `up`.
# TLS (DEV-170, #1034): next to the plain port 13000 (the env tests) a front of httpd answers HTTPS on 127.0.0.1:13443 (`forgejo:3443` in the
# UI tests' fence) with a certificate of the stack's own test CA (certs/ca.crt, git-ignored, made by setup-certs.sh; never trust it elsewhere).
# The account: user `shale`, password `shale-forgejo-test-1` (a test account of a throw-away server that listens
# on 127.0.0.1 only; the tests make their own tokens through the API). The seeded repository (DEV-109, #962): the private
# `shale/ui-sync` with two commits on `main`, each one note: `Alpha.md` ("A note on the server"), then `Second.md`
# ("A second note on the server"). The UI tests (tests/ui/) and a test that wants a server with notes in it start from it.
# up, down and reset take the machine-wide lock of the podman stacks (tests/env-lock.sh, DEV-034): two checkouts take turns.
# SHALE_FORGEJO_ENV_COMPOSE overrides the compose command, e.g. SHALE_FORGEJO_ENV_COMPOSE="docker compose".
set -eu
cd "$(dirname "$0")"

if [ -n "${SHALE_FORGEJO_ENV_COMPOSE:-}" ]; then
  COMPOSE=$SHALE_FORGEJO_ENV_COMPOSE
elif command -v podman-compose >/dev/null 2>&1; then
  COMPOSE=podman-compose
elif command -v docker >/dev/null 2>&1; then
  COMPOSE="docker compose"
else
  echo "neither podman-compose nor docker compose was found" >&2
  exit 1
fi

# A second copy for the large seeding of the memory measurement (#1448): SHALE_FORGEJO_ENV_PROJECT (default shale-forgejo-env, must begin with shale-forgejo-:
# `reset` deletes the project's volumes) and SHALE_FORGEJO_ENV_PORT (the plain port on 127.0.0.1, default 13000; SSH is that +22, TLS that +443). Without
# them nothing differs from before. The runner (runner.yaml) is for the normal stack only.
PROJECT=${SHALE_FORGEJO_ENV_PROJECT:-shale-forgejo-env}
case $PROJECT in
  *[!a-z0-9_-]*) echo "SHALE_FORGEJO_ENV_PROJECT must be lower case letters, digits, - and _" >&2; exit 2 ;;
  shale-forgejo-?*) ;;
  *) echo "SHALE_FORGEJO_ENV_PROJECT must begin with shale-forgejo- (reset deletes the project's volumes)" >&2; exit 2 ;;
esac
PORT=${SHALE_FORGEJO_ENV_PORT:-13000}
case $PORT in '' | *[!0-9]*) echo "SHALE_FORGEJO_ENV_PORT must be a port number" >&2; exit 2 ;; esac
# SHALE_FORGEJO_ENV_LOG_LEVEL (Trace, Debug, Info, Warn or Error; default Warn, as before): Forgejo's log level. The memory measurement sets Info for its own copy,
# because the router's `completed GET ...` lines are Info and are its proof that the forge add-on asked.
LOG_LEVEL=${SHALE_FORGEJO_ENV_LOG_LEVEL:-Warn}
case $LOG_LEVEL in Trace | Debug | Info | Warn | Error) ;; *) echo "SHALE_FORGEJO_ENV_LOG_LEVEL must be Trace, Debug, Info, Warn or Error" >&2; exit 2 ;; esac
export SHALE_FORGEJO_ENV_LOG_LEVEL=$LOG_LEVEL
export SHALE_FORGEJO_ENV_PROJECT=$PROJECT SHALE_FORGEJO_ENV_P_HTTP=$PORT SHALE_FORGEJO_ENV_P_SSH=$((PORT + 22)) SHALE_FORGEJO_ENV_P_TLS=$((PORT + 443))
# SHALE_FORGEJO_ENV_HTTPS (yes or no, default no): with yes the server's own address (ROOT_URL), which it writes into the file addresses of Git LFS, is its TLS
# front instead of the plain port. Both ports answer either way. It takes effect when `up` creates the container.
case ${SHALE_FORGEJO_ENV_HTTPS:-no} in
  no) SHALE_FORGEJO_ENV_ROOT_URL=http://127.0.0.1:$SHALE_FORGEJO_ENV_P_HTTP/ ;;
  yes) SHALE_FORGEJO_ENV_ROOT_URL=https://127.0.0.1:$SHALE_FORGEJO_ENV_P_TLS/ ;;
  *) echo "SHALE_FORGEJO_ENV_HTTPS must be yes or no" >&2; exit 2 ;;
esac
export SHALE_FORGEJO_ENV_ROOT_URL
URL=${SHALE_FORGEJO_ENV_URL:-http://127.0.0.1:$PORT} # a test of add-key names a stand-in server
USER_NAME=shale
USER_PASSWORD=shale-forgejo-test-1

# wait_http <seconds>: until Forgejo's health check answers
wait_http() {
  i=0
  while [ "$i" -lt "$1" ]; do
    if curl -q -sf -o /dev/null "$URL/api/healthz" 2>/dev/null; then return 0; fi
    i=$((i + 1))
    sleep 1
  done
  return 1
}

# no container started below may keep the lock's file descriptor (7): a daemon that outlived the script would hold the lock
case "${1:-}" in up|down|reset|add-key) . ../env-lock.sh; . ../env-up.sh; shale_env_lock ;; esac

# api_json <method> <path> <json>: one call of the API as the administrator; fails unless the answer is 2xx
api_json() {
  curl -q -sS -f -o /dev/null -u "$USER_NAME:$USER_PASSWORD" -X "$1" -H 'Content-Type: application/json' -d "$3" "$URL/api/v1$2"
}

# put_note <file> <text> <commit message>: one commit that adds the file (the contents API makes the commit)
put_note() {
  b64=$(printf '%s' "$2" | base64 | tr -d '\n')
  api_json POST "/repos/$USER_NAME/ui-sync/contents/$1" "{\"content\":\"$b64\",\"message\":\"$3\"}"
}

# the seeded repository (DEV-109), once: made again by `up` after `reset`, left alone when it is there with both notes
seed_repo() {
  if curl -q -sf -o /dev/null -u "$USER_NAME:$USER_PASSWORD" "$URL/api/v1/repos/$USER_NAME/ui-sync/contents/Second.md"; then return 0; fi
  # a half-made one (an interrupted `up`) is made again from the start
  curl -q -sf -o /dev/null -u "$USER_NAME:$USER_PASSWORD" -X DELETE "$URL/api/v1/repos/$USER_NAME/ui-sync" || true
  api_json POST /user/repos '{"name":"ui-sync","private":true,"default_branch":"main","description":"Notes for the UI tests of the sync (seeded)"}' || return 1
  put_note Alpha.md "$(printf '# Alpha\n\nremote text\n')" "A note on the server" || return 1
  put_note Second.md "$(printf '# Second\n\nthe second commit\n')" "A second note on the server" || return 1
}

case "${1:-}" in
  up)
    ./setup-certs.sh
    # shellcheck disable=SC2086 # COMPOSE is a command and its words
    shale_env_limited "${COMPOSE%% *}" "$PROJECT" $COMPOSE -p "$PROJECT" -f compose.yaml up -d 7>&-
    wait_http 120 || { echo "Forgejo did not come up on $URL (see: $0 logs)" >&2; exit 1; }
    # the TLS front answers with the stack's own CA (a front that does not is a stack that cannot serve the UI tests' HTTPS scenarios)
    i=0
    until curl -q -sf -o /dev/null --cacert certs/ca.crt --resolve "forgejo:$SHALE_FORGEJO_ENV_P_TLS:127.0.0.1" "https://forgejo:$SHALE_FORGEJO_ENV_P_TLS/api/healthz" 2>/dev/null; do
      i=$((i + 1))
      [ "$i" -lt 60 ] || { echo "the TLS front did not answer on 127.0.0.1:$SHALE_FORGEJO_ENV_P_TLS (see: $0 logs)" >&2; exit 1; }
      sleep 1
    done
    # the administrator, once (a second run finds it and goes on)
    if ! curl -q -sf -o /dev/null -u "$USER_NAME:$USER_PASSWORD" "$URL/api/v1/user"; then
      $COMPOSE -p "$PROJECT" -f compose.yaml exec -T forgejo forgejo admin user create --admin --username "$USER_NAME" --password "$USER_PASSWORD" --email shale@example.test --must-change-password=false 7>&-
    fi
    curl -q -sf -o /dev/null -u "$USER_NAME:$USER_PASSWORD" "$URL/api/v1/user" || { echo "the administrator cannot sign in" >&2; exit 1; }
    seed_repo || { echo "the seeded repository $USER_NAME/ui-sync could not be made (see: $0 logs)" >&2; exit 1; }
    echo "Forgejo test environment is up on $URL. See tests/forgejo-env/README.md for the account."
    ;;
  down)
    # the runner belongs to the normal stack: a copy leaves it alone
    [ "$PROJECT" != shale-forgejo-env ] || SHALE_FORGEJO_WWW=/tmp $COMPOSE -f runner.yaml down 7>&- 2>/dev/null || true
    $COMPOSE -p "$PROJECT" -f compose.yaml down 7>&-
    ;;
  reset)
    # the runner belongs to the normal stack: a copy leaves it alone
    [ "$PROJECT" != shale-forgejo-env ] || SHALE_FORGEJO_WWW=/tmp $COMPOSE -f runner.yaml down 7>&- 2>/dev/null || true
    $COMPOSE -p "$PROJECT" -f compose.yaml down -v 7>&-
    ;;
  runner-up)
    [ -n "${2:-}" ] || { echo "usage: $0 runner-up <folder for /srv/www>" >&2; exit 2; }
    mkdir -p "$2"
    SHALE_FORGEJO_WWW=$(cd "$2" && pwd) $COMPOSE -f runner.yaml up -d --build --force-recreate 7>&-
    i=0
    until SHALE_FORGEJO_WWW=/tmp $COMPOSE -f runner.yaml logs runner 2>&1 | grep -q "declared successfully"; do
      i=$((i + 1))
      [ "$i" -lt 60 ] || { echo "the runner did not register with Forgejo (see: $COMPOSE -f runner.yaml logs)" >&2; exit 1; }
      sleep 1
    done
    echo "The Actions runner is up; /srv/www of its jobs is $2"
    ;;
  job-log)
    # the log of the Actions jobs of a repository (owner/name), for a test that failed; needs zstd on this machine
    [ -n "${2:-}" ] || { echo "usage: $0 job-log <owner/repo>" >&2; exit 2; }
    command -v zstd >/dev/null || { echo "zstd is not installed on this machine (the job logs are zstd files)" >&2; exit 1; }
    $COMPOSE -p "$PROJECT" -f compose.yaml exec -T forgejo sh -c "cat /var/lib/gitea/actions_log/$2/*/*.log.zst" | zstd -dc
    ;;
  add-key)
    # the public key a window made (DEV-170): one regular file of a fixed place, one line of a fixed shape, nothing from the command line
    [ $# -eq 1 ] || { echo "usage: $0 add-key (takes no arguments; reads \$SHALE_UI_SERVER_DIR/home/.ssh/shale_*.pub)" >&2; exit 2; }
    dir=${SHALE_UI_SERVER_DIR:-}
    [ -n "$dir" ] && [ -d "$dir/home/.ssh" ] || { echo "no key: \$SHALE_UI_SERVER_DIR/home/.ssh is not there" >&2; exit 1; }
    found=0
    for f in "$dir"/home/.ssh/shale_*.pub; do
      [ -f "$f" ] && [ ! -L "$f" ] || continue
      found=$((found + 1))
      [ "$(wc -c <"$f")" -le 1024 ] || { echo "$f is too big for a public key" >&2; exit 2; }
      line=$(head -n 1 "$f" | tr -d '\r')
      case $line in
        "ssh-ed25519 "[A-Za-z0-9+/]*) ;;
        *) echo "$f is not an ssh-ed25519 public key" >&2; exit 2 ;;
      esac
      b64=$(printf '%s' "$line" | cut -d' ' -f2)
      case $b64 in *[!A-Za-z0-9+/=]*) echo "$f has characters no public key has" >&2; exit 2 ;; esac
      key="ssh-ed25519 $b64"
      api_json POST /user/keys "{\"title\":\"ui-test-$(basename "$f" .pub | tr -c 'A-Za-z0-9_.\n-' '-' | tr -d '\n')\",\"key\":\"$key\"}" || { echo "the server did not take the key of $f" >&2; exit 1; }
      echo "registered the public key of $(basename "$f")"
    done
    [ "$found" -gt 0 ] || { echo "no shale_*.pub in \$SHALE_UI_SERVER_DIR/home/.ssh" >&2; exit 1; }
    ;;
  runner-down) SHALE_FORGEJO_WWW=/tmp $COMPOSE -f runner.yaml down 7>&- ;;
  status) $COMPOSE -p "$PROJECT" -f compose.yaml ps ;;
  logs) $COMPOSE -p "$PROJECT" -f compose.yaml logs -f ;;
  *)
    echo "usage: $0 up | down | reset | status | logs | runner-up <folder> | runner-down | job-log <owner/repo> | add-key" >&2
    exit 2
    ;;
esac
