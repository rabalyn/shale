"""Mastodon (DEV-199): posts in the home timeline of anna on the GoToSocial of a copy of the feeds stack (tests/feeds-env), written by the accounts that
anna follows there (tom, grace, harbourpost), with the token of `feeds-env.sh token <user>` (never written or printed). Every third post has a picture:
one of 6 base pictures (a gradient of 960 x 600) with a band of random noise, so every file is different and 120 to 700 KB (the server's limit is 10 MiB).

How the dates work (GoToSocial 0.22.6, seen on the running server on 2026-12-16, tests/feeds-env/README.md): `POST /api/v1/statuses` with `scheduled_at` in the past
backdates the status (`instance-allow-backdating-statuses`, on in the stack) and the status ids (ULIDs) then follow the date, so the home timeline lists them
by date. It takes no past date for a reply to somebody else, a mention or a poll, so the posts here have none of them. The posts are dated over `--days` (default 300) before `--now`; Shale's post index drops posts older than KEEP_DAYS = 365 days when it prunes
(src/social/post_index.rs), so the measurement must run within 65 days of `--now`. When the server does NOT backdate (the first answer carries the time of the
request), the seeding stops and says so; `--no-backdate` then seeds without past dates (all posts carry the time of the seeding, nothing is pruned by age,
the order is the order of making). Posts are marked by a number in their text, `(post 17)`; a second run reads the authors' statuses and makes the missing numbers."""
import os
import re
import subprocess
import threading
import time
import zlib
from html import unescape

import common
import textgen

AUTHORS = ["tom", "grace", "harbourpost"]
MARK = re.compile(r"\(post (\d+)\)")
BASES = 6
WIDTH, HEIGHT = 960, 600
REPO = common.HERE.parents[2]


def get_token(ctx, user):
    script = os.environ.get("SHALE_SEED_FEEDS_ENV_SH") or str(REPO / "tests" / "feeds-env" / "feeds-env.sh")
    env = {**os.environ, "SHALE_FEEDS_ENV_PROJECT": ctx.project, "SHALE_FEEDS_ENV_PORT": str(ctx.port), "SHALE_FEEDS_ENV_DIR": str(ctx.folder)}
    try:
        out = subprocess.run(["sh", script, "token", user], env=env, capture_output=True, text=True, timeout=120)
    except subprocess.TimeoutExpired:
        raise common.SeedError("`feeds-env.sh token %s` did not answer within 120 seconds" % user) from None
    token = out.stdout.strip()
    if out.returncode != 0 or not token:
        raise common.SeedError("no token for %s: feeds-env.sh exited %d (%s); is the copy %s up?" % (user, out.returncode, out.stderr.strip()[:200], ctx.project))
    return token


def author_of(seed, i):
    return common.item_rng(seed, "mastodon", i, "who").choices(AUTHORS, weights=(40, 35, 25))[0]


def age_seconds(seed, i, days):
    """How long before `now` post `i` is dated: from one hour to `days` days, more of them recent."""
    u = common.item_rng(seed, "mastodon", i, "age").random() ** 1.3
    return int(3600 + (days * 86400 - 3600) * u)


def iso(ts):
    return time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime(ts))


def text_of(seed, i):
    r = common.item_rng(seed, "mastodon", i)
    tag = " #%s" % textgen.word(r) if r.random() < 0.3 else ""
    return "%s%s (post %d)" % (textgen.paragraph(r, r.randint(1, 3)), tag, i)


class Bases:
    """The base pictures, made when first used (a gradient of WIDTH x HEIGHT takes a moment in Python)."""

    def __init__(self):
        self.rows, self.lock = {}, threading.Lock()

    def __getitem__(self, k):
        with self.lock:
            if k not in self.rows:
                self.rows[k] = textgen.base_rows(WIDTH, HEIGHT, (k * 43) % 256)
            return self.rows[k]


def picture(seed, bases, i):
    r = common.item_rng(seed, "mastodon", i, "picture")
    return textgen.png(WIDTH, HEIGHT, bases[i % BASES], r.randbytes(r.randint(120_000, 700_000)))


def multipart(fields, filename, data):
    boundary = "----shalememseed%08x" % zlib.crc32(filename.encode())
    parts = [("--%s\r\nContent-Disposition: form-data; name=\"%s\"\r\n\r\n%s\r\n" % (boundary, k, v)).encode() for k, v in fields.items()]
    parts.append(("--%s\r\nContent-Disposition: form-data; name=\"file\"; filename=\"%s\"\r\nContent-Type: image/png\r\n\r\n" % (boundary, filename)).encode() + data + b"\r\n")
    parts.append(("--%s--\r\n" % boundary).encode())
    return b"".join(parts), "multipart/form-data; boundary=" + boundary


