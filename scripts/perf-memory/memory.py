#!/usr/bin/env python3
"""The memory harness (#1448, DEV-201 to DEV-221): measures how much memory Shale and its helpers use at the points of points.toml.

    memory.py list [--stage N]                     the points
    memory.py estimate [--stage N | --points A1,D2]   runs and time of a selection (the table's estimates)
    memory.py start --stage N --binary FILE --addons DIR --data FILE [...]    run a stage as a user service of its own, under a sleep lock, one at a time
    memory.py run   (same arguments)               the same in the foreground
    memory.py dry-run [--stage N] --binary FILE --addons DIR   every point once at its smallest size, into a data file of its own
    memory.py status [--list]                      one line: stage, done / failed / skipped / left, the current run, time left, alive
    memory.py stop                                 end the stage after cleaning up (only the recorded service or process)
    memory.py publish [--data FILE] [--out FILE]   copy the complete attempts of the data file into docs/perf/memory.jsonl (after the check for private data)
    memory.py tex                                  copy the TeX Live of the local test image into the state folder (the LaTeX points need it; nothing is built or downloaded)
    memory.py estimate --measured                  the measured minutes, seeding minutes and servers' memory of a result file next to the estimates
    memory.py selftest                             the tests of the harness's own parts (no Shale, no display)

Linux only. The points of part E (accounts connected and idle), F (everything on), G (memory capped) and H (4 cores, the real graphics card, no sampler) are described in docs/perf/README.md. A run of the points of parts A, B and D is made inside `unshare -rn`, one of the account points of part C (acct-* drivers) inside
`podman unshare` with Shale in the container of tests/ui-env (the place is a property of the driver, `drivers.place_of`): Shale is undumpable, so its PSS can be read only from
inside the user namespace. The stage itself runs outside both, because the stacks of part C need podman and the network of 127.0.0.1. Everything is in a run folder below /var/tmp (never /tmp, which is memory,
never in the home folder), with its own HOME and XDG folders, no session bus, no ssh-agent and only an explicit environment. Each run holds
the machine's test lock (scripts/test-lock.sh) and is refused while a build or a test run is going on, while less than 50 GB are free or too
little memory is left. See docs/perf/README.md, "How much memory does Shale need?".
"""
import argparse
import copy
import json
import os
import signal
import statistics
import subprocess
import sys
import tempfile
import time
import tomllib

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import accounts  # noqa: E402
import checks  # noqa: E402
import drivers  # noqa: E402
import fence  # noqa: E402
import groups  # noqa: E402
import guards  # noqa: E402
import memdata  # noqa: E402
import memsample  # noqa: E402
import needs  # noqa: E402
import runenv  # noqa: E402
import runone  # noqa: E402
import service  # noqa: E402
import stacks  # noqa: E402
import state  # noqa: E402
import texprep  # noqa: E402
import winsize  # noqa: E402

ROOT = os.path.dirname(os.path.dirname(HERE))
LOCK_SCRIPT = os.path.join(ROOT, "scripts", "test-lock.sh")
PUBLISHED = os.path.join(ROOT, "docs", "perf", "memory.jsonl")  # copied in on purpose by `memory.py publish`, never written by a stage
NS_ENV = "SHALE_MEMORY_NS"
UI_ENV = os.path.join(ROOT, "tests", "ui-env", "ui-env.sh")
PODMAN = os.environ.get("SHALE_UI_ENV_PODMAN", "podman")
ACCOUNT_KEYS = ("sync_poll_s", "quiet_min", "stuck_min", "post_index_keep", "restart_min_fraction", "min_store_bytes", "cli_pre_s", "signin_timeout_s", "feed_pointer", "feed_bursts", "feed_burst_ms", "feed_wheel_clicks", "proof_wait_min", "forge_rounds", "forge_stall_rounds", "forge_pointer", "window", "locate_timeout_s", "feed_stall_rounds", "cap_after_s", "tex_refused_roots", "idle_poll_s", "archive_consent_date", "seed_timeout_s")
POINT_KEYS = ("id", "part", "stage", "title", "driver", "runs", "minutes", "need_mem_mb", "notes")
GUARD_KEYS = ("min_free_gb", "mem_floor_mb", "psi_some_avg10_max", "guard_poll_s", "clear_wait_s", "busy_wait_s", "quit_timeout_s", "seed_timeout_s", "start_timeout_s", "repeat_on_disturbance", "run_dir")
RUN_KEYS = ("stop_s", "base_notes", "links_per_note", "vault_seed", "display", "work_hold_s", "video_seconds")
DRIVER_NAMES = ("settle", "settle-open", "export", "video", "tabs", "graph", "acct-sync", "acct-cli", "acct-archive", "acct-joint")


# ---------------------------------------------------------------- the table


def load_cfg(path=None):
    """points.toml, checked: every number the harness needs is in it, every point has its keys, ids are unique."""
    with open(path or os.path.join(HERE, "points.toml"), "rb") as f:
        cfg = tomllib.load(f)
    memsample.load_params(path)
    for section, keys in (("guards", GUARD_KEYS), ("run", RUN_KEYS)):
        missing = [k for k in keys if k not in cfg.get(section, {})]
        if missing:
            raise ValueError(f"points.toml [{section}] lacks {missing}")
    ids = [p.get("id") for p in cfg["point"]]
    if len(set(ids)) != len(ids):
        raise ValueError("points.toml: a point id is used twice")
    for p in cfg["point"]:
        missing = [k for k in POINT_KEYS if k not in p]
        if missing or p["driver"] not in DRIVER_NAMES:
            raise ValueError(f"points.toml: point {p.get('id')} lacks {missing} or has an unknown driver")
    missing = [k for k in ACCOUNT_KEYS if k not in cfg.get("accounts", {})]
    if missing:
        raise ValueError(f"points.toml [accounts] lacks {missing}")
    for p in cfg["point"]:
        if p["driver"] in drivers.ACCOUNT_DRIVERS:
            bad = [k for k in ("kind", "size", "first_runs", "restart_runs", "seed_minutes") if k not in p]
            joint = needs.is_joint(p)
            if bad or (p["kind"] not in stacks.KINDS and not joint) or p["first_runs"] + p["restart_runs"] != p["runs"] or (not joint and p["kind"] not in cfg["accounts"]["seed_timeout_s"]):
                raise ValueError(f"points.toml: account point {p['id']} lacks {bad}, has an unknown kind, runs that are not first_runs + restart_runs, or no seeding time limit")
            if joint:
                check_joint(cfg, p)
    cfg["accounts"].setdefault("tex_refused_roots", [])
    cfg["sampler"] = {k: cfg["sampler"][k] for k in memsample.SAMPLER_KEYS}
    return cfg


def capped_run(rec):
    """Whether the memory cap ended a process in a run (jointrun.capped_run): outcome `capped`, or a `cap` block that saw the kernel end one."""
    return rec["outcome"] == "capped" or bool((rec.get("cap") or {}).get("oom_kill"))


def check_joint(cfg, p):
    """A joint point (E2, F, G) names its kinds and their seeding, and its memory is Shale's plus the servers' (needs.py), so a change of one number cannot leave the other behind."""
    bad = [k for k in ("kinds", "mode", "seed_by_kind", "shale_mb") if k not in p]
    if not bad and (set(p["kinds"]) - set(accounts.JOINT_ORDER) or set(p["seed_by_kind"]) != set(p["kinds"]) or p["seed_minutes"] != sum(p["seed_by_kind"].values()) or "matrix" not in p["kinds"]):
        bad = ["kinds that fit (Matrix among them, seed_by_kind for each, seed_minutes as their sum)"]
    if not bad and (p["mode"] not in ("idle", "first-restart", "capped") or p["size"] not in cfg["servers_mb"].get(p["kinds"][0], {}) or p["need_mem_mb"] != needs.need_mb(cfg, p)):
        bad = [f"a mode, a size with servers' memory, and need_mem_mb = shale_mb + servers ({needs.need_mb(cfg, p) if 'size' in p else '?'})"]
    if not bad and p["mode"] == "capped" and (p.get("work") not in ("settled", "book", "first-sync") or not p.get("cap_mb") or (p["work"] != "first-sync" and not p.get("profile_from"))):
        bad = ["work (settled, book or first-sync), cap_mb and, for a restart, profile_from"]
    if bad:
        raise ValueError(f"points.toml: joint point {p['id']} lacks or has wrong {bad}")


def select(cfg, ids=None, stage=None):
    """The points of a selection, in the table's order: the ids named, or those of a stage (stage 1 or 2), or all."""
    pts = cfg["point"]
    if ids:
        names = [i.strip() for i in ids.split(",") if i.strip()]
        unknown = [n for n in names if n not in {p["id"] for p in pts}]
        if unknown:
            raise ValueError(f"unknown point(s): {', '.join(unknown)}")
        return [p for p in pts if p["id"] in names]
    return [p for p in pts if stage is None or p["stage"] == stage]


