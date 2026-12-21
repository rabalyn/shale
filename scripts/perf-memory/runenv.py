"""Folders and processes the memory harness made itself (#1448, DEV-202): it removes exactly those and nothing else.

`RunFolders.make` creates a folder with `tempfile.mkdtemp(prefix="shale-memory-", dir=...)` (on disk: /var/tmp by default, not
/tmp which is memory, and never below a dot folder of HOME, which ui-env refuses) and remembers its device and inode.
`cleanup` removes a remembered folder only when what is at its path is still that very folder (not a link, not another
directory); `shutil.rmtree` unlinks a link inside it and never follows it, so what a link points to is left alone. It runs at the end,
after an error, and on Ctrl-C and SIGTERM (`guard_signals`). `Registry` remembers the processes the harness started (pid and start
time) so that Xvfb and the like are not taken for a child that was handed over to the harness.
"""
import json
import os
import shutil
import signal
import subprocess
import tempfile
import threading
import time

PREFIX = "shale-memory-"
MARKER = ".shale-memory-marker"


def refuse_dot_folder(path, home):
    """The run folder must not be in a dot folder of HOME (config, caches, sessions): ui-env refuses those mounts too."""
    real, h = os.path.realpath(path), os.path.realpath(home)
    if real.startswith(h + os.sep) and any(part.startswith(".") for part in os.path.relpath(real, h).split(os.sep)):
        raise ValueError(f"the run folder {path} is below a dot folder of the home folder: choose another place (default /var/tmp)")


def refuse_volatile(path, mounts="/proc/mounts"):
    """Results and state must be on disk: refuse a path below /tmp, /dev/shm or /run (but a drive below /run/media/<user>/<drive> is on disk), or on a tmpfs or ramfs (what is looked up is the longest mount point above the path)."""
    real = os.path.realpath(path)
    # a drive the desktop mounted (/run/media/<user>/<drive>, and below it) is a disk: the mount table decides below
    parts = real.split(os.sep)
    drive = len(parts) >= 5 and parts[1:3] == ["run", "media"]
    for bad in ("/tmp", "/dev/shm", "/run"):
        if not drive and (real == bad or real.startswith(bad + "/")):
            raise ValueError(f"{path} is below {bad}, which is memory: results and state belong on disk")
    best, kind = "", ""
    try:
        for line in open(mounts, encoding="utf-8"):
            f = line.split()
            mp = f[1].replace("\\040", " ")
            if len(f) > 2 and (real == mp or real.startswith(mp.rstrip("/") + "/")) and len(mp) >= len(best):
                best, kind = mp, f[2]
    except OSError:
        pass
    if kind in ("tmpfs", "ramfs"):
        raise ValueError(f"{path} is on a {kind} ({best}): results and state belong on disk")


def start_ticks(pid, root="/proc"):
    """The start time (ticks since boot) of a process, or None when it is gone."""
    try:
        with open(f"{root}/{pid}/stat") as f:
            text = f.read()
        return int(text[text.rindex(")") + 2 :].split()[19])
    except (OSError, ValueError, IndexError):
        return None


def remove_stale(parent, proc="/proc"):
    """After a crash or a reboot: remove the folders an earlier run left, and only those that lie directly in `parent`, are no link,
    belong to this user, carry the harness's marker and whose recorded process (pid and start time) is gone. Returns the removed names."""
    removed = []
    try:
        names = sorted(os.listdir(parent))
    except OSError:
        return removed
    for name in names:
        path = os.path.join(parent, name)
        try:
            st = os.lstat(path)
            if not name.startswith(PREFIX) or os.path.islink(path) or not os.path.isdir(path) or st.st_uid != os.getuid():
                continue
            with open(os.path.join(path, MARKER)) as f:
                mark = json.load(f)
        except (OSError, ValueError):
            continue
        if start_ticks(mark.get("pid"), proc) == mark.get("start") and mark.get("start") is not None:
            continue  # its process is still there
        shutil.rmtree(path, ignore_errors=True)
        removed.append(name)
    return removed


class RunFolders:
    def __init__(self, base, home=None):
        self.base, self.made = base, []
        refuse_dot_folder(base, home or os.path.expanduser("~"))

    def make(self):
        path = tempfile.mkdtemp(prefix=PREFIX, dir=self.base)
        st = os.lstat(path)
        me = start_ticks(os.getpid())
        with open(os.path.join(path, MARKER), "w") as f:
            json.dump({"pid": os.getpid(), "start": me, "uid": os.getuid()}, f)
        self.made.append((path, st.st_dev, st.st_ino))
        return path

    def remove(self, path):
        """Remove one folder made here: False (and nothing removed) when what is at its path is not that folder any more."""
        for i, (p, dev, ino) in enumerate(self.made):
            if p != path:
                continue
            try:
                st = os.lstat(p)
            except OSError:
                del self.made[i]
                return True
            if os.path.islink(p) or (st.st_dev, st.st_ino) != (dev, ino) or not os.path.isdir(p):
                return False
            shutil.rmtree(p, ignore_errors=True)
            del self.made[i]
            return True
        return False

    def cleanup(self):
        """Remove every folder made here; returns the paths that were refused (something else is at that path now)."""
        refused = [p for p, _, _ in list(self.made) if not self.remove(p)]
        return refused


