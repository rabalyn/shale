# Development metrics for Prometheus and Grafana

Spec FORGE-015 and FORGE-016, issue #368. `scripts/land.sh` records every landing in the git
folder; `scripts/dev-metrics.sh` turns that, the machine's processes and the data of GitHub and
Forgejo into a Prometheus text file that node_exporter's textfile collector serves. A Grafana
dashboard shows it.

## One-time setup (root)

```sh
sudo install -d -o raba -g node_exporter -m 0755 /var/lib/node_exporter/textfile
# in /etc/conf.d/prometheus-node-exporter:
NODE_EXPORTER_ARGS="--collector.textfile.directory=/var/lib/node_exporter/textfile"
sudo systemctl restart prometheus-node-exporter
```

`ProtectSystem=strict` in the node_exporter unit is fine: it only reads the folder.

## The timer (user)

```sh
systemctl --user link "$PWD/tools/dev-metrics/shale-dev-metrics.service" "$PWD/tools/dev-metrics/shale-dev-metrics.timer"
systemctl --user enable --now shale-dev-metrics.timer
```

The service runs `%h/Documents/Craft Anything/obsidian/app/scripts/dev-metrics.sh` every 30 seconds
(change the path in the unit when the main checkout is elsewhere). Without the folder the script
says so and does nothing. Try it by hand with `scripts/dev-metrics.sh`; `SHALE_METRICS_DIR=/tmp/x`
writes somewhere else. Data from the network (`gh`, `fj`, `git fetch --tags`) is cached in
`~/.cache/shale-dev-metrics/` and refreshed every `SHALE_METRICS_NET_TTL` seconds (default 300); a
failing source keeps its old data and shows as `shale_dev_metrics_source_ok{...} 0`.

## Dashboard

Import `tools/grafana/shale-landing.json` in Grafana (Dashboards, New, Import) and pick the Prometheus
data source that scrapes this machine's node_exporter.

It has rows for the landing, the build slots and their queue (who holds which slot, who waits at which position, wait and
run times), memory (MemAvailable, zram real RAM against the swap stored, memory pressure, watchdog stops), the disk (root
file system and build drive, the largest build caches and worktrees, and per-drive throughput, IOPS, write latency and discards), the machine, agents, issues, releases and CI.

The per-drive panels use node_exporter's `node_disk_*` metrics and the `Drives` variable (default `nvme0n1|sdc`:
nvme0n1 is the root SSD, sdc the build SSD mounted at `/run/media/raba/small`; the other option, "All drives", adds sda, sdb and sdd). The legends show friendly names (Root SSD, Build SSD, Apps SSD, Data SSD, HDD) set with `label_replace` in the queries.

## Metrics

All metrics are in the file `shale.prom`; node_exporter adds `instance` and `job`. Landings are read
from `<git common dir>/land/history.tsv` (FORGE-015). A Forgejo run counts as `failure` for a tag when
any of its tasks failed (or was cancelled), `running` when one is running or waiting and none failed,
`success` when all succeeded or were skipped, `none` when none of the last five pages of tasks has the
tag's commit.

