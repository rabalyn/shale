#!/usr/bin/env python3
"""The Bluesky stand-in of the feeds test stack (DEV-181, #1350): the XRPC methods Shale uses (src/social/bluesky.rs,
notifications.rs, video.rs), with the state kept in memory and in one small file, so that a like, a repost, a reply, a quote,
a post and the deletion of a like show their effect. It also answers as plc.directory (the DID documents) and as the video
service (video.bsky.app) when the fence gives it those names. Python standard library only; no network; invented people only.
"""
import argparse
import base64
import calendar
import hashlib
import json
import os
import re
import sys
import threading
import time
import urllib.parse

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import media_gen  # noqa: E402

PDS = "https://bsky.shale.test"
HOST_VIDEO = "video.bsky.app"
HOST_PLC = "plc.directory"
APP_PASSWORD = "tcvw-3mpa-qk7n-hd2x"
LIKE, REPOST, POST, FOLLOW, GENERATOR = "app.bsky.feed.like", "app.bsky.feed.repost", "app.bsky.feed.post", "app.bsky.graph.follow", "app.bsky.feed.generator"

PEOPLE = [
    ("anna", "Anna Vogt"),
    ("tom", "Tom Berger"),
    ("grace", "Grace Lindqvist"),
    ("mira", "Mira Okafor"),
    ("harbourpost", "Harbour Post"),
]


def iso(t):
    return time.strftime("%Y-%m-%dT%H:%M:%S", time.gmtime(t)) + ".000Z"


def parse_iso(s):
    return calendar.timegm(time.strptime(s[:19], "%Y-%m-%dT%H:%M:%S"))


def b32(data):
    return base64.b32encode(data).decode().lower().rstrip("=")


def make_cid(data):
    return "bafkrei" + b32(hashlib.sha256(data).digest())[:46]


def did_of(handle):
    return "did:plc:" + b32(hashlib.sha256(handle.encode()).digest())[:24]


class XrpcError(Exception):
    def __init__(self, status, error, message=""):
        super().__init__(message or error)
        self.status, self.error, self.message = status, error, message


