#!/bin/bash
# Writes the development metrics of Shale (landing, build, agents, issues, releases, Forgejo CI)
# as a Prometheus text file for node_exporter's textfile collector (FORGE-016, #368). Run by the
# systemd user timer of tools/dev-metrics/; the metrics are listed in docs/dev-metrics.md.
#
#   scripts/dev-metrics.sh
#
# Environment:
#   SHALE_METRICS_DIR        where shale.prom goes (default /var/lib/node_exporter/textfile);
#                            when it is missing or not writable the script says so and exits 0
#   SHALE_METRICS_LAND_DIR   the landing folder of land.sh (default <git common dir>/land)
#   SHALE_METRICS_CACHE_DIR  cache of the network data (default ~/.cache/shale-dev-metrics)
#   SHALE_METRICS_NET_TTL    seconds between two refreshes of the network data (default 300)
#   SHALE_METRICS_NOW        a fixed unix time (the test)
#   SHALE_BUILD_SLOT_DIR     the build-slot wrapper's folder (default ~/.cache/build-slot): build-slots/,
#                            timing.log, watchdog.log; a missing folder gives no build-slot metrics
#   SHALE_ZRAM_SYSFS         where the zram devices are (default /sys/block)
#   SHALE_METRICS_PROC       the process table (default /proc; the test points it at a fixture)
#   SHALE_METRICS_DISK_TTL   seconds between two measurements of the disk use (default 1800); the
#                            measuring runs in a niced background job and never blocks this script
#   SHALE_METRICS_DISK_SYNC  non-empty: measure in the foreground (the test)
# `gh`, `fj`, `git`, `podman` and `pgrep` are found through PATH (the test puts fakes first).
set -euo pipefail

NOW=${SHALE_METRICS_NOW:-$(date +%s)}
OUTDIR=${SHALE_METRICS_DIR:-/var/lib/node_exporter/textfile}
TTL=${SHALE_METRICS_NET_TTL:-300}
CACHE=${SHALE_METRICS_CACHE_DIR:-${XDG_CACHE_HOME:-$HOME/.cache}/shale-dev-metrics}
GH_REPO=rabalyn/shale
FJ_HOST=git.home.rabalyn.de
FJ_REPO=raba/shale

if [ ! -d "$OUTDIR" ] || [ ! -w "$OUTDIR" ]; then
  echo "dev-metrics: $OUTDIR is missing or not writable; skipped (see docs/dev-metrics.md)"
  exit 0
fi

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
COMMON=$(git -C "$HERE" rev-parse --path-format=absolute --git-common-dir)
MAIN=$(dirname "$COMMON")
LAND=${SHALE_METRICS_LAND_DIR:-$COMMON/land}
mkdir -p "$CACHE"

OUT=$(mktemp "$OUTDIR/.shale.prom.XXXXXX")
trap 'rm -f "$OUT"' EXIT

# --- network data, cached ---------------------------------------------------------------------
# Every source keeps its last good data; `<source>.ok` says whether the last try worked and
# `<source>.ts` when the data was fetched. A failing try keeps the old data.
mark() { # <source> <ok 0|1>
  echo "$2" > "$CACHE/$1.ok"
  [ "$2" = 1 ] && echo "$NOW" > "$CACHE/$1.ts"
  return 0
}

fetch_github() {
  local iso
  timeout 60 gh issue list -R "$GH_REPO" --state all --limit 3000 --json state,createdAt,closedAt,labels \
    --jq '.[] | [.state, .createdAt, (.closedAt // ""), ([.labels[].name] | join(","))] | @tsv' > "$CACHE/github-issues.new" &&
    timeout 60 gh release list -R "$GH_REPO" --limit 500 --json tagName,publishedAt \
      --jq '.[] | [.tagName, .publishedAt] | @tsv' > "$CACHE/github-releases.raw" || return 1
  : > "$CACHE/github-releases.new"
  while IFS=$'\t' read -r tag iso; do
    [ -n "$tag" ] || continue
    printf '%s\t%s\n' "$tag" "$(date -u -d "$iso" +%s 2>/dev/null || echo 0)" >> "$CACHE/github-releases.new"
  done < "$CACHE/github-releases.raw"
  mv -f "$CACHE/github-issues.new" "$CACHE/github-issues.tsv"
  mv -f "$CACHE/github-releases.new" "$CACHE/github-releases.tsv"
}

fetch_forgejo() {
  local p page
  : > "$CACHE/forgejo.new"
  for p in 1 2 3 4 5; do
    page=$(timeout 60 fj --host "$FJ_HOST" actions tasks -r "$FJ_REPO" -p "$p") || return 1
    [ -n "$page" ] || break
    printf '%s\n' "$page" >> "$CACHE/forgejo.new"
  done
  mv -f "$CACHE/forgejo.new" "$CACHE/forgejo.tsv"
}

fetch_git() { timeout 60 git -C "$MAIN" fetch -q --tags origin; }

refresh() {
  local src
  for src in github forgejo git; do
    if "fetch_$src"; then mark "$src" 1; else mark "$src" 0; fi
  done
  echo "$NOW" > "$CACHE/attempt"
}

