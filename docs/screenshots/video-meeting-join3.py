#!/usr/bin/env python3
"""Joins part 3 of the meeting video (#1351) and then the whole video.

  video-meeting-join3.py REVIEW_DIR MATRIX.webm PART3.webm [PART1.webm PART2.webm COMPLETE.webm]

Part 3 is meeting-3-sharing (up to the countdown of the undo window), meeting-3-sent (from there) and the Matrix take of
video-meeting-matrix.py from its second 1.0. The frames of the first take that show the raw property card after the note opens
(#1684) are cut out; their times were read from the frames, so look at them again after a new take. PART1 is the take of
meeting-1-preparation from 0.5 s.
"""
import glob
import json
import os
import subprocess
import sys

CARD = (1.8, 3.25)  # seconds of meeting-3-sharing that are left out


def join(inputs, graph, out):
    command = ["ffmpeg", "-loglevel", "error", "-y"]
    for path in inputs:
        command += ["-i", path]
    subprocess.run(command + ["-filter_complex", graph, "-map", "[v]", "-c:v", "libvpx-vp9", "-crf", "24", "-b:v", "0", "-row-mt", "1", out], check=True)


def same(index, label, trim=""):
    return f"[{index}:v]{trim}setpts=PTS-STARTPTS,setsar=1,fps=30,format=yuv420p[{label}];"


review, matrix, part3, *rest = sys.argv[1:]
a, b = (max(glob.glob(os.path.join(review, n + "-2*")), key=os.path.getmtime) for n in ("meeting-3-sharing", "meeting-3-sent"))
with open(os.path.join(a, "events.jsonl"), encoding="utf-8") as f:
    events = [json.loads(line) for line in f]
send = next(e["ms"] / 1000 for e in events if e.get("kind") == "step" and e["step"] == "key:ctrl+Return") + 2.0
first, second = os.path.join(a, "video.webm"), os.path.join(b, "video.webm")
graph = (same(0, "x", f"trim=0.5:{CARD[0]},") + same(0, "y", f"trim={CARD[1]}:{send},") + same(1, "z", f"trim={send},")
         + same(2, "m", "trim=1.0,") + "[x][y][z][m]concat=n=4:v=1[v]")
join([first, second, matrix], graph, part3)
if rest:
    one, two, complete = rest
    join([one, two, part3], same(0, "a") + same(1, "b") + same(2, "c") + "[a][b][c]concat=n=3:v=1[v]", complete)