class Bsky:
    def __init__(self, state_dir, now=time.time):
        self.dir = state_dir
        self.now = now
        self.lock = threading.RLock()
        os.makedirs(os.path.join(state_dir, "blobs"), exist_ok=True)
        self.path = os.path.join(state_dir, "bsky.json")
        if os.path.exists(self.path):
            with open(self.path, encoding="utf-8") as f:
                self.s = json.load(f)
        else:
            self.s = {"accounts": {}, "records": {}, "blobs": {}, "seen": {}, "jobs": {}, "tid": 0}
            self.seed()
            self.save()

    # ------------------------------------------------------------ storage
    def save(self):
        tmp = self.path + ".tmp"
        with open(tmp, "w", encoding="utf-8") as f:
            json.dump(self.s, f, sort_keys=True)
        os.replace(tmp, self.path)

    def next_rkey(self):
        self.s["tid"] += 1
        return "3k%s%03d" % (b32(int(self.now() * 1000).to_bytes(6, "big"))[:8], self.s["tid"] % 1000)

    def put_blob(self, data, mime):
        cid = make_cid(data)
        with open(os.path.join(self.dir, "blobs", cid), "wb") as f:
            f.write(data)
        self.s["blobs"][cid] = {"mime": mime, "size": len(data)}
        return {"$type": "blob", "ref": {"$link": cid}, "mimeType": mime, "size": len(data)}

    def blob_bytes(self, cid):
        if cid not in self.s["blobs"] or not re.fullmatch(r"[a-z0-9]+", cid):
            raise XrpcError(404, "BlobNotFound", "no such blob")
        with open(os.path.join(self.dir, "blobs", cid), "rb") as f:
            return f.read(), self.s["blobs"][cid]["mime"]

    def add_record(self, did, collection, value, rkey=None, at=None):
        rkey = rkey or self.next_rkey()
        uri = "at://%s/%s/%s" % (did, collection, rkey)
        if uri in self.s["records"]:
            raise XrpcError(409, "InvalidRequest", "Record already exists")
        cid = make_cid(json.dumps(value, sort_keys=True).encode() + uri.encode())
        self.s["records"][uri] = {"did": did, "collection": collection, "rkey": rkey, "cid": cid, "value": value, "at": iso(at or self.now())}
        return uri, cid

    def account_by_handle(self, ident):
        ident = ident.strip().lstrip("@").lower()
        for did, a in self.s["accounts"].items():
            if ident in (a["handle"].lower(), did.lower(), a["email"].lower()):
                return did, a
        return None, None

    # ------------------------------------------------------------ views
    def author_view(self, did):
        a = self.s["accounts"].get(did, {"handle": "handle.invalid", "displayName": ""})
        out = {"did": did, "handle": a["handle"], "displayName": a["displayName"]}
        if a.get("avatar"):
            out["avatar"] = "%s/img/%s" % (PDS, a["avatar"])
        return out

    def count(self, collection, uri, field="subject"):
        return sum(1 for r in self.s["records"].values() if r["collection"] == collection and r["value"].get(field, {}).get("uri") == uri)

    def reply_count(self, uri):
        return sum(1 for r in self.s["records"].values() if r["collection"] == POST and r["value"].get("reply", {}).get("parent", {}).get("uri") == uri)

    def viewer_record(self, me, collection, uri):
        for ruri, r in self.s["records"].items():
            if r["did"] == me and r["collection"] == collection and r["value"].get("subject", {}).get("uri") == uri:
                return ruri
        return None

    def embed_view(self, embed, did, me, depth=0):
        if not embed:
            return None
        t = embed.get("$type", "")
        if t == "app.bsky.embed.images":
            images = [{"thumb": "%s/img/%s" % (PDS, i["image"]["ref"]["$link"]), "fullsize": "%s/img/%s" % (PDS, i["image"]["ref"]["$link"]), "alt": i.get("alt", "")} for i in embed["images"]]
            return {"$type": "app.bsky.embed.images#view", "images": images}
        if t == "app.bsky.embed.video":
            cid = embed["video"]["ref"]["$link"]
            base = "%s/video/%s/%s" % (PDS, did, cid)
            return {"$type": "app.bsky.embed.video#view", "cid": cid, "playlist": base + "/playlist.m3u8", "thumbnail": base + "/thumbnail.png", "alt": embed.get("alt", "")}
        if t == "app.bsky.embed.external":
            x = embed["external"]
            return {"$type": "app.bsky.embed.external#view", "external": {"uri": x["uri"], "title": x.get("title", ""), "description": x.get("description", "")}}
        if t == "app.bsky.embed.record":
            return {"$type": "app.bsky.embed.record#view", "record": self.record_view(embed["record"]["uri"], depth)}
        if t == "app.bsky.embed.recordWithMedia":
            return {"$type": "app.bsky.embed.recordWithMedia#view", "media": self.embed_view(embed["media"], did, me, depth), "record": self.embed_view(embed["record"], did, me, depth)}
        return None

    def record_view(self, uri, depth):
        r = self.s["records"].get(uri)
        if not r:
            return {"$type": "app.bsky.embed.record#viewNotFound", "uri": uri, "notFound": True}
        inner = self.embed_view(r["value"].get("embed"), r["did"], None, depth + 1) if depth < 1 else None
        return {"$type": "app.bsky.embed.record#viewRecord", "uri": uri, "cid": r["cid"], "author": self.author_view(r["did"]), "value": r["value"], "indexedAt": r["at"], "embeds": [inner] if inner else []}

    def post_view(self, uri, me):
        r = self.s["records"][uri]
        v = {
            "uri": uri, "cid": r["cid"], "author": self.author_view(r["did"]), "record": r["value"],
            "replyCount": self.reply_count(uri), "repostCount": self.count(REPOST, uri), "likeCount": self.count(LIKE, uri), "indexedAt": r["at"],
            "viewer": {k: u for k, u in (("like", self.viewer_record(me, LIKE, uri)), ("repost", self.viewer_record(me, REPOST, uri))) if u},
        }
        e = self.embed_view(r["value"].get("embed"), r["did"], me)
        if e:
            v["embed"] = e
        return v

    def thread_node(self, uri, me, up, down):
        node = {"$type": "app.bsky.feed.defs#threadViewPost", "post": self.post_view(uri, me)}
        parent = self.s["records"][uri]["value"].get("reply", {}).get("parent", {}).get("uri")
        if up > 0 and parent and parent in self.s["records"]:
            node["parent"] = self.thread_node(parent, me, up - 1, 0)
        if down > 0:
            kids = sorted((u for u, r in self.s["records"].items() if r["collection"] == POST and r["value"].get("reply", {}).get("parent", {}).get("uri") == uri), key=lambda u: self.s["records"][u]["at"])
            node["replies"] = [self.thread_node(k, me, 0, down - 1) for k in kids]
        return node

    def following(self, me):
        return {r["value"]["subject"] for r in self.s["records"].values() if r["did"] == me and r["collection"] == FOLLOW} | {me}

    def feed_items(self, authors, me, replies=True):
        items = []
        for uri, r in self.s["records"].items():
            if r["did"] not in authors:
                continue
            if r["collection"] == POST and (replies or "reply" not in r["value"]):
                items.append((r["at"], {"post": self.post_view(uri, me)}))
            if r["collection"] == REPOST and r["value"]["subject"]["uri"] in self.s["records"]:
                it = {"post": self.post_view(r["value"]["subject"]["uri"], me), "reason": {"$type": "app.bsky.feed.defs#reasonRepost", "by": self.author_view(r["did"]), "indexedAt": r["at"]}}
                items.append((r["at"], it))
        items.sort(key=lambda x: x[0], reverse=True)
        return [i for _, i in items]

    def page(self, items, q, key):
        limit = int(q.get("limit", ["30"])[0])
        start = int(q.get("cursor", ["0"])[0] or 0)
        chunk = items[start:start + limit]
        out = {key: chunk}
        if start + limit < len(items):
            out["cursor"] = str(start + limit)
        return out

    def notifications(self, me):
        out = []
        mine = {u for u, r in self.s["records"].items() if r["did"] == me}
        seen = self.s["seen"].get(me, "")
        for uri, r in self.s["records"].items():
            if r["did"] == me:
                continue
            v, reason, subject = r["value"], None, None
            if r["collection"] in (LIKE, REPOST) and v["subject"]["uri"] in mine:
                reason, subject = ("like" if r["collection"] == LIKE else "repost"), v["subject"]["uri"]
            elif r["collection"] == FOLLOW and v["subject"] == me:
                reason = "follow"
            elif r["collection"] == POST:
                emb = v.get("embed", {})
                quoted = (emb.get("record", {}).get("uri") if emb.get("$type") == "app.bsky.embed.record" else emb.get("record", {}).get("record", {}).get("uri")) if emb else None
                mentioned = any(f.get("did") == me for fa in v.get("facets", []) for f in fa.get("features", []))
                if v.get("reply", {}).get("parent", {}).get("uri") in mine:
                    reason = "reply"
                elif quoted in mine:
                    reason = "quote"
                elif mentioned:
                    reason = "mention"
            if reason:
                n = {"uri": uri, "cid": r["cid"], "author": self.author_view(r["did"]), "reason": reason, "record": v, "isRead": r["at"] <= seen, "indexedAt": r["at"]}
                if subject:
                    n["reasonSubject"] = subject
                out.append(n)
        out.sort(key=lambda n: n["indexedAt"], reverse=True)
        return out

    # ------------------------------------------------------------ the methods
    def session_did(self, headers):
        auth = headers.get("authorization", "")
        m = re.fullmatch(r"Bearer (access|refresh|service)\.(did:plc:[a-z2-7]+)\.\S*", auth)
        if not m or m.group(2) not in self.s["accounts"]:
            raise XrpcError(401, "AuthenticationRequired", "Authentication Required")
        return m.group(2)

    def session_body(self, did, a):
        return {"accessJwt": "access.%s.%d" % (did, self.next_counter()), "refreshJwt": "refresh.%s.%d" % (did, self.next_counter()), "did": did, "handle": a["handle"],
                "didDoc": self.did_doc(did)}

    def next_counter(self):
        self.s["tid"] += 1
        return self.s["tid"]

    def did_doc(self, did):
        a = self.s["accounts"][did]
        return {"@context": ["https://www.w3.org/ns/did/v1"], "id": did, "alsoKnownAs": ["at://" + a["handle"]],
                "service": [{"id": "#atproto_pds", "type": "AtprotoPersonalDataServer", "serviceEndpoint": PDS}]}

    def call(self, method, nsid, q, headers, body):
        with self.lock:
            out = self.dispatch(method, nsid, q, headers, body)
            if method == "POST":
                self.save()
            return out

    def dispatch(self, method, nsid, q, headers, body):
        one = lambda k, d="": q.get(k, [d])[0]  # noqa: E731
        js = lambda: json.loads(body or b"{}")  # noqa: E731
        if nsid == "com.atproto.server.createSession":
            b = js()
            did, a = self.account_by_handle(b.get("identifier", ""))
            if not a or b.get("password") != a["password"]:
                raise XrpcError(401, "AuthenticationRequired", "Invalid identifier or password")
            return self.session_body(did, a)
        if nsid == "com.atproto.identity.resolveHandle":
            did, _ = self.account_by_handle(one("handle"))
            if not did:
                raise XrpcError(400, "InvalidRequest", "Unable to resolve handle")
            return {"did": did}
        me = self.session_did(headers)
        if nsid == "com.atproto.server.refreshSession":
            return self.session_body(me, self.s["accounts"][me])
        if nsid == "com.atproto.server.getServiceAuth":
            return {"token": "service.%s.%s.%s" % (me, one("aud"), one("lxm"))}
        if nsid == "app.bsky.actor.getPreferences":
            feeds = [u for u, r in self.s["records"].items() if r["collection"] == GENERATOR]
            return {"preferences": [{"$type": "app.bsky.actor.defs#savedFeedsPrefV2", "items": [{"type": "timeline", "value": "following", "pinned": True, "id": "1"}] + [{"type": "feed", "value": f, "pinned": True, "id": "g%d" % i} for i, f in enumerate(feeds)]}]}
        if nsid == "app.bsky.feed.getFeedGenerators":
            return {"feeds": [{"uri": u, "cid": self.s["records"][u]["cid"], "did": self.s["records"][u]["did"], "creator": self.author_view(self.s["records"][u]["did"]), "displayName": self.s["records"][u]["value"]["displayName"]} for u in q.get("feeds", []) if u in self.s["records"]]}
        if nsid == "app.bsky.feed.getTimeline":
            return self.page(self.feed_items(self.following(me), me), q, "feed")
        if nsid == "app.bsky.feed.getAuthorFeed":
            did, _ = self.account_by_handle(one("actor"))
            return self.page(self.feed_items({did}, me), q, "feed")
        if nsid == "app.bsky.feed.getFeed":
            gen = self.s["records"].get(one("feed"))
            authors = {r["did"] for r in self.s["records"].values()} if gen else set()
            return self.page(self.feed_items(authors, me, replies=False), q, "feed")
        if nsid == "app.bsky.feed.getPosts":
            return {"posts": [self.post_view(u, me) for u in q.get("uris", []) if u in self.s["records"] and self.s["records"][u]["collection"] == POST]}
        if nsid == "app.bsky.feed.getPostThread":
            uri = one("uri")
            if uri not in self.s["records"]:
                raise XrpcError(400, "NotFound", "Post not found")
            return {"thread": self.thread_node(uri, me, int(one("parentHeight", "0")), int(one("depth", "6")))}
        if nsid == "app.bsky.notification.listNotifications":
            return self.page(self.notifications(me), q, "notifications")
        if nsid == "app.bsky.notification.updateSeen":
            self.s["seen"][me] = js().get("seenAt", "")
            return {}
        if nsid == "com.atproto.repo.createRecord":
            b = js()
            if b.get("repo") != me:
                raise XrpcError(403, "InvalidRequest", "Invalid repo")
            uri, cid = self.add_record(me, b["collection"], b["record"], b.get("rkey"))
            return {"uri": uri, "cid": cid}
        if nsid == "com.atproto.repo.deleteRecord":
            b = js()
            uri = "at://%s/%s/%s" % (b.get("repo"), b.get("collection"), b.get("rkey"))
            if b.get("repo") != me or uri not in self.s["records"]:
                raise XrpcError(400, "InvalidRequest", "Could not find record")
            del self.s["records"][uri]
            return {}
        if nsid == "com.atproto.repo.uploadBlob":
            return {"blob": self.put_blob(body, headers.get("content-type", "application/octet-stream"))}
        raise XrpcError(501, "MethodNotImplemented", "the stand-in does not have " + nsid)

    # ------------------------------------------------------------ the video service
    def video(self, method, nsid, q, headers, body):
        with self.lock:
            if nsid == "app.bsky.video.getUploadLimits":
                return {"canUpload": True, "remainingDailyVideos": 10, "remainingDailyBytes": 1_000_000_000}
            if nsid == "app.bsky.video.uploadVideo":
                blob = self.put_blob(body, headers.get("content-type", "video/mp4"))
                job = "job%s" % blob["ref"]["$link"][-12:]
                self.s["jobs"][job] = {"jobId": job, "did": q.get("did", [""])[0], "state": "JOB_STATE_COMPLETED", "progress": 100, "blob": blob}
                self.save()
                return {"jobStatus": self.s["jobs"][job]}
            if nsid == "app.bsky.video.getJobStatus":
                j = self.s["jobs"].get(q.get("jobId", [""])[0])
                if not j:
                    raise XrpcError(404, "NotFound", "no such job")
                return {"jobStatus": j}
        raise XrpcError(501, "MethodNotImplemented", "the video stand-in does not have " + nsid)

    # ------------------------------------------------------------ plain files and DID documents
    def file(self, path):
        """(bytes, content type) of a picture, a playlist or a DID document, else None."""
        m = re.fullmatch(r"/img/([a-z0-9]+)", path)
        if m:
            return self.blob_bytes(m.group(1))
        m = re.fullmatch(r"/video/(did:plc:[a-z2-7]+)/([a-z0-9]+)/(playlist\.m3u8|video\.mp4|thumbnail\.png)", path)
        if m:
            base = m.group(2)
            if m.group(3) == "playlist.m3u8":
                return ("#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:10\n#EXTINF:10.0,\nvideo.mp4\n#EXT-X-ENDLIST\n").encode(), "application/vnd.apple.mpegurl"
            if m.group(3) == "thumbnail.png":
                return media_gen.png(160, 90, 40), "image/png"
            return self.blob_bytes(base)
        m = re.fullmatch(r"/(did:plc:[a-z2-7]+)", path)
        if m and m.group(1) in self.s["accounts"]:
            return json.dumps(self.did_doc(m.group(1))).encode(), "application/did+ld+json"
        return None

    def get_blob(self, q):
        return self.blob_bytes(q.get("cid", [""])[0])

    # ------------------------------------------------------------ the seed
    def seed(self):
        t0 = self.now()
        h = 3600
        for handle, name in PEOPLE:
            full = "%s.bsky.shale.test" % handle
            did = did_of(full)
            avatar = self.put_blob(media_gen.png(96, 96, (len(handle) * 37) % 256), "image/png")["ref"]["$link"]
            self.s["accounts"][did] = {"handle": full, "displayName": name, "email": "%s@example.test" % handle, "password": APP_PASSWORD, "avatar": avatar}
        d = {h: did_of("%s.bsky.shale.test" % h) for h, _ in PEOPLE}
        for who, subs in {"anna": ["tom", "grace", "mira", "harbourpost"], "tom": ["anna"], "mira": ["anna", "grace"], "grace": ["anna"]}.items():
            for s in subs:
                self.add_record(d[who], FOLLOW, {"$type": FOLLOW, "subject": d[s], "createdAt": iso(t0 - 300 * h)}, at=t0 - 300 * h)

        def post(who, text, ago, **extra):
            val = {"$type": POST, "text": text, "createdAt": iso(t0 - ago * h), "langs": ["en"], **extra}
            return self.add_record(d[who], POST, val, at=t0 - ago * h)

        def ref(r):
            return {"uri": r[0], "cid": r[1]}

        g1 = post("grace", "Thread: what I learned restoring the old ferry timetable board in the harbour office (1/3)", 30)
        g2 = post("grace", "The board still had the 1974 summer times on it. Someone had painted over the Sunday boat, so we scraped carefully. (2/3)", 29.9, reply={"root": ref(g1), "parent": ref(g1)})
        post("grace", "It runs again from Saturday. Come and see it, the brass hands are back. (3/3)", 29.8, reply={"root": ref(g1), "parent": ref(g2)})
        pics = []
        for i, alt in enumerate(["The restored ferry board with brass hands, seen from the quay", "A close view of the painted Sunday boat after cleaning", "Two volunteers holding the old key to the harbour office"]):
            pics.append({"alt": alt, "image": self.put_blob(media_gen.png(640, 400, 60 + i * 70), "image/png")})
        p3 = post("tom", "Three pictures from Saturday's open day at the harbour office.", 20, embed={"$type": "app.bsky.embed.images", "images": pics})
        clip = os.environ.get("FEEDS_CLIP", "")
        if os.path.exists(clip):
            with open(clip, "rb") as f:
                vid = self.put_blob(f.read(), "video/mp4")
            post("tom", "A short clip of the ferry leaving the quay.", 18, embed={"$type": "app.bsky.embed.video", "video": vid, "alt": "The ferry leaving the quay in morning light"})
        a1 = post("anna", "The library book club chose a very long novel again. Who has finished it?", 14)
        r1 = post("tom", "Not me. I stopped at chapter nine and no regrets.", 13, reply={"root": ref(a1), "parent": ref(a1)})
        post("mira", "I finished it on the ferry. Worth the weight.", 12, reply={"root": ref(a1), "parent": ref(r1)})
        post("tom", "Exactly this: small boards, small libraries, small joys.", 10, embed={"$type": "app.bsky.embed.record", "record": ref(a1)})
        post("harbourpost", "New this week: ferry times, tide tables and a call for volunteers.", 8, embed={"$type": "app.bsky.embed.external", "external": {"uri": "https://harbourpost.example.test/week-47", "title": "Harbour Post, week 47", "description": "Ferry times, tide tables and a call for volunteers"}})
        loaf = "Sourdough at the quay market: bring your own jar. @anna.bsky.shale.test, I saved you a loaf."
        start = loaf.index("@anna")
        post("grace", loaf, 6, facets=[{"index": {"byteStart": start, "byteEnd": start + len("@anna.bsky.shale.test")}, "features": [{"$type": "app.bsky.richtext.facet#mention", "did": d["anna"]}]}])
        self.add_record(d["mira"], REPOST, {"$type": REPOST, "subject": ref(g1), "createdAt": iso(t0 - 5 * h)}, at=t0 - 5 * h)
        self.add_record(d["tom"], LIKE, {"$type": LIKE, "subject": ref(a1), "createdAt": iso(t0 - 4 * h)}, at=t0 - 4 * h)
        self.add_record(d["mira"], LIKE, {"$type": LIKE, "subject": ref(a1), "createdAt": iso(t0 - 3 * h)}, at=t0 - 3 * h)
        self.add_record(d["grace"], LIKE, {"$type": LIKE, "subject": ref(p3), "createdAt": iso(t0 - 2 * h)}, at=t0 - 2 * h)
        self.add_record(d["harbourpost"], GENERATOR, {"$type": GENERATOR, "did": d["harbourpost"], "displayName": "Harbour news", "createdAt": iso(t0 - 400 * h)}, rkey="harbour-news", at=t0 - 400 * h)


