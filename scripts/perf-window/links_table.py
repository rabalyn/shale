"""The table of runs `links` of baseline.py (#1673, DEV-238): notes with many links and many backlinks, one vault for every case."""
import json
import os
import statistics

import links_vault

REPEATS = 3
PASSES = ("all",)
LIMIT_S = 900
KINDS = {"out": "links out", "back": "backlinks", "one": "links to one note", "missing": "links to notes that do not exist", "embed": "embedded notes"}
RENAMES = tuple(("back", n) for n in links_vault.COUNTS)
CASE_NAMES = tuple(f"{k}-{n}" for k, n in sorted(links_vault.CASES, key=lambda c: c[1]))


def runs(cases=CASE_NAMES, repeats=REPEATS, passes=PASSES):
    """Repeat by repeat, so that a cut table has at least one of each; within a repeat the small cases first, a rename after its case."""
    out = []
    for p in passes:
        for r in range(1, repeats + 1):
            for case in cases:
                kind, count = case.rsplit("-", 1)
                count = int(count)
                for scenario in ("links-case", "links-rename"):
                    if scenario == "links-case" or (kind, count) in RENAMES:
                        out.append({"table": "links", "pass": p, "size": count, "kind": kind, "case": case, "note": links_vault.case_name(kind, count), "scenario": scenario, "rep": r,
                                    "key": f"links/{p}/{scenario}/{case}/{r}"})
    return out


def estimate_s(run):
    """A guess for one run in seconds: copying the vault of 10,000 files, the start, the phases and the quiet waits."""
    base = 135 if run["scenario"] == "links-case" else 105
    return base * (1.6 if run["size"] >= 10000 else 1.0) * (1.2 if run["pass"] == "weak" else 1.0)


def options(run):
    return ["--opt", "layout=links", "--opt", f"note={run['note']}", "--opt", f"count={run['size']}"]


# ---------------------------------------------------------------- the report

COLUMNS = (
    ("peak MB", "open", ("peak_mb",)),
    ("settled MB", "open", ("settled_mb",)),
    ("lists filled s", "open", ("lists_filled_s",)),
    ("open: Enter to picture ms", "open", ("enter_to_frame_ms",)),
    ("CPU s", None, ("cpu_s",)),
    ("Shale's CPU s", None, ("shale_cpu_s",)),
    ("frame median ms", None, ("frame", "frame_ms", "p50")),
    ("frame p95 ms", None, ("frame", "frame_ms", "p95")),
    ("frame worst ms", None, ("frame", "frame_ms", "max")),
    ("key to picture median ms", None, ("input_ms", "p50")),
    ("key to picture p95 ms", None, ("input_ms", "p95")),
    ("inputs without a picture", None, ("inputs_missed",)),
    ("rename s", "rename", ("rename_s",)),
)
ACTIONS = ("open", "scroll", "type", "rename")


def value(rec, action, path):
    v = (rec.get("actions") or {}).get(action)
    for k in path:
        v = v.get(k) if isinstance(v, dict) else None
    return v


def cell(records, action, path):
    values = [v for v in (value(r, action, path) for r in records) if v is not None]
    if not values:
        return "-"
    return f"{statistics.median(values):g} ({min(values):g} to {max(values):g})"


def rows_of(kind):
    """The rows of a kind's table: (label, case); a links-out row has its control note next to it."""
    out = []
    for k, n in sorted((c for c in links_vault.CASES if c[0] == kind), key=lambda c: c[1]):
        out.append((f"{n}", f"{k}-{n}"))
        if kind == "out":
            out.append((f"{n} control (text only)", f"text-{n}"))
    return out


def markdown(records):
    ok = [r for r in records if r["status"] == "ok"]
    failed = [r for r in records if r["status"] != "ok"]
    out = [f"# Links and backlinks\n\nRuns: {len(ok)} ok, {len(failed)} failed. Median (lowest to highest). A value that grows with the count although only a screenful is visible is a finding.\n"]
    for kind, title in KINDS.items():
        for action in ACTIONS:
            rows = []
            for label, case in rows_of(kind):
                mine = [r for r in ok if r["case"] == case and value(r, action, ("wall_s",)) is not None]
                if mine:
                    rows.append((label, len(mine), mine))
            if not rows:
                continue
            cols = [(n, p) for n, only, p in COLUMNS if only in (None, action)]
            out.append(f"\n## {title}, {action}\n\n| count | runs | " + " | ".join(n for n, _ in cols) + " |\n|" + "---|" * (len(cols) + 2) + "\n")
            out += [f"| {label} | {n} | " + " | ".join(cell(mine, action, p) for _, p in cols) + " |\n" for label, n, mine in rows]
    if failed:
        out.append("\n## Failed runs\n\n" + "".join(f"- {r['key']}: {r['reason']}\n" for r in failed))
    return "".join(out)


def report(records, folder):
    os.makedirs(folder, exist_ok=True)
    with open(os.path.join(folder, "links.md"), "w", encoding="utf-8") as f:
        f.write(markdown(records))
    with open(os.path.join(folder, "links.json"), "w", encoding="utf-8") as f:
        json.dump(records, f, indent=1)
