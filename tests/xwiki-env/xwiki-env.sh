#!/bin/sh
# Helper for Shale's XWiki test environment (DEV-100, #867, #1172): XWiki Standard with its default flavor (the version and the flavor of
# the office's XWiki, pinned here and in compose.yaml) on PostgreSQL, on 127.0.0.1:18190 only, with made-up pages. It is what the XWiki export
# (#869) is tested against. Usage: ./xwiki-env.sh up | down | reset | forget | status | logs
#   up      write .work/xwiki.cfg (the image's own xwiki.cfg plus the password of `superadmin`) and .work/xwiki.properties (the image's own plus
#           `distribution.job.interactive=false` and `distribution.defaultUI=<the flavor, pinned>`, which make XWiki install the flavor by itself
#           at its first start, no Distribution Wizard click), start the containers, wait until XWiki answers on /rest/ and, at the first start,
#           until the flavor is installed (it downloads a few hundred extensions, 10 to 30 minutes, SHALE_XWIKI_ENV_FLAVOR_WAIT), seed the pages.
#           It then writes the list of the installed extensions (.work/installed-extensions.txt) and, when there is no snapshot yet, takes one:
#           the two volumes as tar files in the cache folder (SHALE_XWIKI_ENV_CACHE, default ~/.cache/shale-xwiki-env), named by the pins. A
#           run that finds a snapshot but no volumes restores it, offline (a minute or two), and checks that the installed extensions are
#           the recorded ones (drift fails the run: forget the snapshot to make a new one). SHALE_XWIKI_ENV_NO_SNAPSHOT=1 neither reads nor writes one.
#   down    stop and remove the containers (the data stays in the volumes)
#   reset   down, and delete the volumes and .work/ too (the next up restores the snapshot, with the flavor, without a download)
#   forget  delete the snapshot (the next up after a reset installs the flavor from the network again)
#   status  show the containers
#   logs    follow the log of the XWiki container
# The accounts are `superadmin` and the local user `shale` with the passwords below (test accounts of a throw-away server
# that listens on 127.0.0.1 only). Memory: the stack takes about 2 GB (XWiki's JVM with a 1 GB heap, its embedded Solr, PostgreSQL); never start
# it beside a full `cargo test` or a clippy build on a small machine, and never two copies.
# up, down and reset take the machine-wide lock of the podman stacks (tests/env-lock.sh, DEV-034) and `up` its time
# limit for the start of the containers (tests/env-up.sh, DEV-095, SHALE_ENV_UP_TIMEOUT; the wait for XWiki's own
# start-up has its own limit, SHALE_XWIKI_ENV_WAIT, 600 seconds).
# SHALE_XWIKI_ENV_COMPOSE overrides the compose command, e.g. SHALE_XWIKI_ENV_COMPOSE="docker compose".
# A copy for the memory measurement (#1448, DEV-213): SHALE_XWIKI_ENV_PROJECT (must begin with shale-xwiki-mem-; `reset` deletes the project's volumes, never
# the normal ones), SHALE_XWIKI_ENV_PORT (on 127.0.0.1) and SHALE_XWIKI_ENV_DIR (an absolute folder for .work/). A copy only RESTORES the offline snapshot
# (the cache folder): with no snapshot `up` stops and says so, it never installs the flavor from the network, never takes or forgets a snapshot, and it does not pull an image.
# Without these three variables everything is as it was.
set -eu
cd "$(dirname "$0")"
HERE=$(pwd)
PROJECT=${SHALE_XWIKI_ENV_PROJECT:-shale-xwiki-env}
COPY=0
case $PROJECT in
  shale-xwiki-env) ;;
  shale-xwiki-mem-[a-z0-9]*)
    case $PROJECT in *[!a-z0-9-]*) echo "SHALE_XWIKI_ENV_PROJECT must be lower case letters, digits and - (got '$PROJECT')" >&2; exit 2 ;; esac
    COPY=1 ;;
  *) echo "SHALE_XWIKI_ENV_PROJECT must be shale-xwiki-env or begin with shale-xwiki-mem- (reset deletes the project's volumes; got '$PROJECT')" >&2; exit 2 ;;
