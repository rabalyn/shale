"""What the window rig does in the window (#1104, DEV-127): the steps of each scenario of measure.py, as keys and clicks of
xrig. Kept apart from measure.py because it is the part that follows the program's keys and layout (window of 1360 x 840
points: ribbon at x = 22, the right sidebar's icons at y = 22, the right sidebar's toggle at the bottom of the ribbon)."""
import hashlib
import os
import threading
import time

import gitlocal
from metrics import input_latencies, intervals, require, results_settled_s, shown_at, signatures_differ, sync_changes, thread_split

M = None  # the module measure.py, set by it (the pure parts: keysym, frames_of, key_latencies)

RIBBON = {"files": (22, 65), "search": (22, 98), "tags": (22, 135), "graph": (22, 207), "calendar": (22, 243), "mail": (22, 279), "tasks": (22, 316), "boards": (22, 352)}
LEFT_TOGGLE = (22, 22)
RIGHT_TOGGLE = (22, 780)
EDITOR_BODY = (700, 330)


def _kv(run, key, default):
    return run.a.opts.get(key, default)


# ---------------------------------------------------------------- the vault's notes, found from the files (the generator's shape)


def pick_notes(vault):
    """A short note, the longest note, a ticket with a long thread, and 20 more ordinary notes: their file stems."""
    plain, tickets = [], []
    for dp, dn, fn in os.walk(vault):
        dn[:] = [d for d in dn if not d.startswith(".")]
        for f in fn:
            if not f.endswith(".md"):
                continue
            p = os.path.join(dp, f)
            rel = os.path.relpath(p, vault)
            with open(p, encoding="utf-8") as fh:
                n = sum(1 for _ in fh)
            if rel.startswith("addons/Zammad-Tickets"):
                tickets.append((n, f[:-3], rel))
            elif not rel.startswith("addons"):
                plain.append((n, f[:-3], rel))
    plain.sort()
    tickets.sort()
    short = next(x for x in plain if 14 <= x[0] <= 24 and "/" not in x[2])
    big = plain[-1]
    mid = [x for x in plain if 30 <= x[0] <= 120 and "/" not in x[2]]
    ticket = next(x for x in tickets if x[0] >= 400)
    twenty = [x[1] for x in mid[:: max(1, len(mid) // 20)][:20]]
    if len(twenty) < 20:  # a small vault: ordinary notes of any folder too, as far as their names are unique
        names = [x[1] for x in plain]
        more = [x[1] for x in plain if 30 <= x[0] <= 120 and names.count(x[1]) == 1 and x[1] not in twenty]
        twenty += more[: 20 - len(twenty)]
    return {"short": short[1], "short_lines": short[0], "big": big[1], "big_lines": big[0], "ticket": ticket[1], "ticket_lines": ticket[0], "twenty": twenty}


# ---------------------------------------------------------------- the layouts (config.toml of the private profile)


def layout_config(name):
    """The settings file for a layout of the right sidebar: `default` (no file), `r3` (outline, links, backlinks, each a view),
    `r3cal`, `r3graph` (plus the local graph), `r3wgraph` (r3, and the whole-vault graph in a pane next to the note), `links` (outgoing links, backlinks and local graph
    stacked, and no hover preview: the links table, DEV-238)."""
    views = {"outline": ["outline"], "r3": ["outline", "outgoing", "backlinks"], "r3cal": ["outline", "outgoing", "backlinks", "calendar"], "r3graph": ["outline", "outgoing", "backlinks", "graph"], "r3wgraph": ["outline", "outgoing", "backlinks"], "links": ["outgoing", "backlinks", "graph"]}
    if name not in views:
        return None
    out = (["peek_hover_delay_ms = 0"] if name == "links" else []) + ["[sidebars]"]
    for v in views[name]:
        out += ["[[sidebars.right]]", f'icons = ["panel:{v}"]', f'active = "panel:{v}"', "weight = 0"]
    return "\n".join(out) + "\n"


# the layout a scenario needs without `--opt layout=`: the file with it is written before the program starts, so `prepare` cannot set it later
SCENARIO_LAYOUT = {"graph-whole": "r3", "graph-local": "r3graph", "graph-key-whole": "r3wgraph", "graph-key-local": "r3graph"}


def layout_for(scenario, opts):
    return opts.get("layout") or SCENARIO_LAYOUT.get(scenario, "default")


# ---------------------------------------------------------------- steps


def watch(run, name, seconds, script=None, tail=None, focus=False, keep_series=False, extra=(), after=None):
    """A phase in which xrig runs `script` (lines) and watches the window, then `after()` (still in the phase); returns the record with frames and keys."""
    box = {}

    def fn():
        lines = script or []
        end = (max(int(l.split()[0]) for l in lines) / 1000.0) if lines else 0
        t = tail if tail is not None else max(1, int(seconds - end))
        sends, dmg, win = run.xr(lines, t, name, focus=focus, extra=extra)
        fr = M.frames_of(dmg)
        box.update({"sends": sends, "frames": fr, "win": win, "marks": M.parse_marks(os.path.join(run.workdir, name + ".log"))})
        dur = end + t
        out = {"frames": len(fr), "damage_events": len(dmg), "frames_per_min": round(len(fr) / (dur / 60.0), 1) if dur else None, "watch_s": dur}
        out["input_ms"], out["inputs_missed"] = input_latencies(sends, fr)
        out["interval_ms"] = [round(x, 2) for x in intervals(sends, fr)]
        keys = [s for s in sends if s[1].startswith("K ")]
        if keys:
            out["key_latency"] = M.key_latencies(sends, fr)
            out["frames_per_key"] = round(len(fr) / len(keys), 2)
            last_key = keys[-1][0]
            later = [f for f in fr if f[0] > last_key]
            out["frames_after_last_key"] = len(later)
            out["last_frame_after_last_key_s"] = round((later[-1][1] - last_key) / 1e9, 2) if later else 0.0
            if win and len(win) > 4:
                out["cpu_tail"] = M.busy_after(run.sampler.cpu, win[4] + last_key)
                # CPU used from the first to the last key (what the typing itself cost), by the sampler
                first_key = keys[0][0]
                pts = [c for t_, c in run.sampler.cpu if win[4] + first_key <= t_ <= win[4] + last_key]
                out["cpu_typing_ms"] = round((pts[-1] - pts[0]) / 1e6, 1) if len(pts) > 1 else None
                out["cpu_per_key_ms"] = round(out["cpu_typing_ms"] / max(1, len(keys) - 1), 2) if out["cpu_typing_ms"] is not None else None
        out["frame_times_ns"] = [f[0] for f in fr][:3000]
        if after:
            after()
        return out

    rec = run.phase(name, fn, keep_series=keep_series)
    return rec, box


def frames_after_input(box, what):
    """Frames came after an input; the run fails when the window never changed."""
    ts = [t for t, s in box["sends"] if s[0] in "KCW"]
    require(ts and any(f[0] > ts[0] for f in box["frames"]), f"{what}: no frame after the input")


def shots(box):
    """The signatures `H` of a phase, in order."""
    return [b for _, b in M.marks_of(box["marks"], "H")]


def now_shown(run, name):
    """A signature of the window as it is now."""
    run.xr(["0 H"], 0, name)
    got = M.marks_of(M.parse_marks(os.path.join(run.workdir, name + ".log")), "H")
    require(got, f"no picture of the window ({name})")
    return got[-1][1]


def click(x, y, at):
    return f"{at} C {x} {y}"


def open_note(run, stem, wait=2.5):
    """Ctrl+O, the name, Enter: the quick switcher."""
    lines = ["0 K 6f 2"]
    t = 700
    for ch in stem:
        lines.append(f"{t} K {M.keysym(ch):x} 0")
        t += 45
    lines.append(f"{t + 500} K ff0d 0")
    run.xr(lines, 1, "open", focus=True)
    time.sleep(wait)


def prepare(run, note=None, layout=None):
    """The state before a measurement: the note open, the keyboard in it at its end, the layout of the panels in place."""
    layout = layout or _kv(run, "layout", "default")
    run.activate()  # kwin: the window must be the active one for the keyboard (no-op on Xvfb)
    time.sleep(0.5)
    if note:
        before = now_shown(run, "before-open")
        open_note(run, run.notes[note])
        require(signatures_differ(before, now_shown(run, "after-open")), f"the note {run.notes[note]!r} was not opened: the window looks as before")
    if layout == "r3wgraph":
        run.xr(["0 K 5c 2", "1500 C 22 207"], 1, "split", focus=True)  # Ctrl+Backslash, then the graph (ribbon) in the new pane
        time.sleep(4)
    if layout == "none":
        run.xr([click(*RIGHT_TOGGLE, 0)], 1, "rt")
    if _kv(run, "left", "1") == "0":
        run.xr([click(*LEFT_TOGGLE, 0)], 1, "lt")
    if note:
        run.xr([click(*EDITOR_BODY, 0), "300 K ff57 2"], 1, "end")  # a click in the note, Ctrl+End
        time.sleep(0.5)
        if _kv(run, "at", "end") == "middle":
            # `--opt at=middle`: the keys are typed in the middle of the note (Ctrl+Home, then a line down for half of its lines)
            downs = run.notes.get(note + "_lines", 0) // 2
            run.xr(["0 K ff50 2"] + [f"{100 + 3 * i} K ff54 0" for i in range(downs)], 1, "middle")
            time.sleep(2)
    time.sleep(1)
    run.screenshot(f"ready-{layout}")
    run.result["settle2_s"] = run.settle(quiet_s=8, max_s=90)


# ---------------------------------------------------------------- scenarios


def idle(run, mode):
    sec = run.a.seconds
    if mode != "nonote":
        prepare(run, "short")
    else:
        run.xr(["0 K 77 2"], 1, "close", focus=True)  # Ctrl+W: no note open
        time.sleep(2)
        run.screenshot("nonote")
        run.result["settle2_s"] = run.settle(quiet_s=8, max_s=90)
    if mode in ("focused", "nonote"):
        run.activate()
        time.sleep(1)
        watch(run, "idle-" + mode, sec, focus=True)
    elif mode == "unfocused":
        run.xr(["0 F none"], 1, "unfocus")
        time.sleep(2)
        watch(run, "idle-unfocused", sec)
    elif mode == "hidden":
        if not run.minimise():
            run.result["error"] = "no window manager: the window cannot be minimised in this display"
            return
        time.sleep(3)
        watch(run, "idle-hidden", sec, tail=sec)


def typing(run, which):
    n = int(_kv(run, "keys", run.a.keys))
    prepare(run, which)
    text = M.TEXT[:n]
    lines, _ = M.type_script(text, run.a.rate)
    tail = int(_kv(run, "tail", 25))
    _, box = watch(run, f"type-{which}", 0, script=lines, tail=tail, keep_series=True)
    frames_after_input(box, f"type-{which}")
    check_typed(run, which, text)


def check_typed(run, which, text):
    # did the text arrive? the note on disk (autosave) must hold what was typed
    time.sleep(3)
    found = [os.path.join(dp, f) for dp, _, fn in os.walk(os.path.join(run.workdir, "vault")) for f in fn if f == run.notes[which] + ".md"]
    disk = open(found[0], encoding="utf-8").read() if found else ""
    run.result["text_arrived"] = {"typed_chars": len(text), "on_disk": text in disk, "umlauts_on_disk": [c for c in "äöüÄÖÜß" if c in text and c in disk], "missing_head": None if text in disk else next((i for i in range(len(text), 0, -1) if text[:i] in disk), 0)}
    run.result["type_info"] = {"keys": len(text), "rate": run.a.rate, "layout": _kv(run, "layout", "default"), "note": which, "note_lines": run.notes.get(which + "_lines")}
    require(run.result["text_arrived"]["on_disk"], f"the typed text is not in the note {run.notes[which]!r} on disk")


def type_sync(run):
    """Typing in the short note while Shale's git sync (every minute) runs against a local bare repository."""
    for _ in range(180):
        if gitlocal.remote_tip(run.workdir) != run.git_seed:
            break
        time.sleep(0.5)
    require(gitlocal.remote_tip(run.workdir) != run.git_seed, "no sync at the start: the remote's tip did not move in 90 s")
    prepare(run, "short")
    n = int(_kv(run, "keys", 600))
    text = ((M.TEXT + "\n") * (n // len(M.TEXT) + 1))[:n]
    lines, _ = M.type_script(text, run.a.rate)
    tips, stop = [], threading.Event()

    def poll():
        while not stop.is_set():
            tips.append((time.monotonic_ns(), gitlocal.remote_tip(run.workdir)))
            stop.wait(0.25)

    th = threading.Thread(target=poll, daemon=True)
    th.start()
    try:
        _, box = watch(run, "type-sync", 0, script=lines, tail=int(_kv(run, "tail", 25)), keep_series=True)
    finally:
        stop.set()
        th.join()
    frames_after_input(box, "type-sync")
    keys = [t for t, s in box["sends"] if s.startswith("K ")]
    t0 = box["win"][4]
    during = sync_changes(tips, t0 + keys[0], t0 + keys[-1])
    check_typed(run, "short", text)
    run.result["sync"] = {"syncs_during_typing": len(during), "at_s": [round((t - t0 - keys[0]) / 1e9, 1) for t in during], "note_pushed": any(f.endswith(run.notes["short"] + ".md") for f in gitlocal.committed_files(run.workdir, run.git_seed, gitlocal.remote_tip(run.workdir)))}
    require(during, "no sync happened while typing: the remote's tip did not move between the first and the last key")


def note_hashes(vault):
    """{path: digest} of every note."""
    out = {}
    for dp, dn, fn in os.walk(vault):
        dn[:] = [d for d in dn if not d.startswith(".")]
        for f in fn:
            if f.endswith(".md"):
                with open(os.path.join(dp, f), "rb") as fh:
                    out[os.path.join(dp, f)] = hashlib.sha256(fh.read()).hexdigest()
    return out


RARE_WORD = "Quittenmarmelade"  # a word make-vault.py never writes


def plant_rare(vault, hashes_of):
    """Put the rare word into the first two notes of the root (by name)."""
    for path in sorted(p for p in hashes_of if os.path.dirname(p) == vault)[:2]:
        with open(path, "a", encoding="utf-8") as f:
            f.write(f"\n{RARE_WORD}\n")


def search(run):
    """The vault search (Ctrl+Shift+F, the left sidebar) typed key by key: a word in many notes, then one in two."""
    plant_rare(run.vault, note_hashes(run.vault))
    prepare(run, "short")
    before_notes = note_hashes(run.vault)
    run.xr(["0 K 66 3"], 2, "search-open", focus=True)  # Ctrl+Shift+F
    empty = now_shown_in(run, "search-empty")
    seen = [empty]
    for name, word in (("search-common", "Server"), ("search-rare", RARE_WORD)):
        lines = ["0 K 66 3"] + [f"{600 + i * 150} K {M.keysym(ch):x} 0" for i, ch in enumerate(word)]
        _, box = watch(run, name, 0, script=lines, tail=6, extra=("-R", SEARCH_REGION, "-I"))
        frames_after_input(box, name)
        seen.append(now_shown_in(run, name + "-shown"))
        run.screenshot(name)
        keys = [t for t, s in box["sends"] if s.startswith("K ")]
        run.result["phases"][-1]["results_settled_s"] = results_settled_s(M.marks_of(box["marks"], "I"), keys[-1])
    require(note_hashes(run.vault) == before_notes, "the keys of the search went into a note")
    require(signatures_differ(seen[0], seen[1]), "the common word showed no results: the panel looks as when empty")
    require(signatures_differ(seen[1], seen[2]), "the rare word did not change the results")


SEARCH_REGION = "44,110,276,690"  # the result list of the left sidebar, below the search box


def now_shown_in(run, name):
    run.xr(["0 H"], 0, name, extra=("-R", SEARCH_REGION))
    got = M.marks_of(M.parse_marks(os.path.join(run.workdir, name + ".log")), "H")
    require(got, f"no picture of the search panel ({name})")
    return got[-1][1]


def start(run):
    """From the start of the program to the first painted window, to the first frame that shows the vault, and until quiet."""
    run.watcher.wait(int(_kv(run, "start_watch", 90)) + 90)
    sends, dmg, win = M.parse_log(run.start_log)
    require(win, "no window of the program appeared")
    marks = M.parse_marks(run.start_log)
    t0 = win[4]
    frames = M.frames_of(dmg)
    seen = M.marks_of(marks, "I")
    blank = M.marks_of(marks, "H")[0][1]
    spawned = run.t_spawn_ns - t0
    painted = next((t for t, b in seen if t > spawned and b != blank), None)
    require(painted is not None, "nothing was painted")
    vault_at = shown_at(seen, seen[-1][1])
    require(vault_at is not None and signatures_differ(blank, seen[-1][1], 4), "the vault was not shown")
    quiet = M.quiet_at(run.sampler.cpu, run.t_spawn_ns)
    require(quiet is not None, "the program did not become quiet while it was watched")
    quiet_ns = run.t_spawn_ns + int(quiet * 1e9)

    def cpu_until(t_ns):
        return round(next((c for t, c in run.sampler.cpu if t >= t_ns), run.sampler.cpu[-1][1]) / 1e6, 1)

    snap = M.snapshot(run.pid)
    out = {
        "first_window_ms": round((painted - spawned) / 1e6, 1),
        "vault_shown_ms": round((vault_at - spawned) / 1e6, 1),
        "quiet_s": quiet,
        "cpu_to_first_window_ms": cpu_until(t0 + painted),
        "cpu_to_vault_ms": cpu_until(t0 + vault_at),
        "cpu_to_quiet_ms": cpu_until(quiet_ns),
    }
    split = thread_split({"threads": {}}, snap, run.pid)
    run.result["start"] = out
    fr = [f for f in frames if spawned <= f[0] <= quiet_ns - t0]
    run.result["phases"].append({"name": "start", "t0_ns": run.t_spawn_ns, "t1_ns": quiet_ns, "wall_s": quiet, "frames": len(fr), "interval_ms": [round(x, 2) for x in intervals([], fr)], "cpu": {**split, "children_ms": round((snap["cutime"] + snap["cstime"]) * 1000.0 / M.TICK, 1)}, **out})
    run.result["cpu_note"] = "start: the CPU split is taken when the watching ends, not at the quiet moment"
    run.check_renderer()


def nav_notes(run):
    prepare(run, "short")
    require(len(run.notes["twenty"]) >= 2, "the vault has too few notes to switch between")
    lines, t = ["0 H"], 100
    for nm in run.notes["twenty"]:
        lines.append(f"{t} K 6f 2")
        tt = t + 600
        for ch in nm:
            lines.append(f"{tt} K {M.keysym(ch):x} 0")
            tt += 40
        lines.append(f"{tt + 400} K ff0d 0")
        lines.append(f"{tt + 2000} H")
        t = tt + 2200
    _, box = watch(run, "nav-20-notes", 0, script=lines, tail=3)
    frames_after_input(box, "nav-notes")
    seen = shots(box)
    same = [i for i, (a, b) in enumerate(zip(seen, seen[1:])) if not signatures_differ(a, b)]
    require(len(seen) == len(run.notes["twenty"]) + 1 and not same, f"not every switch showed another note (unchanged at {same})")
    run.result["nav_actions"] = {"nav-20-notes": len(run.notes["twenty"])}


def nav_scroll(run):
    prepare(run, "big")
    run.xr(["0 K ff50 2"], 1, "top", focus=True)  # Ctrl+Home: `prepare` leaves the note at its end, where nothing can scroll down
    time.sleep(1)
    lines = ["0 H"] + [f"{100 + i * 150} W down 3" for i in range(60)] + ["9990 H"] + [f"{10000 + i * 150} W up 3" for i in range(60)] + ["19500 H"]
    _, box = watch(run, "nav-scroll-2000-lines", 0, script=lines, tail=2)
    frames_after_input(box, "nav-scroll")
    at = shots(box)
    require(signatures_differ(at[0], at[1]), "scrolling down did not move the note")
    require(signatures_differ(at[1], at[2]), "scrolling up did not move the note")
    lines = ["0 H"] + [f"{100 + i * 300} K ff56 0" for i in range(20)] + ["7500 H"]  # PageDown
    _, box = watch(run, "nav-pagedown-x20", 0, script=lines, tail=2)
    frames_after_input(box, "nav-pagedown")
    require(signatures_differ(*shots(box)), "PageDown did not move the note")
    run.result["nav_actions"] = {"nav-scroll-2000-lines": 120, "nav-pagedown-x20": 20}


def nav_views(run):
    prepare(run, "short")
    for name in ("search", "tags", "graph", "calendar", "mail", "tasks", "boards", "files"):
        x, y = RIBBON[name]
        _, box = watch(run, f"nav-view-{name}", 0, script=["0 H", click(x, y, 200), "5000 H"], tail=2)
        frames_after_input(box, f"nav-view-{name}")
        run.screenshot(f"view-{name}")
        require(signatures_differ(*shots(box)), f"the view {name} did not open: the window looks as before the click")


GRAPH_REGION = "1060,660,290,140"  # the lowest of the four panels of the right sidebar (layout r3graph)


def graph(run, which):
    """#1105: does the graph come to rest after it is opened? `which`: whole (a Graph tab) or local (the panel)."""
    sec = int(_kv(run, "watch", 300))
    if which == "whole":
        prepare(run, "short", layout="r3")
        rec, box = watch(run, "graph-whole-open", sec, script=["0 H", click(*RIBBON["graph"], 500), f"{(sec - 1) * 1000} H"], tail=1, keep_series=True)
        frames_after_input(box, "graph-whole")
        run.screenshot("graph-open")
        require(signatures_differ(*shots(box)), "the graph did not open: the window looks as before")
    else:
        prepare(run, "short", layout="r3graph")
        run.xr(["0 H"], 0, "graph-panel", extra=("-R", GRAPH_REGION))
        panel = M.marks_of(M.parse_marks(os.path.join(run.workdir, "graph-panel.log")), "H")
        require(panel and len(set(panel[-1][1])) >= 4, "the local graph's panel shows nothing")
        rec, box = watch(run, "graph-local-idle", sec, tail=sec, keep_series=True)
    fr = box["frames"]
    buckets = {}
    for f in fr:
        buckets[int(f[0] / 10e9)] = buckets.get(int(f[0] / 10e9), 0) + 1
    rec["frames_per_10s"] = [buckets.get(i, 0) for i in range(sec // 10 + 1)]
    cpu = run.sampler.cpu
    # run time per 10 s over the watch, from the sampler (ms)
    if box.get("win") and len(box["win"]) > 4:
        t0 = box["win"][4]
        per = []
        for i in range(sec // 10):
            a = [c for t_, c in cpu if t0 + i * 10e9 <= t_ < t0 + (i + 1) * 10e9]
            per.append(round((a[-1] - a[0]) / 1e6) if len(a) > 1 else None)
        rec["cpu_ms_per_10s"] = per


def graph_key(run, which):
    """What one typed key does to the graph: three single keys 45 s apart in a note, with the graph visible."""
    prepare(run, "short", layout="r3wgraph" if which == "whole" else "r3graph")
    watch(run, "graph-quiet", 40, tail=40)
    watch(run, f"graph-{which}-3keys", 0, script=[f"{i * 45000} K 78 0" for i in range(3)], tail=45, keep_series=True)


def type_phase(run):
    """Which event asks for the frames of one key: 20 distinct letters pressed (250 ms apart, held), then released; frames in the
    60 ms after each press and each release, and the frames in neither."""
    prepare(run, "short")
    letters = "abcdefghijklmnopqrst"
    lines = [f"{i * 250} K {ord(c):x} 0 1" for i, c in enumerate(letters)] + [f"{6000 + i * 250} K {ord(c):x} 0 2" for i, c in enumerate(letters)]
    rec, box = watch(run, "type-phase", 0, script=lines, tail=3)
    sends, fr = box["sends"], box["frames"]
    ks = [(t, s.split()[3]) for t, s in sends if s.startswith("K ")]
    out = {"press": [], "release": []}
    used = set()
    for t, ph in ks:
        n = [i for i, f in enumerate(fr) if t <= f[0] < t + 60_000_000]
        used.update(n)
        out["press" if ph == "1" else "release"].append(len(n))
    out["other_frames"] = len(fr) - len(used)
    out["gaps_ms_after_first_press"] = [round((f[0] - ks[5][0]) / 1e6, 1) for f in fr if ks[5][0] <= f[0] < ks[5][0] + 250_000_000]
    run.result["type_phase"] = out


def input_frames(run):
    """Frames after one input event of each kind (20 each, 400 ms apart, the window quiet in between): pointer moves in the
    editor, Shift pressed and released (no text), an arrow key (cursor moves, no text), a letter (text)."""
    prepare(run, "short")
    kinds = {
        "pointer-move": [f"{i * 400} M {500 + (i % 2) * 60} 400" for i in range(20)],
        "shift-press-only": [f"{i * 400} K ffe1 0 1" for i in range(1)] + [],
        "arrow-left": [f"{i * 400} K ff51 0 0" for i in range(20)],
        "letter-x": [f"{i * 400} K 78 0 0" for i in range(20)],
    }
    kinds["shift-press-only"] = [f"{i * 800} K ffe1 0 1" if i % 2 == 0 else f"{i * 800 - 400} K ffe1 0 2" for i in range(0)] + [f"{i * 800} K ffe1 0 1" for i in range(10)]
    out = {}
    for name, lines in kinds.items():
        if name == "shift-press-only":
            lines = []
            for i in range(10):
                lines += [f"{i * 800} K ffe1 0 1", f"{i * 800 + 400} K ffe1 0 2"]
        rec, box = watch(run, "input-" + name, 0, script=lines, tail=2)
        evs = [t for t, s in box["sends"] if s[0] in "KM"]
        n = [sum(1 for f in box["frames"] if t <= f[0] < t + 100_000_000) for t in evs]
        out[name] = {"events": len(evs), "frames_within_100ms_per_event": round(sum(n) / max(1, len(evs)), 2), "per_event": n[:20], "main_ms_per_event": round(rec["total"].get("main_run_ms", 0) / max(1, len(evs)), 2)}
    run.result["input_frames"] = out


SCENARIOS = {
    "start": start,
    "search": search,
    "type-sync": type_sync,
    "input-frames": input_frames,
    "type-phase": type_phase,
    "idle-focused": lambda r: idle(r, "focused"),
    "idle-unfocused": lambda r: idle(r, "unfocused"),
    "idle-hidden": lambda r: idle(r, "hidden"),
    "idle-nonote": lambda r: idle(r, "nonote"),
    "type-short": lambda r: typing(r, "short"),
    "type-big": lambda r: typing(r, "big"),
    "type-ticket": lambda r: typing(r, "ticket"),
    "nav-notes": nav_notes,
    "nav-scroll": nav_scroll,
    "nav-views": nav_views,
    "graph-whole": lambda r: graph(r, "whole"),
    "graph-local": lambda r: graph(r, "local"),
    "graph-key-whole": lambda r: graph_key(r, "whole"),
    "graph-key-local": lambda r: graph_key(r, "local"),
}


def explore(run):
    """For finding the way in a window: runs the script of `--opt script=FILE` (xrig lines; `P name` takes a picture,
    saved as a PNG in the output folder) and stops. Not a measurement."""
    run.activate()
    time.sleep(1)
    lines = [l.rstrip("\n") for l in open(_kv(run, "script", "")) if l.strip() and not l.startswith("#")]
    out, shots = [], []
    for l in lines:
        ms, act, *rest = l.split(None, 2)
        if act == "P":
            sp = f"{run.workdir}/{rest[0]}.ppm"
            shots.append((sp, rest[0]))
            l = f"{ms} P {sp}"
        out.append(l)
    run.xr(out, 2, "explore")
    for sp, name in shots:
        if os.path.exists(sp):
            M.ppm_to_png(sp, os.path.join(run.a.out_dir, f"{run.a.label}-{name}.png"))


SCENARIOS["explore"] = explore
