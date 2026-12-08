"""What the window rig does in the window (#1104, DEV-127): the steps of each scenario of measure.py, as keys and clicks of
xrig. Kept apart from measure.py because it is the part that follows the program's keys and layout (window of 1360 x 840
points: ribbon at x = 22, the right sidebar's icons at y = 22, the right sidebar's toggle at the bottom of the ribbon)."""
import os
import time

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
    return {"short": short[1], "short_lines": short[0], "big": big[1], "big_lines": big[0], "ticket": ticket[1], "ticket_lines": ticket[0], "twenty": twenty}


# ---------------------------------------------------------------- the layouts (config.toml of the private profile)


def layout_config(name):
    """The settings file for a layout of the right sidebar: `default` (no file), `r3` (outline, links, backlinks, each a view),
    `r3cal`, `r3graph` (plus the local graph), `r3wgraph` (r3, and the whole-vault graph in a pane next to the note)."""
    views = {"outline": ["outline"], "r3": ["outline", "outgoing", "backlinks"], "r3cal": ["outline", "outgoing", "backlinks", "calendar"], "r3graph": ["outline", "outgoing", "backlinks", "graph"], "r3wgraph": ["outline", "outgoing", "backlinks"]}
    if name not in views:
        return None
    out = ["[sidebars]"]
    for v in views[name]:
        out += ["[[sidebars.right]]", f'icons = ["panel:{v}"]', f'active = "panel:{v}"', "weight = 0"]
    return "\n".join(out) + "\n"


# ---------------------------------------------------------------- steps


def watch(run, name, seconds, script=None, tail=None, focus=False, keep_series=False):
    """A phase in which xrig runs `script` (lines) and watches the window; returns the record with frames and keys."""
    box = {}

    def fn():
        lines = script or []
        end = (max(int(l.split()[0]) for l in lines) / 1000.0) if lines else 0
        t = tail if tail is not None else max(1, int(seconds - end))
        sends, dmg, win = run.xr(lines, t, name, focus=focus)
        fr = M.frames_of(dmg)
        box.update({"sends": sends, "frames": fr, "win": win})
        dur = end + t
        out = {"frames": len(fr), "damage_events": len(dmg), "frames_per_min": round(len(fr) / (dur / 60.0), 1) if dur else None, "watch_s": dur}
        keys = [s for s in sends if s[1].startswith("K ")]
        if keys:
            out["key_latency"] = M.key_latencies(sends, fr)
            out["frames_per_key"] = round(len(fr) / len(keys), 2)
            last_key = keys[-1][0]
            after = [f for f in fr if f[0] > last_key]
            out["frames_after_last_key"] = len(after)
            out["last_frame_after_last_key_s"] = round((after[-1][1] - last_key) / 1e9, 2) if after else 0.0
            if win and len(win) > 4:
                out["cpu_tail"] = M.busy_after(run.sampler.cpu, win[4] + last_key)
                # CPU used from the first to the last key (what the typing itself cost), by the sampler
                first_key = keys[0][0]
                pts = [c for t_, c in run.sampler.cpu if win[4] + first_key <= t_ <= win[4] + last_key]
                out["cpu_typing_ms"] = round((pts[-1] - pts[0]) / 1e6, 1) if len(pts) > 1 else None
                out["cpu_per_key_ms"] = round(out["cpu_typing_ms"] / max(1, len(keys) - 1), 2) if out["cpu_typing_ms"] is not None else None
        out["frame_times_ns"] = [f[0] for f in fr][:3000]
        return out

    rec = run.phase(name, fn, keep_series=keep_series)
    return rec, box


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
        open_note(run, run.notes[note])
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
    watch(run, f"type-{which}", 0, script=lines, tail=tail, keep_series=True)
    # did the text arrive? the note on disk (autosave) must hold what was typed
    time.sleep(3)
    found = [os.path.join(dp, f) for dp, _, fn in os.walk(os.path.join(run.workdir, "vault")) for f in fn if f == run.notes[which] + ".md"]
    disk = open(found[0], encoding="utf-8").read() if found else ""
    run.result["text_arrived"] = {"typed_chars": len(text), "on_disk": text in disk, "umlauts_on_disk": [c for c in "äöüÄÖÜß" if c in text and c in disk], "missing_head": None if text in disk else next((i for i in range(len(text), 0, -1) if text[:i] in disk), 0)}
    run.result["type_info"] = {"keys": len(text), "rate": run.a.rate, "layout": _kv(run, "layout", "default"), "note": which, "note_lines": run.notes.get(which + "_lines")}


def nav_notes(run):
    prepare(run, "short")
    lines, t = [], 0
    for nm in run.notes["twenty"]:
        lines.append(f"{t} K 6f 2")
        tt = t + 600
        for ch in nm:
            lines.append(f"{tt} K {M.keysym(ch):x} 0")
            tt += 40
        lines.append(f"{tt + 400} K ff0d 0")
        t = tt + 2200
    watch(run, "nav-20-notes", 0, script=[l for l in lines], tail=3)
    run.result["nav_actions"] = {"nav-20-notes": len(run.notes["twenty"])}


def nav_scroll(run):
    prepare(run, "big")
    lines = [f"{i * 150} W down 3" for i in range(60)] + [f"{9000 + i * 150} W up 3" for i in range(60)]
    watch(run, "nav-scroll-2000-lines", 0, script=lines, tail=2)
    lines = [f"{i * 300} K ff56 0" for i in range(20)]  # PageDown
    watch(run, "nav-pagedown-x20", 0, script=lines, tail=2)
    run.result["nav_actions"] = {"nav-scroll-2000-lines": 120, "nav-pagedown-x20": 20}


def nav_views(run):
    prepare(run, "short")
    for name in ("search", "tags", "graph", "calendar", "mail", "tasks", "boards", "files"):
        x, y = RIBBON[name]
        watch(run, f"nav-view-{name}", 0, script=[click(x, y, 200)], tail=6)


def graph(run, which):
    """#1105: does the graph come to rest after it is opened? `which`: whole (a Graph tab) or local (the panel)."""
    sec = int(_kv(run, "watch", 300))
    if which == "whole":
        prepare(run, "short", layout="r3")
        rec, box = watch(run, "graph-whole-open", sec, script=[click(*RIBBON["graph"], 500)], tail=sec - 1, keep_series=True)
    else:
        prepare(run, "short", layout="r3graph")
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
