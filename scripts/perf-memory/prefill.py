#!/usr/bin/env python3
"""Kept copies of the test stacks of the account points (#1448, DEV-228): seeded ahead of a stage, so that the stage only measures.

    prefill.py make|status|verify|stop|remove [--root DIR] [--only NAME] [--size SIZE] [--jobs 2] [--now DATE]

One copy per kind and size that a point of points.toml stands on (`needed`), each with its own compose project (`shale-<stack>-mem-kept-<size>`), port, folder
and volumes below the root (`$SHALE_MEMORY_PREFILLED`): `<root>/<name>/{record.json, live/, pristine/}`. Once seeded the containers are stopped (never removed) and
the folder and the volumes are copied to `pristine/` as reflinks (btrfs: no time, no space). A stage (`stacks.Stacks` with a `Kept`) restores that state,
starts the copy, counts what is there, measures, stops and restores it: what Shale wrote to a server never reaches the next run. Nothing but `remove NAME` takes a
kept copy away. `make` fills at most `--jobs` copies of different kinds at once at low priority, and stands still while less than 6 GB of memory is available."""
import argparse
import datetime
import fcntl
import hashlib
import json
import os
import re
import signal
import subprocess
import sys
import time

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

import guards  # noqa: E402
import needs  # noqa: E402
import runenv  # noqa: E402
import stacks  # noqa: E402

ROOT = os.path.dirname(os.path.dirname(HERE))
MARKER = ".shale-memory-kept"
ENV_VAR = "SHALE_MEMORY_PREFILLED"
PORT_SHIFT = 5  # beside the port of a copy that a stage makes itself (+10 per size)
MAX_DAYS_APART = 4  # the reference date of a copy and of the stage: the calendar window has a margin of 10 days, the post index of 65
MEM_FREE_MB = 6000  # below it no filling starts and those that run stand still
MEM_RESUME_MB = 6500
TRIES = 3
SERVER_MEM = "4G"
FILL_LIMIT_S = 12 * 3600
FIRST = [("matrix", "very-large"), ("matrix", "large"), ("mastodon", "very-large"), ("mastodon", "large"), ("zammad", "very-large"), ("zammad", "large")]
# the kinds whose counting logs in (a new device or token): the copy is restored and started again after it
COUNT_WRITES = ("matrix", "mastodon")


def is_kept(project):
    return re.fullmatch(r"shale-[a-z]+-mem-kept-[a-z0-9-]+", project or "") is not None


def name_of(kind, size, extra=()):
    tail = "-" + hashlib.sha256(" ".join(extra).encode()).hexdigest()[:8] if extra else ""
    return f"{kind}-{size}{tail}"


def filled(rec, kind, size):
    """Whether a copy needs no filling: complete, and made by the seeding as it is today."""
    return bool(rec and rec.get("complete") and rec.get("version") == version_of(kind, size))


def filling_env(kind):
    """What a server is started with only while it is filled: Synapse commits without waiting for the disk (it is what its filling waits for)."""
    return {"SHALE_MATRIX_ENV_PYTHONPATH": "/seed/fastsqlite"} if kind == "matrix" else {}


def needed(config=None):
    """{name: (kind, size, extra, minutes)} of the copies the points of points.toml stand on, the costly ones that were asked for first."""
    if config is None:
        import tomllib

        with open(os.path.join(HERE, "points.toml"), "rb") as f:
            config = tomllib.load(f)
    found = {}
    for p in config["point"]:
        minutes = needs.seed_keys(p)
        for kind, size, extra in needs.copy_keys(p):
            old = found.get(name_of(kind, size, extra), (0, 0, 0, 0))[3]
            found[name_of(kind, size, extra)] = (kind, size, tuple(extra), max(old, minutes.get((kind, size), 0)))
    rank = lambda v: (FIRST.index(v[:2]) if v[:2] in FIRST and not v[2] else len(FIRST), -v[3], v[0])
    return dict(sorted(found.items(), key=lambda kv: rank(kv[1])))


def version_of(kind, size):
    """What the data of a copy is made from: the scripts of the seeding of this kind and the numbers of this size."""
    h = hashlib.sha256()
    for n in ("common.py", "textgen.py", f"k_{kind}.py"):
        with open(os.path.join(HERE, "seed", n), "rb") as f:
            h.update(f.read())
    import tomllib

    with open(os.path.join(HERE, "seed", "sizes.toml"), "rb") as f:
        h.update(json.dumps(tomllib.load(f)[kind][size], sort_keys=True).encode())
    return h.hexdigest()[:16]


