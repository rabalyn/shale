#!/bin/sh
# Where a clip of guide-video.sh should start (#1351): the recipes set the zoom with Ctrl+Plus, and in a recipe with `overlay = keys`
# those keys are drawn for two seconds. Prints the second from which they are gone, 0 for a take without the overlay. The recipe
# waits at least `wait:10` (2 s) after the zoom, so the cut loses nothing. Cut with: ffmpeg -ss <this> -i video.webm ...
#   usage: sh video-zoom-lead.sh <take folder>
take=${1:?usage: video-zoom-lead.sh <take folder>}
[ -f "$take/events.jsonl" ] && [ -f "$take/manifest.json" ] || { echo "video-zoom-lead.sh: $take is not a finished take" >&2; exit 1; }
command grep -q '"overlay":"keys"' "$take/manifest.json" || { echo 0; exit 0; }
awk '/"step":"say:/ { exit }
     /"what":"key","key":"Plus","mods":"ctrl"/ { split($0, a, "\"ms\":"); last = a[2] + 0 }
     END { if (last) printf "%.2f\n", (last + 2100) / 1000; else print 0 }' "$take/events.jsonl"
