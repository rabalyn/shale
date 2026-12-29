"""What the last points of the memory harness read from the system (#1448, DEV-217 to DEV-219): the cores of a process, the graphics card it draws with, the kernel's own peaks of
a process tree at one moment, and the memory cap of a container's cgroup. Everything is a pure function of files (`/proc`, `/sys`) so a test puts a folder in their place.

  cores      H1 to H3 run with 4 cores by the *affinity* (`taskset -c LIST`, which `Cpus_allowed_list` of every process shows), not by a CPU quota. The limit of EXT-368
             (`cores()` in src/extension/limits.rs of claude/helper-budget-1317) is the most of `available_parallelism` (affinity and quota aware) and `sysconf(_SC_NPROCESSORS_ONLN)`
             (neither of them changes it), so the limit stays that of the whole machine; what the 4 cores change is how many threads a helper starts by `available_parallelism`.
  graphics   H4: a process draws on the card when it holds a DRM render node open and maps no software driver (lavapipe, llvmpipe, swrast, softpipe).
  kernel     H5: VmHWM, VmPeak and VmSize of the root and its descendants, read once at the end.
  cap        G: `memory.events`, `memory.peak`, `memory.current` and `memory.swap.current` of the cgroup that holds the container, read about every poll (the cgroup is gone when the
             container is, so the last good read is what is kept).
"""
import os
import re
import time

import memsample

SYS_CPU = "/sys/devices/system/cpu"
SOFTWARE_DRIVERS = ("libvulkan_lvp", "lavapipe", "llvmpipe", "swrast", "softpipe")
HARDWARE_DRIVERS = ("libvulkan_radeon", "radeonsi", "libvulkan_intel", "iris_dri", "libnvidia", "libGLX_nvidia", "nouveau", "libgallium")


class CheckFailed(Exception):
    """A check of a run does not hold: the run is `failed` with this reason."""


# ---------------------------------------------------------------- cores


def read_text(path):
    try:
        with open(path, encoding="utf-8", errors="replace") as f:
            return f.read().strip()
    except OSError:
        return None


def online_cpus(sys_root=SYS_CPU):
    """The numbers of the online processors, from `online` (`0-27`, `0-3,8`)."""
    return sorted(expand(read_text(os.path.join(sys_root, "online")) or ""))


def expand(text):
    """The set of numbers of a list like `0-3,8,10-11`; empty for an empty text."""
    out = set()
    for part in text.replace(" ", "").split(","):
        if not part:
            continue
        lo, _, hi = part.partition("-")
        out |= set(range(int(lo), int(hi or lo) + 1))
    return out


def pick_cores(n, sys_root=SYS_CPU):
    """`n` logical processors that sit on `n` separate physical cores of the fastest kind (within 5 % of the highest `cpuinfo_max_freq`; all alike when the file is not there):
    the first logical processor of each core, lowest numbers first, as a list text `0,2,4,6`. `CheckFailed` when the machine has fewer such cores."""
    cores = {}
    for cpu in online_cpus(sys_root):
        d = os.path.join(sys_root, f"cpu{cpu}")
        key = (read_text(os.path.join(d, "topology", "physical_package_id")), read_text(os.path.join(d, "topology", "core_id")) or str(cpu))
        freq = int(read_text(os.path.join(d, "cpufreq", "cpuinfo_max_freq")) or 0)
        cores.setdefault(key, (cpu, freq))
    top = max((f for _, f in cores.values()), default=0)
    fast = sorted(c for c, f in cores.values() if f >= top * 0.95)
    if len(fast) < n:
        raise CheckFailed(f"the machine has {len(fast)} separate performance cores, {n} are needed")
    return ",".join(str(c) for c in fast[:n])


def pick_weak_cores(n, sys_root=SYS_CPU):
    """`n` logical processors on `n` separate physical cores of the slowest kind (the lowest `cpuinfo_max_freq`), the first of each core, as a list text; the stand-in
    for a weak computer. `CheckFailed` when the machine has no slower kind of core or too few of them."""
    cores = {}
    for cpu in online_cpus(sys_root):
        d = os.path.join(sys_root, f"cpu{cpu}")
        key = (read_text(os.path.join(d, "topology", "physical_package_id")), read_text(os.path.join(d, "topology", "core_id")) or str(cpu))
        cores.setdefault(key, (cpu, int(read_text(os.path.join(d, "cpufreq", "cpuinfo_max_freq")) or 0)))
    low = min((f for _, f in cores.values()), default=0)
    slow = sorted(c for c, f in cores.values() if f <= low * 1.05)
    if not low or len(slow) < n or len(slow) == len(cores):
        raise CheckFailed(f"the machine has no {n} separate efficiency cores")
    return ",".join(str(c) for c in slow[:n])


def allowed_list(fs, pid):
    """The set of processors a process may run on (`Cpus_allowed_list` of its status); None when it cannot be read."""
    text, _ = fs.read(pid, "status")
    for line in (text or "").splitlines():
        if line.startswith("Cpus_allowed_list:"):
            return expand(line.split(":", 1)[1])
    return None


