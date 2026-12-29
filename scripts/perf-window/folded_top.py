#!/usr/bin/env python3
"""Ranks the frames of a folded-stacks file (perf script | inferno-collapse-perf) by inclusive samples (#1104, DEV-127).
    folded_top.py FILE.folded [--thread NAME] [--top 40] [--match TEXT] [--hz 299] [--keys N]
The first frame of a stack is the thread name (comm). Inclusive: a frame counts once per stack it is in."""
import argparse
import collections


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("file")
    ap.add_argument("--thread")
    ap.add_argument("--top", type=int, default=40)
    ap.add_argument("--match")
    ap.add_argument("--hz", type=float, default=299)
    ap.add_argument("--keys", type=int, default=0)
    a = ap.parse_args()
    incl, total, threads = collections.Counter(), 0, collections.Counter()
    for line in open(a.file):
        stack, _, n = line.rstrip().rpartition(" ")
        n = int(n)
        fr = stack.split(";")
        threads[fr[0]] += n
        if a.thread and not fr[0].startswith(a.thread):
            continue
        total += n
        for f in set(fr[1:]):
            incl[f] += n
    print(f"total samples {total} (= {total / 1e6:.0f} ms: perf script gives the sample period in ns); threads: {dict(threads.most_common(6))}")
    top = a.top
    for f, n in incl.most_common():
        if a.match and a.match not in f:
            continue
        per = f" {n / 1e6 / a.keys:7.2f} ms/key" if a.keys else ""
        print(f"{n:6} {100 * n / max(total, 1):5.1f}%{per}  {f[:150]}")
        top -= 1
        if top <= 0:
            break


if __name__ == "__main__":
    main()