esac
WORK="$HERE/.work"
PORT=18190
if [ "$COPY" = 1 ]; then
  PORT=${SHALE_XWIKI_ENV_PORT:?a copy needs SHALE_XWIKI_ENV_PORT}
  case $PORT in '' | *[!0-9]*) echo "SHALE_XWIKI_ENV_PORT must be a port number" >&2; exit 2 ;; esac
  [ "$PORT" != 18190 ] || { echo "SHALE_XWIKI_ENV_PORT of a copy must not be the normal stack's 18190" >&2; exit 2; }
  case ${SHALE_XWIKI_ENV_DIR:?a copy needs SHALE_XWIKI_ENV_DIR} in /*) ;; *) echo "SHALE_XWIKI_ENV_DIR must be an absolute path" >&2; exit 2 ;; esac
  WORK="$SHALE_XWIKI_ENV_DIR/.work"
  export SHALE_XWIKI_ENV_PORT=$PORT SHALE_XWIKI_ENV_WORK=$WORK
fi
export SHALE_XWIKI_ENV_PROJECT=$PROJECT
URL="http://127.0.0.1:$PORT"
ADMIN=superadmin
ADMIN_PASSWORD=shale-xwiki-env-admin-1
# the local account the export tests log in with: it alone may edit (the seed writes the right below)
USER_NAME=shale
USER_PASSWORD=shale-xwiki-env-user-1
# a second made-up account of a colleague: the browser check of the pages (tests/xwiki-env/browser.sh, XWIKI-170) opens and edits a page as a person
# who did not push it. It may edit like `shale`.
COLLEAGUE_NAME=colleague
COLLEAGUE_PASSWORD=shale-xwiki-env-colleague-1
IMAGE=docker.io/library/xwiki:18.4.8-postgres-tomcat
# the default flavor of the office, the Standard flavor: the XAR org.xwiki.platform:xwiki-platform-distribution-flavor-mainwiki at the version of the
# image (https://nexus.xwiki.org/nexus/content/groups/public/org/xwiki/platform/xwiki-platform-distribution-flavor-mainwiki/18.4.8/). Move it with IMAGE.
FLAVOR_ID=org.xwiki.platform:xwiki-platform-distribution-flavor-mainwiki
FLAVOR_VERSION=18.4.8
# the snapshot of the stack with the flavor (see up) is named by what it was made from, so a moved pin finds none
CACHE=${SHALE_XWIKI_ENV_CACHE:-${XDG_CACHE_HOME:-${HOME:-/tmp}/.cache}/shale-xwiki-env}
SNAP="$CACHE/$(echo "${IMAGE##*/}" | tr ':' '-')--flavor-$FLAVOR_VERSION"
VOLUME_DB=$PROJECT-db
VOLUME_DATA=$PROJECT-data
# the image that copies the volumes to and from the snapshot (the one of the database, which the stack has pulled anyway)
HELPER=docker.io/library/postgres:17.12-alpine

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
PULL=""
[ "$COPY" = 0 ] || PULL="--pull=never"

# every container started below must not keep the lock's file descriptor (7): a daemon that outlived the script would hold the lock
compose() { $COMPOSE -p "$PROJECT" -f compose.yaml "$@" 7>&-; }

# the stock xwiki.cfg of the image, with the web path of a ROOT deployment and the superadmin's password
write_cfg() {
  mkdir -p "$WORK"
  (umask 077; $ENGINE run --rm $PULL --entrypoint cat "$IMAGE" /usr/local/tomcat/webapps/ROOT/WEB-INF/xwiki.cfg 7>&- \
    | sed -e 's~#\? \?xwiki.webapppath \?=.*~xwiki.webapppath=~g' \
          -e "s~#\? \?xwiki.superadminpassword \?=.*~xwiki.superadminpassword=$ADMIN_PASSWORD~g" > "$WORK/xwiki.cfg")
  grep -q "^xwiki.superadminpassword=$ADMIN_PASSWORD$" "$WORK/xwiki.cfg" || { echo "the stock xwiki.cfg has no line for the superadmin password" >&2; return 1; }
}

