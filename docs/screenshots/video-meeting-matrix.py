#!/usr/bin/env python3
"""The Matrix clip of the meeting video (#1351), from a normally started Shale window.

NOT RUN YET: every point in PRE and CLIP is an estimate until a rehearsal has shown it.

Why not guide-video.sh: a recording window does not start the Matrix client (CHAT-157). Here the real
program runs on its own Xvfb inside the fence of the UI tests (tests/ui-env: internal network, empty
profile in a tmpfs, no D-Bus, pretend keyring, pretend browser for the sign-in), keys and pointer come
from xrig (claude/speed-baseline-1668, scripts/perf-window/xrig.c) and ffmpeg grabs the display. The
captions are drawn below the picture afterwards. Nothing of Shale is changed.

  video-meeting-matrix.py --shale BIN --work DIR --pdf FILE [--rehearse]

  --work     a folder outside the repository; the stack's certificates and data live in DIR/matrix
  --pdf      the PDF that part 3 exported; it is put into the clip's vault as exports/<name>
  --rehearse no video: one picture after every step (out/NNN.ppm), to set the points

Needs, once, at run time: cc (xrig is compiled into DIR), the fence image (ui-env.sh builds it when it is
missing) and podman. It starts its own copy of the Matrix test stack and stops it again.
"""
import argparse
import datetime
import json
import os
import shutil
import ssl
import subprocess
import sys
import time
import urllib.parse
import urllib.request

HERE = os.path.dirname(os.path.realpath(__file__))  # a link to it beside join3.py works too
ROOT = os.path.dirname(os.path.dirname(HERE))
PROJECT = "shale-matrix-mem-videos"
PORT = 18448
ROOM = "Room tech team"
W, H, STRIP = 1920, 960, 120

RETURN, ESCAPE = 0xFF0D, 0xFF1B
CTRL = 2


