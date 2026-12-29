#!/bin/sh
# The browser check of the pushed pages (XWIKI-170, #1410): a real Chromium (Playwright) opens the pages of the stack as a person would.
# Usage: ./browser.sh status | check < spec.json
#   status  exit 0 when the pinned Playwright image and playwright-core of tests/ext-env are there, else 3 and the words to set them up
#   check   run browser/editor-check.mjs in the image with the spec on stdin; one JSON line per page and person on stdout
# It reuses the image (by its pinned digest) and the one npm package of tests/ext-env (`tests/ext-env/ext-env.sh setup`, the only step with the network).
# The container shares the network of this computer (--network host) to reach the stack on 127.0.0.1:18190; it sees the package and the script read-only and
# no other file of the checkout. SHALE_EXT_ENV_ENGINE=docker selects Docker.
set -eu
cd "$(dirname "$0")"
here=$(pwd)
ext=$(cd ../ext-env && pwd)
ENGINE=${SHALE_EXT_ENV_ENGINE:-podman}
IMAGE=$(sed -n 's/^IMAGE=//p' "$ext/ext-env.sh" | head -n 1)
image_there() { "$ENGINE" image exists "$IMAGE" 2>/dev/null || "$ENGINE" image inspect "$IMAGE" >/dev/null 2>&1; }

case "${1:-}" in
  status)
    [ -n "$IMAGE" ] || { echo "tests/ext-env/ext-env.sh names no image" >&2; exit 3; }
    image_there || { echo "the Playwright image is missing: run tests/ext-env/ext-env.sh setup" >&2; exit 3; }
    [ -d "$ext/node_modules/playwright-core" ] || { echo "playwright-core is missing: run tests/ext-env/ext-env.sh setup" >&2; exit 3; }
    echo "browser check: ready"
    ;;
  check)
    "$0" status >&2 || exit 3
    exec "$ENGINE" run --rm -i --init --network host --shm-size=1g \
      -v "$ext/node_modules:/xw/node_modules:ro,Z" -v "$here/browser:/xw/browser:ro,Z" -w /xw/browser \
      "$IMAGE" node editor-check.mjs
    ;;
  *)
    echo "usage: $0 status | check < spec.json" >&2
    exit 2
    ;;
esac
