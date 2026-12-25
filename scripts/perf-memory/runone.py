"""One run of one point (#1448, DEV-202): called by `memory.py _one` inside `unshare -rn`, under the machine's test lock.

Starts a private display and Shale on a copy of the vault, samples the tree, does the work of the point and builds the record. Every wait
has an upper limit (start, settling, the work, quitting); the guards (disk, memory, memory pressure) are looked at about every
`guard_poll_s` seconds and end the run with a `GuardStop`. What is started is stopped by pid of the harness's own processes only.
"""
import datetime
import json
import os
import subprocess
import time

import checks
import drivers
import groups
import winsize
import guards
import memdata
import memsample
from drivers import measure
import runenv
from runenv import Registry

STATE_TICK_S = 6.0  # Shale writes its state at every tab change and at least every 5 s (NAV-041)
META = ("id", "part", "stage", "title", "runs", "minutes", "need_mem_mb", "driver", "needs")
WORK_PHASE = {"settle-open": "picture-note-open", "export": "after-work", "video": "after-work", "tabs": "after-work", "graph": "after-work"}


class GuardStop(Exception):
    def __init__(self, kind, why):
        super().__init__(why)
        self.kind = kind


class LongerThan(Exception):
    """The work did not end within the stop time."""


class CapEnded(Exception):
    """The memory cap of the container ended a process (or the container): a result of a capped point (DEV-217), with what was seen."""

    def __init__(self, why):
        super().__init__(why)
        self.why = why


class Env:
    """Everything one run holds."""

    def __init__(self, spec):
        self.spec, self.p, self.cfg, self.dir = spec, spec["point"], spec["cfg"], spec["run_dir"]
        self.rec, self.reg, self.sampler, self.win, self.rig = None, None, None, None, None
        self.vault = self.shale = self.app_env = None
        self.last_check, self.guard, self.t0 = 0.0, None, time.monotonic()
        self.first, self.after = {"state": "none", "values": None}, None
        self.cores = self.proc = self.fs = None
        self.g = self.cfg["guards"]


def point_params(p, run=None):
    """The parameters that make a run what it is: the point's data without its bookkeeping, and the run-wide ones that matter."""
    out = {k: v for k, v in sorted(p.items()) if k not in META}
    out["driver"] = p["driver"]
    return out


def skeleton(spec):
    p, cfg = spec["point"], spec["cfg"]
    return {"schema": memdata.SCHEMA, "point": p["id"], "part": p["part"], "stage": p["stage"], "run": spec["run_no"], "title": p["title"], "params": point_params(p, cfg["run"]),
            "shale": spec["build"], "machine": memdata.machine_info(), "date": datetime.datetime.now(datetime.timezone.utc).date().isoformat(), "outcome": "failed", "reason": "the run did not finish",
            "pss_ok": False, "settled": None, "peak": None, "kernel_peaks": {}, "cpu": {}, "roles": {}, "profile_disk": {}, "durations": {}, "disturbances": []}


# ---------------------------------------------------------------- waiting, with a limit and with the guards


def tick(env):
    """About every `guard_poll_s`: a build that starts is a disturbance; disk or memory trouble raises `GuardStop`."""
    hook = getattr(env, "on_tick", None)
    if hook:
        hook(env)  # a capped or pinned run looks at its cgroup and its processes at every look, and may end the run
    watch = getattr(env, "watches", None)
    if watch:
        watch[-1].poll(time.monotonic() - env.t0)  # the container's group is gone with the container: the last good read is what counts
    now = time.monotonic()
    if now - env.last_check < env.g["guard_poll_s"]:
        return
    env.last_check = now
    facts = guards.quick(env.dir, extra=env.g.get("extra_paths", ()))
    for name in facts["builders"]:
        note = f"{name} started during the run"
        if note not in env.rec["disturbances"]:
            env.rec["disturbances"].append(note)
    stop = guards.during(facts, env.g)
    if stop:
        if stop[0] == "memory":  # looked at now: what held the memory is gone after the run
            env.rec["largest"] = guards.largest_programs()
        raise GuardStop(*stop)


def pause(env, seconds):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        tick(env)
        time.sleep(min(1.0, max(0.0, end - time.monotonic())))


