"""The size of Shale's window in a run (DEV-235). Xvfb 26 reports a 1280x1024 monitor whatever screen it was started with, and Shale then shrinks
its window to it, so a run on such a display measures another window than one in the test container. The harness asks for a monitor as large as
the screen, reads the window's real size through xrig, records it, and a run whose window is not the intended size is void."""

import os
import shutil
import sys
import tempfile

sys.path.insert(0, os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "perf-window"))
import measure  # noqa: E402  (the window rig)

_crtcs = None


def has_crtcs():
    """Whether this Xvfb knows `-crtcs` (the probe and the arguments are measure.py's, shared with perf-window)."""
    global _crtcs
    if _crtcs is None:
        _crtcs = measure.has_crtcs()
    return _crtcs


class Rig(measure.Rig):
    """The rig of scripts/perf-window, whose Xvfb has a monitor as large as its screen. With kwin its XDG_RUNTIME_DIR is a short folder of /tmp: below a long
    run folder Xwayland does not start (seen with a run folder of 99 characters; a socket's path has 108 at most)."""

    def __init__(self, display_mode, workdir, *a, **kw):
        super().__init__(display_mode, workdir, *a, **kw)
        self.runtime = tempfile.mkdtemp(prefix="shale-kw-", dir="/tmp") if display_mode == "kwin" else None

    def p(self, d):
        return self.runtime if d == "runtime" and self.runtime else super().p(d)

    def stop_all(self):
        try:
            super().stop_all()
        finally:
            self.remove_runtime()

    def remove_runtime(self):
        """For a run that stops its processes by its own register and not by `stop_all`."""
        if self.runtime:
            shutil.rmtree(self.runtime, ignore_errors=True)

    def spawn(self, argv, *a, **kw):
        argv = measure.with_monitor(argv, self.geometry, has_crtcs())
        return super().spawn(argv, *a, **kw)


size_of = measure.size_of


def note(env, size):
    """Put the size into the record. A size that once differed stays: a window that was wrong at any look was wrong for the run."""
    intended = env.cfg["accounts"]["window"]
    size = size or "unknown"
    old = env.rec.get("window")
    if old and old["size"] != old["intended"]:
        return
    env.rec["window"] = {"size": size, "intended": intended}


def look(env):
    """The window once more, at the end of a run (no key, no click). A Shale that is gone keeps the size read before."""
    try:
        size = env.win.measure()
    except Exception:  # the run's own outcome says what happened to Shale
        return
    if size:
        note(env, size)


def why_void(rec):
    """The reason a run says nothing because of its window, or None."""
    w = rec.get("window")
    if w and w["size"] != w["intended"]:
        return f"the window was {w['size']} instead of {w['intended']}, which changes Shale's memory"
    return None
