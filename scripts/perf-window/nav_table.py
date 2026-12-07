#!/usr/bin/env python3
"""A table of the navigation runs of a folder (nav-notes, nav-scroll, nav-views; #1104, DEV-127): per action main-thread and
all-thread CPU and frames.   nav_table.py FOLDER"""
import glob
import json
import os
import sys

ACTIONS = {"nav-20-notes": 20, "nav-scroll-2000-lines": 120, "nav-pagedown-x20": 20}


def main():
    for f in sorted(glob.glob(os.path.join(sys.argv[1], "*.json")), key=os.path.getmtime):
        d = json.load(open(f))
        if d.get("error"):
            print(f"{d['label']}: error {d['error'][:80]}")
        for p in d["phases"]:
            n = ACTIONS.get(p["name"], 1)
            t = p["total"]
            print(f"{d['label']:22} {p['name']:24} actions {n:3} main {t.get('main_run_ms', 0) / n:7.1f} ms/action  all {t['run_ms'] / n:7.1f} ms/action  frames {p.get('frames', 0) / n:5.1f}/action  wall {p['wall_s']} s  load {d['loadavg_start'][0]}")


if __name__ == "__main__":
    main()
