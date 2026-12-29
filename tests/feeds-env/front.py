#!/usr/bin/env python3
"""The Mastodon front of the feeds test stack (DEV-179, DEV-180, #1350).

Every request goes unchanged to GoToSocial (only the hop-by-hop headers and Accept-Encoding differ). The front fills
a gap only through an entry of gaps.json: each entry has one handler here, and a handler is used only while its entry
is in the file. `check_gaps` refuses to start (and `--check` exits 1) when an entry has no handler or a handler has no entry.
Python standard library only.
"""
import argparse
import base64
import hashlib
import http.client
import http.server
import json
import os
import re
import sys
import threading
import time
import urllib.parse

HERE = os.path.dirname(os.path.abspath(__file__))
HOP_BY_HOP = {"connection", "keep-alive", "proxy-authenticate", "proxy-authorization", "te", "trailers", "transfer-encoding", "upgrade", "content-length", "accept-encoding"}
CROCKFORD = "0123456789ABCDEFGHJKMNPQRSTVWXYZ"
KEY_SECONDS = 3600


class GapError(Exception):
    """gaps.json and the handlers of the front do not hold the same ids."""


def load_gaps(path):
    with open(path, encoding="utf-8") as f:
        data = json.load(f)
    gaps = {}
    for g in data.get("gaps", []):
        for field in ("id", "title", "kind", "feature", "catches", "evidence", "checked_by", "clip"):
            if not g.get(field):
                raise GapError("the entry %r of gaps.json has no %s" % (g.get("id"), field))
        if g["id"] in gaps:
            raise GapError("the id %s is twice in gaps.json" % g["id"])
        gaps[g["id"]] = g
    return gaps


def check_gaps(gaps, handlers):
    """Refuse an entry without a handler and a handler without an entry."""
    missing = sorted(set(gaps) - set(handlers))
    extra = sorted(set(handlers) - set(gaps))
    if missing:
        raise GapError("in gaps.json but no handler in the front: " + ", ".join(missing))
    if extra:
        raise GapError("a handler in the front but not in gaps.json: " + ", ".join(extra))


# ---------------------------------------------------------------- state kept in files

class Store:
    """Small JSON files in the state folder, written whole and renamed (no half-written file)."""

    def __init__(self, folder):
        self.folder = folder
        self.lock = threading.RLock()
        os.makedirs(folder, exist_ok=True)

    def read(self, name, default):
        try:
            with open(os.path.join(self.folder, name), encoding="utf-8") as f:
                return json.load(f)
        except (OSError, ValueError):
            return default

    def write(self, name, value):
        path = os.path.join(self.folder, name)
        tmp = "%s.%d.tmp" % (path, threading.get_ident())
        with open(tmp, "w", encoding="utf-8") as f:
            json.dump(value, f, indent=1, sort_keys=True)
        os.replace(tmp, path)


def ulid_millis(ulid):
    n = 0
    for c in ulid[:10].upper():
        n = n * 32 + CROCKFORD.index(c)
    return n


class IdMap:
    """Notification ids as numbers (gap notification-ids): the milliseconds of the ULID times 16, the next free one if taken."""

    def __init__(self, store):
        self.store = store

    def number(self, ulid):
        with self.store.lock:
            m = self.store.read("ids.json", {})
            if ulid not in m:
                try:
                    n = ulid_millis(ulid) * 16
                except ValueError:
                    return ulid
                taken = set(m.values())
                while n in taken:
                    n += 1
                m[ulid] = n
                self.store.write("ids.json", m)
            return str(m[ulid])

    def ulid(self, number):
        m = self.store.read("ids.json", {})
        for k, v in m.items():
            if str(v) == str(number):
                return k
        return number


# ---------------------------------------------------------------- one request through the front

