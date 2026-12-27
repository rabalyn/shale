#!/bin/sh
# The fence of the UI tests (tests/ui-env/ui-env.sh) with a real TeX Live, for the recipe `thesis-export` of videos.conf:
#   SHALE_GUIDE_VIDEO_UI_ENV=docs/screenshots/ui-env-tex.sh SHALE_TEX_DATA=<folder> scripts/guide-video.sh thesis-export
# <folder> is a throw-away data folder (it is written to) with `shale/texlive` (a copy of the TeX Live that Shale installs) and
# `lib/libcrypt.so.1.1.0` (biber needs libcrypt.so.1, which the image of the fence does not have). It is mounted at /opt/texdata.
here=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)
fence=$here/tests/ui-env/ui-env.sh
[ "${1:-}" = run ] || exec bash "$fence" "$@"
shift
: "${SHALE_TEX_DATA:?SHALE_TEX_DATA names the data folder with shale/texlive}"
exec bash "$fence" run --mount "$SHALE_TEX_DATA:/opt/texdata:rw" \
    --mount "$SHALE_TEX_DATA/lib/libcrypt.so.1.1.0:/usr/lib/libcrypt.so.1:ro" "$@"
