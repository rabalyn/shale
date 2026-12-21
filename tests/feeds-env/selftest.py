#!/usr/bin/env python3
"""Self-test of the feeds stack's Python parts (run by tests/feeds_env_script.rs with `python3 -I`): front.py against a stand-in
upstream and bsky.py in the process. No container, no network but 127.0.0.1, no wall clock. Usage: selftest.py front|fills|gaps|bsky|seed.
Each part prints `ok <name>` per check and exits 1 on the first failure."""
import http.client
import http.server
import json
import os
import subprocess
import sys
import tempfile
import threading

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import bsky  # noqa: E402
import front  # noqa: E402
import seed  # noqa: E402

ULID_A, ULID_B = "01HZZZZZZZ0000000000000001", "01J0000000000000000000000A"
ME = "ACCT1"


def ok(name):
    print("ok", name, flush=True)


def check(cond, what):
    if not cond:
        print("FAILED:", what, flush=True)
        sys.exit(1)


def status(sid, acct, content="<p>x</p>"):
    return {"id": sid, "created_at": "2026-11-01T10:00:00.000Z", "content": content, "account": {"id": acct, "acct": "u" + acct}}


class StandIn:
    """A server that stands for GoToSocial: it records every request and answers from a table."""

    def __init__(self):
        self.seen = []
        self.routes = {}
        me = self

        class H(http.server.BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, *a):
                pass

            def run(self):
                n = int(self.headers.get("Content-Length") or 0)
                body = self.rfile.read(n) if n else b""
                me.seen.append((self.command, self.path, dict(self.headers.items()), body))
                path = self.path.split("?")[0]
                status_, ctype, out = me.routes.get((self.command, path), (404, "application/json", b'{"error":"nope"}'))
                self.send_response(status_)
                self.send_header("Content-Type", ctype)
                self.send_header("X-Stand-In", "yes")
                self.send_header("Content-Length", str(len(out)))
                self.end_headers()
                self.wfile.write(out)

            do_GET = do_POST = do_PUT = do_DELETE = run

        self.srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
        threading.Thread(target=self.srv.serve_forever, daemon=True).start()

    def json(self, method, path, value, status_=200):
        self.routes[(method, path)] = (status_, "application/json; charset=utf-8", json.dumps(value).encode())


def start_front(stand, gaps_path=None, state=None):
    gaps = front.load_gaps(gaps_path or os.path.join(HERE, "gaps.json"))
    f = front.Front(("127.0.0.1", stand.srv.server_address[1]), gaps, state or tempfile.mkdtemp())
    srv = front.serve_plain(f, "127.0.0.1", 0)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    return f, srv


def last(stand, method, path):
    """The newest request of this method whose path starts with `path`."""
    return [s for s in stand.seen if s[0] == method and s[1].startswith(path)][-1]


def call(srv, method, target, body=None, headers=None):
    c = http.client.HTTPConnection("127.0.0.1", srv.server_address[1], timeout=30)
    h = dict(headers or {})
    data = body
    if isinstance(body, (dict, list)):
        data = json.dumps(body).encode()
        h.setdefault("Content-Type", "application/json")
    c.request(method, target, body=data, headers=h)
    r = c.getresponse()
    out = r.read()
    c.close()
    return r.status, dict((k.lower(), v) for k, v in r.getheaders()), out


