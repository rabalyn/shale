#!/usr/bin/env python3
"""Charts of the memory data (#1448, DEV-205): `charts.py DATA --out DIR` writes SVG charts and one Markdown table per chart.

    memory-settled.svg / .md        settled memory (PSS) per point: one bar, one segment per process kind, the spread of the runs as a whisker
    memory-peak.svg / .md           the same for the peak, as a chart of its own (its own scale from 0, never two scales on one axis)
    memory-address-space.svg / .md  the peak address space (VmPeak) per helper: the number the limit of EXT-368 counts
    memory-cpu.svg / .md            the most processor time a helper used in any 15 and any 30 minutes
    memory-small-computer.md        G: what the memory cap did (a process the cap ended is a result); memory-idle.md: E2, the helpers connected with nothing new;
    memory-checks.md                H: the checks of the measurement itself (cores, graphics card, no sampler)

Made from the data file only and deterministic: the same data gives the same bytes. A point that has no good run (failed,
skipped, did not settle, longer than the stop time) is a line of text with the reason, never a bar of zero length. Colour
follows the ROLE of a process in a fixed order (the same 8 colours, validated with the dataviz skill's validate_palette.js for
#ffffff and #0d1117), whatever is present; the legend names what is present; text is never in a series colour. The light colours
come first and the dark ones in a `prefers-color-scheme: dark` media query, as in the other charts of docs/perf: a drawing
that does not know `@media` shows the light ones.
"""
import argparse
import html
import os
import re
import statistics
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import memdata  # noqa: E402

ROLE_ORDER = ["Shale", "Chat", "Source", "Importer", "Sink", "Engine", "program", "Other helper"]
LIGHT = ["#257de0", "#f47230", "#00b894", "#f2a600", "#ee7fac", "#008a17", "#6a4ce2", "#ec4647"]
DARK = ["#338ced", "#e76624", "#00a888", "#d28e05", "#e24d8b", "#0aac23", "#9887ef", "#eb6263"]
PART_TITLES = {"A": "A  Size of the vault", "B": "B  One feature switched on", "C": "C  Size of the accounts", "D": "D  Heavy work", "E": "E  Processor time", "F": "F  Everything on", "G": "G  A small computer", "H": "H  Checks of the measurement"}
W, LEFT, BAR_X, BAR_W, ROW = 900, 250, 262, 480, 30
CSS_BASE = ".bg{fill:#ffffff}.tx{fill:#24292f;font:13px sans-serif}.tt{fill:#24292f;font:bold 16px sans-serif}.pt{fill:#24292f;font:bold 13px sans-serif}.sm{fill:#57606a;font:12px sans-serif}.gr{stroke:#d0d7de;stroke-width:1;fill:none}.wk{stroke:#24292f;stroke-width:1.5;fill:none}"


def css():
    light = "".join(f".r{i}{{fill:{c}}}" for i, c in enumerate(LIGHT))
    dark = "".join(f".r{i}{{fill:{c}}}" for i, c in enumerate(DARK))
    return f"{CSS_BASE}{light}.op{{fill:none;stroke:#57606a;stroke-width:1.5;stroke-dasharray:4 3}}.lt{{fill-opacity:.55}}\n@media (prefers-color-scheme: dark){{.bg{{fill:#0d1117}}.tx,.tt,.pt{{fill:#e6edf3}}.sm{{fill:#9da7b3}}.gr{{stroke:#30363d}}.wk{{stroke:#e6edf3}}.op{{stroke:#9da7b3}}{dark}}}"


def esc(s):
    return html.escape(str(s), quote=True)


def mb(kb):
    return f"{kb / 1024:,.0f} MB"


def nice_max(v):
    """A round axis end at or above v (1, 2, 2.5, 5 times a power of ten), v > 0."""
    step = 1.0
    while step * 10 <= v:
        step *= 10
    while step > v * 10:
        step /= 10
    for m in (1, 2, 2.5, 5, 10):
        if m * step >= v:
            return m * step
    return 10 * step


SIZE_RANK = {"tiny": 0, "small": 1, "medium": 2, "large": 3, "very-large": 4}
LABEL_MAX = 36  # characters that fit between the left edge and the bars at 13 px (part C: `C2-very-large  Matrix very large` is 33)


