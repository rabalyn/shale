#!/bin/sh
# Helper for Shale's XWiki test environment (DEV-098, #867): a stock XWiki Standard (the version of the office's
# XWiki, pinned in compose.yaml, no extension) on PostgreSQL, on 127.0.0.1:18080 only, with made-up pages. It is what the XWiki export
# (#869) is tested against. Usage: ./xwiki-env.sh up | down | reset | status | logs
#   up      write .work/xwiki.cfg (the image's own xwiki.cfg plus the password of `superadmin`), start the containers,
#           wait until XWiki answers on /rest/ (the first start builds the database and takes minutes), seed the pages
#   down    stop and remove the containers (the data stays in the volumes)
#   reset   down, and delete the volumes and .work/ too (the next up makes a fresh XWiki and seeds it again)
#   status  show the containers
#   logs    follow the log of the XWiki container
# The accounts are `superadmin` and the local user `shale` with the passwords below (test accounts of a throw-away server
# that listens on 127.0.0.1 only). Memory: the stack takes about 2 GB (XWiki's JVM with a 1 GB heap, its embedded Solr, PostgreSQL); never start
# it beside a full `cargo test` or a clippy build on a small machine, and never two copies.
# up, down and reset take the machine-wide lock of the podman stacks (tests/env-lock.sh, DEV-034) and `up` its time
# limit for the start of the containers (tests/env-up.sh, DEV-095, SHALE_ENV_UP_TIMEOUT; the wait for XWiki's own
# start-up has its own limit, SHALE_XWIKI_ENV_WAIT, 600 seconds).
# SHALE_XWIKI_ENV_COMPOSE overrides the compose command, e.g. SHALE_XWIKI_ENV_COMPOSE="docker compose".
set -eu
cd "$(dirname "$0")"
HERE=$(pwd)
WORK="$HERE/.work"
PORT=18080
URL="http://127.0.0.1:$PORT"
ADMIN=superadmin
ADMIN_PASSWORD=shale-xwiki-env-admin-1
# the local account the export tests log in with: it alone may edit (the seed writes the right below)
USER_NAME=shale
USER_PASSWORD=shale-xwiki-env-user-1
IMAGE=docker.io/library/xwiki:18.4.8-postgres-tomcat

if [ -n "${SHALE_XWIKI_ENV_COMPOSE:-}" ]; then
  COMPOSE=$SHALE_XWIKI_ENV_COMPOSE
elif command -v podman-compose >/dev/null 2>&1; then
  COMPOSE=podman-compose
elif command -v docker >/dev/null 2>&1; then
  COMPOSE="docker compose"
else
  echo "neither podman-compose nor docker compose was found" >&2
  exit 1
fi
case ${COMPOSE%% *} in docker*) ENGINE=docker ;; *) ENGINE=podman ;; esac

# every container started below must not keep the lock's file descriptor (7): a daemon that outlived the script would hold the lock
compose() { $COMPOSE -f compose.yaml "$@" 7>&-; }

# the stock xwiki.cfg of the image, with the web path of a ROOT deployment and the superadmin's password
write_cfg() {
  mkdir -p "$WORK"
  (umask 077; $ENGINE run --rm --entrypoint cat "$IMAGE" /usr/local/tomcat/webapps/ROOT/WEB-INF/xwiki.cfg 7>&- \
    | sed -e 's~#\? \?xwiki.webapppath \?=.*~xwiki.webapppath=~g' \
          -e "s~#\? \?xwiki.superadminpassword \?=.*~xwiki.superadminpassword=$ADMIN_PASSWORD~g" > "$WORK/xwiki.cfg")
  grep -q "^xwiki.superadminpassword=$ADMIN_PASSWORD$" "$WORK/xwiki.cfg" || { echo "the stock xwiki.cfg has no line for the superadmin password" >&2; return 1; }
}

# api <method> <path> [curl options…]: one REST call as superadmin; the body of the answer on stdout
api() {
  _m=$1; _p=$2; shift 2
  curl -q -sS -X "$_m" -u "$ADMIN:$ADMIN_PASSWORD" "$URL/rest$_p" "$@"
}

# wait_http <seconds>: until the REST API lists the wikis (the database is built, the main wiki is there)
wait_http() {
  i=0
  while [ "$i" -lt "$1" ]; do
    if curl -q -sf -o /dev/null -u "$ADMIN:$ADMIN_PASSWORD" "$URL/rest/wikis/xwiki/spaces" 2>/dev/null; then return 0; fi
    i=$((i + 5))
    sleep 5
  done
  return 1
}