class Req:
    def __init__(self, method, target, headers, body):
        self.method = method
        u = urllib.parse.urlsplit(target)
        self.path = u.path
        self.query = urllib.parse.parse_qsl(u.query, keep_blank_values=True)
        self.headers = headers  # a list of (name, value)
        self.body = body

    def header(self, name):
        for k, v in self.headers:
            if k.lower() == name.lower():
                return v
        return None

    def target(self):
        q = urllib.parse.urlencode(self.query)
        return self.path + ("?" + q if q else "")

    def json_body(self):
        ct = (self.header("Content-Type") or "").lower()
        if self.body and ct.startswith("application/json"):
            try:
                return json.loads(self.body)
            except ValueError:
                return None
        return None

    def set_json_body(self, value):
        self.body = json.dumps(value).encode()


class Resp:
    def __init__(self, status, headers, body):
        self.status = status
        self.headers = headers
        self.body = body

    def json(self):
        ct = ""
        for k, v in self.headers:
            if k.lower() == "content-type":
                ct = v.lower()
        if not ct.startswith("application/json"):
            return None
        try:
            return json.loads(self.body)
        except ValueError:
            return None

    def set_json(self, value):
        self.body = json.dumps(value).encode()


def is_status(d):
    return isinstance(d, dict) and all(k in d for k in ("id", "account", "content", "created_at"))


def walk_statuses(node, fn):
    """Call fn on every status inside an answer (the quote that fn adds is not walked)."""
    if isinstance(node, list):
        for x in node:
            walk_statuses(x, fn)
    elif isinstance(node, dict):
        if is_status(node):
            fn(node)
        for k, v in list(node.items()):
            if k != "quote":
                walk_statuses(v, fn)


class Ctx:
    """What a handler may use: the stores, and a read of a status through the same login."""

    def __init__(self, front, req):
        self.front = front
        self.req = req
        self.token = (req.header("Authorization") or "")
        self.cache = {}

    def get_json(self, path):
        if path in self.cache:
            return self.cache[path]
        # GoToSocial answers a request without a User-Agent with 418
        headers = [("Accept", "application/json"), ("User-Agent", "shale-feeds-front")]
        if self.token:
            headers.append(("Authorization", self.token))
        resp = self.front.forward(Req("GET", path, headers, b""))
        value = resp.json() if resp.status == 200 else None
        self.cache[path] = value
        return value

    def me(self):
        v = self.get_json("/api/v1/accounts/verify_credentials")
        return v.get("id") if isinstance(v, dict) else None


# ---------------------------------------------------------------- the handlers, one per entry of gaps.json

def overlay(front):
    return front.store.read("overlay.json", {})


class Handler:
    """A gap. `before` may change the request or answer it (return a Resp); `after` changes the answer."""

    def before(self, ctx, req):
        return None

    def after(self, ctx, req, resp):
        pass


class NotificationIds(Handler):
    def before(self, ctx, req):
        ids = ctx.front.ids
        if req.method == "GET" and req.path == "/api/v1/notifications":
            req.query = [(k, ids.ulid(v)) if k in ("max_id", "min_id", "since_id") else (k, v) for k, v in req.query]
        if req.method == "POST" and req.path == "/api/v1/markers":
            body = req.json_body()
            if isinstance(body, dict) and isinstance(body.get("notifications"), dict) and body["notifications"].get("last_read_id"):
                body["notifications"]["last_read_id"] = ids.ulid(body["notifications"]["last_read_id"])
                req.set_json_body(body)
        return None

    def after(self, ctx, req, resp):
        ids = ctx.front.ids
        if resp.status != 200:
            return
        if req.method == "GET" and req.path == "/api/v1/notifications":
            data = resp.json()
            if isinstance(data, list):
                for n in data:
                    if isinstance(n, dict) and n.get("id"):
                        n["id"] = ids.number(n["id"])
                resp.set_json(data)
        if req.path == "/api/v1/markers":
            data = resp.json()
            if isinstance(data, dict) and isinstance(data.get("notifications"), dict) and data["notifications"].get("last_read_id"):
                data["notifications"]["last_read_id"] = ids.number(data["notifications"]["last_read_id"])
                resp.set_json(data)


