"""The forge list in the window of an account point (#1448, C6, DEV-215): where to click, and how to scroll until the list has no more pages.

The list of one repository is opened in the forge view (the main panel, FRG-296) by three clicks: the Forges icon of the ribbon (a run of one kind starts on the restored tab of the view,
a joint run starts on another tab; the click serves both), the row of the first favourite in the tree (it opens to its lists), and that repository's "Issues" row. Where these are drawn is not
guessed: an *unsampled* start of Shale in script mode (`shale --screenshot P --vault /vault --size WxH --keys '...|waitfor:@Issues|dump'`, src/script.rs, src/app.rs `dump_texts`) clicks the
first two itself and prints every drawn label with its centre, `script: "Issues" at X,Y` (window points), to the container's stderr. The favourites are the repositories of the settings (all of
the seeding, so `accounts.plan` names the first). What Shale remembers of the opened rows (`tree_folds` of the vault's state file) is forgotten before that start, else a restart would find the
repository open and its click would close it. The sampled start then clicks the three places with the real pointer (xrig `C x y`, window coordinates). What the two starts have in common and
what script mode switches off is in docs/perf/README.md ("The forge click").

The scroll: one round of wheel clicks at the list per poll (30 items a page, `VIEW_PAGE`, src/forge/list.rs asks the next page when the end of the list is in view); the scrolling ends
when no new page was asked for `forge_stall_rounds` rounds, or after `forge_rounds` rounds. What is asked is read from the server's log (`syncwatch.log_seen`).
"""
import json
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


RIBBON = "Forges: browse"  # the start of the tooltip of the ribbon's Forges icon, which is what a script reads of it


def places(log_text, size, repo):
    """The three places (x, y) of the click in the dump of a script run: the Forges icon of the ribbon, the row of the favourite `repo` and its "Issues" row. The last two must lie in the
    left half of the window (the tree of the view). `ValueError` with the reason when one is not drawn (the view is not open, the account is not shown, the repository is not open) or is
    not in the tree."""
    rows = [(t, int(x), int(y)) for t, x, y in DUMP_RE.findall(log_text)]
    w, h = size

    def first(what, found, right_edge):
        if not found:
            raise ValueError(f"the dump of the window lists no {what} ({len(rows)} labels drawn)")
        inside = [(x, y) for x, y in found if 0 <= x < right_edge and 0 <= y < h]
        if not inside:
            raise ValueError(f"the {what} is drawn at {found[0][0]},{found[0][1]} only, which is not where it belongs in a {w}x{h} window")
        return inside[0]

    ribbon = first("Forges icon of the ribbon", [(x, y) for t, x, y in rows if t.startswith(RIBBON)], w // 2)
    name = first(f"row of the repository {repo}", [(x, y) for t, x, y in rows if t == repo], w // 2)
    issues = first('label "Issues" in the tree', [(x, y) for t, x, y in rows if t == "Issues"], w // 2)
    return [ribbon, name, issues]


def forget_folds(vault):
    """Takes what the vault remembers of the opened rows of the trees out of its state file, so that both starts see the tree as a new window draws it."""
    path = os.path.join(vault, ".shale", "state.json")
    try:
        with open(path, encoding="utf-8") as f:
            state = json.load(f)
    except (OSError, ValueError):
        return
    if state.pop("tree_folds", None) is not None:
        with open(path, "w", encoding="utf-8") as f:
            json.dump(state, f)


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


def locate_args(a, repo):
    """The arguments of the unsampled start: a picture (the size of the picture proves the pixel ratio 1), the vault, the window size of a normal start, the script."""
    keys = f"timeout:{a['locate_timeout_s']}|waitfor:@{RIBBON}|click:@{RIBBON}|waitfor:@{repo}|click:@{repo}|waitfor:@Issues|dump"
    return ["--screenshot", "/out/locate.png", "--vault", "/vault", "--size", a["window"], "--keys", keys]


def locate(env, first, launch, options_extra):
    """The click places of the list (`places`): an unsampled start in the fence and profile of the run (`launch(env, first, args, sampled=False)`), its log and picture read, the
    container taken away. The profile is left as a start leaves it (the settings file may be written as in any start, the forge cache is in memory only: nothing that is measured
    is fetched into it). Returns the three places; raises RuntimeError with the reason."""
    a = env.acct
    repo = env.plan["repo"]
    forget_folds(env.vault)
    launch(env, first, locate_args(a, repo), sampled=False, extra=options_extra)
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
        return places(text, size, repo)
    except (OSError, ValueError) as e:
        raise RuntimeError(str(e)) from e


def click_lines(place):
    """The xrig script of the clicks: its times count from the start of the script, so each click has its own, 1.5 s after the one before (the row it needs is drawn by then)."""
    return [f"{1000 + 1500 * i} C {x} {y}" for i, (x, y) in enumerate(place)]


class ForgeScroll:
    """The wheel in the forge list: `round` is called once per poll of the first sync."""

    def __init__(self, env, place):
        self.env, self.left, self.flat, self.best, self.finished = env, env.acct["forge_rounds"], 0, 0, False
        env.win.xr(click_lines(place), 1, wait=env.g["start_timeout_s"])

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


def feed_lines(a):
    """The xrig script of one round in the Feeds view: `feed_bursts` bursts of the wheel, each with its own time."""
    return [f"0 M {a['feed_pointer']}"] + [f"{200 + i * a['feed_burst_ms']} W d {a['feed_wheel_clicks']}" for i in range(a["feed_bursts"])]


class FeedScroll:
    """The wheel in the Feeds view until the post index has the posts of the seeding or has not grown for `feed_stall_rounds` rounds (a failure: the feed must grow)."""
    finished = True

    def __init__(self, env):
        self.env, self.flat, self.best = env, 0, -1

    def round(self, count, pages):
        a = self.env.acct
        self.env.win.xr(feed_lines(a), 1, wait=60, focus=False)
        self.flat = self.flat + 1 if (count or 0) <= self.best else 0
        self.best = max(self.best, count or 0)
        if self.flat >= a["feed_stall_rounds"]:
            raise RuntimeError(f"the first sync stopped at {count} of {self.env.expect['count']}: the feed did not grow for {self.flat} rounds of scrolling")