def days_apart(a, b):
    d = lambda s: datetime.date.fromisoformat(s[:10])
    return abs((d(a) - d(b)).days)


class Kept:
    """The kept copies below `root`; `pool` is a `stacks.Stacks` (its runner, podman and scripts)."""

    def __init__(self, root):
        self.root = os.path.abspath(root)
        self.locks = {}

    def folder(self, name, *more):
        return os.path.join(self.root, name, *more)

    def record(self, name):
        try:
            with open(self.folder(name, "record.json")) as f:
                return json.load(f)
        except (OSError, ValueError):
            return None

    def write(self, name, rec):
        os.makedirs(self.folder(name), exist_ok=True)
        tmp = self.folder(name, "record.json.tmp")
        with open(tmp, "w") as f:
            json.dump(rec, f, indent=1, sort_keys=True)
        os.replace(tmp, self.folder(name, "record.json"))

    def lock(self, name):
        """One user of a copy at a time (a filling, a stage, a verification); the lock ends with the process."""
        if name in self.locks:
            return True
        os.makedirs(self.folder(name), exist_ok=True)
        f = open(self.folder(name, "lock"), "a")
        try:
            fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError:
            f.close()
            return False
        self.locks[name] = f
        return True

    def unlock(self, name):
        f = self.locks.pop(name, None)
        if f:
            f.close()

    def why_not(self, name, kind, size, extra, now):
        """Why the kept copy cannot stand for this point; None when it can."""
        rec = self.record(name)
        if rec is None:
            return "no kept copy"
        if not rec.get("complete"):
            return "the kept copy is not filled completely"
        if (rec["kind"], rec["size"], rec["extra"]) != (kind, size, list(extra)):
            return "the kept copy is of something else"
        if rec["version"] != version_of(kind, size):
            return "the seeding has changed since the kept copy was filled"
        if days_apart(rec["now"], now) > MAX_DAYS_APART:
            return f"the kept copy is dated {rec['now']}, more than {MAX_DAYS_APART} days from this stage's {now}"
        return None

    # ---- the shape of a copy
    def copy_of(self, pool, kind, size, extra):
        name = name_of(kind, size, extra)
        outer = self.folder(name, "live")
        stack = stacks.KINDS[kind]["stack"]
        folder = stacks.data_dir(kind, outer)
        copy = {"kind": kind, "size": size, "dir": folder, "outer": outer, "root": pool.root, "key": (kind, size, tuple(extra)), "kept": name,
                "project": f"shale-{stack}-mem-kept-{name[len(kind) + 1:]}" if stack else None,
                "port": stacks.port_of(kind, size) + PORT_SHIFT if stack else None, "env": {}}
        if stack:
            copy["env"] = pool.env_of(kind, size, folder, copy["project"], copy["port"])
        return copy

    # ---- containers and volumes
    def containers(self, pool, project):
        rc, out, err = pool.run([pool.podman, "ps", "-a", "--filter", f"label=com.docker.compose.project={project}", "--format", "{{.Names}}"])
        if rc != 0:
            raise stacks.StackFailed("podman ps failed: " + err.strip()[-200:])
        return [n for n in out.split() if project in n]

    def stop(self, pool, copy):
        """Stops (never removes) the containers of the copy, and takes them off the fence's network."""
        if not copy["project"]:
            return
        names = self.containers(pool, copy["project"])
        if not names:
            return
        rc, _, err = pool.run([pool.podman, "stop", "-t", "30", "--ignore", *names], timeout=600)
        if rc != 0:
            raise stacks.StackFailed("stopping the kept copy failed: " + err.strip()[-200:])
        for n in names:
            pool.run([pool.podman, "network", "disconnect", "shale-ui-net", n])

    def volumes(self, pool, project):
        """The named volumes of a copy, by their name `<project>-...` or `<project>_...`: compose labels them, but the XWiki stack makes its own with no label, and a volume that is not
        in this list is neither kept nor put back."""
        rc, out, err = pool.run([pool.podman, "volume", "ls", "--format", "{{.Name}}"])
        if rc != 0:
            raise stacks.StackFailed("podman volume ls failed: " + err.strip()[-200:])
        return sorted(n for n in out.split() if n.startswith((project + "-", project + "_")))

    def mountpoint(self, pool, volume):
        rc, out, err = pool.run([pool.podman, "volume", "inspect", "--format", "{{.Mountpoint}}", volume])
        path = out.strip()
        if rc != 0 or not path.endswith("/_data") or f"/{volume}/" not in path:
            raise stacks.StackFailed(f"no mountpoint for the volume {volume}: {err.strip()[-200:]}")
        return path

    def mirror(self, pool, src, dst):
        """Makes `dst` hold exactly what `src` holds, owners and times kept, as reflinks."""
        script = 'set -e; mkdir -p "$2"; find "$2" -mindepth 1 -delete; cp -a --reflink=always "$1"/. "$2"/'
        rc, _, err = pool.run([pool.podman, "unshare", "sh", "-c", script, "sh", src, dst], timeout=3600)
        if rc != 0:
            raise stacks.StackFailed(f"copying the state of a kept copy failed: {err.strip()[-200:]}")

    def snapshot(self, pool, copy):
        """The filled, stopped state: the folder and every volume of the copy, to `pristine/`. Returns the volume names."""
        name = copy["kept"]
        self.mirror(pool, copy["outer"], self.folder(name, "pristine", "folder"))
        vols = self.volumes(pool, copy["project"]) if copy["project"] else []
        for v in vols:
            self.mirror(pool, self.mountpoint(pool, v), self.folder(name, "pristine", "volumes", v))
        return vols

    def restore(self, pool, copy):
        name, rec = copy["kept"], self.record(copy["kept"])
        if copy["outer"] != self.folder(name, "live") or not os.path.isfile(self.folder(name, "pristine", "folder", MARKER)):
            raise stacks.StackFailed("the kept copy has no untouched state to restore")
        self.mirror(pool, self.folder(name, "pristine", "folder"), copy["outer"])
        for v in rec["volumes"]:
            if v not in self.volumes(pool, copy["project"]):
                pool.run([pool.podman, "volume", "create", "--label", f"com.docker.compose.project={copy['project']}", "--label", f"io.podman.compose.project={copy['project']}", v])
            self.mirror(pool, self.folder(name, "pristine", "volumes", v), self.mountpoint(pool, v))
        rec["dirty"] = None
        self.write(name, rec)

    def mark_dirty(self, name):
        rec = self.record(name)
        rec["dirty"] = {"pid": os.getpid(), "start": runenv.start_ticks(os.getpid())}
        self.write(name, rec)

    def start(self, pool, copy):
        if copy["project"]:
            rc, out, err = pool.run(pool.script(copy, "up"), pool.script_env(copy), timeout=3600)
            if rc != 0:
                raise stacks.StackFailed(f"`up` of the kept copy failed (exit {rc}): {(err.strip().splitlines() or ['no message'])[-1][:200]}")

    def counts(self, pool, copy, rec):
        """What the server (or the folder) holds now, by the seeding in counting mode; raises when it is not what the record says."""
        result = pool.seed(copy, rec["now"], list(rec["extra"]) + ["--count-only"], 1800)
        if result.get("counts") != rec["result"].get("counts"):
            raise stacks.StackFailed(f"the kept copy holds {result.get('counts')}, filled with {rec['result'].get('counts')}")

    def take(self, pool, kind, size, extra, now):
        """(copy, None): the kept copy, restored, started and counted. (None, reason) when it cannot be used; it is stopped then."""
        name = name_of(kind, size, extra)
        why = self.why_not(name, kind, size, extra, now)
        if why:
            return None, why
        if not self.lock(name):
            return None, "the kept copy is in use by another process"
        copy, rec = self.copy_of(pool, kind, size, extra), self.record(name)
        try:
            if copy["project"] and not stacks.port_free(copy["port"]):
                self.stop(pool, copy)
            if rec.get("dirty"):
                self.stop(pool, copy)
                self.restore(pool, copy)
            self.mark_dirty(name)
            self.start(pool, copy)
            self.counts(pool, copy, rec)
            if kind in COUNT_WRITES:
                self.stop(pool, copy)
                self.restore(pool, copy)
                self.mark_dirty(name)
                self.start(pool, copy)
        except (stacks.StackFailed, OSError, subprocess.SubprocessError) as e:
            try:
                self.put_back(pool, copy)
            except (stacks.StackFailed, OSError) as e2:
                pool.say(f"kept copy {name}: not put back ({e2}); it is restored before its next use")
                self.unlock(name)
            return None, f"the kept copy did not start: {e}"
        copy["seed"] = rec["result"]
        return copy, None

    def put_back(self, pool, copy):
        """Stops the copy and restores its untouched state; nothing is removed."""
        try:
            self.stop(pool, copy)
            self.restore(pool, copy)
        finally:
            self.unlock(copy["kept"])

    def recover(self, pool):
        """After a crash: kept copies that a process left started are stopped and restored."""
        try:
            names = sorted(os.listdir(self.root))
        except OSError:
            return []
        done = []
        for name in names:
            rec = self.record(name)
            d = rec and rec.get("complete") and rec.get("dirty")
            if not d or runenv.start_ticks(d.get("pid")) == d.get("start") or not self.lock(name):
                continue
            try:
                self.put_back(pool, self.copy_of(pool, rec["kind"], rec["size"], tuple(rec["extra"])))
                done.append(name)
            except (stacks.StackFailed, OSError) as e:
                pool.say(f"kept copy {name}: not restored ({e})")
        return done

    def wipe(self, pool, copy):
        """Takes away the containers, volumes and folders of a copy: for `remove`, and for one whose first start never finished (the stacks refuse to go on with that)."""
        if copy["project"]:
            for n in self.containers(pool, copy["project"]):
                pool.run([pool.podman, "rm", "-f", "--depend", "-t", "10", n], timeout=600)
            for v in self.volumes(pool, copy["project"]):
                pool.run([pool.podman, "volume", "rm", "-f", v], timeout=600)
            left = self.containers(pool, copy["project"]) + self.volumes(pool, copy["project"])
            if left:
                raise stacks.StackFailed("could not be taken away: " + ", ".join(left))
        rc, _, err = pool.run([pool.podman, "unshare", "rm", "-rf", "--", copy["outer"], self.folder(copy["kept"], "pristine")], timeout=3600)
        if rc != 0:
            raise stacks.StackFailed("the folders could not be taken away: " + err.strip()[-200:])

    def remove(self, pool, name):
        """The only way a filled copy goes: by name."""
        rec = self.record(name)
        if rec is None or not self.lock(name):
            raise stacks.StackFailed(f"no kept copy {name}, or it is in use")
        self.wipe(pool, self.copy_of(pool, rec["kind"], rec["size"], tuple(rec["extra"])))
        pool.run([pool.podman, "unshare", "rm", "-rf", "--", self.folder(name)], timeout=3600)
        self.unlock(name)


