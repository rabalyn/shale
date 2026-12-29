"""The tests of what lets a measurement run out of memory (#1448, DEV-225 to DEV-232). No systemd, no container: the calls are inspected and
the files of the state folder are real."""
import os
import subprocess
import tempfile

import groups
import memdata
import charts
import sys
import drivers
import contextlib
import io
import json
import guards
import memory
import memsample
import service
import state
from selftests import P, Counter, Tmp, args_for, runone_params, sample_record, test, tree


# spec: DEV-225
@test
def start_makes_a_user_service_that_survives_an_oom_kill_and_is_restarted():
    """start: systemd-run --user with OOMPolicy=continue, Restart=on-failure, its own log; the unit is recorded and a second start is refused"""
    with Tmp() as tmp:
        a = args_for(tmp)
        a.without_sleep_lock = True
        calls = []

        def launch(cmd, **kw):
            calls.append(cmd)
            return subprocess.CompletedProcess(cmd, 0, "", "")

        assert memory.cmd_start(a, ["--stage", "1"], launch=launch, ask=lambda sdir: None) == 0
        cmd, sdir = calls[0], state.state_dir(tmp)
        unit = service.recorded(sdir)
        assert cmd[:2] == ["systemd-run", "--user"] and f"--unit={unit}" in cmd and unit.startswith("shale-memory-"), cmd
        for prop in ("OOMPolicy=continue", "Restart=on-failure", "StartLimitIntervalSec=0", "KillMode=mixed", f"StandardOutput=append:{os.path.join(sdir, 'harness.log')}"):
            assert f"--property={prop}" in cmd, (prop, cmd)
        run = cmd[cmd.index("--") + 1 :]
        assert run[2:] == ["run", "--stage", "1", "--service-unit", unit], run
        assert memory.cmd_start(a, ["--stage", "1"], launch=launch, ask=lambda sdir: unit) == 4 and len(calls) == 1


# spec: DEV-225
@test
def only_the_recorded_unit_is_stopped():
    """stop: systemctl stops the recorded unit when it runs, nothing else; a name that is not the harness's is not a recorded unit"""
    with Tmp() as tmp:
        calls, active = [], ["activating"]

        def run(cmd):
            calls.append(cmd)
            return 0, active[0] + "\n"

        assert service.stop(tmp, run) is None and calls == []
        service.record(tmp, "ssh.service")
        assert service.stop(tmp, run) is None and calls == []
        service.record(tmp, "shale-memory-0a0b0c0d.service")
        assert "shale-memory-0a0b0c0d.service" in service.stop(tmp, run)  # also while it waits to be started again
        assert calls[-1] == ["systemctl", "--user", "stop", "--no-block", "shale-memory-0a0b0c0d.service"], calls
        active[0] = "inactive"
        calls.clear()
        assert service.stop(tmp, run) is None and all("stop" not in c for c in calls), calls


# spec: DEV-225
@test
def three_crashes_at_one_point_leave_it_out_and_the_others_are_measured():
    """A stage that is started again by its unit counts where it crashed; after the third crash at a point the point is left out"""
    cfg = memory.load_cfg()
    points = [p for p in cfg["point"] if p["id"] in ("A1", "A2")]
    with Tmp() as tmp:
        a = args_for(tmp, points="A1,A2")
        seen = []

        def fake_one(self, folders, p, n, vaults, build):
            seen.append(p["id"])
            if p["id"] == "A1":
                raise MemoryError("the harness itself")
            return {**sample_record(point=p["id"], run=n), "params": runone_params(p, cfg), "shale": build}, None

        real = memory.Stage.one
        memory.Stage.one = fake_one
        try:
            for _ in range(service.MAX_CRASHES):
                stage = memory.Stage(a, cfg, points, "stage 1")
                stage.crashes = service.CrashLog(stage.sdir, "shale-memory-1.service")
                try:
                    stage.run()
                except MemoryError:
                    pass
                assert state.read_status(stage.sdir)["state"].startswith("crashed")
            assert seen == ["A1"] * 3, seen
            stage = memory.Stage(a, cfg, points, "stage 1")
            stage.crashes = service.CrashLog(stage.sdir, "shale-memory-1.service")
            assert stage.run() == 0
            st = state.read_status(stage.sdir)
            assert st["crashed_out"] == ["A1"] and st["state"] == "finished" and "A1" not in seen[3:] and seen[3:], (st, seen)
            assert {r["point"] for r in memdata.load(a.data)} == {"A2"}
            assert service.CrashLog(stage.sdir, "shale-memory-2.service").given_up() == []  # a new start tries it again
        finally:
            memory.Stage.one = real