exec 7>>"$CACHE/lock"
attempt=$(cat "$CACHE/attempt" 2>/dev/null || echo 0)
if [ $((NOW - attempt)) -ge "$TTL" ] || [ $((NOW - attempt)) -lt 0 ]; then
  # one refresh at a time; a second run uses the cache
  if flock -n 7; then refresh 2>/dev/null; fi
fi

# --- helpers --------------------------------------------------------------------------------
AWKLIB='
function esc(s) { gsub(/\\/, "\\\\", s); gsub(/"/, "\\\"", s); gsub(/\n/, "\\n", s); return s }
function h(name, type, help) { printf "# HELP %s %s\n# TYPE %s %s\n", name, help, name, type }
'
count() { # lines of stdin, as a number
  local n
  n=$(wc -l)
  echo $((n + 0))
}
family() { printf '# HELP %s %s\n# TYPE %s %s\n' "$1" "$3" "$1" "$2"; }

# --- the build-slot wrapper, the land lock queue, zram, disk use (#902) ------------------------------
PROC=${SHALE_METRICS_PROC:-/proc}
BS=${SHALE_BUILD_SLOT_DIR:-${HOME:-/nonexistent}/.cache/build-slot}
ZRAM=${SHALE_ZRAM_SYSFS:-/sys/block}
DISK_TTL=${SHALE_METRICS_DISK_TTL:-1800}
CLK=$(getconf CLK_TCK 2>/dev/null || echo 100)
case $CLK in ''|*[!0-9]*) CLK=100 ;; esac
BTIME=$(awk '$1 == "btime" { print $2 }' "$PROC/stat" 2>/dev/null || true)
BTIME=${BTIME:-0}

