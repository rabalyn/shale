#!/usr/bin/env python3
"""The four deliberate faults of the memory measurement (#1448, DEV-234), with stand-in programs and small limits.

    faults.py --dir DIR

It starts the stand-in stage as a systemd user service with the command `memory.py start` uses, and in it: a program that grows past a limit of 200 MB (`grow`, never more than 300 MB),
a test server (an idle container of its own, image already here, nothing pulled) that is ended, and the measurement itself, which this command kills once by its process id in the middle
of a run. From outside it checks that the service lies outside the starter's group. It prints one line per fault; exit 0 when all four passed. It touches only what it started."""
import argparse
import json
import os
import signal
import subprocess
import sys
import time

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

import fence  # noqa: E402
import groups  # noqa: E402
import memory  # noqa: E402
import service  # noqa: E402
import stacks  # noqa: E402

LIMIT_MB, MOST_MB, SERVER_MB = 200, 300, 200
IMAGE = "docker.io/library/alpine:3.24.2"


def grow(most_mb=MOST_MB):
    """The stand-in program: takes and touches 10 MB at a time, up to `most_mb` and never more than `MOST_MB` (so it cannot fill a machine without its group)."""
    held = []
    for _ in range(min(most_mb, MOST_MB) // 10):
        held.append(b"x" * (10 << 20))
        time.sleep(0.05)
    print("grow: not ended")
    return 0


def save(folder, name, data):
    service._write(folder, name, data)


def load(folder, name, empty):
    return service._read(folder, name) or empty


def fault_grow(base):
    group = groups.make(base, "run-grow", LIMIT_MB)
    code = subprocess.run(groups.wrap([sys.executable, os.path.abspath(__file__), "--grow"], group, groups.SHALE_SCORE), timeout=120).returncode
    rec = {"outcome": "failed", "reason": "", "params": {}}
    memory.unbind_run({"limit": {"mb": LIMIT_MB}, "group": group, "servers": []}, rec)
    memory.judge(rec)
    return {"ok": code != 0 and rec["outcome"] == "more-than", "exit": code, "outcome": rec["outcome"], "reason": rec["reason"], "limit": rec["limit"]}


def fault_server():
    token = "fault-" + os.urandom(4).hex()
    name, project = "shale-memory-" + token, "shale-memory-" + token
    run = stacks.default_runner
    rc, _, err = run([memory.PODMAN, "run", "-d", "--rm", "--pull=never", "--network=none", "--name", name, "--label", f"{fence.LABEL}={token}",
                      "--label", f"com.docker.compose.project={project}", IMAGE, "sleep", "600"], timeout=120)
    if rc != 0:
        return {"ok": False, "reason": "the stand-in server did not start: " + err.strip()[-200:]}
    try:
        groups.SERVER_FLOOR_MB = SERVER_MB  # the stand-in server is idle; its limit is as small as the others here
        servers = [{**s, "kind": "stand-in"} for s in groups.limit_servers(run, memory.PODMAN, project, SERVER_MB // 2)]
        run([memory.PODMAN, "kill", name], timeout=60)
        time.sleep(2)
        rec = {"outcome": "ok", "reason": "", "params": {}}
        memory.unbind_run({"limit": {"mb": LIMIT_MB}, "group": None, "servers": servers}, rec)
        memory.judge(rec)
        limited = bool(servers) and servers[0]["limited"] and servers[0]["limit_mb"] == SERVER_MB
        return {"ok": limited and rec["outcome"] == "void", "limited": limited, "outcome": rec["outcome"], "reason": rec["reason"]}
    finally:
        run([memory.PODMAN, "rm", "-f", "--ignore", name], timeout=60)


def stand_in_stage(folder, unit):
    """What the service runs: the runs `grow`, `server`, `crash` and `last`, each once; what is done is on disk, so a start after a crash goes on with what is missing."""
    base = memory.enter_groups([])
    crashes = service.CrashLog(folder, unit)
    done = load(folder, "done.json", {})
    for point in ("grow", "server", "crash", "last"):
        if point in done:
            continue
        crashes.at(point)
        if point == "grow":
            done[point] = fault_grow(base)
        elif point == "server":
            done[point] = fault_server()
        elif point == "crash" and not os.path.exists(os.path.join(folder, "waiting")):
            open(os.path.join(folder, "waiting"), "w").close()
            time.sleep(600)  # this command kills the service's main process here
            done[point] = {"ok": False, "reason": "nothing ended the stage"}
        else:
            done[point] = {"ok": True, "counts": dict(crashes.counts)}
        save(folder, "done.json", done)
        crashes.passed()
    crashes.ended()
    return 0


def show(unit, prop):
    return subprocess.run(["systemctl", "--user", "show", f"--property={prop}", "--value", unit], capture_output=True, text=True, timeout=30).stdout.strip()


def wait_for(cond, seconds):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if cond():
            return True
        time.sleep(1)
    return False


def drive(folder):
    folder = os.path.abspath(folder)
    os.makedirs(folder, exist_ok=True)
    for name in ("done.json", "waiting", service.CRASH, "harness.log"):
        if os.path.exists(os.path.join(folder, name)):
            os.unlink(os.path.join(folder, name))
    unit = service.unit_name()
    run = [sys.executable, os.path.abspath(__file__), "--stage", folder, "--unit", unit]
    service.record(folder, unit)
    r = subprocess.run(service.command(unit, run, os.path.join(folder, "harness.log"), os.getcwd(), folder, os.environ), capture_output=True, text=True, timeout=60)
    if r.returncode != 0:
        print("not started: " + r.stderr.strip())
        return 1
    results = {}
    try:
        if not wait_for(lambda: os.path.exists(os.path.join(folder, "waiting")), 300):
            raise RuntimeError("the stand-in stage did not reach the crash point; see harness.log")
        main = int(show(unit, "MainPID"))
        own, theirs = groups.own_cgroup(), groups.cgroup_of(main)
        results["outside"] = {"ok": bool(own and theirs) and unit in theirs and not theirs.startswith(own + os.sep) and theirs != own, "starter": own, "stage": theirs}
        os.kill(main, signal.SIGKILL)
        finished = wait_for(lambda: "last" in load(folder, "done.json", {}), 200)
        wait_for(lambda: service.unit_state(unit) in ("inactive", "failed"), 30)
        done = load(folder, "done.json", {})
        for point in ("grow", "server", "crash"):
            results[point] = done.get(point, {"ok": False, "reason": "not run"})
        results["crash"]["ok"] = finished and results["crash"]["ok"] and results["crash"].get("counts", {}).get("crash") == 1
    finally:
        service.stop(folder)  # only the unit recorded above; nothing when it has ended
    save(folder, "report.json", results)
    for name in ("grow", "server", "crash", "outside"):
        res = results.get(name, {"ok": False, "reason": "not run"})
        print(f"{'pass' if res['ok'] else 'FAIL'} {name}: {json.dumps({k: v for k, v in res.items() if k != 'ok'}, sort_keys=True)}")
    return 0 if len(results) == 4 and all(v["ok"] for v in results.values()) else 1


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--dir", help="a folder on disk for the state and the log of the stand-in stage")
    ap.add_argument("--grow", action="store_true", help=argparse.SUPPRESS)
    ap.add_argument("--stage", help=argparse.SUPPRESS)
    ap.add_argument("--unit", help=argparse.SUPPRESS)
    a = ap.parse_args(argv)
    if a.grow:
        return grow()
    if a.stage:
        return stand_in_stage(a.stage, a.unit)
    if not a.dir:
        ap.error("--dir is needed")
    return drive(a.dir)


if __name__ == "__main__":
    sys.exit(main())
