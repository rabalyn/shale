"""The tests of the memory harness (#1448, DEV-201 to DEV-207), TAP lines. `memory.py selftest`, `scripts/test-perf-memory.sh`.

They start no Shale, no display and no container, run no cargo and assert nothing about speed (DEV-130): the processes are faked as a
folder of files in the shape of /proc, the facts of the guards are values, the clock is a counter. One test reads the PSS of a real
undumpable python process from inside `unshare -rn`, and says so when that cannot be done (CI).
"""
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, HERE)
import charts  # noqa: E402
import drivers  # noqa: E402
import guards  # noqa: E402
import memdata  # noqa: E402
import memory  # noqa: E402
import memsample as ms  # noqa: E402
import runenv  # noqa: E402
import state  # noqa: E402

TESTS = []
P = {"pss_interval_s": 1.0, "cheap_interval_s": 0.2, "settle_quiet_s": 30, "settle_pss_tolerance": 0.01, "settle_cpu_low_cores": 0.10, "settle_window_s": 60, "settle_timeout_s": 900, "cpu_windows_min": [15, 30]}
OLD_VAULT_HASH = "6ad68deb9f3e2eb18d3a1303d11b72a28eb70fe232d20e7590437e2b3b43e4d1"  # make-vault.py --notes 60 --links 50 --seed 5, before #1448


def test(fn):
    TESTS.append(fn)
    return fn


class Tmp:
    def __enter__(self):
        self.path = tempfile.mkdtemp(prefix="shale-memory-selftest-", dir=os.environ.get("TMPDIR") or "/var/tmp")
        return self.path

    def __exit__(self, *a):
        shutil.rmtree(self.path, ignore_errors=True)


# ---------------------------------------------------------------- a fake /proc


class FakeProc:
    """A folder of files in the shape of /proc; `Counter` is the clock."""

    def __init__(self, root):
        self.root = root

    def add(self, pid, ppid, comm, exe=None, start=1000, ticks=0, home=None, vm=(1000, 2000, 500), pss=None, kids=(), args=("x",), state="S"):
        d = os.path.join(self.root, str(pid))
        os.makedirs(os.path.join(d, "task", str(pid)), exist_ok=True)
        rest = [state, str(ppid)] + ["0"] * 9 + [str(ticks), "0"] + ["0"] * 6 + [str(start)] + ["0"] * 3
        write(d, "stat", f"{pid} ({comm}) " + " ".join(rest))
        write(d, "comm", comm + "\n")
        write(d, "cmdline", "\0".join(args) + "\0")
        write(d, "status", f"Name:\t{comm}\nVmPeak:\t{vm[1]} kB\nVmSize:\t{vm[0]} kB\nVmHWM:\t{vm[2]} kB\nVmRSS:\t{vm[2] // 2} kB\n")
        write(d, "environ", f"HOME={home}\0PATH=/bin\0" if home else "PATH=/bin\0")
        write(d, os.path.join("task", str(pid), "children"), " ".join(str(k) for k in kids))
        if pss is not None:
            write(d, "smaps_rollup", f"Rss: {pss * 2} kB\nPss: {pss} kB\n")
        if exe:
            link = os.path.join(d, "exe")
            if os.path.lexists(link):
                os.unlink(link)
            os.symlink(f"/usr/bin/{exe}", link)

    def remove(self, pid):
        shutil.rmtree(os.path.join(self.root, str(pid)))


def write(d, name, text):
    with open(os.path.join(d, name), "w") as f:
        f.write(text)


class Counter:
    def __init__(self, step=1.0):
        self.t, self.step = 5000.0, step

    def __call__(self):
        self.t += self.step
        return self.t


def tree(tmp):
    """harness 100 -> Shale 200 (HOME in the run folder) -> typst helper 201 (no HOME) + git 202 (HOME elsewhere); ffmpeg 203 reparented to
    the harness; Xvfb 300 (the harness's own infrastructure)."""
    fp = FakeProc(os.path.join(tmp, "proc"))
    run = os.path.join(tmp, "run")
    os.makedirs(run)
    fp.add(100, 1, "python3", start=900)
    fp.add(200, 100, "shale", "shale", ticks=100, home=run, pss=300000, vm=(2000000, 2500000, 400000), kids=(201, 202))
    fp.add(201, 200, "shale-source-ty", "shale-source-typst", ticks=500, pss=90000, vm=(1800000, 6400000, 200000), kids=())
    fp.add(202, 200, "git", "git", home="/somewhere/else", pss=5000)
    fp.add(203, 100, "ffmpeg", "ffmpeg", ticks=50, pss=7000)
    fp.add(300, 100, "Xvfb", "Xvfb", pss=1000)
    write(os.path.join(fp.root, "100", "task", "100"), "children", "200 203 300")
    return fp, run


def sampler(tmp, **kw):
    fp, run = tree(tmp)
    clock = Counter()
    s = ms.Sampler([200], run, P, harness_pid=100, fs=ms.ProcFS(fp.root), clock=clock, orphans_of=100, ignore=lambda: [300], **kw)
    return s, fp, run


# ---------------------------------------------------------------- the sampler: pure parts


# spec: DEV-201
@test
def kinds_and_roles():
    """kinds: shale, one per helper, one per program; the role of a helper comes from the table"""
    assert ms.kind_of("shale") == "shale" and ms.kind_of("shale-source-typst") == "helper:typst" and ms.kind_of("git") == "program:git"
    assert ms.kind_of("shale", ["shale", "--confine-exec", "--", "git"]) == "program:confine-exec"
    roles = {"typst": "Engine", "matrix": "Chat"}
    assert ms.role_of("shale", roles) == "Shale" and ms.role_of("helper:typst", roles) == "Engine" and ms.role_of("helper:new", roles) == "Other helper" and ms.role_of("program:git", roles) == "program"
    table = memory.load_cfg()["roles"]
    assert set(table.values()) <= {"Chat", "Source", "Importer", "Sink", "Engine"} and table["matrix"] == "Chat" and table["xwiki"] == "Sink" and table["dokuwiki"] == "Importer"


# spec: DEV-201
@test
def window_maximum_of_processor_time():
    """the most processor time in a window: interpolated, ended processes keep their time, a short run gives the total and window_filled false"""
    a = [(0, 0.0), (600, 0.0), (1200, 600.0), (3600, 600.0)]  # 600 s of work between minute 10 and 20
    best, filled = ms.max_in_window([a], 900, 3600)
    assert filled and abs(best - 600.0) < 1e-6, best
    best, filled = ms.max_in_window([a], 300, 3600)
    assert filled and abs(best - 300.0) < 1e-6, best  # 300 s of the 600 fit into any 5 minutes
    b = [(0, 0.0), (100, 50.0)]  # a process that ended at t = 100 keeps its 50 s in the sum
    best, filled = ms.max_in_window([a, b], 900, 3600)
    assert abs(best - 600.0) < 1e-6, best
    best, filled = ms.max_in_window([a], 7200, 3600)
    assert not filled and best == 600.0, (best, filled)
    assert ms.interp([(10, 1.0), (20, 3.0)], 15) == 2.0 and ms.interp([(10, 1.0)], 5) == 0.0 and ms.interp([(10, 1.0), (20, 3.0)], 99) == 3.0


# spec: DEV-201
@test
def processor_time_per_kind_keeps_ended_processes():
    """the processor time of a kind: total with the processes that ended, the 15 and 30 minute windows, the flag"""
    class M:
        def __init__(self, kind, cpu):
            self.kind, self.cpu = kind, cpu

    ms_ = [M("helper:x", [(0, 0.0), (60, 30.0)]), M("helper:x", [(60, 0.0), (120, 20.0)]), M("shale", [(0, 0.0), (120, 5.0)])]
    out = ms.cpu_summary(ms_, [15, 30], 120)
    assert out["helper:x"]["total_s"] == 50.0 and out["helper:x"]["procs"] == 2
    assert out["helper:x"]["max_15min_s"] == 50.0 and out["helper:x"]["window_15min_filled"] is False
    long = ms.cpu_summary([M("helper:x", [(0, 0.0), (3600, 360.0)])], [15, 30], 3600)["helper:x"]
    assert long["window_15min_filled"] and abs(long["max_15min_s"] - 90.0) < 1e-6 and abs(long["max_30min_s"] - 180.0) < 1e-6, long


def rows(totals, cpu_per_s=0, kinds=None):
    return [{"t": float(i), "total": t, "kinds": kinds or {"shale": t}, "n": 1, "unreadable": [], "cpu": i * cpu_per_s * ms.CLK} for i, t in enumerate(totals)]


# spec: DEV-201
@test
def settled_is_quiet_for_30_seconds_then_the_median_of_60():
    """settled: processor use low and PSS within 1 % for 30 s, then 60 s of samples, the median; a late rise is not the value"""
    series = rows([100000 + (i % 7) * 1000 for i in range(60)] + [200000 + (i % 3) * 100 for i in range(120)])
    st = ms.find_settled(series, P)
    assert st["state"] == "settled", st
    assert 199000 <= st["values"]["total_kb"] <= 200300 and st["quiet_at_s"] >= 60, st
    assert st["values"]["kinds_kb"]["shale"] == st["values"]["total_kb"]
    assert ms.find_settled(series[:100], P, final=False)["state"] == "waiting"


