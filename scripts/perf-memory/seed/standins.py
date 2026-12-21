"""Small stand-ins of the servers the seeding talks to, for selftest.py (DEV-200): just enough of the Matrix client API, Zammad, Forgejo and the
Mastodon API to count what was made. They listen on 127.0.0.1 on a free port, keep everything in memory, and know nothing of the real servers."""
import json
import re
import threading
import time
import urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


class Stand(ThreadingHTTPServer):
    """A server with a table of (method, path regex) -> handler, a lock around every handler, and a log of the requests."""

    daemon_threads = True

    def __init__(self, routes):
        super().__init__(("127.0.0.1", 0), Handler)
        self.routes, self.lock, self.log = routes, threading.Lock(), []
        self.state = {}
        self.fail_next = []  # statuses to answer before behaving: a failing server

    @property
    def url(self):
        return "http://127.0.0.1:%d" % self.server_address[1]

    def start(self):
        threading.Thread(target=self.serve_forever, daemon=True).start()
        return self

    def stop(self):
        self.shutdown()
        self.server_close()


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def answer(self, status, payload, headers=None):
        blob = json.dumps(payload).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(blob)))
        for k, v in (headers or {}).items():
            self.send_header(k, v)
        self.end_headers()
        self.wfile.write(blob)

    def handle_any(self, method):
        parts = urllib.parse.urlsplit(self.path)
        query = {k: v[0] for k, v in urllib.parse.parse_qs(parts.query).items()}
        length = int(self.headers.get("Content-Length") or 0)
        raw = self.rfile.read(length) if length else b""
        body = {}
        if raw and "json" in (self.headers.get("Content-Type") or ""):
            body = json.loads(raw)
        path = urllib.parse.unquote(parts.path)
        with self.server.lock:
            self.server.log.append((method, path))
            if self.server.fail_next:
                return self.answer(self.server.fail_next.pop(0), {"error": "stand-in failure"}, {"Retry-After": "1"})
            for (m, pattern), fn in self.server.routes.items():
                hit = re.fullmatch(pattern, path)
                if m == method and hit:
                    status, payload = fn(self.server, self.headers, hit.groups(), query, body, raw)
                    return self.answer(status, payload)
        return self.answer(404, {"error": "no route " + path})

    def do_GET(self):
        self.handle_any("GET")

    def do_POST(self):
        self.handle_any("POST")

    def do_PUT(self):
        self.handle_any("PUT")

    def do_PATCH(self):
        self.handle_any("PATCH")


def user_of(headers):
    return (headers.get("Authorization") or "").split("tok-")[-1]


# ---- Matrix ----