class Steps:
    """Lines for xrig, `<ms> <action>`, and the captions with their times."""

    def __init__(self, rehearse):
        self.ms, self.lines, self.captions, self.rehearse = 500, [], [], rehearse
        self.at, self.shot = (W // 2, H // 2), 0

    def add(self, action):
        self.lines.append(f"{self.ms} {action}")

    def wait(self, seconds):
        self.ms += int(seconds * 1000)

    def picture(self):
        if self.rehearse:
            self.wait(0.6)
            self.add(f"P /out/{self.shot:03d}.ppm")
            self.shot += 1

    def say(self, text):
        self.captions.append((self.ms, text))

    def key(self, sym, mods=0, after=0.4):
        self.add(f"K {sym:x} {mods}")
        self.wait(after)

    def type(self, text):
        for c in text:
            self.add(f"K {ord(c):x} 0")
            self.wait(0.035)
        self.wait(0.2)

    def glide(self, x, y):
        x0, y0 = self.at
        for i in range(1, 13):
            t = i / 12
            t = t * t * (3 - 2 * t)
            self.add(f"M {round(x0 + (x - x0) * t)} {round(y0 + (y - y0) * t)}")
            self.wait(0.033)
        self.at = (x, y)

    def click(self, x, y, after=0.8):
        self.glide(x, y)
        self.add(f"C {x} {y}")
        self.wait(after)
        self.picture()


def before_camera(s):
    """Zoom as in the other clips, sign in, open the chat view. Points are window pixels."""
    s.wait(4)
    s.picture()
    for _ in range(4):
        s.key(ord("+"), CTRL)
    s.key(ord(","), CTRL, after=1.5)  # Settings
    s.picture()
    s.click(200, 520)  # ESTIMATE: Add-ons -> Matrix in the list of the settings
    s.click(760, 640)  # ESTIMATE: the field "Sign in to a Matrix account"
    s.type(f"https://matrix.shale.test:{PORT}")
    s.click(1230, 640, after=8)  # ESTIMATE: "Sign in"; the pretend browser picks anna, no password is typed
    s.key(ESCAPE, after=1.5)
    s.click(30, 300, after=2)  # ESTIMATE: "Chat" in the left sidebar
    s.picture()


def clip(s):
    s.say("Share the same minutes in the project's Matrix room")
    s.click(300, 260, after=1.5)  # ESTIMATE: the room in the list
    s.click(1000, 880)  # ESTIMATE: the message box
    s.type("The minutes of the room panel review: ")
    s.say("Attach a file from the vault by linking it")
    s.type("[[Room panel review.")
    s.wait(0.8)
    s.picture()
    s.click(820, 760, after=1.2)  # ESTIMATE: the PDF in the [[ list
    s.say("Ctrl+Enter sends. Shale asks for every file first")
    s.key(RETURN, CTRL, after=1.8)
    s.picture()
    s.say("It names the room, who gets the file, and how large it is")
    s.wait(1.8)
    s.click(1060, 640)  # ESTIMATE: "Send file" (Cancel has the focus, so no key answers it)
    s.say("For a few seconds you can still undo")
    s.glide(700, 600)
    s.wait(1.8)
    s.glide(900, 700)
    s.wait(1.8)
    s.say("The PDF is in the room")
    s.glide(720, 760)
    s.wait(2)
    s.picture()


def seed(stack_dir):
    """The room of the story, made as the stack's application service on 127.0.0.1 (own copy only)."""
    with open(os.path.join(stack_dir, ".work", "secrets", "as_token"), encoding="utf-8") as f:
        token = f.read().strip()
    ctx = ssl.create_default_context(cafile=os.path.join(stack_dir, "certs", "ca.crt"))

    def act(method, path, who, body, ts=None):
        query = {"user_id": f"@{who}:shale.test"}
        if ts:
            query["ts"] = str(ts)
        url = f"https://127.0.0.1:{PORT}{path}?{urllib.parse.urlencode(query)}"
        req = urllib.request.Request(url, data=json.dumps(body).encode(), method=method, headers={"Authorization": "Bearer " + token, "Content-Type": "application/json"})
        with urllib.request.urlopen(req, context=ctx, timeout=30) as answer:
            return json.loads(answer.read() or b"{}")

    # anna is the person of the story in this copy: the name of the mails of part 3
    act("PUT", "/_matrix/client/v3/profile/%40anna%3Ashale.test/displayname", "anna", {"displayname": "Alex Winter"})
    room = act("POST", "/_matrix/client/v3/createRoom", "tom", {"name": ROOM, "topic": "Rooms and their equipment", "preset": "private_chat", "invite": ["@anna:shale.test", "@grace:shale.test"]})["room_id"]
    path = "/_matrix/client/v3/rooms/" + urllib.parse.quote(room)
    for who in ("anna", "grace"):
        act("POST", path + "/join", who, {})
    now = int(time.time() * 1000)
    for i, (who, text, minutes) in enumerate([("grace", "The flicker in A1|22/224 is on video now, I added it to the notes.", 9), ("tom", "Good. Can someone post the minutes here afterwards?", 4)]):
        act("PUT", f"{path}/send/m.room.message/clip{i}", who, {"msgtype": "m.text", "body": text}, now - minutes * 60000)


INNER = """set -eu
export DISPLAY=:77
Xvfb :77 -screen 0 {w}x{h}x24 -nolisten tcp >/out/xvfb.log 2>&1 &
X=$!
n=0; until [ -S /tmp/.X11-unix/X77 ]; do n=$((n+1)); [ $n -lt 150 ] || exit 1; sleep 0.2; done
shale --vault /vault --size {w}x{h} >/out/shale.log 2>&1 &
S=$!
rig() {{ LD_LIBRARY_PATH=/out/lib /out/xrig -d :77 -p "$S" -f -s "$1" -o "$2" -t 2; }}
rig /out/pre.steps /out/pre.log
if [ -z "{rehearse}" ]; then
    ffmpeg -loglevel error -y -f x11grab -framerate 30 -video_size {w}x{h} -i :77 -c:v ffv1 /out/raw.mkv >/out/ffmpeg.log 2>&1 &
    F=$!
    A=$(date +%s%3N)
    sleep 1
    B=$(date +%s%3N)
    echo $((B - A)) >/out/offset-ms
    rig /out/clip.steps /out/clip.log
    kill -INT $F; wait $F || true
else
    rig /out/clip.steps /out/clip.log
fi
kill $S; wait $S || true
kill $X
"""


def encode(out, captions):
    with open(os.path.join(out, "offset-ms"), encoding="utf-8") as f:
        offset = int(f.read())
    filters = [f"pad={W}:{H + STRIP}:0:0:black"]
    starts = [(ms + offset) / 1000 for ms, _ in captions]
    for i, ((_, text), start) in enumerate(zip(captions, starts)):
        end = starts[i + 1] if i + 1 < len(starts) else 100000
        path = os.path.join(out, f"caption{i}.txt")
        with open(path, "w", encoding="utf-8") as f:
            f.write(text)
        filters.append(f"drawtext=fontfile=/usr/share/fonts/TTF/DejaVuSans.ttf:textfile='{path}':fontsize=34:fontcolor=white:x=(w-tw)/2:y={H}+({STRIP}-th)/2:enable='between(t,{start:.3f},{end:.3f})'")
    target = os.path.join(out, "meeting-3-chat.webm")
    subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-i", os.path.join(out, "raw.mkv"), "-vf", ",".join(filters), "-c:v", "libvpx-vp9", "-crf", "24", "-b:v", "0", "-pix_fmt", "yuv420p", target], check=True)
    print(target)
    subprocess.run(["ffmpeg", "-hide_banner", "-i", target, "-vf", "freezedetect=n=0.0005:d=2", "-f", "null", "-"], check=True)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--shale", required=True)
    p.add_argument("--work", required=True)
    p.add_argument("--pdf", required=True)
    p.add_argument("--rehearse", action="store_true")
    a = p.parse_args()
    work = os.path.abspath(a.work)
    if (work + "/").startswith(ROOT + "/"):
        sys.exit("--work must be outside the repository")
    stack_dir = os.path.join(work, "matrix")
    run = os.path.join(work, "matrix-clip", datetime.datetime.now().strftime("%Y%m%d-%H%M%S"))
    out, vault = os.path.join(run, "out"), os.path.join(run, "vault")
    os.makedirs(os.path.join(out, "lib"))
    shutil.copytree(os.path.join(HERE, "fixtures", "video-meeting-3", "vault"), vault)
    os.makedirs(os.path.join(vault, "exports"), exist_ok=True)
    shutil.copy(a.pdf, os.path.join(vault, "exports"))

    xrig_c = os.path.join(run, "xrig.c")
    with open(xrig_c, "wb") as f:
        f.write(subprocess.run(["git", "-C", ROOT, "show", "claude/speed-baseline-1668:scripts/perf-window/xrig.c"], check=True, capture_output=True).stdout)
    subprocess.run(["cc", "-O2", "-o", os.path.join(out, "xrig"), xrig_c, "-lX11", "-lXdamage", "-lXtst", "-lXfixes"], check=True)
    for lib in ("libXtst.so.6", "libXdamage.so.1", "libXfixes.so.3"):  # the fence image may lack them
        shutil.copy(os.path.join("/usr/lib", lib), os.path.join(out, "lib", lib))

    pre, main_steps = Steps(a.rehearse), Steps(a.rehearse)
    before_camera(pre)
    main_steps.shot = 500
    clip(main_steps)
    for name, s in (("pre.steps", pre), ("clip.steps", main_steps)):
        with open(os.path.join(out, name), "w", encoding="utf-8") as f:
            f.write("\n".join(s.lines) + "\n")
    with open(os.path.join(out, "inner.sh"), "w", encoding="utf-8") as f:
        f.write(INNER.format(w=W, h=H, rehearse="1" if a.rehearse else ""))
    config = os.path.join(run, "config.toml")
    with open(config, "w", encoding="utf-8") as f:
        f.write('enabled_addons = ["matrix"]\nchat_send_undo_seconds = 4\n')

    # The window is real, so its clock is too. Message times are local times: an offset that reads as about 15:00.
    hours = (15 - datetime.datetime.now(datetime.timezone.utc).hour + 12) % 24 - 12
    tz = f"<{hours:+03d}>{-hours}"

    env = dict(os.environ, SHALE_MATRIX_ENV_PROJECT=PROJECT, SHALE_MATRIX_ENV_DIR=stack_dir, SHALE_MATRIX_ENV_PORT=str(PORT), TMPDIR=os.path.join(work, "tmp"))
    os.makedirs(env["TMPDIR"], exist_ok=True)
    matrix_env = os.path.join(ROOT, "tests", "matrix-env", "matrix-env.sh")
    addons = os.path.dirname(os.path.abspath(a.shale))
    mounts = []
    for name in ("shale-source-matrix", "shale-source-matrix.toml"):
        mounts += ["--mount", f"{os.path.join(addons, name)}:/usr/local/bin/{name}:ro"]
    subprocess.run([matrix_env, "reset"], env=env, check=True)
    try:
        subprocess.run([matrix_env, "up"], env=env, check=True)
        seed(stack_dir)
        subprocess.run([os.path.join(ROOT, "tests", "ui-env", "ui-env.sh"), "run", "--no-display", "--shale", a.shale, "--stacks", "matrix",
                        "--stack-project", f"matrix={PROJECT}", "--stack-dir", f"matrix={stack_dir}", "--vault", vault, "--out", out,
                        "--config", config, "--env", f"TZ={tz}", *mounts, "--", "sh", "/out/inner.sh"], env=env, check=True)
    finally:
        subprocess.run([matrix_env, "down"], env=env, check=False)
    if not a.rehearse:
        encode(out, main_steps.captions)
    print(out)


if __name__ == "__main__":
    main()
