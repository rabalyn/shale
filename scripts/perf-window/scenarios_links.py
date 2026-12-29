"""The scenarios of the links table (#1673, DEV-238): `links-case` (open and settle, scroll to the end and back, type 10 s in one case note) and
`links-rename` (rename a note with many backlinks, then check every note of the vault). The case note is `--opt note=NAME`, its links `--opt count=N`."""
import json
import os
import time

import scenarios_ui as U
from metrics import require, results_settled_s, signatures_differ

EDITOR_REGION = "330,60,700,700"  # the note, left of the right sidebar
LISTS_REGION = "1060,40,290,500"  # the two upper of the three stacked views of the right sidebar: outgoing links and backlinks
LONG_NOTE_COUNT = 1000  # a case note with this many links is longer than the window: a scroll that moves nothing fails the run
RENAMED = "Renamed {count:05d}"


def case_of(run):
    return run.notes["case"], int(run.a.opts["count"])


def shown_note(vault):
    """The note of the active tab as Shale saved it in the vault's state, or None."""
    try:
        with open(os.path.join(vault, ".shale", "state.json"), encoding="utf-8") as f:
            state = json.load(f)
        pane = state["panes"][state.get("focused_pane", 0)]
        return pane["tabs"][pane.get("active", 0)].get("file")
    except (OSError, ValueError, LookupError):
        return None


def require_shown(run, name):
    """Wait until Shale's saved state names `name` as the open note (it looks every 5 s after input: the pointer is moved to give it one)."""
    run.xr(["0 M 700 8"], 1, "state-nudge")
    seen = None
    for look in range(30):
        seen = shown_note(run.vault)
        if seen == name + ".md":
            return
        time.sleep(1)
        if look % 7 == 6:
            run.xr(["0 M 702 8", "200 M 700 8"], 1, "state-nudge")
    require(False, f"the case note {name!r} is not the one shown: the open note is {seen!r}")


def quiet(run, **kw):
    """`run.settle` within a phase; the record of the wait for quiet after the start stays as it is."""
    before = run.result.get("startup_cpu_ms_per_s")
    run.settle(**kw)
    run.result["startup_cpu_ms_per_s"] = before


def open_phase(run):
    """Open the case note with the quick switcher and wait until it is quiet: the phase holds the memory of opening."""
    name, count = case_of(run)
    run.activate()
    time.sleep(0.5)
    lines = ["0 K 6f 2"]
    t = 700
    for ch in name:
        lines.append(f"{t} K {U.M.keysym(ch):x} 0")
        t += 45
    lines.append(f"{t + 500} K ff0d 0")
    tail = int(run.a.opts.get("open_tail", 60 if count >= 10000 else 20))
    rec, box = U.watch(run, "open", 0, script=lines, tail=tail, focus=True, extra=("-R", LISTS_REGION, "-I"), after=lambda: quiet(run, quiet_s=8, max_s=300))
    enter = [t for t, s in box["sends"] if s.startswith("K ff0d")][-1]
    U.frames_after_input(box, "open")
    after = [f for f in box["frames"] if f[0] >= enter]
    require(after, "no frame after the case note was chosen")
    rec["enter_to_frame_ms"] = round((after[0][1] - enter) / 1e6, 1)
    marks = U.M.marks_of(box["marks"], "I")
    rec["lists_filled_s"] = results_settled_s(marks, enter)
    require_shown(run, name)
    run.xr(["0 H"], 0, "lists", extra=("-R", LISTS_REGION))
    panel = U.M.marks_of(U.M.parse_marks(os.path.join(run.workdir, "lists.log")), "H")
    require(panel and len(set(panel[-1][1])) >= 3, "the right sidebar shows no lists")
    run.screenshot("open")


def scroll_phase(run):
    """Wheel down, Ctrl+End, wheel up, Ctrl+Home. The pointer is in the note; the hover preview is off in the settings."""
    name, count = case_of(run)
    lines = ["0 M 700 400", "200 H"]
    lines += [f"{500 + i * 120} W down 3" for i in range(40)] + ["5500 K ff57 2", "8000 H"]
    lines += [f"{8500 + i * 120} W up 3" for i in range(40)] + ["13500 K ff50 2", "16000 H"]
    _, box = U.watch(run, "scroll", 0, script=lines, tail=5, extra=("-R", EDITOR_REGION), after=lambda: quiet(run, quiet_s=4, max_s=120))
    U.frames_after_input(box, "scroll")
    pictures = U.shots(box)
    require(len(pictures) == 3, "a picture of the note is missing")
    moved = signatures_differ(pictures[0], pictures[1]) and signatures_differ(pictures[1], pictures[2])
    run.result["scrolled"] = moved
    short = count < LONG_NOTE_COUNT or name.startswith("Backlinks")  # the note many others link to has one line of its own
    require(moved or short, "scrolling to the end and back did not move the note")


def wait_on_disk(run, text):
    """Until the autosave has written `text`, at most 60 looks a second apart; `check_typed` then judges."""
    path = os.path.join(run.vault, run.notes["case"] + ".md")
    for _ in range(60):
        with open(path, encoding="utf-8") as f:
            if text in f.read():
                return
        time.sleep(1)