# spec: DEV-225
@test
def an_orderly_end_is_not_a_crash():
    """CrashLog: ended() leaves no crash behind; a unit left as running is one crash"""
    with Tmp() as tmp:
        log = service.CrashLog(tmp, "shale-memory-1.service")
        log.at("A1")
        log.ended()
        assert service.CrashLog(tmp, "shale-memory-1.service").counts == {}
        assert service.CrashLog(tmp, "shale-memory-1.service").counts == {"": 1}


# spec: DEV-226
@test
def a_given_run_root_takes_the_run_folders_and_the_scratch():
    """--run-root: run folders directly in it, TMPDIR in its tmp/ (for what the stage starts too); without it the table's folder"""
    old = os.environ.get("TMPDIR")
    with Tmp() as tmp:
        root = os.path.join(tmp, "work")
        try:
            a = args_for(tmp, run_root=root, run_dir=None)
            memory.prepare(a)
            assert a.run_dir == root and os.environ["TMPDIR"] == os.path.join(root, "tmp") and os.path.isdir(os.environ["TMPDIR"]), (a.run_dir, os.environ.get("TMPDIR"))
            assert tempfile.gettempdir() == os.environ["TMPDIR"]
        finally:
            os.environ.pop("TMPDIR") if old is None else os.environ.update(TMPDIR=old)
            tempfile.tempdir = None
        a = args_for(tmp, run_dir=None)
        memory.prepare(a)
        assert a.run_dir == memory.load_cfg()["guards"]["run_dir"] and os.environ.get("TMPDIR") == old


# spec: DEV-227
@test
def the_limit_is_what_is_free_less_the_servers_and_4_gb_at_most_16_gb():
    """groups.limit: available before the servers, less their need, less 4 GB, at most 16 GB; a part G cap stays; under 1 GB left there is no limit and no run"""
    assert groups.limit_for(20000, 0, 3000) == 20000 - 3000 - 4096
    assert groups.limit_for(30000, 0, 0) == 16384
    assert groups.limit_for(10000, 2000, 3000) == 10000 + 2000 - 3000 - 4096  # the servers that are up already count once
    assert groups.limit_for(5000, 0, 0) is None
    cfg = memory.load_cfg()
    by = {p["id"]: p for p in cfg["point"]}
    f2 = groups.limit(cfg, by["F2"], 0, available=lambda: 26000)
    assert f2["servers_need_mb"] == sum(cfg["servers_mb"][k]["medium"] for k in by["F2"]["kinds"]) and f2["mb"] == min(16384, 26000 - f2["servers_need_mb"] - 4096) and f2["swap_max_mb"] == 0, f2
    assert groups.limit(cfg, by["G3"], 0, available=lambda: 26000)["mb"] == by["G3"]["cap_mb"]


# spec: DEV-227
@test
def a_run_gets_a_group_with_a_hard_limit_without_swap_that_shale_joins_first_to_be_ended():
    """groups: delegate moves the unit's processes into `stage` and hands memory on; make writes memory.max and memory.swap.max = 0; wrap joins and raises oom_score_adj"""
    with Tmp() as tmp:
        base = os.path.join(tmp, "shale-memory-1.service")
        os.makedirs(base)
        write(base, "cgroup.procs", "")
        assert groups.ours(base) == base and groups.ours(os.path.join(base, "stage")) == base and groups.ours(os.path.join(tmp, "app-code.scope")) is None
        groups.delegate(base)
        assert os.path.isdir(os.path.join(base, "stage")) and open(os.path.join(base, "cgroup.subtree_control")).read() == "+memory"
        g = groups.make(base, "run-x", 300)
        assert open(os.path.join(g, "memory.max")).read() == str(300 * 1024 * 1024) and open(os.path.join(g, "memory.swap.max")).read() == "0"
        cmd = groups.wrap(["shale", "--vault", "v"], g)
        assert cmd[0] == "sh" and cmd[3:] == [g, str(groups.SHALE_SCORE), "shale", "--vault", "v"] and "cgroup.procs" in cmd[2] and "oom_score_adj" in cmd[2], cmd
        assert groups.wrap(["shale"], None) == ["shale"] and groups.SHALE_SCORE > groups.SERVER_SCORE