def settle(env, since=None):
    """Wait until the memory is settled (full window) or `settle_timeout_s` has passed; the result of `find_settled` (final)."""
    p, end = env.cfg["sampler"], time.monotonic() + env.cfg["sampler"]["settle_timeout_s"]
    while True:
        rows = env.sampler.rows_since(since)
        if memsample.find_settled(rows, p, final=False)["state"] == "settled" or time.monotonic() > end:
            return memsample.find_settled(rows, p, final=True)
        tick(env)
        time.sleep(1.0)


# ---------------------------------------------------------------- start


def prepare_vault(env):
    """The vault copy for this run: the state file with the tabs the point needs (the notes are opened by Shale itself when it restores them),
    the git remote and trust of B1, the clip of D7 and D8, the TeX set of the LaTeX exports."""
    p, spec = env.p, env.spec
    env.vault = os.path.join(env.dir, "vault")
    drivers.copy_tree(spec["vault_src"], env.vault)
    first = drivers.pick_open_note(env.vault)
    env.expect = {"files": [first], "views": [], "active": 0}
    if p["driver"] == "tabs":
        env.expect["files"] = drivers.note_files(env.vault, p["tabs"])
    if p["driver"] == "graph":
        env.expect["views"] = ["graph"]
    graph = {"show_all": bool(p["graph_show_all"])} if p["driver"] == "graph" else None
    drivers.write_state(env.vault, env.expect["files"], active=len(env.expect["files"]) if graph is not None else 0, graph=graph)
    if p.get("feature") == "git":
        env.git_seed = drivers.local_remote(env.dir, env.vault)
        drivers.trust_repo(os.path.join(env.dir, "data"), env.vault)
    if p["driver"] == "video":
        drivers.make_clip(env.vault, p["video_height"], drivers.find_tool("ffmpeg", spec["tools"]), env.cfg["run"]["video_seconds"])
    if p.get("engine") == "latex":
        drivers.install_tex_set(env.vault)


def start(env):
    p, spec = env.p, env.spec
    why = drivers.missing_needs(p, spec["addons"], spec["tools"])
    if why:
        raise drivers.Skipped("; ".join(why))
    prepare_vault(env)
    drivers.write_profile(env.dir, p)
    env.shale = drivers.install_bin(env.dir, spec["binary"], spec["addons"], p)
    w, h = (int(x) for x in env.cfg["run"]["display"].split("x"))
    env.fs = memsample.ProcFS()
    env.cores = checks.pick_cores(p["cpus"]) if p.get("cpus") else None  # H2, H3: 4 separate performance cores by `taskset -c` (an affinity, not a quota)
    kwin = p.get("display") == "kwin"  # H4: a window of kwin_wayland --virtual --xwayland of its own, as scripts/perf-window makes it, drawn by the card
    env.rig = winsize.Rig("kwin" if kwin else "xvfb", env.dir, cores=env.cores, net=False, geometry=(w, h))
    env.reg = Registry(memsample.ProcFS())
    if kwin:
        env.rig.start_bus()  # its own private bus below the run folder (the owner's session bus is never used)
    env.rig.start_display()  # no session bus for Xvfb: the rig starts one only when asked
    for pr, _ in env.rig.procs:
        env.reg.add(pr, "infra")
    dirs = [d for d in (drivers.find_tool(n, spec["tools"]) for n in p.get("needs", []) if n not in drivers.ADDON_POINTS) if d]
    env.app_env = env.rig.app_env({"PATH": drivers.tool_path(dirs)})
    proc = env.rig.spawn(groups.wrap(env.rig.wrap([env.shale, "--vault", env.vault]), env.spec.get("group")), env.app_env, "shale")
    env.reg.add(proc, "root")
    env.proc = proc
    if not p.get("kernel_only"):  # H5 has no sampler: the kernel's peaks are read once at the end
        env.sampler = memsample.Sampler([proc.pid], env.dir, env.cfg["sampler"], harness_pid=os.getpid(), orphans_of=os.getpid(), ignore=env.reg.infra_pids, members_file=os.path.join(env.dir, "members.json"))
        env.sampler.start()
    env.win = drivers.Window(env.rig, proc.pid, env.dir, env.reg)
    t = time.monotonic()
    try:
        first = env.win.xr(["4000 K ff1b 0"], 1, wait=env.g["start_timeout_s"], focus=True)  # the window; Esc leaves a question about a repository ("later")
    except (subprocess.SubprocessError, OSError) as e:
        raise RuntimeError(f"the Shale window did not appear within {env.g['start_timeout_s']} s ({type(e).__name__})") from e
    env.rec["durations"]["start_s"] = round(time.monotonic() - t, 1)
    winsize.note(env, winsize.size_of(first))
    if env.cores:
        env.rec.setdefault("notes", []).append(f"run on 4 cores by affinity (taskset, the list {env.cores}: separate performance cores); {checks.check_affinity(env.fs, [proc.pid], env.cores)} process(es) checked at the start, "
                                               "and every process below Shale and the export about every second during the export; the limit of EXT-368 counts online cores, which an affinity does not change")
    if kwin:
        env.rec["machine"]["renderer"] = check_renderer(env, proc.pid)
    if p["driver"] == "tabs":
        env.win.next_tab(len(env.expect["files"]) - 1)  # every restored tab is shown once, so its note is loaded and drawn


