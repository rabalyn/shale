#!/usr/bin/env python3
"""Runs one scenario of measure.py for several binaries, interleaved (A B C A B C ...), and prints a table per binary:
main-thread CPU and instructions per key, all-thread CPU per key, frames per key, key to frame, the load average (#1104, DEV-127).

    compare.py --vault V --out-dir D --scenario type-short --repeats 3 --cores 8-11 NAME=BINARY... [-- measure.py options]
"""
import argparse
import glob
import json
import os
import statistics
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--vault", required=True)
    ap.add_argument("--out-dir", required=True)
    ap.add_argument("--scenario", default="type-short")
    ap.add_argument("--repeats", type=int, default=3)
    ap.add_argument("--cores", default="8-11")
    ap.add_argument("--keys", default="80")
    ap.add_argument("--tail", default="8")
    ap.add_argument("--layout", default="default")
    ap.add_argument("--display", default="xvfb")
    ap.add_argument("bins", nargs="+", help="NAME=BINARY")
    a = ap.parse_args()
    os.makedirs(a.out_dir, exist_ok=True)
    for i in range(a.repeats):
        for nb in a.bins:
            name, binary = nb.split("=", 1)
            cmd = [sys.executable, os.path.join(HERE, "measure.py"), "run", "--binary", binary, "--vault", a.vault, "--out-dir", a.out_dir, "--label", f"{name}-r{i + 1}", "--scenario", a.scenario,
                   "--keys", a.keys, "--cores", a.cores, "--display", a.display, "--opt", f"tail={a.tail}", "--opt", f"layout={a.layout}"]
            subprocess.run(cmd, check=False, stdout=subprocess.DEVNULL, env={**os.environ, "XRIG": os.environ.get("XRIG", "")})
    print(table(a.out_dir, [nb.split("=")[0] for nb in a.bins], a.scenario))


def table(out_dir, names, scenario):
    sizes = set()
    rows = []
    for n in names:
        for f in sorted(glob.glob(os.path.join(out_dir, f"{n}-r*-{scenario}-*.json"))):
            d = json.load(open(f))
            w = d.get("window") or {}
            sizes.add((w.get("start"), w.get("end")))
            p = next((p for p in d["phases"] if p["name"].startswith("type-")), None)
            if not p:
                rows.append((n, d.get("error"), None))
                continue
            k = p["key_latency"]["keys"]
            t = p["total"]
            pm, pa = p.get("perf_main", {}), p.get("perf", {})
            rows.append((n, {
                "keys": k, "main_ms_per_key": round(t.get("main_run_ms", 0) / k, 1), "all_ms_per_key": round(t["run_ms"] / k, 1),
                "main_Minstr_per_key": round(pm.get("instructions", 0) / k / 1e6, 1) if pm else None, "all_Minstr_per_key": round(pa.get("instructions", 0) / k / 1e6, 1) if pa else None,
                "frames_per_key": p.get("frames_per_key"), "first_ms_median": p["key_latency"]["first_ms"]["median"] if p["key_latency"]["first_ms"] else None,
                "p95": p["key_latency"]["first_ms"]["p95"] if p["key_latency"]["first_ms"] else None, "load": d.get("loadavg_start"), "text_ok": d.get("text_arrived", {}).get("on_disk")}, f))
    if len(sizes) > 1:
        raise SystemExit(f"compare.py: the runs have windows of different sizes, they cannot be compared: {sorted(sizes, key=str)}")
    out = []
    for n in names:
        rs = [r for r in rows if r[0] == n and isinstance(r[1], dict)]
        for r in rs:
            out.append(f"{n:14} {json.dumps(r[1])}")
        if rs:
            for key in ("main_ms_per_key", "all_ms_per_key", "main_Minstr_per_key", "frames_per_key", "first_ms_median"):
                vals = [r[1][key] for r in rs if r[1][key] is not None]
                if vals:
                    out.append(f"{n:14} median {key} = {statistics.median(vals)} (n={len(vals)})")
    return "\n".join(out)


if __name__ == "__main__":
    main()
