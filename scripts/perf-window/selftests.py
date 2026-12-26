"""The pure tests of the speed baseline (#1668): made-up logs, signatures and /proc trees; no display, no program. Run by `measure.py selftest`."""
import contextlib
import datetime
import io
import json
import os
import subprocess
import sys
import tempfile
import types

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import baseline  # noqa: E402
import checks  # noqa: E402
import compare  # noqa: E402
import framelog  # noqa: E402
import gitlocal  # noqa: E402
import measure  # noqa: E402
import metrics  # noqa: E402
import scenarios_ui as S  # noqa: E402

HEAD = "# shale-frame-log 1 clock=monotonic columns=start_ns,app_us,prev_frame_us\n"


def raises(kind, fn):
    try:
        fn()
    except kind as e:
        return str(e) or True
    raise AssertionError(f"no {kind.__name__}")


def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        f.write(text)


# spec: DEV-237
def frame_log_header_and_wrong_version_refused():
    assert framelog.parse(HEAD) == ("monotonic", [])
    raises(framelog.BadLog, lambda: framelog.parse("start_ns,app_us\n1,2,\n"))
    assert "version 2" in raises(framelog.BadLog, lambda: framelog.parse(HEAD.replace(" 1 ", " 2 ")))
    raises(framelog.BadLog, lambda: framelog.parse(HEAD.replace("app_us,", "")))


# spec: DEV-237
def frame_log_shifts_the_previous_frames_time_and_leaves_out_a_cut_line():
    _, frames = framelog.parse(HEAD + "1000,100,\n2000,200,5000\n3000,300,6000\n4000,4")
    assert frames == [(1000, 100, 5000), (2000, 200, 6000), (3000, 300, None)], frames


# spec: DEV-237
def frame_log_is_cut_to_the_measured_phases():
    with tempfile.TemporaryDirectory() as d:
        write(os.path.join(d, "f"), HEAD + "10,1000,\n20,20000,1000\n30,3000,50000\n40,4000,3000\n50,5,4000\n")
        got = framelog.read(os.path.join(d, "f"), [(15, 30)])
        assert got["frames"] == 2 and got["app_ms"]["max"] == 20 and got["app_ms"]["over_16.7"] == 1 and got["frame_ms"]["max"] == 50 and got["frame_ms"]["over_33"] == 1, got
        write(os.path.join(d, "g"), HEAD.replace("monotonic", "start") + "10,1,\n")
        raises(framelog.BadLog, lambda: framelog.read(os.path.join(d, "g"), [(0, 99)]))


# spec: DEV-237
def input_to_frame_and_intervals():
    sends = [(100, "K 41 0"), (200_000_000, "C 1 2"), (900_000_000, "H"), (8_000_000_000, "K 42 0")]
    frames = [(2_000_100, 3_000_100, 1), (210_000_000, 215_000_000, 1), (240_000_000, 241_000_000, 1)]
    lat, missed = metrics.input_latencies(sends, frames)
    assert [round(x, 1) for x in lat] == [3.0, 15.0] and missed == 1, (lat, missed)
    d = metrics.dist(metrics.intervals(sends, frames))
    assert d["n"] == 2 and d["over_100"] == 1 and d["max"] == 208.0, d


# spec: DEV-237
def cpu_is_split_into_shale_renderer_and_children():
    a = {"threads": {10: {"name": "shale", "run_ns": 1_000_000}, 11: {"name": "llvmpipe-0", "run_ns": 0}}}
    b = {"threads": {10: {"name": "shale", "run_ns": 5_000_000}, 11: {"name": "llvmpipe-0", "run_ns": 7_000_000}, 12: {"name": "tokio", "run_ns": 2_000_000}}}
    assert metrics.thread_split(a, b, 10) == {"main_ms": 4.0, "shale_ms": 6.0, "renderer_ms": 7.0, "renderer_threads": 1}
    kids = {10: [20], 20: [21]}
    fs = types.SimpleNamespace(children=lambda p: list(kids.get(p, [])), stat=lambda p: ({"start": 1, "ticks": p}, None))
    assert metrics.child_ticks(fs, 10) == {(20, 1): 20, (21, 1): 21}
    # one child lives on (+30 ticks), one had 5 ticks before and was reaped with 80 ms in total, at 100 ticks per second
    assert metrics.children_ms({(1, 1): 10, (2, 1): 5}, {(1, 1): 40}, 80.0, 100) == 330.0


