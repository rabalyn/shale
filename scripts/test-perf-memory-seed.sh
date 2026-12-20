#!/bin/bash
# Tests the seeding of the memory measurement (#1448, spec DEV-190, DEV-191, DEV-192, DEV-193, DEV-194, DEV-195, DEV-196, DEV-197, DEV-198, DEV-199, DEV-200, DEV-214): the sizes, the same data for the same seed, resuming after a stop, the
# counts, the refusals of foreign folders, projects and servers, the limits of waiting, and the kinds that use an API against stand-in servers on 127.0.0.1.
# Needs python3 (3.11 or newer) and /var/tmp; starts no program of Shale and no container.
#   bash scripts/test-perf-memory-seed.sh
set -u
HERE="$(cd "$(dirname "$0")" && pwd)/perf-memory/seed"
FAILED=0
N=0
ok() { N=$((N + 1)); if [ "$1" = 0 ]; then echo "ok $N - $2"; else echo "not ok $N - $2"; FAILED=1; fi; }

python3 -c 'import sys; sys.exit(0 if sys.version_info >= (3, 11) else 1)'; ok $? "python 3.11 or newer (tomllib)"
python3 -c "import tomllib; tomllib.load(open('$HERE/sizes.toml', 'rb'))"; ok $? "sizes.toml parses"
python3 "$HERE/seed.py" --help | grep -q -- '--now'; ok $? "the command shows its options"
python3 "$HERE/seed.py" mail --size huge --dir /var/tmp/x --project shale-mail-mem-t --port 11100 --now 2026-12-01 2>&1 | grep -q 'has no size'; ok $? "an unknown size is refused with the ones the kind has"
python3 "$HERE/seed.py" nonsense --size tiny --dir /var/tmp/x >/dev/null 2>&1; [ $? -eq 2 ]; ok $? "an unknown kind is a usage error (status 2)"
# the parameters of the copies of the stacks (DEV-196): a compose command that only shows what it was given and the variables the compose files read
ROOT="$(cd "$HERE/../../.." && pwd)"
TMP=$(mktemp -d /var/tmp/shale-seedtest-XXXXXX)
trap 'rm -rf "$TMP"' EXIT
cat > "$TMP/show.sh" <<'SH'
#!/bin/sh
echo "args: $* | level=${SHALE_FORGEJO_ENV_LOG_LEVEL:-} project=$SHALE_MAIL_ENV_PROJECT$SHALE_CALDAV_ENV_PROJECT$SHALE_FORGEJO_ENV_PROJECT imaps=${SHALE_MAIL_ENV_P_IMAPS:-} caldav=${SHALE_CALDAV_ENV_PORT:-} forgejo=${SHALE_FORGEJO_ENV_P_HTTP:-}/${SHALE_FORGEJO_ENV_P_SSH:-}/${SHALE_FORGEJO_ENV_P_TLS:-} data=${SHALE_MAIL_ENV_DATA:-}${SHALE_CALDAV_ENV_DATA:-}"
SH
chmod +x "$TMP/show.sh"
out=$(SHALE_MAIL_ENV_COMPOSE="$TMP/show.sh" SHALE_MAIL_ENV_PROJECT=shale-mail-mem-t SHALE_MAIL_ENV_PORT_OFFSET=107 SHALE_MAIL_ENV_DATA=/var/tmp/x sh "$ROOT/tests/mail-env/mail-env.sh" status)
case "$out" in *"-p shale-mail-mem-t"*"project=shale-mail-mem-t imaps=11100"*"data=/var/tmp/x"*) r=0 ;; *) r=1; echo "# $out" ;; esac; ok $r "mail-env.sh: a copy has its own project, ports and data folder"
out=$(SHALE_MAIL_ENV_COMPOSE="$TMP/show.sh" sh "$ROOT/tests/mail-env/mail-env.sh" status)
case "$out" in *"-p shale-mail-env"*"imaps=10993"*"data= "*|*"-p shale-mail-env"*"imaps=10993"*"data=") r=0 ;; *) r=1; echo "# $out" ;; esac; ok $r "mail-env.sh: without the variables nothing changes"
out=$(SHALE_CALDAV_ENV_COMPOSE="$TMP/show.sh" SHALE_CALDAV_ENV_PROJECT=shale-caldav-mem-t SHALE_CALDAV_ENV_PORT=15300 sh "$ROOT/tests/caldav-env/caldav-env.sh" status)
case "$out" in *"-p shale-caldav-mem-t"*"caldav=15300"*) r=0 ;; *) r=1; echo "# $out" ;; esac; ok $r "caldav-env.sh: a copy has its own project and port"
out=$(SHALE_FORGEJO_ENV_COMPOSE="$TMP/show.sh" SHALE_FORGEJO_ENV_PROJECT=shale-forgejo-mem-t SHALE_FORGEJO_ENV_PORT=14000 sh "$ROOT/tests/forgejo-env/forgejo-env.sh" status)
case "$out" in *"-p shale-forgejo-mem-t"*"forgejo=14000/14022/14443"*) r=0 ;; *) r=1; echo "# $out" ;; esac; ok $r "forgejo-env.sh: a copy has its own project and ports (SSH +22, TLS +443)"
out=$(SHALE_FORGEJO_ENV_COMPOSE="$TMP/show.sh" sh "$ROOT/tests/forgejo-env/forgejo-env.sh" status)
case "$out" in *"-p shale-forgejo-env"*"forgejo=13000/13022/13443"*) r=0 ;; *) r=1; echo "# $out" ;; esac; ok $r "forgejo-env.sh: without the variables the ports are the old ones"
out=$(SHALE_FORGEJO_ENV_COMPOSE="$TMP/show.sh" sh "$ROOT/tests/forgejo-env/forgejo-env.sh" status)
case "$out" in *"level=Warn "*) r=0 ;; *) r=1; echo "# $out" ;; esac; ok $r "forgejo-env.sh: the log level stays Warn without the variable"
out=$(SHALE_FORGEJO_ENV_LOG_LEVEL=Info SHALE_FORGEJO_ENV_COMPOSE="$TMP/show.sh" SHALE_FORGEJO_ENV_PROJECT=shale-forgejo-mem-t SHALE_FORGEJO_ENV_PORT=14000 sh "$ROOT/tests/forgejo-env/forgejo-env.sh" status)
case "$out" in *"level=Info "*) r=0 ;; *) r=1; echo "# $out" ;; esac; ok $r "forgejo-env.sh: a copy gets the log level it asked for (Info: the router's lines)"
SHALE_FORGEJO_ENV_COMPOSE=true SHALE_FORGEJO_ENV_LOG_LEVEL='Info; x' sh "$ROOT/tests/forgejo-env/forgejo-env.sh" status >/dev/null 2>&1; [ $? -eq 2 ]; ok $? "forgejo-env.sh: a log level that is none of the five is refused (status 2)"
grep -q 'FORGEJO__log__LEVEL: ${SHALE_FORGEJO_ENV_LOG_LEVEL:-Warn}' "$ROOT/tests/forgejo-env/compose.yaml"; ok $? "compose.yaml: the level is a variable whose default is Warn"
# a stand-in for compose that writes down what it was asked: nothing is stopped
cat > "$TMP/log.sh" <<'SH'
#!/bin/sh
echo "$*" >> "$LOG"
SH
chmod +x "$TMP/log.sh"
LOG="$TMP/copy.log" SHALE_FORGEJO_ENV_COMPOSE="$TMP/log.sh" SHALE_FORGEJO_ENV_PROJECT=shale-forgejo-mem-t SHALE_FORGEJO_ENV_PORT=14000 SHALE_ENV_LOCK_FILE="$TMP/lock" sh "$ROOT/tests/forgejo-env/forgejo-env.sh" reset >/dev/null
LOG="$TMP/normal.log" SHALE_FORGEJO_ENV_COMPOSE="$TMP/log.sh" SHALE_ENV_LOCK_FILE="$TMP/lock" sh "$ROOT/tests/forgejo-env/forgejo-env.sh" reset >/dev/null
if [ "$(cat "$TMP/copy.log")" = "-p shale-forgejo-mem-t -f compose.yaml down -v" ] && grep -q '^-f runner.yaml down' "$TMP/normal.log"; then r=0; else r=1; cat "$TMP/copy.log" "$TMP/normal.log"; fi; ok $r "forgejo-env.sh: reset of a copy leaves the runner of the normal stack alone"
bad=0
SHALE_MAIL_ENV_COMPOSE=true SHALE_MAIL_ENV_PROJECT=other-x sh "$ROOT/tests/mail-env/mail-env.sh" status >/dev/null 2>&1; [ $? -eq 2 ] || bad=1
SHALE_MAIL_ENV_COMPOSE=true SHALE_MAIL_ENV_DATA=relative sh "$ROOT/tests/mail-env/mail-env.sh" status >/dev/null 2>&1; [ $? -eq 2 ] || bad=1
SHALE_CALDAV_ENV_COMPOSE=true SHALE_CALDAV_ENV_PROJECT=shale-mail-env sh "$ROOT/tests/caldav-env/caldav-env.sh" status >/dev/null 2>&1; [ $? -eq 2 ] || bad=1
SHALE_FORGEJO_ENV_COMPOSE=true SHALE_FORGEJO_ENV_PORT=abc sh "$ROOT/tests/forgejo-env/forgejo-env.sh" status >/dev/null 2>&1; [ $? -eq 2 ] || bad=1
SHALE_ZAMMAD_ENV_COMPOSE=true SHALE_ZAMMAD_ENV_PROJECT=shale-forgejo-env sh "$ROOT/tests/zammad-env/zammad-env.sh" status >/dev/null 2>&1; [ $? -eq 2 ] || bad=1
SHALE_ZAMMAD_ENV_COMPOSE=true SHALE_ZAMMAD_ENV_DIR=relative sh "$ROOT/tests/zammad-env/zammad-env.sh" status >/dev/null 2>&1; [ $? -eq 2 ] || bad=1
SHALE_MATRIX_ENV_COMPOSE=true SHALE_MATRIX_ENV_DATA=relative sh "$ROOT/tests/matrix-env/matrix-env.sh" status >/dev/null 2>&1; [ $? -eq 2 ] || bad=1
ok $bad "the stacks refuse a project of another stack, a relative folder and a port that is no number (status 2)"

while IFS= read -r line; do
  case "$line" in
    "ok "*) N=$((N + 1)); echo "ok $N - ${line#ok * - }" ;;
    "not ok "*) N=$((N + 1)); echo "not ok $N - ${line#not ok * - }"; FAILED=1 ;;
    "#"*) echo "$line" ;;
  esac
done < <(python3 "$HERE/selftest.py" 2>&1 || echo "not ok 0 - selftest.py failed")
echo "1..$N"
exit $FAILED