# spec: DEV-201
@test
def settled_needs_low_processor_use_and_says_when_it_does_not_settle():
    """a busy processor, or a memory that keeps changing, is `did-not-settle` with the values of the last window; unreadable PSS is said"""
    busy = rows([100000] * 200, cpu_per_s=1.0)
    st = ms.find_settled(busy, P)
    assert st["state"] == "did-not-settle" and st["values"]["total_kb"] == 100000, st
    growing = rows([100000 + i * 2000 for i in range(200)])
    assert ms.find_settled(growing, P)["state"] == "did-not-settle"
    blind = rows([None] * 50)
    assert ms.find_settled(blind, P)["reason"] == "PSS could not be read"


# spec: DEV-201
@test
def peak_is_the_sample_with_the_highest_total_and_its_parts():
    """peak: the highest total PSS with the parts at that moment"""
    s = rows([100, 500, 300])
    s[1]["kinds"] = {"shale": 200, "helper:typst": 300}
    pk = ms.peak_of(s)
    assert pk["total_kb"] == 500 and pk["kinds_kb"] == {"helper:typst": 300, "shale": 200}
    assert ms.peak_of(rows([None, None])) is None


# ---------------------------------------------------------------- the sampler on a fake /proc


# spec: DEV-201
@test
def the_tree_is_found_with_kinds_reparented_children_and_kernel_peaks():
    """root, helper, program and a child handed to the harness are sampled; the harness's own Xvfb is not; ended processes keep their values"""
    with Tmp() as tmp:
        s, fp, run = sampler(tmp)
        assert s.step() == 3
        kinds = {m.kind for m in s.members.values()}
        assert kinds == {"shale", "helper:typst", "program:ffmpeg"}, kinds
        assert s.series[-1]["total"] == 300000 + 90000 + 7000 and s.series[-1]["kinds"]["helper:typst"] == 90000
        assert any("outside the run folder" in v for v in s.skipped.values()), s.skipped  # git: HOME is not in the run folder
        assert not any("else" in v for v in s.skipped.values()), s.skipped  # /somewhere/else: a home is named after its owner, and a record with that name is refused
        fp.add(201, 200, "shale-source-ty", "shale-source-typst", ticks=900, pss=90000, vm=(1800000, 7000000, 250000))
        s.step()
        fp.remove(201)
        write(os.path.join(fp.root, "200", "task", "200"), "children", "")
        s.step()
        res = s.results()
        kp = res["kernel_peaks"]["helper:typst"]
        assert kp["vmpeak_kb"] == 7000000 and kp["vmhwm_kb"] == 250000 and kp["procs"] == 1, kp
        assert res["cpu"]["helper:typst"]["total_s"] == 900 / ms.CLK, res["cpu"]
        assert res["pss_ok"] and res["peak"]["total_kb"] == 397000 and res["skipped"]


# spec: DEV-201
@test
def a_foreign_process_or_a_wrong_home_is_refused():
    """a root that the harness did not start, or whose HOME is not in the run folder, is refused; nothing of it is read"""
    with Tmp() as tmp:
        fp, run = tree(tmp)
        fs = ms.ProcFS(fp.root)
        fp.add(400, 1, "firefox", "firefox", home=run, pss=1)  # not a descendant of the harness
        for pid, what in ((400, "not started by the harness"), (999, "cannot be read")):
            try:
                ms.check_root(fs, pid, 100, run)
                raise AssertionError("not refused")
            except ms.Refused as e:
                assert what in str(e), str(e)
        fp.add(401, 100, "shale", "shale", home="/home/someone/else", pss=1)
        fp.add(402, 100, "shale", "shale", pss=1)  # HOME not readable
        for pid, what in ((401, "outside the run folder"), (402, "HOME cannot be read")):
            try:
                ms.check_root(fs, pid, 100, run)
                raise AssertionError("not refused")
            except ms.Refused as e:
                assert what in str(e), str(e)
        assert ms.check_root(fs, 200, 100, run) == (200, 1000)
        r = subprocess.run([sys.executable, os.path.join(HERE, "memsample.py"), "--pid", "1", "--home", run, "--seconds", "1", "--out", os.path.join(tmp, "o.json")], capture_output=True, text=True)
        assert r.returncode == 3 and "refused" in r.stderr, (r.returncode, r.stderr)


# spec: DEV-201
@test
def an_unreadable_pss_is_null_with_the_reason_and_the_run_is_not_ok():
    """no smaps_rollup: the sample's total is null, the reason is recorded, pss_ok is false, never a 0"""
    with Tmp() as tmp:
        s, fp, run = sampler(tmp)
        os.unlink(os.path.join(fp.root, "200", "smaps_rollup"))
        s.step()
        assert s.series[-1]["total"] is None and "shale" in s.series[-1]["unreadable"]
        res = s.results()
        assert res["pss_ok"] is False and any("smaps_rollup" in k for k in res["problems"]) and res["peak"] is None


# spec: DEV-201
@test
def the_real_pss_of_an_undumpable_process_is_read_inside_a_user_namespace():
    """a python child with PR_SET_DUMPABLE 0 is refused from outside and read from inside `unshare -rn` (skipped where unshare does not work)"""
    if subprocess.run(["unshare", "-rn", "true"], capture_output=True).returncode != 0:
        return "skipped: unshare -rn does not work here"
    code = (
        "import sys,os,subprocess,time,json\nsys.path.insert(0,sys.argv[1]);import memsample as ms\nrun=sys.argv[2]\n"
        "c=subprocess.Popen([sys.executable,'-c','import ctypes,time;ctypes.CDLL(None).prctl(4,0,0,0,0);b=bytearray(20<<20);print(1,flush=True);time.sleep(60)'],env={'HOME':run,'PATH':os.environ['PATH']},stdout=subprocess.PIPE)\n"
        "c.stdout.readline();p=dict(sys.argv and %r);s=ms.Sampler([c.pid],run,p);s.step();s.step();r=s.results();c.kill()\n"
        "print(json.dumps({'ok':r['pss_ok'],'kb':r['peak']['total_kb'] if r['peak'] else 0}))\n" % dict(P, pss_interval_s=0.0)
    )
    with Tmp() as tmp:
        out = subprocess.run(["unshare", "-rn", sys.executable, "-c", code, HERE, tmp], capture_output=True, text=True, timeout=120)
        got = json.loads(out.stdout.strip().splitlines()[-1])
        assert got["ok"] and got["kb"] > 10000, (out.stdout, out.stderr[-300:])
        outside = subprocess.run([sys.executable, "-c", code.replace("s=ms.Sampler", "s=ms.Sampler"), HERE, tmp], capture_output=True, text=True, timeout=120)
        assert outside.returncode != 0 and "Refused" in outside.stderr, outside.stderr[-300:]  # the HOME of the undumpable child cannot be read from outside


# ---------------------------------------------------------------- the data file


def sample_record(point="A2", part="A", run=1, outcome="ok", kinds=None, reason="", helpers=None):
    kinds = kinds or {"shale": 420000}
    roles = {"shale": "Shale", **{k: v[0] for k, v in (helpers or {}).items()}}
    kp = {k: {"vmhwm_kb": 500000, "vmpeak_kb": (helpers or {}).get(k, ("", 0, 2400000))[2], "vmsize_max_kb": 2400000, "procs": 1} for k in roles}
    cpu = {k: {"total_s": 40.0, "max_15min_s": 30.0, "window_15min_filled": True, "max_30min_s": 40.0, "window_30min_filled": False, "procs": 1} for k in roles}
    ok = outcome == "ok"
    return {"schema": 1, "point": point, "part": part, "stage": 1, "run": run, "title": "1,000 notes (base)" if point == "A2" else f"point {point}", "params": {"notes": 1000, "driver": "settle"},
            "shale": {"version": "0.9.0", "commit": "abc1234", "profile": "release"}, "machine": {"cpu": "Test CPU", "cores": 8, "memory_kb": 16000000, "kernel": "6.1.0", "renderer": "software"},
            "date": "2026-12-16", "outcome": outcome, "reason": reason, "pss_ok": ok, "settled": {"total_kb": sum(kinds.values()), "kinds_kb": kinds} if ok else None,
            "peak": {"total_kb": int(sum(kinds.values()) * 1.3), "kinds_kb": {k: int(v * 1.3) for k, v in kinds.items()}, "at_s": 5.0} if ok else None, "kernel_peaks": kp, "cpu": cpu, "roles": roles,
            "profile_disk": {"parts_bytes": {"vault": 1}}, "durations": {"run_s": 100.0}, "disturbances": []}