# spec: DEV-237
def memory_is_split_into_shale_and_children():
    series = [{"total": 100, "kinds": {"shale": 90, "helper:x": 10}}, {"total": None, "kinds": {}}, {"total": 300, "kinds": {"shale": 100, "helper:x": 200}}, {"total": 120, "kinds": {"shale": 120}}]
    got = metrics.memory_summary(series, "shale", {"shale": {"vmhwm_kb": 130}})
    assert got["peak"] == {"total_kb": 300, "shale_kb": 100, "children_kb": 200} and got["end"]["total_kb"] == 120 and got["vmhwm_kb"] == {"shale": 130}
    assert metrics.memory_summary([{"total": None, "kinds": {}}], "shale", {}) is None


# spec: DEV-237
def quiet_means_flat_and_not_a_steady_full_load():
    flat = [(i * 20_000_000, i * 100_000) for i in range(1000)]  # 5 ms per second
    assert metrics.quiet_at(flat, 0) == 0
    busy = [(i * 20_000_000, i * 20_000_000 if i < 500 else 500 * 20_000_000) for i in range(1100)]  # a full core for 10 s, then nothing
    assert metrics.quiet_at(busy, 0) == 10, metrics.quiet_at(busy, 0)


# spec: DEV-237
def a_sync_counts_only_between_the_first_and_the_last_key():
    tips = [(0, "a"), (10, "b"), (20, "b"), (30, "c"), (40, "c"), (50, "d")]
    assert metrics.sync_changes(tips, 15, 45) == [30]


# spec: DEV-127
def the_window_is_as_large_as_the_screen_and_a_wrong_size_is_void():
    assert measure.with_monitor(["Xvfb", ":5"], (1600, 1000), True) == ["Xvfb", ":5", "-crtcs", "1@1600x1000"]
    assert measure.with_monitor(["Xvfb", ":5", "-crtcs", "1@2x2"], (1600, 1000), True).count("-crtcs") == 1
    assert measure.with_monitor(["shale"], (1600, 1000), True) == ["shale"] and measure.with_monitor(["Xvfb"], (1, 1), False) == ["Xvfb"]
    assert measure.size_of(([], [], (0, 0, 1360, 840, 5))) == "1360x840" and measure.size_of(([], [], None)) is None
    assert measure.size_problem("1360x840", "1360x840", "1360x840") is None
    assert "start" in measure.size_problem("1280x840", "1360x840", "1360x840") and "unreadable" in measure.size_problem("1360x840", None, "1360x840")


# spec: DEV-127
def compare_refuses_runs_of_different_window_sizes():
    with tempfile.TemporaryDirectory() as d:
        for i, size in enumerate(("1360x840", "1280x840")):
            write(os.path.join(d, f"a-r{i}-type-short-1.json"), json.dumps({"window": {"start": size, "end": size}, "phases": [], "error": "x"}))
        assert "different sizes" in raises(SystemExit, lambda: compare.table(d, ["a"], "type-short"))


def fake_run(marks_by_phase, workdir):
    return types.SimpleNamespace(notes={"twenty": ["a", "b"], "short": "s"}, result={"phases": [{}]}, workdir=workdir, a=types.SimpleNamespace(opts={}), marks=marks_by_phase, xr=lambda *a, **k: None, screenshot=lambda name: None)


def with_fake_window(signatures, fn):
    """Run a scenario with a window that shows `signatures` in the order the scenario asks for them, one input and one frame after it."""
    real = S.prepare, S.watch, S.now_shown, S.now_shown_in
    left = list(signatures)

    def watch(run, name, seconds, script=(), **kw):
        n = sum(1 for line in script if line.split()[1] == "H")
        marks = [("H", i, left.pop(0)) for i in range(n)]
        return {}, {"sends": [(1, "K 41 0")], "frames": [(2, 3, 1)], "marks": marks}

    S.prepare, S.watch, S.now_shown, S.now_shown_in = (lambda *a, **k: None), watch, (lambda *a: left.pop(0)), (lambda *a: left.pop(0))
    try:
        return fn()
    finally:
        S.prepare, S.watch, S.now_shown, S.now_shown_in = real


