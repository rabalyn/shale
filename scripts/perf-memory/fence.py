"""Shale in the fence of tests/ui-env, for the account points (#1448, part C, DEV-209).

The account points need the stack's names and the stack's CA, so Shale runs in the container of `tests/ui-env/ui-env.sh run`, with its profile on disk in
the run folder (`--profile`). The harness then runs under `podman unshare` (the place of these drivers): a container of this user lies in a child user
namespace of the one that `podman unshare` enters, so the PSS of the undumpable Shale can be read from there, and podman works inside it (it does not
in `unshare -rn`). The container's processes are children of conmon, so the safety rule has a second form (`memsample.container_root_check`): the harness
made the container itself (its name `shale-ui-run-mem-<token>` and the label `shale.memory-harness=<token>`, both its own), `podman inspect` gives the first
pid and the mounts, and the root of the sampler is the `shale` below that pid whose HOME is /profile/home, with `/profile` mounted from this run's folder.

`Window` is the keys and the picture for a program in a container: xrig (built on the host, run by `podman exec` with its folder mounted read-only) acts on
the display that `xvfb-run` made inside, on the window of the pid that Shale has *inside* the container (`NSpid` of its status). Everything that runs a
program goes through `run(cmd, ...)` so a test puts a fake `podman` in its place.
"""
import json
import os
import re
import subprocess
import time

import winsize
from drivers import measure

PROFILE = "/profile"
HOME_IN = "/profile/home"
LABEL = "shale.memory-harness"
NAME_PREFIX = "shale-ui-run-mem-"


class FenceError(Exception):
    """The container did not come up, or is not what the harness made: the reason becomes the record's."""


def container_name(token):
    return NAME_PREFIX + token


def inspect(run, podman, name):
    """`podman inspect` of one container as a dict, or None (it is not there)."""
    rc, out, _ = run([podman, "inspect", "--type", "container", name])
    if rc != 0:
        return None
    try:
        return json.loads(out)[0]
    except (ValueError, IndexError):
        return None


def prove_container(info, name, token, profile_dir):
    """Raises `FenceError` unless the container is the one the harness made: its name, its label, and `/profile` mounted from this run's folder."""
    if not info or info.get("Name", "").lstrip("/") != name:
        raise FenceError("the container is not the one that was made (its name differs)")
    if (info.get("Config") or {}).get("Labels", {}).get(LABEL) != token:
        raise FenceError("the container does not carry the label of this run")
    mounts = [m for m in info.get("Mounts", []) if m.get("Destination") == PROFILE]
    if len(mounts) != 1 or os.path.realpath(mounts[0].get("Source", "")) != os.path.realpath(profile_dir):
        raise FenceError("/profile of the container is not mounted from this run's folder")
    return info


def root_of(fs, info, home=HOME_IN, program="shale"):
    """The pid (on the host) of the topmost `shale` below the first process of the container, with its HOME as the run gave it; None while there is none."""
    init = info["State"]["Pid"]
    st, _ = fs.stat(init)
    if st is None:
        return None
    # a command point has no virtual display (`--no-display`): the shell that sets up the container execs straight into Shale, which then is the first process itself
    if fs.exe_name(init) == program and fs.home(init) == home:
        return init
    todo, found = [init], []
    while todo:
        pid = todo.pop()
        for child in fs.children(pid):
            if fs.exe_name(child) == program and fs.home(child) == home and fs.exe_name(pid) != program:
                found.append(child)
            todo.append(child)
    return sorted(found)[0] if found else None


def inner_pid(fs, pid):
    """The pid that the process has inside the container (the last number of `NSpid` of its status)."""
    text, _ = fs.read(pid, "status")
    for line in (text or "").splitlines():
        if line.startswith("NSpid:"):
            return int(line.split()[-1])
    return None