def apply_dry(cfg, points):
    """A copy of the table for the dry run: one run of each point at the small sizes, the shortened sampler and stop time."""
    out = copy.deepcopy(cfg)
    out["dry"] = True
    sizes = cfg["dry_run"]["sizes"]
    out["sampler"].update({k: v for k, v in cfg["dry_run"].items() if k in out["sampler"]})
    out["run"]["stop_s"] = cfg["dry_run"]["stop_s"]
    out["accounts"]["quiet_min"] = cfg["dry_run"]["quiet_min"]
    out["accounts"]["cap_after_s"] = sizes.get("cap_after_s", out["accounts"]["cap_after_s"])
    small = []
    for p in points:
        q = {**p, "runs": 1, "minutes": 2}
        q.update({k: v for k, v in sizes.items() if k in p})
        if needs.is_joint(p):
            q["stop_s"] = cfg["dry_run"]["joint_stop_s"]
        if p["driver"] == "acct-sync" or (needs.is_joint(p) and p["mode"] == "first-restart"):
            q.update(runs=2, first_runs=1, restart_runs=1)  # one first sync and one restart
        elif needs.is_joint(p):
            q.update(runs=1, first_runs=min(1, p["first_runs"]), restart_runs=min(1, p["restart_runs"]))  # E2 and G: one run of the work
        elif p["driver"] in drivers.ACCOUNT_DRIVERS:
            q.update(first_runs=1, restart_runs=0)
        small.append(q)
    return out, small


# ---------------------------------------------------------------- the plan: what is still to do


def plan(points, run_cfg, records, build, retry_failed):
    """[(point, run)] still to do. The point is the unit (DEV-212): one that has no complete attempt of this build (all its runs, under one attempt id, with one state of
    the harness) starts again from run 1 under a new attempt, and so does a point with a failed run when `retry_failed`; a skipped point is done. Records are never changed."""
    groups = memdata.by_group([r for r in records if r["shale"]["version"] == build["version"] and r["shale"]["commit"] == build["commit"]])
    todo = []
    for p in points:
        params = json.dumps(runone.point_params(p, run_cfg), sort_keys=True)
        recs = groups.get((p["id"], params, build["version"], build["commit"]), [])
        if recs and memdata.point_done(recs, retry_failed):
            continue
        todo += [(p, n) for n in range(1, p["runs"] + 1)]
    return todo


def json_params(rec):
    return json.dumps(rec["params"], sort_keys=True)


def counts(records, wanted):
    """done / failed / skipped among the records whose key is in `wanted` (a set of (point, run, params))."""
    out = {"done": 0, "failed": 0, "skipped": 0}
    for r in records:
        if (r["point"], r["run"], json_params(r)) in wanted:
            out["failed" if r["outcome"] == "failed" else "skipped" if r["outcome"] == "skipped" else "done"] += 1
    return out


# ---------------------------------------------------------------- the deadline (DEV-233)

DEADLINE_MARGIN = 1.15  # the table's minutes are estimates, and a run also starts servers and cleans up
LONG_SETTLE_EXTRA_S = 240  # per settled phase of a point of LONG_SETTLE_POINTS, which the table does not count


def parse_deadline(text):
    """`YYYY-MM-DD HH:MM` in local time, as seconds since the epoch."""
    import datetime

    try:
        return datetime.datetime.strptime(text.replace("T", " "), "%Y-%m-%d %H:%M").timestamp()
    except ValueError:
        sys.exit(f'memory.py: --deadline wants "YYYY-MM-DD HH:MM" (local time), not {text!r}')


def run_estimate(p, records, seed_min):
    """Seconds one run of the point may take: the median of its measured runs, else the table's share; plus the seeding that is still to do, plus a margin."""
    measured = [r["durations"]["run_s"] for r in records if r["point"] == p["id"] and r["outcome"] == "ok" and "run_s" in r["durations"]]
    if measured:
        run_s = statistics.median(measured)
    else:
        run_s = p["minutes"] * 60.0 / max(1, p["runs"])
        if p["id"] in LONG_SETTLE_POINTS:
            run_s += LONG_SETTLE_EXTRA_S * (2 if needs.is_joint(p) else 1)
    return (run_s + seed_min * 60.0) * DEADLINE_MARGIN


def missing_text(todo):
    """`A1 (runs 2, 3), B2 (run 1)`."""
    runs = {}
    for p, n in todo:
        runs.setdefault(p["id"], []).append(n)
    return ", ".join(f"{k} ({'run' if len(v) == 1 else 'runs'} {', '.join(map(str, v))})" for k, v in runs.items())


# ---------------------------------------------------------------- one run, from the stage


class StageStop(Exception):
    """The whole stage ends (disk), with this status."""


def check_places(points):
    """Refuses to start when a place that a selected driver needs does not work here: `unshare -rn` (the old drivers) or `podman unshare` (the account drivers)."""
    sys.path.insert(0, os.path.join(ROOT, "scripts", "perf-window"))
    import measure

    places = {drivers.place_of(p) for p in points}
    if places & {"unshare", "unshare-kwin"} and not measure.unshare_works():
        sys.exit("memory.py: `unshare -rn` does not work here, so the PSS of Shale cannot be read (it is undumpable): the harness does not run")
    if "podman" in places:
        rc, _, err = stacks.default_runner(["podman", "unshare", "true"], timeout=60)
        if rc != 0:
            sys.exit("memory.py: `podman unshare` does not work here, so the PSS of Shale in its container cannot be read: the harness does not run (" + err.strip()[-120:] + ")")


# the memory a try-out (`--trial`, DEV-236) leaves to whatever else the machine does
TRIAL_SPARE_MB = 6 * 1024


def trial_refusal(facts, min_free_gb, need_mem_mb):
    """Why a try-out does not start: a try-out runs beside builds and tests, but never takes the memory they may need, and never waits."""
    why = guards.classify(facts, min_free_gb, 0)
    if why["disk"]:
        return why["disk"][0]
    if need_mem_mb > facts["mem_mb"] - TRIAL_SPARE_MB:
        return f"too big for a try-out now: the point needs {need_mem_mb} MB, {facts['mem_mb']} MB are available and {TRIAL_SPARE_MB} MB stay free"
    return None


def wait_ready(a, cfg, p, on_wait):
    """Before a run: go, wait for a build or test run (up to `busy_wait_s`) or for memory (up to `clear_wait_s`); a disk shortage stops the stage."""
    g = cfg["guards"]
    if getattr(a, "trial", False):
        return trial_refusal(guards.gather(a.run_dir, LOCK_SCRIPT, extra=g.get("extra_paths", ())), g["min_free_gb"], p["need_mem_mb"])
    started = time.monotonic()
    while True:
        why = guards.classify(guards.gather(a.run_dir, LOCK_SCRIPT, extra=g.get("extra_paths", ())), g["min_free_gb"], p["need_mem_mb"])
        if why["disk"]:
            raise StageStop("stopped: " + why["disk"][0])
        waited = time.monotonic() - started
        if not why["busy"] and not why["memory"]:
            return None
        limit = g["busy_wait_s"] if why["busy"] else g["clear_wait_s"]
        if waited > limit:
            return "the machine stayed busy: " + "; ".join(why["busy"]) if why["busy"] else "; ".join(why["memory"])
        on_wait("waiting: " + "; ".join(why["busy"] + why["memory"]))
        time.sleep(30 if why["busy"] else 10)


def child_run(spec_path, result_path, limit_s, place="unshare", trial=False):
    """The run in a child under the test lock, in the place of its driver (`unshare -rn` or `podman unshare`); stopped by its process group (all of it is ours)
    at the hard limit and on Ctrl-C or SIGTERM."""
    cmd = [*([] if trial else [LOCK_SCRIPT, "run", "--"]), *drivers.PLACES[place], sys.executable, os.path.abspath(__file__), "_one", spec_path, result_path]
    proc = subprocess.Popen(cmd, start_new_session=True, stdin=subprocess.DEVNULL, env={**os.environ, NS_ENV: place})
    try:
        proc.wait(timeout=limit_s)
        return None
    except subprocess.TimeoutExpired:
        return f"the run hung: it was stopped by the harness after {limit_s} s"
    finally:
        if proc.poll() is None:
            for sig in (signal.SIGTERM, signal.SIGKILL):
                try:
                    os.killpg(proc.pid, sig)
                except OSError:
                    break
                try:
                    proc.wait(timeout=15)
                    break
                except subprocess.TimeoutExpired:
                    pass


PREFILLED = "SHALE_MEMORY_PREFILLED"  # prefill.ENV_VAR


def make_spec(a, cfg, p, run_no, vault_src, run_dir, build, extra=None):
    return {"point": p, "run_no": run_no, "cfg": cfg, "binary": a.binary, "addons": a.addons, "tools": dict(t.split("=", 1) for t in a.tool), "vault_src": vault_src, "run_dir": run_dir, "build": build, "series_dir": a.series, **(extra or {})}


# the base, everything small and everything medium: their settled phase is long, so growth shows (DEV-232)
LONG_SETTLE_POINTS = ("A2", "F1", "F2")
LONG_SETTLE_S = 300


