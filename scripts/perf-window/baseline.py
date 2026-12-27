#!/usr/bin/env python3
"""The speed and CPU baseline (#1668, DEV-237): the table of runs of measure.py over vaults of 100, 1,000 and 10,000 notes, drawn in software, once on
all cores (`all`) and once with Shale on 4 slow cores (`weak`). Resumable: one record per run in `<out>/results.jsonl`.

    baseline.py run    [--table links [--cases out-10 ...]] --out DIR --binary FILE [--addons DIR] [--deadline "YYYY-MM-DD HH:MM"] [--check-only] [--retry-failed] [--no-frame-log]
    baseline.py status [--table links] --out DIR
    baseline.py report [--table links] --out DIR

`--table links` is the table of notes with many links and many backlinks (#1673, DEV-238): see links_table.py.
"""
import argparse
import datetime
import glob
import hashlib
import json
import os
import shutil
import signal
import statistics
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, HERE)
sys.path.insert(1, os.path.join(os.path.dirname(HERE), "perf-memory"))
import checks  # noqa: E402
import gitlocal  # noqa: E402
import guards  # noqa: E402
import links_table  # noqa: E402
import measure  # noqa: E402
import memsample  # noqa: E402

LOCK_SCRIPT = os.path.join(ROOT, "scripts", "test-lock.sh")
SIZES = (100, 1000, 10000)
PASSES = ("all", "weak")
REPEATS = 3
SEED = 1448
LIMIT_S = 360
OUT_MAX = 60  # the sockets of the run folders below `--out` have a path limit
# scenario: (the estimate of one run in seconds, the options of measure.py)
SCENARIOS = {
    "start": (105, []),
    "idle-focused": (120, ["--seconds", "60"]),
    "type-short": (80, []),
    "type-big": (85, []),
    "type-ticket": (85, []),
    "type-sync": (170, []),
    "nav-notes": (120, []),
    "nav-scroll": (75, []),
    "nav-views": (110, []),
    "search": (70, []),
    "graph-whole": (115, ["--opt", "watch=60"]),
    "graph-local": (115, ["--opt", "watch=60"]),
}


def runs(sizes=SIZES, scenarios=tuple(SCENARIOS), repeats=REPEATS, passes=PASSES):
    """The runs in their order: pass `all` for every size first; within a size repeat by repeat, so that a cut run has at least one of each."""
    return [{"pass": p, "size": n, "scenario": s, "rep": r, "key": f"{p}/{n}/{s}/{r}"} for p in passes for n in sizes for r in range(1, repeats + 1) for s in scenarios]


def estimate_s(run):
    base = SCENARIOS[run["scenario"]][0]
    return base * (1.2 if run["size"] >= 10000 else 1.0) * (1.2 if run["pass"] == "weak" else 1.0)


def read_results(path):
    """{key: the latest record}; a line cut off by a killed run is left out."""
    out = {}
    if os.path.exists(path):
        with open(path, encoding="utf-8") as f:
            for line in f:
                try:
                    rec = json.loads(line)
                    out[rec["key"]] = rec
                except (ValueError, KeyError):
                    continue
    return out


def pending(all_runs, done, retry_failed):
    return [r for r in all_runs if r["key"] not in done or (retry_failed and done[r["key"]]["status"] != "ok")]


def fits(now, deadline, limit_s):
    """Whether a run that may take `limit_s` ends by the deadline."""
    return deadline is None or now + datetime.timedelta(seconds=limit_s) <= deadline