class QuotePostsRead(Handler):
    def after(self, ctx, req, resp):
        quotes = overlay(ctx.front).get("quotes", {})
        data = resp.json()
        if resp.status != 200 or data is None or not quotes:
            return

        def add(status):
            qid = quotes.get(status["id"])
            if not qid or "quote" in status:
                return
            quoted = ctx.get_json("/api/v1/statuses/" + urllib.parse.quote(qid, safe=""))
            if is_status(quoted):
                status["quote"] = {"state": "accepted", "quoted_status": quoted}

        walk_statuses(data, add)
        resp.set_json(data)


class QuotePostsWrite(Handler):
    def before(self, ctx, req):
        if req.method == "POST" and req.path == "/api/v1/statuses":
            body = req.json_body()
            if isinstance(body, dict) and body.get("quoted_status_id"):
                req.quote_of = str(body.pop("quoted_status_id"))
                req.set_json_body(body)
        return None

    def after(self, ctx, req, resp):
        qid = getattr(req, "quote_of", None)
        data = resp.json()
        if qid and resp.status == 200 and is_status(data):
            with ctx.front.store.lock:
                ov = overlay(ctx.front)
                ov.setdefault("quotes", {})[data["id"]] = qid
                ctx.front.store.write("overlay.json", ov)


class QuoteNotifications(Handler):
    def after(self, ctx, req, resp):
        quotes = overlay(ctx.front).get("quotes", {})
        data = resp.json()
        if req.method != "GET" or req.path != "/api/v1/notifications" or resp.status != 200 or not isinstance(data, list) or not quotes:
            return
        me = ctx.me()
        for n in data:
            st = n.get("status") if isinstance(n, dict) else None
            qid = quotes.get(st.get("id")) if is_status(st) else None
            if not qid or n.get("type") not in ("status", "mention"):
                continue
            quoted = ctx.get_json("/api/v1/statuses/" + urllib.parse.quote(qid, safe=""))
            if is_status(quoted) and quoted["account"].get("id") == me:
                n["type"] = "quote"
        resp.set_json(data)


class InstanceApiVersions(Handler):
    def after(self, ctx, req, resp):
        data = resp.json()
        if req.method == "GET" and req.path == "/api/v2/instance" and resp.status == 200 and isinstance(data, dict):
            data["api_versions"] = {"mastodon": 7}
            resp.set_json(data)


class RetryKey(Handler):
    def slot(self, req):
        key = req.header("Idempotency-Key")
        if req.method != "POST" or req.path != "/api/v1/statuses" or not key:
            return None
        return hashlib.sha256(((req.header("Authorization") or "") + "\n" + key).encode()).hexdigest()

    def before(self, ctx, req):
        slot = self.slot(req)
        if not slot:
            return None
        got = ctx.front.store.read("keys.json", {}).get(slot)
        if got and time.time() - got["at"] < KEY_SECONDS:
            return Resp(got["status"], [("Content-Type", "application/json; charset=utf-8")], base64.b64decode(got["body"]))
        req.key_slot = slot
        return None

    def after(self, ctx, req, resp):
        slot = getattr(req, "key_slot", None)
        if slot and resp.status == 200:
            with ctx.front.store.lock:
                keys = {k: v for k, v in ctx.front.store.read("keys.json", {}).items() if time.time() - v["at"] < KEY_SECONDS}
                keys[slot] = {"at": time.time(), "status": resp.status, "body": base64.b64encode(resp.body).decode()}
                ctx.front.store.write("keys.json", keys)


class LinkCards(Handler):
    def after(self, ctx, req, resp):
        cards = overlay(ctx.front).get("cards", {})
        data = resp.json()
        if resp.status != 200 or data is None or not cards:
            return

        def add(status):
            card = cards.get(status["id"])
            if card and not status.get("card"):
                status["card"] = {"type": "link", "image": None, "provider_name": "", "author_name": "", **card}

        walk_statuses(data, add)
        resp.set_json(data)


# the order matters: what a send remembers is in place before a later handler reads it
HANDLERS = {
    "quote-posts-write": QuotePostsWrite,
    "quote-posts-read": QuotePostsRead,
    "notification-ids": NotificationIds,
    "quote-notifications": QuoteNotifications,
    "instance-api-versions": InstanceApiVersions,
    "retry-key": RetryKey,
    "link-cards": LinkCards,
}


# ---------------------------------------------------------------- the front

