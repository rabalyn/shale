"""The tests of the last workloads of the memory harness (#1448, DEV-214 to DEV-219): the forge list, joint runs, the memory cap, the cores, the graphics card, the kernel's peaks.

Fakes only (no Shale, no container, no display, no clock): a fake `podman`, a folder of files for /proc and /sys, and stand-in functions for what starts a program.
"""
import os
import struct

import accounts
import forgeview
import syncwatch
from selftests import Tmp, test, write
from selftests_acct import FakeSampler, acct_env, seeded


def png(path, w, h):
    """A file with the header of a PNG of this size (all the harness reads)."""
    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + struct.pack(">I", 13) + b"IHDR" + struct.pack(">II", w, h) + b"\x08\x02\x00\x00\x00")


DUMP = 'script: "Notes" at 60,40\nscript: "Issues" at 70,30\nscript: "Memory forge (Forgejo)" at 1120,100\nscript: "Issues" at 1170,150\nscript: "Pull requests" at 1180,180\nscript: "Issues" at 1170,300\n'


@test
def the_issues_row_is_found_from_the_dump_of_a_script_start_and_refused_when_it_is_not_in_the_sidebar():
    """issues_place: the first label \"Issues\" of the dump, right of the middle of the window; none, or one on the left, is refused with the reason; png_size reads a header"""
    assert forgeview.issues_place(DUMP, (1360, 840)) == (1170, 150)  # the label at 70,30 is in the left half: not the sidebar of the run
    for text, why in (("script: \"Notes\" at 60,40\n", "lists no label"), ('script: "Issues" at 90,60\n', "not in the sidebar"), ('script: "Issues" at 1170,900\n', "not in the sidebar")):
        try:
            forgeview.issues_place(text, (1360, 840))
            raise AssertionError(why)
        except ValueError as e:
            assert why in str(e), str(e)
    assert forgeview.window_size("1360x840") == (1360, 840)
    with Tmp() as tmp:
        png(os.path.join(tmp, "a.png"), 1360, 840)
        assert forgeview.png_size(os.path.join(tmp, "a.png")) == (1360, 840) and forgeview.png_size(os.path.join(tmp, "none.png")) is None
        write(tmp, "b.png", "not a png at all, not a png at all")
        assert forgeview.png_size(os.path.join(tmp, "b.png")) is None


class Proc:
    def __init__(self, rc):
        self.rc = rc

    def poll(self):
        return self.rc


class Fx:
    """A fence whose process has ended with `rc`, and a log with what the script start printed."""

    def __init__(self, rc, log):
        self.proc, self.log_path, self.stopped = Proc(rc), log, False

    def stop(self, grace=0):
        self.stopped = True


def locate_env(tmp, rc=0, dump=DUMP, size=(1360, 840)):
    acctrun, env = acct_env(tmp)
    env.out = os.path.join(tmp, "out")
    os.makedirs(env.out)
    write(tmp, "ui.log", dump)
    png(os.path.join(env.out, "locate.png"), *size)
    launched = []

    def launch(e, first, args, sampled=True, extra=()):
        launched.append((first, list(args), sampled, list(extra)))
        e.fence = Fx(rc, os.path.join(tmp, "ui.log"))

    return env, launch, launched


@test
def the_forge_click_comes_from_an_unsampled_start_of_the_same_window_size_and_not_from_a_guess():
    """locate: an unsampled script start with the window size of a normal start, `waitfor:@Issues|dump`, the settings kept; the picture must have the window's size (pixel ratio 1); a failed start or a missing row is a failure naming the reason; the container is taken away"""
    with Tmp() as tmp:
        env, launch, launched = locate_env(tmp)
        assert forgeview.locate(env, True, launch, ["--env", "SHALE_KEEP_CONFIG=1"]) == (1170, 150)
        first, args, sampled, extra = launched[0]
        assert first is True and sampled is False and extra == ["--env", "SHALE_KEEP_CONFIG=1"] and env.fence.stopped
        assert args[args.index("--size") + 1] == "1360x840" == env.acct["window"] and "waitfor:@Issues|dump" in args[args.index("--keys") + 1] and args[args.index("--vault") + 1] == "/vault"
        assert args[:2] == ["--screenshot", "/out/locate.png"]
    for kw, why in (({"rc": 4}, "exit code 4"), ({"rc": None}, "did not end in time"), ({"size": (2720, 1680)}, "pixel ratio"), ({"dump": 'script: "Notes" at 1,1\n'}, "no label")):
        with Tmp() as tmp:
            env, launch, _ = locate_env(tmp, **kw)
            env.acct["locate_timeout_s"] = -61  # no waiting for the process that does not end
            try:
                forgeview.locate(env, False, launch, [])
                raise AssertionError(why)
            except RuntimeError as e:
                assert why in str(e), str(e)
            assert env.fence.stopped