| Metric | Meaning |
|---|---|
| `shale_dev_metrics_last_run_timestamp_seconds` | gauge, unix time of this write |
| `shale_dev_metrics_source_ok{source="github\|forgejo\|git"}` | 1 when the last fetch of that source worked, else 0 |
| `shale_dev_metrics_source_age_seconds{source=...}` | age of the cached data of that source |
| `shale_land_running` | 1 while a landing holds the lock, else 0 |
| `shale_land_queue_waiting` | number of land.sh processes waiting for the lock |
| `shale_land_current_info{branch="…",step="…"}` | 1, only while running |
| `shale_land_current_started_timestamp_seconds` | start of the running landing (absent when idle) |
| `shale_land_current_step_started_timestamp_seconds` | start of its current step (absent when idle) |
| `shale_land_total{result="landed\|failed\|conflict\|nothing\|error"}` | counter |
| `shale_land_duration_seconds_sum{result=…}` | counter, sum of landing durations |
| `shale_land_duration_seconds_count{result=…}` | counter |
| `shale_land_last_end_timestamp_seconds` | end of the last finished landing |
| `shale_land_last_duration_seconds` | its duration |
| `shale_land_last_info{branch="…",result="…",failed_step="…"}` | 1 (failed_step "" when none) |
| `shale_land_last_success_timestamp_seconds` | end of the last landing with result landed |
| `shale_land_step_last_duration_seconds{step="…"}` | last duration of each step name |
| `shale_land_step_duration_seconds_sum{step="…"}` | counter |
| `shale_land_step_duration_seconds_count{step="…"}` | counter |
| `shale_land_failed_step_total{step="…"}` | counter, landings that failed at that step |
| `shale_land_last_load1` | 1-minute load at the end of the last landing |
| `shale_build_processes{kind="rustc\|cargo\|podman\|lualatex"}` | process count |
| `shale_podman_containers_running` | (podman ps -q \| wc -l; 0 when podman is missing) |
| `shale_claude_processes` | Claude Code processes on the machine (pgrep -x claude) |
| `shale_claude_worktrees` | directories under <main checkout>/.claude/worktrees/ |
| `shale_git_worktrees` | entries of `git worktree list` |
| `shale_github_issues{state="open\|closed"}` |  |
| `shale_github_issues_open_by_label{label="…"}` | ("none" for unlabelled) |
| `shale_github_issues_created_24h, shale_github_issues_closed_24h` |  |
| `shale_git_tags{kind="release\|rc"}` | count of v* tags (rc = contains "-") |
| `shale_github_releases` | count of GitHub releases |
| `shale_github_release_published_timestamp_seconds{tag="vX.Y.Z"}` | one per GitHub release |
| `shale_release_attempt{tag="…",kind="release\|rc",forgejo="success\|failure\|running\|none",github_release="yes\|no"}` | value = unix time of the tag (tagger date) |
| `shale_release_attempts{kind=…,forgejo=…}` | count of tags per kind and Forgejo result |
| `shale_forgejo_job_last_duration_seconds{job="build\|env-tests\|coverage\|audit\|unused-deps\|mirror\|…"}` | last finished run of each job |
| `shale_forgejo_job_last_result{job=…,result=…}` | 1 for the last result of each job |
| `shale_build_slot_busy{slot="N"}` | 1 while a run holds build slot N (its `build-slots/slotN.who` names a live pid), else 0 |
| `shale_build_slot_info{slot,folder,command,landing}` | 1 per busy slot: the worktree name or the path under `~`, the command (80 characters at most) and whether it runs land.sh |
| `shale_build_slot_started_timestamp_seconds{slot}` | start of the run in the slot (the wrapper logs the time of day only: the latest such time not after now) |
| `shale_build_slot3_paused` | 1 while `build-slots/slot3.off` pauses slot 3, else 0 |
| `shale_build_queue_length` | live `build-slot.sh` runs whose pid is in no `.who` file: they wait for a slot |
| `shale_build_queue_waiter_info{position,folder,command,landing}` | one per waiting run, position 1 is the oldest (by process start time); the value is the unix time it started waiting |
| `shale_build_timing_recent_runs` | runs among the last 50 lines of `timing.log` |
| `shale_build_timing_recent_waited_seconds_avg`, `..._max` | average and longest wait of those runs |
| `shale_build_timing_recent_run_seconds_avg`, `..._max` | average and longest run time of those runs |
| `shale_build_timing_last_waited_seconds`, `shale_build_timing_last_run_seconds` | wait and run time of the last finished run |
| `shale_land_queue_waiter_info{position,branch,mode="land\|check"}` | one per land.sh blocked on `land/lock` (mode land) or `land/check-lock` (mode check), in the order of `/proc/locks`; the value is the unix time the process started |
| `shale_zram_orig_data_bytes{device}` | data stored in the zram device (`mm_stat` field 1): the swap in use |
| `shale_zram_compressed_bytes{device}` | its compressed size (field 2) |
| `shale_zram_mem_used_bytes{device}` | the RAM it really uses (field 3, `mem_used_total`) |
| `shale_zram_disksize_bytes{device}` | the device size |
| `shale_build_watchdog_stops_total` | lines of `watchdog.log` with `stopping slot` (a gauge: the file is rotated by hand) |
| `shale_build_watchdog_last_stop_timestamp_seconds` | time of the last such line; the log has the time of day only, so it is the latest such time not after now |
| `shale_disk_measured_timestamp_seconds` | when the disk use below was measured |
| `shale_worktree_bytes{worktree,branch}` | disk use of each folder under `<main checkout>/.claude/worktrees/` without its `target*` folders, with the branch it has checked out |
| `shale_build_cache_bytes{path,kind}` | disk use of a build cache; `kind` is `cache-target` (`~/.cache/*-target` and `~/.cache/build-targets/*-target`), `seed` (`~/.cache/shale-seed/*`), `land-target` (`<git common dir>/land/target`), `release` (`<git common dir>/release/*`) or `worktree-target` (a `target*` folder directly in a worktree, `path` is `<worktree>/<folder>`); symlinked folders (`.git/land`, `~/.cache/shale-seed`, `~/.cache/build-targets` on the build SSD) are followed, with `du -H -x` |

## Build slots, memory and disk (#902)

The build-slot wrapper lives outside the repository, in `${SHALE_BUILD_SLOT_DIR:-$HOME/.cache/build-slot}`:
`build-slots/slotN.who` (`PID HH:MM:SS CWD :: CMD`; empty when free), `build-slots/slot3.off`, `timing.log` and
`watchdog.log`. The script only reads them. A `.who` file whose pid is gone counts as free. A waiting run is a live
`bash …/build-slot.sh cmd…` (found in `/proc`, or in `SHALE_METRICS_PROC` in the test) that holds no slot; its working
directory and command line give `folder` and `command`. Label values are shortened (a worktree under
`.claude/worktrees/` shows its name, other paths below `$HOME` start with `~`) and escaped for the text format. A missing
folder or file gives no metric and no error. `SHALE_ZRAM_SYSFS` (default `/sys/block`) is where the `zram*` devices are.

The disk use is slow to measure (`du` over about 100 GB of build caches takes minutes), so it is cached in
`~/.cache/shale-dev-metrics/disk.tsv`. The 30 s run only reads that file. When it is older than
`SHALE_METRICS_DISK_TTL` seconds (default 1800) and no measuring runs (`disk.lock`), the run starts one in the
background, with `nice -n 19` and `ionice -c3` when available, and goes on without it; until the first measuring is done
there are no disk metrics. The systemd unit has `KillMode=process` so that the job outlives the 30 s run. The sizes are
allocated bytes of `du -s -x` (one file system). On btrfs, a reflink copy (a build cache copied from `shale-seed`) shares
its blocks with the original, so `du` counts the shared blocks once per copy and the sum of the caches is more than the
disk really holds; `btrfs filesystem du -s` shows the exclusive and shared parts of one folder if you need them. A
`target*` folder that is its own btrfs subvolume is another device for `du -x`, so it is not part of the worktree's size
and is listed once under `shale_build_cache_bytes`.