def type_phase(run):
    """10 s of typing (80 keys at 8 a second) at the end of the case note."""
    text = U.M.TEXT[: int(run.a.opts.get("keys", run.a.keys))]
    run.xr(["0 K ff57 2"], 2, "end-of-note", focus=True)
    lines, _ = U.M.type_script(text, run.a.rate)
    _, box = U.watch(run, "type", 0, script=lines, tail=int(run.a.opts.get("tail", 25)), keep_series=True)
    U.frames_after_input(box, "type")
    wait_on_disk(run, text)
    U.check_typed(run, "case", text)


def links_case(run):
    open_phase(run)
    scroll_phase(run)
    type_phase(run)


# ---------------------------------------------------------------- rename


def read_notes(vault):
    """{path relative to the vault, with `/`: bytes} of every note."""
    out = {}
    for dp, dn, fn in os.walk(vault):
        dn[:] = [d for d in dn if not d.startswith(".")]
        for f in fn:
            if f.endswith(".md"):
                path = os.path.join(dp, f)
                with open(path, "rb") as fh:
                    out[os.path.relpath(path, vault).replace(os.sep, "/")] = fh.read()
    return out


def renamed_vault(before, old, new):
    """What the vault must hold after the note `old` (in the root) was renamed to `new`: every `[[old]]` names `new`, nothing else changed."""
    link, to = f"[[{old}]]".encode(), f"[[{new}]]".encode()
    return {(new + ".md" if rel == old + ".md" else rel): data.replace(link, to) for rel, data in before.items()}


def rename_problem(before, after, old, new):
    """Why the vault after the rename is wrong, or None."""
    want = renamed_vault(before, old, new)
    missing, extra = sorted(set(want) - set(after)), sorted(set(after) - set(want))
    if missing or extra:
        return f"after the rename {len(missing)} notes are missing ({missing[:3]}) and {len(extra)} are new ({extra[:3]})"
    wrong = sorted(rel for rel in want if want[rel] != after[rel])
    if wrong:
        stale = sum(1 for rel in wrong if f"[[{old}]]".encode() in after[rel])
        return f"{len(wrong)} notes are not as they must be after the rename ({stale} still name the old note), first {wrong[:3]}"
    return None


def seconds_until(mtimes_ns, start_wall_ns):
    """Seconds from `start_wall_ns` to the last of the writes."""
    return round((max(mtimes_ns) - start_wall_ns) / 1e9, 3)


def mtimes(vault, rels):
    out = {}
    for rel in rels:
        try:
            out[rel] = os.stat(os.path.join(vault, *rel.split("/"))).st_mtime_ns
        except OSError:
            out[rel] = None
    return out


def wait_rewritten(vault, before, new_name, max_looks):
    """Until the renamed note is there and every linking note was written again, at most `max_looks` looks a second apart. The linking notes left."""
    left = dict(before)
    for _ in range(max_looks):
        now = mtimes(vault, left)
        left = {rel: was for rel, was in left.items() if now[rel] is None or now[rel] == was}
        if not left and os.path.exists(os.path.join(vault, new_name + ".md")):
            break
        time.sleep(1)
    return left


def links_rename(run):
    name, count = case_of(run)
    new = RENAMED.format(count=count)
    open_phase(run)
    before = read_notes(run.vault)
    linkers = [rel for rel, data in before.items() if f"[[{name}]]".encode() in data]
    require(len(linkers) == count, f"the vault has {len(linkers)} notes that link to {name!r}, not {count}")
    stamps = mtimes(run.vault, linkers)
    # the command palette, the command, Enter; in the dialog: select all, the new name, Enter
    lines, t = ["0 K 70 3"], 800
    for ch in "Rename the open note":
        lines.append(f"{t} K {U.M.keysym(ch):x} 0")
        t += 45
    lines += [f"{t + 500} K ff0d 0", f"{t + 2000} K 61 2"]
    t += 2400
    for ch in new:
        lines.append(f"{t} K {U.M.keysym(ch):x} 0")
        t += 45
    lines.append(f"{t + 500} K ff0d 0")
    left = {}

    def rewritten():
        left.update(wait_rewritten(run.vault, stamps, new, 300))
        quiet(run, quiet_s=8, max_s=120)

    rec, box = U.watch(run, "rename", 0, script=lines, tail=3, focus=True, after=rewritten)
    wall_minus_mono = time.time_ns() - time.monotonic_ns()
    enter = box["win"][4] + [t for t, s in box["sends"] if s.startswith("K ff0d")][-1]
    require(not left, f"{len(left)} of {count} linking notes were not written again, first {sorted(left)[:3]}")
    problem = rename_problem(before, read_notes(run.vault), name, new)
    require(problem is None, problem)
    rec["rename_s"] = seconds_until(mtimes(run.vault, linkers).values(), enter + wall_minus_mono)
    require_shown(run, new)
    run.screenshot("renamed")


SCENARIOS = {"links-case": links_case, "links-rename": links_rename}
