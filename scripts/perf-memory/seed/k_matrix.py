"""Matrix (DEV-199): rooms and messages on the Synapse of tests/matrix-env, in a copy of the stack of its own.

Half of the rooms are not encrypted and are made here through the client API with the token of `matrix-env.sh token <user>` (a new device of
the user, never written to disk or printed): rooms by anna with the alias `memseed-rNNNN` (so a second run finds the room it made), tom and grace
join, the messages are sent one room at a time in order by the three users, each carrying `"memseed": n` so a second run knows how far a room is.
The other half is end-to-end encrypted and needs a real client: `tools/matrix-seed seed-bulk` (matrix-sdk) reads the plan this module writes and
makes those rooms and their messages (see tools/matrix-seed/src/bulk.rs); `matrix-env.sh e2ee` must have been run before (the recovery key of anna
and the key backup are made there). Counts are asked of the server at the end: the joined rooms of anna and the events of each room."""
import json
import os
import subprocess
import urllib.parse
from pathlib import Path

import common
import textgen

SERVER = "shale.test"
USERS = ["anna", "tom", "grace"]
ALIAS = "memseed-r%04d"
NAME = "Mem Room %04d"
REPO = common.HERE.parents[2]


def messages_for(total, rooms, r):
    base, extra = divmod(total, rooms)
    return base + (1 if r < extra else 0)


def encrypted(r):
    return r % 2 == 1


def room_title(seed, r):
    return "%s %s" % (NAME % r, textgen.title(common.item_rng(seed, "matrix", r, "title")))


def text_of(seed, r, n):
    x = common.item_rng(seed, "matrix", "%d.%d" % (r, n))
    roll = x.random()
    if roll < 0.80:
        return textgen.paragraph(x, x.randint(1, 2))
    if roll < 0.95:
        return textgen.paragraph(x, x.randint(3, 6))
    return textgen.text_of_size(x, x.randint(800, 1800))


def sender_of(seed, r, n):
    return USERS[common.item_rng(seed, "matrix", "%d.%d" % (r, n), "who").choices(range(3), weights=(4, 4, 2))[0]]


def get_token(ctx, user):
    """The access token of a seeded user, from the stack's own script (it logs in with the password it made for the user)."""
    script = os.environ.get("SHALE_SEED_MATRIX_ENV_SH") or str(REPO / "tests" / "matrix-env" / "matrix-env.sh")
    env = {**os.environ, "SHALE_MATRIX_ENV_PROJECT": ctx.project, "SHALE_MATRIX_ENV_PORT": str(ctx.port), "SHALE_MATRIX_ENV_DIR": str(ctx.folder)}
    try:
        out = subprocess.run(["sh", script, "token", user], env=env, capture_output=True, text=True, timeout=60)
    except subprocess.TimeoutExpired:
        raise common.SeedError("`matrix-env.sh token %s` did not answer within 60 seconds" % user) from None
    token = out.stdout.strip()
    if out.returncode != 0 or not token:
        raise common.SeedError("no token for %s: matrix-env.sh exited %d (%s); is the copy %s up?" % (user, out.returncode, out.stderr.strip()[:200], ctx.project))
    return token


def uid(user):
    return "@%s:%s" % (user, SERVER)


class Server:
    def __init__(self, ctx, http_factory):
        self.ctx = ctx
        self.tokens = {u: get_token(ctx, u) for u in USERS}
        self.http = {u: http_factory(self.tokens[u]) for u in USERS}

    def call(self, user, method, path, body=None, ok=(200,), **kw):
        status, payload = self.http[user].request(method, "/_matrix/client/v3" + path, body, **kw)
        if status not in ok:
            raise common.SeedError("%s %s as %s answered %d%s" % (method, path.split("?")[0][:60], user, status, common.reason_of(payload)))
        return payload


def find_or_make_room(srv, seed, r):
    alias = ALIAS % r
    full = urllib.parse.quote("#%s:%s" % (alias, SERVER), safe="")
    status, found = srv.http["anna"].request("GET", "/_matrix/client/v3/directory/room/" + full)
    if status == 200:
        return found["room_id"]
    body = {"name": room_title(seed, r), "topic": "Invented room %d of the memory measurement" % r, "preset": "private_chat", "room_alias_name": alias, "invite": [uid("tom"), uid("grace")]}
    status, made = srv.http["anna"].request("POST", "/_matrix/client/v3/createRoom", body, replay=False)
    if status == 200:
        return made["room_id"]
    if status == 400 and made.get("errcode") == "M_ROOM_IN_USE":
        return srv.call("anna", "GET", "/directory/room/" + full)["room_id"]
    raise common.SeedError("createRoom %s answered %d%s" % (alias, status, common.reason_of(made)))


def last_index(srv, room_id, kind):
    """How many messages of ours the room has: the `memseed` number of the newest one, plus one."""
    flt = json.dumps({"types": [kind]})
    page = srv.call("anna", "GET", "/rooms/%s/messages" % urllib.parse.quote(room_id, safe=""), params={"dir": "b", "limit": "5", "filter": flt})
    for event in page.get("chunk", []):
        n = event.get("content", {}).get("memseed")
        if isinstance(n, int):
            return n + 1
    return 0


def make_room(srv, ctx, r, total, budget):
    room_id = find_or_make_room(srv, ctx.seed, r)
    for user in ("tom", "grace"):
        srv.call(user, "POST", "/join/" + urllib.parse.quote(room_id, safe=""), {}, replay=False)
    have = last_index(srv, room_id, "m.room.message")
    for n in range(have, total):
        if not budget.take():
            raise common.Partial()
        who = sender_of(ctx.seed, r, n)
        content = {"msgtype": "m.text", "body": text_of(ctx.seed, r, n), "memseed": n}
        srv.call(who, "PUT", "/rooms/%s/send/m.room.message/memseed-r%d-m%d" % (urllib.parse.quote(room_id, safe=""), r, n), content)