def tree_of(fs, roots):
    """The pids of the roots and everything below them."""
    out, todo = [], list(roots)
    while todo:
        pid = todo.pop()
        if pid not in out:
            out.append(pid)
            todo += fs.children(pid)
    return out


def check_affinity(fs, roots, expected, again_s=0.5):
    """Every process of the tree below `roots` may run on exactly the processors of the list text `expected`, else `CheckFailed` naming the kinds. Returns how many were checked.
    A process is only counted as wrong when a second look `again_s` later still finds it wrong: a look can meet the `taskset` that starts the export before it has set the processors."""
    want, bad, n = expand(expected), [], 0
    for pid in tree_of(fs, roots):
        if fs.stat(pid)[0] is None:
            continue
        got = allowed_list(fs, pid)
        n += 1
        if got != want:
            time.sleep(again_s)
            if fs.stat(pid)[0] is None:
                continue  # it ended meanwhile
            got = allowed_list(fs, pid)
        if got != want:
            bad.append(f"{memsample.kind_of(fs.exe_name(pid), fs.cmdline0(pid))} {sorted(got) if got is not None else 'unreadable'}")
    if bad:
        raise CheckFailed(f"{len(bad)} of {n} processes do not run on exactly the cores {expected}: " + "; ".join(sorted(set(bad))[:6]))
    return n


# ---------------------------------------------------------------- the graphics card


def drm_nodes(fs, pid):
    """The DRM render nodes (`renderD128`) that a process holds open (names only)."""
    out = set()
    for fd in fs.fd_links(pid):
        m = re.fullmatch(r"/dev/dri/(renderD\d+|card\d+)", fd)
        if m:
            out.add(m.group(1))
    return sorted(out)


def renderer_of(fs, pid, sysfs="/sys/class/drm"):
    """(text for the record, drawing on the card?) for the process: the kernel driver of the node it holds open (`DRIVER=amdgpu` in the uevent of the node) and what drawing
    libraries it maps. Hardware needs a DRM node open and no software driver mapped; anything else is software. The text has no path."""
    maps, _ = fs.read(pid, "maps")
    names = {os.path.basename(line.split()[-1]) for line in (maps or "").splitlines() if line.split() and line.split()[-1].startswith("/")}
    soft = sorted({n for n in names for d in SOFTWARE_DRIVERS if d in n})
    hard = sorted({n.split(".so")[0] for n in names for d in HARDWARE_DRIVERS if d in n})
    nodes = drm_nodes(fs, pid)
    driver = None
    for node in nodes:
        for line in (read_text(os.path.join(sysfs, node, "device", "uevent")) or "").splitlines():
            if line.startswith("DRIVER="):
                driver = line.split("=", 1)[1]
    if nodes and not soft:
        return f"graphics card ({driver or 'driver unknown'}), node {nodes[0]}, libraries: {', '.join(hard) or 'none seen'}", True
    why = f"software drawing: libraries {', '.join(soft)}" if soft else "software drawing: no DRM render node is held open"
    return why, False


# ---------------------------------------------------------------- the kernel's peaks of a tree


def kernel_peaks(fs, roots):
    """{kind: {vmhwm_kb, vmpeak_kb, vmsize_max_kb, procs}} of every live process below `roots` at this moment (what the kernel remembers of each), like `Sampler.results`."""
    out = {}
    for pid in tree_of(fs, roots):
        vm, _ = fs.status(pid)
        if not vm:
            continue
        kind = memsample.kind_of(fs.exe_name(pid), fs.cmdline0(pid))
        k = out.setdefault(kind, {"vmhwm_kb": 0, "vmpeak_kb": 0, "vmsize_max_kb": 0, "procs": 0})
        k["vmhwm_kb"], k["vmpeak_kb"], k["vmsize_max_kb"], k["procs"] = max(k["vmhwm_kb"], vm.get("VmHWM", 0)), max(k["vmpeak_kb"], vm.get("VmPeak", 0)), max(k["vmsize_max_kb"], vm.get("VmSize", 0)), k["procs"] + 1
    return dict(sorted(out.items()))


# ---------------------------------------------------------------- the cap of a container


def cgroup_dir(init_pid, limit_bytes, proc="/proc", root="/sys/fs/cgroup"):
    """The cgroup directory whose `memory.max` is the cap: the one of the container's first process or its parent (the engine sets the limit on the scope, conmon puts the
    container below it). None when none can be read."""
    text = read_text(os.path.join(proc, str(init_pid), "cgroup")) or ""
    line = next((x for x in text.splitlines() if x.startswith("0::")), None)
    if not line:
        return None
    path = os.path.join(root, line[3:].lstrip("/"))
    for d in (path, os.path.dirname(path)):
        if read_text(os.path.join(d, "memory.max")) == str(limit_bytes):
            return d
    return None