def part_front():
    stand = StandIn()
    f, srv = start_front(stand)
    # a request no gap catches is passed on unchanged, and so is the answer
    stand.routes[("POST", "/api/v1/lists")] = (201, "application/json", b'{"id":"L1",  "title":"Friends"}')
    body = b'{"title":"Friends","x":[1,2,3]}'
    st, hs, out = call(srv, "POST", "/api/v1/lists?a=1&b=%C3%BC", body, {"Authorization": "Bearer tok", "X-Custom": "c1", "Content-Type": "application/json"})
    m, path, seen_h, seen_body = stand.seen[-1]
    check((m, path, seen_body) == ("POST", "/api/v1/lists?a=1&b=%C3%BC", body), "method, path, query and body reach GoToSocial unchanged")
    check(seen_h.get("Authorization") == "Bearer tok" and seen_h.get("X-Custom") == "c1", "headers reach GoToSocial")
    check((st, out, hs.get("x-stand-in")) == (201, b'{"id":"L1",  "title":"Friends"}', "yes"), "the answer comes back byte for byte")
    ok("front passes a request and its answer unchanged")
    # a file (not JSON) too
    stand.routes[("GET", "/fileserver/a.png")] = (200, "image/png", b"\x89PNG-bytes")
    st, hs, out = call(srv, "GET", "/fileserver/a.png")
    check((st, out, hs["content-type"]) == (200, b"\x89PNG-bytes", "image/png"), "a picture passes unchanged")
    ok("front passes a file unchanged")
    # an error of GoToSocial is not hidden
    st, _, out = call(srv, "GET", "/api/v1/nothing")
    check(st == 404 and b"nope" in out, "an error answer passes")
    ok("front passes an error")
    srv.shutdown()


