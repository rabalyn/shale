#!/bin/sh
# Anna's Shale for side_by_side.py (KOW-011): starts <shale> on a screen of its own with a profile of its own, and waits for its end.
#   side-by-side-shale.sh <shale>
# The profile and the empty vault are in .work/side/ and stay between two calls, so that Shale can be closed and started again in a run.
# Nothing of the person's own is reached: HOME, the XDG folders and the runtime folder are new, there is no session bus, and the keyring
# is the pretend `secret-tool` of tests/askpass, which keeps test tokens in files of this profile.
# The helper of the add-on is the one beside <shale> (EXT-106). The number of the screen is in .work/side/display, for `xdotool` and `import`.
set -eu
[ $# -eq 1 ] && [ -x "$1" ] || { echo "usage: side-by-side-shale.sh <shale>" >&2; exit 2; }
shale=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
cd "$(dirname "$0")"
side=$PWD/.work/side
profile=$side/profile
keyring=$(cd ../askpass && pwd)
[ -x "$(dirname "$shale")/shale-source-kitchenowl" ] || { echo "no helper shale-source-kitchenowl beside $shale" >&2; exit 1; }
for folder in home config data cache state run secrets vault; do
  mkdir -p "$profile/$folder"
  chmod 700 "$profile/$folder"
done
PATH=$keyring:$PATH
export PATH
[ "$(command -v secret-tool)" = "$keyring/secret-tool" ] || { echo "the pretend keyring is not the one found: nothing was started" >&2; exit 1; }

rm -f "$side/display"
Xvfb -displayfd 3 -screen 0 1600x1000x24 -nolisten tcp 3>"$side/display" 2>/dev/null &
screen=$!
trap 'kill "$screen" 2>/dev/null || true' EXIT
trap 'exit 130' INT TERM
i=0
while [ ! -s "$side/display" ]; do
  i=$((i + 1))
  [ "$i" -le 100 ] || { echo "Xvfb did not start" >&2; exit 1; }
  sleep 0.1
done
echo "Shale is on display :$(cat "$side/display")"
env -u WAYLAND_DISPLAY -u DBUS_SESSION_BUS_ADDRESS -u SSH_AUTH_SOCK -u GNOME_KEYRING_CONTROL -u GPG_AGENT_INFO \
  "DISPLAY=:$(cat "$side/display")" "HOME=$profile/home" "XDG_CONFIG_HOME=$profile/config" "XDG_DATA_HOME=$profile/data" \
  "XDG_CACHE_HOME=$profile/cache" "XDG_STATE_HOME=$profile/state" "XDG_RUNTIME_DIR=$profile/run" "FAKE_SECRET_DIR=$profile/secrets" \
  "$shale" --vault "$profile/vault"