# spec: DEV-237
def the_note_is_put_at_its_top_before_it_is_scrolled_and_a_graph_scenario_has_its_panels():
    sent = []
    run = fake_run({}, "/unused")
    run.xr = lambda lines, *a, **k: sent.extend(lines)
    S.M = measure
    with_fake_window([sig(n) for n in (1, 2, 3, 4, 5)], lambda: S.nav_scroll(run))
    assert "0 K ff50 2" in sent, sent
    assert S.layout_for("graph-local", {}) == "r3graph" and S.layout_for("graph-local", {"layout": "r3"}) == "r3" and S.layout_for("search", {}) == "default"
    assert 'panel:graph' in S.layout_config(S.layout_for("graph-local", {}))


def sig(n):
    return [str(n * (i + 1)) for i in range(32)]


# spec: DEV-237
def navigation_that_changes_nothing_fails_the_run():
    with tempfile.TemporaryDirectory() as d:
        for fn, good, bad in ((S.nav_notes, [1, 2, 3], [1, 2, 2]), (S.nav_scroll, [1, 2, 3, 4, 5], [1, 1, 3, 4, 5]), (S.nav_scroll, [1, 2, 3, 4, 5], [1, 2, 2, 4, 5]), (S.nav_views, list(range(1, 17)), [1] * 16)):
            S.M = measure
            with_fake_window([sig(n) for n in good], lambda: fn(fake_run({}, d)))
            raises(metrics.ScenarioFailed, lambda: with_fake_window([sig(n) for n in bad], lambda: fn(fake_run({}, d))))
    assert not metrics.signatures_differ(sig(1), sig(1)[:31] + ["x"]), "one band alone may be the cursor"
    raises(metrics.ScenarioFailed, lambda: S.frames_after_input({"sends": [(5, "K 41 0")], "frames": [(1, 2, 1)]}, "x"))


# spec: DEV-237
def typing_that_is_not_on_disk_fails_the_run():
    with tempfile.TemporaryDirectory() as d:
        run = fake_run({}, d)
        run.a = types.SimpleNamespace(opts={}, rate=8)
        write(os.path.join(d, "vault", "s.md"), "kept text here\n")
        real, S.time = S.time, types.SimpleNamespace(sleep=lambda s: None)
        try:
            S.check_typed(run, "short", "text here")
            raises(metrics.ScenarioFailed, lambda: S.check_typed(run, "short", "other words"))
        finally:
            S.time = real


# spec: DEV-237
def the_start_is_read_from_the_log_of_the_watcher():
    S.M = measure
    blank, shown = sig(1), sig(2)
    with tempfile.TemporaryDirectory() as d:
        log = os.path.join(d, "start.log")
        t0 = 1_000_000_000
        lines = [f"R {t0}", "H 0 " + " ".join(blank), "D 100000000 0 0 1 1", "I 100000000 " + " ".join(blank), "D 300000000 0 0 1 1", "I 300000000 " + " ".join(sig(3)),
                 f"W 7 0 0 1360 840 {t0}", "D 900000000 0 0 1 1", "I 900000000 " + " ".join(shown)]
        write(log, "\n".join(lines) + "\n")
        cpu = [(t0 + i * 20_000_000, min(i, 100) * 1_000_000) for i in range(1000)]
        real = measure.snapshot
        measure.snapshot = lambda pid: {"threads": {pid: {"name": "shale", "run_ns": 100_000_000}}, "cutime": 0, "cstime": 0}
        run = types.SimpleNamespace(watcher=types.SimpleNamespace(wait=lambda t: 0), a=types.SimpleNamespace(opts={}), start_log=log, t_spawn_ns=t0 + 50_000_000, pid=5,
                                    sampler=types.SimpleNamespace(cpu=cpu), result={"phases": []}, check_renderer=lambda: None)
        try:
            S.start(run)
        finally:
            measure.snapshot = real
        got = run.result["start"]
        assert got["first_window_ms"] == 250.0 and got["vault_shown_ms"] == 850.0 and got["quiet_s"] == 2, got
        assert got["cpu_to_first_window_ms"] == 15.0 and run.result["phases"][0]["cpu"]["shale_ms"] == 100.0, (got, run.result["phases"])
        write(log, f"R {t0}\nH 0 {' '.join(blank)}\n")
        raises(metrics.ScenarioFailed, lambda: S.start(run))


# spec: DEV-237
def a_small_vault_still_gives_twenty_notes_to_switch_between():
    with tempfile.TemporaryDirectory() as d:
        write(os.path.join(d, "short.md"), "a\n" * 15)
        write(os.path.join(d, "addons", "Zammad-Tickets", "t.md"), "a\n" * 500)
        write(os.path.join(d, "big.md"), "a\n" * 900)
        for i in range(25):
            write(os.path.join(d, "sub", f"n{i}.md"), "a\n" * 40)
        assert len(S.pick_notes(d)["twenty"]) == 20