def pid_key(point):
    """Sort key of a point id: part letter, then the number (D2 before D10), then the size of an account point (small before very large), then the rest."""
    m = re.match(r"([A-Za-z]*)(\d*)(.*)", point)
    rest = m.group(3).lstrip("-")
    return (m.group(1), int(m.group(2) or 0), SIZE_RANK.get(rest, 99), m.group(3))


def fit(label):
    """A label that fits the space left of the bars."""
    return label if len(label) <= LABEL_MAX else label[: LABEL_MAX - 1] + "\u2026"


def used(r, metric, params):
    """Whether a record counts for a metric of the chart. An account point (first sync and restart) shows the peak of its first syncs and the settled memory of
    its restarts, as the plan says; every other record counts for both."""
    if params.get("driver") != "acct-sync" and params.get("mode") != "first-restart":  # F is a joint first sync and its restarts
        return True
    first = r["run"] <= params.get("first_runs", 0)
    return first if metric == "peak" else not first


# ---------------------------------------------------------------- what the records say about a point


def short_of(params):
    """The short name of an account point in a chart: the kind and size, or for a joint point what it is (all accounts, the helpers idle, a capped run)."""
    if params.get("kinds"):
        what = {"idle": "Helpers idle", "first-restart": "All accounts"}.get(params.get("mode"), f"{params.get('work', '')} {params.get('cap_mb', 0) // 1024} GB cap".strip())
        return f'{what} {params["size"]}'
    return f'{params["kind"].capitalize()} {params["size"]}' if params.get("kind") else None


def summarize(records, metric, incomplete=None):
    """Per point: {title, part, runs, good: [records with the metric], status, segments, lo, hi, total}; `metric` is settled or peak."""
    by = {}
    for r in records:
        if not r.get("kernel_only"):  # H5 has no sampled value: it is in the table of the checks
            by.setdefault(r["point"], []).append(r)
    out = {}
    for pid in sorted(by, key=pid_key):
        rs = sorted(by[pid], key=lambda r: r["run"])
        rs = [r for r in rs if used(r, metric, r["params"])]
        if not rs:
            continue
        good = [r for r in rs if r["outcome"] == "ok" and r.get(metric)]
        entry = {"id": pid, "part": rs[0]["part"], "title": rs[0]["title"], "runs": len(rs), "good": len(good), "roles": {}, "short": short_of(rs[0]["params"])}
        if good:
            kinds = sorted({k for r in good for k in r[metric]["kinds_kb"]})
            segs = {k: int(statistics.median(r[metric]["kinds_kb"].get(k, 0) for r in good)) for k in kinds}
            for r in good:
                entry["roles"].update(r["roles"])
            entry.update({"segments": segs, "total": sum(segs.values()), "lo": min(r[metric]["total_kb"] for r in good), "hi": max(r[metric]["total_kb"] for r in good)})
        bad = [r for r in rs if r not in good]
        over = [r["limit"]["mb"] * 1024 for r in bad if r["outcome"] == "more-than" and (r.get("limit") or {}).get("mb")]
        if over:  # a lower bound, never a value: it is not averaged with the measured runs (DEV-230)
            entry["more_than"] = max(over)
        entry["note"] = "; ".join(sorted({(r["reason"] if r["reason"].lower().startswith(r["outcome"].split("-")[0]) else f"{r['outcome']}: {r['reason']}").strip(": ") for r in bad}))
        if not good and not entry["note"]:
            entry["note"] = "no usable run"
        out[pid] = entry
    for pid, why in sorted((incomplete or {}).items(), key=lambda kv: pid_key(kv[0])):
        if pid not in out:  # an attempt that was interrupted is named, never shown as a number
            out[pid] = {"id": pid, "part": re.match(r"[A-Za-z]*", pid).group(0), "title": pid, "runs": 0, "good": 0, "roles": {}, "short": None, "note": why}
    return dict(sorted(out.items(), key=lambda kv: pid_key(kv[0])))


def ordered_segments(entry):
    """Segments in the fixed role order, then by name: [(role, kind, kb)]."""
    rows = [(entry["roles"].get(k, "program"), k, v) for k, v in entry["segments"].items()]
    return sorted(rows, key=lambda x: (ROLE_ORDER.index(x[0]) if x[0] in ROLE_ORDER else 99, x[1]))