# put_page <space path, e.g. ShaleEnvSeed/spaces/Handbook> <title> <content>: a page named WebHome of that space (XWiki 2.1 syntax)
put_page() {
  _body=$(printf '<page xmlns="http://www.xwiki.org"><title>%s</title><syntax>xwiki/2.1</syntax><content>%s</content></page>' "$2" "$3")
  api PUT "/wikis/xwiki/spaces/$1/pages/WebHome" -H 'Content-Type: application/xml' --data-binary "$_body" -o /dev/null -w '%{http_code}'
}

# post_object <page path> <XML of the object>: adds an object to a page of the wiki, as superadmin
post_object() {
  _code=$(api POST "/wikis/xwiki/spaces/$1/objects" -H 'Content-Type: application/xml' --data-binary "$2" -o /dev/null -w '%{http_code}')
  [ "$_code" = 201 ] || { echo "adding an object to $1 answered $_code" >&2; return 1; }
}

# the local user `shale`, and the right that only it (besides superadmin, who may do everything) may edit: a stock XWiki without
# a flavor lets everybody, even an anonymous visitor, edit, and the tests must see a server that asks for a login
seed_account() {
  api PUT "/wikis/xwiki/spaces/XWiki/pages/$USER_NAME" -H 'Content-Type: application/xml' --data-binary '<page xmlns="http://www.xwiki.org"><title>Shale test user</title></page>' -o /dev/null
  post_object "XWiki/pages/$USER_NAME" "<object xmlns=\"http://www.xwiki.org\"><className>XWiki.XWikiUsers</className><property name=\"first_name\"><value>Shale</value></property><property name=\"last_name\"><value>Test</value></property><property name=\"password\"><value>$USER_PASSWORD</value></property><property name=\"active\"><value>1</value></property></object>" || return 1
  api PUT "/wikis/xwiki/spaces/XWiki/pages/XWikiPreferences" -H 'Content-Type: application/xml' --data-binary '<page xmlns="http://www.xwiki.org"><title>Preferences</title></page>' -o /dev/null
  post_object "XWiki/pages/XWikiPreferences" "<object xmlns=\"http://www.xwiki.org\"><className>XWiki.XWikiGlobalRights</className><property name=\"levels\"><value>edit</value></property><property name=\"users\"><value>XWiki.$USER_NAME</value></property><property name=\"allow\"><value>1</value></property></object>" || return 1
}

# the pages the tests start from: made up, in the space ShaleEnvSeed (the tests make their own spaces for what they write)
seed() {
  # an already seeded server (a second up) keeps its pages
  if curl -q -sf -o /dev/null -u "$ADMIN:$ADMIN_PASSWORD" "$URL/rest/wikis/xwiki/spaces/ShaleEnvSeed/pages/WebHome" 2>/dev/null; then return 0; fi
  seed_account || return 1
  _ok=201
  [ "$(put_page ShaleEnvSeed 'Seed home' 'The seed space of the Shale test environment. Everything here is made up.')" = $_ok ] || return 1
  [ "$(put_page ShaleEnvSeed/spaces/Handbook 'Handbook' '= Handbook =\n\nA nested page. See [[Printers>>doc:ShaleEnvSeed.Handbook.Printers.WebHome]].')" = $_ok ] || return 1
  [ "$(put_page ShaleEnvSeed/spaces/Handbook/spaces/Printers 'Printers' 'The printers are on the second floor.')" = $_ok ] || return 1
  printf 'made-up attachment of the Shale test environment\n' > "$WORK/seed-note.txt"
  _code=$(api PUT "/wikis/xwiki/spaces/ShaleEnvSeed/pages/WebHome/attachments/seed-note.txt" -H 'Content-Type: text/plain' --data-binary "@$WORK/seed-note.txt" -o /dev/null -w '%{http_code}')
  [ "$_code" = 201 ] || { echo "the seed attachment answered $_code" >&2; return 1; }
}

# no container started below may keep the lock's file descriptor (7)
case "${1:-}" in up|down|reset) . ../env-lock.sh; . ../env-up.sh; shale_env_lock ;; esac

case "${1:-}" in
  up)
    write_cfg
    # shellcheck disable=SC2086 # COMPOSE is a command and its words
    shale_env_limited "${COMPOSE%% *}" shale-xwiki-env $COMPOSE -f compose.yaml up -d 7>&-
    wait_http "${SHALE_XWIKI_ENV_WAIT:-600}" || { echo "XWiki did not come up on $URL (see: $0 logs)" >&2; exit 1; }
    seed || { echo "the seed pages could not be made" >&2; exit 1; }
    echo "XWiki test environment is up on $URL. See tests/xwiki-env/README.md for the accounts."
    ;;
  down) compose down ;;
  reset)
    compose down -v
    rm -rf "$WORK"
    ;;
  status) compose ps ;;
  logs) compose logs -f xwiki ;;
  *)
    echo "usage: $0 up | down | reset | status | logs" >&2
    exit 2
    ;;
esac
