"""The pure parts of the speed baseline (#1668, DEV-237): frame and input numbers, the CPU split, memory, the start's quiet point. Everything takes made-up data in a test."""
import statistics

FRAME_LIMITS_MS = (16.7, 33.0, 100.0)


class ScenarioFailed(Exception):
    """A scenario did not do what it says it does: the run is failed, no number of it counts."""


def require(cond, why):
    if not cond:
        raise ScenarioFailed(why)


def pct(xs, q):
    xs = sorted(xs)
    return xs[min(len(xs) - 1, int(round(q * (len(xs) - 1))))] if xs else None


def dist(xs):
    """n, p50, p95, max (ms) and how many are above each of FRAME_LIMITS_MS; None without values."""
    if not xs:
        return None
    return {"n": len(xs), "p50": round(statistics.median(xs), 2), "p95": round(pct(xs, 0.95), 2), "max": round(max(xs), 2), **{f"over_{lim:g}": sum(1 for x in xs if x > lim) for lim in FRAME_LIMITS_MS}}


def inputs_of(sends):
    """The sends of xrig that are input: keys, clicks and wheel steps."""
    return [t for t, s in sends if s.split(" ", 1)[0] in ("K", "C", "W")]


def input_latencies(sends, frames, limit_ns=5_000_000_000):
    """Per input: ms from the send to the end of the first frame that starts after it, and the number with no such frame within `limit_ns`."""
    import bisect

    starts = [f[0] for f in frames]
    out, missed = [], 0
    for t in inputs_of(sends):
        i = bisect.bisect_left(starts, t)
        if i >= len(frames) or frames[i][0] - t > limit_ns:
            missed += 1
        else:
            out.append((frames[i][1] - t) / 1e6)
    return out, missed


def intervals(sends, frames, after_ns=1_000_000_000):
    """ms between the starts of consecutive frames while input is steady: from the first input to `after_ns` after the last one; every frame without any input."""
    ts = inputs_of(sends)
    sel = [f[0] for f in frames if not ts or ts[0] <= f[0] <= ts[-1] + after_ns]
    return [(b - a) / 1e6 for a, b in zip(sel, sel[1:])]


def results_settled_s(marks, last_key_ns):
    """Seconds from the last key to the last frame in which the watched region changed; 0 when it did not change after it."""
    prev, last = None, last_key_ns
    for t, bands in marks:
        if prev is not None and bands != prev and t > last_key_ns:
            last = t
        prev = bands
    return round((last - last_key_ns) / 1e9, 3)


def bands_alike(a, b):
    """The share of the 32 bands of two signatures that are the same."""
    return sum(x == y for x, y in zip(a, b)) / max(1, len(a))


def shown_at(marks, final, share=0.9):
    """The time of the first frame whose region is at least `share` like the final one, or None."""
    return next((t for t, b in marks if bands_alike(b, final) >= share), None)


def quiet_at(cpu, t0_ns, window=8, busy_ms=500):
    """Seconds after `t0_ns` from which `window` seconds of processor time are flat (the rule of Run.settle: max <= 2 * min + 15 ms per second), and no second above `busy_ms` (a steady full load is not quiet), or None.
    `cpu` is the sampler's series [(monotonic ns, run ns summed)]."""
    secs, k = [], 0
    last = next((c for t, c in cpu if t >= t0_ns), None)
    for t, c in cpu:
        if t - t0_ns >= (k + 1) * 1e9:
            secs.append((c - last) / 1e6)
            last, k = c, k + 1
    for i in range(len(secs) - window + 1):
        w = secs[i : i + window]
        if max(w) <= min(2 * min(w) + 15, busy_ms):
            return i
    return None


def thread_split(a, b, main_tid):
    """Processor ms between two snapshots of measure.snapshot, split: Shale's own threads (the main thread apart), the software renderer's `llvmpipe-*`
    threads, and how many of those there are. A thread that ended between the two is not counted."""
    out = {"main_ms": 0.0, "shale_ms": 0.0, "renderer_ms": 0.0}
    renderers = 0
    for tid, x in b["threads"].items():
        ms = (x["run_ns"] - a["threads"].get(tid, {}).get("run_ns", 0)) / 1e6
        if x["name"].startswith("llvmpipe"):
            out["renderer_ms"] += ms
            renderers += 1
        else:
            out["shale_ms"] += ms
            if tid == main_tid:
                out["main_ms"] = ms
    return {**{k: round(v, 2) for k, v in out.items()}, "renderer_threads": renderers}