# ---------------------------------------------------------------- filling


def low_priority(pool, kept, copy):
    """CPU, disk and memory limits of the running containers as runtime properties of their cgroups: they end with the container, so a measurement never sees them."""
    for n in kept.containers(pool, copy["project"]) if copy["project"] else []:
        rc, out, _ = pool.run([pool.podman, "inspect", "--format", "{{.Id}}", n])
        if rc == 0:
            pool.run(["systemctl", "--user", "set-property", "--runtime", f"libpod-{out.strip()}.scope", "CPUWeight=20", "IOWeight=20", f"MemoryHigh={SERVER_MEM}"])


def fill_one(a, pool, kept, name):
    """Fills one copy (or goes on with it, DEV-193), stops it, keeps its untouched state. The process that `make` stops and continues."""
    kind, size, extra, _ = needed_or(a)[name]
    if not kept.lock(name):
        raise stacks.StackFailed("in use")
    rec = kept.record(name)
    if filled(rec, kind, size):
        return 0
    if rec is None or rec.get("version") != version_of(kind, size):
        if rec is not None:
            raise stacks.StackFailed(f"a copy made by an older seeding is there: `prefill.py remove --only {name}` first")
        rec = {"kind": kind, "size": size, "extra": list(extra), "now": a.now, "version": version_of(kind, size), "complete": False, "seconds": 0, "steps": [], "volumes": [], "dirty": None}
        kept.write(name, rec)
    copy = kept.copy_of(pool, kind, size, extra)
    if not rec["steps"]:  # nothing is finished: what an attempt before this one left is not gone on with
        kept.wipe(pool, copy)
    os.makedirs(copy["outer"], exist_ok=True)
    open(os.path.join(copy["outer"], MARKER), "a").close()
    upstream = os.path.join(copy["outer"], ".work", "upstream")
    if stacks.KINDS[kind].get("upstream") and not os.path.isdir(upstream):
        import shutil

        shutil.copytree(pool.upstream, upstream, symlinks=True)
    copy["env"].update(filling_env(kind))
    t0, before = time.monotonic(), rec["seconds"]

    def done(step):
        rec["seconds"] = round(before + time.monotonic() - t0, 1)
        if step not in rec["steps"]:
            rec["steps"].append(step)
        kept.write(name, rec)

    result = None
    for step in stacks.KINDS[kind]["order"].split("-"):
        if step == "e2ee" and "e2ee" in rec["steps"]:
            continue
        got = pool.up_steps(copy, rec["now"], list(extra), FILL_LIMIT_S, only=step)
        result = got or result
        if step == "up":
            low_priority(pool, kept, copy)
        done(step)
    kept.stop(pool, copy)
    rec["volumes"] = kept.snapshot(pool, copy)
    rec["result"], rec["complete"] = result, True
    done("snapshot")
    return 0