# the stock xwiki.properties of the image, with what its start-up script sets itself (that script copies a file of the data folder over its
# result, so the file must carry those lines too) and the two lines that install the flavor at the first start without a wizard
write_props() {
  mkdir -p "$WORK"
  (umask 077; $ENGINE run --rm $PULL --entrypoint cat "$IMAGE" /usr/local/tomcat/webapps/ROOT/WEB-INF/xwiki.properties 7>&- \
    | sed -e 's~#\? \?environment.permanentDirectory \?=.*~environment.permanentDirectory=/usr/local/xwiki/data~g' \
          -e 's~#\? \?openoffice.autoStart \?=.*~openoffice.autoStart=true~g' \
          -e 's~#\? \?distribution.job.interactive \?=.*~distribution.job.interactive=false~g' \
          -e "s~#\? \?distribution.defaultUI \?=.*~distribution.defaultUI=$FLAVOR_ID/$FLAVOR_VERSION~g" > "$WORK/xwiki.properties")
  for line in environment.permanentDirectory=/usr/local/xwiki/data distribution.job.interactive=false "distribution.defaultUI=$FLAVOR_ID/$FLAVOR_VERSION"; do
    grep -qxF "$line" "$WORK/xwiki.properties" || { echo "the stock xwiki.properties has no line for $line" >&2; return 1; }
  done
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

# the local user `shale`, and the right that it may edit (a wiki without a flavor lets everybody, even an anonymous visitor, edit, and the
# tests must see a server that asks for a login; the flavor's own rights already ask for one, and this one is the same for `shale`)
# the page of a local user: made by `seed_user <name> <password> <first name>`
seed_user() {
  api PUT "/wikis/xwiki/spaces/XWiki/pages/$1" -H 'Content-Type: application/xml' --data-binary "<page xmlns=\"http://www.xwiki.org\"><title>$3 test user</title></page>" -o /dev/null
  post_object "XWiki/pages/$1" "<object xmlns=\"http://www.xwiki.org\"><className>XWiki.XWikiUsers</className><property name=\"first_name\"><value>$3</value></property><property name=\"last_name\"><value>Test</value></property><property name=\"password\"><value>$2</value></property><property name=\"active\"><value>1</value></property></object>" || return 1
}

seed_account() {
  seed_user "$USER_NAME" "$USER_PASSWORD" Shale || return 1
  seed_user "$COLLEAGUE_NAME" "$COLLEAGUE_PASSWORD" Colleague || return 1
  # the flavor has this page already (and its own rights): a PUT of a bare page is only for a wiki without one
  if [ "$(api GET "/wikis/xwiki/spaces/XWiki/pages/XWikiPreferences" -o /dev/null -w '%{http_code}')" = 404 ]; then
    api PUT "/wikis/xwiki/spaces/XWiki/pages/XWikiPreferences" -H 'Content-Type: application/xml' --data-binary '<page xmlns="http://www.xwiki.org"><title>Preferences</title></page>' -o /dev/null
  fi
  post_object "XWiki/pages/XWikiPreferences" "<object xmlns=\"http://www.xwiki.org\"><className>XWiki.XWikiGlobalRights</className><property name=\"levels\"><value>edit</value></property><property name=\"users\"><value>XWiki.$USER_NAME,XWiki.$COLLEAGUE_NAME</value></property><property name=\"allow\"><value>1</value></property></object>" || return 1
}

# a server seeded before the colleague existed gets the account on the next `up`
seed_colleague_late() {
  [ "$(api GET "/wikis/xwiki/spaces/XWiki/pages/$COLLEAGUE_NAME" -o /dev/null -w '%{http_code}')" = 404 ] || return 0
  seed_user "$COLLEAGUE_NAME" "$COLLEAGUE_PASSWORD" Colleague || return 1
  post_object "XWiki/pages/XWikiPreferences" "<object xmlns=\"http://www.xwiki.org\"><className>XWiki.XWikiGlobalRights</className><property name=\"levels\"><value>edit</value></property><property name=\"users\"><value>XWiki.$COLLEAGUE_NAME</value></property><property name=\"allow\"><value>1</value></property></object>" || return 1
}

# the pages the tests start from: made up, in the space ShaleEnvSeed (the tests make their own spaces for what they write)
seed() {
  # an already seeded server (a second up) keeps its pages
  if curl -q -sf -o /dev/null -u "$ADMIN:$ADMIN_PASSWORD" "$URL/rest/wikis/xwiki/spaces/ShaleEnvSeed/pages/WebHome" 2>/dev/null; then seed_colleague_late; return; fi
  seed_account || return 1
  _ok=201
  [ "$(put_page ShaleEnvSeed 'Seed home' 'The seed space of the Shale test environment. Everything here is made up.')" = $_ok ] || return 1
  [ "$(put_page ShaleEnvSeed/spaces/Handbook 'Handbook' '= Handbook =\n\nA nested page. See [[Printers>>doc:ShaleEnvSeed.Handbook.Printers.WebHome]].')" = $_ok ] || return 1
  [ "$(put_page ShaleEnvSeed/spaces/Handbook/spaces/Printers 'Printers' 'The printers are on the second floor.')" = $_ok ] || return 1
  printf 'made-up attachment of the Shale test environment\n' > "$WORK/seed-note.txt"
  _code=$(api PUT "/wikis/xwiki/spaces/ShaleEnvSeed/pages/WebHome/attachments/seed-note.txt" -H 'Content-Type: text/plain' --data-binary "@$WORK/seed-note.txt" -o /dev/null -w '%{http_code}')
  [ "$_code" = 201 ] || { echo "the seed attachment answered $_code" >&2; return 1; }
}

# probe <Groovy code, without < > &>: runs it as superadmin on a page of the wiki and prints what the page renders (HTML)
probe() {
  _code=$(api PUT "/wikis/xwiki/spaces/ShaleEnvProbe/pages/WebHome" -H 'Content-Type: application/xml' \
    --data-binary "<page xmlns=\"http://www.xwiki.org\"><title>Probe</title><syntax>xwiki/2.1</syntax><content>{{groovy}}$1{{/groovy}}</content></page>" -o /dev/null -w '%{http_code}') || return 1
  case $_code in 201|202) ;; *) echo "the probe page was not saved: $_code" >&2; return 1 ;; esac
  curl -q -sS -u "$ADMIN:$ADMIN_PASSWORD" "$URL/bin/get/ShaleEnvProbe/WebHome?xpage=plain"
}

