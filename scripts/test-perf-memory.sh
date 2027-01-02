#!/bin/bash
# Tests the memory harness of #1448 (spec DEV-201, DEV-202, DEV-203, DEV-204, DEV-205, DEV-206, DEV-207): the sampler (window maximum, settled value, peak, ended processes, kinds, a real PSS read
# from inside `unshare -rn` of an undumpable child, the refusal of foreign processes), the data format and its validator, the guards, the folders and their cleanup,
# the stage (resume, limits, status), the points table, the charts, the vault additions, and the profile on disk of tests/ui-env/ui-env.sh (dry run). It starts no Shale, no
# display, no container and runs no cargo; no test looks at the clock (DEV-130).
#   bash scripts/test-perf-memory.sh
set -u
HERE="$(cd "$(dirname "$0")" && pwd)"
TMP=$(mktemp -d "${TMPDIR:-/var/tmp}/shale-perf-memory-test.XXXXXX")
trap 'rm -rf "$TMP"' EXIT
# the X helper that the self tests build goes with this folder, not to a fixed place in the temp folder
export XRIG="$TMP/xrig"
FAILED=0
N=0
ok() { N=$((N + 1)); if [ "$1" = 0 ]; then echo "ok $N - $2"; else echo "not ok $N - $2"; FAILED=1; fi; }

for f in "$HERE"/perf-memory/*.py; do python3 -m py_compile "$f" 2> "$TMP/err"; ok $? "$(basename "$f") compiles"; done
find "$HERE/perf-memory" -name __pycache__ -prune -exec rm -rf {} + 2> /dev/null

# the Python tests print their own TAP lines
python3 "$HERE/perf-memory/memory.py" selftest > "$TMP/self.txt" 2>&1
RC=$?
while IFS= read -r line; do
  case $line in
    "ok "*) N=$((N + 1)); echo "ok $N - ${line#ok * - }" ;;
    "not ok "*) N=$((N + 1)); echo "not ok $N - ${line#not ok * - }"; FAILED=1 ;;
    1..*) ;;
    *) echo "# $line" ;;
  esac
done < "$TMP/self.txt"
ok $RC "memory.py selftest ends with status 0"
find "$HERE/perf-memory" -name __pycache__ -prune -exec rm -rf {} + 2> /dev/null

# the profile on disk of ui-env.sh (DEV-206), in the dry run (no engine, no container)
UI="$HERE/../tests/ui-env/ui-env.sh"
printf '#!/bin/sh\nexit 0\n' > "$TMP/shale"; chmod 755 "$TMP/shale"
mkdir "$TMP/home"
ui() { HOME="$TMP/home" SHALE="$TMP/shale" SHALE_UI_ENV_DRY_RUN=1 bash "$UI" run "$@" -- x; }
ui > "$TMP/default.txt" 2> /dev/null; ok $? "ui-env run (dry run) without --profile"
grep -qx -- '--tmpfs' "$TMP/default.txt" && grep -qx -- '/profile:rw,mode=0700,size=1g,nosuid,nodev,U' "$TMP/default.txt"; ok $? "the default profile is still the 1 GB memory disk"
mkdir "$TMP/p1"
ui --profile "$TMP/p1" > "$TMP/p1.txt" 2> /dev/null; ok $? "--profile with an empty folder"
grep -qx -- "$TMP/p1:/profile:rw" "$TMP/p1.txt" && ! grep -q -- 'size=1g' "$TMP/p1.txt"; ok $? "the folder is mounted at /profile instead of the memory disk"
[ "$(tr '\n' ' ' < "$TMP/p1.txt" | sed -e "s# -v $TMP/p1:/profile:rw##" -e 's/shale-ui-run-[0-9]*//')" = "$(tr '\n' ' ' < "$TMP/default.txt" | sed -e 's# --tmpfs /profile:rw,mode=0700,size=1g,nosuid,nodev,U##' -e 's/shale-ui-run-[0-9]*//')" ]; ok $? "nothing else of the command changes"
mkdir "$TMP/p2"; echo x > "$TMP/p2/file"
ui --profile "$TMP/p2" > /dev/null 2> "$TMP/err"; [ $? -ne 0 ] && grep -q 'not empty and has no .shale-ui-env-profile' "$TMP/err"; ok $? "a folder that is not empty and has no marker is refused"
mkdir "$TMP/p3"; : > "$TMP/p3/.shale-ui-env-profile"; echo y > "$TMP/p3/keep"
ui --profile "$TMP/p3" > /dev/null 2> /dev/null; ok $? "a folder with the marker of an earlier run is reused"
mkdir -p "$TMP/home/.cache/prof"
ui --profile "$TMP/home/.cache/prof" > /dev/null 2> "$TMP/err"; [ $? -ne 0 ] && grep -q 'dot folder of the home folder' "$TMP/err"; ok $? "a dot folder of the home folder is refused"
ui --profile /etc/profile-x > /dev/null 2> "$TMP/err"; [ $? -ne 0 ] && grep -q 'a system folder' "$TMP/err"; ok $? "a system folder is refused"
echo z > "$TMP/notafolder"
ui --profile "$TMP/notafolder" > /dev/null 2> "$TMP/err"; [ $? -ne 0 ] && grep -q 'is not a folder' "$TMP/err"; ok $? "a file is refused"
[ ! -e "$TMP/p1/.shale-ui-env-profile" ]; ok $? "a dry run marks nothing"
# a reused profile has no folder of the connection broker of a Shale that was ended hard, and keeps the rest (only a real run clears them)
mkdir -p "$TMP/p4/run/shale-broker-1000/18-2/e0" "$TMP/p4/run/other" "$TMP/elsewhere/shale-broker-1000" "$TMP/p5"; ln -s "$TMP/elsewhere" "$TMP/p5/run"
sed -n '/^clear_endpoints() {/,/^}/p' "$UI" > "$TMP/clear.sh"
printf 'for d; do clear_endpoints "$d"; done\n' >> "$TMP/clear.sh"
bash -euo pipefail "$TMP/clear.sh" "$TMP/p4" "$TMP/p5" "$TMP/p1"; ok $? "the leftover endpoints of a profile are cleared, also when there are none"
[ ! -e "$TMP/p4/run/shale-broker-1000" ] && [ -d "$TMP/p4/run/other" ] && [ -d "$TMP/elsewhere/shale-broker-1000" ]; ok $? "only the broker's folders go, and none behind a link"

