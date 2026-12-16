#!/usr/bin/env python3
"""Seeds the Matrix test stack with what needs no encryption (DEV-177, #1349). Run inside the Synapse container by matrix-env.sh:
`python -I /seed/seed.py` (standard library only; it talks to the container's own plain listener, 127.0.0.1:8008, and to nothing else).

The people are invented (users.json), the story is the thesis group of a university (English). Users are made with the registration shared secret;
everything else is done as an application service of the stack (/secrets/appservice.yaml), which is the only way to give a message a date of the
past: `?ts=` on a send and on a state event (a join is sent as one: the join call itself drops the date). The dates count
back from SHALE_MATRIX_STACK_NOW (default 2026-11-16T08:30:00, UTC), the frozen clock `SHALE_FAKE_NOW` of the recordings; the creation of a room, its first settings, the invitations and the user accounts carry the real time of the seeding (Synapse
takes no other). So that Anna does not see those rows with a later date above the older messages, somebody else makes every room, its
members see only what came after their own join (history visibility `joined`), and Anna joins first, with a date of the past.
Idempotent: a marker in the account data of the first user says it was done; a half-made seed is refused (run `matrix-env.sh reset`).
"""
import datetime
import hashlib
import hmac
import json
import os
import struct
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
import zlib

BASE = "http://127.0.0.1:8008"
SERVER = "shale.test"
MARKER = "org.shale.test.seed"
SECRETS = "/secrets"


def secret(name):
    with open(os.path.join(SECRETS, name), encoding="utf-8") as f:
        return f.read().strip()


def call(method, path, body=None, token=None, params=None, raw=None, ctype="application/json"):
    url = BASE + path + ("?" + urllib.parse.urlencode(params) if params else "")
    data = raw if raw is not None else (json.dumps(body).encode("utf-8") if body is not None else None)
    request = urllib.request.Request(url, data=data, method=method)
    if data is not None:
        request.add_header("Content-Type", ctype)
    if token:
        request.add_header("Authorization", "Bearer " + token)
    try:
        with urllib.request.urlopen(request, timeout=60) as answer:
            return answer.status, json.loads(answer.read() or b"{}")
    except urllib.error.HTTPError as error:
        try:
            return error.code, json.loads(error.read() or b"{}")
        except ValueError:
            return error.code, {}


def png(width, height, pixel):
    rows = b"".join(b"\x00" + b"".join(bytes(pixel(x, y)) for x in range(width)) for y in range(height))

    def chunk(kind, payload):
        body = kind + payload
        return struct.pack(">I", len(payload)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)

    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")