def part_fills():
    stand = StandIn()
    state = tempfile.mkdtemp()
    f, srv = start_front(stand, state=state)
    auth = {"Authorization": "Bearer tok"}
    stand.json("GET", "/api/v1/accounts/verify_credentials", {"id": ME, "acct": "anna"})
    # instance-api-versions
    stand.json("GET", "/api/v2/instance", {"domain": "social.shale.test", "configuration": {}})
    _, _, out = call(srv, "GET", "/api/v2/instance", headers=auth)
    inst = json.loads(out)
    check(inst["api_versions"] == {"mastodon": 7} and inst["domain"] == "social.shale.test", "instance gets api_versions")
    ok("instance-api-versions")
    # quote-posts-write, quote-posts-read, link-cards
    stand.json("POST", "/api/v1/statuses", status("S9", ME, "<p>new</p>"))
    stand.json("GET", "/api/v1/statuses/S1", status("S1", "OTHER"))
    stand.json("GET", "/api/v1/statuses/S2", status("S2", ME))
    st, _, out = call(srv, "POST", "/api/v1/statuses", {"status": "new", "quoted_status_id": "S1", "visibility": "direct"}, auth)
    sent = json.loads(last(stand, "POST", "/api/v1/statuses")[3])
    check("quoted_status_id" not in sent and sent["status"] == "new" and sent["visibility"] == "direct", "the quote field is taken out of the request")
    answer = json.loads(out)
    check(answer["quote"]["quoted_status"]["id"] == "S1" and answer["quote"]["state"] == "accepted", "the answer of a quote post has the quote")
    ok("quote-posts-write")
    stand.json("GET", "/api/v1/timelines/home", [status("S9", ME, "<p>new</p>"), status("S3", "OTHER")])
    _, _, out = call(srv, "GET", "/api/v1/timelines/home?limit=20", headers=auth)
    tl = json.loads(out)
    check(tl[0]["quote"]["quoted_status"]["id"] == "S1" and "quote" not in tl[1], "a timeline shows the quote of the remembered post only")
    ok("quote-posts-read")
    looked_up = last(stand, "GET", "/api/v1/statuses/S1")[2]
    check({k.lower(): v for k, v in looked_up.items()}.get("user-agent"), "the front's own look-ups name a program (GoToSocial refuses them otherwise)")
    ov = f.store.read("overlay.json", {})
    ov["cards"] = {"S3": {"url": "https://example.test/page", "title": "A page", "description": "About a page"}}
    f.store.write("overlay.json", ov)
    _, _, out = call(srv, "GET", "/api/v1/timelines/home?limit=20", headers=auth)
    tl = json.loads(out)
    check(tl[1]["card"]["title"] == "A page" and "card" not in tl[0], "a card is added to the named post only")
    ok("link-cards")
    # notification-ids and quote-notifications
    n1 = {"id": ULID_A, "type": "favourite", "created_at": "2026-11-01T10:00:00.000Z", "account": {"id": "B"}, "status": status("S2", ME)}
    n2 = {"id": ULID_B, "type": "status", "created_at": "2026-11-01T11:00:00.000Z", "account": {"id": "OTHER"}, "status": status("S9", "OTHER")}
    stand.json("GET", "/api/v1/notifications", [n2, n1])
    _, _, out = call(srv, "GET", "/api/v1/notifications?limit=20", headers=auth)
    ns = json.loads(out)
    check(ns[0]["id"].isdigit() and ns[1]["id"].isdigit() and int(ns[0]["id"]) > int(ns[1]["id"]), "notification ids are numbers and keep their order")
    # S9 quotes S1 of OTHER (not me): stays "status"; make S9 quote one of mine
    check(ns[0]["type"] == "status", "a post that quotes someone else's post stays a status notification")
    ov = f.store.read("overlay.json", {})
    ov["quotes"]["S9"] = "S2"
    f.store.write("overlay.json", ov)
    _, _, out = call(srv, "GET", "/api/v1/notifications?limit=20", headers=auth)
    ns = json.loads(out)
    check(ns[0]["type"] == "quote" and ns[1]["type"] == "favourite", "a post that quotes my post turns its notification into a quote")
    ok("quote-notifications")
    call(srv, "GET", "/api/v1/notifications?limit=40&min_id=" + ns[1]["id"] + "&max_id=" + ns[0]["id"], headers=auth)
    seen_path = last(stand, "GET", "/api/v1/notifications")[1]
    check("min_id=" + ULID_A in seen_path and "max_id=" + ULID_B in seen_path, "numbers in max_id and min_id go back to GoToSocial's ids")
    stand.json("POST", "/api/v1/markers", {"notifications": {"last_read_id": ULID_B, "version": 1, "updated_at": "x"}})
    stand.json("GET", "/api/v1/markers", {"notifications": {"last_read_id": ULID_B, "version": 1, "updated_at": "x"}})
    _, _, out = call(srv, "POST", "/api/v1/markers", {"notifications": {"last_read_id": ns[0]["id"]}}, auth)
    check(json.loads(last(stand, "POST", "/api/v1/markers")[3])["notifications"]["last_read_id"] == ULID_B, "the marker goes on with GoToSocial's id")
    check(json.loads(out)["notifications"]["last_read_id"] == ns[0]["id"], "and comes back as a number")
    _, _, out = call(srv, "GET", "/api/v1/markers?timeline%5B%5D=notifications", headers=auth)
    check(json.loads(out)["notifications"]["last_read_id"] == ns[0]["id"], "the marker is read as a number")
    ok("notification-ids")
    # retry-key
    count = len([s for s in stand.seen if s[0] == "POST" and s[1] == "/api/v1/statuses"])
    first = call(srv, "POST", "/api/v1/statuses", {"status": "once"}, {**auth, "Idempotency-Key": "k1"})
    second = call(srv, "POST", "/api/v1/statuses", {"status": "once"}, {**auth, "Idempotency-Key": "k1"})
    other = call(srv, "POST", "/api/v1/statuses", {"status": "once"}, {**auth, "Idempotency-Key": "k2"})
    after = len([s for s in stand.seen if s[0] == "POST" and s[1] == "/api/v1/statuses"])
    check(after - count == 2 and first[2] == second[2] and other[0] == 200, "the same key posts once")
    ok("retry-key")
    srv.shutdown()