# spec: DEV-237
def the_git_remote_and_the_trust_answer():
    with tempfile.TemporaryDirectory() as d:
        vault = os.path.join(d, "vault")
        env = {**gitlocal.GIT_ENV, "HOME": d, **{f"GIT_{w}_{k}": "t@example.invalid" for w in ("AUTHOR", "COMMITTER") for k in ("NAME", "EMAIL")}}
        write(os.path.join(vault, "a.md"), "a\n")
        for cmd in (["init", "-q", "-b", "main"], ["add", "."], ["commit", "-qm", "1"]):
            subprocess.run(["git", "-C", vault] + cmd, check=True, env=env)
        tip = gitlocal.local_remote(d, vault)
        write(os.path.join(vault, "s.md"), "typed\n")
        for cmd in (["add", "."], ["commit", "-qm", "2"], ["push", "-q"]):
            subprocess.run(["git", "-C", vault] + cmd, check=True, env=env)
        assert gitlocal.committed_files(d, tip, gitlocal.remote_tip(d)) == ["s.md"]
        gitlocal.sync_setup(vault)
        write(os.path.join(vault, ".shale", "state.json"), "{}")
        ignored = lambda f: subprocess.run(["git", "-C", vault, "check-ignore", "-q", f], env=env).returncode == 0
        assert ignored(".shale/state.json") and not ignored(".shale/settings.json") and not ignored("a.md")
        gitlocal.trust_repo(os.path.join(d, "data"), vault, trusted=False)
        folder = os.path.join(d, "data", "shale", "git-trust")
        with open(os.path.join(folder, os.listdir(folder)[0])) as f:
            assert json.load(f)["trusted"] is False


# spec: DEV-237
def the_table_of_runs_is_in_order_and_resumes():
    all_runs = baseline.runs()
    assert len(all_runs) == 216 and [r["pass"] for r in all_runs] == ["all"] * 108 + ["weak"] * 108 and all_runs[36]["size"] == 1000
    done = {all_runs[0]["key"]: {"status": "ok"}, all_runs[1]["key"]: {"status": "failed"}}
    assert len(baseline.pending(all_runs, done, False)) == 214 and baseline.pending(all_runs, done, True)[0] == all_runs[1]
    with tempfile.TemporaryDirectory() as d:
        write(os.path.join(d, "r"), '{"key": "a", "status": "failed"}\n{"key": "a", "status": "ok"}\n{"key": "b", "sta')
        assert baseline.read_results(os.path.join(d, "r")) == {"a": {"key": "a", "status": "ok"}}
    now = datetime.datetime(2026, 12, 27, 14, 0)
    assert baseline.fits(now, None, 360) and baseline.fits(now, now + datetime.timedelta(seconds=360), 360) and not baseline.fits(now, now + datetime.timedelta(seconds=359), 360)


# spec: DEV-237
def a_weak_run_pins_shale_to_the_slow_cores_and_the_rest_elsewhere():
    with tempfile.TemporaryDirectory() as d:
        write(os.path.join(d, "online"), "0-7\n")
        for c in range(8):
            write(os.path.join(d, f"cpu{c}", "topology", "physical_package_id"), "0\n")
            write(os.path.join(d, f"cpu{c}", "topology", "core_id"), f"{c // 2 if c < 4 else c}\n")
            write(os.path.join(d, f"cpu{c}", "cpufreq", "cpuinfo_max_freq"), "5500000\n" if c < 4 else "4300000\n")
        assert checks.pick_weak_cores(4, d) == "4,5,6,7"
        raises(checks.CheckFailed, lambda: checks.pick_weak_cores(5, d))
    a = types.SimpleNamespace(binary="b", addons=None, frame_log=True, out="/o")
    cmd = baseline.command(a, {"pass": "weak", "size": 100, "scenario": "search", "rep": 1}, "v", "j", "4,5", "0,1")
    assert cmd[:3] == ["taskset", "-c", "0,1"] and cmd[-2:] == ["--cores", "4,5"] and "--frame-log" in cmd
    a.frame_log = False
    cmd = baseline.command(a, {"pass": "all", "size": 100, "scenario": "graph-whole", "rep": 1}, "v", "j", None, None)
    assert cmd[0] == sys.executable and "--frame-log" not in cmd and "watch=60" in cmd


