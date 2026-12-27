#!/usr/bin/env python3
"""The Matrix clip of the meeting video (#1351), from a normally started Shale window.

Why not guide-video.sh: a recording window does not start the Matrix client (CHAT-157). Here the real
program runs on its own Xvfb inside the fence of the UI tests (tests/ui-env: internal network, empty
profile in a tmpfs, no D-Bus, pretend keyring, pretend browser for the sign-in), keys and pointer come
from xrig (claude/speed-baseline-1668, scripts/perf-window/xrig.c) and ffmpeg grabs the display. The
captions are drawn below the picture afterwards, in the font, size and place of the captions of guide-video.sh
(src/script/pace.rs: Ubuntu Light of the crate epaint_default_fonts, taken from the cargo registry). Nothing of Shale is changed.

  video-meeting-matrix.py --shale BIN --seed-tool BIN --work DIR --pdf FILE [--rehearse | --interactive]
  video-meeting-matrix.py --recaption DIR/matrix-clip/<run>/out      captions drawn again on a kept take, no new recording

  --work     a folder outside the repository; the stack's certificates and data live in DIR/matrix
  --pdf      the PDF that part 3 exported; it is put into the clip's vault as exports/<name>
  --seed-tool an already built tools/matrix-seed: it gives the account cross-signing and an encrypted room, and is the
             account's other device that confirms the verification of the new one (no verification can be set up in Shale)
  --rehearse no video: one picture after every step (out/NNN.ppm), to set the points

Needs, once, at run time: cc (xrig is compiled into DIR), the fence image (ui-env.sh builds it when it is
missing) and podman. It starts its own copy of the Matrix test stack and stops it again.
"""
import argparse
import datetime
import glob
import json
import os
import shutil
import signal
import ssl
import subprocess
import sys
import time
import urllib.parse
import urllib.request

