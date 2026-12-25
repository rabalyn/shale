"""The stage as a systemd user service of its own (#1448, DEV-225): outside the group of the program that started it, not ended when one of its
children is ended for memory, started again after a crash; a point at which it crashed three times is left out.

`service.json` in the state folder names the unit of the last `start` (the only one `stop` ends), `crash.json` what that unit was doing."""
import json
import os
import subprocess

PREFIX = "shale-memory-"
SERVICE, CRASH = "service.json", "crash.json"
MAX_CRASHES = 3
RESTART_S = 60
STOP_S = 1200  # a stop cleans up stacks and volumes; the manager's default of a few seconds would end it half way
ENV_NAMES = ("PATH", "HOME", "LANG", "LC_ALL", "TMPDIR", "XDG_RUNTIME_DIR", "XDG_STATE_HOME", "XDG_CACHE_HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "DBUS_SESSION_BUS_ADDRESS", "DOCKER_HOST", "CONTAINER_HOST")


def unit_name():
    return PREFIX + os.urandom(4).hex() + ".service"


def command(unit, argv, log, cwd, state_dir, env):
    """The `systemd-run` call: a unit of the user's manager, so it lies in a group of its own."""
    cmd = ["systemd-run", "--user", "--quiet", f"--unit={unit}", f"--description=Shale memory measurement ({state_dir})", f"--working-directory={cwd}", "--expand-environment=no"]
    props = ["Delegate=yes", "OOMPolicy=continue", "Restart=on-failure", f"RestartSec={RESTART_S}", "StartLimitIntervalSec=0", "KillMode=mixed", f"TimeoutStopSec={STOP_S}",
             f"StandardOutput=append:{log}", f"StandardError=append:{log}"]
    cmd += [f"--property={p}" for p in props]
    cmd += [f"--setenv={k}={v}" for k, v in sorted(env.items()) if k in ENV_NAMES or k.startswith("SHALE_")]
    return cmd + ["--"] + argv


def _write(folder, name, data):
    path = os.path.join(folder, name)
    with open(path + ".tmp", "w") as f:
        json.dump(data, f, sort_keys=True)
        f.flush()
        os.fsync(f.fileno())
    os.replace(path + ".tmp", path)


def _read(folder, name):
    try:
        with open(os.path.join(folder, name)) as f:
            return json.load(f)
    except (OSError, ValueError):
        return None


def record(folder, unit):
    _write(folder, SERVICE, {"unit": unit})


def recorded(folder):
    """The unit of the last start, or None; only a name of this harness."""
    unit = (_read(folder, SERVICE) or {}).get("unit")
    return unit if isinstance(unit, str) and unit.startswith(PREFIX) and unit.endswith(".service") else None


def _run(cmd):
    try:
        r = subprocess.run(cmd, capture_output=True, text=True, timeout=60)
    except (OSError, subprocess.SubprocessError) as e:
        return 1, str(e)
    return r.returncode, r.stdout if r.returncode == 0 else r.stderr


def unit_state(unit, run=_run):
    """`active`, `activating` (waiting for the restart), `inactive`, `failed`; None when the manager cannot be asked."""
    rc, out = run(["systemctl", "--user", "show", "--property=ActiveState", "--value", unit])
    return out.strip() if rc == 0 else None


def running(folder, run=_run):
    """The recorded unit when it is running or waits to be started again, else None."""
    unit = recorded(folder)
    return unit if unit and unit_state(unit, run) in ("active", "activating", "reloading", "deactivating") else None


def stop(folder, run=_run):
    """Ask the manager to stop the recorded unit, and no other one; None when it is not running."""
    unit = running(folder, run)
    if not unit:
        return None
    rc, out = run(["systemctl", "--user", "stop", "--no-block", unit])
    return f"stopping {unit}: it cleans up first and is not started again" if rc == 0 else f"could not stop {unit}: {out.strip()}"


class CrashLog:
    """What the unit is doing. A start that finds its own unit still marked as running follows a crash, at the point written last ("" outside a point)."""

    def __init__(self, folder, unit):
        self.folder, self.unit = folder, unit
        old = _read(folder, CRASH) or {}
        self.counts = dict(old.get("counts") or {}) if old.get("unit") == unit else {}
        if old.get("unit") == unit and old.get("running"):
            at = old.get("point") or ""
            self.counts[at] = self.counts.get(at, 0) + 1
        self.point = ""
        self._save(True)

    def _save(self, running):
        _write(self.folder, CRASH, {"unit": self.unit, "counts": self.counts, "point": self.point, "running": running})

    def at(self, point):
        self.point = point or ""
        self._save(True)

    def passed(self):
        """A run was recorded: what crashed outside a point before it is over."""
        self.counts.pop("", None)
        self.at(None)

    def ended(self):
        """An orderly end (finished, stopped with a reason, or on request)."""
        self._save(False)

    def given_up(self):
        """The points (and "" for none) with `MAX_CRASHES` crashes: they are not tried again."""
        return sorted(k for k, n in self.counts.items() if n >= MAX_CRASHES)
