#!/usr/bin/env bash
# Runs the real-clipboard tests (DEV-053): Copy as image (EDIT-151, #732: the picture goes through
# `formula_menu::System::set_image` onto the system clipboard and back through `arboard`'s `get_image`) and paste
# (MEDIA-033, #1144: a list of files and a picture are put there and read as a paste reads them).
# It runs on a private X server (xvfb-run, as docs/screenshots/regen.sh does), so it never touches the
# clipboard of the desktop; the test only does real work when SHALE_CLIPBOARD_TEST=1, which this script sets.
# Needs xvfb-run. Usage: scripts/clipboard-test.sh
set -euo pipefail
here="$(dirname "${BASH_SOURCE[0]}")"
cd "$here/.."
command -v xvfb-run >/dev/null || { echo "clipboard-test: xvfb-run is missing (Debian/Ubuntu: xvfb, Arch: xorg-server-xvfb); the test needs a private X server" >&2; exit 1; }
slot="${SHALE_BUILD_SLOT:-$HOME/.cache/build-slot/build-slot.sh}"
run=(cargo)
[ -x "$slot" ] && run=("$slot" cargo)
exec env -u WAYLAND_DISPLAY SHALE_CLIPBOARD_TEST=1 xvfb-run -a -s "-screen 0 800x600x24" \
    "${run[@]}" nextest run --locked --no-fail-fast --no-capture -j 1 \
    -E 'test(edit_151_the_picture_survives_the_real_clipboard) | test(media_033_the_real_clipboard)' 