# spec: DEV-227
@test
def a_run_by_hand_is_started_again_in_a_scope_of_its_own_and_never_takes_the_terminals_group():
    """enter_groups: outside a unit of the harness, systemd-run --scope with Delegate=yes; nothing of the present group is touched"""
    calls = []
    try:
        memory.enter_groups(["run", "--stage", "1"], own=lambda: "/sys/fs/cgroup/app.slice/app-konsole.scope", execv=lambda f, argv: calls.append(argv))
    except groups.NoGroup:
        pass
    assert calls and calls[0][:3] == ["systemd-run", "--user", "--scope"] and "--property=Delegate=yes" in calls[0] and calls[0][-3:] == ["run", "--stage", "1"], calls


# spec: DEV-227
@test
def each_server_is_limited_after_its_start_and_is_second_in_the_kernels_order():
    """limit_servers: every running container of the copy is found by its project label, gets `podman update --memory` and oom_score_adj 500 for its processes"""
    with Tmp() as tmp:
        calls = []
        folder = os.path.join(tmp, "cg")
        os.makedirs(folder)
        write(folder, "memory.events", "oom 0\noom_kill 2\n")
        write(folder, "memory.current", str(5 * 1024 * 1024))
        os.makedirs(os.path.join(tmp, "proc", "7"))
        write(os.path.join(tmp, "proc", "7"), "cgroup", "0::/cg\n")

        def run(cmd):
            calls.append(cmd)
            return 0, {"ps": "shale-mail-mem-x_a_1\n", "inspect": "7\n"}.get(cmd[1], ""), ""

        got = groups.limit_servers(run, "podman", "shale-mail-mem-small", 3000, proc=os.path.join(tmp, "proc"), root=tmp)
        assert calls[0][-3] == "label=com.docker.compose.project=shale-mail-mem-small" and ["podman", "update", "--memory", "6000m", "shale-mail-mem-x_a_1"] in calls, calls
        assert any(c[1] == "unshare" and "echo 500 > /proc/$p/oom_score_adj" in c[4] and c[5] == folder for c in calls), calls
        assert got == [{"name": "shale-mail-mem-x_a_1", "limit_mb": 6000, "limited": True, "group": folder, "kills": 2, "current_kb": 5 * 1024}], got


# spec: DEV-227, DEV-229
@test
def the_record_says_the_limit_what_the_kernel_counted_and_which_server_lost_a_process():
    """bind_run / unbind_run: a group per run outside a container, `limit` in the record, servers whose oom_kill rose are named; no memory left is said and nothing is started"""
    cfg = memory.load_cfg()
    a2 = next(p for p in cfg["point"] if p["id"] == "A2")
    with Tmp() as tmp:
        base = os.path.join(tmp, "shale-memory-1.service")
        os.makedirs(base)
        real = groups.limit
        groups.limit = lambda c, p, now: {"mb": 300, "available_mb": 9000, "servers_need_mb": 0, "swap_max_mb": 0}
        try:
            a = args_for(tmp, groups=base)
            spec = {}
            bound = memory.bind_run(a, cfg, a2, spec, os.path.join(tmp, "shale-memory-abc"))
            assert spec["limit"]["mb"] == 300 and spec["group"] == os.path.join(base, "run-abc") and os.path.isdir(spec["group"]), spec
            write(spec["group"], "memory.events", "oom 1\noom_kill 1\n")
            server = os.path.join(tmp, "srv")
            os.makedirs(server)
            write(server, "memory.events", "oom_kill 3\n")
            bound["servers"] = [{"kind": "mail", "name": "s1", "group": server, "kills": 1}]
            rec, removed, real_remove = sample_record(), [], groups.remove
            groups.remove = removed.append  # (the files of a real group go with its folder)
            try:
                memory.unbind_run(bound, rec)
            finally:
                groups.remove = real_remove
            assert rec["limit"]["mb"] == 300 and rec["limit"]["oom"] == 1 and rec["limit"]["oom_kill"] == 1 and rec["servers_ended"] == ["mail: s1, 2 process(es) ended"] and removed == [spec["group"]], rec
            assert memdata.validate(rec, words=[]) == [], memdata.validate(rec, words=[])
            groups.limit = lambda c, p, now: {"mb": None, "available_mb": 100, "servers_need_mb": 0, "swap_max_mb": 0}
            assert "short of memory" in memory.bind_run(a, cfg, a2, {}, os.path.join(tmp, "shale-memory-def"))
            assert memory.bind_run(args_for(tmp), cfg, a2, {}, tmp) is None
        finally:
            groups.limit = real