def sha256_of(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def make_vault(out, size):
    """The vault of a size, made once and kept; the marker says it was made completely."""
    folder = os.path.join(out, "vaults", f"v{size}")
    if not os.path.exists(folder + ".done"):
        shutil.rmtree(folder, ignore_errors=True)
        os.makedirs(folder)
        home = os.path.join(out, "vaults")
        subprocess.run([sys.executable, os.path.join(HERE, "make-vault.py"), folder, "--notes", str(size), "--links", str(size * 4 // 3), "--seed", str(SEED), "--repo"], check=True, stdout=subprocess.DEVNULL, env={**gitlocal.GIT_ENV, "HOME": home})
        with open(folder + ".done", "w") as f:
            f.write("\n")
    return folder


def make_links_vault(out):
    """The one vault of the links table, made once and kept."""
    folder = os.path.join(out, "vaults", "links")
    if not os.path.exists(folder + ".done"):
        shutil.rmtree(folder, ignore_errors=True)
        os.makedirs(folder)
        subprocess.run([sys.executable, os.path.join(HERE, "links_vault.py"), folder], check=True, stdout=subprocess.DEVNULL)
        with open(folder + ".done", "w") as f:
            f.write("\n")
    return folder


def busy_reasons(out, max_load):
    why = guards.classify(guards.gather(out, LOCK_SCRIPT), 5, 3000)
    reasons = why["busy"] + why["disk"] + why["memory"]
    load = os.getloadavg()[0]
    if load > max_load:
        reasons.append(f"the load is {load:.1f} (the limit is {max_load})")
    return reasons


def tree(pid, fs):
    out, todo = [], [pid]
    while todo:
        p = todo.pop()
        out.append(p)
        todo += fs.children(p)
    return out


def stop_run(proc, fs):
    """End a run that is over its time: SIGTERM (measure.py then stops what it started), and after a while SIGKILL to it and to every process that was below it."""
    below = tree(proc.pid, fs)
    proc.send_signal(signal.SIGTERM)
    try:
        proc.wait(30)
    except subprocess.TimeoutExpired:
        pass
    below += tree(proc.pid, fs) if proc.poll() is None else []
    for pid in set(below):
        try:
            os.kill(pid, signal.SIGKILL)
        except OSError:
            pass
    proc.wait(30)


def command(a, run, vault, json_dir, weak, others):
    """The command of one run. In the weak pass Shale is pinned to the weak cores (measure.py's --cores) and the harness, Xvfb and xrig to the others."""
    links = run.get("table") == "links"
    label = f"{run['pass']}-{run['case'] if links else run['size']}-r{run['rep']}"
    cmd = [sys.executable, os.path.join(HERE, "measure.py"), "run", "--binary", a.binary, "--vault", vault, "--out-dir", json_dir, "--label", label,
           "--scenario", run["scenario"], "--run-root", os.path.join(a.out, "r"), "--size", measure.WINDOW] + (links_table.options(run) if links else SCENARIOS[run["scenario"]][1])
    if a.addons:
        cmd += ["--addons", a.addons]
    if a.frame_log:
        cmd.append("--frame-log")
    if run["pass"] == "weak":
        cmd = ["taskset", "-c", others] + cmd + ["--cores", weak]
    return cmd


def record_of(run, json_dir, code, hung, wall_s, extra):
    """The record of a finished run from measure.py's JSON: ok only when it exited 0, wrote its file without an error and has a summary."""
    files = sorted(glob.glob(os.path.join(json_dir, "*.json")), key=os.path.getmtime)
    d = {}
    if files:
        with open(files[-1], encoding="utf-8") as f:
            d = json.load(f)
    reason = None
    if hung:
        reason = "stopped after the time limit"
    elif d.get("error"):
        reason = d["error"]
    elif code != 0:
        reason = f"measure.py ended with {code}"
    elif "summary" not in d:
        reason = "no summary in the result"
    phase = next((p for p in d.get("phases", []) if p.get("results_settled_s") is not None), None)
    last_key = [p["last_frame_after_last_key_s"] for p in d.get("phases", []) if p.get("last_frame_after_last_key_s") is not None]
    if run.get("table") == "links":
        extra = {**extra, "actions": d.get("actions"), "scrolled": d.get("scrolled")}
    return {**run, **extra, "status": "failed" if reason else "ok", "reason": reason, "wall_s": round(wall_s, 1), "file": files[-1] if files else None, "summary": d.get("summary"), "memory": d.get("memory"), "start": d.get("start"),
            "frame_log": d.get("frame_log"), "window": d.get("window"), "sync": d.get("sync"), "results_settled_s": phase and phase["results_settled_s"], "last_frame_after_last_key_s": max(last_key, default=None)}


def cmd_run(a):
    os.makedirs(a.out, exist_ok=True)
    out_results = os.path.join(a.out, "results.jsonl")
    links = a.table == "links"
    if (links and (a.sizes or a.scenarios)) or (not links and a.cases):
        sys.exit("baseline.py: --cases belongs to --table links, --sizes and --scenarios to the default table")
    done = read_results(out_results)
    if links:
        cases = tuple(c for c in links_table.CASE_NAMES if not a.cases or c in a.cases)
        all_runs = links_table.runs(cases, a.repeats, tuple(a.passes) if a.passes else links_table.PASSES)
        estimate = links_table.estimate_s
    else:
        all_runs = runs(tuple(a.sizes) if a.sizes else SIZES, tuple(a.scenarios) if a.scenarios else tuple(SCENARIOS), a.repeats, tuple(a.passes) if a.passes else PASSES)
        estimate = estimate_s
    todo = pending(all_runs, done, a.retry_failed)
    if a.limit is None:
        a.limit = links_table.LIMIT_S if links else LIMIT_S
    deadline = datetime.datetime.strptime(a.deadline, "%Y-%m-%d %H:%M") if a.deadline else None
    print(f"{len(todo)} runs to do, about {sum(estimate(r) for r in todo) / 60:.0f} min")
    if a.check_only:
        for r in todo:
            print(f"  {r['key']}  ~{estimate(r):.0f} s")
        return 0
    if not os.path.isfile(a.binary):
        sys.exit(f"baseline.py: --binary {a.binary} is not a file")
    if a.frame_log and not measure.knows_frame_log(a.binary):
        sys.exit(f"baseline.py: {a.binary} does not know --frame-log; run with --no-frame-log")
    if len(os.path.abspath(a.out)) > OUT_MAX:
        sys.exit("baseline.py: the --out path is longer than 60 characters, too long for the sockets of the run folders")
    build = sha256_of(a.binary)
    other = {r.get("binary_sha256") for r in done.values()} - {build}
    if other:
        sys.exit(f"baseline.py: {out_results} holds runs of another binary; take another --out folder for this one")
    a.out, a.binary = os.path.abspath(a.out), os.path.abspath(a.binary)
    weak = others = None
    if any(r["pass"] == "weak" for r in todo):
        weak = checks.pick_weak_cores(4)
        others = ",".join(str(c) for c in checks.online_cpus() if str(c) not in weak.split(","))
    os.makedirs(os.path.join(a.out, "r"), exist_ok=True)
    fs = memsample.ProcFS()
    lock = guards.sleep_lock("Shale speed baseline", "shale-perf-window")

    def on_signal(sig, frm):
        raise KeyboardInterrupt(f"signal {sig}")

    signal.signal(signal.SIGTERM, on_signal)
    try:
        for run in todo:
            if not fits(datetime.datetime.now(), deadline, a.limit):
                print(f"stop: {run['key']} might not end by the deadline {a.deadline}")
                break
            vault = make_links_vault(a.out) if links else make_vault(a.out, run["size"])
            said = None
            while why := busy_reasons(a.out, a.max_load):
                if why != said:
                    print("waiting: " + "; ".join(why), flush=True)
                    said = why
                if not fits(datetime.datetime.now(), deadline, a.limit):
                    break
                time.sleep(15)
            if not fits(datetime.datetime.now(), deadline, a.limit):
                print("stop: the deadline is too near")
                break
            json_dir = os.path.join(a.out, "json", run["key"].replace("/", "-"))
            shutil.rmtree(json_dir, ignore_errors=True)
            os.makedirs(json_dir)
            t0, hung = time.monotonic(), False
            with open(os.path.join(json_dir, "output.log"), "w") as log:
                proc = subprocess.Popen(command(a, run, vault, json_dir, weak, others), stdout=log, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, start_new_session=True, env={**os.environ, "XRIG": os.path.join(a.out, "xrig")})
                try:
                    proc.wait(a.limit)
                except subprocess.TimeoutExpired:
                    hung = True
                    stop_run(proc, fs)
                finally:
                    if proc.poll() is None:
                        stop_run(proc, fs)
            rec = record_of(run, json_dir, proc.returncode, hung, time.monotonic() - t0, {"binary_sha256": build, "cores": weak if run["pass"] == "weak" else None, "when": datetime.datetime.now().isoformat(timespec="seconds")})
            with open(out_results, "a", encoding="utf-8") as f:
                f.write(json.dumps(rec) + "\n")
            print(f"{run['key']}: {rec['status']} in {rec['wall_s']} s" + (f" ({rec['reason']})" if rec["reason"] else ""), flush=True)
    finally:
        lock.stdin.close()
        lock.wait(10)
    return 0


def of_table(done, table):
    """The records of one table: the default one's records carry no `table`."""
    return {k: r for k, r in done.items() if r.get("table", "default") == table}


def cmd_status(a):
    done = of_table(read_results(os.path.join(a.out, "results.jsonl")), a.table)
    everything = links_table.runs() if a.table == "links" else runs()
    ok = [r for r in done.values() if r["status"] == "ok"]
    bad = [r for r in done.values() if r["status"] != "ok"]
    print(f"{len(ok)} ok, {len(bad)} failed, {len([r for r in everything if r['key'] not in done])} of {len(everything)} to do")
    for r in bad:
        print(f"  failed {r['key']}: {r['reason']}")
    return 0


METRICS = (
    ("input to frame p50 ms", ("summary", "input_ms", "p50")),
    ("input to frame p95 ms", ("summary", "input_ms", "p95")),
    ("inputs without a frame", ("summary", "inputs_missed")),
    ("frame interval p95 ms", ("summary", "frame_interval_ms", "p95")),
    ("frame interval max ms", ("summary", "frame_interval_ms", "max")),
    ("intervals over 16.7 ms", ("summary", "frame_interval_ms", "over_16.7")),
    ("intervals over 33 ms", ("summary", "frame_interval_ms", "over_33")),
    ("intervals over 100 ms", ("summary", "frame_interval_ms", "over_100")),
    ("frame cost (app) p50 ms", ("frame_log", "app_ms", "p50")),
    ("frame cost (app) p95 ms", ("frame_log", "app_ms", "p95")),
    ("frame cost (app) max ms", ("frame_log", "app_ms", "max")),
    ("whole frame p50 ms", ("frame_log", "frame_ms", "p50")),
    ("whole frame p95 ms", ("frame_log", "frame_ms", "p95")),
    ("whole frame max ms", ("frame_log", "frame_ms", "max")),
    ("whole frames over 16.7 ms", ("frame_log", "frame_ms", "over_16.7")),
    ("whole frames over 33 ms", ("frame_log", "frame_ms", "over_33")),
    ("whole frames over 100 ms", ("frame_log", "frame_ms", "over_100")),
    ("frames", ("frame_log", "frames")),
    ("CPU main thread ms", ("summary", "cpu", "main_ms")),
    ("CPU Shale's threads ms", ("summary", "cpu", "shale_ms")),
    ("CPU renderer threads ms", ("summary", "cpu", "renderer_ms")),
    ("CPU child programs ms", ("summary", "cpu", "children_ms")),
    ("measured seconds", ("summary", "wall_s")),
    ("first window ms", ("start", "first_window_ms")),
    ("vault shown ms", ("start", "vault_shown_ms")),
    ("quiet after s", ("start", "quiet_s")),
    ("CPU until quiet ms", ("start", "cpu_to_quiet_ms")),
    ("results settled after last key s", ("results_settled_s",)),
    ("last frame after last key s", ("last_frame_after_last_key_s",)),
    ("memory peak MB", ("memory", "peak", "total_kb")),
    ("memory peak Shale MB", ("memory", "peak", "shale_kb")),
    ("memory peak children MB", ("memory", "peak", "children_kb")),
    ("memory end MB", ("memory", "end", "total_kb")),
    ("kernel VmHWM Shale MB", ("memory", "vmhwm_kb", "shale")),
)


def value_of(rec, path):
    v = rec
    for k in path:
        v = v.get(k) if isinstance(v, dict) else None
    if v is not None and path[0] == "memory":
        v = v / 1024
    return v


def spread(values):
    return {"median": round(statistics.median(values), 2), "min": round(min(values), 2), "max": round(max(values), 2), "n": len(values)} if values else None


def report_of(records, size, scenario):
    out = {"vault": size, "scenario": scenario, "binary_sha256": sorted({r.get("binary_sha256") for r in records}), "passes": {}}
    for p in PASSES:
        rs = [r for r in records if r["pass"] == p]
        ok = [r for r in rs if r["status"] == "ok"]
        metrics_ = {name: spread([v for v in (value_of(r, path) for r in ok) if v is not None]) for name, path in METRICS}
        out["passes"][p] = {"runs": len(ok), "failed": len(rs) - len(ok), "metrics": {k: v for k, v in metrics_.items() if v}}
    return out


def markdown(rep):
    def cell(p, name):
        m = rep["passes"][p]["metrics"].get(name)
        return f"{m['median']:g} ({m['min']:g} to {m['max']:g})" if m else "-"

    head = f"## {rep['vault']} notes, {rep['scenario']}\n\nRuns (failed): all {rep['passes']['all']['runs']} ({rep['passes']['all']['failed']}), weak {rep['passes']['weak']['runs']} ({rep['passes']['weak']['failed']}). Median (lowest to highest).\n\n"
    names = [n for n, _ in METRICS if any(n in rep["passes"][p]["metrics"] for p in PASSES)]
    return head + "| measure | all cores | 4 slow cores |\n|---|---|---|\n" + "".join(f"| {n} | {cell('all', n)} | {cell('weak', n)} |\n" for n in names)


def cmd_report(a):
    done = of_table(read_results(os.path.join(a.out, "results.jsonl")), a.table)
    folder = os.path.join(a.out, "report")
    os.makedirs(folder, exist_ok=True)
    if a.table == "links":
        links_table.report(list(done.values()), folder)
        print(f"links.md and links.json in {folder}")
        return 0
    groups = {}
    for r in done.values():
        groups.setdefault((r["size"], r["scenario"]), []).append(r)
    texts = []
    order = list(SCENARIOS)
    for size, scenario in sorted(groups, key=lambda g: (g[0], order.index(g[1]))):
        rep = report_of(groups[(size, scenario)], size, scenario)
        text = markdown(rep)
        texts.append(text)
        with open(os.path.join(folder, f"{size}-{scenario}.json"), "w") as f:
            json.dump(rep, f, indent=1)
        with open(os.path.join(folder, f"{size}-{scenario}.md"), "w") as f:
            f.write(text)
    with open(os.path.join(folder, "report.md"), "w") as f:
        f.write("\n".join(texts))
    print(f"{len(groups)} tables in {folder}")
    return 0


def parser():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    r.add_argument("--binary", required=True)
    r.add_argument("--addons")
    r.add_argument("--deadline", help='"YYYY-MM-DD HH:MM": start no run that might not end by then')
    r.add_argument("--check-only", action="store_true", help="list the runs and the estimate, start nothing")
    r.add_argument("--retry-failed", action="store_true")
    r.add_argument("--no-frame-log", dest="frame_log", action="store_false", help="for a binary without --frame-log: no frame cost")
    r.add_argument("--limit", type=int, help=f"time limit of one run in seconds (default {LIMIT_S}, links table {links_table.LIMIT_S})")
    r.add_argument("--max-load", type=float, default=3.0)
    r.add_argument("--sizes", type=int, nargs="+", choices=SIZES)
    r.add_argument("--scenarios", nargs="+", choices=tuple(SCENARIOS))
    r.add_argument("--passes", nargs="+", choices=PASSES)
    r.add_argument("--repeats", type=int, default=REPEATS)
    r.add_argument("--cases", nargs="+", choices=links_table.CASE_NAMES, help="links table: only these cases")
    for p in (r, sub.add_parser("status"), sub.add_parser("report")):
        p.add_argument("--out", required=True, help="the folder of the measurement, on a disk with room")
        p.add_argument("--table", choices=("default", "links"), default="default", help="which table of runs")
    return ap


def main():
    a = parser().parse_args()
    return {"run": cmd_run, "status": cmd_status, "report": cmd_report}[a.cmd](a)


if __name__ == "__main__":
    sys.exit(main())