# --name, --label, --stack-project, --stack-dir and image-tag of ui-env.sh (DEV-208), in the dry run
mkdir -p "$TMP/mx/certs"
ui --stacks matrix --stack-project matrix=shale-matrix-mem-large --stack-dir "matrix=$TMP/mx" --name shale-ui-run-mem-ab12 --label shale.memory-harness=r1 > "$TMP/o.txt" 2> /dev/null; ok $? "--name, --label, --stack-project and --stack-dir are accepted"
grep -qx -- 'shale-ui-run-mem-ab12' "$TMP/o.txt" && grep -qx -- 'shale.memory-harness=r1' "$TMP/o.txt"; ok $? "the container has the name and the label that were asked"
grep -qx -- "$TMP/mx/certs/ca.crt:/certs/matrix/ca.crt:ro" "$TMP/o.txt" && grep -qx -- "$TMP/mx/certs/ca-bundle.crt:/etc/ssl/certs/ca-certificates.crt:ro" "$TMP/o.txt"; ok $? "the CA and its bundle come from the folder of the copy"
ui --stack-project matrix=shale-matrix-env > /dev/null 2> "$TMP/err"; [ $? -ne 0 ] && grep -q 'must begin with shale-matrix-mem-' "$TMP/err"; ok $? "the normal project of a stack is refused as an override"
ui --stack-project mail=shale-matrix-mem-x > /dev/null 2> "$TMP/err"; [ $? -ne 0 ]; ok $? "a project of another stack is refused"
ui --name shale-ui-run-1 > /dev/null 2> "$TMP/err"; [ $? -ne 0 ] && grep -q 'must begin with shale-ui-run-mem-' "$TMP/err"; ok $? "a name that is not ours is refused"
ui --label 'a b=c' > /dev/null 2> /dev/null; [ $? -ne 0 ]; ok $? "a label with a space is refused"
ui --stack-dir mail=/x > /dev/null 2> /dev/null; [ $? -ne 0 ]; ok $? "--stack-dir is for matrix and feeds only"
ui --stack-dir matrix=relative/dir > /dev/null 2> /dev/null; [ $? -ne 0 ]; ok $? "--stack-dir must be an absolute folder"
# --memory of ui-env.sh (DEV-215): a cap with the same amount of memory plus swap, plain sizes only, the harness's own names only
ui --name shale-ui-run-mem-ab12 --memory 4g > "$TMP/o.txt" 2> /dev/null; ok $? "--memory is accepted with a name of the harness"
grep -qx -- '--memory' "$TMP/o.txt" && grep -qx -- '--memory-swap' "$TMP/o.txt" && [ "$(grep -cx -- '4g' "$TMP/o.txt")" -eq 2 ]; ok $? "the memory and the memory plus swap are the same size (no swap)"
ui > "$TMP/o.txt" 2> /dev/null; ! grep -q -- '--memory' "$TMP/o.txt"; ok $? "without --memory the command has no memory argument"
bad=0
for v in 4 4gb 0g -4g 4.5g '4g;ls' '$(id)' g 99999999m; do ui --name shale-ui-run-mem-ab12 --memory "$v" > /dev/null 2> "$TMP/err"; { [ $? -ne 0 ] && grep -q 'not a plain size' "$TMP/err"; } || bad=1; done
ok $bad "a size that is not a number and m or g is refused"
ui --memory 4g > /dev/null 2> "$TMP/err"; [ $? -ne 0 ] && grep -q "is for the memory harness's containers only" "$TMP/err"; ok $? "a name that is not ours may not cap the memory"
# --cpuset-cpus of ui-env.sh (DEV-218): an affinity by a list of processors, for the harness's own names only
ui --name shale-ui-run-mem-ab12 --cpuset-cpus 0,2,4,6 > "$TMP/o.txt" 2> /dev/null; grep -qx -- '--cpuset-cpus' "$TMP/o.txt" && grep -qx -- '0,2,4,6' "$TMP/o.txt"; ok $? "--cpuset-cpus passes the list of processors"
bad=0
for v in a '0;ls' '0,' -1 '0-' '$(id)'; do ui --name shale-ui-run-mem-ab12 --cpuset-cpus "$v" > /dev/null 2> /dev/null; [ $? -ne 0 ] || bad=1; done
ok $bad "a list that is not digits, commas and dashes is refused"
ui --cpuset-cpus 0-3 > /dev/null 2> "$TMP/err"; [ $? -ne 0 ] && grep -q "is for the memory harness's containers only" "$TMP/err"; ok $? "a name that is not ours may not pick processors"
bash "$UI" image-tag 2> /dev/null | grep -q '^localhost/shale-ui-env:[0-9a-f]\{12\}$'; ok $? "image-tag prints the tag and builds nothing"

