#!/usr/bin/env python3
"""The window rig (#1104, DEV-127): runs a shale binary on a COPY of a vault in a private display and measures it from
outside, so it works unchanged with old versions. Python 3 standard library only, plus `xrig` (xrig.c, built here with cc).

    measure.py run --binary shale --vault DIR --out OUT.json --scenario idle-focused|idle-unfocused|idle-hidden|idle-nonote|
                   type-short|type-long|type-ticket|nav-notes|nav-scroll|nav-views ... [--display xvfb|kwin] [--seconds 180]
    measure.py selftest               checks the pure parts (keys, frames, parsing); needs no display
    measure.py summarize OUT.json...  prints one line per result

Never touches the user's desktop or profile: a new HOME and XDG_CONFIG/DATA/CACHE/STATE/RUNTIME folders below a run
folder, a private D-Bus daemon, a private display (Xvfb, or kwin_wayland --virtual with its Xwayland, own socket), no
ssh-agent, WAYLAND_DISPLAY unset for the program, and (when `unshare -rn` works) no network. Everything it starts is
stopped by process ID at the end (never by name).

What is measured, all from outside the program:
  * CPU: /proc/PID/task/*/schedstat (run time in ns, summed over the threads) every 20 ms, and per thread name at the
    start and end of a phase; instructions, task-clock and context switches with `perf stat -p PID` (user instructions);
    voluntary context switches (wakeups) from /proc/PID/task/*/status; child processes seen by polling /proc.
  * Frames: XDamage events of the window (xrig), grouped into one frame when they are less than 4 ms apart. A frame
    the program presents damages the window; `damage_check` compares the count with the program's own swap count when
    the rig can see one (see docs/perf/README.md for what was checked).
  * Key to painted frame: xrig sends a key with XTest and logs its time and every damage, on one clock.
"""
import argparse
import json
import mmap
import os
import re
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile
import threading
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.path.insert(1, os.path.join(os.path.dirname(HERE), "perf-memory"))  # memsample, checks: the memory harness's reading of /proc (stdlib only, they import nothing of this folder)
import checks  # noqa: E402
import framelog  # noqa: E402
import gitlocal  # noqa: E402
import memsample  # noqa: E402
import metrics  # noqa: E402

quiet_at = metrics.quiet_at
WINDOW = "1360x840"  # the window the scenarios' click positions are made for
TICK = os.sysconf("SC_CLK_TCK")
FRAME_GAP_NS = 4_000_000

# ---------------------------------------------------------------- the text that is typed (natural German)

TEXT = (
    "Heute habe ich die Übersicht für das Projekt geprüft. Die Größe der Dateien ist in Ordnung, aber die Änderungen vom "
    "Wochenende fehlen noch! Müssen wir den Server neu starten? Ich glaube nicht, denn die Verbindung steht seit gestern "
    "wieder.\nNächste Schritte: Rückmeldung vom Kunden einholen, Rechnung schreiben, Termin für Donnerstag festlegen. "
    "Außerdem sollte jemand die Datensicherung kontrollieren (Jürgen hat das zuletzt gemacht).\nSchöne Grüße und bis morgen."
)

SPECIAL = {"\n": 0xFF0D, " ": 0x20, "\t": 0xFF09}


def keysym(ch):
    """The X keysym of a character of TEXT (Latin-1 characters have their code point as keysym)."""
    if ch in SPECIAL:
        return SPECIAL[ch]
    return ord(ch)


def type_script(text, rate, t0_ms=0, jitter=0.0, seed=1):
    """Script lines for xrig: one `K` per character, `rate` keys per second (a fixed rhythm: a measurement must repeat)."""
    import random

    r = random.Random(seed)
    out, t = [], float(t0_ms)
    step = 1000.0 / rate
    for ch in text:
        out.append(f"{int(t)} K {keysym(ch):x} 0")
        t += step * (1 + (r.uniform(-jitter, jitter) if jitter else 0))
    return out, int(t)


# ---------------------------------------------------------------- frames from damage events


def parse_log(path):
    """The events of an xrig log: sends [(ns, text)], damage [(ns, x, y, w, h)], window geometry."""
    sends, dmg, win = [], [], None
    with open(path) as f:
        for line in f:
            p = line.split()
            if not p:
                continue
            if p[0] == "S":
                sends.append((int(p[1]), " ".join(p[2:])))
            elif p[0] == "D":
                dmg.append((int(p[1]), *map(int, p[2:6])))
            elif p[0] == "W":
                win = tuple(map(int, p[2:7]))
    return sends, dmg, win


def frames_of(dmg, gap=FRAME_GAP_NS):
    """Damage events grouped into frames: [(first_ns, last_ns, n_events)]."""
    out = []
    for d in dmg:
        t = d[0]
        if out and t - out[-1][1] < gap:
            out[-1][1] = t
            out[-1][2] += 1
        else:
            out.append([t, t, 1])
    return [tuple(x) for x in out]


def pct(xs, q):
    if not xs:
        return None
    xs = sorted(xs)
    return xs[min(len(xs) - 1, int(round(q * (len(xs) - 1))))]


def key_latencies(sends, frames, settle_ns=60_000_000):
    """For each key: ms from the send to the end of the first frame that starts after it (the first painted frame), and
    to the last frame within settle_ns after that (the frames of one key may be two: the second draws what the first
    asked for). Keys whose frame is not seen within 500 ms are counted as missed."""
    keys = [t for t, s in sends if s.startswith("K ")]
    first, settled, missed = [], [], 0
    starts = [f[0] for f in frames]
    import bisect

    for t in keys:
        i = bisect.bisect_left(starts, t)
        if i >= len(frames) or frames[i][0] - t > 500_000_000:
            missed += 1
            continue
        first.append((frames[i][1] - t) / 1e6)
        j = i
        while j + 1 < len(frames) and frames[j + 1][0] - frames[j][1] < settle_ns:
            j += 1
        settled.append((frames[j][1] - t) / 1e6)
    return {"keys": len(keys), "missed": missed, "first_ms": stats(first), "settled_ms": stats(settled)}