def check_renderer(env, pid):
    """H4: what Shale draws with, read from the process (a DRM render node held open, no software driver mapped); the run is `failed` when it is still software drawing. The text for the record."""
    text, hardware = checks.renderer_of(env.fs, pid)
    if not hardware:
        raise RuntimeError(f"the window does not draw on the graphics card: {text}")
    return text


def shot(env, name):
    """A picture of the display into the series folder (dry run: always) for a person to look at; never a reason to fail."""
    folder = env.spec.get("series_dir")
    if folder and env.win:
        try:
            env.win.screenshot(os.path.join(folder, f"{env.p['id']}-run{env.spec['run_no']}-{name}.png"))
        except (subprocess.SubprocessError, OSError):
            pass


def check_state(env, what, files=None, views=None, active=None):
    """The work happened if Shale's own state file says so (NAV-041: written at every tab change and at least every 5 s): the tabs it holds
    and the open one. Raises RuntimeError naming what is missing."""
    time.sleep(STATE_TICK_S)  # one tick of the state file (NAV-041)
    got = drivers.read_state(env.vault)
    if got is None:
        raise RuntimeError(f"{what}: Shale has not written .shale/state.json")
    f, v, a = got
    if files is not None and not set(files) <= set(f):
        raise RuntimeError(f"{what}: the tabs of the state file are {len(f)} notes, expected {len(files)}")
    if views is not None and not set(views) <= set(v):
        raise RuntimeError(f"{what}: the state file has no {views} tab")
    if active is not None and a != active:
        raise RuntimeError(f"{what}: the open tab is {a}, expected {active}")
    return got


# ---------------------------------------------------------------- the work


def work_open_pictures(env):
    env.win.open_note("Bilderwand")
    pause(env, env.cfg["run"]["work_hold_s"])
    f, _, a = check_state(env, "the picture note is not open")
    if "Bilderwand.md" not in f:
        raise RuntimeError("the picture note is not among the open tabs")


def work_graph(env):
    pause(env, env.cfg["run"]["work_hold_s"])
    check_state(env, "the graph tab", views=["graph"], active=len(env.expect["files"]))


def work_video(env):
    env.win.open_note("Video")
    env.win.xr([f"0 C {drivers.EDITOR_BODY[0]} {drivers.EDITOR_BODY[1]}"])
    pause(env, env.cfg["run"]["video_seconds"] + 5)
    if not env.sampler.has_kind("program:ffmpeg"):
        raise RuntimeError("no video playback was seen (no ffmpeg process below Shale)")


def work_tabs(env):
    n = len(env.expect["files"])
    pause(env, env.cfg["run"]["work_hold_s"])
    check_state(env, f"{n} tabs", files=env.expect["files"], active=n - 1)  # the stepping with the next-tab key ended on the last tab


def export_argv(cmd, cores, group):
    """The argv of the export. `taskset` goes outside the wrapper of the group: a shell of the wrapper that a look finds before its `exec` has the cores already."""
    argv = groups.wrap(cmd, group)
    return ["taskset", "-c", cores] + argv if cores else argv


