#!/usr/bin/env python3
"""The pretend sign-in provider of the Matrix test stack (DEV-177, #1349): a very small OAuth 2.0 provider of the standard library.

A person (the pretend browser, pretend-browser.sh) opens /authorize, sees the seeded users as links and picks one; there is no password. The
Synapse of the stack is its one client: it trades the code at /token and reads the user at /userinfo. It knows only the redirect address of
that Synapse, the users of users.json and one client secret from a file; it makes no request of its own and listens where it is told.
"""
import argparse
import html
import json
import secrets
import sys
import urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

CLIENT_ID = "shale-test-synapse"
DEFAULT_REDIRECT_PREFIX = "https://matrix.shale.test:18448/_synapse/client/oidc/callback"
MAX_BODY = 8192


class State:
    """What the provider keeps in memory: open requests, codes and tokens, each of them used once (tokens until the provider ends)."""

    def __init__(self, users, client_secret, redirect_prefix):
        self.redirect_prefix = redirect_prefix
        self.users = {u["localpart"]: u for u in users}
        self.client_secret = client_secret
        self.requests = {}
        self.codes = {}
        self.tokens = {}


def make_handler(state):
    class Handler(BaseHTTPRequestHandler):
        server_version = "ShalePretendProvider"

        def log_message(self, fmt, *args):  # no access log: addresses carry codes
            pass

        def reply(self, status, body, ctype="text/html; charset=utf-8", extra=None):
            data = body.encode("utf-8")
            self.send_response(status)
            self.send_header("Content-Type", ctype)
            self.send_header("Content-Length", str(len(data)))
            self.send_header("Cache-Control", "no-store")
            for key, value in (extra or {}).items():
                self.send_header(key, value)
            self.end_headers()
            self.wfile.write(data)

        def json(self, status, value):
            self.reply(status, json.dumps(value), "application/json")

        def do_GET(self):
            url = urllib.parse.urlsplit(self.path)
            query = dict(urllib.parse.parse_qsl(url.query))
            if url.path == "/healthz":
                self.reply(200, "ok", "text/plain")
            elif url.path == "/authorize":
                self.authorize(query)
            elif url.path == "/pick":
                self.pick(query)
            elif url.path == "/userinfo":
                self.userinfo()
            else:
                self.reply(404, "not found", "text/plain")

        def authorize(self, query):
            redirect = query.get("redirect_uri", "")
            if query.get("client_id") != CLIENT_ID or query.get("response_type") != "code" or not redirect.startswith(state.redirect_prefix):
                self.reply(400, "unknown client or redirect address", "text/plain")
                return
            request = secrets.token_hex(16)
            state.requests[request] = (redirect, query.get("state", ""))
            links = "".join(
                '<li><a href="/pick?req={}&amp;user={}">{}</a></li>'.format(request, html.escape(u["localpart"]), html.escape(u["display_name"]))
                for u in state.users.values()
            )
            page = "<!doctype html><title>Shale test accounts</title><h1>Choose an account</h1><p>A pretend provider for the test stack. No password.</p><ul>{}</ul>".format(links)
            self.reply(200, page)

        def pick(self, query):
            request = state.requests.pop(query.get("req", ""), None)
            user = query.get("user", "")
            if request is None or user not in state.users:
                self.reply(400, "unknown request or user", "text/plain")
                return
            redirect, client_state = request
            code = secrets.token_hex(16)
            state.codes[code] = (user, redirect)
            sep = "&" if "?" in redirect else "?"
            location = redirect + sep + urllib.parse.urlencode({"code": code, "state": client_state})
            self.reply(302, "", "text/plain", {"Location": location})

        def do_POST(self):
            if self.path != "/token":
                self.reply(404, "not found", "text/plain")
                return
            length = int(self.headers.get("Content-Length") or 0)
            if length > MAX_BODY:
                self.reply(413, "too big", "text/plain")
                return
            form = dict(urllib.parse.parse_qsl(self.rfile.read(length).decode("utf-8", "replace")))
            ok = form.get("client_id") == CLIENT_ID and secrets.compare_digest(form.get("client_secret", ""), state.client_secret)
            entry = state.codes.pop(form.get("code", ""), None)
            if not ok or form.get("grant_type") != "authorization_code" or entry is None or entry[1] != form.get("redirect_uri"):
                self.json(400, {"error": "invalid_grant"})
                return
            token = secrets.token_hex(24)
            state.tokens[token] = entry[0]
            self.json(200, {"access_token": token, "token_type": "bearer", "scope": "profile"})

        def userinfo(self):
            auth = self.headers.get("Authorization", "")
            user = state.users.get(state.tokens.get(auth[7:], "")) if auth.startswith("Bearer ") else None
            if user is None:
                self.json(401, {"error": "invalid_token"})
                return
            self.json(200, {"id": user["localpart"], "login": user["localpart"], "name": user["display_name"]})

    return Handler


def main(argv):
    parser = argparse.ArgumentParser()
    parser.add_argument("--users", required=True)
    parser.add_argument("--secret-file", required=True)
    parser.add_argument("--port", type=int, required=True)
    parser.add_argument("--bind", default="0.0.0.0")
    parser.add_argument("--redirect-prefix", default=DEFAULT_REDIRECT_PREFIX, help="the one address Synapse's callback starts with (a test gives its stand-in)")
    args = parser.parse_args(argv)
    with open(args.users, encoding="utf-8") as f:
        users = json.load(f)
    with open(args.secret_file, encoding="utf-8") as f:
        client_secret = f.read().strip()
    if not client_secret:
        sys.exit("the client secret file is empty")
    server = ThreadingHTTPServer((args.bind, args.port), make_handler(State(users, client_secret, args.redirect_prefix)))
    print("the pretend provider listens on {}:{}".format(args.bind, server.server_address[1]), flush=True)
    server.serve_forever()


if __name__ == "__main__":
    main(sys.argv[1:])