# spec: DEV-203
@test
def the_validator_accepts_a_good_record_and_refuses_paths_host_and_user_names():
    """validate: schema, outcome words, an absolute path, a host name, a user name, an ok run without PSS"""
    good = sample_record()
    assert memdata.validate(good, words=["myhost"]) == []
    bad = json.loads(json.dumps(good))
    bad["reason"] = "see /home/someone/notes/x.md"
    assert any("absolute path" in p for p in memdata.validate(bad, words=[]))
    bad = json.loads(json.dumps(good))
    bad["machine"]["kernel"] = "6.1.0 on myhost"
    assert any("myhost" in p for p in memdata.validate(bad, words=["myhost"]))
    bad = json.loads(json.dumps(good))
    bad["params"] = {"C:\\Users\\x": 1}
    assert any("absolute path" in p for p in memdata.validate(bad, words=[]))
    bad = json.loads(json.dumps(good))
    bad["outcome"] = "fine"
    assert any("outcome" in p for p in memdata.validate(bad, words=[]))
    bad = json.loads(json.dumps(good))
    bad["pss_ok"] = False
    assert any("ok run" in p for p in memdata.validate(bad, words=[]))
    assert memdata.validate(sample_record(outcome="skipped", reason="ffmpeg not found"), words=[]) == []
    assert any("reason" in p for p in memdata.validate(sample_record(outcome="failed"), words=[]))
    assert any("unknown key" in p for p in memdata.validate({**good, "hostname": "x"}, words=[]))
    assert memdata.scrub("failed: /var/tmp/x/y.md missing") == "failed: <path> missing"
    assert memdata.forbidden_words() is not None


# spec: DEV-203
@test
def append_writes_at_once_and_a_half_last_line_is_dropped_on_the_next_start():
    """append validates and fsyncs; repair cuts a half line after a crash and never touches the earlier ones; a refused record leaves the file as it was"""
    with Tmp() as tmp:
        path = os.path.join(tmp, "memory.jsonl")
        memdata.append(path, sample_record(run=1))
        memdata.append(path, sample_record(run=2))
        before = open(path, "rb").read()
        with open(path, "ab") as f:
            f.write(b'{"schema":1,"poi')
        assert memdata.repair(path) is True and open(path, "rb").read() == before
        assert memdata.repair(path) is False and len(memdata.load(path)) == 2
        try:
            memdata.append(path, {**sample_record(), "outcome": "nope"})
            raise AssertionError("not refused")
        except ValueError:
            pass
        assert open(path, "rb").read() == before


# spec: DEV-203
@test
def the_resume_key_has_the_build_so_two_builds_are_never_mixed():
    """done_keys: point, run, parameters, version and commit; --retry-failed makes the failed ones due again"""
    a, b = sample_record(run=1), sample_record(run=2, outcome="failed", reason="hung")
    keys = memdata.done_keys([a, b])
    assert memdata.resume_key(a) in keys and memdata.resume_key(b) in keys
    assert memdata.resume_key(b) not in memdata.done_keys([a, b], retry_failed=True)
    other = json.loads(json.dumps(a))
    other["shale"]["commit"] = "def5678"
    assert memdata.resume_key(other) not in keys
    other = json.loads(json.dumps(a))
    other["params"]["notes"] = 500
    assert memdata.resume_key(other) not in keys


# ---------------------------------------------------------------- the table, the plan, the dry run


# spec: DEV-207, DEV-212
@test
def the_table_is_valid_and_a_stage_is_planned_and_resumed():
    """points.toml loads; the plan lists the runs still missing for this build; a recorded skipped point drops all its runs; a failed run returns with --retry-failed"""
    cfg = memory.load_cfg()
    assert len({p["id"] for p in cfg["point"]}) == len(cfg["point"]) and cfg["guards"]["min_free_gb"] == 50 and cfg["run"]["stop_s"] == 7200
    pts = memory.select(cfg, None, 1)
    old = [p["id"] for p in pts if p["part"] not in ("C", "E", "H") or p["id"] in ("H2", "H3")]
    old = [i for i in old if i != "D14"]
    assert old == ["A2", "D2", "D3", "D5", "D6", "H2", "H3"]
    assert {p["id"] for p in pts if p["part"] == "C" or p["id"] == "D14"} == {f"{c}-{s}" for c in ("C2", "C4", "C5") for s in ("small", "medium", "large", "very-large")} | {"C6-small", "C6-large", "C7-small", "C7-medium", "C7-large", "C8-small", "C8-medium", "C8-large", "D14"}
    pts = [p for p in pts if p["id"] in old]
    build = {"version": "0.9.0", "commit": "abc1234", "profile": "release"}
    a2 = [p for p in pts if p["id"] == "A2"]
    params = runone_params(a2[0], cfg)
    recs = [{**sample_record(run=1), "params": params}, {**sample_record(run=2, outcome="failed", reason="hung"), "params": params}]
    todo = memory.plan(a2, cfg["run"], recs, build, False)
    assert todo == []  # a record of a file of before has no attempt id and counts as a complete one (nothing says otherwise)
    assert len(memory.plan(a2, cfg["run"], recs, {**build, "commit": "other"}, False)) == 5  # another build: all runs
    full = [{**sample_record(run=n, outcome="failed" if n == 2 else "ok", reason="hung" if n == 2 else ""), "params": params, "attempt": {"id": "a1", "runs": 5}, "harness": {"b": "1"}} for n in range(1, 6)]
    assert memory.plan(a2, cfg["run"], full, build, False) == []  # a failed run inside a complete attempt is recorded and skipped
    assert [n for _, n in memory.plan(a2, cfg["run"], full, build, True)] == [1, 2, 3, 4, 5]  # --retry-failed repeats the whole point
    assert [n for _, n in memory.plan(a2, cfg["run"], full[:3], build, False)] == [1, 2, 3, 4, 5]  # a crash after run 3: all again under a new attempt
    other = [{**r, "harness": {"b": "2"}} if r["run"] == 3 else r for r in full]
    assert len(memory.plan(a2, cfg["run"], other, build, False)) == 5  # another state of the harness inside one attempt: not complete
    skipped = [{**sample_record(point="D2", part="D", run=1, outcome="skipped", reason="no typst"), "params": runone_params(pts[1], cfg)}]
    assert memory.plan([pts[1]], cfg["run"], skipped, build, False) == []
    assert memory.plan([pts[1]], cfg["run"], skipped, build, True) == []
    half = [{**sample_record(point="D2", part="D", run=n, outcome=o, reason="x"), "params": skipped[0]["params"], "attempt": {"id": "a1", "runs": 2}} for n, o in ((1, "failed"), (2, "skipped"))]
    assert memory.plan([pts[1]], cfg["run"], half, build, False) == []
    assert memory.plan([pts[1]], cfg["run"], half, build, True) != []  # run 1 failed and run 2 was skipped because of it: --retry-failed makes the point again
    good = [{**r, "outcome": "ok" if r["run"] == 1 else "skipped", "attempt": {"id": "a2", "runs": 2}} for r in half]
    assert memory.plan([pts[1]], cfg["run"], half + good, build, True) == []
    try:
        memory.select(cfg, "A2,Z9")
        raise AssertionError("unknown point")
    except ValueError:
        pass


def runone_params(p, cfg):
    import runone

    return runone.point_params(p, cfg["run"])


# spec: DEV-207
@test
def the_dry_run_uses_small_sizes_one_run_and_short_waits():
    """apply_dry: every point once at the small sizes where it has the parameter, the shortened sampler and stop time; the table itself is unchanged"""
    cfg = memory.load_cfg()
    big, small = memory.apply_dry(cfg, cfg["point"])
    by = {p["id"]: p for p in small}
    assert all(p["runs"] == 1 for p in small if p["driver"] != "acct-sync" and p.get("mode") != "first-restart") and by["C1-medium"]["runs"] == 2 and by["C1-medium"]["first_runs"] == 1 and by["C1-medium"]["size"] == "tiny" and by["A4"]["notes"] == 100 and by["D1"]["book_pages"] == 10 and by["A6"]["pictures"] == 20 and by["D8"]["video_height"] == 360
    assert "pictures" not in by["A2"] and big["sampler"]["settle_quiet_s"] == 5 and big["run"]["stop_s"] == 300
    assert cfg["sampler"]["settle_quiet_s"] == 30 and cfg["point"][3]["notes"] == 50000


# spec: DEV-204
@test
def every_point_has_a_known_driver_and_the_sizes_the_plan_names():
    """the points of the plan: A1-A6, B1-B5, D1-D13 (not D14), the stages of the plan, B and A5/A6 as asked"""
    cfg = memory.load_cfg()
    ids = [p["id"] for p in cfg["point"] if p["part"] in ("A", "B", "D") and p["id"] != "D14"]
    assert ids == [f"A{i}" for i in range(1, 7)] + [f"B{i}" for i in range(1, 6)] + [f"D{i}" for i in range(1, 11)] + ["D11", "D11-all", "D12", "D12-all", "D13", "D13-all"]
    by = {p["id"]: p for p in cfg["point"]}
    assert by["A2"]["runs"] == 5 and by["A2"]["stage"] == 1 and by["A6"]["pictures"] == 5000 and by["A6"]["pdfs"] == 500 and by["D2"]["book_pages"] == 500 and by["D5"]["book_pages"] == 100
    assert by["D10"]["tabs"] == 50 and by["D13"]["graph_notes"] == 50000 and by["D13"]["graph_show_all"] is False and by["D13-all"]["graph_show_all"] is True and by["D3"]["template"] == by["D6"]["template"] == "thesis/thesis-book" and by["D8"]["video_height"] == 2160 and by["B1"]["feature"] == "git"


