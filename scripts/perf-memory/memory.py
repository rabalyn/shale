#!/usr/bin/env python3
"""The memory harness (#1448, DEV-201 to DEV-207): measures how much memory Shale and its helpers use at the points of points.toml.

    memory.py list [--stage N]                     the points
    memory.py estimate [--stage N | --points A1,D2]   runs and time of a selection (the table's estimates)
    memory.py start --stage N --binary FILE --addons DIR --data FILE [...]    detach a stage under a sleep lock, one instance at a time
    memory.py run   (same arguments)               the same in the foreground
    memory.py dry-run [--stage N] --binary FILE --addons DIR   every point once at its smallest size, into a data file of its own
    memory.py status [--list]                      one line: stage, done / failed / skipped / left, the current run, time left, alive
    memory.py stop                                 end the stage after cleaning up (only the recorded process)
    memory.py selftest                             the tests of the harness's own parts (no Shale, no display)

Linux only. A run is made inside `unshare -rn` (memory.py starts itself under it): Shale is undumpable, so its PSS can be read only from
inside the user namespace, and there is no network as a side effect. Everything is in a run folder below /var/tmp (never /tmp, which is memory,
never in the home folder), with its own HOME and XDG folders, no session bus, no ssh-agent and only an explicit environment. Each run holds
the machine's test lock (scripts/test-lock.sh) and is refused while a build or a test run is going on, while less than 50 GB are free or too
little memory is left. See docs/perf/README.md, "How much memory does Shale need?".
"""
import argparse
import copy
import json
import os
import signal
import subprocess
import sys
import time
import tomllib

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import drivers  # noqa: E402
import guards  # noqa: E402
import memdata  # noqa: E402
import memsample  # noqa: E402
import runenv  # noqa: E402
import runone  # noqa: E402
import state  # noqa: E402

ROOT = os.path.dirname(os.path.dirname(HERE))
LOCK_SCRIPT = os.path.join(ROOT, "scripts", "test-lock.sh")
DEFAULT_DATA = os.path.join(ROOT, "docs", "perf", "memory.jsonl")
NS_ENV = "SHALE_MEMORY_NS"
POINT_KEYS = ("id", "part", "stage", "title", "driver", "runs", "minutes", "need_mem_mb", "notes")
GUARD_KEYS = ("min_free_gb", "mem_floor_mb", "psi_some_avg10_max", "guard_poll_s", "clear_wait_s", "busy_wait_s", "quit_timeout_s", "seed_timeout_s", "start_timeout_s", "repeat_on_disturbance", "run_dir")
RUN_KEYS = ("stop_s", "base_notes", "links_per_note", "vault_seed", "display", "work_hold_s", "video_seconds")
DRIVER_NAMES = ("settle", "settle-open", "export", "video", "tabs", "graph")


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
    cfg["sampler"] = {k: cfg["sampler"][k] for k in memsample.SAMPLER_KEYS}
    return cfg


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
    sizes = cfg["dry_run"]["sizes"]
    out["sampler"].update({k: v for k, v in cfg["dry_run"].items() if k in out["sampler"]})
    out["run"]["stop_s"] = cfg["dry_run"]["stop_s"]
    small = []
    for p in points:
        q = {**p, "runs": 1, "minutes": 2}
        q.update({k: v for k, v in sizes.items() if k in p})
        small.append(q)
    return out, small


# ---------------------------------------------------------------- the plan: what is still to do


def plan(points, run_cfg, records, build, retry_failed):
    """[(point, run)] not done yet. The key is point, run, parameters and the build, so a result of another build is not taken for this one."""
    done = memdata.done_keys(records, retry_failed)
    skipped_points = {(r["point"], json_params(r)) for r in records if r["outcome"] == "skipped" and r["shale"]["version"] == build["version"] and r["shale"]["commit"] == build["commit"]}
    todo = []
    for p in points:
        params = json.dumps(runone.point_params(p, run_cfg), sort_keys=True)
        if (p["id"], params) in skipped_points:
            continue
        for n in range(1, p["runs"] + 1):
            if (p["id"], n, params, build["version"], build["commit"]) not in done:
                todo.append((p, n))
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


# ---------------------------------------------------------------- one run, from the stage


class StageStop(Exception):
    """The whole stage ends (disk), with this status."""


def namespace_ready():
    """Re-execute under `unshare -rn` unless this already is that namespace: Shale's PSS is readable only from inside it."""
    if os.environ.get(NS_ENV):
        return
    sys.path.insert(0, os.path.join(ROOT, "scripts", "perf-window"))
    import measure

    if not measure.unshare_works():
        sys.exit("memory.py: `unshare -rn` does not work here, so the PSS of Shale cannot be read (it is undumpable): the harness does not run")
    os.environ[NS_ENV] = "1"
    os.execvp("unshare", ["unshare", "-rn", sys.executable] + sys.argv)