def work_export(env):
    cmd = drivers.export_command(env.shale, env.vault, env.p, os.path.join(env.dir, "out"))
    os.makedirs(os.path.join(env.dir, "out"), exist_ok=True)
    log = os.path.join(env.dir, "export.log")
    with open(log, "wb") as out:
        proc = subprocess.Popen(export_argv(cmd, env.cores, env.spec.get("group")), env=env.app_env, stdout=out, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, start_new_session=True)
    env.reg.add(proc, "root")
    env.sampler.add_root(proc.pid)
    end = time.monotonic() + env.cfg["run"]["stop_s"]
    while proc.poll() is None:
        if time.monotonic() > end:
            raise LongerThan()
        tick(env)
        if env.cores:
            try:
                checks.check_affinity(env.fs, [proc.pid, env.proc.pid], env.cores)
            except checks.CheckFailed as e:
                raise RuntimeError(str(e)) from e
        time.sleep(1.0)
    if proc.returncode != 0:
        with open(log, errors="replace") as f:
            last = (f.read().strip().splitlines() or ["no output"])[-1]
        raise RuntimeError(f"the export ended with exit code {proc.returncode}: {memdata.scrub(last)[:200]}")
    out_file = cmd[cmd.index("-o") + 1]
    if not os.path.isfile(out_file) or os.path.getsize(out_file) == 0:
        raise RuntimeError("the export ended with exit code 0 but wrote no file")
    env.rec["durations"]["output_bytes"] = os.path.getsize(out_file)


WORK = {"settle-open": work_open_pictures, "export": work_export, "video": work_video, "tabs": work_tabs, "graph": work_graph}


# ---------------------------------------------------------------- the phases and the record


def phase_record(st, rows):
    return {"settled": st["values"] and {**st["values"], "quiet_at_s": st.get("quiet_at_s")}, "peak": memsample.peak_of(rows)}


GIT_PUSH_WAIT_S = 90


def check_start(env):
    """The base: the window is there (it was found) and Shale kept the note tab it restored; B1: Shale has pushed to the local remote."""
    if env.p["driver"] in ("settle", "settle-open"):
        check_state(env, "the open note", files=env.expect["files"])
    if env.p.get("feature") == "git":
        end = time.monotonic() + GIT_PUSH_WAIT_S
        while drivers.remote_tip(env.dir) == env.git_seed:  # the first sync of the start commits the files of `.shale` and pushes them
            if time.monotonic() > end:
                raise RuntimeError("git sync did not run: the local remote got no commit (Shale did not trust the repository, could not reach the remote, or held the push back)")
            tick(env)
            time.sleep(1.0)
    shot(env, "start")


def run_phases(env):
    """Settle; then the work and settle again (the second result is a phase of the record)."""
    rec = env.rec
    t_settle = time.monotonic()
    first = settle(env)
    rec["durations"]["settle_s"] = round(time.monotonic() - t_settle, 1)
    env.first = first
    check_start(env)
    work = WORK.get(env.p["driver"])
    if not work:
        return
    t_work = env.sampler.run_time()
    t_w0 = time.monotonic()
    shot(env, "before")
    work(env)
    shot(env, "after")
    rec["durations"]["work_s"] = round(time.monotonic() - t_w0, 1)
    rows_work = env.sampler.rows_since(t_work)
    t_after = env.sampler.run_time()
    after = settle(env, since=t_after)
    rec["phases"] = {"work": {"peak": memsample.peak_of(rows_work)}, WORK_PHASE[env.p["driver"]]: phase_record(after, env.sampler.rows_since(t_after))}
    env.after = after


def read_kernel_only(env):
    """H5: no sampler. Shale runs for `hold_s` seconds with the guards looked at, and the kernel's own peaks of every process below it are read once; the run is `ok` when it has them."""
    check_start(env)
    pause(env, env.p["hold_s"])
    peaks = checks.kernel_peaks(env.fs, [env.proc.pid])
    if not peaks or "shale" not in peaks:
        raise RuntimeError("Shale was gone when the kernel's peaks were to be read")
    rec = env.rec
    rec.update({"outcome": "ok", "reason": "", "kernel_only": True, "kernel_peaks": peaks, "settled": None, "peak": None, "pss_ok": False, "roles": {k: memsample.role_of(k, env.cfg["roles"]) for k in peaks}})
    rec["durations"]["run_s"] = round(time.monotonic() - env.t0, 1)
    rec.setdefault("notes", []).append("no sampler ran: the kernel's VmHWM, VmPeak and VmSize of every process, read once after the hold; compare with the sampled base (A2), whose kernel peaks are the same numbers")