def point_cfg(cfg, p):
    """The table as it counts for one point: a settled window of 5 minutes for `LONG_SETTLE_POINTS` (not in a dry run), with a settle timeout that leaves it room."""
    if cfg.get("dry") or p["id"] not in LONG_SETTLE_POINTS:
        return cfg
    s = cfg["sampler"]
    more = max(0, LONG_SETTLE_S - s["settle_window_s"])
    return {**cfg, "sampler": {**s, "settle_window_s": s["settle_window_s"] + more, "settle_timeout_s": s["settle_timeout_s"] + more}}


def keep_logs(run_dir, dest, cap=2_000_000):
    """The logs and pictures of a run that did not end well, kept beside the series: the run folder is removed, and without them there is no saying why it failed. Only
    the run folder itself and its `out` (not the vault, the profile or the spec), the last `cap` bytes of each log."""
    for sub in ("", "out"):
        src = os.path.join(run_dir, sub)
        for name in sorted(os.listdir(src)) if os.path.isdir(src) else []:
            path = os.path.join(src, name)
            if not name.endswith((".log", ".png", ".script")) or os.path.islink(path) or not os.path.isfile(path):
                continue
            os.makedirs(dest, exist_ok=True)
            with open(path, "rb") as f:
                if name.endswith(".log"):
                    f.seek(max(0, os.path.getsize(path) - cap))
                data = f.read()
            with open(os.path.join(dest, name), "wb") as f:
                f.write(data)


def one_record(a, cfg, folders, p, run_no, vault_src, build, extra=None):
    """Make one run (and repeat it when a build disturbed it): (record, guard kind or None). `extra`: more of the spec (an account point's stack copy and kept profile)."""
    cfg = point_cfg(cfg, p)
    g = cfg["guards"]
    limit = p.get("stop_s", cfg["run"]["stop_s"]) + 3 * cfg["sampler"]["settle_timeout_s"] + g["start_timeout_s"] + g["quit_timeout_s"] + 600
    notes = []
    for attempt in range(1 + g["repeat_on_disturbance"]):
        run_dir = folders.make()
        spec_path, result_path = os.path.join(run_dir, "spec.json"), os.path.join(os.path.dirname(run_dir), os.path.basename(run_dir) + ".result.json")
        spec = make_spec(a, cfg, p, run_no, vault_src, os.path.join(run_dir, "run"), build, {**(extra or {}), "token": "r" + os.path.basename(run_dir).removeprefix(runenv.PREFIX).lower().replace("_", "-")[:11], "ui_env": UI_ENV, "podman": PODMAN})
        os.makedirs(spec["run_dir"])
        with open(spec_path, "w") as f:
            json.dump(spec, f)
        bound = bind_run(a, cfg, p, spec, run_dir)
        if isinstance(bound, str):
            folders.remove(run_dir)
            return {**runone.skeleton(spec), "outcome": "void", "reason": bound, "largest": guards.largest_programs()}, "memory"
        with open(spec_path, "w") as f:
            json.dump(spec, f)
        hung = child_run(spec_path, result_path, limit, drivers.place_of(p), getattr(a, "trial", False))
        # after a normal end and after a kill at the hard limit: stop what is left (this process is the subreaper, so what lost its parent is its child)
        runenv.reap(memsample.ProcFS(), os.getpid(), run_dir, os.path.join(spec["run_dir"], "members.json"))
        if drivers.place_of(p) == "podman":
            fence.remove_stale(stacks.default_runner, PODMAN)  # a run killed at the hard limit leaves its container: ours, by name and label
        try:
            with open(result_path) as f:
                result = json.load(f)
            os.unlink(result_path)
        except (OSError, ValueError):
            result = None
        if a.series and (result is None or result["record"].get("outcome") != "ok"):
            keep_logs(spec["run_dir"], os.path.join(a.series, f"{p['id']}-run{run_no}-logs"))
        folders.remove(run_dir)
        if result is None:
            rec = runone.skeleton(spec)
            rec["reason"] = hung or "the run ended without a result"
            unbind_run(bound, rec)
            judge(rec)
            return rec, None
        rec = result["record"]
        unbind_run(bound, rec)
        if hung:
            rec["outcome"], rec["reason"] = "failed", hung
        judge(rec, result["guard"])
        if not rec["disturbances"] or attempt == g["repeat_on_disturbance"] or getattr(a, "trial", False):
            rec["disturbances"] += notes
            return rec, result["guard"]
        notes.append("repeated once: " + "; ".join(rec["disturbances"]))
    return rec, None


