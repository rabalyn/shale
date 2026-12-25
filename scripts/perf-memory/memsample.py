#!/usr/bin/env python3
"""The memory sampler of the harness (#1448, DEV-201): the processes of one Shale and everything it starts, read from /proc.

    memsample.py --pid ROOT --home DIR --seconds N --out FILE [--series FILE] [--points points.toml]

As a module the harness uses `Sampler` (a thread: `start()`, `stop()`, `results()`). Python 3 standard library only.

What is read, per process: PSS and RSS (`smaps_rollup`, the costly read: every `pss_interval_s`), VmSize, VmPeak, VmHWM and
VmRSS (`status`) and utime + stime of the whole process (`stat`), every `cheap_interval_s`. VmSize and VmPeak are what
RLIMIT_AS and the limit of EXT-368 count. Shale calls PR_SET_DUMPABLE 0 (src/secret.rs), so `smaps_rollup` of it is refused to
another process of the same user; it IS readable from inside the user namespace that the harness makes with `unshare -rn`
(memory.py starts itself under it). A PSS that cannot be read is recorded as null with the reason, never as 0, and the result
says `pss_ok: false`. Shale's protection is not changed.

What is missed: a process that lives shorter than `cheap_interval_s` between two passes is never seen, so its values are
not in any number (the child-subreaper flag only keeps a reparented child findable, it cannot show a process that ended
before the pass); one that is seen once has the values of that pass only. A process that ends between two reads keeps the
values of its last read.

Safety (DEV-201): before anything of a process is read it must descend from the process that started it (the harness, or the
sampler's own parent) AND, for a root, have HOME inside the run folder; otherwise the root is refused (`Refused`). A child
whose HOME is set and outside the run folder is skipped and said so; a child without HOME (a sandbox cleared the
environment) is accepted by its descent from the checked root. Processes are identified by pid AND start time.
"""
import argparse
import bisect
import ctypes
import json
import os
import statistics
import sys
import threading
import time

try:
    import tomllib
except ImportError:  # pragma: no cover
    tomllib = None

HERE = os.path.dirname(os.path.abspath(__file__))
CLK = os.sysconf("SC_CLK_TCK")
SAMPLER_KEYS = ("pss_interval_s", "cheap_interval_s", "settle_quiet_s", "settle_pss_tolerance", "settle_cpu_low_cores", "settle_window_s", "settle_timeout_s", "cpu_windows_min")


class Refused(Exception):
    """A process that the sampler will not read, with the reason."""


def now():
    """Seconds on CLOCK_BOOTTIME: the clock the start time of a process is on too."""
    return time.clock_gettime(time.CLOCK_BOOTTIME)


def load_params(path=None):
    """The `[sampler]` table of points.toml: every number is data there."""
    with open(path or os.path.join(HERE, "points.toml"), "rb") as f:
        table = tomllib.load(f)["sampler"]
    missing = [k for k in SAMPLER_KEYS if k not in table]
    if missing:
        raise ValueError(f"points.toml [sampler] lacks {missing}")
    return {k: table[k] for k in SAMPLER_KEYS}


def become_subreaper():
    """PR_SET_CHILD_SUBREAPER: a child whose parent ended becomes a child of this process, so it can still be found."""
    try:
        return ctypes.CDLL(None, use_errno=True).prctl(36, 1, 0, 0, 0) == 0
    except (OSError, AttributeError):
        return False


# ---------------------------------------------------------------- reading /proc (the root is a parameter: tests make a fake one)


def parse_stat(text):
    """comm, ppid, utime + stime (ticks) and start time (ticks since boot) of a /proc/PID/stat line."""
    rest = text[text.rindex(")") + 2 :].split()
    return {"comm": text[text.index("(") + 1 : text.rindex(")")], "state": rest[0], "ppid": int(rest[1]), "ticks": int(rest[11]) + int(rest[12]), "start": int(rest[19])}


def parse_kb(text, names):
    """The kB values of the lines `Name:  123 kB` that are named."""
    out = {}
    for line in text.splitlines():
        key, _, val = line.partition(":")
        if key in names:
            out[key] = int(val.split()[0])
    return out