def write(d, name, text):
    with open(os.path.join(d, name), "w") as f:
        f.write(text)


# spec: DEV-229
@test
def swapped_memory_of_the_measured_shale_is_read_and_makes_the_run_void():
    """Sampler: SwapPss per process, the most in any sample in the results; a record with any is `void`, one without stays"""
    with Tmp() as tmp:
        root = os.path.join(tmp, "200")
        os.makedirs(root)
        write(root, "smaps_rollup", "Rss: 20 kB\nPss: 10 kB\nSwapPss: 3 kB\n")
        assert memsample.ProcFS(tmp).rollup(200)[0] == {"Pss": 10, "Rss": 20, "SwapPss": 3}
    st = sampler_results()
    assert st["swap_peak_kb"] == 30, st["swap_peak_kb"]
    rec = sample_record()
    rec["swap_kb"] = 0
    memory.judge(rec)
    assert rec["outcome"] == "ok"
    rec["swap_kb"] = 30
    memory.judge(rec)
    assert rec["outcome"] == "void" and "swapped" in rec["reason"], rec
    assert memdata.validate(rec, words=[]) == [], memdata.validate(rec, words=[])


def sampler_results():
    with Tmp() as tmp:
        fp, run = tree(tmp)
        write(os.path.join(fp.root, "200"), "smaps_rollup", "Rss: 9 kB\nPss: 9 kB\nSwapPss: 30 kB\n")
        s = memsample.Sampler([200], run, P, harness_pid=100, fs=memsample.ProcFS(fp.root), clock=Counter(), orphans_of=100)
        s.step()
        return s.results()


def run_of(**kw):
    rec = sample_record()
    rec.update(kw)
    return rec


# spec: DEV-230
@test
def the_outcome_says_who_ran_out_of_memory():
    """judge: Shale at its limit is `more-than` (rounded down), a server, the machine or a guard make it `void` with the largest programs, a capped point keeps its own"""
    hit = {"mb": 12300, "oom": 1, "oom_kill": 1}
    r = run_of(limit=hit, outcome="failed", reason="Shale ended")
    memory.judge(r, None)
    assert r["outcome"] == "more-than" and r["reason"].startswith("needs more than 12 GB"), r["reason"]
    assert memdata.validate(r, words=[]) == [], memdata.validate(r, words=[])
    r = run_of(limit=hit, servers_ended=["mail: x"])
    memory.judge(r)
    assert r["outcome"] == "more-than", "its own limit is Shale's, whatever a server did"
    r = run_of(limit={"mb": 12300, "oom": 0, "oom_kill": 0}, servers_ended=["mail: x"])
    memory.judge(r)
    assert r["outcome"] == "void" and "test server" in r["reason"], r
    r = run_of(limit={"mb": 12300, "oom": 0, "oom_kill": 1})
    memory.judge(r)
    assert r["outcome"] == "void" and "below its limit" in r["reason"], r
    r = run_of(outcome="failed", reason="memory became tight", largest=["big 9000 MB"])
    memory.judge(r, "memory")
    assert r["outcome"] == "void" and "big 9000 MB" in r["reason"], r
    assert memdata.validate(r, words=[]) == [], memdata.validate(r, words=[])
    r = run_of(outcome="capped", limit=hit, params={"cap_mb": 4096})
    memory.judge(r)
    assert r["outcome"] == "capped"
    r = run_of()
    memory.judge(r)
    assert r["outcome"] == "ok"