def read_cgroup(d):
    """The cap's numbers: `memory.events` as a dict, `memory.peak`, `memory.current` and `memory.swap.current` in kB (None when a file is not there); None when the folder is gone."""
    events = read_text(os.path.join(d, "memory.events"))
    if events is None:
        return None
    out = {"events": {k: int(v) for k, v in (line.split() for line in events.splitlines() if len(line.split()) == 2)}}
    for name in ("peak", "current", "swap.current"):
        v = read_text(os.path.join(d, f"memory.{name}"))
        out[name.replace(".", "_") + "_kb"] = int(v) // 1024 if v and v.isdigit() else None
    return out


class CapWatch:
    """Reads the cap's cgroup at every `poll`, keeps the last good read and the first moment `oom_kill` was seen above 0 (the cgroup is gone when the container is). It is made as soon as the
    container runs and looks for the cgroup again at every poll until it is found: the counters are cumulative, so a process that the kernel ended before the first read is not lost."""

    def __init__(self, limit_mb, init_pid, proc="/proc", root="/sys/fs/cgroup"):
        self.limit_mb, self.init_pid, self.proc, self.root = limit_mb, init_pid, proc, root
        self.dir = cgroup_dir(init_pid, limit_mb * 1024 * 1024, proc, root)
        self.last, self.first_kill, self.reads, self.t_last, self.late = None, None, 0, None, False

    def poll(self, t):
        if self.dir is None:
            self.dir = cgroup_dir(self.init_pid, self.limit_mb * 1024 * 1024, self.proc, self.root)
        got = read_cgroup(self.dir) if self.dir else None
        if got is None:
            return
        first = self.reads == 0
        self.last, self.reads, self.t_last = got, self.reads + 1, t
        if self.first_kill is None and got["events"].get("oom_kill", 0) > 0:
            self.first_kill, self.late = t, first  # `late`: already there at the first read, so it happened before it (it is not lost, its time is)

    def killed(self):
        """Whether the kernel has ended a process of the cap's cgroup, as far as the last good read says."""
        return bool(self.last and self.last["events"].get("oom_kill", 0) > 0)

    def record(self):
        """The part of the record that is about the cgroup (empty facts are said as such: `readable` false)."""
        if not self.last:
            return {"readable": False, "why": "the cgroup of the container could not be found or read from here, so memory.events and memory.peak are not in the record"}
        e = self.last["events"]
        return {"readable": True, "memory_events": {k: e[k] for k in sorted(e)}, "memory_peak_kb": self.last["peak_kb"], "last_current_kb": self.last["current_kb"], "swap_current_kb": self.last["swap_current_kb"],
                "oom_kill": e.get("oom_kill", 0), "last_read_s": None if self.t_last is None else round(self.t_last, 1), "kill_seen_at_first_read": self.late}


# ---------------------------------------------------------------- the memory of the servers (DEV-220)


def _kb(text):
    return int(text) // 1024 if text and text.isdigit() else None


def container_memory(info, proc="/proc", root="/sys/fs/cgroup"):
    """{service, current_kb, peak_kb} of one container from `podman inspect` (its first process's cgroup: `memory.current` and `memory.peak`, kernel 5.19 or newer; the parent folder when the
    container's own has none). None values where the file is not readable. `peak` counts from the start of the container, so it includes its seeding."""
    pid = (info.get("State") or {}).get("Pid")
    line = next((x for x in (read_text(os.path.join(proc, str(pid), "cgroup")) or "").splitlines() if x.startswith("0::")), None)
    out = {"service": (info.get("Config", {}).get("Labels") or {}).get("com.docker.compose.service", "?"), "current_kb": None, "peak_kb": None}
    if not line:
        return out
    d = os.path.join(root, line[3:].lstrip("/"))
    for folder in (d, os.path.dirname(d)):
        cur, peak = _kb(read_text(os.path.join(folder, "memory.current"))), _kb(read_text(os.path.join(folder, "memory.peak")))
        if cur is not None:
            return {**out, "current_kb": cur, "peak_kb": peak}
    return out


def server_memory(run, podman, project, proc="/proc", root="/sys/fs/cgroup"):
    """The real memory of the containers of one stack copy (found by the compose project label of OUR copy, read only): {"containers": {service: {current_kb, peak_kb}}, "current_kb", "peak_kb"}
    (the sums). Read once at the end of a run, never in the sampler's loop. Empty when nothing can be read."""
    import json

    rc, out, _ = run([podman, "ps", "--filter", f"label=com.docker.compose.project={project}", "--format", "{{.Names}}"])
    names = out.split() if rc == 0 else []
    containers = {}
    for name in names:
        rc, text, _ = run([podman, "inspect", "--type", "container", name])
        try:
            info = json.loads(text)[0]
        except (ValueError, IndexError):
            continue
        m = container_memory(info, proc, root)
        containers[f"{m['service']}"] = {"current_kb": m["current_kb"], "peak_kb": m["peak_kb"]}
    cur = [c["current_kb"] for c in containers.values() if c["current_kb"] is not None]
    peak = [c["peak_kb"] for c in containers.values() if c["peak_kb"] is not None]
    return {"containers": containers, "current_kb": sum(cur) if cur else None, "peak_kb": sum(peak) if peak else None}