def wait_ready(a, cfg, p, on_wait):
    """Before a run: go, wait for a build or test run (up to `busy_wait_s`) or for memory (up to `clear_wait_s`); a disk shortage stops the stage."""
    g = cfg["guards"]
    started = time.monotonic()
    while True:
        why = guards.classify(guards.gather(a.run_dir, LOCK_SCRIPT), g["min_free_gb"], p["need_mem_mb"])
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


def child_run(spec_path, result_path, limit_s):
    """The run in a child under the test lock; stopped by its process group (all of it is ours) at the hard limit and on Ctrl-C or SIGTERM."""
    cmd = [LOCK_SCRIPT, "run", "--", sys.executable, os.path.abspath(__file__), "_one", spec_path, result_path]
    proc = subprocess.Popen(cmd, start_new_session=True, stdin=subprocess.DEVNULL)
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


def make_spec(a, cfg, p, run_no, vault_src, run_dir, build):
    return {"point": p, "run_no": run_no, "cfg": cfg, "binary": a.binary, "addons": a.addons, "tools": dict(t.split("=", 1) for t in a.tool), "vault_src": vault_src, "run_dir": run_dir, "build": build, "series_dir": a.series}


def one_record(a, cfg, folders, p, run_no, vault_src, build):
    """Make one run (and repeat it when a build disturbed it): (record, guard kind or None)."""
    g = cfg["guards"]
    limit = cfg["run"]["stop_s"] + 3 * cfg["sampler"]["settle_timeout_s"] + g["start_timeout_s"] + g["quit_timeout_s"] + 600
    notes = []
    for attempt in range(1 + g["repeat_on_disturbance"]):
        run_dir = folders.make()
        spec_path, result_path = os.path.join(run_dir, "spec.json"), os.path.join(os.path.dirname(run_dir), os.path.basename(run_dir) + ".result.json")
        spec = make_spec(a, cfg, p, run_no, vault_src, os.path.join(run_dir, "run"), build)
        os.makedirs(spec["run_dir"])
        with open(spec_path, "w") as f:
            json.dump(spec, f)
        hung = child_run(spec_path, result_path, limit)
        # after a normal end and after a kill at the hard limit: stop what is left (this process is the subreaper, so what lost its parent is its child)
        runenv.reap(memsample.ProcFS(), os.getpid(), run_dir, os.path.join(spec["run_dir"], "members.json"))
        try:
            with open(result_path) as f:
                result = json.load(f)
            os.unlink(result_path)
        except (OSError, ValueError):
            result = None
        folders.remove(run_dir)
        if result is None:
            rec = runone.skeleton(spec)
            rec["reason"] = hung or "the run ended without a result"
            return rec, None
        rec = result["record"]
        if hung:
            rec["outcome"], rec["reason"] = "failed", hung
        if not rec["disturbances"] or attempt == g["repeat_on_disturbance"]:
            rec["disturbances"] += notes
            return rec, result["guard"]
        notes.append("repeated once: " + "; ".join(rec["disturbances"]))
    return rec, None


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
        rec.update({"outcome": "failed", "reason": memdata.scrub(str(e))[:300], "settled": None, "peak": None, "pss_ok": False})
        rec.pop("phases", None)
        memdata.append(path, rec)


# ---------------------------------------------------------------- the stage