# spec: DEV-230
@test
def a_run_at_the_limit_or_a_void_run_is_made_once_more():
    """confirm: one repeat; twice more-than is confirmed, twice void is `not-measurable`, a measured second run stands, an unconfirmed limit stays; nothing is repeated once the point is settled"""
    def go(*outcomes, settled=False):
        made, waited = list(outcomes), []
        rec, _ = memory.confirm(lambda: (run_of(outcome=made.pop(0), reason="r"), None), waited.append, settled)
        return rec, len(outcomes) - len(made), len(waited)

    for args, want, runs in ((("ok",), "ok", 1), (("more-than", "more-than"), "more-than", 2), (("void", "void"), "not-measurable", 2), (("void", "ok"), "ok", 2),
                             (("more-than", "void"), "more-than", 2), (("more-than", "ok"), "ok", 2), (("failed",), "failed", 1)):
        rec, made, waited = go(*args)
        assert (rec["outcome"], made, waited) == (want, runs, runs - 1), (args, rec["outcome"], made, waited)
    assert "confirmed" in go("more-than", "more-than")[0]["reason"]
    assert "not confirmed" in go("more-than", "void")[0]["reason"]
    rec, made, _ = go("void", settled=True)
    assert (rec["outcome"], made) == ("void", 1)


# spec: DEV-230
@test
def a_lower_bound_is_drawn_open_and_never_averaged():
    """charts: `more-than` alone is an open bar and "more than" in the table; beside measured runs it is named and not in the median"""
    over = run_of(run=2, outcome="more-than", reason="needs more than 3 GB", limit={"mb": 3072}, settled=None, peak=None)
    point, params = over["point"], over["params"]
    only = charts.summarize([over], "settled")[point]
    assert only["more_than"] == 3072 * 1024 and not only["good"], only
    assert "| more than 3,072 MB |" in charts.table_for({point: only})
    svg = charts.chart_memory([over], "settled", "n", "t", "w")["n.svg"]
    assert 'class="op"' in svg and "needs more than 3,072 MB" in svg
    good = run_of()
    good["params"] = params
    both = charts.summarize([good, over], "settled")[point]
    assert both["total"] == sum(good["settled"]["kinds_kb"].values()) and both["good"] == 1 and "more-than" in both["note"], both


# spec: DEV-230
@test
def the_largest_programs_are_named_by_size():
    """guards.largest_programs: name and size from /proc, the largest first, no command line"""
    with Tmp() as tmp:
        for pid, name, kb in ((10, "small", 2048), (11, "huge", 4 * 1048576), (12, "kernel", None)):
            os.makedirs(os.path.join(tmp, str(pid)))
            write(os.path.join(tmp, str(pid)), "status", f"Name:\t{name}\n" + (f"VmRSS:\t{kb} kB\n" if kb else ""))
        assert guards.largest_programs(5, tmp) == ["huge 4096 MB", "small 2 MB"]


# spec: DEV-231
@test
def the_folder_of_kept_copies_reaches_the_stage_and_is_shown():
    """--prefilled: sets the variable the service passes on, refuses a folder that is not there, `status` says which it is, and a record with `prefilled` is accepted"""
    before = os.environ.pop(memory.PREFILLED, None)
    try:
        with Tmp() as tmp:
            assert memory.use_prefilled(args_for(tmp)) == ""
            assert memory.use_prefilled(args_for(tmp, prefilled=tmp)) == tmp and os.environ[memory.PREFILLED] == tmp
            assert f"--setenv={memory.PREFILLED}={tmp}" in service.command("u.service", ["x"], "log", "/", tmp, os.environ)
            try:
                memory.use_prefilled(args_for(tmp, prefilled=os.path.join(tmp, "absent")))
                raise AssertionError("an absent folder was accepted")
            except SystemExit as e:
                assert "does not exist" in str(e)
            for prefilled, want in ((tmp, f"test servers filled ahead: {tmp}"), ("", "the stage seeds its own")):
                state.write_status(tmp, {"stage": "s", "done": 0, "failed": 0, "skipped": 0, "left": 0, "state": "running", "prefilled": prefilled})
                out = io.StringIO()
                with contextlib.redirect_stdout(out):
                    memory.cmd_status(args_for(tmp, list=False))
                assert want in out.getvalue(), out.getvalue()
    finally:
        os.environ.pop(memory.PREFILLED, None)
        if before is not None:
            os.environ[memory.PREFILLED] = before
    assert memdata.validate(run_of(prefilled={"mail": "yes"}), words=[]) == []


