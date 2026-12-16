"""The forge list in the window of an account point (#1448, C6, DEV-215): where to click, and how to scroll until the list has no more pages.

The tab `{"view": "forge"}` is restored from the vault's state file (a ForgeRef is not saved, src/vault_state.rs `SavedTab` has no forge field), so the list of one repository is
opened by a click on the "Issues" row of the repository in the Forges section of the right sidebar (src/forge/sidebar.rs `repo`, the label is `ItemKind::Issue.title()`; the settings of the run
place the section there, `accounts.FORGE_SIDEBAR`). Where that row
is drawn is not guessed: an *unsampled* start of Shale in script mode (`shale --screenshot P --vault /vault --size WxH --keys 'waitfor:@Issues|dump'`, src/script.rs, src/app.rs
`dump_texts`) prints every drawn label with its centre, `script: "Issues" at X,Y` (window points), to the container's stderr; the first such line is the first followed repository of
the first account (the settings name the repositories of the seeding in order, so every repository of the account is followed). The sampled start then clicks there with the
real pointer (xrig `C x y`, window coordinates). What the two starts have in common and what script mode switches off is in docs/perf/README.md ("The forge click").

The scroll: one round of wheel clicks at the list per poll (30 items a page, `VIEW_PAGE`, src/forge/list.rs asks the next page when the end of the list is in view); the scrolling ends
when no new page was asked for `forge_stall_rounds` rounds, or after `forge_rounds` rounds. What is asked is read from the server's log (`syncwatch.log_seen`).
"""
import os
import re
import struct
import time

import runone

DUMP_RE = re.compile(r'script: "((?:[^"\\]|\\.)*)" at (-?\d+),(-?\d+)')


def window_size(text):
    """(width, height) of a size `WIDTHxHEIGHT`."""
    w, h = text.lower().split("x")
    return int(w), int(h)


def issues_place(log_text, size):
    """The place (x, y) of the first drawn label "Issues" in the dump of a script run, which must lie in the right half of the window (the right sidebar, where the settings of the run
    place the Forges section). `ValueError` with the reason when there is none (the account is not shown, the Forges section is not visible) or it is not in the sidebar."""
    rows = [(t, int(x), int(y)) for t, x, y in DUMP_RE.findall(log_text)]
    issues = [(x, y) for t, x, y in rows if t == "Issues"]
    if not issues:
        raise ValueError(f"the dump of the window lists no label \"Issues\" ({len(rows)} labels drawn): the Forges section does not show a followed repository")
    w, h = size
    right = [(x, y) for x, y in issues if w // 2 <= x < w and 0 <= y < h]
    if not right:
        raise ValueError(f"the label \"Issues\" is drawn at {issues[0][0]},{issues[0][1]} only, which is not in the sidebar (the right half) of a {w}x{h} window")
    x, y = right[0]
    return x, y


def png_size(path):
    """(width, height) of a PNG file from its header; None when it is not one."""
    try:
        with open(path, "rb") as f:
            head = f.read(24)
    except OSError:
        return None
    if head[:8] != b"\x89PNG\r\n\x1a\n" or head[12:16] != b"IHDR":
        return None
    return struct.unpack(">II", head[16:24])


def locate_args(a):
    """The arguments of the unsampled start: a picture (the size of the picture proves the pixel ratio 1), the vault, the window size of a normal start, the script."""
    keys = f"timeout:{a['locate_timeout_s']}|waitfor:@Issues|dump"
    return ["--screenshot", "/out/locate.png", "--vault", "/vault", "--size", a["window"], "--keys", keys]


def locate(env, first, launch, options_extra):
    """The click place of the first Issues row: an unsampled start in the fence and profile of the run (`launch(env, first, args, sampled=False)`), its log and picture read, the
    container taken away. The profile is left as a start leaves it (the settings file may be written as in any start, the forge cache is in memory only: nothing that is measured
    is fetched into it). Returns (x, y); raises RuntimeError with the reason."""
    a = env.acct
    launch(env, first, locate_args(a), sampled=False, extra=options_extra)
    log = env.fence.log_path
    end = time.monotonic() + a["locate_timeout_s"] + 60
    while env.fence.proc.poll() is None and time.monotonic() < end:
        runone.tick(env)  # the guards of the machine are looked at while the start waits
        time.sleep(0.5)
    rc = env.fence.proc.poll()
    env.fence.stop(env.g["quit_timeout_s"])
    if rc != 0:
        raise RuntimeError(f"the start that finds the Issues row {'did not end in time' if rc is None else 'ended with exit code ' + str(rc)}: a drawn label \"Issues\" was not found (see the log of the run)")
    size = window_size(a["window"])
    got = png_size(os.path.join(env.out, "locate.png"))
    if got != size:
        raise RuntimeError(f"the picture of the start that finds the Issues row is {got}, not {size}: the pixel ratio is not 1 or the window is not the size of a normal start, so its places are not the places of the sampled start")
    try:
        text = open(log, encoding="utf-8", errors="replace").read()
        return issues_place(text, size)
    except (OSError, ValueError) as e:
        raise RuntimeError(str(e)) from e


class ForgeScroll:
    """The wheel in the forge list: `round` is called once per poll of the first sync."""

    def __init__(self, env, place):
        self.env, self.place, self.left, self.flat, self.best, self.finished = env, place, env.acct["forge_rounds"], 0, 0, False
        env.win.xr([f"1000 C {place[0]} {place[1]}"], 1, wait=env.g["start_timeout_s"])

    def round(self, count, pages):
        a = self.env.acct
        if self.finished:
            return
        if len(pages) > self.best:
            self.best, self.flat = len(pages), 0
        else:
            self.flat += 1
        if self.left <= 0 or (self.best and self.flat >= a["forge_stall_rounds"]):
            self.finished = True
            return
        self.left -= 1
        self.env.win.xr([f"0 M {a['forge_pointer']}", f"200 W d {a['feed_wheel_clicks']}"], 1, wait=60, focus=False)


class FeedScroll:
    """The wheel in the Feeds view until the post index has the posts of the seeding or has not grown for `feed_stall_rounds` rounds (a failure: the feed must grow)."""
    finished = True

    def __init__(self, env):
        self.env, self.flat, self.best = env, 0, -1

    def round(self, count, pages):
        a = self.env.acct
        self.env.win.xr([f"0 M {a['feed_pointer']}", f"200 W d {a['feed_wheel_clicks']}"], 1, wait=60, focus=False)
        self.flat = self.flat + 1 if (count or 0) <= self.best else 0
        self.best = max(self.best, count or 0)
        if self.flat >= a["feed_stall_rounds"]:
            raise RuntimeError(f"the first sync stopped at {count} of {self.env.expect['count']}: the feed did not grow for {self.flat} rounds of scrolling")
