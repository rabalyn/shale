#!/bin/bash
# "Start again" after a crash, when the old Shale has not let go of the lock (CRASH-007, #1451): the new Shale waits in a window, and when the old one lets go it must
# reach its own window and its steps. Linux and podman only; run by hand or by the env suite `ui_env`:
#   tests/ui-env/start-again-x11.sh [--shale FILE]       (default: target/release/shale, then target/debug/shale)
#
# What happens, in the fence of ui-env.sh (an empty profile, no way out): Xvfb is started inside the container, and a process of the shell holds the instance lock
# `<data folder>/shale/instance.lock` from outside (flock(1) takes flock(2), which is the lock kind `fsutil::lock_at` takes, `File::try_lock`). Shale is started as the
# crash window starts it (`--restarted --after-crash unknown`), as a script run that claims the lock (`SHALE_SCRIPT_INSTANCE=1`, which only a run with `--screenshot` and
# `--keys` reads: a `--keys` run without a picture never ends by itself) and ends by itself when its steps and its picture are done. The shell waits for the line of stderr
# "shale: waiting for the old Shale to end" (polled, with a long limit), checks that Shale has not ended, lets the lock go, and then Shale must end with status 0 and
# have written its picture, which it can only do when its window opened after the wait.
#
# It must fail without the fix, every time: winit allows one event loop per process, and the window of the wait made it, so without the new start of the program
# (`instance::go_on_after_wait`) the window of the app fails with "EventLoop can't be recreated" and Shale does not end with 0, and has no picture.
#
# Not covered: a second real Shale that takes the lock while the wait begins (it needs two windows of the app in one fence).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
# shellcheck source=scenario-shale.sh
. "$here/scenario-shale.sh"
scenario_shale "$@"

vault=$(mktemp -d "${TMPDIR:-/tmp}/start-again-vault.XXXXXX")
out=$(mktemp -d "${TMPDIR:-/tmp}/start-again-out.XXXXXX")
trap 'rm -rf "$vault" "$out"' EXIT
cp -r "$root/docs/userguide/." "$vault/"

# the program of the container: it runs under `sh -c`, with the profile of the fence (HOME, XDG_*)
read -r -d '' INSIDE <<'EOS' || true
LOCK="$XDG_DATA_HOME/shale/instance.lock"
mkdir -p "$XDG_DATA_HOME/shale"
# the old Shale: a process that holds the lock (no fork: the process that is killed is the one that holds it)
flock -F "$LOCK" sleep 600 &
HOLD=$!
n=0
until ! flock -n "$LOCK" true 2>/dev/null; do n=$((n + 1)); [ $n -lt 100 ] || { echo "FAIL: the lock was never held"; exit 1; }; sleep 0.1; done
Xvfb :77 -screen 0 1920x1200x24 >/out/xvfb.log 2>&1 &
X=$!
n=0
until [ -S /tmp/.X11-unix/X77 ]; do n=$((n + 1)); [ $n -lt 150 ] || { echo "FAIL: Xvfb did not start"; exit 1; }; sleep 0.2; done
DISPLAY=:77 SHALE_SCRIPT_INSTANCE=1 shale --screenshot /out/after.png --vault /vault --restarted --after-crash unknown --keys "waitfor:@Start here" >/out/shale.log 2>&1 &
S=$!
n=0
until grep -qs "shale: waiting for the old Shale to end" /out/shale.log; do kill -0 "$S" 2>/dev/null || { echo "FAIL: Shale ended before it said that it waits"; cat /out/shale.log; kill -9 "$HOLD" "$X" 2>/dev/null; exit 1; }; n=$((n + 1)); [ $n -lt 3000 ] || { echo "FAIL: Shale never said that it waits within 10 minutes"; cat /out/shale.log; kill -9 "$S" "$HOLD" "$X" 2>/dev/null; exit 1; }; sleep 0.2; done
if ! kill -0 "$S" 2>/dev/null; then echo "FAIL: Shale ended while the old one still held the lock"; cat /out/shale.log; exit 1; fi
if [ -e /out/after.png ]; then echo "FAIL: Shale went on while the old one still held the lock"; exit 1; fi
# the old Shale lets go
kill "$HOLD"
n=0
while kill -0 "$S" 2>/dev/null; do n=$((n + 1)); [ $n -lt 3000 ] || { echo "FAIL: Shale did not end within 10 minutes after the lock was let go"; cat /out/shale.log; kill -9 "$S" "$X"; exit 1; }; sleep 0.2; done
status=0
wait "$S" || status=$?
if [ "$status" -ne 0 ]; then echo "FAIL: Shale ended with status $status, not 0"; cat /out/shale.log; exit 1; fi
if grep -qs "can't be recreated" /out/shale.log; then echo "FAIL: the window of the app could not be made after the window of the wait"; cat /out/shale.log; exit 1; fi
if [ ! -s /out/after.png ]; then echo "FAIL: Shale ended with 0 and made no picture: its window did not open after the wait"; cat /out/shale.log; exit 1; fi
echo "ok: Shale waited, went on in its own window when the lock was let go, and ended with status 0"
kill "$X" 2>/dev/null || true
EOS

bash "$here/ui-env.sh" run --no-display "${shale_args[@]}" --vault "$vault" --out "$out" --env SHALE_FAKE_NOW=2026-11-15T10:00:00 -- sh -c "$INSIDE"
