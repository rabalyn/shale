#!/bin/bash
# The peak memory of the compilers in a GitHub job (BUILD-085): the largest one, all of them at one moment, and what the machine has.
# Run by .github/workflows/tests.yml and build.yml on Linux, macOS and Windows (Git bash). It only reports: it always exits 0.
#
#   scripts/peak-memory.sh start    samples in the background, every few seconds
#   scripts/peak-memory.sh report   stops the sampler and prints the peaks (also into the job summary)
#
# PEAK_MEMORY_DIR, PEAK_MEMORY_PS (a command that prints "<KiB> <program>" lines) and PEAK_MEMORY_EVERY are for the test.
set -u
tmp=${RUNNER_TEMP:-${TMPDIR:-/tmp}}
if command -v cygpath >/dev/null 2>&1; then tmp=$(cygpath -u "$tmp"); fi
dir=${PEAK_MEMORY_DIR:-$tmp/shale-peak-memory}
every=${PEAK_MEMORY_EVERY:-3}

processes() {
  if [ -n "${PEAK_MEMORY_PS:-}" ]; then
    sh -c "$PEAK_MEMORY_PS"
    return
  fi
  case $(uname -s) in
    # "rustc.exe","1234","Console","1","12,345 K"
    MINGW* | MSYS* | CYGWIN*) MSYS_NO_PATHCONV=1 tasklist /FO CSV /NH | awk -F'","' '{ name = $1; sub(/^"/, "", name); kib = $5; gsub(/[^0-9]/, "", kib); print kib, name }' ;;
    *) ps -A -o rss= -o comm= ;;
  esac
}

# prints "<largest> <sum>" in KiB of the compilers and linkers running now
sample() {
  processes 2>/dev/null | awk '
    { kib = $1; $1 = ""; name = $0; sub(/^ +/, "", name); sub(/^.*\//, "", name); sub(/\.exe$/, "", name)
      if (name ~ /^(rustc|rustdoc|cc1|cc1plus|clang|clang\+\+|cl|link|ld|ld\.lld|lld|mold)$/) { sum += kib; if (kib > max) max = kib } }
    END { printf "%d %d\n", max, sum }'
}

machine() { # KiB
  case $(uname -s) in
    Darwin) echo $(($(sysctl -n hw.memsize) / 1024)) ;;
    *) awk '/^MemTotal:/ { print $2 }' /proc/meminfo ;;
  esac
}

case ${1:-} in
  start)
    mkdir -p "$dir" && echo "0 0" > "$dir/peak" || exit 0
    (
      largest=0 total=0
      # ends by itself after some hours, should no report step stop it
      for _ in $(seq 1 7200); do
        read -r now sum <<< "$(sample)"
        [ "${now:-0}" -le "$largest" ] || largest=$now
        [ "${sum:-0}" -le "$total" ] || total=$sum
        echo "$largest $total" > "$dir/peak.new" && mv "$dir/peak.new" "$dir/peak"
        sleep "$every"
      done
    ) < /dev/null > /dev/null 2>&1 &
    echo $! > "$dir/pid"
    ;;
  report)
    if [ -f "$dir/pid" ]; then kill "$(cat "$dir/pid")" 2>/dev/null; rm -f "$dir/pid"; fi
    if ! read -r largest total 2>/dev/null < "$dir/peak"; then
      echo "peak memory: not measured (the sampler did not start)"
      exit 0
    fi
    all=$(machine 2>/dev/null)
    line=$(awk -v l="$largest" -v t="$total" -v m="${all:-0}" 'BEGIN { printf "peak memory: largest compiler %.1f GB, all compilers together %.1f GB, the machine has %.1f GB", l / 1048576, t / 1048576, m / 1048576 }')
    echo "$line"
    [ -z "${GITHUB_STEP_SUMMARY:-}" ] || echo "$line" >> "$GITHUB_STEP_SUMMARY" 2>/dev/null
    ;;
  *) echo "usage: scripts/peak-memory.sh start | report" >&2 ;;
esac
exit 0