class Win:
    def __init__(self):
        self.sent = []

    def xr(self, lines, *a, **k):
        self.sent.append(lines)


@test
def the_forge_list_is_scrolled_until_no_new_page_was_asked_and_the_feed_rule_does_not_apply_to_it():
    """sync_loop with the forge scroll: no count (None) is no stall; the list is clicked once at the located place, scrolled while pages come, the scrolling ends after forge_stall_rounds rounds without a new page
    (or forge_rounds), and a quiet tree before that does not end the run; the record has the requests, the pages and the last page"""
    with Tmp() as tmp:
        acctrun, env = acct_env(tmp)
        env.p = {**env.p, "kind": "forgejo"}
        env.expect = {"sign": "server-log", "count": 50, "patterns": [syncwatch.FORGE_LIST], "pages_of": syncwatch.FORGE_LIST, "project": "p", "service": "forgejo"}
        env.win, env.forge_place = Win(), (70, 150)
        env.sampler = FakeSampler(lambda: None)
        seen = [0]
        asked = {1: [1], 2: [1, 2], 3: [1, 2, 3], 4: [1, 2, 3, 4]}

        def log_seen(run, podman, project, service, since, patterns, pages_of=None):
            seen[0] += 1
            pages = asked.get(seen[0], [1, 2, 3, 4])
            return {patterns[0]: len(pages) + 1}, pages

        real = syncwatch.log_seen
        syncwatch.log_seen = log_seen
        try:
            step = acctrun.forgeview.ForgeScroll(env, env.forge_place)
            assert env.win.sent == [["1000 C 70 150"]]
            acctrun.sync_loop(env, syncwatch.Watch(env.expect, 300, 0.1, proof_wait_s=300), step, 1.0)
        finally:
            syncwatch.log_seen = real
        wheels = [x for x in env.win.sent if len(x) == 2]
        a = env.acct
        assert step.finished and all(w == [f"0 M {a['forge_pointer']}", f"200 W d {a['feed_wheel_clicks']}"] for w in wheels)
        assert len(wheels) == 3 + a["forge_stall_rounds"], len(wheels)  # a round per poll: while a new page came (the first three), then the rounds without one
        assert seen[0] > 6, "a tree that was quiet at the 6th poll did not end the run while the scrolling went on"
        d = env.rec["durations"]
        assert d["pages_seen"] == 4 and d["last_page"] == 4 and d["requests_seen"] == 5
        env.acct["forge_rounds"] = 2  # forge_rounds ends the scrolling too
        s2 = acctrun.forgeview.ForgeScroll(env, (1, 1))
        for i in range(5):
            s2.round(None, [1, 2, 3, 4][: i + 1])
        assert s2.finished and len([x for x in env.win.sent if len(x) == 2]) == len(wheels) + 2


@test
def the_forge_restart_opens_and_scrolls_the_list_like_the_first_sync_and_the_feed_still_must_grow():
    """restart (forge workload) runs the first-sync routine with its own phase names and notes a cut-off first sync; FeedScroll fails when the post count does not grow for feed_stall_rounds rounds"""
    with Tmp() as tmp:
        acctrun, env = acct_env(tmp)
        env.plan, env.keep = {"workload": "forge"}, {"cut_off": True}
        called = []
        real = acctrun.first_sync
        acctrun.first_sync = lambda e, names=("first-sync", "after-sync"): called.append(names)
        try:
            acctrun.restart(env)
        finally:
            acctrun.first_sync = real
        assert called == [("restart-list", "after-list")] and env.rec["disturbances"] == ["restart from a first sync that was cut off at the stop time"]
        env.win, env.expect = Win(), {"count": 100}
        feed = forgeview.FeedScroll(env)
        feed.round(10, [])
        feed.round(20, [])
        for _ in range(env.acct["feed_stall_rounds"] - 1):
            feed.round(20, [])
        try:
            feed.round(20, [])
            raise AssertionError("stalled")
        except RuntimeError as e:
            assert "did not grow" in str(e)
        p = {**env.p, "kind": "forgejo"}
        pl = accounts.plan("forgejo", seeded("forgejo", tmp, counts={"issues": 50}, issues_per_repo={"mem-repo-00": 50}), p, {"post_index_keep": 1}, tmp, token_of=lambda n: "tok")
        assert pl["expect"]["patterns"] == [syncwatch.FORGE_LIST] and pl["expect"]["pages_of"] == syncwatch.FORGE_LIST and pl["workload"] == "forge" and pl["views"] == ["forge"]
