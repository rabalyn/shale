#!/bin/bash
# The memory sampler of the GitHub jobs (BUILD-085) with a stand-in process list.
set -u
S="$(cd "$(dirname "$0")" && pwd)/peak-memory.sh"
W=$(mktemp -d)
trap 'rm -rf "$W"' EXIT
export PEAK_MEMORY_DIR="$W/state" PEAK_MEMORY_EVERY=0.1 GITHUB_STEP_SUMMARY="$W/summary"
FAILED=0
check() { if eval "$2"; then echo "ok - build_085: $1"; else echo "not ok - build_085: $1: $OUT"; FAILED=1; fi; }

OUT=$(bash "$S" report 2>&1); rc=$?
check "a report without a sampler says so and does not fail" '[ "$rc" = 0 ] && printf "%s" "$OUT" | grep -Fq "not measured"'

# 2 GiB and 1 GiB of compilers, a 9 GiB program that is none; a path (macOS) and .exe (Windows) name a compiler too
printf '2097152 /usr/local/bin/rustc\n1048576 ld.lld\n9437184 firefox\n524288 link.exe\n' > "$W/ps"
PEAK_MEMORY_PS="cat '$W/ps'" bash "$S" start
for _ in $(seq 1 100); do [ "$(cat "$W/state/peak" 2>/dev/null)" != "0 0" ] && break; sleep 0.1; done
# the peak stays when the compilers are gone
: > "$W/ps"
sleep 0.5
pid=$(cat "$W/state/pid")
OUT=$(bash "$S" report 2>&1); rc=$?
check "the largest compiler and the sum of all at one moment are the peaks, other programs do not count" '[ "$rc" = 0 ] && printf "%s" "$OUT" | grep -Fq "largest compiler 2.0 GB, all compilers together 3.5 GB, the machine has "'
check "the line is in the job summary too" 'grep -Fq "largest compiler 2.0 GB" "$W/summary"'
# ended, or a zombie: the first process of a container may reap none (the Forgejo runner)
ended() { ! kill -0 "$pid" 2>/dev/null || grep -q '^State:[[:space:]]*Z' "/proc/$pid/status" 2>/dev/null; }
for _ in $(seq 1 100); do ended && break; sleep 0.1; done
check "the report stops the sampler" ended

PEAK_MEMORY_PS=false bash "$S" start
sleep 0.3
OUT=$(bash "$S" report 2>&1); rc=$?
check "a process list that cannot be read does not fail the job" '[ "$rc" = 0 ]'
exit "$FAILED"