# ---------------------------------------------------------------- guards


def facts(**kw):
    return {"builders": [], "lock": "no", "slots": "0", "free_gb": 400.0, "mem_mb": 60000, "other_shales": 0, "psi": 0.5, **kw}


# spec: DEV-202
@test
def each_guard_refuses_with_a_reason():
    """before a run: a build or test program, the test lock, build slots, less than 50 GB, too little memory (naming another Shale)"""
    assert guards.evaluate(facts(), 50, 2000) == []
    assert "cargo" in guards.evaluate(facts(builders=["cargo", "rustc"]), 50, 2000)[0]
    assert "test lock" in guards.evaluate(facts(lock="yes"), 50, 2000)[0]
    assert guards.evaluate(facts(lock="yes"), 50, 2000, own_lock_held=True) == []
    assert "2 build slot" in guards.evaluate(facts(slots="2"), 50, 2000)[0]
    assert "only 49.0 GB" in guards.evaluate(facts(free_gb=49.0), 50, 2000)[0]
    why = guards.evaluate(facts(mem_mb=1000, other_shales=1), 50, 2000)
    assert "MemAvailable is 1000 MB" in why[0] and "another shale process" in why[0]
    c = guards.classify(facts(free_gb=1.0, builders=["rustc"], mem_mb=10), 50, 2000)
    assert c["disk"] and c["busy"] and c["memory"]


# spec: DEV-202
@test
def the_guards_during_a_run_end_it_for_memory_and_stop_the_stage_for_disk():
    """during: less than 50 GB is `disk`; MemAvailable below the floor or memory pressure above the limit is `memory`"""
    lim = {"min_free_gb": 50, "mem_floor_mb": 4096, "psi_some_avg10_max": 30.0}
    assert guards.during(facts(), lim) is None
    assert guards.during(facts(free_gb=10.0), lim)[0] == "disk"
    assert guards.during(facts(mem_mb=3000), lim)[0] == "memory" and "became tight" in guards.during(facts(mem_mb=3000), lim)[1]
    assert guards.during(facts(psi=45.0), lim)[0] == "memory"
    assert guards.during(facts(free_gb=1.0, mem_mb=1), lim)[0] == "disk"


# spec: DEV-202
@test
def the_facts_are_read_from_proc_files_by_name_only():
    """builders and other shales come from comm files; MemAvailable and the pressure from their files; the test lock from the script"""
    with Tmp() as tmp:
        for pid, comm in ((10, "cargo"), (11, "rustc"), (12, "shale"), (13, "bash")):
            os.makedirs(os.path.join(tmp, str(pid)))
            write(os.path.join(tmp, str(pid)), "comm", comm + "\n")
        assert guards.builders(tmp) == ["cargo", "rustc"] and guards.other_shales(tmp, own=[]) == 1 and guards.other_shales(tmp, own=[12]) == 0
        write(tmp, "meminfo", "MemTotal: 100 kB\nMemAvailable:   8388608 kB\n")
        assert guards.mem_available_mb(os.path.join(tmp, "meminfo")) == 8192
        write(tmp, "psi", "some avg10=12.50 avg60=1.00 avg300=0.10 total=5\nfull avg10=1.00 avg60=0 avg300=0 total=1\n")
        assert guards.psi_memory(os.path.join(tmp, "psi")) == 12.5 and guards.psi_memory(os.path.join(tmp, "none")) == 0.0
        script = os.path.join(tmp, "lock.sh")
        write(tmp, "lock.sh", '#!/bin/sh\ncase $1 in probe) echo yes;; slots) echo 2;; esac\n')
        os.chmod(script, 0o755)
        assert guards.lock_state(script) == ("yes", "2") and guards.lock_state(os.path.join(tmp, "missing")) == ("?", "?")


# ---------------------------------------------------------------- folders, state


# spec: DEV-202
@test
def cleanup_removes_only_its_own_folder_and_follows_no_symlink():
    """RunFolders removes what it made; a folder replaced by a link is left alone; a link inside is unlinked, its target kept; a dot folder of HOME is refused"""
    with Tmp() as tmp:
        precious = os.path.join(tmp, "precious")
        os.makedirs(precious)
        write(precious, "keep.txt", "x")
        base = os.path.join(tmp, "base")
        os.makedirs(base)
        other = os.path.join(base, "shale-memory-not-ours")
        os.makedirs(other)
        f = runenv.RunFolders(base, home=os.path.join(tmp, "home"))
        a, b = f.make(), f.make()
        os.symlink(precious, os.path.join(a, "link-to-precious"))
        assert f.remove(a) is True and not os.path.exists(a) and os.path.exists(os.path.join(precious, "keep.txt"))
        shutil.rmtree(b)
        os.symlink(precious, b)
        assert f.cleanup() == [b] and os.path.exists(os.path.join(precious, "keep.txt")) and os.path.isdir(other)
        home = os.path.join(tmp, "home")
        os.makedirs(os.path.join(home, ".cache"))
        try:
            runenv.RunFolders(os.path.join(home, ".cache"), home=home)
            raise AssertionError("not refused")
        except ValueError as e:
            assert "dot folder" in str(e)


# spec: DEV-202
@test
def a_stale_run_folder_is_removed_only_when_it_is_the_harness_own_and_its_process_is_gone():
    """remove_stale: marker, this user, directly in the parent, no link, recorded process gone (pid and start time)"""
    with Tmp() as tmp:
        parent = os.path.join(tmp, "parent")
        proc = os.path.join(tmp, "proc")
        os.makedirs(parent)
        fp = FakeProc(proc)
        fp.add(500, 1, "python3", start=777)

        def folder(name, mark):
            d = os.path.join(parent, name)
            os.makedirs(d)
            if mark is not None:
                write(d, runenv.MARKER, json.dumps({**mark, "uid": os.getuid()}))
            return d

        gone = folder("shale-memory-gone", {"pid": 4242, "start": 1})
        reused = folder("shale-memory-reused", {"pid": 500, "start": 1})  # the pid exists but is another process now
        alive = folder("shale-memory-alive", {"pid": 500, "start": 777})
        nomark = folder("shale-memory-nomark", None)
        foreign = folder("unrelated-folder", {"pid": 4242, "start": 1})
        link = os.path.join(parent, "shale-memory-link")
        os.symlink(gone, link)
        removed = runenv.remove_stale(parent, proc)
        assert sorted(removed) == ["shale-memory-gone", "shale-memory-reused"], removed
        assert os.path.isdir(alive) and os.path.isdir(nomark) and os.path.isdir(foreign) and os.path.islink(link)


# spec: DEV-207
@test
def status_stop_and_the_instance_lock():
    """one instance (flock), a status file replaced atomically, the status line, stop only for the recorded pid and start time, the time left"""
    with Tmp() as tmp:
        sdir = state.state_dir(tmp)
        assert oct(os.stat(sdir).st_mode & 0o777) == "0o700"
        lock = state.InstanceLock(sdir)
        assert lock.acquire() and state.InstanceLock(sdir).held_elsewhere() and not state.InstanceLock(sdir).acquire()
        proc = os.path.join(tmp, "proc")
        FakeProc(proc).add(os.getpid(), 1, "python3", start=321)
        st = {"stage": "stage 1", "pid": os.getpid(), "start": 321, "state": "running", "done": 3, "failed": 1, "skipped": 2, "left": 9, "current": {"point": "D2", "run": 2, "since": 0}, "est_left_s": 7200}
        state.write_status(sdir, st)
        assert state.read_status(sdir) == st and not [n for n in os.listdir(sdir) if n.endswith(".tmp")]
        line = state.status_line(st, proc)
        assert "3 done, 1 failed, 2 skipped, 9 left" in line and "D2 run 2" in line and "2.0 h left" in line and "alive" in line, line
        assert "not running" in state.status_line({**st, "start": 1}, proc)
        assert state.stop({**st, "start": 1}, proc) == "no stage is running" and state.stop(None) == "no stage is running"
        recs = [sample_record()]
        recs[0]["durations"]["run_s"] = 600.0
        left = state.seconds_left([{"id": "A2", "minutes": 15, "runs": 5}, {"id": "D2", "minutes": 30, "runs": 3}], recs)
        assert left == 600.0 + 600.0, left  # A2 from its measured run, D2 from the table (30 min / 3 runs)


# ---------------------------------------------------------------- what a run needs