class Stack:
    def __init__(self):
        self.token = secret("as_token")
        self.now = datetime.datetime.fromisoformat(os.environ.get("SHALE_MATRIX_STACK_NOW") or "2026-11-16T08:30:00").replace(tzinfo=datetime.timezone.utc)

    def uid(self, localpart):
        return "@{}:{}".format(localpart, SERVER)

    def ms(self, days_ago, clock):
        hour, minute = (int(x) for x in clock.split(":"))
        day = (self.now - datetime.timedelta(days=days_ago)).replace(hour=hour, minute=minute, second=0, microsecond=0)
        return int(day.timestamp() * 1000)

    def act(self, method, path, who, body=None, ts=None, raw=None, ctype=None, params=None):
        query = {"user_id": self.uid(who)}
        if ts is not None:
            query["ts"] = str(ts)
        query.update(params or {})
        status, answer = call(method, path, body, self.token, query, raw, ctype or "application/json")
        if status != 200:
            sys.exit("seed: {} {} as {} answered {}: {}".format(method, path.split("/")[1:4], who, status, answer.get("errcode", "")))
        return answer

    def register(self, user, password):
        secret_key = secret("registration_shared_secret").encode()
        nonce = call("GET", "/_synapse/admin/v1/register")[1]["nonce"]
        mac_hex = hmac.new(secret_key, "\x00".join((nonce, user["localpart"], password, "notadmin")).encode(), hashlib.sha1).hexdigest()
        status, answer = call("POST", "/_synapse/admin/v1/register", {"nonce": nonce, "username": user["localpart"], "displayname": user["display_name"], "password": password, "admin": False, "mac": mac_hex})
        if status != 200 and answer.get("errcode") != "M_USER_IN_USE":
            sys.exit("seed: the user {} was not made: {}".format(user["localpart"], answer))

    def avatar(self, user):
        r, g, b = user["color"]
        image = png(96, 96, lambda x, y: (r, g, b) if (x - 48) ** 2 + (y - 48) ** 2 < 1600 else (min(r + 70, 255), min(g + 70, 255), min(b + 70, 255)))
        mxc = self.upload(user["localpart"], "avatar.png", "image/png", image)
        self.act("PUT", "/_matrix/client/v3/profile/{}/avatar_url".format(urllib.parse.quote(self.uid(user["localpart"]))), user["localpart"], {"avatar_url": mxc})

    def upload(self, who, name, mime, data):
        answer = self.act("POST", "/_matrix/media/v3/upload", who, raw=data, ctype=mime, params={"filename": name})
        return answer["content_uri"]

    def room(self, who, name, topic, invite, direct=False):
        body = {"preset": "trusted_private_chat" if direct else "private_chat", "invite": [self.uid(i) for i in invite], "is_direct": direct}
        body["initial_state"] = [{"type": "m.room.history_visibility", "state_key": "", "content": {"history_visibility": "joined"}}]
        if not direct:
            body.update({"name": name, "topic": topic})
        room_id = self.act("POST", "/_matrix/client/v3/createRoom", who, body)["room_id"]
        return Room(self, room_id)


class Room:
    def __init__(self, stack, room_id):
        self.stack, self.id, self.n = stack, room_id, 0

    def join(self, when, *people):
        for i, who in enumerate(people):
            path = "/_matrix/client/v3/rooms/{}/state/m.room.member/{}".format(urllib.parse.quote(self.id), urllib.parse.quote(self.stack.uid(who)))
            # a join with a content of its own gets no name and no avatar from Synapse
            profile = self.stack.act("GET", "/_matrix/client/v3/profile/" + urllib.parse.quote(self.stack.uid(who)), who)
            content = {"membership": "join", **{k: profile[k] for k in ("displayname", "avatar_url") if k in profile}}
            self.stack.act("PUT", path, who, content, ts=self.stack.ms(*when) + i * 1000)

    def send(self, who, kind, content, ts):
        self.n += 1
        path = "/_matrix/client/v3/rooms/{}/send/{}/seed{}".format(urllib.parse.quote(self.id), kind, self.n)
        return self.stack.act("PUT", path, who, content, ts=ts)["event_id"]

    def say(self, who, text, when, **extra):
        content = {"msgtype": "m.text", "body": text}
        content.update(extra)
        return self.send(who, "m.room.message", content, self.stack.ms(*when))

    def reply(self, who, text, to, when):
        return self.say(who, text, when, **{"m.relates_to": {"m.in_reply_to": {"event_id": to}}})

    def thread(self, who, text, root, last, when):
        return self.say(who, text, when, **{"m.relates_to": {"rel_type": "m.thread", "event_id": root, "is_falling_back": True, "m.in_reply_to": {"event_id": last}}})

    def edit(self, who, original, text, when):
        return self.say(who, "* " + text, when, **{"m.new_content": {"msgtype": "m.text", "body": text}, "m.relates_to": {"rel_type": "m.replace", "event_id": original}})

    def react(self, who, target, key, when):
        content = {"m.relates_to": {"rel_type": "m.annotation", "event_id": target, "key": key}}
        return self.send(who, "m.reaction", content, self.stack.ms(*when))

    def mention(self, who, text, mentioned, when):
        return self.say(who, text, when, **{"m.mentions": {"user_ids": [self.stack.uid(mentioned)]}})

    def read_up_to(self, who, event):
        body = {"m.fully_read": event, "m.read": event}
        self.stack.act("POST", "/_matrix/client/v3/rooms/{}/read_markers".format(urllib.parse.quote(self.id)), who, body)


