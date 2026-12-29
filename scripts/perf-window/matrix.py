#!/usr/bin/env python3
"""Runs a list of measure.py runs one after the other on one set of cores (a "lane"; start several lanes on other cores to
run in parallel) and prints one line per run (#1104, DEV-127).

    matrix.py --binary B --vault V --out-dir D --cores 8-11 SCENARIO:LAYOUT:REPEATS[:TAIL_SECONDS] ...

Labels are `<scenario>-<layout>-r<n>`; `table` below reads the results of a folder.
"""
import argparse
import glob
import json
import os
import statistics
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))


def run_lane(a):
    os.makedirs(a.out_dir, exist_ok=True)
    for spec in a.specs:
        sc, layout, n, *tail = spec.split(":")
        for i in range(int(n)):
            cmd = [sys.executable, os.path.join(HERE, "measure.py"), "run", "--binary", a.binary, "--vault", a.vault, "--out-dir", a.out_dir, "--label", f"{sc}-{layout}-r{i + 1}", "--scenario", sc,
                   "--keys", a.keys, "--cores", a.cores, "--opt", f"layout={layout}", "--opt", f"tail={tail[0] if tail else 8}"]
            subprocess.run(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=os.environ)


def table(out_dir):
    rows = {}
    for f in sorted(glob.glob(os.path.join(out_dir, "*.json"))):
        d = json.load(open(f))
        p = next((p for p in d["phases"] if p["name"].startswith("type-")), None)
        if not p:
            continue
        k = p["key_latency"]["keys"]
        rows.setdefault((d["scenario"], d.get("layout")), []).append({
            "main_ms_key": round(p["total"].get("main_run_ms", 0) / k, 1), "all_ms_key": round(p["total"]["run_ms"] / k, 1),
            "main_Minstr_key": round(p.get("perf_main", {}).get("instructions", 0) / k / 1e6), "frames_key": p.get("frames_per_key"),
            "first_med_ms": (p["key_latency"]["first_ms"] or {}).get("median"), "first_p95_ms": (p["key_latency"]["first_ms"] or {}).get("p95"),
            "cpu_tail_s": (p.get("cpu_tail") or {}).get("tail_s"), "tail_cpu_ms": (p.get("cpu_tail") or {}).get("tail_cpu_ms"), "load": d.get("loadavg_start", [""])[0], "text_ok": (d.get("text_arrived") or {}).get("on_disk")})
    out = []
    for (sc, lay), rs in sorted(rows.items()):
        med = lambda key: statistics.median([r[key] for r in rs if r[key] is not None]) if any(r[key] is not None for r in rs) else None
        out.append(f"{sc:12} {str(lay):9} n={len(rs)} main {med('main_ms_key')} ms/key ({[r['main_ms_key'] for r in rs]}), main {med('main_Minstr_key')} Minstr/key, all {med('all_ms_key')} ms/key, frames/key {med('frames_key')}, first frame median {med('first_med_ms')} / p95 {med('first_p95_ms')} ms, tail {med('cpu_tail_s')} s / {med('tail_cpu_ms')} ms, load {[r['load'] for r in rs]}, text_ok {[r['text_ok'] for r in rs]}")
    return "\n".join(out)


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--binary")
    ap.add_argument("--vault")
    ap.add_argument("--out-dir", required=True)
    ap.add_argument("--cores", default="8-11")
    ap.add_argument("--keys", default="80")
    ap.add_argument("--table", action="store_true")
    ap.add_argument("specs", nargs="*")
    a = ap.parse_args()
    if a.table:
        print(table(a.out_dir))
    else:
        run_lane(a)