class ProcFS:
    """Reads of one /proc. Every read returns (value, None) or (None, reason): a process that ended or refuses is not an exception."""

    def __init__(self, root="/proc"):
        self.root = root

    def read(self, pid, name):
        try:
            with open(f"{self.root}/{pid}/{name}", "rb") as f:
                return f.read().decode("utf-8", "replace"), None
        except OSError as e:
            return None, f"{name}: {e.strerror or e}"

    def stat(self, pid):
        text, err = self.read(pid, "stat")
        if text is None:
            return None, err
        try:
            return parse_stat(text), None
        except (ValueError, IndexError):
            return None, "stat: unreadable"

    def status(self, pid):
        text, err = self.read(pid, "status")
        return (parse_kb(text, ("VmSize", "VmPeak", "VmHWM", "VmRSS")), None) if text is not None else (None, err)

    def rollup(self, pid):
        text, err = self.read(pid, "smaps_rollup")
        if text is None:
            return None, err
        got = parse_kb(text, ("Pss", "Rss", "SwapPss"))
        return (got, None) if "Pss" in got else (None, "smaps_rollup: no Pss line")

    def exe_name(self, pid):
        try:
            name = os.path.basename(os.readlink(f"{self.root}/{pid}/exe"))
        except OSError:
            name = None
        if name is None:
            comm, _ = self.read(pid, "comm")
            return (comm or "").strip() or None
        return name.removesuffix(" (deleted)")

    def exe_path(self, pid):
        """The full path of the program of the process (its comm when the link cannot be read): the identity of the image that runs."""
        try:
            return os.readlink(f"{self.root}/{pid}/exe")
        except OSError:
            comm, _ = self.read(pid, "comm")
            return (comm or "").strip() or None

    def cmdline0(self, pid):
        text, _ = self.read(pid, "cmdline")
        return (text or "").split("\0")[:3]

    def home(self, pid):
        """HOME of the process, or None (unreadable, or not set)."""
        text, _ = self.read(pid, "environ")
        for item in (text or "").split("\0"):
            if item.startswith("HOME="):
                return item[5:]
        return None

    def fd_links(self, pid):
        """Where the open files of the process point (`/dev/dri/renderD128`, a path or `socket:[n]`); empty when they cannot be read."""
        out = []
        try:
            names = os.listdir(f"{self.root}/{pid}/fd")
        except OSError:
            return out
        for n in names:
            try:
                out.append(os.readlink(f"{self.root}/{pid}/fd/{n}"))
            except OSError:
                pass
        return out

    def children(self, pid):
        out = []
        try:
            tasks = os.listdir(f"{self.root}/{pid}/task")
        except OSError:
            return out
        for tid in tasks:
            text, _ = self.read(pid, f"task/{tid}/children")
            out += [int(c) for c in (text or "").split()]
        return out


def kind_of(name, args=()):
    """The kind of a process: `shale`, `helper:<add-on id>` (the helper `shale-source-<id>`) or `program:<name>`.

    A confined start runs `shale --confine-exec -- <program>` and then executes the program in the same process (EXT, SEC-060):
    until then it is `program:confine-exec`, a stretch of milliseconds that is not Shale's own memory."""
    if "--confine-exec" in args:
        return "program:confine-exec"
    if name == "shale":
        return "shale"
    if name and name.startswith("shale-source-"):
        return "helper:" + name[len("shale-source-") :]
    return "program:" + (name or "unknown")


def role_of(kind, roles):
    """The role that colours a kind: Shale, a helper's role (Chat, Source, Importer, Sink, Engine) or `program`."""
    if kind == "shale":
        return "Shale"
    if kind.startswith("helper:"):
        return roles.get(kind[7:], "Other helper")
    return "program"


def inside(path, folder):
    """Whether `path` is `folder` or below it (by real path, so a link does not lead out)."""
    a, b = os.path.realpath(path), os.path.realpath(folder)
    return a == b or a.startswith(b + os.sep)


def descends_from(fs, pid, ancestor, limit=64):
    """Whether `ancestor` is on the chain of parents of `pid` (pid itself does not count)."""
    for _ in range(limit):
        st, _err = fs.stat(pid)
        if st is None or st["ppid"] <= 0:
            return False
        if st["ppid"] == ancestor:
            return True
        pid = st["ppid"]
    return False