class Front:
    def __init__(self, upstream, gaps, state_dir, handlers=None):
        handlers = HANDLERS if handlers is None else handlers
        check_gaps(gaps, handlers)
        self.upstream = upstream  # (host, port)
        self.gaps = gaps
        # an answer is made only through an entry: the handlers in use are the ones the file names
        self.active = [(gid, handlers[gid]()) for gid in handlers if gid in gaps]
        self.store = Store(state_dir)
        self.ids = IdMap(self.store)

    def forward(self, req):
        conn = http.client.HTTPConnection(self.upstream[0], self.upstream[1], timeout=120)
        try:
            headers = {}
            for k, v in req.headers:
                if k.lower() not in HOP_BY_HOP:
                    headers[k] = v
            headers["Accept-Encoding"] = "identity"
            conn.request(req.method, req.target(), body=req.body if req.body else None, headers=headers)
            r = conn.getresponse()
            body = r.read()
            hs = [(k, v) for k, v in r.getheaders() if k.lower() not in HOP_BY_HOP]
            return Resp(r.status, hs, body)
        finally:
            conn.close()

    def handle(self, req):
        ctx = Ctx(self, req)
        for _gid, h in self.active:
            early = h.before(ctx, req)
            if early is not None:
                return early
        resp = self.forward(req)
        if resp.json() is not None:
            for _gid, h in self.active:
                h.after(ctx, req, resp)
        return resp


def make_handler(front):
    class H(http.server.BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"
        server_version = "feeds-front"

        def log_message(self, fmt, *args):
            sys.stderr.write("front %s\n" % (fmt % args))

        def read_body(self):
            if "chunked" in (self.headers.get("Transfer-Encoding") or "").lower():
                out = b""
                while True:
                    n = int(self.rfile.readline().split(b";")[0].strip() or b"0", 16)
                    if n == 0:
                        self.rfile.readline()
                        return out
                    out += self.rfile.read(n)
                    self.rfile.readline()
            n = int(self.headers.get("Content-Length") or 0)
            return self.rfile.read(n) if n else b""

        def run(self):
            req = Req(self.command, self.path, [(k, v) for k, v in self.headers.items()], self.read_body())
            try:
                resp = front.handle(req)
            except Exception as e:  # a failure of the front is a 502 the test can see, not a silent pass
                msg = ("the front failed: %s" % e).encode()
                self.send_response(502)
                self.send_header("Content-Length", str(len(msg)))
                self.end_headers()
                self.wfile.write(msg)
                return
            self.send_response(resp.status)
            for k, v in resp.headers:
                self.send_header(k, v)
            self.send_header("Content-Length", str(len(resp.body)))
            self.end_headers()
            if self.command != "HEAD":
                self.wfile.write(resp.body)

        do_GET = do_POST = do_PUT = do_DELETE = do_PATCH = do_HEAD = do_OPTIONS = run

    return H


def serve_plain(front, host, port):
    srv = http.server.ThreadingHTTPServer((host, port), make_handler(front))
    srv.daemon_threads = True
    return srv


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--gaps", default=os.path.join(HERE, "gaps.json"))
    p.add_argument("--check", action="store_true", help="only check that gaps.json and the handlers agree")
    p.add_argument("--upstream", default="127.0.0.1:8080")
    p.add_argument("--state", default="state")
    p.add_argument("--listen", default="127.0.0.1:0")
    a = p.parse_args(argv)
    try:
        gaps = load_gaps(a.gaps)
        check_gaps(gaps, HANDLERS)
    except (GapError, OSError, ValueError) as e:
        sys.stderr.write("feeds front: %s\n" % e)
        return 1
    if a.check:
        print("ok: %d gaps" % len(gaps))
        return 0
    uh, up = a.upstream.rsplit(":", 1)
    lh, lp = a.listen.rsplit(":", 1)
    srv = serve_plain(Front((uh, int(up)), gaps, a.state), lh, int(lp))
    print("listening on %s:%d" % srv.server_address, flush=True)
    srv.serve_forever()
    return 0


if __name__ == "__main__":
    sys.exit(main())