def dm_room(s):
    room = s.room("tom", None, None, ["anna"], direct=True)
    room.join((3, "17:10"), "anna")
    for who in ("anna", "tom"):
        other = "tom" if who == "anna" else "anna"
        s.act("PUT", "/_matrix/client/v3/user/{}/account_data/m.direct".format(urllib.parse.quote(s.uid(who))), who, {s.uid(other): [room.id]})
    room.say("tom", "Hi Anna, did you get the reviewer's comments on chapter 3?", (3, "17:20"))
    room.say("anna", "Yes, just now. Mostly small things, plus one request for a second figure.", (3, "17:42"))
    room.say("tom", "Same here. Shall we split the rewrite?", (3, "17:44"))
    room.say("anna", "I'll take sections 3.1 and 3.2, you take the rest?", (1, "09:12"))
    seen = room.say("tom", "Deal. I'll send my part by Friday.", (1, "09:15"))
    room.read_up_to("anna", seen)
    room.say("tom", "Morning! The library moved our slot: we have the seminar room at 10:00.", (0, "07:55"))
    room.say("tom", "Bring the printed draft if you can.", (0, "08:02"))
    room.say("tom", "And coffee first?", (0, "08:20"))


def thesis_room(s):
    room = s.room("grace", "Thesis Project", "Weekly work on the mapping lab thesis. Drafts in the shared folder.", ["anna", "tom"])
    room.join((6, "09:40"), "anna", "tom")
    first = room.say("grace", "Welcome, everyone. This is where we keep the thesis work together.", (6, "10:00"))
    room.react("anna", first, "\U0001F44B", (6, "10:03"))
    agenda_text = "Agenda for Tuesday:\n\n1. Chapter 3 rewrite\n2. Figure 4 (**needs a second panel**)\n3. Submission checklist\n\nNotes live in `notes/week-46.md`."
    agenda_html = "<p>Agenda for Tuesday:</p><ol><li>Chapter 3 rewrite</li><li>Figure 4 (<strong>needs a second panel</strong>)</li><li>Submission checklist</li></ol><p>Notes live in <code>notes/week-46.md</code>.</p>"
    agenda = room.say("grace", agenda_text, (5, "15:30"), format="org.matrix.custom.html", formatted_body=agenda_html)
    room.react("tom", agenda, "\U0001F44D", (5, "15:41"))
    reply = room.reply("tom", "Can we move the checklist to the end? Figure 4 will take a while.", agenda, (5, "15:44"))
    room.reply("grace", "Good idea, done.", reply, (5, "15:50"))
    typo = room.say("anna", "I pushed the new bibliography. Pleas check the DOI links.", (4, "11:12"))
    room.edit("anna", typo, "I pushed the new bibliography. Please check the DOI links.", (4, "11:13"))
    code_text = "The script that rebuilds the figures:\n\n```python\nfor name in names:\n    render(name, dpi=300)\n```"
    code_html = "<p>The script that rebuilds the figures:</p><pre><code class=\"language-python\">for name in names:\n    render(name, dpi=300)\n</code></pre>"
    room.say("tom", code_text, (4, "14:02"), format="org.matrix.custom.html", formatted_body=code_html)
    image = png(480, 300, lambda x, y: (40 + x // 3, 90 + y // 3, 160 - x // 6) if (x // 40 + y // 40) % 2 == 0 else (30 + x // 4, 70 + y // 4, 130))
    mxc = s.upload("tom", "figure-4-draft.png", "image/png", image)
    pic = room.say("tom", "figure-4-draft.png", (3, "09:20"), msgtype="m.image", url=mxc, info={"mimetype": "image/png", "w": 480, "h": 300, "size": len(image)})
    room.react("anna", pic, "\U0001F389", (3, "09:31"))
    sheet = "chapter,pages,status\nIntroduction,12,done\nMethods,18,done\nResults,24,in review\nDiscussion,15,draft\n".encode()
    mxc = s.upload("grace", "chapter-status.csv", "text/csv", sheet)
    room.say("grace", "chapter-status.csv", (2, "13:05"), msgtype="m.file", url=mxc, filename="chapter-status.csv", info={"mimetype": "text/csv", "size": len(sheet)})
    root = room.say("anna", "Does anyone know the deadline for the ethics form?", (2, "16:10"))
    last = room.thread("grace", "I think it is the 27th, I will check with the office.", root, root, (2, "16:20"))
    room.thread("tom", "Mine says the 30th, but I trust Grace.", root, last, (2, "16:25"))
    read = room.say("tom", "Figure 4 now has the second panel.", (1, "10:40"))
    room.react("grace", read, "✅", (1, "10:52"))
    room.read_up_to("anna", read)
    room.say("tom", "I uploaded the new numbers for the results table.", (0, "06:45"))
    room.mention("grace", "@Anna Vogt could you read the discussion again before ten? The seminar room is booked.", "anna", (0, "07:50"))
    room.say("grace", "Thanks!", (0, "07:51"))
    s.act("PUT", "/_matrix/client/v3/user/{}/rooms/{}/tags/m.favourite".format(urllib.parse.quote(s.uid("anna")), urllib.parse.quote(room.id)), "anna", {"order": 0.5})


def lunch_room(s):
    room = s.room("tom", "Campus Lunch", "Where and when. Vegetarian options welcome.", ["anna", "grace"])
    room.join((2, "11:20"), "anna", "grace")
    room.say("tom", "The new canteen in the east building opens today.", (2, "11:30"))
    room.say("grace", "Is it any good?", (2, "11:34"))
    room.say("tom", "The soup was. Twelve o'clock?", (2, "11:36"))
    seen = room.say("anna", "Count me in.", (2, "11:40"))
    room.read_up_to("anna", seen)
    room.say("grace", "Tomorrow the food truck is back at the main gate.", (0, "07:20"))
    room.say("tom", "Finally.", (0, "07:22"))


def invite_room(s):
    room = s.room("grace", "Open Day Planning", "Stands, tours and the poster session.", ["anna"])
    room.say("grace", "We need two more people for the lab tour. Anna, interested?", (0, "08:05"))


def main():
    users = json.load(open("/seed/users.json", encoding="utf-8"))
    stack = Stack()
    first = users[0]["localpart"]
    for _ in range(60):
        try:
            # plain text ("OK"), not JSON like the rest
            with urllib.request.urlopen(BASE + "/health", timeout=10):
                break
        except OSError:
            pass
        time.sleep(1)
    if call("GET", "/_matrix/client/v3/user/{}/account_data/{}".format(urllib.parse.quote(stack.uid(first)), MARKER), token=stack.token, params={"user_id": stack.uid(first)})[0] == 200:
        print("seed: already seeded, nothing to do")
        return
    for user in users:
        stack.register(user, secret("password-" + user["localpart"]))
    joined = call("GET", "/_matrix/client/v3/joined_rooms", token=stack.token, params={"user_id": stack.uid(first)})[1].get("joined_rooms", [])
    if joined:
        sys.exit("seed: a half-made seed is on the server (rooms without the marker): run matrix-env.sh reset, then up")
    for user in users:
        stack.avatar(user)
    dm_room(stack)
    thesis_room(stack)
    lunch_room(stack)
    invite_room(stack)
    stack.act("PUT", "/_matrix/client/v3/user/{}/account_data/{}".format(urllib.parse.quote(stack.uid(first)), MARKER), first, {"version": 1, "now": stack.now.isoformat()})
    print("seed: done (messages dated back from {})".format(stack.now.isoformat()))


if __name__ == "__main__":
    main()
