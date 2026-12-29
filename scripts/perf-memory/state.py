"""The state of a stage of the memory harness (#1448, DEV-207): one instance at a time, a status file, stop, and the estimate of the time left.

The state folder (default `${XDG_STATE_HOME:-~/.local/state}/shale-memory`, mode 0700) holds `lock` (flock: one instance), `status.json`
(replaced atomically by write + rename, so a reader never sees half of it), `harness.log` (the detached run's output) and, for `dry-run`,
its data file. `stop` signals only the recorded process, after checking that pid AND start time are still the recorded ones.
"""
import fcntl
import json
import os
import signal
import statistics
import time

import needs
import runenv

STATUS = "status.json"


def default_state_dir(env=None):
    """`${XDG_STATE_HOME:-~/.local/state}/shale-memory`: status, lock, log, now.json, the data files, the series and the pictures live here (DEV-212), on disk and not in /tmp."""
    env = os.environ if env is None else env
    base = env.get("XDG_STATE_HOME") or os.path.join(os.path.expanduser("~"), ".local", "state")
    return os.path.join(base, "shale-memory")


def state_dir(path):
    """The state folder itself, made with mode 0700."""
    os.makedirs(path, mode=0o700, exist_ok=True)
    os.chmod(path, 0o700)
    return path


class InstanceLock:
    """flock on `<state>/lock`: held for as long as the process lives (the kernel drops it when the process ends, so a crash leaves none)."""

    def __init__(self, folder):
        self.path, self.fd = os.path.join(folder, "lock"), None

    def acquire(self):
        self.fd = os.open(self.path, os.O_RDWR | os.O_CREAT, 0o600)
        try:
            fcntl.flock(self.fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError:
            os.close(self.fd)
            self.fd = None
            return False
        return True

    def release(self):
        if self.fd is not None:
            os.close(self.fd)
            self.fd = None

    def held_elsewhere(self):
        """Whether another process holds the lock right now (without taking it)."""
        fd = os.open(self.path, os.O_RDWR | os.O_CREAT, 0o600)
        try:
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            return False
        except OSError:
            return True
        finally:
            os.close(fd)


def write_status(folder, status):
    """Replace the status file atomically."""
    path = os.path.join(folder, STATUS)
    tmp = path + ".tmp"
    with open(tmp, "w") as f:
        json.dump(status, f, sort_keys=True)
        f.flush()
        os.fsync(f.fileno())
    os.replace(tmp, path)


def read_status(folder):
    try:
        with open(os.path.join(folder, STATUS)) as f:
            return json.load(f)
    except (OSError, ValueError):
        return None


def alive(status, proc="/proc"):
    """Whether the recorded process is still the one that wrote the status (pid and start time)."""
    return bool(status) and status.get("start") is not None and runenv.start_ticks(status.get("pid"), proc) == status["start"]


def seconds_left(remaining, records):
    """The time left: for each run still to do its measured median duration (`durations.run_s` of the records of that point), else the table's
    estimate (`minutes` of the point for all its runs, divided by its runs)."""
    measured = {}
    for r in records:
        if r["outcome"] == "ok" and "run_s" in r["durations"]:
            measured.setdefault(r["point"], []).append(r["durations"]["run_s"])
    total = 0.0
    for p in remaining:
        total += statistics.median(measured[p["id"]]) if p["id"] in measured else p["minutes"] * 60.0 / max(1, p["runs"])
    # making and seeding the stack copy of an account point: once per stage and point that has a run left
    # (a copy that the point before it stands on too is not seeded again: needs.seed_total)
    order = list({q["id"]: q for q in remaining}.values())
    return total + needs.seed_total(order) * 60.0


def status_line(status, proc="/proc", now=None):
    """The one line of `status`."""
    if not status:
        return "no stage has been started here"
    now = time.time() if now is None else now
    live = "alive" if alive(status, proc) else "not running"
    cur = status.get("current")
    where = f"{cur['point']} run {cur['run']} since {time.strftime('%H:%M:%S', time.localtime(cur['since']))}" if cur else "no run now"
    left = status.get("est_left_s", 0)
    return (f"stage {status['stage']}: {status['done']} done, {status['failed']} failed, {status['skipped']} skipped, {status['left']} left; "
            f"{where}; about {left / 3600:.1f} h left; {status['state']}, {live}")


def stop(status, proc="/proc"):
    """Ask the recorded process to end (SIGTERM; it cleans up). Only after the pid and start time check; returns a sentence."""
    if not status or not alive(status, proc):
        return "no stage is running"
    os.kill(status["pid"], signal.SIGTERM)
    return f"stopping stage {status['stage']} (process {status['pid']}): it cleans up first"
