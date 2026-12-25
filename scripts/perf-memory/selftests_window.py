"""Self tests of the window's size (DEV-235): the monitor of the rig, the record, the void run."""

import os

import winsize
from selftests import Tmp, test


class _Env:
    def __init__(self):
        self.rec, self.cfg = {"params": {}, "outcome": "ok", "reason": "", "swap_kb": 0}, {"accounts": {"window": "1360x840"}}


@test
def the_rig_asks_for_a_monitor_as_large_as_its_screen():
    """spec: DEV-235"""
    import measure

    seen, real, was = [], measure.Rig.spawn, winsize._crtcs
    measure.Rig.spawn = lambda self, argv, *a, **kw: seen.append(argv)
    try:
        rig = winsize.Rig.__new__(winsize.Rig)
        rig.geometry = (1600, 1000)
        winsize._crtcs = True
        rig.spawn(["Xvfb", ":5"], {}, "xvfb")
        rig.spawn(["shale"], {}, "shale")
        winsize._crtcs = False
        rig.spawn(["Xvfb", ":5"], {}, "xvfb")
    finally:
        measure.Rig.spawn, winsize._crtcs = real, was
    assert seen == [["Xvfb", ":5", "-crtcs", "1@1600x1000"], ["shale"], ["Xvfb", ":5"]], seen


@test
def a_run_with_another_window_size_is_void():
    """spec: DEV-235"""
    import memdata
    import memory

    assert "window" in memdata.OPTIONAL
    for size, outcome in (("1360x840", "ok"), ("1280x840", "void"), ("unknown", "void")):
        env = _Env()
        winsize.note(env, None if size == "unknown" else size)
        assert env.rec["window"] == {"size": size, "intended": "1360x840"}
        memory.judge(env.rec)
        assert env.rec["outcome"] == outcome and (outcome == "ok" or size in env.rec["reason"]), env.rec
    env = _Env()  # a size that was wrong once stays
    winsize.note(env, "1280x840")
    winsize.note(env, "1360x840")
    assert env.rec["window"]["size"] == "1280x840"


@test
def the_window_in_the_container_is_read_from_the_log_of_xrig():
    """spec: DEV-235"""
    import fence

    with Tmp() as tmp:
        os.makedirs(os.path.join(tmp, "out"))

        def run(cmd, *a):
            with open(os.path.join(tmp, "out", os.path.basename(cmd[cmd.index("-o") + 1])), "w") as f:
                f.write("W 7 0 0 1360 840 12345\n")
            return 0, "", ""

        win = fence.Window(run, "podman", "c", "/xrig/xrig", tmp, 1, display=":99")
        assert win.measure() == "1360x840"