# spec: DEV-204
@test
def the_profile_the_helpers_and_the_commands_are_built_as_shale_stores_and_finds_them():
    """config: enabled_addons (and the system TeX for LaTeX); the helper and its files beside a copy of shale; the export commands; missing tools are skipped, never downloaded"""
    cfg = memory.load_cfg()
    by = {p["id"]: p for p in cfg["point"]}
    assert drivers.config_text(by["A2"]) == "" and drivers.config_text(by["B2"]) == 'enabled_addons = ["typst"]\n'
    assert 'engine = "System"' in drivers.config_text(by["D3"]) and drivers.point_addons(by["D4"]) == [] and drivers.point_addons(by["B5"]) == ["dokuwiki"]
    assert "--repo" in drivers.vault_args(by["B1"], cfg["run"]) and "--pictures" in drivers.vault_args(by["A5"], cfg["run"]) and "--book-pages" in drivers.vault_args(by["D2"], cfg["run"])
    assert drivers.vault_args(by["A2"], cfg["run"])[:2] == ["--notes", "1000"]
    cmd = drivers.export_command("/x/shale", "/x/v", by["D3"], "/x/out")
    assert cmd[1:4] == ["export", "pdf", os.path.join("/x/v", "Buch")] and "--engine" in cmd and cmd[cmd.index("--engine") + 1] == "latex" and "--instance" in cmd and cmd[cmd.index("--instance") + 1] == "never"
    assert drivers.export_command("/x/shale", "/x/v", by["D4"], "/x/out")[1:3] == ["export", "docx"]
    with Tmp() as tmp:
        addons = os.path.join(tmp, "addons")
        os.makedirs(os.path.join(addons, "shale-source-typst.fonts"))
        for n in ("shale-source-typst", "shale-source-typst.toml", "shale-source-matrix"):
            write(addons, n, "x")
        binary = os.path.join(tmp, "shale-build")
        write(tmp, "shale-build", "elf")
        os.makedirs(os.path.join(tmp, "r"))
        shale = drivers.install_bin(os.path.join(tmp, "r"), binary, addons, by["B2"])
        names = sorted(os.listdir(os.path.dirname(shale)))
        assert names == ["shale", "shale-source-typst", "shale-source-typst.fonts", "shale-source-typst.toml"], names  # no other helper: the base has none
        assert drivers.missing_needs(by["B2"], addons, {}) == [] and "typst" in drivers.missing_needs(by["D2"], None, {})[0]
        why = drivers.missing_needs(by["D7"], addons, {"ffmpeg": os.path.join(tmp, "nowhere")})
        assert why and "ffmpeg was not found" in why[0] and "nothing is downloaded" in why[0]
        exe = os.path.join(tmp, "ffmpeg")
        write(tmp, "ffmpeg", "#!/bin/sh\n")
        os.chmod(exe, 0o755)
        assert drivers.missing_needs(by["D7"], addons, {"ffmpeg": tmp}) == [] and drivers.find_tool("ffmpeg", {"ffmpeg": exe}) == tmp
        assert drivers.missing_needs(by["D9"], addons, {}) == [] and drivers.missing_needs(by["D11"], addons, {}) == []
        write(tmp, "d", "x" * 10)
        assert drivers.dir_size(tmp) > 10


# ---------------------------------------------------------------- vaults


def tree_hash(root):
    h = hashlib.sha256()
    for dp, dn, fn in os.walk(root):
        dn.sort()
        for f in sorted(fn):
            p = os.path.join(dp, f)
            with open(p, "rb") as fh:
                h.update(os.path.relpath(p, root).encode() + b"\0" + fh.read() + b"\0")
    return h.hexdigest()


def make_vault(dest, *args):
    subprocess.run([sys.executable, os.path.join(ROOT, "scripts", "perf-window", "make-vault.py"), dest, *args], check=True, stdout=subprocess.DEVNULL)


# spec: DEV-204
@test
def the_vault_additions_are_reproducible_and_the_old_output_is_unchanged():
    """--pictures/--pdfs/--book-pages: the same bytes twice, the files asked for, real PNG and PDF headers, a book with headings, tables, formulas and footnotes; no option: the old bytes"""
    with Tmp() as tmp:
        make_vault(os.path.join(tmp, "old"), "--notes", "60", "--links", "50", "--seed", "5")
        assert tree_hash(os.path.join(tmp, "old")) == OLD_VAULT_HASH
        args = ["--notes", "40", "--links", "30", "--seed", "9", "--pictures", "12", "--pdfs", "3", "--book-pages", "20", "--book-pictures", "5"]
        make_vault(os.path.join(tmp, "a"), *args)
        make_vault(os.path.join(tmp, "b"), *args)
        assert tree_hash(os.path.join(tmp, "a")) == tree_hash(os.path.join(tmp, "b"))
        a = os.path.join(tmp, "a")
        pics = sorted(os.listdir(os.path.join(a, "Anhang", "Bilder")))
        assert len(pics) == 12 and len(os.listdir(os.path.join(a, "Anhang", "PDF"))) == 3 and len(os.listdir(os.path.join(a, "Buch", "Bilder"))) == 5
        png = open(os.path.join(a, "Anhang", "Bilder", pics[0]), "rb").read()
        assert png[:8] == b"\x89PNG\r\n\x1a\n" and int.from_bytes(png[16:20], "big") == 1600 and int.from_bytes(png[20:24], "big") == 1200
        assert len({hashlib.sha256(open(os.path.join(a, "Anhang", "Bilder", p), "rb").read()).hexdigest() for p in pics}) == 12  # no two files alike
        pdf = open(os.path.join(a, "Anhang", "PDF", "dokument-0001.pdf"), "rb").read()
        assert pdf.startswith(b"%PDF-1.4") and pdf.count(b"/Type /Page ") == 6 and pdf.rstrip().endswith(b"%%EOF")
        assert pdf.count(b"%PDF") == 1 and int(pdf[pdf.rindex(b"startxref") + 10 :].split()[0]) == pdf.index(b"xref\n0 ")
        wall = open(os.path.join(a, "Bilderwand.md"), encoding="utf-8").read()
        assert wall.count("![[Anhang/Bilder/") == 12
        chapters = sorted(f for f in os.listdir(os.path.join(a, "Buch")) if f.endswith(".md") and f != "Buch.md")
        text = "".join(open(os.path.join(a, "Buch", c), encoding="utf-8").read() for c in chapters)
        assert len(chapters) == 4 and "\n## " in text and "| Name | Wert |" in text and "$$" in text and "[^k1-1]:" in text and text.count("![[Buch/Bilder/") == 5
        assert "---\ntitle: Das Buch" in open(os.path.join(a, "Buch-Einzelnote.md"), encoding="utf-8").read()
        assert open(os.path.join(a, "Buch", "Buch.md"), encoding="utf-8").read().startswith("---\ntitle: Das Buch")


# ---------------------------------------------------------------- charts


# spec: DEV-205
@test
def charts_are_deterministic_by_role_and_show_failed_points_as_text():
    """same data, same bytes; one colour per role in a fixed order whatever is present; a failed or skipped point is text, not a zero bar; whisker; light colours first"""
    recs = []
    for i, f in enumerate((0.9, 1.0, 1.1)):
        recs.append(sample_record("A2", "A", i + 1, kinds={"shale": int(500000 * f)}))
        recs.append(sample_record("D2", "D", i + 1, kinds={"shale": int(900000 * f), "helper:typst": int(2400000 * f)}, helpers={"helper:typst": ("Engine", 100, 6400000)}))
    recs.append(sample_record("A4", "A", 1, outcome="longer-than", reason="longer than 2 hours"))
    recs[-1]["longer_than_s"] = 7200
    recs.append(sample_record("D7", "D", 1, outcome="skipped", reason="ffmpeg was not found"))
    first, second = charts.make_all(recs), charts.make_all(json.loads(json.dumps(recs)))
    assert first == second and sorted(first) == ["memory-address-space.md", "memory-address-space.svg", "memory-checks.md", "memory-cpu.md", "memory-cpu.svg", "memory-idle.md", "memory-peak.md", "memory-peak.svg", "memory-settled.md", "memory-settled.svg", "memory-small-computer.md"]
    svg = first["memory-settled.svg"]
    assert 'class="r0"' in svg and 'class="r5"' in svg and 'class="r1"' not in svg  # Shale is slot 0 and Engine slot 5 however many roles are present
    only_shale = charts.make_all([r for r in recs if r["point"] == "A2"])["memory-settled.svg"]
    assert 'class="r0"' in only_shale and 'class="r5"' not in only_shale
    assert "not measured (1 run): longer than 2 hours" in svg and "not measured (1 run): skipped: ffmpeg was not found" in svg
    assert svg.count('class="wk"') == 2 and svg.index("<style>") < svg.index("@media (prefers-color-scheme: dark)") and ".bg{fill:#ffffff}" in svg
    assert 'width="0.0"' not in svg and "fill-opacity" in svg
    md = first["memory-settled.md"]
    assert "| A4 |" in md and "not measured" in md and "| D2 |" in md and "helper:typst" in md
    assert "6,250 MB" in first["memory-address-space.md"] and "| typst |" in first["memory-address-space.md"]
    assert "Engine" in first["memory-cpu.md"] or "typst" in first["memory-cpu.md"]
    assert charts.LIGHT[0] == "#257de0" and len(charts.LIGHT) == len(charts.DARK) == len(charts.ROLE_ORDER) == 8
    assert "no helper" in charts.make_all([r for r in recs if r["point"] == "A2"])["memory-cpu.svg"]