def count_room(srv, room_id, kind):
    n, token = 0, None
    while True:
        params = {"dir": "b", "limit": "1000", "filter": json.dumps({"types": [kind]})}
        if token:
            params["from"] = token
        page = srv.call("anna", "GET", "/rooms/%s/messages" % urllib.parse.quote(room_id, safe=""), params=params)
        n += len(page.get("chunk", []))
        token = page.get("end")
        if not token or not page.get("chunk"):
            return n


def mem_rooms(srv):
    """{index: (room id, encrypted)} of the rooms of anna that this seeding made, asked of the server."""
    found = {}
    for room_id in srv.call("anna", "GET", "/joined_rooms")["joined_rooms"]:
        quoted = urllib.parse.quote(room_id, safe="")
        status, name = srv.http["anna"].request("GET", "/_matrix/client/v3/rooms/%s/state/m.room.name" % quoted)
        label = name.get("name", "") if status == 200 else ""
        if label.startswith("Mem Room "):
            status, _ = srv.http["anna"].request("GET", "/_matrix/client/v3/rooms/%s/state/m.room.encryption" % quoted)
            found[int(label.split()[2])] = (room_id, status == 200)
    return found


def encrypted_plan(srv, ctx, rooms, total):
    known = mem_rooms(srv)
    plan = []
    for r in range(rooms):
        if encrypted(r):
            have = count_room(srv, known[r][0], "m.room.encrypted") if r in known else 0
            plan.append({"index": r, "name": room_title(ctx.seed, r), "messages": messages_for(total, rooms, r), "have": have})
    return plan


def run_tool(ctx, plan, budget):
    """The encrypted half, by `matrix-seed seed-bulk` through matrix-env.sh (which gives it the stack's own session folders)."""
    binary = os.environ.get("SHALE_MATRIX_SEED_BIN")
    if not binary or not os.access(binary, os.X_OK):
        raise common.SeedError("the encrypted rooms need tools/matrix-seed: build it (cargo build --release --manifest-path tools/matrix-seed/Cargo.toml) and give its path in SHALE_MATRIX_SEED_BIN; before that run `matrix-env.sh e2ee`")
    script = os.environ.get("SHALE_SEED_MATRIX_ENV_SH") or str(REPO / "tests" / "matrix-env" / "matrix-env.sh")
    if not (ctx.folder / ".work" / "seed-state" / "alice" / "session.json").exists():
        raise common.SeedError("no session of anna's seeding device in %s: run `matrix-env.sh e2ee` for this copy first" % (ctx.folder / ".work" / "seed-state"))
    plan_file = ctx.folder / "memory-seed-matrix-plan.json"
    plan_file.write_text(json.dumps({"rooms": plan, "max_new": budget.left, "concurrency": max(1, ctx.workers // 2)}))
    env = {**os.environ, "SHALE_MATRIX_ENV_PROJECT": ctx.project, "SHALE_MATRIX_ENV_PORT": str(ctx.port), "SHALE_MATRIX_ENV_DIR": str(ctx.folder)}
    try:
        out = subprocess.run(["sh", script, "bulk", binary, "--plan", str(plan_file)], env=env, timeout=ctx.tool_timeout, stdout=subprocess.DEVNULL)
    except subprocess.TimeoutExpired:
        raise common.SeedError("matrix-seed seed-bulk did not finish within %d seconds (--tool-timeout); run again to go on" % ctx.tool_timeout) from None
    if out.returncode == 3:
        raise common.Partial()
    if out.returncode != 0:
        raise common.SeedError("matrix-seed seed-bulk failed with status %d (see its messages above); run again to go on" % out.returncode)


def count_all(srv):
    rooms = mem_rooms(srv)
    enc = sum(1 for _, e in rooms.values() if e)
    plain_msgs = sum(count_room(srv, rid, "m.room.message") for rid, e in rooms.values() if not e)
    enc_msgs = sum(count_room(srv, rid, "m.room.encrypted") for rid, e in rooms.values() if e)
    return rooms, enc, plain_msgs, enc_msgs


def run(ctx):
    base = common.check_address(ctx.url, "matrix")
    cafile = ctx.folder / "certs" / "ca.crt"
    if not cafile.exists():
        raise common.SeedError("no %s: --dir must be the data folder of the copy (SHALE_MATRIX_ENV_DIR) after `up`" % cafile)
    rooms, total = ctx.counts["rooms"], ctx.counts["messages"]
    srv = Server(ctx, lambda token: common.Http(base, cafile, {"Authorization": "Bearer " + token}, sleep=ctx.sleep))
    common.say("matrix: %d rooms (%d encrypted), %d messages" % (rooms, rooms // 2, total))
    plain = [r for r in range(rooms) if not encrypted(r)]
    progress = common.Progress("matrix rooms", len(plain))
    partial = False
    try:
        if ctx.count_only:  # no room is looked for, no device of the encrypted half signs in
            raise common.Partial()
        common.run_parallel(plain, lambda r: make_room(srv, ctx, r, messages_for(total, rooms, r), ctx.budget), ctx.workers, common.Budget(None), progress)
        if any(encrypted(r) for r in range(rooms)):
            run_tool(ctx, encrypted_plan(srv, ctx, rooms, total), ctx.budget)
    except common.Partial:
        partial = True
    found, enc, plain_msgs, enc_msgs = count_all(srv)
    partial = partial and not ctx.count_only
    return {"rooms": len(found), "messages": plain_msgs + enc_msgs}, {"encrypted_rooms": enc, "messages_unencrypted": plain_msgs, "messages_encrypted": enc_msgs}, partial
