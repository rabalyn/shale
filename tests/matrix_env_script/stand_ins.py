"""The stand-ins of tests/matrix_env_script.rs (DEV-177): the stack's real pretend provider (tests/matrix-env/seed/provider.py, in process), a pretend Synapse that
does what Synapse does in a single sign-on (a redirect to the provider with a cookie, the trade of the code, a redirect with a login token) and a pretend
listener of Shale on 127.0.0.1. The real pretend browser (tests/matrix-env/pretend-browser.sh) runs against them. Everything is on 127.0.0.1, on free ports.
Usage: python3 -I stand_ins.py <repository root>
"""
import importlib.util
import json
import os
import subprocess
import sys
import threading
import urllib.parse
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

sys.dont_write_bytecode = True  # the provider is loaded from the stack's folder: nothing is written there
ROOT = sys.argv[1]
SECRET = "test-client-secret"
HITS = []  # what the pretend listener of Shale was asked, path and query


def load_provider():
    spec = importlib.util.spec_from_file_location("provider", os.path.join(ROOT, "tests/matrix-env/seed/provider.py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def serve(handler):
    server = ThreadingHTTPServer(("127.0.0.1", 0), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


class Listener(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        HITS.append(self.path)
        self.send_response(200)
        self.send_header("Content-Length", "2")
        self.end_headers()
        self.wfile.write(b"ok")


def synapse_handler(provider_port, ports, listener_port):
    class Synapse(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def go(self, status, location=None, body="", cookie=None):
            self.send_response(status)
            if location:
                self.send_header("Location", location)
            if cookie:
                self.send_header("Set-Cookie", cookie)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body.encode())

        def do_GET(self):
            url = urllib.parse.urlsplit(self.path)
            query = dict(urllib.parse.parse_qsl(url.query))
            callback = "http://matrix.shale.test:{}/_synapse/client/oidc/callback".format(ports["synapse"])
            if url.path == "/_matrix/client/v3/login/sso/redirect":
                authorize = {"client_id": "shale-test-synapse", "response_type": "code", "redirect_uri": callback, "state": "s1", "scope": "profile"}
                ports["redirect_url"] = query["redirectUrl"]
                self.go(302, "http://matrix.shale.test:{}/authorize?{}".format(provider_port, urllib.parse.urlencode(authorize)), cookie="oidc_session=abc; Path=/")
            elif url.path == "/_synapse/client/oidc/callback":
                if "oidc_session=abc" not in self.headers.get("Cookie", ""):
                    self.go(400, body="no session cookie: the cookie jar did not work")
                    return
                form = urllib.parse.urlencode({"grant_type": "authorization_code", "code": query["code"], "redirect_uri": callback, "client_id": "shale-test-synapse", "client_secret": SECRET}).encode()
                token = json.load(urllib.request.urlopen("http://127.0.0.1:{}/token".format(provider_port), form))["access_token"]
                request = urllib.request.Request("http://127.0.0.1:{}/userinfo".format(provider_port), headers={"Authorization": "Bearer " + token})
                login = json.load(urllib.request.urlopen(request))["login"]
                self.go(302, ports["redirect_url"] + "&loginToken=lt-" + login)
            elif url.path == "/_t/foreign":
                self.go(302, "http://elsewhere.example/x")
            elif url.path == "/_t/confirm":
                self.go(200, body='<html><a href="http://127.0.0.1:{}/?loginToken=abc&amp;state=ST">Continue</a></html>'.format(listener_port))
            else:
                self.go(404, body="not found")

    return Synapse


def browse(args, user="tom"):
    env = dict(os.environ, SHALE_MATRIX_PRETEND_USER=user, SHALE_MATRIX_PRETEND_LOCAL="1", SHALE_MATRIX_PRETEND_CA="/nonexistent")
    return subprocess.run(["sh", os.path.join(ROOT, "tests/matrix-env/pretend-browser.sh")] + args, env=env, capture_output=True, text=True, timeout=120)


def check(condition, message):
    if not condition:
        print("FAILED: " + message)
        sys.exit(1)


def main():
    provider = load_provider()
    ports = {}
    listener = serve(Listener)
    # the provider needs the pretend Synapse's port and the pretend Synapse the provider's: the Synapse's socket is made first, its handler later
    synapse_server = ThreadingHTTPServer(("127.0.0.1", 0), BaseHTTPRequestHandler)
    ports["synapse"] = synapse_server.server_address[1]
    prefix = "http://matrix.shale.test:{}/_synapse/client/oidc/callback".format(ports["synapse"])
    users = [{"localpart": "anna", "display_name": "Anna Vogt"}, {"localpart": "tom", "display_name": "Tom Berger"}]
    provider_server = serve(provider.make_handler(provider.State(users, SECRET, prefix)))
    synapse_server.RequestHandlerClass = synapse_handler(provider_server.server_address[1], ports, listener.server_address[1])
    threading.Thread(target=synapse_server.serve_forever, daemon=True).start()
    s, lport = ports["synapse"], listener.server_address[1]

    start = "http://matrix.shale.test:{}/_matrix/client/v3/login/sso/redirect?redirectUrl={}".format(s, urllib.parse.quote("http://127.0.0.1:{}/?state=ST".format(lport), safe=""))
    done = browse([start])
    check(done.returncode == 0, "the sign-in did not end: " + done.stderr)
    check(HITS == ["/?state=ST&loginToken=lt-tom"], "Shale's listener got {}".format(HITS))
    check(done.stdout == "", "the pretend browser prints nothing on success")

    # another account is picked by the variable; one that is not offered ends with a message
    del HITS[:]
    check(browse([start], "anna").returncode == 0 and HITS == ["/?state=ST&loginToken=lt-anna"], "anna was not picked: {}".format(HITS))
    del HITS[:]
    nobody = browse([start], "nobody")
    check(nobody.returncode == 1 and "not offered" in nobody.stderr and HITS == [], "an account that is not offered: {} {}".format(nobody.returncode, nobody.stderr))

    # the confirmation page of Synapse: the link is followed, its HTML escape undone
    del HITS[:]
    confirm = browse(["http://matrix.shale.test:{}/_t/confirm".format(s)])
    check(confirm.returncode == 0 and HITS == ["/?loginToken=abc&state=ST"], "the confirmation page: {} {}".format(confirm.stderr, HITS))

    # foreign addresses are refused, first or by redirect, and nothing reaches the listener
    del HITS[:]
    for bad in ["http://elsewhere.example/", "http://127.0.0.1:{}/?loginToken=x".format(lport), "http://matrix.shale.test@elsewhere.example/", "ftp://matrix.shale.test/", "http://matrix.shale.test.elsewhere.example/", "file:///etc/passwd", ""]:
        refused = browse([bad])
        check(refused.returncode == 2 and "refused" in refused.stderr, "{!r} was not refused: {} {}".format(bad, refused.returncode, refused.stderr))
    hop = browse(["http://matrix.shale.test:{}/_t/foreign".format(s)])
    check(hop.returncode == 2 and "elsewhere.example" in hop.stderr and "refused" in hop.stderr, "a redirect to another host: {} {}".format(hop.returncode, hop.stderr))
    check(browse([]).returncode == 2 and browse([start, start]).returncode == 2, "exactly one address")
    check(HITS == [], "the listener was asked: {}".format(HITS))

    # the provider: a wrong secret, a wrong code, a redirect address of another server and a request without a token get nothing
    base = "http://127.0.0.1:{}".format(provider_server.server_address[1])

    def status(request):
        try:
            return urllib.request.urlopen(request).status
        except urllib.error.HTTPError as error:
            return error.code

    post = urllib.request.Request(base + "/token", urllib.parse.urlencode({"grant_type": "authorization_code", "code": "x", "client_id": "shale-test-synapse", "client_secret": "wrong", "redirect_uri": prefix}).encode())
    check(status(post) == 400, "a wrong secret")
    foreign = urllib.parse.urlencode({"client_id": "shale-test-synapse", "response_type": "code", "redirect_uri": "http://elsewhere.example/cb", "state": "s"})
    check(status(urllib.request.Request(base + "/authorize?" + foreign)) == 400, "a redirect address of another server")
    check(status(urllib.request.Request(base + "/userinfo")) == 401, "userinfo without a token")
    print("stand-ins ok")


if __name__ == "__main__":
    main()
