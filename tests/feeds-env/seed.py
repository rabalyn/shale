#!/usr/bin/env python3
"""Seeds and signs in the accounts of the feeds stack (DEV-179, #1350). Runs inside the front container
(`feeds-env.sh seed`, `token`, `code`), talks to the stack through its own front (https://social.shale.test, the test CA), so
that what it posts goes through the same path as Shale's requests (a quote post is remembered by the front like Shale's).

    seed.py seed                    make the content (once; a second run finds it and does nothing)
    seed.py token <user>            print an access token of a seeded account (made through GoToSocial's own sign-in)
    seed.py code <url> <user>       print the code that the sign-in page for <url> (the address Shale opens) would show

Python standard library only. The people and the posts are invented; the dates are hours before the day of seeding.
"""
import http.cookiejar
import json
import os
import ssl
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import front  # noqa: E402
import media_gen  # noqa: E402

BASE = os.environ.get("FEEDS_BASE", "https://social.shale.test")
CA = os.environ.get("FEEDS_CA", "/certs/ca.crt")
STATE = os.environ.get("FEEDS_STATE", "/state")
PASSWORD = "Quay-lantern-77-ferry-orchard"  # the one of feeds-env.sh
OOB = "urn:ietf:wg:oauth:2.0:oob"
USERS = {"anna": "Anna Vogt", "tom": "Tom Berger", "grace": "Grace Lindqvist", "mira": "Mira Okafor", "harbourpost": "Harbour Post"}
HOUR = 3600


def ctx():
    return ssl.create_default_context(cafile=CA)


class Session:
    """One browser-like session: cookies kept, redirects followed."""

    def __init__(self):
        self.jar = http.cookiejar.CookieJar()
        self.op = urllib.request.build_opener(urllib.request.HTTPSHandler(context=ctx()), urllib.request.HTTPCookieProcessor(self.jar))

    def open(self, url, data=None, headers=None):
        req = urllib.request.Request(url, data=data, headers=headers or {})
        return self.op.open(req, timeout=120)


def api(token, method, path, body=None, headers=None, raw=None, ctype=None):
    h = {"Accept": "application/json", **(headers or {})}
    if token:
        h["Authorization"] = "Bearer " + token
    data = raw
    if body is not None:
        data = json.dumps(body).encode()
        h["Content-Type"] = "application/json"
    elif ctype:
        h["Content-Type"] = ctype
    req = urllib.request.Request(BASE + path, data=data, headers=h, method=method)
    try:
        with urllib.request.urlopen(req, context=ctx(), timeout=300) as r:
            out = r.read()
    except urllib.error.HTTPError as e:
        raise SystemExit("%s %s: %s %s" % (method, path, e.code, e.read()[:300]))
    return json.loads(out) if out.strip() else {}


def authorize_code(authorize_url, user):
    """GoToSocial's own sign-in, by its forms: sign-in page, then 'Allow'; the last address holds the code."""
    s = Session()
    s.open(authorize_url)  # sets the session and leads to the sign-in page
    form = urllib.parse.urlencode({"username": "%s@example.test" % user, "password": PASSWORD}).encode()
    s.open(BASE + "/auth/sign_in", form)  # leads on to the page with the Allow button
    last = s.open(BASE + "/oauth/authorize", b"")  # the Allow button: an empty form
    code = urllib.parse.parse_qs(urllib.parse.urlsplit(last.geturl()).query).get("code", [""])[0]
    if not code:
        raise SystemExit("the sign-in of %s gave no code (last address %s)" % (user, last.geturl().split("?")[0]))
    return code


def new_app():
    return api(None, "POST", "/api/v1/apps", {"client_name": "Shale feeds seed", "redirect_uris": OOB, "scopes": "read write"})


def token_for(user):
    app = new_app()
    url = BASE + "/oauth/authorize?" + urllib.parse.urlencode({"client_id": app["client_id"], "scope": "read write", "redirect_uri": OOB, "response_type": "code"})
    code = authorize_code(url, user)
    t = api(None, "POST", "/oauth/token", {"client_id": app["client_id"], "client_secret": app["client_secret"], "redirect_uri": OOB, "grant_type": "authorization_code", "code": code, "scope": "read write"})
    return t["access_token"]


def code_for(url, user):
    return authorize_code(url, user)