def matrix():
    def room(server, key):
        return server.state["rooms"][key]

    def alias(server, h, g, q, b, raw):
        for rid, r in server.state["rooms"].items():
            if r.get("alias") == g[0].split(":")[0]:
                return 200, {"room_id": rid}
        return 404, {"errcode": "M_NOT_FOUND"}

    def create(server, h, g, q, b, raw):
        if any(r.get("alias") == b.get("room_alias_name") for r in server.state["rooms"].values()):
            return 400, {"errcode": "M_ROOM_IN_USE"}
        rid = "!r%d:shale.test" % len(server.state["rooms"])
        server.state["rooms"][rid] = {"alias": b.get("room_alias_name"), "name": b.get("name"), "members": {user_of(h)}, "events": [], "encrypted": False}
        return 200, {"room_id": rid}

    def join(server, h, g, q, b, raw):
        server.state["rooms"][g[0]]["members"].add(user_of(h))
        return 200, {"room_id": g[0]}

    def send(server, h, g, q, b, raw):
        r = server.state["rooms"][g[0]]
        if user_of(h) not in r["members"]:
            return 403, {"errcode": "M_FORBIDDEN"}
        seen = server.state.setdefault("txns", set())
        if (user_of(h), g[1]) not in seen:
            seen.add((user_of(h), g[1]))
            r["events"].append(("m.room.message", b))
        return 200, {"event_id": "$e%d" % len(r["events"])}

    def messages(server, h, g, q, b, raw):
        r = server.state["rooms"][g[0]]
        types = json.loads(q.get("filter", "{}")).get("types")
        evs = [c for t, c in reversed(r["events"]) if not types or t in types]
        lo, n = int(q.get("from", 0)), int(q.get("limit", 10))
        page = evs[lo:lo + n]
        out = {"chunk": [{"content": c} for c in page]}
        if lo + n < len(evs):
            out["end"] = str(lo + n)
        return 200, out

    def joined(server, h, g, q, b, raw):
        return 200, {"joined_rooms": [rid for rid, r in server.state["rooms"].items() if user_of(h) in r["members"]]}

    def name(server, h, g, q, b, raw):
        n = server.state["rooms"][g[0]].get("name")
        return (200, {"name": n}) if n else (404, {})

    def encryption(server, h, g, q, b, raw):
        return (200, {"algorithm": "m.megolm.v1.aes-sha2"}) if server.state["rooms"][g[0]]["encrypted"] else (404, {})

    def bulk(server, h, g, q, b, raw):
        """Test only: what `matrix-seed seed-bulk` does, for the rooms of a plan."""
        for pr in b["rooms"]:
            rid = next((i for i, r in server.state["rooms"].items() if r["name"] == pr["name"]), None)
            if rid is None:
                rid = "!r%d:shale.test" % len(server.state["rooms"])
                server.state["rooms"][rid] = {"alias": None, "name": pr["name"], "members": {"anna", "tom"}, "events": [], "encrypted": True}
            ev = server.state["rooms"][rid]["events"]
            while len(ev) < pr["messages"]:
                ev.append(("m.room.encrypted", {"ciphertext": "x"}))
        return 200, {}

    base = r"/_matrix/client/v3"
    routes = {("GET", base + r"/directory/room/#(.*)"): alias, ("POST", base + "/createRoom"): create, ("POST", base + r"/join/(.*)"): join,
              ("PUT", base + r"/rooms/(.*)/send/m.room.message/(.*)"): send, ("GET", base + r"/rooms/(.*)/messages"): messages, ("GET", base + "/joined_rooms"): joined,
              ("GET", base + r"/rooms/(.*)/state/m.room.name"): name, ("GET", base + r"/rooms/(.*)/state/m.room.encryption"): encryption, ("POST", "/__bulk"): bulk}
    server = Stand(routes)
    server.state["rooms"] = {}
    return server


# ---- Zammad ----

def zammad(baseline=22):
    def me(server, h, g, q, b, raw):
        return 200, {"id": 1}

    def page(items, q):
        n, p = min(int(q.get("per_page", 20)), 5), int(q.get("page", 1))  # a cap below what is asked, as a server may have
        return 200, items[(p - 1) * n:p * n]

    def users(server, h, g, q, b, raw):
        return page(server.state["users"], q)

    def make_user(server, h, g, q, b, raw):
        u = {"id": 100 + len(server.state["users"]), "email": b["email"]}
        server.state["users"].append(u)
        return 201, u

    def tickets(server, h, g, q, b, raw):
        return page([{"id": t["id"], "title": t["title"]} for t in server.state["tickets"]], q)

    def make_ticket(server, h, g, q, b, raw):
        t = {"id": 1000 + len(server.state["tickets"]), "title": b["title"], "articles": [b["article"]]}
        server.state["tickets"].append(t)
        return 201, {"id": t["id"]}

    def article(server, h, g, q, b, raw):
        next(t for t in server.state["tickets"] if t["id"] == b["ticket_id"])["articles"].append(b)
        return 201, {"id": 1}

    def close(server, h, g, q, b, raw):
        return 200, {}

    def by_ticket(server, h, g, q, b, raw):
        return 200, next(t for t in server.state["tickets"] if t["id"] == int(g[0]))["articles"]

    routes = {("GET", "/api/v1/users/me"): me, ("GET", "/api/v1/users"): users, ("POST", "/api/v1/users"): make_user, ("GET", "/api/v1/tickets"): tickets,
              ("POST", "/api/v1/tickets"): make_ticket, ("POST", "/api/v1/ticket_articles"): article, ("PUT", r"/api/v1/tickets/(\d+)"): close,
              ("GET", r"/api/v1/ticket_articles/by_ticket/(\d+)"): by_ticket}
    server = Stand(routes)
    server.state.update(users=[], tickets=[{"id": 1 + n, "title": "Stack ticket %d" % n, "articles": [{}]} for n in range(baseline)])
    return server