def child_ticks(fs, root_pid):
    """{(pid, start): ticks} of every process below `root_pid` that lives now (`fs` is memsample.ProcFS)."""
    out, todo = {}, list(fs.children(root_pid))
    while todo:
        pid = todo.pop()
        st, _ = fs.stat(pid)
        if st:
            out[(pid, st["start"])] = st["ticks"]
            todo += fs.children(pid)
    return out


def children_ms(before, after, reaped_ms, tick_hz):
    """The CPU of the child programs in a phase: what the ones still living used since its start, plus what Shale reaped in it less what those had used before it."""
    living = sum((t - before.get(k, 0)) * 1000.0 / tick_hz for k, t in after.items())
    earlier = sum(t * 1000.0 / tick_hz for k, t in before.items() if k not in after)
    return round(living + max(0.0, reaped_ms - earlier), 2)


def sync_changes(tips, first_ns, last_ns):
    """The times at which the remote's tip changed between the first and the last key. `tips`: [(monotonic ns, tip)]."""
    return [t for (_, a), (t, b) in zip(tips, tips[1:]) if a != b and first_ns <= t <= last_ns]


def signatures_differ(a, b, bands=2):
    """Whether at least `bands` of the 32 horizontal bands differ (one band alone may be the cursor blinking)."""
    return sum(x != y for x, y in zip(a, b)) >= bands


def memory_summary(series, root_kind, kernel_peaks):
    """Peak and end memory (PSS, kB) as total, Shale and children, and the kernel's VmHWM per kind, from memsample's series. None without a readable sample."""
    rows = [r for r in series if r["total"] is not None]
    if not rows:
        return None

    def split(r):
        own = r["kinds"].get(root_kind, 0)
        return {"total_kb": r["total"], "shale_kb": own, "children_kb": r["total"] - own}

    return {"peak": split(max(rows, key=lambda r: r["total"])), "end": split(rows[-1]), "vmhwm_kb": {k: v["vmhwm_kb"] for k, v in kernel_peaks.items()}}


def phase_memory(series, t_first, offset, t0_ns, t1_ns):
    """Peak and last total PSS (MB) of memsample's samples inside a phase. A row's `t` counts from `t_first` on CLOCK_BOOTTIME, `offset` is that clock minus the monotonic one of the phases."""
    totals = [r["total"] for r in series if r["total"] is not None and t0_ns / 1e9 <= t_first + r["t"] - offset <= t1_ns / 1e9]
    return {"peak_mb": round(max(totals) / 1024, 1), "settled_mb": round(totals[-1] / 1024, 1)} if totals else {"peak_mb": None, "settled_mb": None}


def action_record(phase, memory, frame):
    """The numbers of one action of a case of the links table (DEV-238)."""
    cpu = phase.get("cpu", {})
    out = {"wall_s": phase["wall_s"], **memory, "cpu_s": round(sum(cpu.get(k, 0) for k in ("shale_ms", "renderer_ms", "children_ms")) / 1000, 3), "shale_cpu_s": round(cpu.get("shale_ms", 0) / 1000, 3),
           "input_ms": dist(phase.get("input_ms", [])), "inputs_missed": phase.get("inputs_missed", 0), "frame_interval_ms": dist(phase.get("interval_ms", [])), "frame": frame}
    out.update({k: phase[k] for k in ("enter_to_frame_ms", "lists_filled_s", "rename_s") if k in phase})
    return out


def summarise(phases):
    """One run's numbers over its measured phases: input to frame, frame intervals, CPU split, wall time."""
    lat = [x for p in phases for x in p.get("input_ms", [])]
    itv = [x for p in phases for x in p.get("interval_ms", [])]
    cpu = {k: round(sum(p.get("cpu", {}).get(k, 0) for p in phases), 2) for k in ("main_ms", "shale_ms", "renderer_ms", "children_ms")}
    cpu["renderer_threads"] = max((p.get("cpu", {}).get("renderer_threads", 0) for p in phases), default=0)
    return {"input_ms": dist(lat), "inputs_missed": sum(p.get("inputs_missed", 0) for p in phases), "frame_interval_ms": dist(itv), "cpu": cpu, "wall_s": round(sum(p.get("wall_s", 0) for p in phases), 1)}