# ---------------------------------------------------------------- the content

def multipart(fields, name, filename, mime, data):
    boundary = "----shalefeeds%d" % int(time.time() * 1000)
    parts = []
    for k, v in fields.items():
        parts.append(('--%s\r\nContent-Disposition: form-data; name="%s"\r\n\r\n%s\r\n' % (boundary, k, v)).encode())
    parts.append(('--%s\r\nContent-Disposition: form-data; name="%s"; filename="%s"\r\nContent-Type: %s\r\n\r\n' % (boundary, name, filename, mime)).encode() + data + b"\r\n")
    parts.append(("--%s--\r\n" % boundary).encode())
    return b"".join(parts), "multipart/form-data; boundary=" + boundary


def upload(token, data, filename, mime, description):
    body, ctype = multipart({"description": description}, "file", filename, mime, data)
    m = api(token, "POST", "/api/v2/media", raw=body, ctype=ctype)
    for _ in range(120):
        if m.get("url"):
            return m["id"]
        time.sleep(1)
        m = api(token, "GET", "/api/v1/media/" + m["id"])
    raise SystemExit("the server did not finish processing the file " + filename)


def iso(ago_hours):
    return time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime(time.time() - ago_hours * HOUR))


def post(token, text, ago, **extra):
    """`ago` hours in the past, or None: now. GoToSocial back-dates no reply to somebody else, no mention and no poll;
    a back-dated post and a reply without a mention notify nobody."""
    body = {"status": text, "visibility": "public", "language": "en", **extra}
    if ago and not os.environ.get("SHALE_FEEDS_NO_BACKDATE"):  # passed in by feeds-env.sh (exec -e)
        body["scheduled_at"] = iso(ago)
    return api(token, "POST", "/api/v1/statuses", body)


def soft(what, *args, **kw):
    """A step that adds colour but is not needed: when the server refuses it the seed says so and goes on."""
    try:
        return api(*args, **kw)
    except SystemExit as e:
        print("seed: left out (%s): %s" % (what, e))
        return None