# ---- Forgejo ----

def forgejo():
    def user(server, h, g, q, b, raw):
        return 200, {"login": "shale"}

    def repo(server, h, g, q, b, raw):
        return (200, {}) if g[1] in server.state["repos"] else (404, {})

    def make_repo(server, h, g, q, b, raw):
        server.state["repos"].setdefault(b["name"], [])
        return 201, {}

    def issues(server, h, g, q, b, raw):
        rows = server.state["repos"][g[1]]
        n, p = min(int(q.get("limit", 20)), 5), int(q.get("page", 1))  # a cap below what is asked
        return 200, [{"number": r["number"], "title": r["title"]} for r in rows[(p - 1) * n:p * n]]

    def make_issue(server, h, g, q, b, raw):
        rows = server.state["repos"][g[1]]
        rows.append({"number": len(rows) + 1, "title": b["title"]})
        return 201, {"number": len(rows)}

    def comment(server, h, g, q, b, raw):
        return 201, {}

    def patch(server, h, g, q, b, raw):
        return 201, {}

    routes = {("GET", "/api/v1/user"): user, ("GET", r"/api/v1/repos/(\w+)/([\w-]+)"): repo, ("POST", "/api/v1/user/repos"): make_repo,
              ("GET", r"/api/v1/repos/(\w+)/([\w-]+)/issues"): issues, ("POST", r"/api/v1/repos/(\w+)/([\w-]+)/issues"): make_issue,
              ("POST", r"/api/v1/repos/(\w+)/([\w-]+)/issues/(\d+)/comments"): comment, ("PATCH", r"/api/v1/repos/(\w+)/([\w-]+)/issues/(\d+)"): patch}
    server = Stand(routes)
    server.state["repos"] = {}
    return server


# ---- Mastodon ----

def mastodon(backdates=True):
    def me(server, h, g, q, b, raw):
        return 200, {"id": "acct-" + user_of(h)}

    def media(server, h, g, q, b, raw):
        mid = "m%d" % len(server.state["media"])
        server.state["media"][mid] = 0
        return 202, {"id": mid, "url": None}

    def media_get(server, h, g, q, b, raw):
        server.state["media"][g[0]] += 1
        return 200, {"id": g[0], "url": "https://x.test/f" if server.state["media"][g[0]] > 1 else None}

    def post(server, h, g, q, b, raw):
        when = b.get("scheduled_at") if backdates else None
        stamp = when or time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime())
        sid = "%s-%05d" % (stamp, len(server.state["posts"]))
        server.state["posts"].append({"id": sid, "author": user_of(h), "content": "<p>%s</p>" % b["status"], "created_at": stamp, "media_attachments": [{"id": m} for m in b.get("media_ids", [])]})
        return 200, {"id": sid, "content": b["status"], "created_at": stamp}

    def listing(rows, q):
        rows = sorted(rows, key=lambda r: r["id"], reverse=True)
        if q.get("max_id"):
            rows = [r for r in rows if r["id"] < q["max_id"]]
        return 200, rows[:int(q.get("limit", 20))]

    def statuses(server, h, g, q, b, raw):
        return listing([p for p in server.state["posts"] if "acct-" + p["author"] == g[0]], q)

    def home(server, h, g, q, b, raw):
        return listing(server.state["posts"], q)

    routes = {("GET", "/api/v1/accounts/verify_credentials"): me, ("POST", "/api/v2/media"): media, ("GET", r"/api/v1/media/(\w+)"): media_get, ("POST", "/api/v1/statuses"): post,
              ("GET", r"/api/v1/accounts/(.*)/statuses"): statuses, ("GET", "/api/v1/timelines/home"): home}
    server = Stand(routes)
    server.state.update(posts=[], media={})
    return server