# ---------------------------------------------------------------- the stage: limits, guards, resume, start


def args_for(tmp, **kw):
    import argparse

    base = dict(run_dir=tmp, state_dir=tmp, inputs={"binary_sha256": hashlib.sha256(b"b").hexdigest(), "addons_sha256": ""}, data=os.path.join(tmp, "memory.jsonl"), binary=os.path.join(tmp, "shale-binary"), addons=None, tool=[], series=None, retry_failed=False, build_version="0.9.0", build_commit="abc1234", build_profile="release",
                stage=1, points=None, check_only=False, without_sleep_lock=False, zammad_upstream=None)
    base.update(kw)
    with open(base["binary"], "wb") as f:
        f.write(b"b")
    return argparse.Namespace(**base)


# spec: DEV-202
@test
def a_run_that_hangs_is_stopped_by_its_process_group_at_the_limit():
    """child_run: a run that does not end is stopped by the harness's own process group after the limit and the reason says so"""
    with Tmp() as tmp:
        script = os.path.join(tmp, "lock.sh")
        write(tmp, "lock.sh", "#!/bin/sh\necho $$ > %s/pid\nexec sleep 300\n" % tmp)
        os.chmod(script, 0o755)
        old, memory.LOCK_SCRIPT = memory.LOCK_SCRIPT, script
        try:
            why = memory.child_run("spec", "result", 1)
        finally:
            memory.LOCK_SCRIPT = old
        pid = int(open(os.path.join(tmp, "pid")).read())
        assert "hung" in why and "stopped by the harness" in why
        assert runenv.start_ticks(pid) is None or open(f"/proc/{pid}/stat").read().split(")")[1].split()[0] == "Z", "the process still runs"


# spec: DEV-202
@test
def before_a_run_a_disk_shortage_stops_the_stage_and_a_busy_machine_is_waited_for_with_a_limit():
    """wait_ready: less than 50 GB stops the stage; a build is waited for up to busy_wait_s, then the point fails and the stage goes on; memory the same with clear_wait_s"""
    cfg = memory.load_cfg()
    p = {"need_mem_mb": 2000}
    a = args_for("/var/tmp")
    real = guards.gather
    try:
        guards.gather = lambda *x, **k: facts(free_gb=10.0)
        try:
            memory.wait_ready(a, cfg, p, lambda why: None)
            raise AssertionError("no stop")
        except memory.StageStop as e:
            assert "only 10.0 GB" in str(e)
        cfg["guards"]["busy_wait_s"] = -1
        guards.gather = lambda *x, **k: facts(builders=["cargo"])
        assert "stayed busy" in memory.wait_ready(a, cfg, p, lambda why: None)
        cfg["guards"]["clear_wait_s"] = -1
        guards.gather = lambda *x, **k: facts(mem_mb=100)
        assert "MemAvailable is 100 MB" in memory.wait_ready(a, cfg, p, lambda why: None)
        guards.gather = lambda *x, **k: facts()
        assert memory.wait_ready(a, cfg, p, lambda why: None) is None
    finally:
        guards.gather = real


# spec: DEV-207, DEV-212
@test
def a_stage_appends_each_run_at_once_continues_where_it_stopped_and_stops_on_a_disk_shortage():
    """Stage: records appended as they finish, a second start does only what is missing, a failed point does not end the stage, disk stops it with a status, the run folders are gone"""
    cfg = memory.load_cfg()
    a2 = [p for p in cfg["point"] if p["id"] == "A2"]
    with Tmp() as tmp:
        a = args_for(tmp, points="A2")
        calls = []

        def fake_one(self, folders, p, n, vaults, build):
            calls.append(n)
            folders.make()
            if n == 2:
                return {**sample_record(run=n, outcome="failed", reason="hung"), "params": runone_params(p, cfg), "shale": build}, None
            if n == 4:
                return {**sample_record(run=n, outcome="failed", reason="disk"), "params": runone_params(p, cfg), "shale": build}, "disk"
            return {**sample_record(run=n), "params": runone_params(p, cfg), "shale": build}, None

        real = memory.Stage.one
        memory.Stage.one = fake_one
        try:
            stage = memory.Stage(a, cfg, a2, "stage 1")
            assert stage.run() == 1
            assert calls == [1, 2, 3, 4], calls  # the failed run 2 did not end the stage; the disk shortage at run 4 did
            st = state.read_status(state.state_dir(tmp))
            assert st["state"].startswith("stopped: ") and st["done"] == 2 and st["failed"] == 2 and st["left"] == 1, st
            assert {r["attempt"]["id"] for r in memdata.load(a.data)} == {stage.attempts["A2"]["id"]} and all(r["harness"]["binary_sha256"] == a.inputs["binary_sha256"] for r in memdata.load(a.data))
            assert not [n for n in os.listdir(tmp) if n.startswith("shale-memory-") and not n.startswith("shale-memory-state")], os.listdir(tmp)
            assert len(memdata.load(a.data)) == 4
            calls.clear()
            with open(a.data, "ab") as f:
                f.write(b'{"half')  # a crash left half a line
            assert memory.Stage(a, cfg, a2, "stage 1").run() == 1 and calls == [1, 2, 3, 4], calls  # the point was interrupted: it starts again from run 1 (the disk stops it again at run 4); the old records stay
            assert len(memdata.load(a.data)) == 8
            calls.clear()
            a.retry_failed = True
            memory.Stage(a, cfg, a2, "stage 1").run()
            assert calls == [1, 2, 3, 4], calls  # still no complete attempt: again from run 1
        finally:
            memory.Stage.one = real


# spec: DEV-207
@test
def start_refuses_when_the_sleep_lock_is_refused_and_when_a_stage_runs():
    """start: no sleep lock, no start, said so; --without-sleep-lock overrides; a held instance lock is reported"""
    with Tmp() as tmp:
        fake = os.path.join(tmp, "bin")
        os.makedirs(fake)
        write(fake, "systemd-inhibit", "#!/bin/sh\nexit 1\n")
        os.chmod(os.path.join(fake, "systemd-inhibit"), 0o755)
        old = os.environ["PATH"]
        os.environ["PATH"] = fake + ":" + old
        try:
            a = args_for(tmp)
            assert memory.cmd_start(a, ["--stage", "1"]) == 5
            lock = state.InstanceLock(state.state_dir(tmp))
            assert lock.acquire() and memory.cmd_start(a, ["--stage", "1"], ask=lambda sdir: None) == 4
        finally:
            os.environ["PATH"] = old


# spec: DEV-207
@test
def the_command_line_lists_estimates_and_checks_the_guards_without_starting_anything():
    """memory.py list, estimate and run --check-only (which says why it would not start, or that it would)"""
    for argv in (["list", "--stage", "1"], ["estimate", "--points", "A1,D2"], ["run", "--binary", "x", "--stage", "1", "--check-only"]):
        r = subprocess.run([sys.executable, os.path.join(HERE, "memory.py")] + argv, capture_output=True, text=True)
        assert r.returncode in (0, 3) and r.stdout.strip(), (argv, r.returncode, r.stderr)
    r = subprocess.run([sys.executable, os.path.join(HERE, "memory.py"), "estimate", "--points", "A1,D2"], capture_output=True, text=True)
    assert "2 points, 6 runs, about 24 min" in r.stdout, r.stdout


@test
def a_point_whose_program_is_missing_is_recorded_as_skipped_with_the_reason_and_starts_nothing():
    """runone.execute: no helper in --addons and no ffmpeg: outcome skipped, the reason names what is missing, a valid record, no process"""
    import runone

    cfg = memory.load_cfg()
    by = {p["id"]: p for p in cfg["point"]}
    with Tmp() as tmp:
        for pid, word in (("D2", "shale-source-typst"), ("D7", "ffmpeg was not found")):
            spec = memory.make_spec(args_for(tmp, tool=["ffmpeg=" + os.path.join(tmp, "none")]), cfg, by[pid], 1, tmp, tmp, {"version": "0.9.0", "commit": "abc1234", "profile": "release"})
            rec = runone.execute(spec)["record"]
            assert rec["outcome"] == "skipped" and word in rec["reason"] and rec["pss_ok"] is False, rec
            assert memdata.validate(rec, words=[]) == [], memdata.validate(rec, words=[])
            assert not os.path.exists(os.path.join(tmp, "bin"))


# ---------------------------------------------------------------- review round: ended processes, fork and exec, the harness's own processes, subreaper, cleaning up