def upload(ctx, http, bases, i, alt):
    body, ctype = multipart({"description": alt}, "mem-%d.png" % i, picture(ctx.seed, bases, i))
    media = http.need((200, 202), "POST", "/api/v2/media", raw=body, ctype=ctype, replay=False)
    ready = [bool(media.get("url"))]

    def processed():
        if not ready[0]:
            status, now = http.request("GET", "/api/v1/media/" + media["id"])
            ready[0] = status == 200 and bool(now.get("url"))
        return ready[0]

    common.wait_for(processed, "the server processing picture %d" % i, ctx.media_wait, ctx.sleep, every=1)
    return media["id"]


def make_post(ctx, https, bases, i):
    who = author_of(ctx.seed, i)
    http = https[who]
    body = {"status": text_of(ctx.seed, i), "visibility": "public", "language": "en"}
    if i % 3 == 2:
        body["media_ids"] = [upload(ctx, http, bases, i, "An invented picture, number %d" % i)]
    if not ctx.no_backdate:
        body["scheduled_at"] = iso(int(ctx.now.timestamp()) - age_seconds(ctx.seed, i, ctx.days))
    made = http.need((200,), "POST", "/api/v1/statuses", body, replay=False)
    if "params" in made or "content" not in made:
        raise common.SeedError("the server made a scheduled status, not a post (is backdating off? GTS_INSTANCE_ALLOW_BACKDATING_STATUSES); use --no-backdate to seed without past dates")
    if not ctx.no_backdate and not backdated(made, body["scheduled_at"]):
        raise common.SeedError("the server did not backdate post %d (created_at %s, asked %s): the dates would all be the time of the seeding. Use --no-backdate to seed that way" % (i, made.get("created_at"), body["scheduled_at"]))


def backdated(made, asked):
    return str(made.get("created_at", ""))[:10] == asked[:10]


def statuses_of(http, account_id):
    """{post number: has a picture} of the numbered posts of one author, newest first, page by page."""
    found, max_id = {}, None
    while True:
        params = {"limit": 40, "exclude_replies": "true", "exclude_reblogs": "true"}
        if max_id:
            params["max_id"] = max_id
        status, rows = http.request("GET", "/api/v1/accounts/%s/statuses" % account_id, params=params)
        if status != 200 or not isinstance(rows, list):
            raise common.SeedError("listing the posts of %s answered %d%s" % (account_id, status, common.reason_of(rows)))
        for row in rows:
            m = MARK.search(unescape(re.sub(r"<[^>]+>", "", row.get("content", ""))))
            if m:
                found[int(m.group(1))] = bool(row.get("media_attachments"))
        if not rows:
            return found
        max_id = rows[-1]["id"]


def home_count(http):
    """What anna sees in her home timeline, as far as the server pages it (an extra number, not the one that decides)."""
    n, max_id = 0, None
    while True:
        status, rows = http.request("GET", "/api/v1/timelines/home", params={"limit": 40, **({"max_id": max_id} if max_id else {})})
        if status != 200 or not isinstance(rows, list) or not rows:
            return n
        n += sum(1 for r in rows if MARK.search(re.sub(r"<[^>]+>", "", r.get("content", ""))))
        max_id = rows[-1]["id"]


def run(ctx):
    base = common.check_address(ctx.url, "mastodon")
    cafile = ctx.folder / "certs" / "ca.crt"
    if not cafile.exists():
        raise common.SeedError("no %s: --dir must be the data folder of the copy (SHALE_FEEDS_ENV_DIR) after `up`" % cafile)
    if not ctx.no_backdate and ctx.now.timestamp() > time.time() - 600:
        raise common.UsageError("--now must be at least ten minutes in the past of this computer's clock: a post dated later would be a scheduled status")
    if ctx.days > 360:
        raise common.UsageError("--days above 360 would be pruned by Shale's post index (KEEP_DAYS = 365)")
    tokens = {u: get_token(ctx, u) for u in AUTHORS + ["anna"]}
    https = {u: common.Http(base, cafile, {"Authorization": "Bearer " + t}, sleep=ctx.sleep, timeout=60) for u, t in tokens.items()}
    ids = {u: https[u].need((200,), "GET", "/api/v1/accounts/verify_credentials")["id"] for u in AUTHORS}
    have = {}
    for u in AUTHORS:
        have.update(statuses_of(https[u], ids[u]))
    total = ctx.counts["posts"]
    todo = [i for i in range(total) if i not in have]
    progress = common.Progress("mastodon posts", total, total - len(todo))
    bases = Bases()
    partial = False
    try:
        common.run_parallel(todo, lambda i: make_post(ctx, https, bases, i), ctx.workers, ctx.budget, progress)
    except common.Partial:
        partial = True
    per, with_picture = {}, 0
    seen = {}
    for u in AUTHORS:
        mine = statuses_of(https[u], ids[u])
        per[u] = len(mine)
        with_picture += sum(mine.values())
        seen.update(mine)
    return {"posts": len(seen)}, {"posts_per_author": per, "with_picture": with_picture, "home_timeline_seen": home_count(https["anna"]), "backdated": not ctx.no_backdate}, partial