def part_gaps():
    stand = StandIn()
    tmp = tempfile.mkdtemp()
    full = json.load(open(os.path.join(HERE, "gaps.json")))
    # only the listed gaps are filled
    only = {**full, "gaps": [g for g in full["gaps"] if g["id"] == "instance-api-versions"]}
    path = os.path.join(tmp, "one.json")
    json.dump(only, open(path, "w"))
    try:
        front.Front(("127.0.0.1", 1), front.load_gaps(path), tmp)
        check(False, "a front with a gap list that lacks handlers' entries must refuse")
    except front.GapError:
        pass
    ok("the front refuses a handler without an entry")
    # an entry without a handler
    extra = {**full, "gaps": full["gaps"] + [{**full["gaps"][0], "id": "invented-gap"}]}
    path2 = os.path.join(tmp, "extra.json")
    json.dump(extra, open(path2, "w"))
    for p, why in ((path, "missing entries"), (path2, "an entry without a handler")):
        r = subprocess.run([sys.executable, "-I", os.path.join(HERE, "front.py"), "--check", "--gaps", p], capture_output=True, text=True)
        check(r.returncode == 1 and "feeds front:" in r.stderr, "front.py --check refuses " + why)
    ok("front.py --check refuses a gap list that does not match the handlers")
    # with a handler set that has just that one handler the other gaps do nothing
    f = front.Front(("127.0.0.1", stand.srv.server_address[1]), front.load_gaps(path), os.path.join(tmp, "s"), handlers={"instance-api-versions": front.InstanceApiVersions})
    srv = front.serve_plain(f, "127.0.0.1", 0)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    stand.json("POST", "/api/v1/statuses", status("S9", ME))
    call(srv, "POST", "/api/v1/statuses", {"status": "x", "quoted_status_id": "S1"})
    check("quoted_status_id" in json.loads(last(stand, "POST", "/api/v1/statuses")[3]), "a gap that is not listed does not act")
    ok("an entry that is not listed does not act")
    srv.shutdown()
    r = subprocess.run([sys.executable, "-I", os.path.join(HERE, "front.py"), "--check"], capture_output=True, text=True)
    check(r.returncode == 0 and "ok: 7 gaps" in r.stdout, "the real gaps.json and the handlers agree")
    ok("gaps.json and the handlers agree")


def X(b, method, nsid, who=None, body=None, q="", host="bsky.shale.test", raw=None, ctype="application/json"):
    headers = {"authorization": "Bearer " + who} if who else {}
    headers["content-type"] = ctype
    data = raw if raw is not None else (json.dumps(body).encode() if body is not None else b"")
    st, _, out = bsky.respond(b, host, method, "/xrpc/" + nsid + (("?" + q) if q else ""), headers, data)
    return st, (json.loads(out) if out[:1] in (b"{", b"[") else out)


