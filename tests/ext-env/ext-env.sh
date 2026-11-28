#!/bin/sh
# Helper for Shale's web clipper extension test environment (CLIP-016 to CLIP-031, tests/ext-env/README.md).
# Usage: ./ext-env.sh setup | test [<file.test.mjs> | <name filter>] | lint | status | reset
#   setup   the only step that needs the network: pull the pinned Playwright image (by digest, when it is not
#           there yet) and install the one pinned npm package (`npm ci` from package-lock.json, scripts off)
#           into tests/ext-env/node_modules (not committed)
#   test    run the Playwright tests (test/*.test.mjs) with the extension loaded in the Chromium of the image,
#           with NO network (`--network none`), after the lint; a file name (*.test.mjs) runs that file, any other
#           argument is passed to `node --test --test-name-pattern`
#   lint    check the extension's files without a browser, also with no network (syntax of every script, the
#           manifest, the rules of CLIP-016 and CLIP-030)
#   status  say whether the image and the package are there
#   reset   remove node_modules (the image stays: it is shared with other checkouts)
# No machine-wide lock (tests/env-lock.sh): nothing here has a fixed name or port, every run is its own container with no network, so two checkouts can run at once.
# SHALE_EXT_ENV_ENGINE=docker selects Docker instead of Podman.
set -eu
cd "$(dirname "$0")"
here=$(pwd)
extension=$(cd ../../extension && pwd)
# the script that makes the signed CRX (BUILD-048): its test needs no browser, only node
crx=$(cd ../../scripts && pwd)/extension-crx.mjs

ENGINE=${SHALE_EXT_ENV_ENGINE:-podman}
# the image, pinned by the digest of its manifest list (both architectures), and the version of playwright-core that
# belongs to it (package.json and package-lock.json): the browsers of the image are the ones that version drives
IMAGE=mcr.microsoft.com/playwright@sha256:766137e2d9caad4744187e53cdc89320ba6f2eb57cff097374020944b44dd0a9
# the tag the digest was taken from, for people (the digest decides)
IMAGE_TAG=v1.65.1-noble

image_there() { "$ENGINE" image exists "$IMAGE" 2>/dev/null || "$ENGINE" image inspect "$IMAGE" >/dev/null 2>&1; }


# one container run of the image: /work is this folder, /extension the extension, both read-only; $1 is the network
# (none, except for setup), the rest is the command. /tmp of the container is its own and goes with it.
in_image() {
  net=$1; shift
  "$ENGINE" run --rm --init --network "$net" --shm-size=1g \
    -v "$here:/work:ro,Z" -v "$extension:/extension:ro,Z" -v "$crx:/crx/extension-crx.mjs:ro,Z" -w /work \
    -e SHALE_EXTENSION_DIR=/extension -e SHALE_CRX_SCRIPT=/crx/extension-crx.mjs \
    "$IMAGE" "$@"
}

case "${1:-}" in
  setup)
    if ! image_there; then "$ENGINE" pull "$IMAGE"; fi
    # npm writes node_modules/.package-lock.json when it is done: newer than package-lock.json means it is installed
    if [ -f node_modules/.package-lock.json ] && [ ! package-lock.json -nt node_modules/.package-lock.json ]; then
      echo "playwright-core is installed already."
    else
      # node_modules is written, so this one run has /work writable and the network
      "$ENGINE" run --rm --init -v "$here:/work:Z" -w /work "$IMAGE" npm ci --ignore-scripts --no-audit --no-fund
    fi
    echo "Extension test environment is ready ($IMAGE_TAG). See tests/ext-env/README.md."
    ;;
  test)
    [ -d node_modules/playwright-core ] || { echo "no node_modules: run $0 setup first" >&2; exit 1; }
    image_there || { echo "the image is missing: run $0 setup first" >&2; exit 1; }
    in_image none node lint.mjs
    filter=""
    files=test/
    case "${2:-}" in
      "") ;;
      *.test.mjs) files=test/$2 ;;
      *) filter="--test-name-pattern=$2" ;;
    esac
    # shellcheck disable=SC2086
    in_image none node --test --test-reporter=tap --test-concurrency=1 --test-timeout=180000 $filter $files
    ;;
  lint)
    image_there || { echo "the image is missing: run $0 setup first" >&2; exit 1; }
    in_image none node lint.mjs
    ;;
  status)
    if image_there; then echo "image $IMAGE_TAG: there"; else echo "image $IMAGE_TAG: missing (run: $0 setup)"; fi
    if [ -d node_modules/playwright-core ]; then echo "playwright-core: installed"; else echo "playwright-core: missing (run: $0 setup)"; fi
    ;;
  reset)
    rm -rf node_modules
    ;;
  *)
    echo "usage: $0 setup | test [<name filter>] | lint | status | reset" >&2
    exit 2
    ;;
esac