class Fence:
    """One container of Shale: made by `ui-env.sh run`, found and proved by name and label, taken away by name and label."""

    def __init__(self, ui_env, podman, run, token, profile_dir, popen=subprocess.Popen):
        self.ui_env, self.podman, self.run, self.token, self.profile_dir, self.popen = ui_env, podman, run, token, profile_dir, popen
        self.name, self.proc, self.info, self.log_path = container_name(token), None, None, None

    def command(self, options, shale_args):
        return [self.ui_env, "run", "--name", self.name, "--label", f"{LABEL}={self.token}", "--profile", self.profile_dir, *options, "--", *shale_args]

    def start(self, options, shale_args, env, log_path):
        """Starts `ui-env.sh run` (a child of the harness, in a session of its own); its output goes to a log in the run folder."""
        self.log_path = log_path
        log = open(log_path, "ab")
        self.proc = self.popen(self.command(options, shale_args), env=env, stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT, start_new_session=True)
        log.close()

    def last_words(self):
        """The end of the log of ui-env.sh, the only place that says why it ended (the run folder with the log is removed after the run)."""
        try:
            with open(self.log_path, errors="replace") as f:
                lines = [x.strip() for x in f.read()[-4000:].splitlines() if x.strip()]
        except (AttributeError, OSError):
            return "(no log)"
        return " / ".join(lines[-3:])[-220:] or "(the log is empty)"

    def wait_running(self, timeout_s, sleep=time.sleep, clock=time.monotonic):
        """Waits for the container to run and proves it; `FenceError` with the reason when ui-env ended first or the time is up."""
        end = clock() + timeout_s
        while clock() < end:
            info = inspect(self.run, self.podman, self.name)
            if info and info.get("State", {}).get("Running"):
                self.info = prove_container(info, self.name, self.token, self.profile_dir)
                return self.info
            if self.proc is not None and self.proc.poll() is not None:
                raise FenceError(f"ui-env.sh ended with exit code {self.proc.returncode} before the container ran: {self.last_words()}")
            sleep(1.0)
        raise FenceError(f"the container did not run within {timeout_s} s")

    def init_key(self, fs):
        pid = self.info["State"]["Pid"]
        st, _ = fs.stat(pid)
        if st is None:
            raise FenceError("the first process of the container is gone")
        return pid, st["start"]

    def wait_shale(self, fs, timeout_s, sleep=time.sleep, clock=time.monotonic, poll_s=0.5):
        """The host pid of Shale in the container, once it has started; `FenceError` when it does not within the time."""
        end = clock() + timeout_s
        while clock() < end:
            pid = root_of(fs, self.info)
            if pid:
                return pid
            if inspect(self.run, self.podman, self.name) is None:
                raise FenceError("the container ended before Shale started")
            sleep(poll_s)
        raise FenceError(f"Shale did not start within {timeout_s} s")

    def alive(self):
        info = inspect(self.run, self.podman, self.name)
        return bool(info and info.get("State", {}).get("Running"))

    def labelled(self):
        info = inspect(self.run, self.podman, self.name)
        return bool(info) and (info.get("Config") or {}).get("Labels", {}).get(LABEL) == self.token

    def stop(self, grace_s=20):
        """Asks the program to end (podman stop: SIGTERM, then SIGKILL), only when the container carries our name and label; then removes it."""
        if not self.labelled():
            return False
        self.run([self.podman, "stop", "-t", str(grace_s), self.name], None, grace_s + 30)
        self.run([self.podman, "rm", "-f", "-t", "0", self.name])
        if self.proc is not None and self.proc.poll() is None:
            try:
                self.proc.wait(timeout=30)
            except subprocess.TimeoutExpired:
                self.proc.kill()
        return True


def remove_stale(run, podman):
    """After a crash: every container with our label whose name begins with ours (a stage runs one at a time, so these are the leftovers). Returns the names."""
    rc, out, _ = run([podman, "ps", "-a", "--filter", f"label={LABEL}", "--format", "{{.Names}}"])
    names = [n for n in (out.split() if rc == 0 else []) if n.startswith(NAME_PREFIX) and re.fullmatch(r"[a-z0-9-]+", n)]
    for n in names:
        run([podman, "rm", "-f", "-t", "0", n])
    return names


class Window:
    """Keys and a picture for the window of Shale in the container: xrig through `podman exec`."""

    def __init__(self, run, podman, name, xrig, run_dir, inner, display=None):
        self.run, self.podman, self.name, self.xrig, self.dir, self.inner, self.display, self.n = run, podman, name, xrig, run_dir, inner, display, 0

    def find_display(self):
        rc, out, _ = self.run([self.podman, "exec", self.name, "sh", "-c", "ls /tmp/.X11-unix"])
        socks = re.findall(r"X(\d+)", out) if rc == 0 else []
        if not socks:
            raise FenceError("no X display in the container")
        self.display = ":" + socks[0]
        return self.display

    def xr(self, lines, tail=1, wait=60, focus=True):
        """Runs xrig with a script of lines (`<ms> K <keysym> <mods>`, `<ms> C <x> <y>`, `<ms> P <file>`) on the window of Shale."""
        self.n += 1
        rel = f"xr{self.n}.script"
        with open(os.path.join(self.dir, "out", rel), "w") as f:
            f.write("\n".join(lines) + "\n")
        cmd = [self.podman, "exec", "-e", f"DISPLAY={self.display or self.find_display()}", "-e", "LD_LIBRARY_PATH=/xrig", self.name, "/xrig/xrig", "-d", self.display, "-p", str(self.inner), "-s", f"/out/{rel}",
               "-o", f"/out/xr{self.n}.log", "-t", str(tail), "-w", str(wait)] + (["-f"] if focus else [])
        rc, _, err = self.run(cmd, None, 3600)
        if rc != 0:
            raise FenceError(f"xrig failed (exit {rc}): {err.strip()[-200:]}")
        log = os.path.join(self.dir, "out", f"xr{self.n}.log")
        return measure.parse_log(log) if os.path.exists(log) else None

    def measure(self):
        """The window's size now, `WxH` (an xrig script with no action)."""
        return winsize.size_of(self.xr([], 0, wait=15, focus=False))

    def screenshot(self, path):
        """A picture of the display as a PNG (xrig writes a PPM into /out, the harness makes the PNG)."""
        rel = f"shot{self.n + 1}.ppm"
        self.xr([f"0 P /out/{rel}"], 0, focus=False)
        ppm = os.path.join(self.dir, "out", rel)
        if os.path.exists(ppm):
            measure.ppm_to_png(ppm, path)
            return path
        return None


def foreign_on_net(run, podman, net="shale-ui-net"):
    """The containers on the fence's network that are not ours: a normal test stack that an earlier UI test or a recording attached (its host names would be the same as those of
    our copy's), or a run of the UI tests or of a recording. Names with their compose project; ours are the projects `shale-<stack>-mem-` and the containers `shale-ui-run-mem-`."""
    rc, out, _ = run([podman, "ps", "--filter", f"network={net}", "--format", '{{.Names}} {{index .Labels "com.docker.compose.project"}}'])
    found = []
    for line in out.splitlines() if rc == 0 else []:
        name, _, project = line.partition(" ")
        if name.startswith(NAME_PREFIX) or re.fullmatch(r"shale-[a-z]+-mem-[a-z0-9-]+", project.strip()):
            continue
        found.append(name)
    return found