def part_bsky():
    tmp = tempfile.mkdtemp()
    b = bsky.Bsky(tmp)
    st, s = X(b, "POST", "com.atproto.server.createSession", body={"identifier": "anna.bsky.shale.test", "password": "wrong"})
    check(st == 401, "a wrong app password is refused")
    st, s = X(b, "POST", "com.atproto.server.createSession", body={"identifier": "anna.bsky.shale.test", "password": bsky.APP_PASSWORD})
    check(st == 200 and s["didDoc"]["service"][0]["id"] == "#atproto_pds" and s["didDoc"]["service"][0]["serviceEndpoint"] == bsky.PDS, "sign-in answers with the DID document that names the server")
    me, tok = s["did"], s["accessJwt"]
    ok("createSession")
    st, tl = X(b, "GET", "app.bsky.feed.getTimeline", tok, q="limit=30")
    check(st == 200 and len(tl["feed"]) > 5 and any("reason" in i for i in tl["feed"]), "the timeline has posts and a repost")
    target = next(i["post"] for i in tl["feed"] if "ferry" in i["post"]["record"]["text"].lower() and "reason" not in i)
    ok("getTimeline")
    # a like shows its effect and its deletion too
    before = target["likeCount"]
    st, like = X(b, "POST", "com.atproto.repo.createRecord", tok, {"repo": me, "collection": bsky.LIKE, "record": {"$type": bsky.LIKE, "subject": {"uri": target["uri"], "cid": target["cid"]}, "createdAt": "2026-11-01T10:00:00.000Z"}})
    check(st == 200 and like["uri"].startswith("at://" + me + "/app.bsky.feed.like/"), "a like is a record of the account")
    st, got = X(b, "GET", "app.bsky.feed.getPosts", tok, q="uris=" + target["uri"])
    p = got["posts"][0]
    check(p["likeCount"] == before + 1 and p["viewer"]["like"] == like["uri"], "the like is counted and the viewer has its address")
    rkey = like["uri"].rsplit("/", 1)[1]
    st, _ = X(b, "POST", "com.atproto.repo.deleteRecord", tok, {"repo": me, "collection": bsky.LIKE, "rkey": rkey})
    st, got = X(b, "GET", "app.bsky.feed.getPosts", tok, q="uris=" + target["uri"])
    check(got["posts"][0]["likeCount"] == before and "like" not in got["posts"][0]["viewer"], "deleting the like takes the count and the viewer's mark back")
    ok("like and delete the like")
    # a repost
    st, rp = X(b, "POST", "com.atproto.repo.createRecord", tok, {"repo": me, "collection": bsky.REPOST, "record": {"$type": bsky.REPOST, "subject": {"uri": target["uri"], "cid": target["cid"]}, "createdAt": "x"}})
    st, got = X(b, "GET", "app.bsky.feed.getPosts", tok, q="uris=" + target["uri"])
    check(got["posts"][0]["repostCount"] >= 1 and got["posts"][0]["viewer"]["repost"] == rp["uri"], "a repost is counted")
    ok("repost")
    # a post with a retry key (the record key), twice
    st, post = X(b, "POST", "com.atproto.repo.createRecord", tok, {"repo": me, "collection": bsky.POST, "rkey": "keyone00000a", "record": {"$type": bsky.POST, "text": "hello from the test", "createdAt": "2026-11-01T10:00:00.000Z"}})
    st2, _ = X(b, "POST", "com.atproto.repo.createRecord", tok, {"repo": me, "collection": bsky.POST, "rkey": "keyone00000a", "record": {"$type": bsky.POST, "text": "again", "createdAt": "x"}})
    check(st == 200 and st2 == 409, "a second send with the same record key is a conflict")
    st, got = X(b, "GET", "app.bsky.feed.getPosts", tok, q="uris=" + post["uri"])
    check(got["posts"][0]["record"]["text"] == "hello from the test", "the post is read back")
    ok("post and the record key")
    # a reply and a quote of the post, seen in the thread and the counts
    ref = {"uri": post["uri"], "cid": post["cid"]}
    X(b, "POST", "com.atproto.repo.createRecord", tok, {"repo": me, "collection": bsky.POST, "record": {"$type": bsky.POST, "text": "a reply", "createdAt": "x", "reply": {"root": ref, "parent": ref}}})
    st, q = X(b, "POST", "com.atproto.repo.createRecord", tok, {"repo": me, "collection": bsky.POST, "record": {"$type": bsky.POST, "text": "a quote", "createdAt": "x", "embed": {"$type": "app.bsky.embed.record", "record": ref}}})
    st, th = X(b, "GET", "app.bsky.feed.getPostThread", tok, q="uri=" + post["uri"] + "&depth=10&parentHeight=80")
    check(th["thread"]["post"]["replyCount"] == 1 and len(th["thread"]["replies"]) == 1, "the reply is in the thread")
    st, got = X(b, "GET", "app.bsky.feed.getPosts", tok, q="uris=" + q["uri"])
    emb = got["posts"][0]["embed"]
    check(emb["$type"] == "app.bsky.embed.record#view" and emb["record"]["uri"] == post["uri"], "the quote shows the quoted post")
    ok("reply and quote")
    # delete the post
    X(b, "POST", "com.atproto.repo.deleteRecord", tok, {"repo": me, "collection": bsky.POST, "rkey": "keyone00000a"})
    st, got = X(b, "GET", "app.bsky.feed.getPosts", tok, q="uris=" + post["uri"])
    check(got["posts"] == [], "a deleted post is gone")
    ok("delete a post")
    # notifications and updateSeen
    st, ns = X(b, "GET", "app.bsky.notification.listNotifications", tok, q="limit=30")
    reasons = {n["reason"] for n in ns["notifications"]}
    check({"like", "follow", "reply", "quote"} <= reasons and any(not n["isRead"] for n in ns["notifications"]), "notifications of several kinds, unread")
    X(b, "POST", "app.bsky.notification.updateSeen", tok, {"seenAt": "2100-01-01T00:00:00.000Z"})
    st, ns = X(b, "GET", "app.bsky.notification.listNotifications", tok, q="limit=30")
    check(all(n["isRead"] for n in ns["notifications"]), "updateSeen marks them read")
    ok("notifications")
    # a picture blob, a handle, the DID document (plc.directory), the blob of a video through the video service
    png = bsky.media_gen.png(8, 8, 3)
    st, up = X(b, "POST", "com.atproto.repo.uploadBlob", tok, raw=png, ctype="image/png")
    check(st == 200 and up["blob"]["mimeType"] == "image/png", "uploadBlob")
    st, h = X(b, "GET", "com.atproto.identity.resolveHandle", tok, q="handle=tom.bsky.shale.test")
    check(h["did"] == bsky.did_of("tom.bsky.shale.test"), "resolveHandle")
    st, ctype, doc = bsky.respond(b, "plc.directory", "GET", "/" + me, {}, b"")
    d = json.loads(doc)
    check(st == 200 and d["id"] == me and d["service"][0]["serviceEndpoint"] == bsky.PDS, "plc.directory answers with the DID document")
    st, lim = X(b, "GET", "app.bsky.video.getUploadLimits", host="video.bsky.app")
    st, job = X(b, "POST", "app.bsky.video.uploadVideo", raw=b"\x00\x00\x00\x18ftypmp42", q="did=" + me + "&name=video.mp4", host="video.bsky.app", ctype="video/mp4")
    jid = job["jobStatus"]["jobId"]
    st, js = X(b, "GET", "app.bsky.video.getJobStatus", q="jobId=" + jid, host="video.bsky.app")
    cid = js["jobStatus"]["blob"]["ref"]["$link"]
    st, ctype, data = bsky.respond(b, "bsky.shale.test", "GET", "/xrpc/com.atproto.sync.getBlob?did=%s&cid=%s" % (me, cid), {}, b"")
    check(lim["canUpload"] and js["jobStatus"]["state"] == "JOB_STATE_COMPLETED" and data == b"\x00\x00\x00\x18ftypmp42", "the video service and getBlob")
    ok("handle, DID document, blob and video service")
    # the state survives a restart
    again = bsky.Bsky(tmp)
    check(any(r["did"] == me and r["collection"] == bsky.REPOST for r in again.s["records"].values()), "the state is kept in its file")
    ok("state kept in a file")