class Stage:
    def __init__(self, a, cfg, points, label):
        self.a, self.cfg, self.points, self.label = a, cfg, points, label
        self.sdir = state.state_dir(a.run_dir)
        self.status = {"stage": label, "pid": os.getpid(), "start": runenv.start_ticks(os.getpid()), "state": "running", "done": 0, "failed": 0, "skipped": 0, "left": 0, "current": None, "est_left_s": 0, "updated": time.time()}

    def update(self, **kw):
        self.status.update(kw, updated=time.time())
        state.write_status(self.sdir, self.status)

    def refresh(self, records, todo, wanted):
        per = {p["id"]: f"{sum(1 for r in records if r['point'] == p['id'] and r['outcome'] != 'failed')}/{p['runs']} done, {sum(1 for r in records if r['point'] == p['id'] and r['outcome'] == 'failed')} failed" for p in self.points}
        self.update(**counts(records, wanted), left=len(todo), points=per, est_left_s=state.seconds_left([p for p, _ in todo], records))

    def run(self):
        lock = state.InstanceLock(self.sdir)
        if not lock.acquire():
            sys.exit("memory.py: another stage is running here (see `memory.py status`)")
        runenv.remove_stale(self.a.run_dir)
        folders = runenv.RunFolders(self.a.run_dir)
        runenv.guard_signals()
        final = "finished"
        try:
            final = self.loop(folders)
        except (KeyboardInterrupt, runenv.Interrupted):
            final = "stopped: ended on request, after cleaning up"
        except StageStop as e:
            final = str(e)
        finally:
            leftover = folders.cleanup()
            lock.release()
            self.update(state=final + (f" (not removed: {len(leftover)} folder(s) that are not ours any more)" if leftover else ""), current=None)
        return 0 if final == "finished" else 1

    def loop(self, folders):
        a, cfg = self.a, self.cfg
        memdata.repair(a.data)
        records = memdata.load(a.data) if os.path.exists(a.data) else []
        build = drivers.build_info(a.binary, self.sdir, {"version": a.build_version, "commit": a.build_commit, "profile": a.build_profile})
        todo = plan(self.points, cfg["run"], records, build, a.retry_failed)
        wanted = {(p["id"], n, json.dumps(runone.point_params(p, cfg["run"]), sort_keys=True)) for p in self.points for n in range(1, p["runs"] + 1)}
        self.refresh(records, todo, wanted)
        vaults = {}
        for i, (p, n) in enumerate(todo):
            self.update(current={"point": p["id"], "run": n, "since": time.time()})
            rec = self.one(folders, p, n, vaults, build)
            safe_append(a.data, rec[0])
            records.append(rec[0])
            self.refresh(records, todo[i + 1 :], wanted)
            if rec[1] == "disk":
                raise StageStop("stopped: " + rec[0]["reason"])
            if rec[1] == "memory":
                self.wait_clear()
        return "finished"

    def one(self, folders, p, n, vaults, build):
        a, cfg = self.a, self.cfg
        stub = runone.skeleton(make_spec(a, cfg, p, n, "", "", build))
        miss = drivers.missing_needs(p, a.addons, dict(t.split("=", 1) for t in a.tool))
        if miss:
            stub.update(outcome="skipped", reason=memdata.scrub("; ".join(miss)))
            return stub, None
        busy = wait_ready(a, cfg, p, lambda why: self.update(note=why))
        if busy:
            stub.update(outcome="failed", reason=busy)
            return stub, None
        try:
            vault_src = seed_vault(cfg, folders, vaults, p)
        except (OSError, subprocess.SubprocessError) as e:
            stub.update(outcome="failed", reason=memdata.scrub(f"seeding the vault failed: {type(e).__name__}")[:200])
            return stub, None
        return one_record(a, cfg, folders, p, n, vault_src, build)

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
    ap.add_argument("--data", default=DEFAULT_DATA, help="the data file (records are appended at once; a rerun continues what is missing)")
    ap.add_argument("--series", help="a folder for the time series of the runs (JSON lines); without it they are not kept")
    ap.add_argument("--run-dir", help="the parent of the run folders (default: [guards] run_dir of points.toml)")
    ap.add_argument("--retry-failed", action="store_true", help="run the failed runs again")
    ap.add_argument("--build-version")
    ap.add_argument("--build-commit")
    ap.add_argument("--build-profile")
    ap.add_argument("--check-only", action="store_true", help="look at the guards once and say whether a run would start")


def prepare(a):
    cfg = load_cfg()
    a.run_dir = a.run_dir or cfg["guards"]["run_dir"]
    points = select(cfg, a.points, a.stage)
    if not points:
        sys.exit("memory.py: no point selected (--stage N or --points A1,D2)")
    return cfg, points


def cmd_list(a):
    for p in select(load_cfg(), None, a.stage):
        print(f"{p['id']:4} stage {p['stage']}  {p['runs']} runs  {p['minutes']:3} min  {p['title']}" + (f"  (needs {', '.join(p['needs'])})" if p.get("needs") else ""))
    return 0


def cmd_estimate(a):
    cfg = load_cfg()
    pts = select(cfg, a.points, a.stage)
    mins = sum(p["minutes"] for p in pts)
    print(f"{len(pts)} points, {sum(p['runs'] for p in pts)} runs, about {mins} min ({mins / 60:.1f} h); the table's estimates until a stage has measured them")
    return 0