def needed_or(a):
    if not a.size:
        return needed()
    out = {}
    for kind, _, extra, _ in needed().values():
        out[name_of(kind, a.size, extra)] = (kind, a.size, extra, 0)
    return out


def paused_now(paused, available_mb):
    """Whether the fillings stand still with this much memory available: below `MEM_FREE_MB`, and then until `MEM_RESUME_MB` is there."""
    return available_mb < (MEM_RESUME_MB if paused else MEM_FREE_MB)


def today(now=None):
    """The reference date of a filling: the UTC day, and the day before in its first 11 minutes (the mastodon seeding refuses a day that is not 10 minutes past)."""
    now = now or datetime.datetime.now(datetime.timezone.utc)
    return (now - datetime.timedelta(minutes=11)).date().isoformat()


class Job:
    """One `fill-one` process and what stands with it."""

    def __init__(self, a, pool, kept, name, value):
        self.name, self.kind, self.pool, self.kept, self.paused = name, value[0], pool, kept, False
        self.copy = kept.copy_of(pool, value[0], value[1], value[2])
        os.makedirs(kept.folder(name), exist_ok=True)
        self.log = open(kept.folder(name, "fill.log"), "a")
        cmd = ["nice", "-n", "15", "ionice", "-c", "3", sys.executable, "-u", os.path.abspath(__file__), "fill-one", "--root", kept.root, "--only", name, "--now", a.now]
        for flag, val in (("--size", a.size), ("--zammad-upstream", a.zammad_upstream)):
            cmd += [flag, val] if val else []
        for t in a.tool:
            cmd += ["--tool", t]
        self.proc = subprocess.Popen(cmd, stdout=self.log, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, start_new_session=True)

    def signal(self, sig):
        try:
            os.killpg(self.proc.pid, sig)
        except ProcessLookupError:
            pass

    def pause(self, on):
        if on == self.paused:
            return
        self.paused = on
        if on:
            self.signal(signal.SIGSTOP)
        if self.copy["project"]:
            for n in self.kept.containers(self.pool, self.copy["project"]):
                self.pool.run([self.pool.podman, "pause" if on else "unpause", n])
        if not on:
            self.signal(signal.SIGCONT)

    def end(self):
        """Ends the filling and stops its containers; what is there stays and the next `make` goes on."""
        self.pause(False)
        self.signal(signal.SIGINT)
        try:
            self.proc.wait(timeout=20)
        except subprocess.TimeoutExpired:
            self.signal(signal.SIGKILL)
            self.proc.wait(timeout=10)
        self.signal(signal.SIGKILL)
        self.kept.stop(self.pool, self.copy)