def check_root(fs, pid, harness_pid, home_dir):
    """The root's identity (pid, start) when it descends from the harness and its HOME is in the run folder, else `Refused`."""
    st, err = fs.stat(pid)
    if st is None:
        raise Refused(f"process {pid} cannot be read ({err})")
    if not descends_from(fs, pid, harness_pid):
        raise Refused(f"process {pid} was not started by the harness (pid {harness_pid}): it is not read")
    home = fs.home(pid)
    for _ in range(30):  # a process that was just started is between fork and exec for a moment, and its environment reads empty then (the race that made a run fail at its start)
        if home is not None or fs.stat(pid)[0] is None:
            break
        time.sleep(0.1)
        home = fs.home(pid)
    if home is None:
        raise Refused(f"process {pid}: HOME cannot be read, so it cannot be shown to belong to this run")
    if not inside(home, home_dir):
        raise Refused(f"process {pid}: HOME is outside the run folder: it is not read")
    return (pid, st["start"])


def cgroup_of(fs, pid):
    """The cgroup path of a process (`0::/…` of its `cgroup` file); None when it cannot be read."""
    text, _ = fs.read(pid, "cgroup")
    return next((line[3:] for line in (text or "").splitlines() if line.startswith("0::")), None)


def container_root_check(init_pid, init_start, home="/profile/home", program="shale", by_cgroup=False):
    """The second form of proof (DEV-209), for a program in a container that the harness made itself: the processes of a container are children of
    conmon, not of the harness. The harness gave the container a name and a label of its own, `podman inspect` gave the first pid (`init_pid`, and
    its start time `init_start` so a reused pid is not taken for it), and a root is accepted only when it descends from that pid, runs the program
    `program` and has the HOME the run gave it (`/profile/home`, below the `/profile` that was mounted from this run's folder). Everything else of the
    container (Xvfb, xvfb-run, sh, socat) is never counted, and nothing outside the container is ever read. Returns a function like `check_root`."""
    def check(fs, pid):
        st, err = fs.stat(pid)
        if st is None:
            raise Refused(f"process {pid} cannot be read ({err})")
        init, _ = fs.stat(init_pid)
        if init is None or init["start"] != init_start:
            raise Refused(f"the first process of the container (pid {init_pid}) is gone or is another process now: {pid} is not read")
        # `by_cgroup`: a program that `podman exec` started (the book of G5 and G6) is no child of the first process but lies in the same cgroup
        cg_init, cg = (cgroup_of(fs, init_pid), cgroup_of(fs, pid)) if by_cgroup else (None, None)
        if pid != init_pid and not descends_from(fs, pid, init_pid) and not (cg_init and cg and (cg == cg_init or cg.startswith(cg_init.rstrip("/") + "/"))):
            raise Refused(f"process {pid} is not below the first process of our container: it is not read")
        if fs.exe_name(pid) != program:
            raise Refused(f"process {pid} is not the program `{program}` of the container: it is not read")
        if fs.home(pid) != home:
            raise Refused(f"process {pid}: HOME is not {home}: it is not read")
        return (pid, st["start"])
    return check


# ---------------------------------------------------------------- what is found out from the samples (pure functions)


class Member:
    """One process of the sampled tree: its kind and the values seen over its life."""

    def __init__(self, key, kind, t):
        self.key, self.kind, self.first, self.last, self.ended = key, kind, t, t, False
        self.vmsize_max = self.vmpeak = self.vmhwm = 0
        self.pss = self.rss = None
        self.swap = 0
        self.pss_reason = None
        self.exe = None  # the program that runs now: a change is an exec, and the memory maxima of the old image are dropped
        self.cpu = []  # (t, seconds of processor time), fewer points than samples: a point when it changed or a second has passed

    def note_cpu(self, t, secs):
        if not self.cpu or secs != self.cpu[-1][1] or t - self.cpu[-1][0] >= 1.0:
            self.cpu.append((t, secs))


def quiet(rows, p):
    """Whether these samples (spanning at least `settle_quiet_s`) are quiet: PSS within the tolerance, the processors little used."""
    totals = [r["total"] for r in rows]
    if any(x is None for x in totals) or not totals:
        return False
    span = rows[-1]["t"] - rows[0]["t"]
    if span <= 0 or (max(totals) - min(totals)) > p["settle_pss_tolerance"] * max(totals):
        return False
    return (rows[-1]["cpu"] - rows[0]["cpu"]) / CLK / span <= p["settle_cpu_low_cores"]