def part_seed():
    """The seeding runs once, and what an earlier one left half made is not called done."""
    tmp = tempfile.mkdtemp()
    asked = []

    def api(token, method, path, *args, **kw):
        asked.append((method, path))
        return {"id": "1", "statuses_count": 3}

    seed.STATE, seed.api, seed.token_for = tmp, api, lambda user: "tok-" + user
    try:
        seed.seed()
        stopped = ""
    except SystemExit as e:
        stopped = str(e)
    check("reset" in stopped and all(m == "GET" for m, _ in asked), "a half-made seed is refused and nothing is posted (%r, %r)" % (stopped, asked))
    ok("a half-made seed is refused")
    with open(os.path.join(tmp, "seeded-at"), "w") as f:
        f.write("2026-11-16T08:30:00\n")
    asked.clear()
    seed.seed()
    check(asked == [], "a finished seed asks for nothing")
    ok("a finished seed is left alone")


if __name__ == "__main__":
    part = sys.argv[1] if len(sys.argv) > 1 else ""
    parts = {"front": part_front, "fills": part_fills, "gaps": part_gaps, "bsky": part_bsky, "seed": part_seed}
    if part not in parts:
        sys.stderr.write("usage: selftest.py front|fills|gaps|bsky|seed\n")
        sys.exit(2)
    parts[part]()
