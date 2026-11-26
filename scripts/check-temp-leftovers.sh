#!/bin/sh
# Fails when a test run left something in its private temp folder (DEV-055, #751).
#   scripts/check-temp-leftovers.sh <private-temp-folder>
# `scripts/land.sh` runs `cargo nextest run` with TMPDIR set to a folder of its own and then calls
# this: every test folder is removed by its guard (`test_dir::TestDir`, DEV-052), so what is still
# there is a test or helper that does not clean up. Prints the names, one per line; exit 1 then.
set -u
dir=${1:?usage: check-temp-leftovers.sh <private-temp-folder>}
[ -d "$dir" ] || { echo "check-temp-leftovers: $dir is not a folder" >&2; exit 2; }
left=$(ls -A "$dir")
if [ -n "$left" ]; then
  echo "the test run left these in its temp folder (a test must remove its folder, DEV-052 and DEV-055):" >&2
  echo "$left" | sed 's/^/  /' >&2
  exit 1
fi
