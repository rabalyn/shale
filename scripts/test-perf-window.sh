#!/bin/bash
# Tests the window rig of #1104 (spec DEV-127): the vault generator is reproducible, has the shape asked for and writes the
# note format of the Zammad add-on; the rig's own parts (keys, frames, parsing) pass their self test; the X helper compiles
# (when the X development files are there). Needs no display and starts no program.
#   bash scripts/test-perf-window.sh
# spec: DEV-127, DEV-237, DEV-238
set -u
HERE="$(cd "$(dirname "$0")" && pwd)/perf-window"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
FAILED=0
N=0
ok() { N=$((N + 1)); if [ "$1" = 0 ]; then echo "ok $N - $2"; else echo "not ok $N - $2"; FAILED=1; fi; }

python3 "$HERE/make-vault.py" "$TMP/a" --notes 300 --links 400 --seed 5 > "$TMP/a.txt"; ok $? "the vault is made"
python3 "$HERE/make-vault.py" "$TMP/b" --notes 300 --links 400 --seed 5 > /dev/null; ok $? "the same seed again"
diff -r "$TMP/a" "$TMP/b" > /dev/null; ok $? "the same seed gives the same bytes"
python3 "$HERE/make-vault.py" "$TMP/c" --notes 300 --links 400 --seed 6 > /dev/null
diff -r "$TMP/a" "$TMP/c" > /dev/null; [ $? -ne 0 ]; ok $? "another seed gives other notes"
N_MD=$(find "$TMP/a" -name '*.md' | wc -l)
[ "$N_MD" -eq 300 ]; ok $? "300 notes ($N_MD)"
N_T=$(grep -rl '^type: zammad-ticket$' "$TMP/a" --include='*.md' | wc -l)
[ "$N_T" -eq 180 ]; ok $? "60 % are ticket notes ($N_T)"
T=$(grep -rl '^type: zammad-ticket$' "$TMP/a" --include='*.md' | head -n 1)
grep -q '^zammad-hash: ' "$T" && grep -q '^```zammad-article$' "$T" && grep -q '^## My notes$' "$T" && grep -q '^## 1\. ' "$T"; ok $? "a ticket note has the add-on's keys, an article heading and block, and My notes"
case "$T" in */addons/Zammad-Tickets/20??/??/*) r=0 ;; *) r=1 ;; esac; ok $r "ticket notes are in the add-ons folder, by year and month"
grep -rqP '[äöüß]' "$TMP/a" --include='*.md'; ok $? "the text has umlauts"
grep -q '^big_lines: ' "$TMP/a.txt"; ok $? "the long note is reported"
[ -z "$(find "$TMP/a" -maxdepth 1 -name '.g*')" ]; ok $? "no repository without --repo"
python3 "$HERE/make-vault.py" "$TMP/r" --notes 60 --links 50 --repo > /dev/null
[ "$(git -C "$TMP/r" rev-list --count HEAD 2>/dev/null)" = 1 ] && [ -z "$(git -C "$TMP/r" status --porcelain)" ]; ok $? "with --repo: a repository with one commit and a clean tree"
python3 "$HERE/make-vault.py" "$TMP/a" > /dev/null 2>&1; [ $? -ne 0 ]; ok $? "a folder that is not empty is refused"
python3 "$HERE/measure.py" selftest | grep -q 'selftest ok'; ok $? "the rig's parts pass their self test"
python3 "$HERE/baseline.py" run --out "$TMP/base" --binary none --check-only | grep -q '^216 runs to do' && [ ! -e "$TMP/base/vaults" ]; ok $? "the baseline lists its 216 runs and starts nothing"
python3 "$HERE/baseline.py" run --table links --out "$TMP/links" --binary none --check-only | grep -q '^57 runs to do' && [ ! -e "$TMP/links/vaults" ]; ok $? "the links table lists its 57 runs and makes no vault"
if [ -e /usr/include/X11/extensions/Xdamage.h ] && [ -e /usr/include/X11/extensions/XTest.h ]; then
  cc -O2 -Wall -Werror -o "$TMP/xrig" "$HERE/xrig.c" -lX11 -lXdamage -lXtst -lXfixes; ok $? "the X helper compiles without warnings"
else
  N=$((N + 1)); echo "ok $N - skipped: no X development files"
fi
exit $FAILED
