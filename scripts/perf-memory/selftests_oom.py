"""The tests of what lets a measurement run out of memory (#1448, DEV-225 to DEV-232). No systemd, no container: the calls are inspected and
the files of the state folder are real."""
import os
import subprocess
import tempfile

import memdata
import memory
import service
import state
from selftests import Tmp, args_for, runone_params, sample_record, test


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