def window_values(rows):
    """Median of the total and of each kind over some samples (a kind that is not in a sample counts 0 there)."""
    kinds = sorted({k for r in rows for k in r["kinds"]})
    return {"total_kb": int(statistics.median(r["total"] for r in rows)), "kinds_kb": {k: int(statistics.median(r["kinds"].get(k, 0) for r in rows)) for k in kinds}}


def growth_kb_per_min(rows):
    """The slope of the total PSS over the samples (least squares), in kB per minute: what "settled" lets pass is written down (DEV-232)."""
    if len(rows) < 2:
        return 0
    mt, mv = statistics.fmean(r["t"] for r in rows), statistics.fmean(r["total"] for r in rows)
    spread = sum((r["t"] - mt) ** 2 for r in rows)
    return round(sum((r["t"] - mt) * (r["total"] - mv) for r in rows) / spread * 60) if spread else 0


def find_settled(series, p, final=True):
    """The settled value: the first stretch of `settle_quiet_s` that is quiet, then `settle_window_s` of samples, the median of them.

    Returns {state: "settled"|"did-not-settle"|"waiting", ...}; `waiting` only while `final` is false and the window is not full.
    On `did-not-settle` the values of the last window are given anyway (`values`), and `reason` says why."""
    rows = [r for r in series]
    if rows and all(r["total"] is None for r in rows):
        return {"state": "did-not-settle", "reason": "PSS could not be read", "values": None}
    j = 0
    for i, first in enumerate(rows):
        while j < len(rows) and rows[j]["t"] - first["t"] < p["settle_quiet_s"]:
            j += 1
        if j >= len(rows):
            break
        if quiet(rows[i : j + 1], p):
            t0 = rows[j]["t"]
            window = [r for r in rows[j:] if r["t"] - t0 <= p["settle_window_s"]]
            full = rows[-1]["t"] - t0 >= p["settle_window_s"]
            if not full and not final:
                return {"state": "waiting", "quiet_at_s": round(t0, 1)}
            usable = [r for r in window if r["total"] is not None]
            if usable:
                return {"state": "settled", "quiet_at_s": round(t0, 1), "window_s": round(window[-1]["t"] - t0, 1), "values": {**window_values(usable), "window_s": round(window[-1]["t"] - t0, 1), "growth_kb_per_min": growth_kb_per_min(usable)}}
    last = [r for r in rows if r["total"] is not None and rows[-1]["t"] - r["t"] <= p["settle_window_s"]]
    return {"state": "did-not-settle", "reason": "the memory or the processor use did not become quiet", "values": window_values(last) if last else None}


def peak_of(series):
    """The sample with the highest total PSS with its parts at that moment, or None."""
    rows = [r for r in series if r["total"] is not None]
    if not rows:
        return None
    best = max(rows, key=lambda r: r["total"])
    return {"total_kb": best["total"], "kinds_kb": dict(sorted(best["kinds"].items())), "at_s": round(best["t"], 1)}


def interp(points, t):
    """The value at `t` of a non-decreasing series of (t, value): linear between points, 0 before the first, held after the last."""
    if not points or t < points[0][0]:
        return 0.0
    i = bisect.bisect_right(points, (t, float("inf")))
    if i >= len(points):
        return points[-1][1]
    (t0, v0), (t1, v1) = points[i - 1], points[i]
    return v0 + (v1 - v0) * (t - t0) / (t1 - t0)


def max_in_window(procs, window_s, t_end):
    """The most processor time that the processes together used in any `window_s`, and whether the run was long enough to fill it.

    `procs` are the series of (t, seconds) of the processes of one kind; between two points the use is taken as even, before a
    process's first point it is 0 and after its last point (the process ended) its time stays in the sum. A run shorter than
    the window gives the total and False."""
    knots = sorted({t for pts in procs for t, _ in pts})
    total = sum(pts[-1][1] for pts in procs if pts)
    if not knots or t_end - knots[0] < window_s:
        return total, False

    def f(t):
        return sum(interp(pts, t) for pts in procs)

    cand = {s for k in knots for s in (k, k - window_s) if knots[0] <= s <= t_end - window_s}
    return max((f(s + window_s) - f(s) for s in cand), default=total), True


