#!/bin/bash
# The X server goes away under a running Shale (DATA-029, DATA-030, #1456): text that was typed and not saved yet must be on disk afterwards,
# in the note or in the recovery folder, and Shale must end by itself. Linux and podman only; run by hand or by the env suite `ui_env`:
#   tests/ui-env/session-end-x11.sh [--shale FILE]       (default: target/release/shale, then target/debug/shale)
#
# What happens, in the fence of ui-env.sh (an empty profile, no way out): Xvfb is started inside the container, Shale opens a copy of the user guide
# as its vault on that display and a scripted run makes a new note and types a text. As soon as the developer log of the run (--dev=content) holds
# the typed text, the shell kills Xvfb with SIGKILL. Shale is then to save and end within 30 seconds. The text must be in `<vault>/<date>_Smoke.md` (the fake date of the fence is for picture runs only: a window names the note by the day it is run)
# or in the recovery folder of the profile (`$XDG_DATA_HOME/shale/recovery`), and Shale's exit status must be 0.
#
# It must fail without the fix, every time: Shale's exit status is checked as well as the text. Shale ends itself with status 0 after it saved. Without the fix
# Xlib's own `exit(1)` gives 1, a panic of winit gives 101, a program that is killed gives 137: all fail. Whether the autosave (0.8 s after the last key) had
# saved the text before the kill is printed ("info: ...") so that a run is read right: when it had, the text is in the note either way and only the status says
# that Shale ended in good order.
#
# Wayland: the image has no compositor (only the libraries), so there is no scenario for it. To add one, put `weston` or `cage` into the
# Containerfile, start it with a headless backend inside the container, and end it the same way as Xvfb here.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
# shellcheck source=scenario-shale.sh
. "$here/scenario-shale.sh"
scenario_shale "$@"

vault=$(mktemp -d "${TMPDIR:-/tmp}/session-end-vault.XXXXXX")
out=$(mktemp -d "${TMPDIR:-/tmp}/session-end-out.XXXXXX")
trap 'rm -rf "$vault" "$out"' EXIT
cp -r "$root/docs/userguide/." "$vault/"

# the program of the container: it runs under `sh -c`, with the profile of the fence (HOME, XDG_*)
read -r -d '' INSIDE <<'EOS' || true
TEXT="typed before the display went"
Xvfb :77 -screen 0 1920x1200x24 >/out/xvfb.log 2>&1 &
X=$!
n=0
until [ -S /tmp/.X11-unix/X77 ]; do n=$((n + 1)); [ $n -lt 150 ] || { echo "FAIL: Xvfb did not start"; exit 1; }; sleep 0.2; done
DISPLAY=:77 shale --vault /vault --dev=content --keys "timeout:600|waitfor:@Start here|key:ctrl+n|waitfor:@Name of the note|text:Smoke|key:Enter|waitfor:@Make it in|key:Enter|absent:@Make it in|waitfor:@Smoke|text:$TEXT" >/out/shale.log 2>&1 &
S=$!
n=0
until grep -rqs "$TEXT" "$XDG_CACHE_HOME"; do kill -0 "$S" 2>/dev/null || { echo "FAIL: Shale ended before the text was typed"; cat /out/shale.log; kill -9 "$X" 2>/dev/null; exit 1; }; n=$((n + 1)); [ $n -lt 3000 ] || { echo "FAIL: the text was never typed within 10 minutes"; kill -9 "$S" "$X" 2>/dev/null; exit 1; }; sleep 0.2; done
# whether the autosave was first: told, not required
if grep -qs "$TEXT" /vault/*_Smoke.md; then echo "info: the note held the text before the kill (the autosave was first)"; else echo "info: the note did not hold the text before the kill"; fi
# the X server goes away, as at a logout
kill -9 "$X"
n=0
while kill -0 "$S" 2>/dev/null; do n=$((n + 1)); [ $n -lt 150 ] || { echo "FAIL: Shale did not end within 30 seconds"; kill -9 "$S"; exit 1; }; sleep 0.2; done
wait "$S"
status=$?
if [ "$status" -ne 0 ]; then echo "FAIL: Shale ended with status $status, not 0 (Xlib's exit gives 1, a panic 101)"; exit 1; fi
if grep -qs "$TEXT" /vault/*_Smoke.md; then echo "ok: the text is in the note, and Shale ended with status 0"
elif grep -rqs "$TEXT" "$XDG_DATA_HOME/shale/recovery"; then echo "ok: the text is in the recovery folder, and Shale ended with status 0"
else echo "FAIL: the text is neither in the note nor in the recovery folder"; exit 1; fi
EOS

bash "$here/ui-env.sh" run --no-display "${shale_args[@]}" --vault "$vault" --out "$out" --env SHALE_FAKE_NOW=2026-11-15T10:00:00 -- sh -c "$INSIDE"
