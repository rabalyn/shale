#!/bin/sh
# Swap space for a Linux runner of GitHub (BUILD-087): a compiler of `shale` with its tests needs nearly all of its 16 GB,
# and a runner without memory is cut off without an error message. Run as root by the workflows, never on a computer of a
# person: it does nothing outside GitHub Actions. Too little space on the disk or a failure leaves the job as it was.
set -u
# `sudo` empties the environment, so the workflows pass "$GITHUB_ACTIONS" as the argument
if [ "${1:-${GITHUB_ACTIONS:-}}" != true ]; then
  echo "runner-swap: only for a runner of GitHub Actions" >&2
  exit 2
fi
size=12
dir=/
[ -d /mnt ] && dir=/mnt
free=$(df -Pk "$dir" | awk 'NR == 2 { print int($4 / 1048576) }')
# (the build itself needs room on the same disk where there is only one)
if [ "${free:-0}" -lt $((size + 20)) ]; then
  echo "::warning::runner-swap: ${free:-0} GB free in $dir, no swap file made"
  exit 0
fi
file="${dir%/}/shale-swap"
if fallocate -l "${size}G" "$file" && chmod 600 "$file" && mkswap "$file" >/dev/null && swapon "$file"; then
  swapon --show
else
  rm -f "$file"
  echo "::warning::runner-swap: the swap file could not be used"
fi
exit 0
