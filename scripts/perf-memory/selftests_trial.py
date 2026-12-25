"""Self tests of the try-outs beside builds and tests (`--trial`, DEV-236)."""

import argparse
import os

import memdata
import memory
from selftests import Tmp, test

FACTS = {"builders": ["cargo", "rustc"], "lock": "yes", "slots": "2", "free_gb": 500.0, "mem_mb": 16000, "other_shales": 0, "psi": 0.0}


@test
def a_try_out_runs_beside_builds_but_keeps_six_gb():
    """spec: DEV-236"""
    assert memory.trial_refusal(FACTS, 50, 4000) is None
    assert "too big" in memory.trial_refusal(FACTS, 50, 16000 - 6144 + 1)
    assert "GB are free" in memory.trial_refusal({**FACTS, "free_gb": 1.0}, 50, 100)
    import guards

    real = guards.gather
    guards.gather = lambda *a, **k: dict(FACTS)
    try:
        cfg = {"guards": {"min_free_gb": 50, "busy_wait_s": 0, "clear_wait_s": 0}}
        args = argparse.Namespace(trial=True, run_dir=".")
        assert memory.wait_ready(args, cfg, {"need_mem_mb": 4000}, lambda why: None) is None
        args.trial = False
        assert "stayed busy" in memory.wait_ready(args, cfg, {"need_mem_mb": 4000}, lambda why: None)
    finally:
        guards.gather = real


@test
def a_try_out_does_not_take_the_test_lock():
    """spec: DEV-236"""
    seen, real = [], memory.subprocess.Popen

    class Done:
        def __init__(self, cmd, **kw):
            seen.append(cmd)

        def wait(self, timeout=None):
            return 0

        def poll(self):
            return 0

    memory.subprocess.Popen = Done
    try:
        memory.child_run("s", "r", 5, "unshare", True)
        memory.child_run("s", "r", 5, "unshare", False)
    finally:
        memory.subprocess.Popen = real
    assert seen[0][0] == "unshare" and seen[1][:3] == [memory.LOCK_SCRIPT, "run", "--"], seen


@test
def the_records_of_a_try_out_never_count():
    """spec: DEV-236"""
    rec = {"point": "A2", "run": 1, "outcome": "ok", "trial": True}
    assert "trial" in memdata.OPTIONAL
    assert memdata.done_keys([rec]) == set() and memdata.usable([rec]) == ([], {})


@test
def a_stage_is_never_started_as_a_try_out():
    """spec: DEV-236"""
    assert memory.cmd_start(argparse.Namespace(trial=True), []) == 2
