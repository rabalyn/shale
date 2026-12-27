#!/usr/bin/env python3
"""Joins the two takes of part 2 of the meeting video (#1351): meeting-2-meeting from 0.5 s, then meeting-2-clip from its first
caption on. The newest take of each in the review folder is used.

  video-meeting-join2.py REVIEW_DIR OUT.webm
"""
import glob
import json
import os
import subprocess
import sys

review, out = sys.argv[1:]
a, b = (max(glob.glob(os.path.join(review, n + "-2*")), key=os.path.getmtime) for n in ("meeting-2-meeting", "meeting-2-clip"))
with open(os.path.join(b, "events.jsonl"), encoding="utf-8") as f:
    at = next(json.loads(line)["ms"] / 1000 for line in f if "say:A short clip" in line)
graph = f"[0:v]trim=0.5,setpts=PTS-STARTPTS[x];[1:v]trim={at},setpts=PTS-STARTPTS[y];[x][y]concat=n=2:v=1[v]"
subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-i", os.path.join(a, "video.webm"), "-i", os.path.join(b, "video.webm"), "-filter_complex", graph,
                "-map", "[v]", "-c:v", "libvpx-vp9", "-crf", "24", "-b:v", "0", "-row-mt", "1", out], check=True)
