#!/bin/sh
# Helper for Shale's forge test stack (FRG-220, #1338). Usage: ./forge-env.sh up|down|reset|status|tokens [forgejo lts gitea gitlab]
#   up      start the named forges (default: forgejo lts gitea; GitLab only when it is named: about 5 GB of memory and minutes to start), wait until each
#           answers, make the administrator and two tokens for it (a reader and a writer) the first time, and seed it with seed_forge.py (a seeded forge is left alone)
#   down    stop and remove the containers (the data stays in the volumes, the tokens stay in .work/)
#   reset   down, and delete the volumes and the tokens (the next up seeds everything again)
#   status  show the containers and which forges have tokens (never their values)
#   tokens  print the path of the file with the tokens (.work/tokens.env, mode 600, ignored by git: FRG-220)
# Ports (127.0.0.1 only): forgejo 18110, lts 18111, gitea 18112, gitlab 18113. The compose project is shale-forge-env; the containers are shale-forge-env-<forge>.
# up, down and reset take the machine-wide lock of the podman stacks (tests/env-lock.sh, DEV-034).
# SHALE_FORGE_ENV_COMPOSE overrides the compose command, SHALE_FORGE_ENV_ENGINE (podman, docker) the engine, SHALE_FORGE_ENV_SKIP_MEMORY_CHECK=1 the memory check of GitLab.
set -eu
cd "$(dirname "$0")"
HERE=$(pwd)
WORK="$HERE/.work"
PROJECT=shale-forge-env
ENGINE=${SHALE_FORGE_ENV_ENGINE:-podman}
DEFAULT="forgejo lts gitea"

if [ -n "${SHALE_FORGE_ENV_COMPOSE:-}" ]; then
  COMPOSE=$SHALE_FORGE_ENV_COMPOSE
elif command -v podman-compose >/dev/null 2>&1; then
  COMPOSE=podman-compose
elif command -v docker >/dev/null 2>&1; then
  COMPOSE="docker compose"
else
  echo "neither podman-compose nor docker compose was found" >&2
  exit 1
fi

# every container started below must not keep the lock's file descriptor (7): a daemon that outlived the script would hold the lock
compose() { $COMPOSE -p "$PROJECT" -f "$HERE/compose.yaml" "$@" </dev/null 7>&-; }
container() { printf '%s-%s' "$PROJECT" "$1"; }

# the facts of one forge: port, kind (what seed_forge.py and the contract cases call it), the command line tool of the server, the prefix of its tokens
port_of() { case $1 in forgejo) echo 18110 ;; lts) echo 18111 ;; gitea) echo 18112 ;; gitlab) echo 18113 ;; esac; }
kind_of() { case $1 in forgejo|lts) echo forgejo ;; gitea) echo gitea ;; gitlab) echo gitlab ;; esac; }
tool_of() { case $1 in forgejo|lts) echo forgejo ;; gitea) echo gitea ;; esac; }
prefix_of() { printf '%s' "$1" | tr '[:lower:]' '[:upper:]'; }

# the forges named on the command line, checked: an unknown name is exit 2 and nothing is started
forges() {
  # shellcheck disable=SC2086 # DEFAULT is a list of words
  if [ "$#" -eq 0 ]; then set -- $DEFAULT; fi
  for f in "$@"; do
    case $f in forgejo|lts|gitea|gitlab) ;; *) echo "unknown forge '$f': forgejo, lts, gitea or gitlab" >&2; exit 2 ;; esac
  done
  printf '%s\n' "$*"
}

# the value of NAME in tokens.env (empty when missing); only used to pass it on or to test whether it is there, never printed
has_token() { grep -q "^$1=" "$WORK/tokens.env" 2>/dev/null; }
token_value() { sed -n "s/^$1=//p" "$WORK/tokens.env"; }

# GitLab needs about 5 GB: say so in plain words instead of letting the machine swap itself to a stop
check_memory() {
  [ "${SHALE_FORGE_ENV_SKIP_MEMORY_CHECK:-}" != 1 ] || return 0
  [ -r /proc/meminfo ] || return 0
  kb=$(sed -n 's/^MemAvailable: *\([0-9]*\) kB.*/\1/p' /proc/meminfo)
  [ -n "$kb" ] || return 0
  if [ "$kb" -lt 4500000 ]; then
    echo "GitLab needs about 5 GB of memory and this machine has $((kb / 1024)) MB available: free some memory, or set SHALE_FORGE_ENV_SKIP_MEMORY_CHECK=1 to try anyway" >&2
    return 1
  fi
}

# wait_up <forge> <seconds>: until the forge answers
wait_up() {
  url="http://127.0.0.1:$(port_of "$1")"
  case $1 in gitlab) probe="$url/users/sign_in" ;; *) probe="$url/api/healthz" ;; esac
  i=0
  while [ "$i" -lt "$2" ]; do
    if curl -q -sf -o /dev/null "$probe" 2>/dev/null; then return 0; fi
    i=$((i + 5))
    sleep 5
  done
  return 1
}