def stats(xs):
    if not xs:
        return None
    return {"n": len(xs), "median": round(statistics.median(xs), 2), "p95": round(pct(xs, 0.95), 2), "max": round(max(xs), 2), "mean": round(statistics.fmean(xs), 2)}


# ---------------------------------------------------------------- /proc sampling


def read(path):
    try:
        with open(path) as f:
            return f.read()
    except OSError:
        return None


def threads(pid):
    try:
        return [int(t) for t in os.listdir(f"/proc/{pid}/task")]
    except OSError:
        return []


def snapshot(pid):
    """Per thread: name, user and system ticks, run ns, wait ns, timeslices, voluntary and involuntary switches."""
    out = {}
    for tid in threads(pid):
        st = read(f"/proc/{pid}/task/{tid}/stat")
        sc = read(f"/proc/{pid}/task/{tid}/schedstat")
        ss = read(f"/proc/{pid}/task/{tid}/status")
        if not st or not sc or not ss:
            continue
        name = st[st.index("(") + 1 : st.rindex(")")]
        f = st[st.rindex(")") + 2 :].split()
        run, wait, slices = map(int, sc.split())
        vol = int(re.search(r"^voluntary_ctxt_switches:\s+(\d+)", ss, re.M).group(1))
        inv = int(re.search(r"^nonvoluntary_ctxt_switches:\s+(\d+)", ss, re.M).group(1))
        out[tid] = {"name": name, "utime": int(f[11]), "stime": int(f[12]), "run_ns": run, "wait_ns": wait, "slices": slices, "vol": vol, "inv": inv}
    st = read(f"/proc/{pid}/stat")
    f = st[st.rindex(")") + 2 :].split() if st else []
    return {"pid": pid, "threads": out, "cutime": int(f[13]) if f else 0, "cstime": int(f[14]) if f else 0, "rss_kb": int(re.search(r"VmRSS:\s+(\d+)", read(f"/proc/{pid}/status") or "VmRSS: 0").group(1))}


def diff_snap(a, b):
    """The cost between two snapshots: totals and per thread name (threads that ended in between are not counted:
    `gone` says how many)."""
    tot = {"run_ms": 0.0, "wait_ms": 0.0, "slices": 0, "vol": 0, "inv": 0, "user_ms": 0.0, "sys_ms": 0.0}
    by = {}
    gone = 0
    for tid, x in b["threads"].items():
        y = a["threads"].get(tid)
        if y is None:
            y = {k: 0 for k in x if k != "name"}
        d = {"run_ms": (x["run_ns"] - y["run_ns"]) / 1e6, "slices": x["slices"] - y["slices"], "vol": x["vol"] - y["vol"], "inv": x["inv"] - y["inv"]}
        d["user_ms"] = (x["utime"] - y["utime"]) * 1000.0 / TICK
        d["sys_ms"] = (x["stime"] - y["stime"]) * 1000.0 / TICK
        d["wait_ms"] = (x["wait_ns"] - y["wait_ns"]) / 1e6
        for k, v in d.items():
            tot[k] += v
        n = re.sub(r"\d+$", "#", x["name"])
        e = by.setdefault(n, {"run_ms": 0.0, "slices": 0, "vol": 0, "threads": 0})
        e["run_ms"] += d["run_ms"]
        e["slices"] += d["slices"]
        e["vol"] += d["vol"]
        e["threads"] += 1
    gone = len([t for t in a["threads"] if t not in b["threads"]])
    for v in tot:
        tot[v] = round(tot[v], 2)
    for e in by.values():
        e["run_ms"] = round(e["run_ms"], 2)
    pid = b.get("pid")
    if pid in b["threads"]:
        x, y = b["threads"][pid], a["threads"].get(pid, {"run_ns": 0, "slices": 0, "vol": 0})
        tot["main_run_ms"] = round((x["run_ns"] - y["run_ns"]) / 1e6, 2)  # the thread that is the process (the window's thread)
        tot["main_name"] = x["name"]
    tot["gone_threads"] = gone
    tot["children_cpu_ms"] = round((b["cutime"] + b["cstime"] - a["cutime"] - a["cstime"]) * 1000.0 / TICK, 2)
    return {"total": tot, "by_thread": dict(sorted(by.items(), key=lambda kv: -kv[1]["run_ms"]))}


class Sampler(threading.Thread):
    """Every `period` s: the summed run time of all threads (ns) and the processes below the program (a poll: a child
    that lives for less than one period can be missed, so `children` is a lower bound)."""

    def __init__(self, pid, period=0.02):
        super().__init__(daemon=True)
        self.pid, self.period, self.stop_ev = pid, period, threading.Event()
        self.cpu = []  # (monotonic ns, run_ns summed)
        self.children = {}  # pid -> (first seen ns, cmdline)

    def run(self):
        nxt = time.monotonic()
        while not self.stop_ev.is_set():
            tot = 0
            for tid in threads(self.pid):
                sc = read(f"/proc/{self.pid}/task/{tid}/schedstat")
                if sc:
                    tot += int(sc.split()[0])
                kids = read(f"/proc/{self.pid}/task/{tid}/children")
                for k in (kids or "").split():
                    k = int(k)
                    if k not in self.children:
                        cl = (read(f"/proc/{k}/cmdline") or "").replace("\0", " ").strip()
                        self.children[k] = (time.monotonic_ns(), cl or (read(f"/proc/{k}/comm") or "?").strip())
            self.cpu.append((time.monotonic_ns(), tot))
            nxt += self.period
            d = nxt - time.monotonic()
            if d > 0:
                time.sleep(d)
            else:
                nxt = time.monotonic()

    def stop(self):
        self.stop_ev.set()
        self.join()


