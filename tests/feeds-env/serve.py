#!/usr/bin/env python3
"""The one listener of the feeds stack's front container (DEV-179): TLS with the stack's own test certificate, and the
host name of the request decides who answers: social.shale.test (and localhost, 127.0.0.1) is the Mastodon front
(front.py: everything goes to GoToSocial, the gaps of gaps.json are filled), bsky.shale.test, plc.directory and video.bsky.app
are the Bluesky stand-in (bsky.py). Settings come from the environment (compose.yaml). Python standard library only.
"""
import http.server
import os
import ssl
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import bsky  # noqa: E402
import front  # noqa: E402

BSKY_HOSTS = {"bsky.shale.test", bsky.HOST_PLC, bsky.HOST_VIDEO}


def make_server(listen, upstream, state_dir, gaps_path, cert=None, key=None):
    gaps = front.load_gaps(gaps_path)
    f = front.Front(upstream, gaps, os.path.join(state_dir, "front"))
    b = bsky.Bsky(os.path.join(state_dir, "bsky"))
    base = front.make_handler(f)

    class H(base):
        def run(self):
            host = (self.headers.get("Host") or "").split(":")[0].lower()
            if host not in BSKY_HOSTS:
                return base.run(self)
            n = int(self.headers.get("Content-Length") or 0)
            body = self.rfile.read(n) if n else b""
            status, ctype, data = bsky.respond(b, host, self.command, self.path, {k.lower(): v for k, v in self.headers.items()}, body)
            self.send_response(status)
            self.send_header("Content-Type", ctype)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            if self.command != "HEAD":
                self.wfile.write(data)

        do_GET = do_POST = do_PUT = do_DELETE = do_PATCH = do_HEAD = do_OPTIONS = run

    srv = http.server.ThreadingHTTPServer(listen, H)
    srv.daemon_threads = True
    if cert:
        ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        ctx.load_cert_chain(cert, key)
        srv.socket = ctx.wrap_socket(srv.socket, server_side=True, do_handshake_on_connect=False)
    return srv


def main():
    env = os.environ.get
    up_host, up_port = env("FEEDS_UPSTREAM", "gotosocial:8080").rsplit(":", 1)
    srv = make_server(("0.0.0.0", int(env("FEEDS_PORT", "443"))), (up_host, int(up_port)), env("FEEDS_STATE", "/state"), env("FEEDS_GAPS", os.path.join(HERE, "gaps.json")), env("FEEDS_CERT", "/certs/tls.crt"), env("FEEDS_KEY", "/certs/tls.key"))
    print("feeds front listening on %s:%d" % srv.server_address, flush=True)
    srv.serve_forever()


if __name__ == "__main__":
    main()