# the XWiki stack's copy (DEV-213): the refusals happen before anything is started
XW="$HERE/../tests/xwiki-env/xwiki-env.sh"
SHALE_XWIKI_ENV_PROJECT=shale-xwiki-env-x SHALE_XWIKI_ENV_PORT=19190 SHALE_XWIKI_ENV_DIR="$TMP/xw" sh "$XW" status > /dev/null 2> "$TMP/err"; [ $? -eq 2 ] && grep -q 'must be shale-xwiki-env or begin with shale-xwiki-mem-' "$TMP/err"; ok $? "xwiki-env.sh refuses a project that is neither the normal one nor ours"
SHALE_XWIKI_ENV_PROJECT=shale-mail-mem-x sh "$XW" status > /dev/null 2> /dev/null; [ $? -eq 2 ]; ok $? "xwiki-env.sh refuses the project of another stack"
SHALE_XWIKI_ENV_PROJECT=shale-xwiki-mem-x sh "$XW" status > /dev/null 2> "$TMP/err"; [ $? -ne 0 ] && grep -q 'needs SHALE_XWIKI_ENV_PORT' "$TMP/err"; ok $? "a copy needs its port"
SHALE_XWIKI_ENV_PROJECT=shale-xwiki-mem-x SHALE_XWIKI_ENV_PORT=18190 SHALE_XWIKI_ENV_DIR="$TMP/xw" sh "$XW" status > /dev/null 2> "$TMP/err"; [ $? -eq 2 ] && grep -q "normal stack's 18190" "$TMP/err"; ok $? "a copy may not take the normal port"
SHALE_XWIKI_ENV_COMPOSE=true SHALE_XWIKI_ENV_PROJECT=shale-xwiki-mem-x SHALE_XWIKI_ENV_PORT=19190 SHALE_XWIKI_ENV_DIR="$TMP/xw" sh "$XW" forget > /dev/null 2> "$TMP/err"; [ $? -eq 2 ] && grep -q 'never forgets the snapshot' "$TMP/err"; ok $? "a copy never forgets the snapshot"

if command -v shellcheck > /dev/null 2>&1; then
  shellcheck -S warning "$0" > "$TMP/sc" 2>&1; ok $? "shellcheck of this script"
else
  N=$((N + 1)); echo "ok $N - skipped: no shellcheck"
fi
exit $FAILED