def busy_after(cpu, t_ns, window_ns=100_000_000, thresh_ms=1.0):
    """How long after t_ns (monotonic) the program kept using CPU: the end of the last 100 ms window that holds more than
    `thresh_ms` of run time, in seconds, and the CPU used from t_ns to then (ms). A tail ends when it is quiet."""
    pts = [(t, c) for t, c in cpu if t >= t_ns]
    if len(pts) < 3:
        return {"tail_s": None, "tail_cpu_ms": None}
    last = 0
    i = 0
    for j in range(len(pts)):
        while pts[j][0] - pts[i][0] > window_ns:
            i += 1
        if (pts[j][1] - pts[i][1]) / 1e6 > thresh_ms:
            last = pts[j][0]
    return {"tail_s": round((last - t_ns) / 1e9, 2) if last else 0.0, "tail_cpu_ms": round((pts[-1][1] - pts[0][1]) / 1e6, 1)}


def size_of(parsed):
    """`WxH` of the window in what `parse_log` returns (sends, damage, (x, y, w, h, t0)); None when the log has no window line."""
    win = parsed[2] if parsed else None
    return f"{win[2]}x{win[3]}" if win else None


def parse_marks(path):
    """The signatures and window events of an xrig log: `H` (asked for in a script), `I` (after a frame) as (kind, ns, [32 hashes]), and `V` (the window is there)."""
    out = []
    with open(path) as f:
        for line in f:
            p = line.split()
            if p and p[0] in ("H", "I", "V"):
                out.append((p[0], int(p[1]), p[2:]))
    return out


def marks_of(marks, kind):
    return [(t, b) for k, t, b in marks if k == kind]


def size_problem(start, end, intended):
    """Why a run's window makes it void (DEV-235, DEV-127), or None."""
    for when, size in (("start", start), ("end", end)):
        if size != intended:
            return f"the window at the {when} of the run was {size or 'unreadable'} instead of {intended}"
    return None


# ---------------------------------------------------------------- the private environment

_crtcs = None


def has_crtcs():
    """Whether this Xvfb knows `-crtcs` (26.1 does; an older one reports the monitor as large as the screen by itself)."""
    global _crtcs
    if _crtcs is None:
        try:
            r = subprocess.run(["Xvfb", "-help"], capture_output=True, text=True, timeout=30)
            _crtcs = "-crtcs" in r.stdout + r.stderr
        except (OSError, subprocess.SubprocessError):
            _crtcs = False
    return _crtcs


def with_monitor(argv, geometry, crtcs):
    """Xvfb's argv with a monitor as large as its screen: Xvfb 26.1 reports 1280x1024 whatever the screen is and Shale shrinks its window to it (#1649)."""
    if argv and argv[0] == "Xvfb" and crtcs and "-crtcs" not in argv:
        w, h = geometry
        return [*argv, "-crtcs", f"1@{w}x{h}"]
    return argv