def cmd_run(a, dry=False):
    cfg, points = prepare(a)
    if a.check_only:
        facts = guards.gather(a.run_dir, LOCK_SCRIPT)
        why = guards.evaluate(facts, cfg["guards"]["min_free_gb"], max(p["need_mem_mb"] for p in points))
        print("\n".join(why) if why else "ok: a run would start")
        return 3 if why else 0
    namespace_ready()
    runenv.setup_process()
    if dry:
        a.series = a.series or os.path.join(state.state_dir(a.run_dir), "dry-run-pictures")
        os.makedirs(a.series, exist_ok=True)
        cfg, points = apply_dry(cfg, points)
        a.data = os.path.join(state.state_dir(a.run_dir), "dry-run.jsonl")
        if os.path.exists(a.data):
            os.unlink(a.data)
    label = "dry run" if dry else f"stage {a.stage}" if a.stage else "points " + ",".join(p["id"] for p in points)
    code = Stage(a, cfg, points, label).run()
    if dry:
        code = max(code, print_dry_summary(a.data))
    return code


def print_dry_summary(path):
    """ok / failed / skipped per workload; a failed, hung, did-not-settle or longer-than run is a failure."""
    bad = 0
    for r in memdata.load(path) if os.path.exists(path) else []:
        word = {"ok": "ok", "skipped": "skipped"}.get(r["outcome"], "failed")
        bad += word == "failed"
        print(f"{word:8} {r['point']:4} {r['title']}" + (f": {r['reason']}" if r["reason"] else ""))
    return 1 if bad else 0


def cmd_start(a, argv):
    """Detach `run` (new session, own log, one instance) under a sleep lock; refuses when the lock is refused unless --without-sleep-lock."""
    cfg, _ = prepare(a)
    sdir = state.state_dir(a.run_dir)
    if state.InstanceLock(sdir).held_elsewhere():
        print("a stage is already running here (the instance lock is held):", state.status_line(state.read_status(sdir)))
        return 4
    why = "Shale memory measurement, stage " + str(a.stage)
    inhibit = ["systemd-inhibit", "--what=sleep:idle", "--mode=block", "--who=shale-memory-harness", f"--why={why}"]
    if not a.without_sleep_lock:
        try:
            ok = subprocess.run(inhibit + ["true"], capture_output=True, timeout=30).returncode == 0
        except (OSError, subprocess.SubprocessError):
            ok = False
        if not ok:
            print("memory.py: the sleep lock (systemd-inhibit) was refused, so the machine could fall asleep during the night; not started. --without-sleep-lock starts anyway.")
            return 5
    cmd = (inhibit if not a.without_sleep_lock else []) + [sys.executable, os.path.abspath(__file__), "run"] + argv
    log = os.path.join(sdir, "harness.log")
    with open(log, "ab") as out:
        proc = subprocess.Popen(cmd, stdin=subprocess.DEVNULL, stdout=out, stderr=out, start_new_session=True)
    print(f"started (process {proc.pid}); log: {log}; `memory.py status` shows the progress")
    return 0


def cmd_status(a):
    cfg = load_cfg()
    sdir = state.state_dir(a.run_dir or cfg["guards"]["run_dir"])
    st = state.read_status(sdir)
    print(state.status_line(st))
    if a.list and st:
        print("\n".join(f"  {k}: {v}" for k, v in sorted(st.get("points", {}).items())))
    return 0


def cmd_stop(a):
    cfg = load_cfg()
    print(state.stop(state.read_status(state.state_dir(a.run_dir or cfg["guards"]["run_dir"]))))
    return 0


def main(argv=None):
    argv = sys.argv[1:] if argv is None else argv
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name in ("list", "estimate"):
        s = sub.add_parser(name)
        s.add_argument("--stage", type=int)
        s.add_argument("--points")
    for name in ("run", "start", "dry-run"):
        s = sub.add_parser(name)
        add_run_args(s)
        if name == "start":
            s.add_argument("--without-sleep-lock", action="store_true", help="start although the sleep lock was refused")
    s = sub.add_parser("status")
    s.add_argument("--list", action="store_true")
    s.add_argument("--run-dir")
    s = sub.add_parser("stop")
    s.add_argument("--run-dir")
    sub.add_parser("selftest")
    one = sub.add_parser("_one")
    one.add_argument("spec")
    one.add_argument("result")
    a = ap.parse_args(argv)
    if a.cmd == "list":
        return cmd_list(a)
    if a.cmd == "estimate":
        return cmd_estimate(a)
    if a.cmd == "status":
        return cmd_status(a)
    if a.cmd == "stop":
        return cmd_stop(a)
    if a.cmd == "selftest":
        import selftests

        return selftests.run_all()
    if a.cmd == "_one":
        runone.main(a.spec, a.result)
        return 0
    if a.cmd == "start":
        return cmd_start(a, [x for x in argv[1:] if x != "--without-sleep-lock"])
    return cmd_run(a, dry=a.cmd == "dry-run")


if __name__ == "__main__":
    sys.exit(main())
