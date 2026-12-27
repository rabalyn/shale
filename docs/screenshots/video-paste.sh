#!/bin/sh
# A shale for scripts/guide-video.sh (SHALE=) that records a paste of a copied file (#1351). The recorder's key steps do not paste
# files, so an owner of the X clipboard runs on the take's private display and a real Ctrl+V (XTEST) is sent when the script reaches
# the step "say:$PASTE_AT". Only for a recipe without test stacks. Needs python3 with PyQt6 and xdotool.
#   PASTE_SHALE  the shale program
#   PASTE_CLIP   the file to paste; a made-up one is generated there when missing (ffmpeg, never committed)
#   PASTE_AT     the caption at which Ctrl+V is sent
# The owner of the clipboard is inline: guide-video.sh runs a copy of the program from its own folder.
owner='
import sys
from PyQt6.QtCore import QMimeData, QTimer, QUrl
from PyQt6.QtWidgets import QApplication
app = QApplication(sys.argv[:1])
data = QMimeData()
data.setUrls([QUrl.fromLocalFile(path) for path in sys.argv[1:]])
app.clipboard().setMimeData(data)
QTimer.singleShot(150000, app.quit)
app.exec()
'
log=${TMPDIR:-/tmp}/video-paste.log
if [ ! -f "$PASTE_CLIP" ]; then
  font=$(fc-match -f '%{file}' 'DejaVu Sans Mono:bold')
  text="fontfile=$font:fontcolor=0x7dffa0:x=(w-tw)/2"
  ffmpeg -hide_banner -loglevel error -y -f lavfi -i "color=c=0x1c1f24:s=640x360:r=30:d=6" -vf "drawbox=x=60:y=70:w=520:h=220:color=0x0b2a1b:t=fill,drawbox=x=60:y=70:w=520:h=220:color=0x555a60:t=6,drawtext=$text:text='ROOM PANEL':fontsize=44:y=130:enable='lt(mod(t,0.9),0.55)+between(mod(t,2.3),1.0,1.1)',drawtext=$text:text='A1|22/224':fontsize=36:y=210:enable='lt(mod(t,0.9),0.55)'" -c:v libx264 -pix_fmt yuv420p -an "$PASTE_CLIP" || exit 1
fi
events=
previous=
for argument in "$@"; do
  [ "$previous" = --events ] && events=$argument
  previous=$argument
done
if [ -n "$events" ] && [ -n "$PASTE_AT" ]; then
  QT_QPA_PLATFORM=xcb python3 -c "$owner" "$PASTE_CLIP" >"$log" 2>&1 &
  (
    i=0
    while [ $i -lt 3000 ] && ! grep -qF "say:$PASTE_AT" "$events" 2>/dev/null; do sleep 0.02; i=$((i + 1)); done
    window=$(xdotool search --name . | tail -n 1)
    xdotool mousemove 700 500
    xdotool windowfocus "$window"
    sleep 0.1
    xdotool key --clearmodifiers ctrl+v
  ) >>"$log" 2>&1 &
fi
exec "$PASTE_SHALE" "$@"