# spec: DEV-237
def a_record_and_the_report():
    with tempfile.TemporaryDirectory() as d:
        run = {"pass": "all", "size": 100, "scenario": "search", "rep": 1, "key": "k"}
        assert baseline.record_of(run, d, 0, False, 1, {})["status"] == "failed"
        write(os.path.join(d, "x.json"), json.dumps({"summary": {"input_ms": {"p50": 5}}, "memory": {"peak": {"total_kb": 2048}}, "phases": []}))
        rec = baseline.record_of(run, d, 0, False, 1, {"binary_sha256": "s"})
        assert rec["status"] == "ok" and "time limit" in baseline.record_of(run, d, 0, True, 1, {})["reason"] and baseline.record_of(run, d, 1, False, 1, {})["status"] == "failed"
    others = [{**rec, "summary": {"input_ms": {"p50": v}}, "rep": i} for i, v in ((2, 9), (3, 30))] + [{**rec, "pass": "weak", "status": "failed"}]
    rep = baseline.report_of([rec] + others, 100, "search")
    assert rep["passes"]["all"]["metrics"]["input to frame p50 ms"] == {"median": 9, "min": 5, "max": 30, "n": 3} and rep["passes"]["weak"] == {"runs": 0, "failed": 1, "metrics": {}}
    assert rep["passes"]["all"]["metrics"]["memory peak MB"]["median"] == 2.0 and "| input to frame p50 ms | 9 (5 to 30) | - |" in baseline.markdown(rep)


# spec: DEV-237
def the_runner_records_each_run_stops_a_hung_one_and_skips_what_is_done():
    real = baseline.command, baseline.make_vault, baseline.busy_reasons, baseline.guards.sleep_lock
    out_max, baseline.OUT_MAX = baseline.OUT_MAX, 10_000  # TMPDIR may be long
    good = "import json,sys; json.dump({'summary': {}, 'phases': []}, open(sys.argv[1] + '/r.json', 'w'))"
    baseline.command = lambda a, run, vault, json_dir, weak, others: [sys.executable, "-c", good if run["rep"] == 1 else "import time; time.sleep(60)", json_dir]
    baseline.make_vault = lambda out, size: out
    baseline.busy_reasons = lambda out, load: []
    baseline.guards.sleep_lock = lambda *a: subprocess.Popen(["cat"], stdin=subprocess.PIPE, stdout=subprocess.DEVNULL)
    try:
        with tempfile.TemporaryDirectory() as d:
            write(os.path.join(d, "bin"), "shale")
            args = ["run", "--out", os.path.join(d, "o"), "--binary", os.path.join(d, "bin"), "--no-frame-log", "--sizes", "100", "--scenarios", "search", "--passes", "all", "--repeats", "2", "--limit", "1"]
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                baseline.cmd_run(baseline.parser().parse_args(args))
            assert "2 runs to do" in out.getvalue(), out.getvalue()
            done = baseline.read_results(os.path.join(d, "o", "results.jsonl"))
            assert done["all/100/search/1"]["status"] == "ok" and "time limit" in done["all/100/search/2"]["reason"], done
            with contextlib.redirect_stdout(io.StringIO()):
                baseline.cmd_run(baseline.parser().parse_args(args))
            with open(os.path.join(d, "o", "results.jsonl")) as f:
                assert len(f.readlines()) == 2
    finally:
        baseline.command, baseline.make_vault, baseline.busy_reasons, baseline.guards.sleep_lock = real
        baseline.OUT_MAX = out_max


# spec: DEV-237
def a_binary_without_the_option_is_seen_without_starting_it():
    with tempfile.TemporaryDirectory() as d:
        write(os.path.join(d, "old"), "x# shale-frame x")
        write(os.path.join(d, "new"), "x# shale-frame-log 1 clock= x")
        assert not measure.knows_frame_log(os.path.join(d, "old")) and measure.knows_frame_log(os.path.join(d, "new"))


TESTS = [v for k, v in list(globals().items()) if isinstance(v, types.FunctionType) and v.__module__ == __name__ and k not in ("raises", "write", "fake_run", "with_fake_window", "sig", "main")]


def main():
    for t in TESTS:
        try:
            t()
        except BaseException:
            print(f"failed: {t.__name__}", file=sys.stderr)
            raise
    return len(TESTS)