class Rig:
    def __init__(self, display_mode, workdir, cores=None, net=True, geometry=(1600, 1000), gpu=True, keep=False):
        self.mode, self.dir, self.cores, self.geometry, self.keep = display_mode, workdir, cores, geometry, keep
        self.procs = []  # (Popen, name): stopped by PID at the end
        self.net = net
        self.home = os.path.join(workdir, "home")
        self.env = {}
        for d in ("home", "config", "data", "cache", "state", "runtime", "tmp"):
            os.makedirs(os.path.join(workdir, d), mode=0o700, exist_ok=True)
        os.chmod(os.path.join(workdir, "runtime"), 0o700)

    def p(self, d):
        return os.path.join(self.dir, d)

    def base_env(self):
        e = {
            "PATH": "/usr/local/bin:/usr/bin:/bin",
            "HOME": self.home,
            "XDG_CONFIG_HOME": self.p("config"),
            "XDG_DATA_HOME": self.p("data"),
            "XDG_CACHE_HOME": self.p("cache"),
            "XDG_STATE_HOME": self.p("state"),
            "XDG_RUNTIME_DIR": self.p("runtime"),
            "TMPDIR": self.p("tmp"),
            "LANG": "de_DE.UTF-8" if os.path.exists("/usr/lib/locale/de_DE.utf8") else "C.UTF-8",
            "XDG_SESSION_TYPE": "x11",
        }
        return e

    def spawn(self, argv, env, name, log=None, **kw):
        argv = with_monitor(argv, self.geometry, argv[:1] == ["Xvfb"] and has_crtcs())
        out = open(log or os.path.join(self.dir, f"{name}.log"), "wb")
        pr = subprocess.Popen(argv, env=env, stdout=out, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, start_new_session=True, **kw)
        self.procs.append((pr, name))
        return pr

    def start_bus(self):
        e = self.base_env()
        pr = subprocess.Popen(["dbus-daemon", "--session", "--nofork", "--print-address=1", f"--address=unix:path={self.p('runtime')}/bus"], env=e, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, stdin=subprocess.DEVNULL, start_new_session=True)
        self.procs.append((pr, "dbus"))
        self.bus = pr.stdout.readline().decode().strip()
        self.env["DBUS_SESSION_BUS_ADDRESS"] = self.bus

    def start_display(self):
        w, h = self.geometry
        e = self.base_env()
        num = 90 + (os.getpid() % 9) * 7 + int(time.time()) % 7
        while os.path.exists(f"/tmp/.X11-unix/X{num}") or os.path.exists(f"/tmp/.X{num}-lock"):
            num += 1
        if self.mode == "xvfb":
            pr = self.spawn(["Xvfb", f":{num}", "-screen", "0", f"{w}x{h}x24", "-nolisten", "tcp", "+extension", "GLX", "+extension", "DAMAGE", "-ac"], e, "xvfb")
            self.display = f":{num}"
            for _ in range(100):
                if os.path.exists(f"/tmp/.X11-unix/X{num}"):
                    break
                time.sleep(0.1)
            self.x_env = {"DISPLAY": self.display}
            self.gpu = False
        else:
            e.update({"QT_QPA_PLATFORM": "offscreen"})
            e.update(self.env)
            e["XKB_DEFAULT_LAYOUT"] = "de"
            marker = self.p("display.txt")
            app = self.p("kwin-app.sh")
            with open(app, "w") as f:
                f.write(f'#!/bin/sh\necho "$DISPLAY" > {marker}.tmp\necho "$XAUTHORITY" >> {marker}.tmp\nmv {marker}.tmp {marker}\nexec sleep 1000000\n')
            os.chmod(app, 0o755)
            self.spawn(["kwin_wayland", "--virtual", "--xwayland", "--no-lockscreen", "--socket", "perfwl", "--width", str(w), "--height", str(h), app], e, "kwin")
            for _ in range(300):
                if os.path.exists(marker):
                    break
                time.sleep(0.1)
            lines = open(marker).read().split("\n")
            self.display = lines[0].strip()
            self.x_env = {"DISPLAY": self.display}
            if len(lines) > 1 and lines[1].strip():
                self.x_env["XAUTHORITY"] = lines[1].strip()
            self.gpu = True

    def app_env(self, extra=None):
        e = self.base_env()
        e.update(self.env)
        e.update(self.x_env)
        if self.mode == "xvfb":
            e["LIBGL_ALWAYS_SOFTWARE"] = "1"
            e["WGPU_BACKEND"] = "gl"  # no lavapipe here and no DRI3 on Xvfb: wgpu draws through Mesa's software GL
        e.update(extra or {})
        return e

    def wrap(self, argv):
        w = []
        if self.cores:
            w += ["taskset", "-c", self.cores]
        if self.net and unshare_works():
            w += ["unshare", "-rn"]
        return w + argv

    def stop_all(self):
        """By process ID only: the children of each started group first (they are in their own session), then the group."""
        for pr, name in reversed(self.procs):
            if pr.poll() is None:
                try:
                    os.killpg(pr.pid, signal.SIGTERM)
                except OSError:
                    pass
        t = time.time() + 5
        for pr, name in self.procs:
            while pr.poll() is None and time.time() < t:
                time.sleep(0.05)
            if pr.poll() is None:
                try:
                    os.killpg(pr.pid, signal.SIGKILL)
                except OSError:
                    pass


_unshare = None


def unshare_works():
    global _unshare
    if _unshare is None:
        try:
            _unshare = subprocess.run(["unshare", "-rn", "true"], capture_output=True, timeout=10).returncode == 0
        except Exception:
            _unshare = False
    return _unshare


def build_xrig():
    out = os.environ.get("XRIG") or os.path.join(tempfile.gettempdir(), "xrig-" + str(os.getuid()))
    src = os.path.join(HERE, "xrig.c")
    if not os.path.exists(out) or os.path.getmtime(out) < os.path.getmtime(src):
        subprocess.run(["cc", "-O2", "-o", out, src, "-lX11", "-lXdamage", "-lXtst", "-lXfixes"], check=True)
    return out


# ---------------------------------------------------------------- one run


def load_avg():
    return open("/proc/loadavg").read().split()[:3]


def ppm_to_png(ppm, png):
    import zlib, struct

    with open(ppm, "rb") as f:
        data = f.read()
    m = re.match(rb"P6\n(\d+) (\d+)\n255\n", data)
    w, h = int(m.group(1)), int(m.group(2))
    px = data[m.end() :]
    raw = b"".join(b"\x00" + px[y * w * 3 : (y + 1) * w * 3] for y in range(h))

    def ch(tag, d):
        c = struct.pack(">I", len(d)) + tag + d
        return c + struct.pack(">I", zlib.crc32(tag + d) & 0xFFFFFFFF)

    with open(png, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + ch(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + ch(b"IDAT", zlib.compress(raw, 3)) + ch(b"IEND", b""))
    os.unlink(ppm)


FRAME_LOG_FLUSH_S = 2.5


def knows_frame_log(binary):
    """Whether the program has the option `--frame-log`: its log's header text is in the file (read, not started)."""
    with open(binary, "rb") as f, mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ) as m:
        return m.find(b"# shale-frame-log") >= 0


def xr_run(xrig, rig, pid, workdir, script_lines, tail, out, wait=60, focus=False, run=None, extra=()):
    """Run xrig on the window of `pid` in the rig's display with a script of lines (`<ms> K <keysym> <mods>`, `<ms> C <x> <y>`, ...); returns
    (sends, damage, window). The memory harness (scripts/perf-memory, DEV-204) uses it too; it passes `run`, which starts xrig and registers
    the process as its own (a stand-in for subprocess.run with the same arguments), so it is never taken for part of Shale."""
    sp = os.path.join(workdir, out + ".script")
    with open(sp, "w") as f:
        f.write("\n".join(script_lines) + "\n")
    lp = os.path.join(workdir, out + ".log")
    cmd = [xrig, "-d", rig.display, "-p", str(pid), "-s", sp, "-o", lp, "-t", str(tail), "-w", str(wait)] + (["-f"] if focus else []) + list(extra)
    (run or subprocess.run)(cmd, check=True, env={**os.environ, **rig.x_env}, timeout=3600)
    return parse_log(lp)