def cpu_summary(members, windows_min, t_end):
    """Per kind: total processor time and the most in any window (one entry per window, with `filled`)."""
    out = {}
    for kind in sorted({m.kind for m in members}):
        procs = [m.cpu for m in members if m.kind == kind and m.cpu]
        entry = {"total_s": round(sum(p[-1][1] for p in procs), 2), "procs": len([m for m in members if m.kind == kind])}
        for w in windows_min:
            best, filled = max_in_window(procs, w * 60, t_end)
            entry[f"max_{w}min_s"], entry[f"window_{w}min_filled"] = round(best, 2), filled
        out[kind] = entry
    return out


# ---------------------------------------------------------------- the sampler


class Sampler(threading.Thread):
    """Samples the tree below the roots until `stop()`. `step()` is one pass (a test calls it with a fake /proc and a clock)."""

    def __init__(self, roots, home_dir, params, harness_pid=None, fs=None, clock=now, orphans_of=None, ignore=lambda: (), members_file=None, root_check=None, home_ok=None):
        super().__init__(daemon=True)
        self.root_check = root_check or (lambda fs_, pid: check_root(fs_, pid, self.harness, home_dir))
        self.home_ok = home_ok or (lambda h: inside(h, home_dir))
        self.fs, self.p, self.clock, self.home_dir = fs or ProcFS(), params, clock, home_dir
        self.harness = harness_pid if harness_pid is not None else os.getpid()
        self.orphans_of, self.ignore, self.members_file = orphans_of, ignore, members_file
        self.roots = [self.root_check(self.fs, pid) for pid in roots]
        self.members, self.series, self.problems, self.skipped = {}, [], {}, {}
        self.stop_ev, self.last_pss, self.t_first, self.t_last = threading.Event(), None, None, None
        self.lock = threading.Lock()

    # -- discovery
    def _key(self, pid):
        st, _ = self.fs.stat(pid)
        return (pid, st["start"]) if st else None

    def _admit(self, key, t, root=False):
        if key in self.members or key in self.skipped:
            return
        home = self.fs.home(key[0])
        if not root and home is not None and not self.home_ok(home):
            self.skipped[key] = "a process whose HOME is outside the run folder"  # not its name: the home of the owner is named after him
            return
        m = Member(key, "program:unknown", t)
        m.cpu.append((key[1] / CLK, 0.0))  # born with no processor time: the time up to the first read is spread from the start
        self.members[key] = m
        self._write_members()

    def _write_members(self):
        """The pids (with start times) of every member, in a file of the run folder: the stage can stop what is left if this process is killed."""
        if self.members_file:
            tmp = self.members_file + ".tmp"
            with open(tmp, "w") as f:
                json.dump(sorted(self.members), f)
            os.replace(tmp, self.members_file)

    def _image(self, pid):
        """What a process runs: its program and its command line. A child that has both the same as its parent has not executed yet."""
        return (self.fs.exe_path(pid), self.fs.read(pid, "cmdline")[0])

    def _discover(self, t):
        live, todo = [], []
        for pid, start in self.roots:
            key = self._key(pid)
            if key == (pid, start):
                self._admit(key, t, root=True)
                todo.append(key)
        if self.orphans_of is not None:
            skip = set(self.ignore())
            for pid in self.fs.children(self.orphans_of):
                key = self._key(pid) if pid not in skip else None
                if key and key in self.members:
                    todo.append(key)  # a member whose parent ended: it is now a child of the subreaper and is still ours
                elif key:
                    self._admit(key, t)
                    if key in self.members:
                        todo.append(key)
        seen = set()
        while todo:
            key = todo.pop()
            if key in seen or self._key(key[0]) != key:
                continue
            seen.add(key)
            live.append(key)
            for child in self.fs.children(key[0]):
                ck = self._key(child)
                if ck and ck not in self.members and ck not in self.skipped and self._image(child) == self._image(key[0]):
                    continue  # between fork and exec: an image of its parent (with vfork it shares the memory); counted once it has executed
                if ck and ck not in self.skipped:
                    self._admit(ck, t)
                    todo.append(ck)
        return [k for k in live if k in self.members]

    # -- one pass
    def _ended(self, m):
        """Whether the process is gone, another one with the same pid, or a zombie: it counts 0 and is no problem."""
        st, _ = self.fs.stat(m.key[0])
        return st is None or st["start"] != m.key[1] or st["state"] in ("Z", "X")

    def _read(self, m, t, with_pss):
        pid = m.key[0]
        st, _ = self.fs.stat(pid)
        if st is None or st["start"] != m.key[1] or st["state"] in ("Z", "X"):
            return False
        m.kind = kind_of(self.fs.exe_name(pid), self.fs.cmdline0(pid))
        exe = self.fs.exe_path(pid)
        if m.exe and exe and exe != m.exe:
            m.vmsize_max = m.vmpeak = m.vmhwm = 0  # an exec: the old image's maxima are not the new program's (the processor time stays)
        m.exe = exe or m.exe
        m.last = t
        m.note_cpu(t, st["ticks"] / CLK)
        vm, _ = self.fs.status(pid)
        if vm:
            m.vmsize_max, m.vmpeak, m.vmhwm = max(m.vmsize_max, vm.get("VmSize", 0)), max(m.vmpeak, vm.get("VmPeak", 0)), max(m.vmhwm, vm.get("VmHWM", 0))
        return self._read_pss(m) if with_pss else True

    def _read_pss(self, m):
        """PSS and RSS. A refused read of a process that has ended since (gone, another start time, a zombie) is no problem: it counts 0.
        One that still lives is tried a second time; only if that fails too is it a problem of the run."""
        roll, why = self.fs.rollup(m.key[0])
        if roll is None:
            if self._ended(m):
                return False
            roll, why = self.fs.rollup(m.key[0])
        m.pss, m.rss, m.pss_reason = (roll["Pss"], roll.get("Rss"), None) if roll else (None, None, why)
        m.swap = roll.get("SwapPss", 0) if roll else 0
        if not roll:
            # ESRCH: the process has given up its memory and is not a zombie yet (a command that just ended)
            if self._ended(m) or "No such process" in (why or ""):
                return False
            self.problems[f"{m.kind}: {why}"] = self.problems.get(f"{m.kind}: {why}", 0) + 1
        return True

    def step(self):
        """One pass: find the processes, read the cheap values, and every `pss_interval_s` the PSS. Returns the number of live processes."""
        t = self.clock()
        with self.lock:
            with_pss = self.last_pss is None or t - self.last_pss >= self.p["pss_interval_s"]
            live = self._discover(t)
            alive = [k for k in live if self._read(self.members[k], t, with_pss)]
            for key, m in self.members.items():
                if not m.ended and key not in alive:
                    m.ended = True
            if self.t_first is None:
                self.t_first = t
            self.t_last = t
            if with_pss and alive:
                self.last_pss = t
                self.series.append(self._row(t, alive))
            return len(alive)

    def _row(self, t, alive):
        ms = [self.members[k] for k in alive]
        kinds = {}
        for m in ms:
            if m.pss is not None:
                kinds[m.kind] = kinds.get(m.kind, 0) + m.pss
        bad = [m for m in ms if m.pss is None]
        return {"t": t - self.t_first, "total": None if bad else sum(kinds.values()), "kinds": kinds, "n": len(ms), "swap": sum(m.swap for m in ms), "unreadable": [m.kind for m in bad], "cpu": sum(m.cpu[-1][1] * CLK for m in self.members.values() if m.cpu)}

    def run(self):
        while not self.stop_ev.is_set():
            self.step()
            self.stop_ev.wait(self.p["cheap_interval_s"])

    def stop(self):
        self.stop_ev.set()
        if self.is_alive():
            self.join()

    def alive_count(self):
        with self.lock:
            return sum(1 for m in self.members.values() if not m.ended)

    def add_root(self, pid):
        """Another root (a second process the harness started, such as an export): checked as the first ones."""
        key = self.root_check(self.fs, pid)
        with self.lock:
            self.roots.append(key)

    def rows_since(self, t=None):
        """The PSS samples from time `t` of the run on (all of them without `t`)."""
        with self.lock:
            return [r for r in self.series if t is None or r["t"] >= t]

    def run_time(self):
        """Seconds since the first pass."""
        with self.lock:
            return 0.0 if self.t_first is None else self.clock() - self.t_first

    def has_kind(self, prefix):
        """Whether a process whose kind starts with `prefix` was seen (the video test: `program:ffmpeg`)."""
        with self.lock:
            return any(m.kind.startswith(prefix) for m in self.members.values())

    # -- results
    def results(self, final_settled=True):
        with self.lock:
            ms = list(self.members.values())
            t_end = (self.t_last or 0.0) - (self.t_first or 0.0)
            cpu = cpu_summary([_Shifted(m, [(t - self.t_first, v) for t, v in m.cpu]) for m in ms], self.p["cpu_windows_min"], t_end)
            kernel = {}
            for m in ms:
                k = kernel.setdefault(m.kind, {"vmhwm_kb": 0, "vmpeak_kb": 0, "vmsize_max_kb": 0, "procs": 0})
                k["vmhwm_kb"], k["vmpeak_kb"], k["vmsize_max_kb"], k["procs"] = max(k["vmhwm_kb"], m.vmhwm), max(k["vmpeak_kb"], m.vmpeak), max(k["vmsize_max_kb"], m.vmsize_max), k["procs"] + 1
            return {"pss_ok": not self.problems and all(r["total"] is not None for r in self.series) and bool(self.series), "problems": dict(sorted(self.problems.items())), "skipped": sorted(set(self.skipped.values())),
                    "duration_s": round(t_end, 1), "samples": len(self.series), "swap_peak_kb": max((r["swap"] for r in self.series), default=0), "settled": find_settled(self.series, self.p, final=final_settled), "peak": peak_of(self.series), "kernel_peaks": dict(sorted(kernel.items())), "cpu": cpu}

    def cpu_since(self, t_from):
        """Per kind the processor time and the most in any window of `cpu_windows_min`, counted from `t_from` (seconds of the run) on: the time before it is taken off, so a quiet
        stretch after a busy one (E2: connected with nothing new) is its own number. A window longer than the stretch gives the total of the stretch and `filled` false."""
        with self.lock:
            ms = list(self.members.values())
            t_end = (self.t_last or 0.0) - (self.t_first or 0.0)
            cut = []
            for m in ms:
                pts = [(t - self.t_first, v) for t, v in m.cpu]
                base = interp(pts, t_from) if pts else 0.0
                cut.append(_Shifted(m, [(t_from, 0.0)] + [(t, v - base) for t, v in pts if t > t_from]))
            return cpu_summary(cut, self.p["cpu_windows_min"], t_end)

    def ended_since(self, t_from):
        """[(kind, seconds of the run it was last seen)] of the processes that ended after `t_from` (seconds of the run): who is gone, and when."""
        with self.lock:
            return sorted(((m.kind, round(m.last - self.t_first, 1)) for m in self.members.values() if m.ended and m.last - self.t_first >= t_from), key=lambda x: x[1])

    def root_alive(self):
        """Whether the first root process still lives (a start time that is the same one as when it was admitted)."""
        with self.lock:
            m = self.members.get(self.roots[0]) if self.roots else None
            return m is not None and not m.ended

    def write_series(self, path):
        """The time series, one JSON line per PSS sample: for the run folder or `--series DIR`, never for the repository."""
        with self.lock, open(path, "w") as f:
            for r in self.series:
                f.write(json.dumps(r, sort_keys=True) + "\n")


class _Shifted:
    """A member with its processor series on the run's own clock (t = 0 at the first sample), for `cpu_summary`."""

    def __init__(self, m, pts):
        self.kind, self.cpu = m.kind, pts


# ---------------------------------------------------------------- the command


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--pid", type=int, required=True, help="the root process: it must be a descendant of this sampler's parent")
    ap.add_argument("--home", required=True, help="the run folder: the root's HOME must lie in it")
    ap.add_argument("--seconds", type=float, required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--series", help="write the time series (JSON lines) here")
    ap.add_argument("--points", help="points.toml with the [sampler] table (default: next to this file)")
    a = ap.parse_args()
    try:
        s = Sampler([a.pid], a.home, load_params(a.points), harness_pid=os.getppid())
    except Refused as e:
        print(f"memsample: refused: {e}", file=sys.stderr)
        return 3
    s.start()
    end = time.monotonic() + a.seconds
    while time.monotonic() < end and (s.alive_count() or not s.series):
        time.sleep(0.1)
    s.stop()
    with open(a.out, "w") as f:
        json.dump(s.results(), f, indent=1, sort_keys=True)
    if a.series:
        s.write_series(a.series)
    return 0


if __name__ == "__main__":
    sys.exit(main())