# spec: DEV-201
@test
def a_process_that_ends_during_the_read_or_is_a_zombie_is_no_problem_for_the_run():
    """a rollup that is refused because the process has ended (gone, a zombie) counts 0 and the run stays ok; a living process that stays unreadable is still a problem"""
    with Tmp() as tmp:
        s, fp, run = sampler(tmp)
        fp.add(201, 200, "shale-source-ty", "shale-source-typst", ticks=500, state="Z")  # a zombie: stat is there, smaps_rollup is not
        os.unlink(os.path.join(fp.root, "201", "smaps_rollup")) if os.path.exists(os.path.join(fp.root, "201", "smaps_rollup")) else None
        s.step()
        assert s.series[-1]["total"] == 300000 + 7000 and not s.problems and s.results()["pss_ok"], (s.series[-1], s.problems)

        class Vanishing(ms.ProcFS):
            """201 is there for `stat`, and gone when its smaps_rollup is asked for."""

            def rollup(self, pid):
                if pid == 201 and os.path.isdir(os.path.join(self.root, "201")):
                    fp.remove(201)
                return super().rollup(pid)

        with Tmp() as tmp2:
            s2, fp, run = sampler(tmp2)
            s2.fs = Vanishing(fp.root)
            s2.step()
            assert s2.series[-1]["total"] == 300000 + 7000 and not s2.problems and s2.results()["pss_ok"]
            assert s2.members[(201, 1000)].ended
        with Tmp() as tmp3:
            s3, fp, run = sampler(tmp3)
            os.unlink(os.path.join(fp.root, "201", "smaps_rollup"))
            s3.step()
            assert s3.series[-1]["total"] is None and s3.results()["pss_ok"] is False  # alive and unreadable twice


# spec: DEV-201
@test
def a_child_between_fork_and_exec_is_not_counted_and_an_exec_resets_the_memory_maxima():
    """a child with its parent's program and command line has not executed yet: not a second Shale; after the exec its VmPeak/VmHWM are its own, the processor time stays"""
    with Tmp() as tmp:
        s, fp, run = sampler(tmp)
        fp.add(204, 200, "shale", "shale", ticks=7, pss=300000, vm=(2000000, 2500000, 400000))  # the same image and arguments as 200
        write(os.path.join(fp.root, "200", "task", "200"), "children", "201 202 204")
        s.step()
        assert (204, 1000) not in s.members and s.series[-1]["kinds"]["shale"] == 300000, s.series[-1]
        # the child is a confined start, then executes the helper: its memory maxima were the image of Shale's
        fp.add(204, 200, "shale", "shale", ticks=7, pss=300000, vm=(2000000, 9000000, 900000), args=("shale", "--confine-exec", "--", "x"))
        s.step()
        assert s.members[(204, 1000)].kind == "program:confine-exec" and s.members[(204, 1000)].vmpeak == 9000000
        fp.add(204, 200, "shale-source-ty", "shale-source-typst", ticks=70, pss=40000, vm=(100000, 120000, 30000), args=("helper",))
        s.step()
        m = s.members[(204, 1000)]
        assert m.kind == "helper:typst" and (m.vmpeak, m.vmhwm, m.vmsize_max) == (120000, 30000, 100000), (m.vmpeak, m.vmhwm)
        res = s.results()
        assert res["kernel_peaks"]["helper:typst"]["vmpeak_kb"] == 6400000 or res["kernel_peaks"]["helper:typst"]["vmpeak_kb"] >= 120000
        assert m.cpu[-1][1] == 70 / ms.CLK  # the processor time stays


# spec: DEV-201
@test
def the_harness_own_programs_are_never_taken_for_part_of_shale():
    """a program the harness starts (xrig) goes through Registry.run_infra and is registered before the sampler can see it; it is no member, whatever its environment"""
    with Tmp() as tmp:
        run = os.path.join(tmp, "run")
        os.makedirs(run)
        root = subprocess.Popen([sys.executable, "-c", "import time;time.sleep(30)"], env={"HOME": run, "PATH": os.environ["PATH"]})
        reg = runenv.Registry(ms.ProcFS())
        p = dict(P, pss_interval_s=0.0)
        s = ms.Sampler([root.pid], run, p, orphans_of=os.getpid(), ignore=reg.infra_pids)
        done = []
        import threading

        t = threading.Thread(target=lambda: done.append(reg.run_infra([sys.executable, "-c", "import time;time.sleep(1.5)"], env={"PATH": os.environ["PATH"]})))  # no HOME: nothing else tells it from a child of Shale
        t.start()
        try:
            for _ in range(12):
                s.step()
                time.sleep(0.1)
            t.join()
            infra = [i["pid"] for i in reg.items]
            assert infra and set(k[0] for k in s.members) == {root.pid}, (s.members.keys(), infra)
            # without the registration the same program would be an orphan of Shale
            s2 = ms.Sampler([root.pid], run, p, orphans_of=os.getpid())
            stray = subprocess.Popen([sys.executable, "-c", "import time;time.sleep(5)"], env={"PATH": os.environ["PATH"]})
            time.sleep(0.3)
            s2.step()
            assert stray.pid in {k[0] for k in s2.members}
            stray.kill()
        finally:
            root.kill()
            root.wait()


# spec: DEV-201
@test
def the_subreaper_flag_is_set_in_every_process_that_needs_it_and_a_double_fork_is_found():
    """a grandchild whose parent ended is a child of the subreaper and is found by the sampler (a real double fork); the flag is set by setup_process, which `_one` calls"""
    code = (
        "import os,sys,time,subprocess\nsys.path.insert(0,sys.argv[1])\nimport memsample as ms, runenv\nrun=sys.argv[2]\n"
        "assert runenv.setup_process()\n"
        "child=subprocess.Popen([sys.executable,'-c','import os,time\\nif os.fork()==0:\\n    os.setsid()\\n    if os.fork()==0:\\n        print(os.getpid(),flush=True)\\n        time.sleep(60)\\n    os._exit(0)\\ntime.sleep(60)'],env={'HOME':run,'PATH':os.environ['PATH']},stdout=subprocess.PIPE)\n"
        "p=dict(%r);s=ms.Sampler([child.pid],run,p,orphans_of=os.getpid());child.stdout.readline();s.step()\n"
        "kids=[m for m in s.members if m[0]!=child.pid];child.kill();s.step()\n"
        "alive=[m for m in s.members if m[0]!=child.pid and not s.members[m].ended]\n"
        "print(len(kids), len(alive), ms.ProcFS().children(os.getpid()))\n"
        "import signal\nfor m in s.members: os.kill(m[0], signal.SIGKILL)\n" % dict(P, pss_interval_s=0.0)
    )
    with Tmp() as tmp:
        out = subprocess.run([sys.executable, "-c", code, HERE, tmp], capture_output=True, text=True, timeout=60)
        assert out.returncode == 0, out.stderr[-400:]
        kids, alive = out.stdout.split()[:2]
        assert int(alive) >= 1, out.stdout  # the grandchild lost its parent and the sampler still has it, through orphans_of


# spec: DEV-202
@test
def a_process_that_gets_sigterm_ends_through_its_finally_and_reap_stops_what_is_left():
    """setup_process: SIGTERM runs the `finally`; reap stops processes that ignore SIGTERM or double fork, by pid and start time, and leaves others alone"""
    out = subprocess.run([sys.executable, "-c", "import sys,os,signal,time;sys.path.insert(0,sys.argv[1]);import runenv;runenv.setup_process()\ntry:\n    os.kill(os.getpid(),signal.SIGTERM);time.sleep(5)\nexcept KeyboardInterrupt:\n    print('cleaned')", HERE], capture_output=True, text=True, timeout=30)
    assert out.stdout.strip() == "cleaned", (out.stdout, out.stderr[-200:])
    stubborn = (
        "import signal,time,os,sys\nsignal.signal(signal.SIGTERM,signal.SIG_IGN)\nif os.fork()==0:\n    os.setsid()\n    if os.fork()==0:\n"
        "        signal.signal(signal.SIGTERM,signal.SIG_IGN)\n        open(sys.argv[1]+'/g.tmp','w').write(str(os.getpid()))\n        os.rename(sys.argv[1]+'/g.tmp',sys.argv[1]+'/grandchild.pid')\n        time.sleep(60)\n    os._exit(0)\ntime.sleep(60)\n"
    )
    code = (
        "import os,sys,time,subprocess,json,signal\nsys.path.insert(0,sys.argv[1])\nimport memsample as ms, runenv\nrun,other,script=sys.argv[2],sys.argv[3],sys.argv[4]\n"
        "assert runenv.setup_process()\nfs=ms.ProcFS()\n"
        "a=subprocess.Popen([sys.executable,script,run],env={'HOME':run,'PATH':os.environ['PATH']},start_new_session=True)\n"
        "b=subprocess.Popen([sys.executable,'-c','import time;time.sleep(60)'],env={'HOME':other,'PATH':os.environ['PATH']},start_new_session=True)\n"
        "c=subprocess.Popen([sys.executable,'-c','import time;time.sleep(60)'],env={'PATH':os.environ['PATH']},start_new_session=True)\n"
        "d=time.time()+60\nwhile not os.path.exists(run+'/grandchild.pid') and time.time()<d: time.sleep(0.02)\ngc=int(open(run+'/grandchild.pid').read())\n"
        "json.dump([[c.pid, runenv.start_ticks(c.pid)]], open(run+'/members.json','w'))\n"
        "n=runenv.reap(fs,os.getpid(),run,run+'/members.json',grace=0.5)\ntime.sleep(0.3)\n"
        "alive=lambda p: runenv.lives(fs,(p,runenv.start_ticks(p)))\n"
        "print(n, alive(a.pid), alive(gc), alive(c.pid), alive(b.pid))\nb.kill()\n"
    )
    with Tmp() as tmp, Tmp() as other:
        write(tmp, "stubborn.py", stubborn)
        out = subprocess.run([sys.executable, "-c", code, HERE, tmp, other, os.path.join(tmp, "stubborn.py")], capture_output=True, text=True, timeout=60)
        assert out.returncode == 0, out.stderr[-500:]
        n, a, gc, c, b = out.stdout.split()[:5]
        assert (a, gc, c, b) == ("False", "False", "False", "True"), out.stdout  # HOME in the run folder and the listed member are stopped, the other one with another HOME is not
        assert int(n) >= 3