class Run:
    """One start of the program and a list of phases measured in it."""

    def __init__(self, a):
        self.a = a
        self.xrig = build_xrig()
        self.workdir = tempfile.mkdtemp(prefix="perf1104-", dir=a.run_root)
        self.rig = Rig(a.display, self.workdir, cores=a.cores, net=not a.network)
        self.result = {"binary": a.binary, "label": a.label, "scenario": a.scenario, "display": a.display, "cores": a.cores, "loadavg_start": load_avg(), "phases": []}
        self.pid = None
        self.fs = memsample.ProcFS()
        self.mem, self.watcher, self.proc, self.frame_log, self.git_seed = None, None, None, None, None

    # -- start
    def start(self):
        a, rig = self.a, self.rig
        vault = os.path.join(self.workdir, "vault")
        subprocess.run(["cp", "-a", "--reflink=auto", a.vault, vault], check=True)
        import scenarios_ui

        # the links table (DEV-238) has a vault of its own shape: its case note is named by the runner
        self.notes = {"case": a.opts["note"]} if a.scenario.startswith("links-") else scenarios_ui.pick_notes(vault)
        self.result["notes"] = {k: v for k, v in self.notes.items() if k != "twenty"}
        a.opts["layout"] = scenarios_ui.layout_for(a.scenario, a.opts)
        layout_cfg = scenarios_ui.layout_config(a.opts["layout"])
        if layout_cfg and not a.config:
            a.config = os.path.join(self.workdir, "layout.toml")
            with open(a.config, "w") as f:
                f.write(layout_cfg)
        self.result["layout"] = a.opts.get("layout", "default")
        if a.config:
            os.makedirs(os.path.join(rig.p("config"), "shale"), exist_ok=True)
            shutil.copy(a.config, os.path.join(rig.p("config"), "shale", "config.toml"))
            os.chmod(os.path.join(rig.p("config"), "shale", "config.toml"), 0o600)
        binary = self.install()
        if a.scenario == "type-sync":
            os.makedirs(os.path.join(vault, ".shale"), exist_ok=True)
            gitlocal.sync_setup(vault)
            self.git_seed = gitlocal.local_remote(self.workdir, vault)
            gitlocal.trust_repo(rig.p("data"), vault)
        elif a.scenario == "start":
            gitlocal.trust_repo(rig.p("data"), vault, trusted=False)  # no "Use git sync?" question in the way, and no keys are sent
        rig.start_bus()
        rig.start_display()
        env = rig.app_env()
        extra = []
        if a.frame_log:
            self.frame_log = os.path.join(self.workdir, "frames.log")
            extra = ["--frame-log", self.frame_log]
        argv = rig.wrap([binary, "--vault", vault] + (["--size", a.size] if a.size else []) + extra + a.args)
        if a.scenario == "start":
            self.watch_start()
        self.t_start = time.monotonic()
        self.t_spawn_ns = time.monotonic_ns()
        self.perf_proc = None
        if a.flame:
            # perf starts the program itself (an attach with call graphs is refused: the program is not dumpable) and is switched
            # on and off by a fifo: it records only the measured stretch
            os.makedirs(a.out_dir, exist_ok=True)
            self.perf_data = os.path.join(a.out_dir, f"{a.flame}.data")
            self.ctl, self.ack = os.path.join(self.workdir, "perf.ctl"), os.path.join(self.workdir, "perf.ack")
            os.mkfifo(self.ctl)
            os.mkfifo(self.ack)
            argv = ["perf", "record", "-q", "-D", "-1", f"--control=fifo:{self.ctl},{self.ack}", "-e", a.flame_event, "-F", str(a.flame_hz), "--call-graph", f"dwarf,{a.flame_stack}", "--user-callchains", "-o", self.perf_data, "--"] + argv
        self.proc = rig.spawn(argv, env, "shale", log=os.path.join(self.workdir, "shale.log"))
        self.pid = self.proc.pid
        if a.flame:
            self.perf_proc = self.proc
            for _ in range(200):
                kids = [int(k) for t in threads(self.proc.pid) for k in (read(f"/proc/{self.proc.pid}/task/{t}/children") or "").split()]
                if kids:
                    self.pid = kids[0]
                    break
                time.sleep(0.05)
        self.sampler = Sampler(self.pid)
        self.sampler.start()
        self.vault = vault
        self.mem = memsample.Sampler([self.pid], rig.home, memsample.load_params(), harness_pid=os.getpid(), fs=self.fs)
        self.mem.start()
        if a.scenario == "start":
            with open(self.pid_file + ".tmp", "w") as f:
                f.write(str(self.pid))
            os.replace(self.pid_file + ".tmp", self.pid_file)
            return
        # the window is there; "Use git sync?" (a repository without remote) is answered with Esc: decide later
        sends, _, win = self.xr(["4000 K ff1b 0", "9000 K ff1b 0"], 1, "dismiss", focus=True)
        self.window_start = size_of((sends, _, win))
        self.check_renderer()

    def install(self):
        """The binary to start: a copy in the run folder with the helpers of --addons beside it (the program finds them by its own folder), else the given file."""
        a = self.a
        if not a.addons:
            return a.binary
        d = os.path.join(self.workdir, "bin")
        os.makedirs(d)
        files = [(a.binary, "shale")] + [(os.path.join(a.addons, n), n) for n in sorted(os.listdir(a.addons)) if n.startswith("shale-source-")]
        for src, name in files:
            subprocess.run(["cp", "-a", "--reflink=auto", src, os.path.join(d, name)], check=True)
        return os.path.join(d, "shale")

    def watch_start(self):
        """Start xrig before the program: it watches the whole screen and finds the window through the pid file."""
        self.pid_file = os.path.join(self.workdir, "shale.pid")
        self.start_log = os.path.join(self.workdir, "start.log")
        tail = int(self.a.opts.get("start_watch", 90))
        cmd = [self.xrig, "-d", self.rig.display, "-F", self.pid_file, "-o", self.start_log, "-t", str(tail), "-R", "0,40,320,760", "-I"]
        self.watcher = self.rig.spawn(cmd, {**os.environ, **self.rig.x_env}, "watcher")
        for _ in range(200):
            if os.path.exists(self.start_log) and "R " in open(self.start_log).read():
                return
            time.sleep(0.05)
        raise metrics.ScenarioFailed("xrig did not start watching the screen")

    def check_renderer(self):
        text, hardware = checks.renderer_of(self.fs, self.pid)
        self.result.setdefault("renderer", []).append(text)
        metrics.require(not hardware, f"a graphics card is used: {text}")

    def activate(self):
        """Give the window the keyboard focus with the window manager (kwin): without it a window of kwin is not the active one."""
        if self.rig.mode != "kwin":
            return False
        env = {**os.environ, **self.rig.x_env}
        ids = subprocess.run(["xdotool", "search", "--pid", str(self.pid)], capture_output=True, text=True, env=env).stdout.split()
        for i in ids:
            subprocess.run(["xdotool", "windowactivate", i], env=env, capture_output=True)
        return bool(ids)

    def minimise(self):
        """Minimise the window with the window manager (only a display with one has it: kwin). True when it was done."""
        if self.rig.mode != "kwin":
            return False
        env = {**os.environ, **self.rig.x_env}
        r = subprocess.run(["xdotool", "search", "--pid", str(self.pid)], capture_output=True, text=True, env=env)
        ids = r.stdout.split()
        for i in ids:
            subprocess.run(["xdotool", "windowminimize", i], env=env, capture_output=True)
        return bool(ids)

    def xr(self, script_lines, tail, out, wait=60, focus=False, extra=()):
        """Run xrig with a script; returns (sends, damage, window)."""
        return xr_run(self.xrig, self.rig, self.pid, self.workdir, script_lines, tail, out, wait, focus, extra=extra)

    def settle(self, quiet_s=8, max_s=150, **_):
        """Wait until the start-up work is over: the CPU per second of the last `quiet_s` seconds is flat (no value above
        twice the lowest plus 15 ms), which is also so for a program that idles at a steady cost (software drawing)."""
        t0 = time.monotonic()
        last = None
        self.result["startup_cpu_ms_per_s"] = series = []
        while time.monotonic() - t0 < max_s:
            time.sleep(1)
            tot = self.sampler.cpu[-1][1] if self.sampler.cpu else 0
            if last is not None:
                series.append(round((tot - last) / 1e6))
                w = series[-quiet_s:]
                if len(w) >= quiet_s and max(w) <= 2 * min(w) + 15 and time.monotonic() - t0 >= 12:
                    break
            last = tot
        return round(time.monotonic() - t0, 1)

    def perf_stat(self, seconds_file, interval_ms=100, main=False):
        out = os.path.join(self.workdir, seconds_file)
        pr = subprocess.Popen(["perf", "stat", "-t" if main else "-p", str(self.pid), "-e", "instructions:u,task-clock,context-switches,cpu-migrations", "-I", str(interval_ms), "-x", ",", "-o", out], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True, env={**os.environ, "LC_ALL": "C"})
        return pr, out

    def perf_ctl(self, cmd):
        fd = os.open(self.ctl, os.O_RDWR)
        os.write(fd, (cmd + "\n").encode())
        os.close(fd)
        time.sleep(0.3)

    def make_flame(self):
        """perf.data -> folded stacks and an SVG (inferno), named by the case; the data itself is not kept."""
        d = os.path.join(self.a.flame_dir)
        os.makedirs(d, exist_ok=True)
        folded = os.path.join(d, f"{self.a.flame}.folded")
        svg = os.path.join(d, f"{self.a.flame}.svg")
        scr = subprocess.run(["perf", "script", "--no-inline", "-i", self.perf_data], capture_output=True, text=True, env={**os.environ, "LC_ALL": "C"})
        with open(os.path.join(d, f"{self.a.flame}.log"), "w") as lf:
            lf.write(f"perf.data {os.path.getsize(self.perf_data)} bytes\nperf script rc={scr.returncode} stdout={len(scr.stdout)} bytes\n{scr.stderr[-2000:]}\n")
        text = re.sub(r"\((/[^)]*/)([^/)]*)\)$", r"(\2)", scr.stdout, flags=re.M)
        col = subprocess.run(["inferno-collapse-perf", "-q"], input=text, capture_output=True, text=True)
        with open(folded, "w") as f:
            f.write(col.stdout)
        fl = subprocess.run(["inferno-flamegraph", "--title", self.a.flame, "--subtitle", f"{self.a.label} {self.a.scenario}, perf {self.a.flame_hz} Hz, dwarf"], input=col.stdout, capture_output=True, text=True)
        with open(svg, "w") as f:
            f.write(fl.stdout)
        if os.path.getsize(folded):
            os.unlink(self.perf_data)
        return folded

    def stop_perf(self, pr):
        try:
            os.killpg(pr.pid, signal.SIGINT)
        except OSError:
            pass
        try:
            pr.wait(10)
        except Exception:
            os.killpg(pr.pid, signal.SIGKILL)

    def phase(self, name, fn, **kw):
        """Run fn() between two snapshots, with perf stat and the sampler, and record the cost."""
        a = snapshot(self.pid)
        kids_a = metrics.child_ticks(self.fs, self.pid)
        n_children = len(self.sampler.children)
        if self.a.flame:
            self.perf_ctl("enable")
            pr, pf = None, os.path.join(self.workdir, f"{name}.perf")
            open(pf, "w").close()
        else:
            pr, pf = self.perf_stat(f"{name}.perf")
            pr2, pf2 = self.perf_stat(f"{name}.main.perf", main=True)
        time.sleep(0.3)
        t0 = time.monotonic_ns()
        extra = fn() or {}
        t1 = time.monotonic_ns()
        if self.a.flame:
            self.perf_ctl("disable")
        else:
            self.stop_perf(pr)
            self.stop_perf(pr2)
        b = snapshot(self.pid)
        d = diff_snap(a, b)
        reaped = (b["cutime"] + b["cstime"] - a["cutime"] - a["cstime"]) * 1000.0 / TICK
        cpu = {**metrics.thread_split(a, b, self.pid), "children_ms": metrics.children_ms(kids_a, metrics.child_ticks(self.fs, self.pid), reaped, TICK)}
        ps = parse_perf(pf)
        pm = parse_perf(pf2)["totals"] if not self.a.flame else {}
        rec = {"name": name, "wall_s": round((t1 - t0) / 1e9, 2), "loadavg": load_avg(), "cpu": cpu, **d, "perf": ps["totals"], "perf_main": pm, "rss_mb": round(b["rss_kb"] / 1024, 1), "children_seen": len(self.sampler.children) - n_children, "t0_ns": t0, "t1_ns": t1}
        rec.update(extra)
        self.result["phases"].append(rec)
        self._perf_series = ps["series"]
        rec["perf_series"] = ps["series"] if kw.get("keep_series") else None
        return rec

    def screenshot(self, name):
        sp = os.path.join(self.workdir, name + ".ppm")
        self.xr([f"0 P {sp}"], 0, "shot-" + name)
        if os.path.exists(sp):
            ppm_to_png(sp, os.path.join(self.a.out_dir, f"{self.a.label}-{self.a.scenario}-{name}.png"))

    def conclude(self):
        """After the scenario, the program still running: the window's size at the end, the graphics check, memory, and the frame log (the program is ended first)."""
        size = self.a.size or WINDOW
        start = self.window_start if self.a.scenario != "start" else size_of(parse_log(self.start_log))
        end = size_of(self.xr([], 0, "end"))
        self.result["window"] = {"intended": size, "start": start, "end": end}
        why = size_problem(start, end, size)
        metrics.require(why is None, why)
        self.check_renderer()
        self.mem.stop()
        got = self.mem.results(final_settled=False)
        root = self.mem.members.get(self.mem.roots[0])
        self.result["memory"] = metrics.memory_summary(self.mem.series, root.kind if root else "shale", got["kernel_peaks"])
        metrics.require(got["pss_ok"] and self.result["memory"], f"the memory could not be read: {got['problems']}")
        if self.frame_log:
            time.sleep(FRAME_LOG_FLUSH_S)  # up to about 2 s of lines may still be in the program's buffer
            os.kill(self.pid, signal.SIGTERM)  # the end of a session: Shale saves and ends
            try:
                self.proc.wait(30)
            except subprocess.TimeoutExpired:
                pass
            metrics.require(os.path.exists(self.frame_log), "the program wrote no frame log")
            spans = [(p["t0_ns"], p["t1_ns"]) for p in self.result["phases"]]
            self.result["frame_log"] = framelog.read(self.frame_log, spans)
            metrics.require(self.result["frame_log"]["frames"] > 0, "the frame log has no frame in the measured phases")
        self.result["summary"] = metrics.summarise(self.result["phases"])
        if self.a.scenario.startswith("links-"):
            offset = time.clock_gettime(time.CLOCK_BOOTTIME) - time.monotonic()  # memsample's clock against the phases'
            cost = (lambda span: framelog.read(self.frame_log, [span])) if self.frame_log else (lambda span: None)
            self.result["actions"] = {p["name"]: metrics.action_record(p, metrics.phase_memory(self.mem.series, self.mem.t_first, offset, p["t0_ns"], p["t1_ns"]), cost((p["t0_ns"], p["t1_ns"]))) for p in self.result["phases"]}

    def finish(self):
        for s in (getattr(self, "sampler", None), self.mem):
            try:
                s.stop()
            except Exception:
                pass
        sampler = getattr(self, "sampler", None)  # none when the start failed early
        self.result["children"] = {str(k): v[1][:160] for k, v in sampler.children.items()} if sampler else {}
        self.result["loadavg_end"] = load_avg()
        if self.perf_proc is not None:
            try:
                os.kill(self.pid, signal.SIGTERM)
                self.perf_proc.wait(300)  # perf writes its data when the program ends
            except Exception:
                pass
        self.rig.stop_all()
        if not self.a.keep:
            shutil.rmtree(self.workdir, ignore_errors=True)