lbl() { # a label value for the text format: no newline or tab, \ and " escaped
  local v=${1//$'\n'/ }
  v=${v//$'\t'/ }; v=${v//\\/\\\\}; v=${v//\"/\\\"}
  printf '%s' "$v"
}
short_cmd() { local c=${1//$'\n'/ }; c=${c//$'\t'/ }; [ ${#c} -le 80 ] || c="${c:0:77}..."; printf '%s' "$c"; }
short_path() { # a worktree: its name; below $HOME: ~/...; else as it is
  local p=$1
  case $p in
    */.claude/worktrees/*) p=${p#*/.claude/worktrees/}; printf '%s' "${p%%/*}"; return 0 ;;
  esac
  if [ -n "${HOME:-}" ] && [ "$p" = "$HOME" ]; then printf '~'
  elif [ -n "${HOME:-}" ] && [ "${p#"$HOME"/}" != "$p" ]; then printf '~%s' "/${p#"$HOME"/}"
  else printf '%s' "$p"; fi
}
is_landing() { # does the command line run land.sh?
  local w words
  read -ra words <<< "$1"
  for w in "${words[@]}"; do [ "${w##*/}" = land.sh ] && return 0; done
  return 1
}
today_ts() { # HH:MM:SS (a log without a date): the latest such time not after NOW
  local ts
  ts=$(date -d "$(date -d "@$NOW" +%F) $1" +%s 2>/dev/null) || return 1
  [ "$ts" -le "$NOW" ] || ts=$((ts - 86400))
  echo "$ts"
}
proc_ppid() { # <pid>
  local s f
  s=$(cat "$PROC/$1/stat" 2>/dev/null) || return 1
  read -ra f <<< "${s##*) }"
  echo "${f[1]:-0}"
}
proc_start_ts() { # <pid>: unix start time of the process
  local s f
  s=$(cat "$PROC/$1/stat" 2>/dev/null) || return 1
  read -ra f <<< "${s##*) }"
  echo $((BTIME + ${f[19]:-0} / CLK))
}
proc_args() { # <pid> <array name>: the NUL-separated command line
  mapfile -d '' -t "$2" < "$PROC/$1/cmdline" 2>/dev/null
}

# Waiting build-slot.sh runs: a live `bash .../build-slot.sh cmd...` whose pid is in no slot's .who and
# whose parent is not itself a build-slot.sh (command substitutions share the command line).
# Prints start-time <TAB> pid <TAB> cwd <TAB> command, oldest first.
slot_waiters() {
  local held=" " f w pid ppid cwd cmd ts
  local -a args pargs
  [ -d "$PROC" ] || return 0
  for w in "$BS"/build-slots/slot*.who; do
    [ -s "$w" ] || continue
    read -r pid _ < "$w" || true
    held="$held$pid "
  done
  for f in $(command grep -la -- 'build-slot\.sh' "$PROC"/[0-9]*/cmdline 2>/dev/null || true); do
    pid=${f%/cmdline}; pid=${pid##*/}
    case $held in *" $pid "*) continue ;; esac
    proc_args "$pid" args || continue
    [ "${#args[@]}" -ge 3 ] || continue
    case ${args[0]##*/} in bash|sh|dash) ;; *) continue ;; esac
    [ "${args[1]##*/}" = build-slot.sh ] || continue
    ppid=$(proc_ppid "$pid") || continue
    if proc_args "$ppid" pargs && [ "${#pargs[@]}" -ge 2 ] && [ "${pargs[1]##*/}" = build-slot.sh ]; then continue; fi
    ts=$(proc_start_ts "$pid") || continue
    cwd=$(readlink "$PROC/$pid/cwd" 2>/dev/null || true)
    cmd="${args[*]:2}"; cmd=${cmd//$'\t'/ }; cmd=${cmd//$'\n'/ }
    printf '%s\t%s\t%s\t%s\n' "$ts" "$pid" "${cwd//$'\t'/ }" "$cmd"
  done | sort -t$'\t' -k1,1n -k2,2n
}

# land.sh runs waiting for a lock file of the landing folder: the blocked flock entries of
# /proc/locks for its inode, in the kernel's order. The blocked process is the `flock` child of
# land.sh; the branch comes from the arguments of land.sh. Prints start-time <TAB> branch.
lock_waiters() { # <lock file>
  local ino pid ppid ts i a br
  local -a args
  [ -e "$1" ] && [ -r "$PROC/locks" ] || return 0
  ino=$(stat -c %i "$1" 2>/dev/null) || return 0
  awk -v ino="$ino" '
    { o = ($2 == "->") ? 1 : 0
      if (!o) next
      split($(6 + o), a, ":")
      if (a[3] == ino) print $(5 + o) }' "$PROC/locks" |
  while read -r pid; do
    ppid=$(proc_ppid "$pid") || continue
    proc_args "$ppid" args || continue
    br=""
    for i in "${!args[@]}"; do
      [ "${args[$i]##*/}" = land.sh ] || continue
      for a in "${args[@]:$((i + 1))}"; do
        case $a in -*) ;; *) br="${br:+$br,}$a" ;; esac
      done
      break
    done
    ts=$(proc_start_ts "$ppid") || continue
    printf '%s\t%s\n' "$ts" "$br"
  done
}

# Disk use: measured in a niced background job into $CACHE/disk.tsv (W<TAB>worktree<TAB>branch<TAB>
# bytes, C<TAB>kind<TAB>path<TAB>bytes); this script only reads it.
PRIO=()
# -H: a symlink given on the command line is followed (.git/land and ~/.cache/shale-seed point to the build SSD)
dsize() { local s; s=$("${PRIO[@]}" du -s -x -H --block-size=1 -- "$1" 2>/dev/null | cut -f1 || true); echo "${s:-0}"; }
disk_measure() {
  local new="$CACHE/disk.tsv.new" wt name br tsum sz t d
  command -v nice >/dev/null 2>&1 && PRIO=(nice -n 19)
  command -v ionice >/dev/null 2>&1 && PRIO+=(ionice -c3)
  : > "$new"
  for d in "${HOME:-/nonexistent}"/.cache/*-target "${HOME:-/nonexistent}"/.cache/build-targets/*-target \
           "${HOME:-/nonexistent}"/.cache/shale-seed/* \
           "$COMMON/land/target" "$COMMON"/release/*; do
    [ -d "$d" ] || continue
    case $d in
      "$COMMON/land/target") t=land-target ;;
      "$COMMON"/release/*) t=release ;;
      */shale-seed/*) t=seed ;;
      *) t=cache-target ;;
    esac
    printf 'C\t%s\t%s\t%s\n' "$t" "$(short_path "$d")" "$(dsize "$d")" >> "$new"
  done
  for wt in "$MAIN"/.claude/worktrees/*/; do
    [ -d "$wt" ] || continue
    wt=${wt%/}; name=${wt##*/}; tsum=0
    for d in "$wt"/target*; do
      [ -d "$d" ] || continue
      sz=$(dsize "$d")
      # a target folder that is its own btrfs subvolume is another device: du -x leaves it out of the worktree
      [ "$(stat -c %d "$d" 2>/dev/null)" != "$(stat -c %d "$wt" 2>/dev/null)" ] || tsum=$((tsum + sz))
      printf 'C\tworktree-target\t%s\t%s\n' "$name/${d##*/}" "$sz" >> "$new"
    done
    br=$(git -C "$wt" rev-parse --abbrev-ref HEAD 2>/dev/null || true)
    sz=$(dsize "$wt"); sz=$((sz - tsum)); [ "$sz" -ge 0 ] || sz=0
    printf 'W\t%s\t%s\t%s\n' "$name" "$br" "$sz" >> "$new"
  done
  mv -f "$new" "$CACHE/disk.tsv"
  echo "$NOW" > "$CACHE/disk.ts"
}
dts=$(cat "$CACHE/disk.ts" 2>/dev/null || echo 0)
if [ $((NOW - dts)) -ge "$DISK_TTL" ] || [ $((NOW - dts)) -lt 0 ]; then
  # one measuring at a time (the lock); fd 7 (the network lock) is not passed on, the job runs on
  # after this script ends (the systemd unit has KillMode=process)
  if [ -n "${SHALE_METRICS_DISK_SYNC:-}" ]; then
    ( trap - EXIT; flock -n 8 || exit 0; disk_measure ) 7>&- 8>>"$CACHE/disk.lock" || true
  else
    ( trap - EXIT; flock -n 8 || exit 0; disk_measure ) 7>&- 8>>"$CACHE/disk.lock" >/dev/null 2>&1 < /dev/null &
    disown 2>/dev/null || true
  fi
fi

{
  # --- collector --------------------------------------------------------------------------
  family shale_dev_metrics_last_run_timestamp_seconds gauge "Unix time of this write."
  echo "shale_dev_metrics_last_run_timestamp_seconds $NOW"
  family shale_dev_metrics_source_ok gauge "1 when the last fetch of the source worked."
  for src in github forgejo git; do
    printf 'shale_dev_metrics_source_ok{source="%s"} %s\n' "$src" "$(cat "$CACHE/$src.ok" 2>/dev/null || echo 0)"
  done
  family shale_dev_metrics_source_age_seconds gauge "Age of the cached data of the source."
  for src in github forgejo git; do
    if ts=$(cat "$CACHE/$src.ts" 2>/dev/null); then
      printf 'shale_dev_metrics_source_age_seconds{source="%s"} %s\n' "$src" "$((NOW - ts))"
    fi
  done

  # --- landing ------------------------------------------------------------------------------
  # running: the lock is held (a land.sh from before FORGE-015 writes no `current`)
  running=0
  if [ -d "$LAND" ] && [ -e "$LAND/lock" ]; then
    if ! flock -n "$LAND/lock" true 2>/dev/null; then running=1; fi
  fi
  family shale_land_running gauge "1 while a landing holds the lock."
  echo "shale_land_running $running"

  # only `bash …scripts/land.sh` processes, not the shells of agents that mention it
  pids=$(pgrep -f '^[^ ]*bash [^ ]*scripts/land\.sh( |$)' 2>/dev/null || true)
  top=0
  if [ -n "$pids" ]; then
    list=$(echo "$pids" | paste -sd, -)
    # only top-level land.sh processes: the checks run in a subshell of the same script
    top=$(ps -o pid= -o ppid= -p "$list" 2>/dev/null | awk -v pl=",$list," '
      { n++; if (index(pl, "," $2 ",") == 0) top++ }
      END { print top + 0 }' || true)
    top=$((${top:-0} + 0))
  fi
  waiting=$((top - running))
  [ "$waiting" -ge 0 ] || waiting=0
  family shale_land_queue_waiting gauge "land.sh processes waiting for the lock."
  echo "shale_land_queue_waiting $waiting"

  if [ -e "$LAND/current" ]; then
    IFS=$'\t' read -r cstart cbranch cstep cstepstart < "$LAND/current" || true
    awk -v b="$cbranch" -v s="$cstep" "$AWKLIB"'BEGIN {
      h("shale_land_current_info", "gauge", "The running landing: branch and step.")
      printf "shale_land_current_info{branch=\"%s\",step=\"%s\"} 1\n", esc(b), esc(s) }'
    family shale_land_current_started_timestamp_seconds gauge "Start of the running landing."
    echo "shale_land_current_started_timestamp_seconds ${cstart:-0}"
    family shale_land_current_step_started_timestamp_seconds gauge "Start of the current step."
    echo "shale_land_current_step_started_timestamp_seconds ${cstepstart:-0}"
  fi

  if [ -s "$LAND/history.tsv" ]; then
    awk -F'\t' "$AWKLIB"'
      BEGIN { nres = split("landed failed conflict nothing error", R, " ") }
      NF >= 4 {
        tot[$4]++; sum[$4] += $2 - $1; cnt[$4]++
        lastend = $2; lastdur = $2 - $1; lastb = $3; lastr = $4; lastf = $5; load = $6
        if ($4 == "landed") succ = $2
        if ($4 == "failed" && $5 != "") failed[$5]++
        for (i = 7; i <= NF; i++) {
          if (!match($i, /=[0-9]+$/)) continue
          name = substr($i, 1, RSTART - 1); sec = substr($i, RSTART + 1)
          if (!(name in ssum)) order[++nord] = name
          ssum[name] += sec; scnt[name]++; slast[name] = sec
        }
      }
      END {
        h("shale_land_total", "counter", "Landings by result.")
        for (i = 1; i <= nres; i++) printf "shale_land_total{result=\"%s\"} %d\n", R[i], tot[R[i]]
        h("shale_land_duration_seconds_sum", "counter", "Sum of the landing durations by result.")
        for (i = 1; i <= nres; i++) printf "shale_land_duration_seconds_sum{result=\"%s\"} %d\n", R[i], sum[R[i]]
        h("shale_land_duration_seconds_count", "counter", "Number of landings by result.")
        for (i = 1; i <= nres; i++) printf "shale_land_duration_seconds_count{result=\"%s\"} %d\n", R[i], cnt[R[i]]
        if (lastr != "") {
          h("shale_land_last_end_timestamp_seconds", "gauge", "End of the last finished landing.")
          printf "shale_land_last_end_timestamp_seconds %d\n", lastend
          h("shale_land_last_duration_seconds", "gauge", "Duration of the last finished landing.")
          printf "shale_land_last_duration_seconds %d\n", lastdur
          h("shale_land_last_info", "gauge", "The last finished landing: branch, result, failing step.")
          printf "shale_land_last_info{branch=\"%s\",result=\"%s\",failed_step=\"%s\"} 1\n", esc(lastb), esc(lastr), esc(lastf)
        }
        if (succ != "") {
          h("shale_land_last_success_timestamp_seconds", "gauge", "End of the last landing that landed.")
          printf "shale_land_last_success_timestamp_seconds %d\n", succ
        }
        h("shale_land_step_last_duration_seconds", "gauge", "Last duration of each step.")
        for (i = 1; i <= nord; i++) printf "shale_land_step_last_duration_seconds{step=\"%s\"} %d\n", esc(order[i]), slast[order[i]]
        h("shale_land_step_duration_seconds_sum", "counter", "Sum of the durations of each step.")
        for (i = 1; i <= nord; i++) printf "shale_land_step_duration_seconds_sum{step=\"%s\"} %d\n", esc(order[i]), ssum[order[i]]
        h("shale_land_step_duration_seconds_count", "counter", "Number of runs of each step.")
        for (i = 1; i <= nord; i++) printf "shale_land_step_duration_seconds_count{step=\"%s\"} %d\n", esc(order[i]), scnt[order[i]]
        h("shale_land_failed_step_total", "counter", "Landings that failed at the step.")
        for (s in failed) printf "shale_land_failed_step_total{step=\"%s\"} %d\n", esc(s), failed[s]
        if (load != "") {
          h("shale_land_last_load1", "gauge", "1-minute load at the end of the last landing.")
          printf "shale_land_last_load1 %s\n", load
        }
      }' "$LAND/history.tsv"
  else
    awk "$AWKLIB"'BEGIN {
      split("landed failed conflict nothing error", R, " ")
      h("shale_land_total", "counter", "Landings by result.")
      for (i = 1; i <= 5; i++) printf "shale_land_total{result=\"%s\"} 0\n", R[i]
      h("shale_land_duration_seconds_sum", "counter", "Sum of the landing durations by result.")
      for (i = 1; i <= 5; i++) printf "shale_land_duration_seconds_sum{result=\"%s\"} 0\n", R[i]
      h("shale_land_duration_seconds_count", "counter", "Number of landings by result.")
      for (i = 1; i <= 5; i++) printf "shale_land_duration_seconds_count{result=\"%s\"} 0\n", R[i] }'
  fi

  # --- build and machine ----------------------------------------------------------------------
  family shale_build_processes gauge "Build processes on the machine."
  for kind in rustc cargo podman lualatex; do
    n=$( (pgrep -x "$kind" 2>/dev/null || true) | count)
    printf 'shale_build_processes{kind="%s"} %s\n' "$kind" "$n"
  done
  family shale_podman_containers_running gauge "Running podman containers."
  if command -v podman >/dev/null 2>&1; then
    n=$( (podman ps -q 2>/dev/null || true) | count)
  else
    n=0
  fi
  echo "shale_podman_containers_running $n"

  # --- agents -----------------------------------------------------------------------------------
  family shale_claude_processes gauge "Claude Code processes on the machine."
  echo "shale_claude_processes $( (pgrep -x claude 2>/dev/null || true) | count)"
  family shale_claude_worktrees gauge "Directories under .claude/worktrees/ of the main checkout."
  n=0
  if [ -d "$MAIN/.claude/worktrees" ]; then
    n=$(find "$MAIN/.claude/worktrees" -mindepth 1 -maxdepth 1 -type d | count)
  fi
  echo "shale_claude_worktrees $n"
  family shale_git_worktrees gauge "Entries of git worktree list."
  echo "shale_git_worktrees $( (git -C "$MAIN" worktree list 2>/dev/null || true) | count)"

  # --- issues -----------------------------------------------------------------------------------
  if [ -f "$CACHE/github-issues.tsv" ]; then
    cutoff=$(date -u -d "@$((NOW - 86400))" +%Y-%m-%dT%H:%M:%SZ)
    awk -F'\t' -v cutoff="$cutoff" "$AWKLIB"'
      { st = tolower($1); n[st]++
        if ($1 == "OPEN" || st == "open") {
          if ($4 == "") by["none"]++
          else { k = split($4, L, ","); for (i = 1; i <= k; i++) by[L[i]]++ }
        }
        if ($2 >= cutoff) created++
        if ($3 != "" && $3 >= cutoff) closed++ }
      END {
        h("shale_github_issues", "gauge", "Issues of rabalyn/shale by state.")
        printf "shale_github_issues{state=\"open\"} %d\nshale_github_issues{state=\"closed\"} %d\n", n["open"], n["closed"]
        h("shale_github_issues_open_by_label", "gauge", "Open issues by label (none: no label).")
        for (l in by) printf "shale_github_issues_open_by_label{label=\"%s\"} %d\n", esc(l), by[l]
        h("shale_github_issues_created_24h", "gauge", "Issues created in the last 24 hours.")
        printf "shale_github_issues_created_24h %d\n", created
        h("shale_github_issues_closed_24h", "gauge", "Issues closed in the last 24 hours.")
        printf "shale_github_issues_closed_24h %d\n", closed }' "$CACHE/github-issues.tsv"
  fi

  # --- releases ---------------------------------------------------------------------------------
  tags=$(git -C "$MAIN" tag -l 'v*' --sort=version:refname \
    --format='%(refname:strip=2)%09%(creatordate:unix)%09%(if)%(*objectname)%(then)%(*objectname)%(else)%(objectname)%(end)' 2>/dev/null || true)
  echo "$tags" | awk -F'\t' "$AWKLIB"'
    NF >= 3 { if (index($1, "-")) rc++; else rel++ }
    END {
      h("shale_git_tags", "gauge", "Tags v* by kind (rc: pre-release).")
      printf "shale_git_tags{kind=\"release\"} %d\nshale_git_tags{kind=\"rc\"} %d\n", rel, rc }'
  if [ -f "$CACHE/github-releases.tsv" ]; then
    awk -F'\t' "$AWKLIB"'
      { n++; t[n] = $1; p[n] = $2 }
      END {
        h("shale_github_releases", "gauge", "GitHub releases.")
        printf "shale_github_releases %d\n", n
        h("shale_github_release_published_timestamp_seconds", "gauge", "Publication time of each GitHub release.")
        for (i = 1; i <= n; i++) printf "shale_github_release_published_timestamp_seconds{tag=\"%s\"} %d\n", esc(t[i]), p[i] }' "$CACHE/github-releases.tsv"
  fi

  # one run of Forgejo per tag: the tasks whose commit is the tag'"'"'s commit
  rel_file=/dev/null
  [ -f "$CACHE/github-releases.tsv" ] && rel_file="$CACHE/github-releases.tsv"
  fj_file=/dev/null
  [ -f "$CACHE/forgejo.tsv" ] && fj_file="$CACHE/forgejo.tsv"
  { [ -z "$tags" ] || printf '%s\n' "$tags" | sed 's/^/T\t/'; sed 's/^/R\t/' "$rel_file"; sed 's/^/F\t/' "$fj_file"; } |
    awk -F'\t' "$AWKLIB"'
      function secs(d,   hh, mm, ss) {
        hh = mm = ss = 0
        if (match(d, /[0-9]+h/)) hh = substr(d, RSTART, RLENGTH - 1)
        if (match(d, /[0-9]+m/)) mm = substr(d, RSTART, RLENGTH - 1)
        if (match(d, /[0-9]+s/)) ss = substr(d, RSTART, RLENGTH - 1)
        return hh * 3600 + mm * 60 + ss
      }
      $1 == "T" && NF >= 4 { nt++; tag[nt] = $2; tt[nt] = $3; sha[nt] = $4 }
      $1 == "R" { gh[$2] = 1 }
      $1 == "F" {
        line = $2
        for (i = 3; i <= NF; i++) line = line "\t" $i
        if (match(line, /^#[0-9]+ \([0-9a-f]+\) /) == 0) next
        split(line, w, " ")
        id = substr(w[1], 2) + 0; s = w[2]; gsub(/[()]/, "", s)
        st = w[3]; job = w[4]; dur = secs(w[5])
        fn++; fid[fn] = id; fsha[fn] = s; fst[fn] = st
        if (st == "success" || st == "failure" || st == "cancelled") {
          if (!(job in jid) || id > jid[job]) { jid[job] = id; jdur[job] = dur; jres[job] = st }
        }
      }
      END {
        h("shale_release_attempt", "gauge", "One per v* tag: Forgejo result and GitHub release; the value is the time of the tag.")
        for (i = 1; i <= nt; i++) {
          kind = index(tag[i], "-") ? "rc" : "release"
          bad = 0; run = 0; ok = 0
          for (j = 1; j <= fn; j++) {
            if (sha[i] == "" || substr(sha[i], 1, length(fsha[j])) != fsha[j]) continue
            if (fst[j] == "failure" || fst[j] == "cancelled") bad = 1
            else if (fst[j] == "running" || fst[j] == "waiting") run = 1
            else ok = 1
          }
          res = bad ? "failure" : run ? "running" : ok ? "success" : "none"
          printf "shale_release_attempt{tag=\"%s\",kind=\"%s\",forgejo=\"%s\",github_release=\"%s\"} %d\n", esc(tag[i]), kind, res, (tag[i] in gh) ? "yes" : "no", tt[i]
          cnt[kind SUBSEP res]++
        }
        h("shale_release_attempts", "gauge", "Tags by kind and Forgejo result.")
        for (k in cnt) { split(k, p, SUBSEP); printf "shale_release_attempts{kind=\"%s\",forgejo=\"%s\"} %d\n", p[1], p[2], cnt[k] }
        h("shale_forgejo_job_last_duration_seconds", "gauge", "Duration of the last finished Forgejo run of each job.")
        for (j in jid) printf "shale_forgejo_job_last_duration_seconds{job=\"%s\"} %d\n", esc(j), jdur[j]
        h("shale_forgejo_job_last_result", "gauge", "Result of the last finished Forgejo run of each job.")
        for (j in jid) printf "shale_forgejo_job_last_result{job=\"%s\",result=\"%s\"} 1\n", esc(j), jres[j]
      }'

  # --- land lock queue (#902) -------------------------------------------------------------------
  family shale_land_queue_waiter_info gauge "Each land.sh waiting for the landing lock (mode land) or the check lock (mode check); the value is its start time."
  for mode in land check; do
    lf=$LAND/lock; [ "$mode" = check ] && lf=$LAND/check-lock
    pos=0
    while IFS=$'\t' read -r ts br; do
      [ -n "$ts" ] || continue
      pos=$((pos + 1))
      printf 'shale_land_queue_waiter_info{position="%s",branch="%s",mode="%s"} %s\n' "$pos" "$(lbl "$br")" "$mode" "$ts"
    done < <(lock_waiters "$lf")
  done

  # --- build slots and their queue (#902) ---------------------------------------------------------
  if [ -d "$BS/build-slots" ]; then
    busy=""; info=""; started=""
    for w in "$BS"/build-slots/slot[0-9]*.who; do
      [ -e "$w" ] || continue
      n=${w##*/slot}; n=${n%.who}
      line=$(cat "$w" 2>/dev/null || true)
      b=0
      if [ -n "$line" ]; then
        pid=${line%% *}
        # a run that was killed without cleaning up leaves its line behind: the pid must live
        if [ -n "$pid" ] && [ -d "$PROC/$pid" ]; then b=1; fi
      fi
      busy="$busy$(printf 'shale_build_slot_busy{slot="%s"} %s' "$n" "$b")"$'\n'
      if [ "$b" = 1 ]; then
        rest=${line#* }; hms=${rest%% *}; rest=${rest#* }
        cwd=${rest%% :: *}; cmd=${rest#* :: }
        ld=no; is_landing "$cmd" && ld=yes
        info="$info$(printf 'shale_build_slot_info{slot="%s",folder="%s",command="%s",landing="%s"} 1' "$n" "$(lbl "$(short_path "$cwd")")" "$(lbl "$(short_cmd "$cmd")")" "$ld")"$'\n'
        if sts=$(today_ts "$hms"); then
          started="$started$(printf 'shale_build_slot_started_timestamp_seconds{slot="%s"} %s' "$n" "$sts")"$'\n'
        fi
      fi
    done
    if [ -n "$busy" ]; then
      family shale_build_slot_busy gauge "1 while a run holds the build slot."
      printf '%s' "$busy"
    fi
    if [ -n "$info" ]; then
      family shale_build_slot_info gauge "The run holding a build slot: worktree or folder, command, whether it is a landing."
      printf '%s' "$info"
      family shale_build_slot_started_timestamp_seconds gauge "Start of the run holding the build slot (the wrapper logs only the time of day)."
      printf '%s' "$started"
    fi
    family shale_build_slot3_paused gauge "1 while build-slots/slot3.off pauses slot 3."
    if [ -e "$BS/build-slots/slot3.off" ]; then echo "shale_build_slot3_paused 1"; else echo "shale_build_slot3_paused 0"; fi

    waiters=$(slot_waiters || true)
    qlen=0
    [ -z "$waiters" ] || qlen=$(printf '%s\n' "$waiters" | count)
    family shale_build_queue_length gauge "build-slot.sh runs waiting for a slot."
    echo "shale_build_queue_length $qlen"
    family shale_build_queue_waiter_info gauge "Each waiting build-slot.sh run, oldest first (position 1); the value is the time it started waiting."
    pos=0
    while IFS=$'\t' read -r ts pid cwd cmd; do
      [ -n "$ts" ] || continue
      pos=$((pos + 1))
      ld=no; is_landing "$cmd" && ld=yes
      printf 'shale_build_queue_waiter_info{position="%s",folder="%s",command="%s",landing="%s"} %s\n' \
        "$pos" "$(lbl "$(short_path "$cwd")")" "$(lbl "$(short_cmd "$cmd")")" "$ld" "$ts"
    done <<< "$waiters"
  fi

  # wait and run times of the last 50 runs (timing.log: one line per finished run)
  if [ -s "$BS/timing.log" ]; then
    tail -n 50 "$BS/timing.log" | awk "$AWKLIB"'
      { w = r = -1
        for (i = 1; i <= NF; i++) {
          if ($i ~ /^waited=[0-9]+$/) w = substr($i, 8) + 0
          else if ($i ~ /^run=[0-9]+$/) r = substr($i, 5) + 0
          if ($i == "::") break }
        if (w < 0 || r < 0) next
        n++; ws += w; rs += r; lw = w; lr = r
        if (w > wm) wm = w
        if (r > rm) rm = r }
      END {
        if (n == 0) exit
        h("shale_build_timing_recent_runs", "gauge", "Runs in the last lines of timing.log (at most 50).")
        printf "shale_build_timing_recent_runs %d\n", n
        h("shale_build_timing_recent_waited_seconds_avg", "gauge", "Average time those runs waited for a slot.")
        printf "shale_build_timing_recent_waited_seconds_avg %.1f\n", ws / n
        h("shale_build_timing_recent_waited_seconds_max", "gauge", "Longest wait among those runs.")
        printf "shale_build_timing_recent_waited_seconds_max %d\n", wm
        h("shale_build_timing_recent_run_seconds_avg", "gauge", "Average run time of those runs.")
        printf "shale_build_timing_recent_run_seconds_avg %.1f\n", rs / n
        h("shale_build_timing_recent_run_seconds_max", "gauge", "Longest run among those runs.")
        printf "shale_build_timing_recent_run_seconds_max %d\n", rm
        h("shale_build_timing_last_waited_seconds", "gauge", "Wait of the last finished run.")
        printf "shale_build_timing_last_waited_seconds %d\n", lw
        h("shale_build_timing_last_run_seconds", "gauge", "Run time of the last finished run.")
        printf "shale_build_timing_last_run_seconds %d\n", lr }'
  fi

  # --- zram and the watchdog (#902) ----------------------------------------------------------------
  zo=""; zc=""; zu=""; zd=""
  for d in "$ZRAM"/zram*; do
    [ -r "$d/mm_stat" ] || continue
    dev=${d##*/}
    read -r o c u _ < "$d/mm_stat" || true
    case "${o:-x}${c:-x}${u:-x}" in *[!0-9]*) continue ;; esac
    zo="$zo$(printf 'shale_zram_orig_data_bytes{device="%s"} %s' "$dev" "$o")"$'\n'
    zc="$zc$(printf 'shale_zram_compressed_bytes{device="%s"} %s' "$dev" "$c")"$'\n'
    zu="$zu$(printf 'shale_zram_mem_used_bytes{device="%s"} %s' "$dev" "$u")"$'\n'
    ds=$(cat "$d/disksize" 2>/dev/null || true)
    case "$ds" in ''|*[!0-9]*) ;; *) zd="$zd$(printf 'shale_zram_disksize_bytes{device="%s"} %s' "$dev" "$ds")"$'\n' ;; esac
  done
  if [ -n "$zo" ]; then
    family shale_zram_orig_data_bytes gauge "Data stored in the zram device (mm_stat field 1): the swap in use."
    printf '%s' "$zo"
    family shale_zram_compressed_bytes gauge "Compressed size of that data (mm_stat field 2)."
    printf '%s' "$zc"
    family shale_zram_mem_used_bytes gauge "RAM the zram device really uses (mm_stat field 3)."
    printf '%s' "$zu"
    if [ -n "$zd" ]; then
      family shale_zram_disksize_bytes gauge "Size of the zram device."
      printf '%s' "$zd"
    fi
  fi

  # watchdog.log has only a time of day per line: the count is of the lines in the file (the file
  # is rotated by hand, so it may fall), the last stop is the latest such time not after now
  if [ -f "$BS/watchdog.log" ]; then
    stops=$( (command grep -c 'stopping slot' "$BS/watchdog.log" || true) | head -n 1)
    family shale_build_watchdog_stops_total gauge "Runs the slot watchdog stopped (lines of watchdog.log)."
    echo "shale_build_watchdog_stops_total ${stops:-0}"
    lastline=$( (command grep 'stopping slot' "$BS/watchdog.log" || true) | tail -n 1)
    if [ -n "$lastline" ] && lts=$(today_ts "${lastline%% *}"); then
      family shale_build_watchdog_last_stop_timestamp_seconds gauge "Time of the last stop (the log has the time of day only: the latest such time not after now)."
      echo "shale_build_watchdog_last_stop_timestamp_seconds $lts"
    fi
  fi

  # --- disk use of worktrees and build caches (#902, measured in the background) ----------------------
  if [ -f "$CACHE/disk.tsv" ]; then
    family shale_disk_measured_timestamp_seconds gauge "When the disk use below was measured."
    echo "shale_disk_measured_timestamp_seconds $(cat "$CACHE/disk.ts" 2>/dev/null || echo 0)"
    awk -F'\t' "$AWKLIB"'
      $1 == "W" { wn++; wa[wn] = $2; wb[wn] = $3; wv[wn] = $4 }
      $1 == "C" { cn++; ck[cn] = $2; cp[cn] = $3; cv[cn] = $4 }
      END {
        h("shale_worktree_bytes", "gauge", "Disk use of each folder under .claude/worktrees/ without its target folders (du, reflink copies count in full).")
        for (i = 1; i <= wn; i++) printf "shale_worktree_bytes{worktree=\"%s\",branch=\"%s\"} %s\n", esc(wa[i]), esc(wb[i]), wv[i]
        h("shale_build_cache_bytes", "gauge", "Disk use of each build cache (du, reflink copies count in full).")
        for (i = 1; i <= cn; i++) printf "shale_build_cache_bytes{path=\"%s\",kind=\"%s\"} %s\n", esc(cp[i]), esc(ck[i]), cv[i] }' "$CACHE/disk.tsv"
  fi
} > "$OUT"

chmod 0644 "$OUT"
mv -f "$OUT" "$OUTDIR/shale.prom"