# extensions: the installed extensions as "id@version", one per line, sorted (nothing when XWiki cannot say yet)
extensions() {
  probe 'println "EXT=" + services.extension.installed.installedExtensions.collect { it.id.id + "@" + it.id.version }.sort().join(",") + ";"' 2>/dev/null \
    | sed -n 's~.*EXT=\([^;]*\);.*~\1~p' | tr ',' '\n' | sort
}

# install_flavor <seconds>: XWiki installs the flavor by itself (xwiki.properties) once a page of the wiki is asked for; wait, polling, until
# the flavor is among the installed extensions (a condition, never a fixed sleep)
install_flavor() {
  echo "Installing the flavor $FLAVOR_ID/$FLAVOR_VERSION (first start: downloads a few hundred extensions, takes 10 to 30 minutes)..."
  i=0
  while [ "$i" -lt "$1" ]; do
    curl -q -sf -o /dev/null "$URL/bin/view/Main/" 2>/dev/null || true
    if extensions | grep -qxF "$FLAVOR_ID@$FLAVOR_VERSION"; then return 0; fi
    i=$((i + 15))
    sleep 15
  done
  echo "the flavor was not installed after $1 seconds (see: $0 logs)" >&2
  return 1
}

# the volumes as tar files in $SNAP (XWiki and the database stopped, so the copy is consistent), and back
vol_exists() { $ENGINE volume inspect "$1" >/dev/null 2>&1; }
snapshot_save() {
  _tmp="$SNAP.tmp"
  rm -rf "$_tmp"; mkdir -p "$_tmp"
  compose stop
  $ENGINE run --rm -v "$VOLUME_DATA:/v:ro" -v "$_tmp:/out:Z" "$HELPER" sh -c 'cd /v && tar -cf /out/data.tar --exclude=./data/xwiki.cfg --exclude=./data/xwiki.properties .' 7>&-
  $ENGINE run --rm -v "$VOLUME_DB:/v:ro" -v "$_tmp:/out:Z" "$HELPER" sh -c 'cd /v && tar -cf /out/db.tar .' 7>&-
  cp "$WORK/installed-extensions.txt" "$_tmp/extensions.txt"
  rm -rf "$SNAP"; mv "$_tmp" "$SNAP"
  echo "Snapshot of the stack with the flavor: $SNAP"
}
snapshot_restore() {
  echo "Restoring the snapshot $SNAP (no download)..."
  for v in "$VOLUME_DATA" "$VOLUME_DB"; do $ENGINE volume create "$v" >/dev/null 7>&-; done
  $ENGINE run --rm -v "$VOLUME_DATA:/v" -v "$SNAP:/in:ro,Z" "$HELPER" sh -c 'cd /v && tar -xpf /in/data.tar' 7>&-
  $ENGINE run --rm -v "$VOLUME_DB:/v" -v "$SNAP:/in:ro,Z" "$HELPER" sh -c 'cd /v && tar -xpf /in/db.tar' 7>&-
}