def parse_perf(path):
    """perf stat -x, -I output: time,value,unit,event,... Returns totals and the series per interval."""
    series, tot = {}, {}
    try:
        for line in open(path):
            p = line.strip().split(",")
            if len(p) < 4 or not p[0].replace(".", "").isdigit():
                continue
            t, v, ev = float(p[0]), p[1], p[3]
            if not v.replace(".", "").isdigit():
                continue
            ev = re.split(r"[:/]", re.sub(r"^cpu_(core|atom)/", "", ev))[0]  # a hybrid CPU names the event cpu_core/instructions/u
            series.setdefault(ev, []).append((t, float(v)))
            tot[ev] = tot.get(ev, 0) + float(v)
    except OSError:
        pass
    return {"totals": {k: round(v, 1) for k, v in tot.items()}, "series": {k: v for k, v in series.items()}}


# ---------------------------------------------------------------- scenarios (what to do in the window)



def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    r.add_argument("--binary", required=True)
    r.add_argument("--vault", required=True)
    r.add_argument("--out-dir", required=True)
    r.add_argument("--label", required=True)
    r.add_argument("--scenario", required=True)
    r.add_argument("--display", choices=["xvfb", "kwin"], default="xvfb")
    r.add_argument("--seconds", type=int, default=180)
    r.add_argument("--keys", type=int, default=80)
    r.add_argument("--rate", type=float, default=8)
    r.add_argument("--cores", help="taskset list, e.g. 4-9")
    r.add_argument("--config", help="a config.toml for the private profile")
    r.add_argument("--size", help="--size WxH of the program")
    r.add_argument("--network", action="store_true", help="do not cut the network (default: unshare -rn)")
    r.add_argument("--flame", help="a case name: record the measured stretch with perf record and make <flame-dir>/<name>.svg/.folded (a profile run, not a latency run)")
    r.add_argument("--flame-dir", default=os.path.expanduser("~/.cache/perf-1104-out/flamegraphs"))
    r.add_argument("--flame-event", default="cpu-clock:u")
    r.add_argument("--flame-hz", type=int, default=499)
    r.add_argument("--flame-stack", type=int, default=32768)
    r.add_argument("--keep", action="store_true", help="keep the run folder")
    r.add_argument("--run-root", default=os.path.expanduser("~/.cache/perf-1104-runs"))
    r.add_argument("--addons", help="a folder with the helpers shale-source-<id>: copied beside a copy of the binary")
    r.add_argument("--frame-log", action="store_true", help="have the program write its frame log (`shale --frame-log`) and report the frame cost")
    r.add_argument("--opt", action="append", default=[], help="scenario option key=value")
    r.add_argument("args", nargs="*")
    s = sub.add_parser("summarize")
    s.add_argument("files", nargs="+")
    sub.add_parser("selftest")
    a = ap.parse_args()
    sys.path.insert(0, HERE)
    import scenarios_links
    import scenarios_ui

    scenarios_ui.M = sys.modules[__name__]
    SCENARIOS = {**scenarios_ui.SCENARIOS, **scenarios_links.SCENARIOS}
    if a.cmd == "selftest":
        return selftest()
    if a.cmd == "summarize":
        for f in a.files:
            d = json.load(open(f))
            print(f"== {os.path.basename(f)}: {d['label']} {d['scenario']} {d['display']} settle={d.get('settle_s')}s load={d.get('loadavg_start')} children={len(d.get('children', {}))} error={d.get('error')}")
            if d.get("startup_cpu_ms_per_s"):
                print("   startup cpu ms/s:", d["startup_cpu_ms_per_s"][:60])
            for p in d["phases"]:
                if "total" not in p:
                    print(f"  {p['name']}: wall {p['wall_s']}s {p.get('cpu')}")
                    continue
                t = p["total"]
                keys = p.get("key_latency")
                print(f"  {p['name']}: wall {p['wall_s']}s run {t['run_ms']} ms (user {t['user_ms']} sys {t['sys_ms']}) wakeups {t['vol']} frames {p.get('frames')} fpm {p.get('frames_per_min')} instr {p['perf'].get('instructions')} children_seen {p['children_seen']}")
                if keys:
                    print(f"    keys {keys['keys']} missed {keys['missed']} first {keys['first_ms']} settled {keys['settled_ms']} frames/key {p.get('frames_per_key')}")
                top = list(p["by_thread"].items())[:5]
                print("    threads:", ", ".join(f"{k}={v['run_ms']}ms/{v['slices']}" for k, v in top))
        return
    os.makedirs(a.run_root, exist_ok=True)
    os.makedirs(a.out_dir, exist_ok=True)
    a.opts = dict(o.split("=", 1) for o in a.opt)
    if a.frame_log and not knows_frame_log(a.binary):
        sys.exit(f"measure.py: {a.binary} does not know --frame-log; measure it without --frame-log (baseline.py: --no-frame-log)")
    run = Run(a)

    def on_signal(sig, frm):
        raise KeyboardInterrupt(f"signal {sig}")

    for sg in (signal.SIGTERM, signal.SIGHUP):
        signal.signal(sg, on_signal)  # what was started is stopped (by PID) also when the run is cut short
    try:
        run.start()
        if a.scenario != "start":
            run.result["settle_s"] = run.settle()
        SCENARIOS[a.scenario](run)
        run.conclude()
    except BaseException as e:
        run.result["error"] = repr(e)
        raise
    finally:
        out = os.path.join(a.out_dir, f"{a.label}-{a.scenario}-{int(time.time())}.json")
        run.finish()
        if a.flame and os.path.exists(getattr(run, "perf_data", "")):
            run.result["flame"] = run.make_flame()
        with open(out, "w") as f:
            json.dump(run.result, f, indent=1)
        print(out)


def selftest():
    s, end = type_script("Aä ß\n", 8)
    assert [l.split()[2] for l in s] == ["41", "e4", "20", "df", "ff0d"], s
    assert end == 5 * 125, end
    fr = frames_of([(10_000_000, 0, 0, 1, 1), (11_000_000, 0, 0, 1, 1), (30_000_000, 0, 0, 1, 1)])
    assert fr == [(10_000_000, 11_000_000, 2), (30_000_000, 30_000_000, 1)], fr
    kl = key_latencies([(5_000_000, "K 41 0"), (100_000_000, "K 42 0")], fr)
    assert kl["keys"] == 2 and kl["missed"] == 1 and kl["first_ms"]["median"] == 6.0, kl
    cpu = [(i * 20_000_000, i * 1_000_000) for i in range(50)]
    assert busy_after(cpu, 0)["tail_s"] > 0.9
    assert busy_after([(i * 20_000_000, 0) for i in range(50)], 0)["tail_s"] == 0.0
    assert stats([1, 2, 3])["median"] == 2
    sys.modules.setdefault("measure", sys.modules[__name__])
    import rig_selftests

    print(f"selftest ok ({rig_selftests.main()} more tests)")


if __name__ == "__main__":
    main()