# make_tokens <forge>: the administrator and the two tokens, once; the values go to tokens.env (mode 600) and nowhere else
make_tokens() {
  p=$(prefix_of "$1")
  has_token "${p}_WRITER" && has_token "${p}_READER" && return 0
  (umask 077; touch "$WORK/tokens.env")
  chmod 600 "$WORK/tokens.env"
  c=$(container "$1")
  url="http://127.0.0.1:$(port_of "$1")"
  if [ "$1" = gitlab ]; then
    "$ENGINE" cp "$HERE/gitlab-tokens.rb" "$c:/tmp/gitlab-tokens.rb" 7>&-
    out=$("$ENGINE" exec "$c" gitlab-rails runner /tmp/gitlab-tokens.rb 2>/dev/null 7>&-) || true
    printf '%s\n' "$out" | sed -n 's/^\(WRITER\|READER\)=\(.*\)$/'"$p"'_\1=\2/p' >> "$WORK/tokens.env"
  else
    tool=$(tool_of "$1")
    # the administrator `shale` has no password anybody knows: only the tokens below open the server
    if ! curl -q -sf -o /dev/null "$url/api/v1/users/shale" 2>/dev/null; then
      "$ENGINE" exec "$c" "$tool" admin user create --admin --username shale --random-password --email shale@example.test --must-change-password=false >/dev/null 7>&-
    fi
    stamp=$(date +%s)
    w=$("$ENGINE" exec "$c" "$tool" admin user generate-access-token --username shale --token-name "writer-$stamp" --scopes all --raw 2>/dev/null 7>&- | tail -n 1)
    r=$("$ENGINE" exec "$c" "$tool" admin user generate-access-token --username shale --token-name "reader-$stamp" --scopes read:repository,read:issue,read:user,read:organization --raw 2>/dev/null 7>&- | tail -n 1)
    [ -n "$w" ] && [ -n "$r" ] && printf '%s_WRITER=%s\n%s_READER=%s\n' "$p" "$w" "$p" "$r" >> "$WORK/tokens.env"
    w=
    r=
  fi
  if ! { has_token "${p}_WRITER" && has_token "${p}_READER"; }; then
    echo "the tokens of $1 could not be made (see: $COMPOSE -p $PROJECT -f compose.yaml logs $1)" >&2
    return 1
  fi
  # the address goes next to its tokens, so a test reads one file
  grep -q "^${p}_URL=" "$WORK/tokens.env" || printf '%s_URL=%s\n' "$p" "$url" >> "$WORK/tokens.env"
}

up() {
  names=$(forges "$@")
  case " $names " in *" gitlab "*) check_memory || exit 1 ;; esac
  command -v python3 >/dev/null 2>&1 || { echo "python3 is needed (it seeds the forges)" >&2; exit 1; }
  mkdir -p "$WORK"
  limit=${SHALE_ENV_UP_TIMEOUT:-900}
  case " $names " in *" gitlab "*) limit=${SHALE_ENV_UP_TIMEOUT:-2400} ;; esac
  # shellcheck disable=SC2086 # the names are words
  SHALE_ENV_UP_TIMEOUT=$limit shale_env_limited "${COMPOSE%% *}" "$PROJECT" $COMPOSE -p "$PROJECT" -f "$HERE/compose.yaml" up -d $names </dev/null 7>&-
  for f in $names; do
    wait=300
    [ "$f" != gitlab ] || wait=${SHALE_FORGE_ENV_GITLAB_WAIT:-1500}
    echo "waiting for $f on http://127.0.0.1:$(port_of "$f") ..."
    wait_up "$f" "$wait" || { echo "$f did not come up on 127.0.0.1:$(port_of "$f") (see: $COMPOSE -p $PROJECT -f compose.yaml logs $f)" >&2; exit 1; }
    make_tokens "$f" || exit 1
    p=$(prefix_of "$f")
    # the seeder gets the writer on its standard input: never in an argument, never in the environment
    printf '%s\n' "$(token_value "${p}_WRITER")" | python3 -I "$HERE/seed_forge.py" seed "$(kind_of "$f")" "http://127.0.0.1:$(port_of "$f")" || { echo "the seed of $f failed (see above; reset and up again to start over)" >&2; exit 1; }
  done
  echo "Forge test environment is up: $names. See tests/forge-env/README.md; the tokens are in $WORK/tokens.env"
}

# shellcheck disable=SC1091 # the scripts of the stacks next to this one
case "${1:-}" in up|down|reset) . ../env-lock.sh; . ../env-up.sh; shale_env_lock ;; esac

case "${1:-}" in
  up) shift; up "$@" ;;
  down) compose down ;;
  reset)
    compose down -v
    rm -f "$WORK/tokens.env"
    ;;
  status)
    compose ps || true
    for f in $DEFAULT gitlab; do
      p=$(prefix_of "$f")
      if has_token "${p}_WRITER" && has_token "${p}_READER"; then echo "tokens of $f: made ($WORK/tokens.env)"; else echo "tokens of $f: none"; fi
    done
    ;;
  tokens) echo "$WORK/tokens.env" ;;
  *)
    echo "usage: $0 up|down|reset|status|tokens [forgejo lts gitea gitlab]" >&2
    exit 2
    ;;
esac