def finish(env, res):
    """Fill the record from the sampler's results and decide the outcome of a run that reached its end."""
    rec, first = env.rec, env.first
    rec["settled"] = first["values"] and {**first["values"], "quiet_at_s": first.get("quiet_at_s")}
    problems = res["problems"]
    if not res["pss_ok"]:
        rec["outcome"], rec["reason"] = "failed", "PSS could not be read: " + memdata.scrub("; ".join(problems) or "no sample")
    elif first["state"] != "settled":
        rec["outcome"], rec["reason"] = "did-not-settle", first["reason"]
    elif env.after and env.after["state"] != "settled":
        rec["outcome"], rec["reason"] = "did-not-settle", "after the work: " + env.after["reason"]
    else:
        rec["outcome"], rec["reason"] = "ok", ""
    if res["skipped"]:
        rec["disturbances"].append("processes skipped: " + "; ".join(res["skipped"]))


def fill_results(env, res):
    rec = env.rec
    rec["pss_ok"], rec["peak"], rec["kernel_peaks"], rec["cpu"] = res["pss_ok"], res["peak"], res["kernel_peaks"], res["cpu"]
    rec["swap_kb"] = res.get("swap_peak_kb", 0)  # SwapPss of Shale and its helpers, the most in any sample: above 0 the run is void (DEV-229)
    kinds = set(res["kernel_peaks"]) | set(res["cpu"])
    rec["roles"] = {k: memsample.role_of(k, env.cfg["roles"]) for k in sorted(kinds)}
    rec["durations"]["run_s"] = round(time.monotonic() - env.t0, 1)
    if rec["settled"] is None and env.first["values"]:
        rec["settled"] = {**env.first["values"], "quiet_at_s": env.first.get("quiet_at_s")}


def execute(spec):
    """Run the point once; returns {record, guard}. Never raises for a failed run: the reason is in the record."""
    if spec["point"]["driver"] in drivers.ACCOUNT_DRIVERS:
        import acctrun  # the account points run in the fence (DEV-209)

        return acctrun.execute(spec)
    env = Env(spec)
    env.rec = skeleton(spec)
    try:
        start(env)
        if spec["point"].get("kernel_only"):
            read_kernel_only(env)
            winsize.look(env)
            return {"record": env.rec, "guard": env.guard}
        run_phases(env)
        winsize.look(env)
        env.sampler.stop()
        res = env.sampler.results()
        finish(env, res)
    except drivers.Skipped as e:
        env.rec["outcome"], env.rec["reason"] = "skipped", memdata.scrub(str(e))
    except GuardStop as e:
        env.guard = e.kind
        env.rec["outcome"], env.rec["reason"] = "failed", memdata.scrub(str(e))
    except LongerThan:
        env.rec["outcome"], env.rec["reason"] = "longer-than", f"longer than {env.cfg['run']['stop_s']} s"
        env.rec["longer_than_s"] = env.cfg["run"]["stop_s"]
    except Exception as e:  # a failed run is a record, the stage goes on
        env.rec["outcome"], env.rec["reason"] = "failed", memdata.scrub(f"{type(e).__name__}: {e}")[:300]
    finally:
        if env.sampler is not None:
            env.sampler.stop()
            fill_results(env, env.sampler.results())
            if spec.get("series_dir"):
                env.sampler.write_series(os.path.join(spec["series_dir"], f"{env.p['id']}-run{spec['run_no']}.jsonl"))
        if env.reg is not None:
            env.reg.stop_all(timeout=env.g["quit_timeout_s"])
            runenv.reap(memsample.ProcFS(), os.getpid(), env.dir, os.path.join(env.dir, "members.json"), grace=2.0)  # helpers in sessions of their own, orphans
        if getattr(env, "rig", None) is not None:
            env.rig.remove_runtime()
        if env.vault:
            env.rec["profile_disk"] = drivers.profile_sizes(env.dir)
    return {"record": env.rec, "guard": env.guard}


def main(spec_path, result_path):
    runenv.setup_process()  # SIGTERM ends the run through its `finally`; this process is the subreaper of what it starts
    with open(spec_path) as f:
        spec = json.load(f)
    result = execute(spec)
    with open(result_path, "w") as f:
        json.dump(result, f)
