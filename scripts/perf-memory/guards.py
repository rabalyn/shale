"""The guards of the memory harness (#1448, DEV-202): when it refuses to start, and checks again before every single run.

A run is refused while a build or a test run is going on (the test lock and the build slots of scripts/test-lock.sh, and
cargo, rustc or cargo-nextest seen by name in /proc/*/comm, read only), while less than `min_free_gb` are free where the run
folder is, and while MemAvailable is less than the point needs. Another Shale that is running is named in the message (its comm
only: nothing else of it is looked at). `gather` reads the facts, `evaluate` turns them into reasons, so a test fakes the facts.
"""
import os
import subprocess

BUILD_NAMES = ("cargo", "rustc", "cargo-nextest")


def comms(proc="/proc"):
    """The `comm` of every process: [(pid, name)]. Nothing else of a process is read."""
    out = []
    try:
        names = os.listdir(proc)
    except OSError:
        return out
    for n in names:
        if n.isdigit():
            try:
                with open(f"{proc}/{n}/comm") as f:
                    out.append((int(n), f.read().strip()))
            except OSError:
                pass
    return out


def builders(proc="/proc"):
    """The names of the build processes that are running, sorted (cargo, rustc, cargo-nextest)."""
    return sorted({name for _, name in comms(proc) if name in BUILD_NAMES})


def other_shales(proc="/proc", own=()):
    """How many processes called `shale` run that are not in `own` (the pids the harness started)."""
    return len([p for p, name in comms(proc) if name == "shale" and p not in set(own)])


def lock_state(script):
    """(the state of the test lock: yes | no | ?, the number of build slots in use or ?) from scripts/test-lock.sh."""
    def ask(word):
        try:
            return subprocess.run([script, word], capture_output=True, text=True, timeout=20).stdout.strip() or "?"
        except (OSError, subprocess.SubprocessError):
            return "?"

    return ask("probe"), ask("slots")


def free_gb(path):
    st = os.statvfs(path)
    return st.f_bavail * st.f_frsize / 1e9


def least_free_gb(run_dir, extra=()):
    """The free space where the run folder is and where each of `extra` is: the least of them (a folder that cannot be read is left out)."""
    out = [free_gb(run_dir)]
    for path in extra:
        try:
            out.append(free_gb(path))
        except OSError:
            pass
    return min(out)


def mem_available_mb(meminfo="/proc/meminfo"):
    with open(meminfo) as f:
        for line in f:
            if line.startswith("MemAvailable:"):
                return int(line.split()[1]) // 1024
    return 0


def largest_programs(n=5, proc="/proc"):
    """The `n` programs that hold the most memory now, "name SIZE MB" (the name the kernel has, never a command line): what a `void` run of a short machine says (DEV-230)."""
    found = []
    for pid in os.listdir(proc):
        if not pid.isdigit():
            continue
        try:
            with open(os.path.join(proc, pid, "status")) as f:
                fields = dict(line.split(":", 1) for line in f if ":" in line)
            found.append((int(fields["VmRSS"].split()[0]) // 1024, fields["Name"].strip()))
        except (OSError, KeyError, ValueError, IndexError):
            continue
    return [f"{name} {mb} MB" for mb, name in sorted(found, reverse=True)[:n]]


def psi_memory(path="/proc/pressure/memory"):
    """`some avg10` of the memory pressure (percent of time some task waited for memory), or 0.0 when the file is not there."""
    try:
        with open(path) as f:
            for line in f:
                if line.startswith("some"):
                    return float(dict(w.split("=") for w in line.split()[1:])["avg10"])
    except (OSError, ValueError, KeyError):
        pass
    return 0.0


def gather(run_dir, lock_script, proc="/proc", own=(), meminfo="/proc/meminfo", extra=()):
    """The facts `evaluate` needs, read now. `extra`: more folders whose free space counts (podman's own storage, where the stacks' volumes are): the least of them is the free space."""
    lock, slots = lock_state(lock_script)
    return {"builders": builders(proc), "lock": lock, "slots": slots, "free_gb": least_free_gb(run_dir, extra), "mem_mb": mem_available_mb(meminfo), "other_shales": other_shales(proc, own), "psi": psi_memory()}


def quick(run_dir, proc="/proc", extra=()):
    """The cheap facts for the check during a run (about every 5 s): disk, memory, memory pressure, build programs."""
    return {"free_gb": least_free_gb(run_dir, extra), "mem_mb": mem_available_mb(), "psi": psi_memory(), "builders": builders(proc)}


def classify(facts, min_free_gb, need_mem_mb, own_lock_held=False):
    """The reasons not to run, by kind: `busy` (a build or test run), `disk`, `memory`. Empty lists: go."""
    why = {"busy": [], "disk": [], "memory": []}
    if facts["builders"]:
        why["busy"].append(f"a build or test program is running ({', '.join(facts['builders'])})")
    if facts["lock"] == "yes" and not own_lock_held:
        why["busy"].append("the machine's test lock is held (a test run is going on)")
    if facts["slots"] not in ("0", 0, "?"):
        why["busy"].append(f"{facts['slots']} build slot(s) are in use")
    if facts["free_gb"] < min_free_gb:
        why["disk"].append(f"only {facts['free_gb']:.1f} GB are free where the run folder is, {min_free_gb} GB are needed")
    if facts["mem_mb"] < need_mem_mb:
        extra = f" (another shale process is running: {facts['other_shales']})" if facts["other_shales"] else ""
        why["memory"].append(f"MemAvailable is {facts['mem_mb']} MB, this point needs {need_mem_mb} MB{extra}")
    return why


def evaluate(facts, min_free_gb, need_mem_mb, own_lock_held=False):
    """The reasons not to run (empty: go). `own_lock_held`: the harness holds the test lock itself, so a held lock is not a reason."""
    return [r for rs in classify(facts, min_free_gb, need_mem_mb, own_lock_held).values() for r in rs]


def during(facts, lim):
    """While a run goes on: (kind, reason) when the run must end, else None. `disk` stops the whole stage; `memory` fails only this point
    (MemAvailable below `mem_floor_mb`, or the memory pressure above `psi_some_avg10_max`): the rest of the machine must stay usable."""
    if facts["free_gb"] < lim["min_free_gb"]:
        return "disk", f"only {facts['free_gb']:.1f} GB are free where the run folder is, {lim['min_free_gb']} GB are the limit"
    if facts["mem_mb"] < lim["mem_floor_mb"] or facts["psi"] > lim["psi_some_avg10_max"]:
        return "memory", f"memory of the machine became tight (MemAvailable {facts['mem_mb']} MB, pressure {facts['psi']:.1f})"
    return None


def inhibit_cmd(why, who="shale-memory-harness"):
    return ["systemd-inhibit", "--what=sleep:idle", "--mode=block", f"--who={who}", f"--why={why}"]


def sleep_lock(why="Shale memory measurement", who="shale-memory-harness"):
    """The sleep lock: a child that holds it for as long as its input is open, so it is gone when this process ends, however it ends."""
    return subprocess.Popen(inhibit_cmd(why, who) + ["cat"], stdin=subprocess.PIPE, stdout=subprocess.DEVNULL)