HERE = os.path.dirname(os.path.realpath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
PROJECT = "shale-matrix-mem-videos"
PORT = 18448
ROOM = "Room tech team"
ROOM_AT = (520, 316)  # the only room left in the list once it is filtered (the order of the whole list is not fixed)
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
    """Zoom as in the other clips, sign in, verify the device, open the chat view. Points are window pixels."""
    s.wait(4)
    for _ in range(4):
        s.key(ord("+"), CTRL)
    s.wait(1)
    s.click(30, 926, after=2)  # the gear: settings
    s.click(519, 715, after=2)  # Add-ons -> Matrix
    s.click(840, 541)  # the field "Sign in to a Matrix account"
    s.type(f"https://matrix.shale.test:{PORT}")
    s.click(1093, 543, after=10)  # "Sign in"; the pretend browser picks anna, no password is typed
    s.click(765, 607, after=2)  # "Verify this device"
    s.click(760, 479, after=10)  # "Use another device": the seed tool's responder answers
    s.click(718, 623, after=10)  # "They match"
    s.click(684, 562, after=2)  # "Close"
    s.click(492, 910, after=6)  # "Done"
    s.click(30, 845, after=3)  # the chat view in the left sidebar


def clip(s):
    s.say("Share the same minutes in the project's Matrix room")
    s.click(532, 130, after=0.3)  # "Filter rooms"
    s.type("tech")
    s.wait(0.4)
    s.picture()
    s.click(*ROOM_AT, after=1.2)
    s.click(900, 851)  # the message box
    s.type("The minutes of the room panel review: ")
    s.say("Attach a file from the vault by linking it")
    s.type("[[Room panel review.")
    s.wait(0.8)
    s.picture()
    s.click(1575, 855, after=1.2)  # the PDF in the [[ list
    s.say("Ctrl+Enter sends. Shale asks for every file first")
    s.key(RETURN, CTRL, after=1.0)
    s.picture()
    s.say("It names the room, who gets the file, and how large it is")
    s.wait(1.4)
    s.click(737, 623, after=0.5)  # "Send file" (Cancel has the focus, so no key answers it)
    s.say("For a few seconds you can still undo")
    s.glide(1690, 640)
    s.wait(1.2)
    s.glide(1620, 700)
    s.wait(1.0)
    s.say("The PDF is in the room, encrypted")
    s.glide(1690, 700)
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
    room = act("POST", "/_matrix/client/v3/createRoom", "tom", {"name": ROOM, "topic": "Rooms and their equipment", "preset": "private_chat", "initial_state": [{"type": "m.room.encryption", "state_key": "", "content": {"algorithm": "m.megolm.v1.aes-sha2"}}], "invite": ["@anna:shale.test", "@grace:shale.test"]})["room_id"]
    path = "/_matrix/client/v3/rooms/" + urllib.parse.quote(room)
    for who in ("anna", "grace"):
        act("POST", path + "/join", who, {})


INNER = """set -eu
export DISPLAY=:77
Xvfb :77 -screen 0 {w}x{h}x24 -nolisten tcp >/out/xvfb.log 2>&1 &
X=$!
n=0; until [ -S /tmp/.X11-unix/X77 ]; do n=$((n+1)); [ $n -lt 150 ] || exit 1; sleep 0.2; done
shale --vault /vault --size {w}x{h} >/out/shale.log 2>&1 &
S=$!
rig() {{ LD_LIBRARY_PATH=/out/lib /out/xrig -d :77 -p "$S" -f -s "$1" -o "$2" -t "${{3:-2}}"; }}
rig /out/pre.steps /out/pre.log
if [ -f /out/interactive ]; then
    # setting the points: run every /out/q/N.steps as it appears (N = 1, 2, ...), until /out/q/stop
    mkdir -p /out/q; n=1
    while [ ! -f /out/q/stop ]; do
        if [ -f /out/q/$n.steps ]; then rig /out/q/$n.steps /out/q/$n.log || true; : >/out/q/$n.done; n=$((n+1)); else sleep 0.2; fi
    done
elif [ -z "{rehearse}" ]; then
    ffmpeg -loglevel error -y -f x11grab -framerate 30 -video_size {w}x{h} -i :77 -c:v ffv1 /out/raw.mkv >/out/ffmpeg.log 2>&1 &
    F=$!
    A=$(date +%s%3N)
    sleep 1
    B=$(date +%s%3N)
    echo $((B - A)) >/out/offset-ms
    rig /out/clip.steps /out/clip.log 1
    kill -INT $F; wait $F || true
else
    rig /out/clip.steps /out/clip.log
fi
kill $S; wait $S || true
kill $X
"""


def caption_font():
    """The font the recorder of guide-video.sh draws captions with: egui's Ubuntu Light."""
    home = os.environ.get("CARGO_HOME") or os.path.expanduser("~/.cargo")
    found = sorted(glob.glob(os.path.join(home, "registry", "src", "*", "epaint_default_fonts-*", "fonts", "Ubuntu-Light.ttf")))
    if not found:
        sys.exit("Ubuntu-Light.ttf of epaint_default_fonts is not in the cargo registry (cargo fetch)")
    return found[-1]


def encode(out, captions):
    with open(os.path.join(out, "offset-ms"), encoding="utf-8") as f:
        offset = int(f.read())
    font = caption_font()
    filters = [f"pad={W}:{H + STRIP}:0:0:black"]
    starts = [(ms + offset) / 1000 for ms, _ in captions]
    for i, ((_, text), start) in enumerate(zip(captions, starts)):
        end = starts[i + 1] if i + 1 < len(starts) else 100000
        path = os.path.join(out, f"caption{i}.txt")
        with open(path, "w", encoding="utf-8") as f:
            f.write(text)
        filters.append(f"drawtext=fontfile='{font}':textfile='{path}':fontsize={(H + STRIP) * 0.032:.2f}:fontcolor=white:x=(w-tw)/2:y={H}+({STRIP}-th)/2+4:enable='between(t,{start:.3f},{end:.3f})'")
    target = os.path.join(out, "meeting-3-chat.webm")
    subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-i", os.path.join(out, "raw.mkv"), "-vf", ",".join(filters), "-c:v", "libvpx-vp9", "-crf", "24", "-b:v", "0", "-pix_fmt", "yuv420p", target], check=True)
    print(target)
    subprocess.run(["ffmpeg", "-hide_banner", "-i", target, "-vf", "freezedetect=n=0.0005:d=2", "-f", "null", "-"], check=True)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--recaption", metavar="OUT", help="the out/ folder of a kept take: draw its captions again")
    again = "--recaption" in sys.argv
    p.add_argument("--shale", required=not again)
    p.add_argument("--seed-tool", required=not again)
    p.add_argument("--work", required=not again)
    p.add_argument("--pdf", required=not again)
    p.add_argument("--rehearse", action="store_true")
    p.add_argument("--interactive", action="store_true", help="set the points by hand: the window stays, step files are read from out/q/")
    a = p.parse_args()
    if a.recaption:
        steps = Steps(False)
        clip(steps)
        encode(os.path.abspath(a.recaption), steps.captions)
        return
    a.rehearse = a.rehearse or a.interactive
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
    if a.interactive:
        open(os.path.join(out, "interactive"), "w").close()
    config = os.path.join(run, "config.toml")
    with open(config, "w", encoding="utf-8") as f:
        with open(os.path.join(HERE, "fixtures", "video-meeting-3.toml"), encoding="utf-8") as src:
            layout = src.read().split("[[mail_accounts]]")[0].replace("mail_undo_secs = 10", "chat_send_undo_seconds = 2")
        f.write('enabled_addons = ["matrix"]\n' + layout)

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
    responder = None
    try:
        subprocess.run([matrix_env, "up"], env=env, check=True)
        tool = os.path.abspath(a.seed_tool)
        subprocess.run([matrix_env, "e2ee", tool], env=env, check=True)
        seed(stack_dir)
        with open(os.path.join(out, "responder.log"), "w", encoding="utf-8") as log:
            responder = subprocess.Popen([matrix_env, "responder", tool], env=env, stdout=log, stderr=log, start_new_session=True)
        subprocess.run([os.path.join(ROOT, "tests", "ui-env", "ui-env.sh"), "run", "--no-display", "--shale", a.shale, "--stacks", "matrix",
                        "--stack-project", f"matrix={PROJECT}", "--stack-dir", f"matrix={stack_dir}", "--vault", vault, "--out", out,
                        "--config", config, "--env", f"TZ={tz}", *mounts, "--", "sh", "/out/inner.sh"], env=env, check=True)
    finally:
        if responder and responder.poll() is None:
            os.killpg(responder.pid, signal.SIGTERM)  # our own process group
        subprocess.run([matrix_env, "down"], env=env, check=False)
    if not a.rehearse:
        encode(out, main_steps.captions)
    print(out)


if __name__ == "__main__":
    main()