def split_target(target):
    u = urllib.parse.urlsplit(target)
    return u.path, urllib.parse.parse_qs(u.query, keep_blank_values=True)


def respond(bsky, host, method, target, headers, body):
    """(status, content type, body bytes) for one request; `headers` has lower-case names."""
    path, q = split_target(target)
    host = host.split(":")[0].lower()
    try:
        if host == HOST_VIDEO and path.startswith("/xrpc/"):
            out = bsky.video(method, path[6:], q, headers, body)
        elif path.startswith("/xrpc/com.atproto.sync.getBlob"):
            data, mime = bsky.get_blob(q)
            return 200, mime, data
        elif path.startswith("/xrpc/"):
            out = bsky.call(method, path[6:], q, headers, body)
        else:
            if host == HOST_PLC:
                path = "/" + urllib.parse.unquote(path.lstrip("/"))
            got = bsky.file(path)
            if got is None:
                raise XrpcError(404, "NotFound", "not found")
            return 200, got[1], got[0]
        return 200, "application/json", json.dumps(out).encode()
    except XrpcError as e:
        return e.status, "application/json", json.dumps({"error": e.error, "message": e.message}).encode()
    except (KeyError, ValueError, TypeError) as e:
        return 400, "application/json", json.dumps({"error": "InvalidRequest", "message": "bad request: %s" % e}).encode()


def main(argv=None):
    import http.server

    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--state", default="state")
    p.add_argument("--listen", default="127.0.0.1:0")
    a = p.parse_args(argv)
    bsky = Bsky(a.state)

    class H(http.server.BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def run(self):
            n = int(self.headers.get("Content-Length") or 0)
            body = self.rfile.read(n) if n else b""
            status, ctype, data = respond(bsky, self.headers.get("Host", ""), self.command, self.path, {k.lower(): v for k, v in self.headers.items()}, body)
            self.send_response(status)
            self.send_header("Content-Type", ctype)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        do_GET = do_POST = run

    lh, lp = a.listen.rsplit(":", 1)
    srv = http.server.ThreadingHTTPServer((lh, int(lp)), H)
    print("listening on %s:%d" % srv.server_address, flush=True)
    srv.serve_forever()


if __name__ == "__main__":
    main()