# spec: DEV-232
@test
def three_points_settle_for_five_minutes_and_the_growth_is_written_down():
    """A2, F1, F2 get a 300 s window and as much more time to settle (not in a dry run, no other point); a settled value says its window and its growth per minute"""
    cfg = memory.load_cfg()
    base = cfg["sampler"]
    long = memory.point_cfg(cfg, {"id": "A2"})["sampler"]
    assert long["settle_window_s"] == 300 and long["settle_timeout_s"] == base["settle_timeout_s"] + 300 - base["settle_window_s"], long
    assert all(memory.point_cfg(cfg, {"id": i})["sampler"]["settle_window_s"] == 300 for i in ("F1", "F2"))
    assert memory.point_cfg(cfg, {"id": "A1"}) is cfg
    dry, _ = memory.apply_dry(cfg, [])
    assert memory.point_cfg(dry, {"id": "A2"}) is dry
    assert cfg["sampler"]["settle_window_s"] == base["settle_window_s"], "the table is not changed"
    # 1 % of quiet lets a slow growth pass: 1 kB a second
    rows = [{"t": float(t), "total": 1000000 + t, "kinds": {"shale": 1000000 + t}, "cpu": 0, "n": 1, "unreadable": 0} for t in range(0, 401)]
    got = memsample.find_settled(rows, {**long, "settle_pss_tolerance": 0.01})
    assert got["state"] == "settled" and got["values"]["growth_kb_per_min"] == 60 and got["values"]["window_s"] == 300, got
    assert memsample.growth_kb_per_min(rows[:1]) == 0


# spec: DEV-233
@test
def no_run_starts_that_is_expected_to_end_after_the_deadline():
    """--deadline: local time; a run's estimate is measured or the table's, with the seeding only for copies that are neither up nor kept; a stage past it ends and lists what is missing"""
    import time

    assert memory.parse_deadline("2026-12-27 15:00") == time.mktime((2026, 12, 27, 15, 0, 0, 0, 0, -1))
    try:
        memory.parse_deadline("Sunday")
        raise AssertionError("accepted")
    except SystemExit:
        pass
    p = {"id": "A1", "runs": 2, "minutes": 20, "driver": "settle"}
    assert memory.run_estimate(p, [], 0) == 600 * memory.DEADLINE_MARGIN
    assert memory.run_estimate(p, [], 10) == 1200 * memory.DEADLINE_MARGIN
    done = [{"point": "A1", "outcome": "ok", "durations": {"run_s": 100}}]
    assert memory.run_estimate(p, done, 0) == 100 * memory.DEADLINE_MARGIN
    assert memory.run_estimate({**p, "id": "A2"}, [], 0) == 840 * memory.DEADLINE_MARGIN
    assert memory.missing_text([(p, 1), (p, 2), ({"id": "B1"}, 1)]) == "A1 (runs 1, 2), B1 (run 1)"
    acct = {"id": "C1", "runs": 1, "minutes": 10, "driver": sorted(drivers.ACCOUNT_DRIVERS)[0], "kind": "mail", "size": "small", "seed_minutes": 30}

    class Kept:
        def why_not(self, name, kind, size, extra, now):
            return None

    with Tmp() as tmp:
        stage = memory.Stage(args_for(tmp, deadline_at=1000.0), {}, [], "t")
        stage.now = "2026-12-25"
        assert stage.seed_min(acct) == 30
        stage.pool = type("Pool", (), {"copies": {("mail", "small", ()): {}}, "kept": None})()
        assert stage.seed_min(acct) == 0
        stage.pool = type("Pool", (), {"copies": {}, "kept": Kept()})()
        had = sys.modules.get("prefill")
        sys.modules["prefill"] = type("P", (), {"name_of": staticmethod(lambda kind, size, extra: "n")})
        try:
            assert stage.seed_min(acct) == 0
        finally:
            sys.modules.pop("prefill")
            if had:
                sys.modules["prefill"] = had
        assert stage.fits_deadline(p, [], clock=lambda: 1000.0 - 700) and not stage.fits_deadline(p, [], clock=lambda: 1000.0 - 600)
        stage.a.deadline_at = None
        assert stage.fits_deadline(p, [], clock=lambda: 1e12)
    rec, _ = memory.confirm(lambda: (run_of(outcome="void", reason="r"), None), lambda r: None, may_repeat=lambda: False)
    assert rec["outcome"] == "void" and "tries" not in rec