# ---------------------------------------------------------------- review round: what a point writes before the start and checks after the work


# spec: DEV-204
@test
def tabs_graph_and_git_are_prepared_as_shale_stores_them():
    """state.json with the tabs (NAV-026) and the graph tab with show_all (NAV-044, LINK-029); the git trust record (SYNC-076); Shale's thesis set in the place of the sets (TEX-005)"""
    cfg = memory.load_cfg()
    by = {p["id"]: p for p in cfg["point"]}
    with Tmp() as tmp:
        vault = os.path.join(tmp, "vault")
        make_vault(vault, "--notes", "100", "--links", "50", "--seed", "3")
        files = drivers.note_files(vault, 10)
        assert len(files) == 10 and all(f.endswith(".md") and "\\" not in f for f in files)
        drivers.write_state(vault, files)
        got = json.load(open(os.path.join(vault, ".shale", "state.json")))
        assert got["version"] == 2 and [t["file"] for t in got["tabs"]] == files and got["panes"][0]["tabs"] == got["tabs"] and got["panes"][0]["active"] == 0
        for flag in (False, True):
            drivers.write_state(vault, files[:1], active=1, graph={"show_all": flag})
            f, v, a = drivers.read_state(vault)
            tabs = json.load(open(os.path.join(vault, ".shale", "state.json")))["panes"][0]["tabs"]
            assert f == files[:1] and v == ["graph"] and a == 1 and tabs[1] == {"view": "graph", "graph": {"show_all": flag}}
        assert drivers.pick_open_note(vault).endswith(".md")
        git = {"PATH": "/usr/bin:/bin", "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "HOME": tmp}
        subprocess.run(["git", "init", "-q", "-b", "main", vault], check=True, env=git)
        data = os.path.join(tmp, "data")
        drivers.trust_repo(data, vault)
        folder = os.path.join(data, "shale", "git-trust")
        (name,) = os.listdir(folder)
        rec = json.load(open(os.path.join(folder, name)))
        st = os.stat(os.path.join(vault, ".git"))
        assert name == hashlib.sha256(os.path.realpath(vault).encode()).hexdigest()[:32] + ".json" and rec["trusted"] is True and rec["path"] == os.path.realpath(vault)
        assert rec["git"] == f"unix:{st.st_dev}:{st.st_ino}" and rec["risk"] == hashlib.sha256(b"").hexdigest()
        drivers.install_tex_set(vault)
        base = os.path.join(vault, "templates", "tex", "thesis")
        assert sorted(os.listdir(os.path.join(base, "kinds"))) == ["thesis-book.toml", "thesis-report.toml"] and os.path.isfile(os.path.join(base, "tex", "shale-thesis.sty"))
        assert 'kind = "builtin"' in open(os.path.join(base, "set.toml")).read() and 'font = "XCharter"' in open(os.path.join(base, "settings.toml")).read()
        assert 'class = "scrbook"' in open(os.path.join(base, "kinds", "thesis-book.toml")).read()
    assert by["D12-all"]["graph_show_all"] and drivers.export_command("/s", "/v", by["D6"], "/o")[-4:] == ["--engine", "latex", "--template", "thesis/thesis-book"]


# spec: DEV-204
@test
def the_work_is_checked_after_it_was_done_and_a_point_never_says_ok_for_nothing():
    """check_state: Shale's own state file must hold the tabs and the open one, else the run fails naming it; the export must have written a non-empty file"""
    import runone

    runone.STATE_TICK_S = 0.0

    class E:
        pass

    with Tmp() as tmp:
        env = E()
        env.vault = tmp
        for what, kw in (("no state", {}),):
            try:
                runone.check_state(env, what)
                raise AssertionError("no state file is no work")
            except RuntimeError as e:
                assert "has not written" in str(e)
        drivers.write_state(tmp, ["a.md", "b.md", "c.md"], active=2)
        assert runone.check_state(env, "tabs", files=["a.md", "b.md", "c.md"], active=2)[2] == 2
        for kw, word in (({"files": ["a.md", "z.md"]}, "expected 2"), ({"views": ["graph"]}, "no ['graph'] tab"), ({"active": 0}, "open tab is 2")):
            try:
                runone.check_state(env, "x", **kw)
                raise AssertionError("not refused")
            except RuntimeError as e:
                assert word in str(e), str(e)
    # an export that exits 0 and writes nothing is no export: the stand-in "shale" does that
    cfg = memory.load_cfg()
    with Tmp() as tmp:
        fake = os.path.join(tmp, "shale")
        write(tmp, "shale", "#!/bin/sh\nexit 0\n")
        os.chmod(fake, 0o755)
        env = runone.Env({"point": {"id": "D1", "driver": "export", "engine": "builtin"}, "cfg": cfg, "run_dir": tmp, "run_no": 1})
        env.shale, env.vault, env.app_env, env.rec = fake, tmp, {"PATH": "/usr/bin:/bin"}, {"durations": {}, "disturbances": []}
        env.reg = runenv.Registry(ms.ProcFS())
        env.sampler = type("S", (), {"add_root": lambda self, pid: None})()
        env.cfg["run"]["stop_s"] = 30
        try:
            runone.work_export(env)
            raise AssertionError("no file, no work")
        except RuntimeError as e:
            assert "wrote no file" in str(e), str(e)


# spec: DEV-204
@test
def the_pictures_have_the_sizes_of_photos_and_the_total_is_documented():
    """pictures: files of about 0.1 to 1.2 MB (0.5 MB on average, so A6 is about 3 GB), all different, 1600 x 1200"""
    with Tmp() as tmp:
        make_vault(os.path.join(tmp, "v"), "--notes", "100", "--links", "20", "--pictures", "24")
        sizes = sorted(os.path.getsize(os.path.join(tmp, "v", "Anhang", "Bilder", f)) for f in os.listdir(os.path.join(tmp, "v", "Anhang", "Bilder")))
        assert sizes[0] >= 60_000 and sizes[-1] <= 2_000_000 and sizes[-1] > 900_000, (sizes[0], sizes[-1])
        mean = sum(sizes) / len(sizes)
        assert 300_000 < mean < 900_000, mean
        assert "3 GB" in open(os.path.join(ROOT, "docs", "perf", "README.md"), encoding="utf-8").read()


@test
def point_ids_with_a_suffix_sort_after_their_number():
    """D11-all follows D11 and comes before D12; D2 before D10"""
    assert sorted(["D12", "D11-all", "D2", "D10", "D11", "A6"], key=charts.pid_key) == ["A6", "D2", "D10", "D11", "D11-all", "D12"]


# ---------------------------------------------------------------- the run


import selftests_acct  # noqa: E402,F401  (part C: its tests register themselves)
import selftests_last  # noqa: E402,F401  (the last workloads: their tests register themselves)
import selftests_oom  # noqa: E402,F401  (running out of memory: their tests register themselves)
import selftests_window  # noqa: E402,F401  (the window size: their tests register themselves)
import selftests_trial  # noqa: E402,F401  (try-outs beside builds: their tests register themselves)


def run_all():
    """Run every test; TAP lines; the exit status is 1 when one failed."""
    failed = 0
    for n, fn in enumerate(TESTS, 1):
        name = (fn.__doc__ or fn.__name__).strip().splitlines()[0]
        try:
            skipped = fn()
            print(f"ok {n} - {skipped if skipped else name}")
        except Exception as e:  # noqa: BLE001
            failed += 1
            import traceback

            print(f"not ok {n} - {name}: {type(e).__name__}: {e}")
            traceback.print_exc(file=sys.stdout)
    print(f"1..{len(TESTS)}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(run_all())