# record the installed extensions in .work/installed-extensions.txt, require the flavor, and compare with the snapshot's list: drift fails
check_extensions() {
  extensions > "$WORK/installed-extensions.txt"
  grep -qxF "$FLAVOR_ID@$FLAVOR_VERSION" "$WORK/installed-extensions.txt" || { echo "the flavor $FLAVOR_ID@$FLAVOR_VERSION is not installed" >&2; return 1; }
  if [ -f "$SNAP/extensions.txt" ] && ! diff "$SNAP/extensions.txt" "$WORK/installed-extensions.txt" >&2; then
    echo "the installed extensions differ from the snapshot's list (above: < snapshot, > now); '$0 reset' restores the snapshot, '$0 forget' drops it" >&2
    return 1
  fi
}

# no container started below may keep the lock's file descriptor (7)
case "${1:-}" in up|down|reset) . ../env-lock.sh; . ../env-up.sh; shale_env_lock ;; esac

case "${1:-}" in
  up)
    if [ "$COPY" = 1 ]; then
      # a copy restores the snapshot or does not start: no download, no write to the cache folder
      [ -z "${SHALE_XWIKI_ENV_NO_SNAPSHOT:-}" ] || { echo "a copy needs the snapshot: SHALE_XWIKI_ENV_NO_SNAPSHOT is not for a copy" >&2; exit 1; }
      [ -f "$SNAP/data.tar" ] && [ -f "$SNAP/db.tar" ] || { echo "no snapshot of the stack in $CACHE: a copy never installs the flavor from the network; start the normal stack once (up) to make one" >&2; exit 3; }
      [ -d "$SHALE_XWIKI_ENV_DIR" ] || mkdir -p "$SHALE_XWIKI_ENV_DIR"
      mkdir -p "$WORK"
      : > "$WORK/.shale-xwiki-env"
    fi
    write_cfg
    write_props
    use_snapshot=1
    [ -z "${SHALE_XWIKI_ENV_NO_SNAPSHOT:-}" ] || use_snapshot=0
    # a snapshot and no volumes: the flavor comes back from the snapshot, not from the network
    if [ "$use_snapshot" = 1 ] && [ -f "$SNAP/data.tar" ] && [ -f "$SNAP/db.tar" ] && ! vol_exists "$VOLUME_DATA" && ! vol_exists "$VOLUME_DB"; then
      snapshot_restore
      : > "$WORK/flavor-installed"
    fi
    # shellcheck disable=SC2086 # COMPOSE is a command and its words
    shale_env_limited "${COMPOSE%% *}" shale-xwiki-env $COMPOSE -p "$PROJECT" -f compose.yaml up -d 7>&-
    wait_http "${SHALE_XWIKI_ENV_WAIT:-600}" || { echo "XWiki did not come up on $URL (see: $0 logs)" >&2; exit 1; }
    if [ ! -f "$WORK/flavor-installed" ]; then
      install_flavor "${SHALE_XWIKI_ENV_FLAVOR_WAIT:-3600}" || exit 1
      : > "$WORK/flavor-installed"
    fi
    seed || { echo "the seed pages could not be made" >&2; exit 1; }
    check_extensions || exit 1
    api DELETE "/wikis/xwiki/spaces/ShaleEnvProbe/pages/WebHome" -o /dev/null || true
    if [ "$COPY" = 0 ] && [ "$use_snapshot" = 1 ] && [ ! -f "$SNAP/data.tar" ]; then
      snapshot_save
      # shellcheck disable=SC2086
      shale_env_limited "${COMPOSE%% *}" shale-xwiki-env $COMPOSE -p "$PROJECT" -f compose.yaml up -d 7>&-
      wait_http "${SHALE_XWIKI_ENV_WAIT:-600}" || { echo "XWiki did not come up again on $URL (see: $0 logs)" >&2; exit 1; }
    fi
    echo "XWiki test environment is up on $URL. See tests/xwiki-env/README.md for the accounts."
    ;;
  down) compose down ;;
  reset)
    # a copy removes its own volumes and its own folder, which must carry its marker; the cache folder is never touched
    if [ "$COPY" = 1 ] && [ -e "$WORK" ] && [ ! -f "$WORK/.shale-xwiki-env" ]; then echo "$WORK is not a folder of this script (no .shale-xwiki-env): not touching it" >&2; exit 1; fi
    compose down -v
    rm -rf "$WORK"
    ;;
  forget)
    [ "$COPY" = 0 ] || { echo "a copy never forgets the snapshot" >&2; exit 2; }
    rm -rf "$SNAP" "$SNAP.tmp" ;;
  status) compose ps ;;
  logs) compose logs -f xwiki ;;
  *)
    echo "usage: $0 up | down | reset | forget | status | logs" >&2
    exit 2
    ;;
esac