def bind_run(a, cfg, p, spec, run_dir):
    """The limits of one run (DEV-227), in place before it starts: each server of the point's stack copies limited again (a kept copy is started, not made) and second in the kernel's order,
    Shale's limit from what is free, and for a run outside a container its group. What was bound, for `unbind_run`; a reason (str) when the machine is too short; None outside a stage."""
    if not getattr(a, "groups", None):
        return None
    copies = spec.get("copies") or ({p["kind"]: spec["copy"]} if spec.get("copy") else {})
    servers = []
    for kind, c in sorted(copies.items()):
        need = cfg["servers_mb"].get(kind, {}).get(p.get("size"), 0)
        servers += [{**s, "kind": kind} for s in groups.limit_servers(stacks.default_runner, PODMAN, c["project"], need)]
    limit = groups.limit(cfg, p, sum(s["current_kb"] or 0 for s in servers) // 1024)
    if limit["mb"] is None:
        return f"the machine is short of memory: {limit['available_mb']} MB available, the servers of the point need about {limit['servers_need_mb']} MB and {groups.RESERVE_MB} MB stay free"
    limit["servers"] = [{"kind": s["kind"], "limit_mb": s["limit_mb"], "limited": s["limited"]} for s in servers]
    group = None if drivers.place_of(p) == "podman" else groups.make(a.groups, "run-" + os.path.basename(run_dir).removeprefix(runenv.PREFIX), limit["mb"])
    spec["limit"], spec["group"] = limit, group
    return {"limit": limit, "group": group, "servers": servers}


def unbind_run(bound, rec):
    """After a run: what the kernel counted goes into the record (the limit, the processes it ended in Shale's group and in the servers' groups); the run's group is removed."""
    if not bound:
        return
    limit = {**bound["limit"], **(rec.get("limit") or {})}
    if bound["group"]:
        read = checks.read_cgroup(bound["group"]) or {"events": {}}
        limit.update(oom=read["events"].get("oom", 0), oom_kill=read["events"].get("oom_kill", 0), peak_kb=read.get("peak_kb"))
        groups.remove(bound["group"])
    ended = []
    for s in bound["servers"]:
        after = groups.read_kills(s["group"]) if s["group"] else None
        if s["kills"] is not None and (after is None or after > s["kills"]):
            ended.append(f"{s['kind']}: {s['name']}" + (" is gone" if after is None else f", {after - s['kills']} process(es) ended"))
    rec["limit"] = limit
    if ended:
        rec["servers_ended"] = [memdata.scrub(x) for x in ended]


def gb_text(mb):
    """The size of a limit, rounded down, so "needs more than" never says more than was given."""
    return f"{mb * 10 // 1024 / 10:g} GB"


def judge(rec, guard=None):
    """What a finished run says (DEV-229, DEV-230), from the kernel's counters and the guard that ended it. Numbers of a run that says nothing about Shale are `void`; a run in which
    Shale reached its own limit is the result `more-than`. A capped point (G) keeps its own outcome: its limit is the thing measured."""
    if rec["outcome"] == "skipped":
        return
    limit, why = rec.get("limit") or {}, None
    capped = bool(rec["params"].get("cap_mb"))
    if rec.get("swap_kb", 0) > 0:
        why = f"{rec['swap_kb']} kB of the measured Shale were swapped out, so the numbers are too small"
    elif winsize.why_void(rec):
        why = winsize.why_void(rec)
    elif not capped and limit.get("mb") and limit.get("oom") and limit.get("oom_kill"):
        rec["outcome"], rec["reason"] = "more-than", f"needs more than {gb_text(limit['mb'])}: Shale and its helpers reached the limit of {limit['mb']} MB and the kernel ended a process"
        return
    elif guard == "memory":
        why = "the machine ran short of memory" + (f"; the largest programs: {', '.join(rec['largest'])}" if rec.get("largest") else "")
    elif rec.get("servers_ended"):
        why = "a test server lost a process: " + "; ".join(rec["servers_ended"])
    elif not capped and limit.get("oom_kill"):
        why = "the kernel ended a process of Shale below its limit, so the machine ran short of memory"
    if why:
        rec["outcome"], rec["reason"] = "void", why + (f"; before: {rec['reason']}" if rec["reason"] else "")


SETTLED_AS = ("more-than", "not-measurable")


def confirm(once, before_again, settled=False, may_repeat=lambda: True):
    """A run that reached its limit or says nothing is made once more (DEV-230): `once` makes a run, (record, guard kind); `before_again(record)` waits for the memory and takes down a
    server that was ended; `settled`: an earlier run of the point said already that it reaches its limit or cannot be measured, so nothing is repeated."""
    first, guard = once()
    if first["outcome"] not in ("more-than", "void") or settled or not may_repeat():
        return first, guard
    before_again(first)
    second, guard = once()
    tries = [{"outcome": r["outcome"], "reason": r["reason"]} for r in (first, second)]
    a, b = first["outcome"], second["outcome"]
    if a == "void" and b == "void":
        second["outcome"], second["reason"] = "not-measurable", f"not measurable on this machine: void twice; {second['reason']}"
    elif a == "more-than" and b == "more-than":
        second["reason"] += "; confirmed by a second run"
    elif a == "more-than" and b == "void":
        second, guard = first, guard
        second["reason"] += "; not confirmed: the second run was void"
    second["tries"] = tries
    return second, guard


def seed_vault(cfg, folders, vaults, p):
    """The vault of a point, made once per stage and kept in `vaults` by its arguments (copied for each run)."""
    args = drivers.vault_args(p, cfg["run"])
    key = drivers.vault_key(args)
    if key not in vaults:
        dest = folders.make()
        vault = os.path.join(dest, "vault")
        subprocess.run([sys.executable, os.path.join(ROOT, "scripts", "perf-window", "make-vault.py"), vault] + args, check=True, stdout=subprocess.DEVNULL, env={**drivers.GIT_ENV, "HOME": dest}, timeout=cfg["guards"]["seed_timeout_s"])
        vaults[key] = vault
    return vaults[key]


def safe_append(path, rec):
    """Append the record; one that the validator refuses (a bug of the harness) is kept as a failed record that says so."""
    try:
        memdata.append(path, rec)
    except ValueError as e:
        rec.update({"outcome": "failed", "reason": memdata.unname(memdata.scrub(str(e)))[:300], "settled": None, "peak": None, "pss_ok": False})
        for extra in ("phases", "largest", "tries", "prefilled", "servers_ended", "notes"):  # what could itself be the reason it was refused
            rec.pop(extra, None)
        rec["disturbances"] = [memdata.unname(memdata.scrub(d)) for d in rec.get("disturbances", [])]
        memdata.append(path, rec)


# ---------------------------------------------------------------- the stage


def stage_now(sdir, today=None, clock=time.time):
    """The reference date of the seeding (`--now`) for this stage: the day it started, kept in the state folder so that a resume uses the same one (the same seed and
    `--now` give the same data, DEV-191). The day itself, 00:00 UTC, must lie 10 minutes or more in the past (the mastodon seeding refuses a later one): in the first
    minutes after midnight UTC it is the day before. Shale drops posts older than 365 days, and the posts are dated over 300 days before this day."""
    import datetime

    path = os.path.join(sdir, "now.json")
    try:
        with open(path) as f:
            return json.load(f)["now"]
    except (OSError, ValueError, KeyError):
        pass
    t = clock()
    day = datetime.datetime.fromtimestamp(t, datetime.timezone.utc).date()
    if t - datetime.datetime.combine(day, datetime.time(), datetime.timezone.utc).timestamp() < 660:
        day -= datetime.timedelta(days=1)
    with open(path, "w") as f:
        json.dump({"now": day.isoformat()}, f)
    return day.isoformat()


def podman_storage(run=stacks.default_runner):
    """Where podman keeps its images and volumes (the stacks' data): that place counts in the 50 GB rule too. Empty when podman does not say."""
    rc, out, _ = run([PODMAN, "info", "--format", "{{.Store.GraphRoot}}"], timeout=60)
    path = out.strip()
    return [path] if rc == 0 and os.path.isdir(path) else []


class Stage:
    def __init__(self, a, cfg, points, label):
        self.a, self.cfg, self.points, self.label = a, cfg, points, label
        self.sdir = state.state_dir(a.state_dir)
        self.crashes = None  # service.CrashLog when this stage is a service (DEV-225)
        self.pool, self.keeps, self.now, self.attempts, self.harness, self.outcomes, self.vaults = None, {}, None, {}, None, {}, {}
        self.status = {"stage": label, "pid": os.getpid(), "start": runenv.start_ticks(os.getpid()), "state": "running", "done": 0, "failed": 0, "skipped": 0, "left": 0, "current": None, "est_left_s": 0, "updated": time.time()}

    def update(self, **kw):
        self.status.update(kw, updated=time.time())
        state.write_status(self.sdir, self.status)

    def refresh(self, records, todo, wanted):
        """The status counts the newest complete attempts and the attempts of this stage that are going on; an interrupted attempt of an earlier stage is named, never counted."""
        good, incomplete = memdata.usable(records)
        mine = {a["id"] for a in self.attempts.values()}
        shown = good + [r for r in records if (r.get("attempt") or {}).get("id") in mine and r not in good]
        per = {p["id"]: f"{sum(1 for r in shown if r['point'] == p['id'] and r['outcome'] != 'failed')}/{p['runs']} done, {sum(1 for r in shown if r['point'] == p['id'] and r['outcome'] == 'failed')} failed"
               + (f" ({incomplete[p['id']]})" if p["id"] in incomplete and p["id"] not in {x["point"] for x in shown} else "") for p in self.points}
        self.update(**counts(shown, wanted), left=len(todo), points=per, est_left_s=state.seconds_left([p for p, _ in todo], shown))

    def run(self):
        lock = state.InstanceLock(self.sdir)
        if not lock.acquire():
            sys.exit("memory.py: another stage is running here (see `memory.py status`)")
        folders = runenv.RunFolders(self.a.run_dir)
        self.pool = stacks.Stacks(ROOT, folders, podman=PODMAN, upstream=self.a.zammad_upstream, tools=dict(t.split("=", 1) for t in self.a.tool), say=lambda text: print("memory.py: " + text, flush=True))
        if any(drivers.place_of(p) == "podman" for p in self.points):
            # what an earlier crash left (a container of ours by its name and label, a copy of a stack by its marker) goes first, then the folders
            for name in fence.remove_stale(stacks.default_runner, PODMAN) + self.pool.stale(self.a.run_dir):
                print("memory.py: removed what a crash left:", name, flush=True)
            self.cfg["guards"]["extra_paths"] = podman_storage()
        runenv.remove_stale(self.a.run_dir)
        runenv.guard_signals()
        self.update(prefilled=os.environ.get(PREFILLED, ""))
        final = "crashed: see harness.log"
        try:
            final = self.loop(folders)
        except (KeyboardInterrupt, runenv.Interrupted):
            final = "stopped: ended on request, after cleaning up"
        except StageStop as e:
            final = str(e)
        finally:
            self.pool.release_all()
            if any(drivers.place_of(p) == "podman" for p in self.points):
                fence.remove_stale(stacks.default_runner, PODMAN)
            leftover = folders.cleanup()
            lock.release()
            self.update(state=final + (f" (not removed: {len(leftover)} folder(s) that are not ours any more)" if leftover else ""), current=None)
        if self.crashes:
            self.crashes.ended()
        return 0 if final == "finished" else 1

    def loop(self, folders):
        a, cfg = self.a, self.cfg
        memdata.repair(a.data)
        records = memdata.load(a.data) if os.path.exists(a.data) else []
        build = drivers.build_info(a.binary, self.sdir, {"version": a.build_version, "commit": a.build_commit, "profile": a.build_profile})
        todo = plan(self.points, cfg["run"], records, build, a.retry_failed)
        gave_up = self.crashes.given_up() if self.crashes else []
        if "" in gave_up:
            return f"stopped: the measurement crashed {service.MAX_CRASHES} times outside a point; see harness.log"
        left_out = sorted({p["id"] for p, _ in todo if p["id"] in gave_up})
        if left_out:
            todo = [(p, n) for p, n in todo if p["id"] not in gave_up]
            print(f"memory.py: left out after {service.MAX_CRASHES} crashes of the measurement at the point: {', '.join(left_out)}", flush=True)
            self.update(crashed_out=left_out)
        wanted = {(p["id"], n, json.dumps(runone.point_params(p, cfg["run"]), sort_keys=True)) for p in self.points for n in range(1, p["runs"] + 1)}
        self.refresh(records, todo, wanted)
        vaults = self.vaults = {}
        self.now = stage_now(self.sdir)
        self.harness = {**a.inputs, "now": self.now}
        self.announce_images(todo)
        self.update(missing="")
        for i, (p, n) in enumerate(todo):
            if not self.fits_deadline(p, records):
                missing = missing_text(todo[i:])
                self.update(missing=missing, current=None)
                print(f"memory.py: the deadline is too close for {p['id']} run {n}; not run: {missing}", flush=True)
                return f"stopped at the deadline: {len(todo) - i} runs missing"
            self.update(current={"point": p["id"], "run": n, "since": time.time()})
            if self.crashes:
                self.crashes.at(p["id"])
            if n == 1 or p["id"] not in self.attempts:
                self.begin_point(p)
            settled = any(self.outcomes.get((p["id"], k)) in SETTLED_AS for k in range(1, n))
            rec = confirm(lambda: self.one(folders, p, n, vaults, build), self.before_again, settled, lambda: self.fits_deadline(p, records))
            rec[0]["attempt"], rec[0]["harness"] = self.attempts[p["id"]], self.harness
            if getattr(a, "trial", False):
                rec[0]["trial"] = True
            if "prefilled" in rec[0]:
                rec[0]["prefilled"] = {k: memdata.scrub(v) for k, v in rec[0]["prefilled"].items()}
            safe_append(a.data, rec[0])
            records.append(rec[0])
            if self.crashes:
                self.crashes.passed()
            self.refresh(records, todo[i + 1 :], wanted)
            self.outcomes[(p["id"], n)] = "capped" if needs.is_joint(p) and capped_run(rec[0]) else rec[0]["outcome"]
            if not any(q["id"] == p["id"] for q, _ in todo[i + 1 :]):
                self.end_row(folders, p, [q for q, _ in todo[i + 1 :]])
            if rec[1] == "disk":
                raise StageStop("stopped: " + rec[0]["reason"])
            if rec[1] == "memory":
                self.wait_clear()
        return "finished"

    def seed_min(self, p):
        """Minutes of seeding a run of the point still has to wait for: nothing for a copy that is up, or that was filled ahead and can stand for it."""
        keys, extra, total = needs.seed_keys(p), {(k, s): e for k, s, e in needs.copy_keys(p)}, 0
        for (kind, size), minutes in keys.items():
            if any(k[:2] == (kind, size) for k in getattr(self.pool, "copies", {})):
                continue
            kept = getattr(self.pool, "kept", None)
            if kept:
                import prefill

                e = extra.get((kind, size), ())
                if kept.why_not(prefill.name_of(kind, size, e), kind, size, e, self.now) is None:
                    continue
            total += minutes
        return total

    def fits_deadline(self, p, records, clock=time.time):
        """Whether a run of the point that starts now is expected to end by `--deadline` (always without one)."""
        end = getattr(self.a, "deadline_at", None)
        return end is None or clock() + run_estimate(p, records, self.seed_min(p)) <= end

    def begin_point(self, p):
        """A point begins (always from run 1): a new attempt id, and a check that the binary is still the one the stage started with."""
        if sha256_of(self.a.binary) != self.a.inputs["binary_sha256"]:
            raise StageStop("stopped: the binary changed since the stage started (its sha256 differs): the numbers of one stage must come from one build")
        self.attempts[p["id"]] = {"id": os.urandom(6).hex(), "runs": p["runs"]}

    def announce_images(self, todo):
        """At the start of the stage: which images the account points need that are not here (said in the log and in the status; nothing is pulled)."""
        missing = {}
        for kind in sorted({k for p, _ in todo for k, _, _ in needs.copy_keys(p) if stacks.KINDS[k]["stack"]}):
            miss = self.pool.missing_images(kind)
            if miss:
                missing[kind] = miss
                print(f"memory.py: images that are not here, the points of {kind} will be skipped: {', '.join(miss)}", flush=True)
        self.update(missing_images=missing)

    def wait_net_clear(self):
        """Containers that are not ours on shale-ui-net (a normal stack, a UI test or a recording) are waited for, up to `busy_wait_s`; what is still there is returned."""
        end = time.monotonic() + self.cfg["guards"]["busy_wait_s"]
        while True:
            foreign = fence.foreign_on_net(stacks.default_runner, PODMAN)
            if not foreign or time.monotonic() > end:
                return foreign
            self.update(note="waiting: other containers are on shale-ui-net: " + ", ".join(foreign)[:120])
            time.sleep(30)

    def end_row(self, folders, p, rest=()):
        """The last run of a point is done: its kept profile stays while a later point restarts from it (`profile_from`: G from F), else it is taken away; the stack copies stay when the next
        point stands on the same ones (they are not seeded twice), else they are taken away."""
        wanted = {q.get("profile_from") for q in rest}
        for pid in {p["id"], p.get("profile_from")} - {None}:
            if pid in self.keeps and pid not in wanted:
                folders.remove(self.keeps.pop(pid))
        self.pool.release_except(set(needs.copy_keys(rest[0])) if rest else set())

    def one_account(self, folders, p, n, vaults, build, stub):
        """An account point: the copy of the stack (made and seeded once per stage), the kept profile, then the run in the fence."""
        a, cfg = self.a, self.cfg
        foreign = self.wait_net_clear()
        if foreign:
            stub.update(outcome="failed", reason="other containers stayed on the network of the fence (shale-ui-net), so the names of the copy would be ambiguous: " + ", ".join(foreign)[:200])
            return stub, None
        try:
            copy = self.pool.ensure(p["kind"], p["size"], self.now, cfg["accounts"]["seed_timeout_s"][p["kind"]], p.get("seed_extra", []), tag=self.label)
        except stacks.StackSkipped as e:
            stub.update(outcome="skipped", reason=memdata.scrub(str(e)))
            return stub, None
        except (stacks.StackFailed, OSError, subprocess.SubprocessError) as e:
            stub.update(outcome="failed", reason=memdata.scrub(str(e))[:300])
            return stub, None
        vault_src = seed_vault(cfg, folders, vaults, p)
        keep, why = self.keep_for(folders, p, n, vault_src, build, copy)
        if why:
            stub.update(outcome="failed", reason=memdata.scrub(why)[:300])
            return stub, None
        return self.with_seed_time(one_record(a, cfg, folders, p, n, vault_src, build, {"copy": copy, "keep": keep}), [copy])

    def keep_for(self, folders, p, n, vault_src, build, copy):
        """The kept profile of an acct-sync point: ({dir, save, cut_off}, None) or ({}, reason). Run 1 saves its profile. A restart whose kept profile is gone (a
        resume after a crash starts the whole point again from run 1, so a lost kept profile is not made again); when the first sync of the attempt failed there is nothing to start on and the restart is `failed` with that reason."""
        if p["driver"] not in ("acct-sync", "acct-joint"):
            return {}, None
        if p.get("profile_from"):
            return self.profile_of(folders, p, vault_src, build, copy)
        folder = self.keeps.get(p["id"]) or self.keeps.setdefault(p["id"], folders.make())
        keep = {"dir": folder, "save": n == 1}
        if n > p["first_runs"] and not os.path.isdir(os.path.join(folder, "profile")):
            return {}, "the first sync of this attempt left no profile to restart from (it failed); the restart has nothing to start on"
        try:
            with open(os.path.join(folder, "state.json")) as f:
                keep["cut_off"] = json.load(f).get("outcome") == "longer-than"
        except (OSError, ValueError):
            keep["cut_off"] = False
        return keep, None

    def profile_of(self, folders, p, vault_src, build, copies):
        """The kept profile that a capped point restarts from (`profile_from`: the joint first sync of F): the one the stage kept, else it is made now by that first sync, uncapped and not
        recorded. ({dir, save: False, cut_off}, None) or ({}, reason)."""
        src = p["profile_from"]
        folder = self.keeps.get(src)
        if folder and os.path.isdir(os.path.join(folder, "profile")):
            return {"dir": folder, "save": False, "cut_off": False}, None
        pf = next((q for q in self.points + self.cfg["point"] if q["id"] == src), None)
        if pf is None:
            return {}, f"the point {src} that this one restarts from is not in the table"
        folder = self.keeps.setdefault(src, folders.make())
        rec, _ = one_record(self.a, self.cfg, folders, pf, 1, seed_vault(self.cfg, folders, self.vaults, pf), build, {"copies": copies, "keep": {"dir": folder, "save": True}})
        if rec["outcome"] not in ("ok", "longer-than", "did-not-settle") or not os.path.isdir(os.path.join(folder, "profile")):
            return {}, f"the profile of {src} could not be made ({rec['outcome']}: {rec['reason']})"
        return {"dir": folder, "save": False, "cut_off": rec["outcome"] == "longer-than"}, None

    @staticmethod
    def with_seed_time(result, copies):
        """The seconds the copies of this point took to make and seed (once per copy: a copy kept for the next point counts for the point that made it) go into the record."""
        rec, guard = result
        secs = sum(c.get("seed_s", 0) for c in copies if not c.get("seed_counted"))
        rec["prefilled"] = {c.get("kind", ""): c.get("prefilled", "no") for c in copies}  # "yes", or why the stage seeded this copy itself (DEV-228)
        for c in copies:
            c["seed_counted"] = True
        if secs:
            rec["durations"]["seed_s"] = round(secs, 1)
        return rec, guard

    def gate(self, p):
        """The memory guard of the seeding of a joint point: before a server is started MemAvailable must hold the servers already up (it shows), this one's estimate and the floor of
        the machine; else wait up to `clear_wait_s`, then `StackFailed` (the point is failed and recorded, the stage goes on). The same floor and pressure end a run (`runone.tick`)."""
        g = self.cfg["guards"]

        def wait(kind, size):
            need, end = self.cfg["servers_mb"][kind][size] + g["mem_floor_mb"], time.monotonic() + g["clear_wait_s"]
            while guards.mem_available_mb() < need or guards.psi_memory() > g["psi_some_avg10_max"]:
                if time.monotonic() > end:
                    raise stacks.StackFailed(f"the memory of the machine stayed too tight to start the {kind} server (MemAvailable {guards.mem_available_mb()} MB, it needs about {need} MB with the floor)")
                self.update(note=f"waiting for memory before the {kind} server")
                time.sleep(10)
        return wait

    def one_joint(self, folders, p, n, vaults, build, stub):
        """A joint point (E2, F, G): the machine must have the memory for the servers and Shale (else it is skipped with the numbers), a second run of a capped point is made only when the first was
        ended by the cap, the copies of every kind stand side by side, then the run."""
        a, cfg = self.a, self.cfg
        ok, why = needs.fits(cfg, p, memdata.machine_info()["memory_kb"] // 1024)
        if not ok:
            stub.update(outcome="skipped", reason=memdata.scrub(why))
            return stub, None
        if p.get("again_if_capped") and n >= 2 and self.outcomes.get((p["id"], 1)) != "capped":
            stub.update(outcome="skipped", reason="the first run was not ended by the cap, so it is not made again")
            return stub, None
        foreign = self.wait_net_clear()
        if foreign:
            stub.update(outcome="failed", reason="other containers stayed on the network of the fence (shale-ui-net): " + ", ".join(foreign)[:200])
            return stub, None
        try:
            copies = self.pool.ensure_many([(k, p["size"], ()) for k in p["kinds"]], self.now, cfg["accounts"]["seed_timeout_s"], tag=self.label, gate=self.gate(p))
        except stacks.StackSkipped as e:
            stub.update(outcome="skipped", reason=memdata.scrub(str(e)))
            return stub, None
        except (stacks.StackFailed, OSError, subprocess.SubprocessError) as e:
            stub.update(outcome="failed", reason=memdata.scrub(str(e))[:300])
            return stub, None
        low = guards.during(guards.quick(a.run_dir), cfg["guards"])
        if low and low[0] == "memory":  # the servers are up and the machine is tight: this point is failed, the stage waits and goes on
            stub.update(outcome="void", reason=memdata.scrub(low[1]), largest=guards.largest_programs())
            return stub, "memory"
        vault_src = seed_vault(cfg, folders, vaults, p)
        keep, why = self.keep_for(folders, p, n, vault_src, build, copies)
        if why:
            stub.update(outcome="failed", reason=memdata.scrub(why)[:300])
            return stub, None
        return self.with_seed_time(one_record(self.a, cfg, folders, p, n, vault_src, build, {"copies": copies, "keep": keep}), list(copies.values()))

    def one(self, folders, p, n, vaults, build):
        a, cfg = self.a, self.cfg
        stub = runone.skeleton(make_spec(a, cfg, p, n, "", "", build))
        miss = drivers.missing_needs(p, a.addons, dict(t.split("=", 1) for t in a.tool))
        if miss:
            stub.update(outcome="skipped", reason=memdata.scrub("; ".join(miss)))
            return stub, None
        if needs.is_joint(p):  # a point that can never fit is recorded before the machine is waited for
            ok, why = needs.fits(cfg, p, memdata.machine_info()["memory_kb"] // 1024)
            if not ok:
                stub.update(outcome="skipped", reason=memdata.scrub(why))
                return stub, None
        busy = wait_ready(a, cfg, p, lambda why: self.update(note=why))
        if busy:
            stub.update(outcome="skipped" if getattr(a, "trial", False) else "failed", reason=memdata.scrub(busy))
            return stub, None
        if needs.is_joint(p):
            return self.one_joint(folders, p, n, vaults, build, stub)
        if drivers.place_of(p) == "podman":
            return self.one_account(folders, p, n, vaults, build, stub)
        self.pool.release_all()
        try:
            vault_src = seed_vault(cfg, folders, vaults, p)
        except (OSError, subprocess.SubprocessError) as e:
            stub.update(outcome="failed", reason=memdata.scrub(f"seeding the vault failed: {type(e).__name__}")[:200])
            return stub, None
        return one_record(a, cfg, folders, p, n, vault_src, build)

    def before_again(self, rec):
        """Before a run is made once more (DEV-230): a stack copy that lost a process is taken down (it is made or started again), and the memory has to be free again."""
        self.update(note=f"{rec['point']} run {rec['run']} is made once more: {rec['outcome']}")
        if rec.get("servers_ended"):
            self.pool.release_all()
        self.wait_clear()

    def wait_clear(self):
        """After a memory guard: wait (up to `clear_wait_s`) until MemAvailable is above the floor again, then go on."""
        g, end = self.cfg["guards"], time.monotonic() + self.cfg["guards"]["clear_wait_s"]
        while time.monotonic() < end and guards.mem_available_mb() < g["mem_floor_mb"] * 1.5:
            self.update(note="waiting for the memory of the machine to recover")
            time.sleep(10)


# ---------------------------------------------------------------- commands


def add_run_args(ap):
    ap.add_argument("--binary", required=True, help="the shale binary to measure (it is copied; its helpers come from --addons)")
    ap.add_argument("--addons", help="a folder with the helpers shale-source-<id> (and their .toml files) built from the same commit")
    ap.add_argument("--tool", action="append", default=[], help="NAME=FILE_OR_FOLDER of a program the points need: ffmpeg, pandoc, lualatex (nothing is downloaded)")
    ap.add_argument("--stage", type=int)
    ap.add_argument("--points", help="comma separated ids, instead of --stage")
    ap.add_argument("--data", help="the data file (default <state folder>/memory.jsonl; records are appended at once, never changed; a rerun continues what is missing)")
    ap.add_argument("--state-dir", default=state.default_state_dir(), help="status, lock, log, data, series and pictures (default ${XDG_STATE_HOME:-~/.local/state}/shale-memory; not below /tmp, not on a tmpfs)")
    ap.add_argument("--series", help="a folder for the time series of the runs (JSON lines); without it they are not kept")
    ap.add_argument("--run-root", help="a folder on disk for the run folders and all scratch (TMPDIR is <folder>/tmp; default: the run folders below [guards] run_dir of points.toml)")
    ap.add_argument("--deadline", help='"YYYY-MM-DD HH:MM", local time: no run starts that is expected to end after it; the stage then ends and says what is missing')
    ap.add_argument("--retry-failed", action="store_true", help="run the failed runs again")
    ap.add_argument("--prefilled", help=f"the folder of the test servers filled ahead with prefill.py (sets {PREFILLED} for the stage; without either the stage seeds its own copies)")
    ap.add_argument("--zammad-upstream", help="the folder tests/zammad-env/.work/upstream of a checkout: the first start of a Zammad copy clones its compose project from the internet, so it is copied from here (without it the Zammad points are skipped)")
    ap.add_argument("--build-version")
    ap.add_argument("--build-commit")
    ap.add_argument("--build-profile")
    ap.add_argument("--skip-latex", action="store_true", help="start although the LaTeX points have no TeX (run `memory.py tex` first): they are recorded as skipped")
    ap.add_argument("--check-only", action="store_true", help="look at the guards once and say whether a run would start")
    ap.add_argument("--trial", action="store_true", help="try the points out beside builds and test runs (no test lock): the records say `trial`, never count and are never published; a point that needs more than the available memory less 6 GB is skipped; not for `start`")


def sha256_of(path):
    import hashlib

    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def addons_sha(folder):
    """One digest of the helper files in the --addons folder (names and contents); "" without one."""
    import hashlib

    if not folder:
        return ""
    h = hashlib.sha256()
    for n in sorted(os.listdir(folder)):
        if n.startswith("shale-source-") and os.path.isfile(os.path.join(folder, n)):
            h.update(n.encode() + b"\0" + sha256_of(os.path.join(folder, n)).encode())
    return h.hexdigest()


def check_inputs(a):
    """--binary and --addons must exist (a clean-up job clears `target*` folders, also in a locked worktree: give a path outside them); returns the digests that every record of
    the stage carries, so two records of one attempt never come from two builds."""
    if not os.path.isfile(a.binary):
        sys.exit(f"memory.py: --binary {a.binary} is not a file")
    if a.addons and not os.path.isdir(a.addons):
        sys.exit(f"memory.py: --addons {a.addons} is not a folder")
    return {"binary_sha256": sha256_of(a.binary), "addons_sha256": addons_sha(a.addons)}


def use_run_root(a):
    """`--run-root` (DEV-226): the run folders are made directly in it and what else is scratch goes to its `tmp` (TMPDIR of the stage and of everything it starts)."""
    if not getattr(a, "run_root", None):
        return None
    root = os.path.abspath(a.run_root)
    runenv.refuse_volatile(root)
    os.makedirs(os.path.join(root, "tmp"), exist_ok=True)
    os.environ["TMPDIR"] = os.path.join(root, "tmp")
    tempfile.tempdir = None  # read TMPDIR again
    return root


def use_prefilled(a):
    """`--prefilled DIR` (DEV-231), or else the variable as it is: the folder of the kept copies, which must exist, put into the environment the stage and its service read; "" without."""
    path = getattr(a, "prefilled", None) or os.environ.get(PREFILLED)
    if not path:
        return ""
    path = os.path.abspath(path)
    if not os.path.isdir(path):
        sys.exit(f"memory.py: the folder of the servers filled ahead, {path}, does not exist (--prefilled or {PREFILLED})")
    os.environ[PREFILLED] = path
    return path


def prepare(a):
    cfg = load_cfg()
    use_prefilled(a)
    a.deadline_at = parse_deadline(a.deadline) if getattr(a, "deadline", None) else None
    try:
        a.run_dir = use_run_root(a) or a.run_dir or cfg["guards"]["run_dir"]
        runenv.refuse_volatile(a.state_dir)
        a.data = a.data or os.path.join(a.state_dir, "trial.jsonl" if getattr(a, "trial", False) else "memory.jsonl")
        runenv.refuse_volatile(os.path.dirname(os.path.abspath(a.data)))
    except ValueError as e:
        sys.exit("memory.py: " + str(e))
    if getattr(a, "series", None) is None and getattr(a, "cmd", "") != "dry-run":
        a.series = os.path.join(a.state_dir, "series")
    if getattr(a, "series", None):
        a.series = os.path.abspath(a.series)  # the run is started with another working folder
        os.makedirs(a.series, exist_ok=True)  # a folder named with --series that is missing made every run fail at its end
    points = select(cfg, a.points, a.stage)
    if not points:
        sys.exit("memory.py: no point selected (--stage N or --points A1,D2)")
    use_prepared_tex(a, points)
    return cfg, points


def use_prepared_tex(a, points):
    """The LaTeX points use the TeX Live that `memory.py tex` copied out of the local image, unless `--tool lualatex=` names another. Without either the start is refused and says what to do
    (five points would be skipped without a number otherwise); `--skip-latex` starts anyway."""
    ids = texprep.needs_latex(points)
    if not ids or any(t.startswith("lualatex=") for t in getattr(a, "tool", [])):
        return
    tool = texprep.tool_dir(a.state_dir)
    if tool:
        a.tool = list(a.tool) + [f"lualatex={tool}"]
    elif not getattr(a, "skip_latex", False) and not getattr(a, "check_only", False) and getattr(a, "cmd", "") in ("run", "start", "dry-run"):
        sys.exit(f"memory.py: the points {', '.join(ids)} need a LaTeX and this machine has none of its own: run `memory.py tex` first (it copies the TeX Live out of the local image {texprep.IMAGE}; nothing is built or "
                 "downloaded), or give --tool lualatex=PATH, or start with --skip-latex to have these points recorded as skipped")


def cmd_list(a):
    for p in select(load_cfg(), None, a.stage):
        print(f"{p['id']:4} stage {p['stage']}  {p['runs']} runs  {p['minutes']:3} min" + (f" + {p['seed_minutes']:3} min seeding" if p.get("seed_minutes") else "") + f"  {p['title']}" + (f"  (needs {', '.join(p['needs'])})" if p.get("needs") else ""))
    return 0


KEPT_START_MIN, ROOM_PERCENT = 2, 10  # restoring, starting and counting one kept copy (tiny ones took under 80 s); room for runs that are repeated


def totals(pts):
    """Minutes of the points as `estimate` adds them up: the table's runs, the longer settle it does not count, the seeding, and what starting kept copies takes instead."""
    starts, prev = 0, set()
    for p in pts:
        keys = set(needs.seed_keys(p))
        starts += len(keys - prev)
        prev = keys
    settle = sum(LONG_SETTLE_EXTRA_S * (2 if needs.is_joint(p) else 1) * p["runs"] for p in pts if p["id"] in LONG_SETTLE_POINTS) // 60
    return {"runs_min": sum(p["minutes"] for p in pts), "settle_min": settle, "seed_min": needs.seed_total(pts), "start_min": starts * KEPT_START_MIN}


def cmd_estimate(a):
    cfg = load_cfg()
    pts = select(cfg, a.points, a.stage)
    t = totals(pts)
    total = t["runs_min"] + t["settle_min"] + t["seed_min"]
    kept = t["runs_min"] + t["settle_min"] + t["start_min"]
    print(f"{len(pts)} points, {sum(p['runs'] for p in pts)} runs, about {total} min ({total / 60:.1f} h), of them {t['seed_min']} min ({t['seed_min'] / 60:.1f} h) for making and seeding the stacks and {t['settle_min']} min for the longer settle of "
          f"{', '.join(LONG_SETTLE_POINTS)}; the table's estimates until a stage has measured them")
    print(f"with the servers filled ahead (--prefilled): about {kept} min ({kept / 60:.1f} h, {t['start_min']} min of it for starting {t['start_min'] // KEPT_START_MIN} kept copies); "
          f"with {ROOM_PERCENT} % room for repeated runs {kept * (100 + ROOM_PERCENT) // 100} min ({kept * (100 + ROOM_PERCENT) / 6000:.1f} h)")
    if a.measured:
        return print_measured(cfg, pts, a.data or os.path.join(state.state_dir(a.state_dir), "memory.jsonl"))
    return 0


def measured_rows(cfg, pts, records):
    """Per finished point (the newest complete attempt, DEV-212): runs, estimated and measured minutes (the runs' own `run_s` summed), estimated and measured seeding minutes, and the servers' memory
    per kind and size (the highest `peak_kb` over the runs, in MB) next to `[servers_mb]`. Pure: the records are given."""
    good, _ = memdata.usable(records)
    rows, servers = [], {}
    for p in pts:
        rs = [r for r in good if r["point"] == p["id"] and r["outcome"] != "skipped"]
        if not rs:
            continue
        run_min = sum(r["durations"].get("run_s", 0) for r in rs) / 60
        seed_min = sum(r["durations"].get("seed_s", 0) for r in rs) / 60
        rows.append({"id": p["id"], "runs": f"{len(rs)}/{p['runs']}", "est_min": p["minutes"], "run_min": round(run_min, 1), "est_seed": p.get("seed_minutes", 0), "seed_min": round(seed_min, 1)})
        for r in rs:
            for kind, s in (r.get("servers") or {}).items():
                if s.get("peak_kb"):
                    key = (kind, s.get("size") or p.get("size"))
                    servers[key] = max(servers.get(key, 0), s["peak_kb"])
    return rows, {k: -(-v // 1024) for k, v in sorted(servers.items())}


def print_measured(cfg, pts, path):
    """The command that replaces the estimates after a stage: from the result file, per finished point the measured minutes and seeding minutes next to the table's, and the servers' memory
    in the shape of `[servers_mb]` of points.toml (the peak of the containers' cgroups, which includes their seeding)."""
    try:
        records = memdata.load(path)
    except (OSError, ValueError) as e:
        print(f"memory.py: no result file to read ({e})")
        return 1
    rows, servers = measured_rows(cfg, pts, records)
    print(f"{'point':14} {'runs':5} {'estimated min':>14} {'measured min':>13} {'est. seeding':>13} {'measured seeding':>17}")
    for r in rows:
        print(f"{r['id']:14} {r['runs']:5} {r['est_min']:>14} {r['run_min']:>13} {r['est_seed']:>13} {r['seed_min']:>17}")
    print("\n[servers_mb] measured (MB, the highest peak of the containers of a copy; replace the estimates in points.toml):")
    for (kind, size), mb in servers.items():
        est = cfg["servers_mb"].get(kind, {}).get(size)
        print(f"  servers_mb.{kind}.{size} = {mb}" + (f"   # estimate {est}" if est else ""))
    if not servers:
        print("  none recorded yet")
    return 0


def cmd_run(a, dry=False, argv=()):
    cfg, points = prepare(a)
    if a.check_only:
        facts = guards.gather(a.run_dir, LOCK_SCRIPT)
        why = guards.evaluate(facts, cfg["guards"]["min_free_gb"], max(p["need_mem_mb"] for p in points))
        print("\n".join(why) if why else "ok: a run would start")
        return 3 if why else 0
    check_places(points)
    a.inputs = check_inputs(a)
    runenv.setup_process()
    if dry:
        a.series = a.series or os.path.join(state.state_dir(a.state_dir), "dry-run-pictures")
        os.makedirs(a.series, exist_ok=True)
        cfg, points = apply_dry(cfg, points)
        a.data = os.path.join(state.state_dir(a.state_dir), "dry-run.jsonl")
        if os.path.exists(a.data):
            os.unlink(a.data)
    label = "dry run" if dry else f"stage {a.stage}" if a.stage else "points " + ",".join(p["id"] for p in points)
    a.groups = enter_groups(argv)
    stage, lock = Stage(a, cfg, points, label), None
    if getattr(a, "service_unit", None):
        stage.crashes = service.CrashLog(stage.sdir, a.service_unit)
        lock = sleep_lock() if a.sleep_lock else None
    code = stage.run()
    if lock:
        lock.stdin.close()
        lock.wait()
    if stage.crashes:
        return 0  # an orderly end: the manager must not start it again (only a crash leaves with another status)
    if dry:
        code = max(code, print_dry_summary(a.data))
    return code


def print_dry_summary(path):
    """ok / failed / skipped per workload; a failed, hung, did-not-settle or longer-than run is a failure."""
    bad = 0
    for r in memdata.load(path) if os.path.exists(path) else []:
        word = {"ok": "ok", "skipped": "skipped", "capped": "capped", "more-than": "more-than"}.get(r["outcome"], "failed")  # a capped run and one that reached its limit are results, not failures (DEV-217, DEV-230)
        bad += word == "failed"
        print(f"{word:8} {r['point']:4} {r['title']}" + (f": {r['reason']}" if r["reason"] else ""))
    return 1 if bad else 0


def enter_groups(argv, own=groups.own_cgroup, execv=os.execvp):
    """The group of the harness's own unit, taken over for the groups of the runs (DEV-227). A `run` or `dry-run` by hand is first started again in a delegated scope of its own, so
    nothing of the terminal's group is ever moved."""
    base = groups.ours(own())
    if base:
        return groups.delegate(base)
    unit = f"{groups.UNIT_PREFIX}{os.urandom(4).hex()}.scope"
    execv("systemd-run", ["systemd-run", "--user", "--scope", "--quiet", "--collect", f"--unit={unit}", "--property=Delegate=yes", "--property=OOMPolicy=continue", "--",
                          sys.executable, os.path.abspath(__file__), *argv])
    raise groups.NoGroup("systemd-run did not start the run in a scope of its own")


def inhibit_cmd(why):
    return ["systemd-inhibit", "--what=sleep:idle", "--mode=block", "--who=shale-memory-harness", f"--why={why}"]


def sleep_lock():
    """The sleep lock of a service: a child that holds it for as long as its input is open, so it is gone when this process ends, however it ends."""
    return subprocess.Popen(inhibit_cmd("Shale memory measurement") + ["cat"], stdin=subprocess.PIPE, stdout=subprocess.DEVNULL)


def cmd_start(a, argv, launch=subprocess.run, ask=service.running):
    """Start `run` as a user service of its own (DEV-225); refuses when the sleep lock is refused unless --without-sleep-lock."""
    if getattr(a, "trial", False):
        print("memory.py: `--trial` is for trying points out by hand (`run`, `dry-run`); a stage is measured without it")
        return 2
    cfg, _ = prepare(a)
    sdir = state.state_dir(a.state_dir)
    if state.InstanceLock(sdir).held_elsewhere() or ask(sdir):
        print("a stage is already running here:", state.status_line(state.read_status(sdir)))
        return 4
    if not a.without_sleep_lock:
        try:
            ok = subprocess.run(inhibit_cmd("Shale memory measurement") + ["true"], capture_output=True, timeout=30).returncode == 0
        except (OSError, subprocess.SubprocessError):
            ok = False
        if not ok:
            print("memory.py: the sleep lock (systemd-inhibit) was refused, so the machine could fall asleep during the night; not started. --without-sleep-lock starts anyway.")
            return 5
    unit = service.unit_name()
    run = [sys.executable, os.path.abspath(__file__), "run"] + argv + ["--service-unit", unit] + ([] if a.without_sleep_lock else ["--sleep-lock"])
    log = os.path.join(sdir, "harness.log")
    service.record(sdir, unit)
    try:
        r = launch(service.command(unit, run, log, os.getcwd(), sdir, os.environ), capture_output=True, text=True, timeout=60)
        why = "" if r.returncode == 0 else r.stderr.strip()
    except (OSError, subprocess.SubprocessError) as e:
        why = str(e)
    if why:
        print("memory.py: not started, systemd-run failed: " + why)
        return 6
    print(f"started ({unit}); log: {log}; `memory.py status` shows the progress")
    return 0


def cmd_status(a):
    cfg = load_cfg()
    sdir = state.state_dir(a.state_dir)
    st = state.read_status(sdir)
    print(state.status_line(st))
    unit = service.recorded(sdir)
    if unit:
        print(f"service {unit}: {service.unit_state(unit) or 'state unknown'}")
    if st and "prefilled" in st:
        print(f"test servers filled ahead: {st['prefilled']}" if st["prefilled"] else "no test servers filled ahead: the stage seeds its own")
    if st and st.get("crashed_out"):
        print("left out after repeated crashes: " + ", ".join(st["crashed_out"]))
    if st and st.get("missing"):
        print("not run, the deadline came first: " + st["missing"])
    if a.list and st:
        print("\n".join(f"  {k}: {v}" for k, v in sorted(st.get("points", {}).items())))
    return 0


def cmd_publish(a):
    """Copies the complete attempts of a data file into the file of the repository (docs/perf/memory.jsonl), after the check for private data that `memdata.load` makes of
    every record; an incomplete attempt and the older attempts stay in the state folder. The file is replaced whole, atomically."""
    src = a.data or os.path.join(a.state_dir, "memory.jsonl")
    try:
        records = memdata.load(src)
    except (OSError, ValueError) as e:
        sys.exit(f"memory.py: {e}")
    good, incomplete = memdata.usable(records)
    tmp = a.out + ".tmp"
    with open(tmp, "w", encoding="utf-8") as f:
        for r in good:
            f.write(json.dumps(r, sort_keys=True, separators=(",", ":")) + "\n")
        f.flush()
        os.fsync(f.fileno())
    os.replace(tmp, a.out)
    print(f"published {len(good)} records of {len({r['point'] for r in good})} points; not published, interrupted: " + (", ".join(f"{k} ({v})" for k, v in sorted(incomplete.items())) or "none"))
    return 0


def cmd_stop(a):
    cfg = load_cfg()
    sdir = state.state_dir(a.state_dir)
    print(service.stop(sdir) or state.stop(state.read_status(sdir)))
    return 0


def main(argv=None):
    argv = sys.argv[1:] if argv is None else argv
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name in ("list", "estimate"):
        s = sub.add_parser(name)
        s.add_argument("--stage", type=int)
        s.add_argument("--points")
        if name == "estimate":
            s.add_argument("--measured", action="store_true", help="read-only: per finished point of the result file the measured minutes, seeding minutes and the servers' memory next to the estimates")
            s.add_argument("--data", help="the result file (default <state folder>/memory.jsonl)")
            s.add_argument("--state-dir", default=state.default_state_dir())
    for name in ("run", "start", "dry-run"):
        s = sub.add_parser(name)
        add_run_args(s)
        if name == "run":
            s.add_argument("--service-unit", help=argparse.SUPPRESS)
            s.add_argument("--sleep-lock", action="store_true", help=argparse.SUPPRESS)
        if name == "start":
            s.add_argument("--without-sleep-lock", action="store_true", help="start although the sleep lock was refused")
    s = sub.add_parser("status")
    s.add_argument("--list", action="store_true")
    s.add_argument("--state-dir", default=state.default_state_dir())
    s = sub.add_parser("stop")
    s.add_argument("--state-dir", default=state.default_state_dir())
    s = sub.add_parser("publish")
    s.add_argument("--data", help="the data file of a stage (default <state folder>/memory.jsonl)")
    s.add_argument("--state-dir", default=state.default_state_dir())
    s.add_argument("--out", default=PUBLISHED, help="the file in the repository that gets only the complete attempts")
    s = sub.add_parser("tex")
    s.add_argument("--state-dir", default=state.default_state_dir())
    s.add_argument("--image", default=texprep.IMAGE, help="the local image that has a self-contained TeX Live in /opt/texlive (tests/tex-env)")
    s.add_argument("--podman", default=PODMAN)
    sub.add_parser("selftest")
    one = sub.add_parser("_one")
    one.add_argument("spec")
    one.add_argument("result")
    a = ap.parse_args(argv)
    a.run_dir = getattr(a, "run_dir", None)
    if a.cmd == "list":
        return cmd_list(a)
    if a.cmd == "estimate":
        return cmd_estimate(a)
    if a.cmd == "status":
        return cmd_status(a)
    if a.cmd == "stop":
        return cmd_stop(a)
    if a.cmd == "publish":
        return cmd_publish(a)
    if a.cmd == "tex":
        try:
            runenv.refuse_volatile(a.state_dir)
        except ValueError as e:
            sys.exit("memory.py: " + str(e))
        os.makedirs(a.state_dir, mode=0o700, exist_ok=True)
        return texprep.main(a, stacks.default_runner_env, a.state_dir)
    if a.cmd == "selftest":
        import selftests

        return selftests.run_all()
    if a.cmd == "_one":
        runone.main(a.spec, a.result)
        return 0
    if a.cmd == "start":
        return cmd_start(a, [x for x in argv[1:] if x != "--without-sleep-lock"])
    return cmd_run(a, dry=a.cmd == "dry-run", argv=argv)


if __name__ == "__main__":
    sys.exit(main())