class Interrupted(KeyboardInterrupt):
    """SIGTERM or SIGHUP, as the exception of Ctrl-C: the `finally` of the run does the cleaning."""


def guard_signals():
    """SIGTERM and SIGHUP raise `Interrupted`, so what was started is stopped and what was made is removed."""
    def handler(sig, frame):
        raise Interrupted(f"signal {sig}")

    for sg in (signal.SIGTERM, signal.SIGHUP):
        signal.signal(sg, handler)


def setup_process():
    """What every process of the harness that starts others does first: SIGTERM and SIGHUP end it through its `finally`, and it becomes a
    subreaper (PR_SET_CHILD_SUBREAPER is not inherited by a new process), so a child whose parent ended is found and can be stopped."""
    import memsample

    guard_signals()
    return memsample.become_subreaper()


class Registry:
    """The processes the harness started: pids with their start time, for the sampler (`ignore`) and for stopping them by pid.

    Everything the harness starts and is no root goes through `spawn` or `run_infra` (Xvfb, xrig): they are registered under a lock that
    `infra_pids` takes too, so the sampler can never look at such a process before it is registered."""

    def __init__(self, fs):
        self.fs, self.items, self.lock = fs, [], threading.Lock()

    def add(self, proc, role):
        with self.lock:
            self._add(proc, role)

    def _add(self, proc, role):
        st, _ = self.fs.stat(proc.pid)
        self.items.append({"pid": proc.pid, "start": st["start"] if st else None, "role": role, "proc": proc})

    def run_infra(self, cmd, check=True, timeout=None, **kw):
        """Run a program of the harness's own to its end (xrig): registered as infrastructure before the sampler can see it."""
        with self.lock:
            proc = subprocess.Popen(cmd, **kw)
            self._add(proc, "infra")
        try:
            proc.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            os.kill(proc.pid, signal.SIGKILL)
            proc.wait()
            raise
        if check and proc.returncode:
            raise subprocess.CalledProcessError(proc.returncode, cmd)
        return proc

    def infra_pids(self):
        with self.lock:
            return [i["pid"] for i in self.items if i["role"] == "infra"]

    def stop_all(self, timeout=5):
        """Stop what was started, by pid and process group only (each was started in a session of its own), never by name."""
        for i in reversed(self.items):
            if i["proc"].poll() is None:
                try:
                    os.killpg(i["proc"].pid, signal.SIGTERM)
                except OSError:
                    pass
        for i in self.items:
            try:
                i["proc"].wait(timeout=timeout)
            except Exception:
                try:
                    os.killpg(i["proc"].pid, signal.SIGKILL)
                except OSError:
                    pass


def lives(fs, key):
    """Whether the process (pid, start time) still runs: no other process with that pid, and no zombie."""
    st, _ = fs.stat(key[0])
    return bool(st) and st["start"] == key[1] and st["state"] not in ("Z", "X")


def stop_keys(fs, keys, grace=3.0):
    """Stop these processes (pid, start time): SIGTERM, then SIGKILL for those that ignore it after `grace` s. The start time is checked
    before every signal, so a pid that was reused is never touched. Returns the keys that were still alive when asked."""
    alive = [k for k in keys if lives(fs, k)]
    for sig, wait in ((signal.SIGTERM, grace), (signal.SIGKILL, 2.0)):
        for k in alive:
            if lives(fs, k):
                try:
                    os.kill(k[0], sig)
                except OSError:
                    pass
        end = time.monotonic() + wait
        while time.monotonic() < end and any(lives(fs, k) for k in alive):
            time.sleep(0.05)
    return alive


def tree_keys(fs, pid):
    """The process and every descendant of it as (pid, start) keys."""
    out, todo = [], [pid]
    while todo:
        p = todo.pop()
        st, _ = fs.stat(p)
        if st:
            out.append((p, st["start"]))
            todo += fs.children(p)
    return out


def reap(fs, me, run_dir, members_file=None, grace=3.0):
    """After a run (and after its process was killed at the hard limit): stop what is left. These, and only these: the children of this
    process (it is the subreaper, so what lost its parent is its child) whose HOME is inside `run_dir`, with everything below them, and the
    processes the sampler listed in `members_file` (checked by pid and start time). Returns the number of processes that were alive."""
    keys = set()
    for pid in fs.children(me):
        home = fs.home(pid)
        if home and _inside(home, run_dir):
            keys.update(tree_keys(fs, pid))
    if members_file and os.path.exists(members_file):
        try:
            with open(members_file) as f:
                keys.update((int(p), int(s)) for p, s in json.load(f))
        except (OSError, ValueError):
            pass
    keys.discard((me, start_ticks(me)))
    return len(stop_keys(fs, sorted(keys), grace))


def _inside(path, folder):
    a, b = os.path.realpath(path), os.path.realpath(folder)
    return a == b or a.startswith(b + os.sep)