def make(a, pool, kept):
    want = needed_or(a)
    todo = [n for n in want if (not a.only or n in a.only) and not filled(kept.record(n), want[n][0], want[n][1])]
    os.makedirs(kept.root, exist_ok=True)
    stop_file = os.path.join(kept.root, "stop")
    if os.path.exists(stop_file):
        os.unlink(stop_file)
    lock = open(os.path.join(kept.root, "make.lock"), "a")
    fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    jobs, tries, ending = [], {}, []
    signal.signal(signal.SIGTERM, lambda *_: ending.append(1))
    say = lambda text: print(time.strftime("%d %H:%M:%S"), "prefill:", text, flush=True)
    say(f"{len(todo)} copies to fill: {', '.join(todo)}")
    paused = False
    try:
        while (todo or jobs) and not ending and not os.path.exists(stop_file):
            held = paused_now(paused, guards.mem_available_mb())
            if held != paused:
                paused = held
                say(f"{guards.mem_available_mb()} MB available: standing still" if held else "memory is there again: going on")
            for j in list(jobs):
                if j.proc.poll() is None:
                    j.pause(held)
                    continue
                jobs.remove(j)
                rec = kept.record(j.name) or {}
                if j.proc.returncode == 0 and rec.get("complete"):
                    say(f"{j.name} filled in {rec['seconds']:.0f} s: {rec['result'].get('counts')}")
                    continue
                kept.stop(pool, j.copy)
                tries[j.name] = tries.get(j.name, 0) + 1
                say(f"{j.name} failed (exit {j.proc.returncode}, try {tries[j.name]}); see {kept.folder(j.name, 'fill.log')}")
                if tries[j.name] < TRIES:
                    todo.append(j.name)
            if not held and len(jobs) < a.jobs:
                busy = {j.kind for j in jobs}
                nxt = next((n for n in todo if want[n][0] not in busy), None)
                if nxt:
                    todo.remove(nxt)
                    say(f"filling {nxt}")
                    jobs.append(Job(a, pool, kept, nxt, want[nxt]))
                    time.sleep(20)  # its servers take their memory before the next is looked at
            time.sleep(5)
    finally:
        for j in jobs:
            say(f"stopping {j.name}")
            j.end()
        say("ended" + (" on request" if todo or jobs else ": everything is filled"))
    return 0


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("verb", choices=["make", "fill-one", "status", "verify", "stop", "remove"])
    ap.add_argument("--root", default=os.environ.get(ENV_VAR))
    ap.add_argument("--only", action="append", help="the name of one copy (repeatable)")
    ap.add_argument("--size", help="every kind at this size instead of the sizes of the points (a try)")
    ap.add_argument("--jobs", type=int, default=2, choices=[1, 2])
    ap.add_argument("--now", default=today())
    ap.add_argument("--tool", action="append", default=[])
    ap.add_argument("--zammad-upstream")
    a = ap.parse_args(argv)
    if not a.root:
        ap.error(f"--root or ${ENV_VAR} is needed")
    kept = Kept(a.root)
    pool = stacks.Stacks(ROOT, None, upstream=a.zammad_upstream, tools=dict(t.split("=", 1) for t in a.tool), say=lambda t: print("prefill:", t, flush=True))
    if a.verb == "make":
        return make(a, pool, kept)
    if a.verb == "fill-one":
        return fill_one(a, pool, kept, a.only[0])
    if a.verb == "stop":
        open(os.path.join(kept.root, "stop"), "w").close()
        return 0
    if a.verb == "remove":
        if not a.only:
            ap.error("remove needs --only NAME")
        for n in a.only:
            kept.remove(pool, n)
        return 0
    want, bad = needed_or(a), 0
    for name, (kind, size, extra, _) in want.items():
        if a.only and name not in a.only:
            continue
        rec = kept.record(name)
        if a.verb == "status":
            state = "missing" if not rec else f"complete {rec['seconds']:.0f} s {rec['result'].get('counts')}" if rec.get("complete") else f"started, {rec['seconds']:.0f} s, done: {rec['steps']}"
            print(f"{name}: {state}")
            continue
        if not rec or not rec.get("complete"):
            print(f"{name}: not filled")
            continue
        t0 = time.monotonic()
        copy, why = kept.take(pool, kind, size, extra, a.now)
        t1 = time.monotonic()
        if copy:
            kept.put_back(pool, copy)
            print(f"{name}: ok, restored, started and counted in {t1 - t0:.0f} s, stopped and restored in {time.monotonic() - t1:.0f} s")
        else:
            bad = 1
            print(f"{name}: {why}")
    return bad


if __name__ == "__main__":
    signal.signal(signal.SIGINT, signal.default_int_handler)
    sys.exit(main())