# ---------------------------------------------------------------- drawing


def axis(lines, top, bottom, vmax, scale, label):
    """Grid lines and tick texts at the nice steps from 0, in the unit of `label`."""
    n = 5
    for i in range(n + 1):
        x = BAR_X + BAR_W * i / n
        lines.append(f'<line class="gr" x1="{x:.1f}" y1="{top}" x2="{x:.1f}" y2="{bottom}"/>')
        lines.append(f'<text class="sm" x="{x:.1f}" y="{bottom + 16}" text-anchor="middle">{esc(scale(vmax * i / n))}</text>')
    lines.append(f'<text class="sm" x="{BAR_X}" y="{bottom + 34}" text-anchor="start">{esc(label)}</text>')


def legend(lines, roles, y):
    x = 20
    for role in ROLE_ORDER:
        if role in roles:
            lines.append(f'<rect class="r{ROLE_ORDER.index(role)}" x="{x}" y="{y - 10}" width="12" height="12"/>')
            lines.append(f'<text class="tx" x="{x + 18}" y="{y}" text-anchor="start">{esc(role)}</text>')
            x += 28 + 8 * len(role)


def svg_chart(title, desc, subtitle, rows, vmax, scale, axis_label):
    """A horizontal bar chart. rows: {header} | {label, segments [(role, name, value)], whisker (lo, hi)|None, text, note, light}."""
    roles = {s[0] for r in rows for s in r.get("segments", [])}
    top = 104
    height = top + sum(26 if "header" in r else ROW for r in rows) + 52
    out = [f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {height}" width="{W}" height="{height}" role="img" aria-labelledby="t d">', f'<title id="t">{esc(title)}</title>', f'<desc id="d">{esc(desc)}</desc>', f"<style>\n{css()}\n</style>", f'<rect class="bg" width="{W}" height="{height}" rx="6"/>']
    out.append(f'<text class="tt" x="20" y="28" text-anchor="start">{esc(title)}</text>')
    for i, part in enumerate(subtitle.split("\n")):
        out.append(f'<text class="sm" x="20" y="{44 + 15 * i}" text-anchor="start">{esc(part)}</text>')
    legend(out, roles, 80)
    body_end = height - 52
    axis(out, top - 8, body_end, vmax, scale, axis_label)
    y = top
    for r in rows:
        if "header" in r:
            out.append(f'<text class="pt" x="20" y="{y + 14}" text-anchor="start">{esc(r["header"])}</text>')
            y += 26
            continue
        out.append(f'<text class="tx" x="20" y="{y + 15}" text-anchor="start">{esc(fit(r["label"]))}</text>')
        end = BAR_X
        if r.get("open"):  # open to the right: at least this much
            w = BAR_W * r["open"] / vmax
            out.append(f'<path class="op" d="M{BAR_X + w:.1f} {y + 4}H{BAR_X}V{y + 18}H{BAR_X + w:.1f}"><title>{esc(r["text"])}</title></path>')
            out.append(f'<text class="tx" x="{BAR_X + w + 8:.1f}" y="{y + 16}" text-anchor="start">{esc(r["text"])}</text>')
        elif r.get("note"):
            out.append(f'<text class="sm" x="{BAR_X}" y="{y + 15}" text-anchor="start">{esc(r["note"])}</text>')
        else:
            x = BAR_X
            for role, name, v in r["segments"]:
                w = BAR_W * v / vmax
                out.append(f'<rect class="r{ROLE_ORDER.index(role) if role in ROLE_ORDER else 6}{" lt" if r.get("light") else ""}" x="{x:.1f}" y="{y + 4}" width="{max(w - 2, 1):.1f}" height="14"><title>{esc(name)}: {esc(scale(v))}</title></rect>')
                x += w
            end = x
            if r.get("whisker"):
                lo, hi = (BAR_X + BAR_W * v / vmax for v in r["whisker"])
                out.append(f'<path class="wk" d="M{lo:.1f} {y + 24}H{hi:.1f}M{lo:.1f} {y + 21}V{y + 27}M{hi:.1f} {y + 21}V{y + 27}"/>')
                end = max(end, hi)
            out.append(f'<text class="tx" x="{end + 8:.1f}" y="{y + 16}" text-anchor="start">{esc(r["text"])}</text>')
        y += ROW
    out.append("</svg>")
    return "\n".join(out) + "\n"


# ---------------------------------------------------------------- the four charts


def parts_rows(summary, fmt_total):
    rows, part = [], None
    for e in summary.values():
        if e["part"] != part:
            part = e["part"]
            rows.append({"header": PART_TITLES.get(part, f"Part {part}")})
        label = fit(f'{e["id"]}  {e["short"] or e["title"]}')
        if not e["good"] and e.get("more_than"):
            rows.append({"label": label, "open": e["more_than"], "text": f'needs more than {fmt_total(e["more_than"])} ({e["runs"]} run{"s" if e["runs"] != 1 else ""})'})
            continue
        if not e["good"]:
            rows.append({"label": label, "note": f'not measured ({e["runs"]} run{"s" if e["runs"] != 1 else ""}): {e["note"]}'})
            continue
        rows.append({"label": label, "segments": ordered_segments(e), "whisker": (e["lo"], e["hi"]), "text": f'{fmt_total(e["total"])}  ({fmt_total(e["lo"])} to {fmt_total(e["hi"])}, {e["good"]} of {e["runs"]} runs)'})
    return rows


def table_for(summary):
    lines = ["| Point | Title | Runs (ok/all) | Total | Lowest run | Highest run | Parts (median) | Note |", "|---|---|---|---|---|---|---|---|"]
    for e in summary.values():
        if e["good"]:
            parts = ", ".join(f"{k} {mb(v)}" for _, k, v in ordered_segments(e))
            lines.append(f'| {e["id"]} | {e["title"]} | {e["good"]}/{e["runs"]} | {mb(e["total"])} | {mb(e["lo"])} | {mb(e["hi"])} | {parts} | {e["note"]} |')
        elif e.get("more_than"):
            lines.append(f'| {e["id"]} | {e["title"]} | 0/{e["runs"]} | more than {mb(e["more_than"])} | | | | {e["note"]} |')
        else:
            lines.append(f'| {e["id"]} | {e["title"]} | 0/{e["runs"]} | not measured | | | | {e["note"]} |')
    return "\n".join(lines) + "\n"


def chart_memory(records, metric, name, title, what, incomplete=None):
    summary = summarize(records, metric, incomplete)
    top = max([e["hi"] for e in summary.values() if e["good"]] + [e["more_than"] for e in summary.values() if e.get("more_than")] or [1])
    vmax = nice_max(top / 1024 * 1.45) * 1024  # in MB, round; room for the text at the end of the longest bar
    rows = parts_rows(summary, mb)
    desc = "; ".join(f'{e["id"]}: {mb(e["total"])}' if e["good"] else f'{e["id"]}: more than {mb(e["more_than"])}' if e.get("more_than") else f'{e["id"]}: not measured' for e in summary.values()) or "no data"
    svg = svg_chart(title, f"{what} {desc}.", f"{what}\nOne bar per point, one segment per process; the line under a bar is the lowest to the highest run.", rows, vmax, lambda v: f"{v / 1024:,.0f}", "memory in MB (PSS: shared memory counted once)")
    return {f"{name}.svg": svg, f"{name}.md": f"# {title}\n\n{what}\n\n" + table_for(summary)}


def helper_stats(records):
    """Per helper kind: the largest VmPeak and VmHWM and the most processor time in 15 and 30 minutes over all runs, with the points."""
    out = {}
    for r in records:
        for kind, k in r["kernel_peaks"].items():
            if kind.startswith("helper:"):
                e = out.setdefault(kind, {"role": r["roles"].get(kind, "Other helper"), "vmpeak": 0, "vmhwm": 0, "points": set(), "cpu": {}})
                e["vmpeak"], e["vmhwm"] = max(e["vmpeak"], k["vmpeak_kb"]), max(e["vmhwm"], k["vmhwm_kb"])
                e["points"].add(r["point"])
        for kind, c in r["cpu"].items():
            if kind in out:
                for key, v in c.items():
                    if key.startswith("max_") and key.endswith("min_s"):
                        w = key[4:-5]
                        cur = out[kind]["cpu"].setdefault(w, [0.0, True])
                        if v >= cur[0]:
                            cur[0], cur[1] = v, bool(c.get(f"window_{w}min_filled", False))
    return dict(sorted(out.items()))


def chart_address_space(records):
    st = helper_stats(records)
    rows = [{"label": k.removeprefix("helper:"), "segments": [(e["role"], k, e["vmpeak"])], "text": f'{mb(e["vmpeak"])}  (resident peak {mb(e["vmhwm"])})'} for k, e in st.items()]
    if not rows:
        rows = [{"label": "no helper", "note": "no run has a helper process"}]
    vmax = nice_max(max([e["vmpeak"] for e in st.values()] or [1024]) / 1024 * 1.6) * 1024
    title = "Peak address space of the helpers"
    what = "VmPeak, the largest of any run: the number the address-space limit of a helper (EXT-368) counts."
    svg = svg_chart(title, what, what, rows, vmax, lambda v: f"{v / 1024:,.0f}", "address space in MB (VmPeak)")
    tab = ["| Helper | Role | Peak address space (VmPeak) | Peak resident (VmHWM) | Points |", "|---|---|---|---|---|"]
    tab += [f'| {k.removeprefix("helper:")} | {e["role"]} | {mb(e["vmpeak"])} | {mb(e["vmhwm"])} | {", ".join(sorted(e["points"], key=pid_key))} |' for k, e in st.items()]
    return {"memory-address-space.svg": svg, "memory-address-space.md": f"# {title}\n\n{what}\n\n" + "\n".join(tab) + "\n"}


def chart_cpu(records):
    st = helper_stats(records)
    rows, tab = [], ["| Helper | Window | Most processor time | Run filled the window |", "|---|---|---|---|"]
    for k, e in st.items():
        for w in sorted(e["cpu"], key=int):
            v, filled = e["cpu"][w]
            star = "" if filled else " (run shorter: total)"
            rows.append({"label": f'{k.removeprefix("helper:")}  {w} min', "segments": [(e["role"], k, v)], "light": w != min(e["cpu"], key=int), "text": f"{v:,.1f} s{star}"})
            tab.append(f'| {k.removeprefix("helper:")} | {w} min | {v:,.1f} s | {"yes" if filled else "no"} |')
    if not rows:
        rows = [{"label": "no helper", "note": "no run has a helper process"}]
    vmax = nice_max(max([r["segments"][0][2] for r in rows if "segments" in r] or [1]) * 1.6)
    title = "Processor time of the helpers"
    what = "The most processor time (user + system, seconds) a helper used in any 15 and any 30 minutes of a run; the solid bar is the shorter window."
    svg = svg_chart(title, what, what, rows, vmax, lambda v: f"{v:,.0f}", "processor time in seconds")
    return {"memory-cpu.svg": svg, "memory-cpu.md": f"# {title}\n\n{what}\n\n" + "\n".join(tab) + "\n"}


def table_cap(records):
    """G (DEV-217): what the memory cap did, one row per run: the cap, what ended and when, whether Shale lived on, what the cgroup said, the last values. A run that was ended by the cap is a result."""
    rows = [r for r in records if r["point"].startswith("G")]
    lines = ["| Point | Run | Cap | Outcome | Ended by the cap | Shale lived on | memory.events | memory.peak | Last total (PSS) | Said |", "|---|---|---|---|---|---|---|---|---|---|"]
    for r in sorted(rows, key=lambda r: (pid_key(r["point"]), r["run"])):
        c = r.get("cap") or {}
        ended = ", ".join(f'{e["kind"]} at {e["at_s"]} s' for e in c.get("ended", [])) or ("none" if c else "")
        events = ", ".join(f"{k} {v}" for k, v in c.get("memory_events", {}).items() if v) or ("all 0" if c.get("memory_events") else "not readable")
        peak = mb(c["memory_peak_kb"]) if c.get("memory_peak_kb") else ""
        last = mb(c["last_total_kb"]) if c.get("last_total_kb") else (mb(r["peak"]["total_kb"]) + " (peak)" if r.get("peak") else "")
        lived = {True: "yes", False: "no"}.get(c.get("shale_lived"), "")
        lines.append(f'| {r["point"]} | {r["run"]} | {c.get("limit_mb", "")} MB | {r["outcome"]} | {ended} | {lived} | {events} | {peak} | {last} | {r["reason"]} |')
    return lines


def table_idle(records):
    """E2: the processor time of each helper in the busiest 15 and 30 minutes of the stretch in which the accounts were connected with nothing new, the highest of the runs (EXT-368, #1317)."""
    out = {}
    for r in records:
        if r["point"] != "E2":
            continue
        for kind, c in ((r.get("phases") or {}).get("idle", {}).get("cpu") or {}).items():
            if kind.startswith("helper:"):
                e = out.setdefault(kind, {"runs": 0})
                e["runs"] += 1
                for w in ("15", "30"):
                    if f"max_{w}min_s" in c:
                        e[w] = max(e.get(w, 0.0), c[f"max_{w}min_s"])
                        e[w + "f"] = c.get(f"window_{w}min_filled", False)
    lines = ["| Helper | Runs | Busiest 15 minutes | Busiest 30 minutes | Window filled |", "|---|---|---|---|---|"]
    for kind, e in sorted(out.items()):
        lines.append(f'| {kind.removeprefix("helper:")} | {e["runs"]} | {e.get("15", 0):,.1f} s | {e.get("30", 0):,.1f} s | {"yes" if e.get("15f") and e.get("30f") else "no (the stretch was shorter)"} |')
    return lines if out else lines + ["| none | 0 | | | |"]


def table_checks(records):
    """H (DEV-218, DEV-219): the checks of the measurement itself, with the note of each (cores, renderer, no sampler)."""
    lines = ["| Point | Run | Outcome | Settled | Peak | Kernel peak of Shale (VmHWM) | Renderer | Note |", "|---|---|---|---|---|---|---|---|"]
    for r in sorted((r for r in records if r["part"] == "H"), key=lambda r: (pid_key(r["point"]), r["run"])):
        sh = r["kernel_peaks"].get("shale", {}).get("vmhwm_kb")
        lines.append(f'| {r["point"]} | {r["run"]} | {r["outcome"]} | {mb(r["settled"]["total_kb"]) if r.get("settled") else ""} | {mb(r["peak"]["total_kb"]) if r.get("peak") else ""} | {mb(sh) if sh else ""} | {r["machine"].get("renderer", "")} | {r["reason"] or "; ".join(r.get("notes", []))[:160]} |')
    return lines


def chart_tables(records):
    """The three tables of facts that have no bar: G, E2 and H."""
    return {"memory-small-computer.md": "# A small computer: the memory cap\n\nG1 to G8 run with the memory of the container capped (4 and 8 GB) and no swap. A process that the cap ended is a result.\n\n" + "\n".join(table_cap(records)) + "\n",
            "memory-idle.md": "# Connected with nothing new\n\nE2: the most processor time of each helper in any 15 and any 30 minutes of the stretch after the joint first sync.\n\n" + "\n".join(table_idle(records)) + "\n",
            "memory-checks.md": "# Checks of the measurement\n\nH1 to H5: 4 cores instead of all, the real graphics card instead of software drawing, no sampler.\n\n" + "\n".join(table_checks(records)) + "\n"}


def make_all(records, incomplete=None):
    """{file name: text} of every chart and table for these records (the newest complete attempt of each point: `memdata.usable`; `incomplete` names the points whose attempt was interrupted)."""
    out = {}
    out.update(chart_memory(records, "settled", "memory-settled", "Memory when Shale is settled", "The memory of Shale and its helpers once it is quiet (median of 60 s).", incomplete))
    out.update(chart_memory(records, "peak", "memory-peak", "Peak memory", "The highest sum of PSS over all processes at one moment of the run.", incomplete))
    out.update(chart_address_space(records))
    out.update(chart_cpu(records))
    out.update(chart_tables(records))
    return out


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("data")
    ap.add_argument("--out", required=True)
    a = ap.parse_args()
    records, incomplete = memdata.usable(memdata.load(a.data))
    os.makedirs(a.out, exist_ok=True)
    for name, text in make_all(records, incomplete).items():
        with open(os.path.join(a.out, name), "w", encoding="utf-8", newline="\n") as f:
            f.write(text)
    return 0


if __name__ == "__main__":
    sys.exit(main())