def seed():
    if os.path.exists(os.path.join(STATE, "seeded-at")):  # written last
        print("already seeded")
        return
    tokens = {u: token_for(u) for u in USERS}
    me = api(tokens["anna"], "GET", "/api/v1/accounts/verify_credentials")
    if me.get("statuses_count", 0) > 0:
        raise SystemExit("an earlier seeding stopped half way: run feeds-env.sh reset, then up")
    ids = {u: api(tokens[u], "GET", "/api/v1/accounts/verify_credentials")["id"] for u in USERS}
    for u, name in USERS.items():
        # a new account of GoToSocial is locked: a follow would wait for an approval
        api(tokens[u], "PATCH", "/api/v1/accounts/update_credentials", {"display_name": name, "note": "An invented person of the Shale feeds test stack.", "locked": False})
    for who, subs in {"tom": ["anna", "grace"], "grace": ["anna"]}.items():
        for s in subs:
            api(tokens[who], "POST", "/api/v1/accounts/%s/follow" % ids[s], {})
    for s in ("tom", "grace", "harbourpost"):
        api(tokens["anna"], "POST", "/api/v1/accounts/%s/follow" % ids[s], {"notify": s == "tom"})
    soft("locked account", tokens["anna"], "PATCH", "/api/v1/accounts/update_credentials", {"locked": True})
    api(tokens["mira"], "POST", "/api/v1/accounts/%s/follow" % ids["anna"], {})  # waits for Anna's approval: a follow request

    card = {"url": "https://harbourpost.example.test/week-47", "title": "Harbour Post, week 47", "description": "Ferry times, tide tables and a call for volunteers"}
    news = post(tokens["harbourpost"], "New this week: ferry times, tide tables and a call for volunteers. https://harbourpost.example.test/week-47", 40)
    g1 = post(tokens["grace"], "Thread: what I learned restoring the old ferry timetable board in the harbour office (1/3)", 30)
    g2 = post(tokens["grace"], "The board still had the 1974 summer times on it. Someone had painted over the Sunday boat, so we scraped carefully. (2/3)", 29.9, in_reply_to_id=g1["id"])
    post(tokens["grace"], "It runs again from Saturday. Come and see it, the brass hands are back. (3/3)", 29.8, in_reply_to_id=g2["id"])
    alts = ["The restored ferry board with brass hands, seen from the quay", "A close view of the painted Sunday boat after cleaning", "Two volunteers holding the old key to the harbour office"]
    media = [upload(tokens["tom"], media_gen.png(800, 500, 60 + i * 70), "harbour-%d.png" % i, "image/png", alts[i]) for i in range(3)]
    pics = post(tokens["tom"], "Three pictures from Saturday's open day at the harbour office.", 20, media_ids=media)
    clip = os.environ.get("FEEDS_CLIP", "")
    video = None
    if os.path.exists(clip):
        with open(clip, "rb") as f:
            vid = upload(tokens["tom"], f.read(), "ferry.mp4", "video/mp4", "The ferry leaving the quay in morning light")
        video = post(tokens["tom"], "A short clip of the ferry leaving the quay.", 18, media_ids=[vid])
    book = post(tokens["anna"], "The library book club chose a very long novel again. Who has finished it?", 14)
    r1 = post(tokens["tom"], "@anna Not me. I stopped at chapter nine and no regrets.", None, in_reply_to_id=book["id"])
    post(tokens["grace"], "@tom @anna I finished it on the ferry. Worth the weight.", None, in_reply_to_id=r1["id"])
    post(tokens["grace"], "The captain did it, and the cat knew all along.", 11, spoiler_text="Book club spoilers", sensitive=True)
    post(tokens["tom"], "Exactly this: small boards, small libraries, small joys.", None, quoted_status_id=book["id"])
    post(tokens["grace"], "Sourdough at the quay market on Saturday: bring your own jar. @anna, I saved you a loaf.", None)
    poll = post(tokens["anna"], "Which evening for the harbour clean-up?", None, poll={"options": ["Friday", "Saturday", "Sunday"], "expires_in": 604800, "multiple": False, "hide_totals": False})
    api(tokens["tom"], "POST", "/api/v1/polls/%s/votes" % poll["poll"]["id"], {"choices": [1]})
    api(tokens["grace"], "POST", "/api/v1/polls/%s/votes" % poll["poll"]["id"], {"choices": [1]})
    short = post(tokens["anna"], "Quick one: tea or coffee at the quay market?", None, poll={"options": ["Tea", "Coffee"], "expires_in": 300, "multiple": False, "hide_totals": False})
    api(tokens["tom"], "POST", "/api/v1/polls/%s/votes" % short["poll"]["id"], {"choices": [0]})
    for who in ("tom", "mira", "grace"):
        api(tokens[who], "POST", "/api/v1/statuses/%s/favourite" % book["id"], {})
    api(tokens["tom"], "POST", "/api/v1/statuses/%s/reblog" % book["id"], {})
    api(tokens["mira"], "POST", "/api/v1/statuses/%s/reblog" % g1["id"], {})
    api(tokens["grace"], "POST", "/api/v1/statuses/%s/favourite" % pics["id"], {})
    if video:
        api(tokens["anna"], "POST", "/api/v1/statuses/%s/reblog" % video["id"], {})
        soft("edit of the clip", tokens["tom"], "PUT", "/api/v1/statuses/%s" % video["id"], {"status": "A short clip of the ferry leaving the quay (the sound is off, sorry).", "media_ids": [m["id"] for m in video["media_attachments"]]})
    lst = api(tokens["anna"], "POST", "/api/v1/lists", {"title": "Harbour people"})
    api(tokens["anna"], "POST", "/api/v1/lists/%s/accounts" % lst["id"], {"account_ids": [ids["tom"], ids["grace"], ids["harbourpost"]]})
    store = front.Store(os.path.join(STATE, "front"))
    ov = store.read("overlay.json", {})
    ov.setdefault("cards", {})[news["id"]] = card
    store.write("overlay.json", ov)
    with open(os.path.join(STATE, "seeded-at"), "w") as f:
        f.write(time.strftime("%Y-%m-%dT%H:%M:%S", time.gmtime()) + "\n")
    print("seeded")


def main(argv):
    if argv[:1] == ["seed"]:
        seed()
    elif argv[:1] == ["token"] and len(argv) == 2:
        print(token_for(argv[1]))
    elif argv[:1] == ["code"] and len(argv) == 3:
        print(code_for(argv[1], argv[2]))
    else:
        sys.stderr.write(__doc__)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
