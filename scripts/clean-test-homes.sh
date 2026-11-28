#!/bin/sh
# Removes the `shale-test-home-<pid>-<n>` folders of test processes that are gone (DEV-047, DEV-055, #808).
#   scripts/clean-test-homes.sh [-n] [--grace MINUTES] [--newer FILE] [folder]
# `folder` is the temp folder (default: $TMPDIR, else /tmp). `-n` only prints what would be removed.
#
# A home is kept while its process lives. Two checks, the first one wins:
#   1. The process holds an exclusive lock on `<home>/.alive` for as long as it runs (`test_dir::TestDir::for_process`).
#      The kernel drops the lock when the process ends, however it ends, so it is right in any PID namespace
#      (a sandboxed agent's processes are no `kill -0` target of the host) and for another user's process.
#      Needs `flock` (util-linux); without it the lock cannot be asked and the second check is used.
#   2. A home without `.alive` (made by an older build, or by a process that died right after making it): the
#      process ID in the name, `kill -0`. The ID is the number after `shale-test-home-`, never the counter
#      after it (DEV-052; reading the counter as the ID removed live homes, #751). `kill -0` cannot see a process
#      of another namespace or user, so such a home is removed only when it is also older than the grace
#      period (default 60 minutes; `--grace 0` for a caller that knows the run is its own, `land.sh`).
# `--newer FILE` limits the removal to homes made after FILE (the start of a landing).
set -u
dry=0
grace=60
newer=
while [ $# -gt 0 ]; do
  case $1 in
    -n) dry=1 ;;
    --grace) shift; grace=${1:?--grace needs minutes} ;;
    --newer) shift; newer=${1:?--newer needs a file} ;;
    -*) echo "clean-test-homes: unknown option $1" >&2; exit 2 ;;
    *) break ;;
  esac
  shift
done
dir=${1:-${TMPDIR:-/tmp}}
[ -d "$dir" ] || { echo "clean-test-homes: $dir is not a folder" >&2; exit 2; }

# live <home>: 0 when a process still uses the home
live() {
  if [ -e "$1/.alive" ] && command -v flock >/dev/null 2>&1; then
    # the lock is free (flock succeeds) only when its process is gone
    # (a home made in the last minute may not have taken its lock yet)
    flock -n "$1/.alive" true 2>/dev/null || return 0
    [ "$grace" -gt 0 ] && [ -n "$(find "$1" -maxdepth 0 -mmin -1 2>/dev/null)" ] && return 0
    return 1
  fi
  pid=${1##*/shale-test-home-}
  pid=${pid%%-*}
  case $pid in '' | *[!0-9]*) return 0 ;; esac
  kill -0 "$pid" 2>/dev/null && return 0
  # not visible to `kill -0` does not mean gone: give a home of a run of another namespace or user time
  [ "$grace" -gt 0 ] && [ -n "$(find "$1" -maxdepth 0 -mmin -"$grace" 2>/dev/null)" ] && return 0
  return 1
}

removed=0
for d in "$dir"/shale-test-home-*; do
  [ -d "$d" ] || continue
  if [ -n "$newer" ] && [ ! "$d" -nt "$newer" ]; then continue; fi
  live "$d" && continue
  if [ "$dry" = 1 ]; then echo "$d"; else rm -rf "$d"; fi
  removed=$((removed + 1))
done
[ "$dry" = 1 ] && echo "clean-test-homes: $removed to remove" >&2
exit 0
