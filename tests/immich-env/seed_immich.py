#!/usr/bin/env python3
"""Seed of Shale's Immich test environment: an admin, the pictures of fixtures/, a description, an album, a trashed picture and the keys.

Usage: seed_immich.py URL FIXTURES_DIR TOKENS_FILE

It adds what is missing (Immich answers an upload of a picture it has with its id), makes the keys named "shale-seed ..." anew, waits until
the server has read every picture and made its small copies, and writes the keys and the ids to TOKENS_FILE. The names, the description and
the album are asserted by src/link_env_tests/immich_env.rs.
"""

import json
import os
import sys
import time
import urllib.error
import urllib.request
import uuid

EMAIL = "admin@example.org"
PASSWORD = "Shale-Test-Admin-Pw-1"
DESCRIPTION = "the lantern zeppelinfest on the meadow"
ACCENTED = "Cr\u00e8me br\u00fbl\u00e9e by the river"
ALBUM = "Lantern Walk"
FILES = [
    "lantern-harbour.jpg",
    "lantern-meadow.png",
    "lantern-river.webp",
    "lantern-spin.gif",
    "lantern-orchard.heic",
    "lantern-tower.jpg",
    "lantern-square.jpg",
    "lantern-discarded.jpg",
    "lantern-clip.mp4",
]
SPARES = [f"beacon-{n:02}.jpg" for n in range(1, 12)]
DOWNLOADS = ["asset.read", "asset.view", "asset.download", "album.read"]
KEYS = {"IMMICH_FULL": ("full", DOWNLOADS), "IMMICH_READ_ONLY": ("read only", ["asset.read"]), "IMMICH_VIEW": ("view", ["asset.read", "asset.view"]), "IMMICH_DELETED": ("deleted", ["asset.read"])}


class Api:
    def __init__(self, base):
        self.base = base
        self.token = ""

    def call(self, method, path, body=None, content_type="application/json", allow=()):
        data = json.dumps(body).encode() if body is not None and content_type == "application/json" else body
        request = urllib.request.Request(self.base + path, data=data, method=method)
        request.add_header("Accept", "application/json")
        if self.token:
            request.add_header("Authorization", f"Bearer {self.token}")
        if data is not None:
            request.add_header("Content-Type", content_type)
        try:
            with urllib.request.urlopen(request, timeout=120) as answer:
                raw = answer.read()
        except urllib.error.HTTPError as error:
            if error.code in allow:
                return None
            raise SystemExit(f"{method} {path}: {error.code} {error.read().decode(errors='replace')}")
        return json.loads(raw) if raw else None

    def sign_in(self):
        # (400: the admin is there already)
        self.call("POST", "/api/auth/admin-sign-up", {"email": EMAIL, "password": PASSWORD, "name": "Shale Admin"}, allow=(400,))
        self.token = self.call("POST", "/api/auth/login", {"email": EMAIL, "password": PASSWORD})["accessToken"]

    def upload(self, path, name, tail=b""):
        boundary = uuid.uuid4().hex
        parts = []
        for key, value in [("fileCreatedAt", "2024-06-15T09:30:00.000Z"), ("fileModifiedAt", "2024-06-15T09:30:00.000Z"), ("filename", name)]:
            parts.append(f'--{boundary}\r\nContent-Disposition: form-data; name="{key}"\r\n\r\n{value}\r\n'.encode())
        with open(path, "rb") as source:
            data = source.read() + tail
        parts.append(f'--{boundary}\r\nContent-Disposition: form-data; name="assetData"; filename="{name}"\r\nContent-Type: application/octet-stream\r\n\r\n'.encode() + data + b"\r\n")
        parts.append(f"--{boundary}--\r\n".encode())
        return self.call("POST", "/api/assets", b"".join(parts), content_type=f"multipart/form-data; boundary={boundary}")["id"]


def key_name(label):
    return f"shale-seed {label}"


def make_keys(api):
    for old in api.call("GET", "/api/api-keys"):
        if old["name"].startswith("shale-seed "):
            api.call("DELETE", f"/api/api-keys/{old['id']}")
    secrets = {}
    for variable, (label, permissions) in KEYS.items():
        made = api.call("POST", "/api/api-keys", {"name": key_name(label), "permissions": permissions})
        secrets[variable] = made["secret"]
        if variable == "IMMICH_DELETED":
            api.call("DELETE", f"/api/api-keys/{made['id']}")
    return secrets


def make_album(api, asset):
    if not any(album["albumName"] == ALBUM for album in api.call("GET", "/api/albums")):
        api.call("POST", "/api/albums", {"albumName": ALBUM, "assetIds": [asset]})


def settled(api, ids):
    """Whether no job waits and every picture that is not trashed has its data read and its small copies made."""
    queues = api.call("GET", "/api/jobs")
    for queue in queues.values():
        counts = queue["jobCounts"]
        if counts["active"] + counts["waiting"] + counts["delayed"] > 0:
            return False
    for name, asset in ids.items():
        if name == "lantern-discarded.jpg":
            continue
        found = api.call("GET", f"/api/assets/{asset}")
        if not found.get("thumbhash") or not (found.get("exifInfo") or {}).get("fileSizeInByte"):
            return False
    return True


def wait_until_settled(api, ids):
    # (a long deadline that only guards against a hang)
    end = time.monotonic() + 900
    while not settled(api, ids):
        if time.monotonic() > end:
            raise SystemExit("the server did not finish its jobs")
        time.sleep(1)


def main():
    base, fixtures, tokens = sys.argv[1].rstrip("/"), sys.argv[2], sys.argv[3]
    api = Api(base)
    api.sign_in()
    ids = {name: api.upload(os.path.join(fixtures, name), name) for name in FILES}
    # (more pictures than one search of the add-on holds in a page, IMM-013; the bytes after the end of the picture make each a file of its own)
    for name in SPARES:
        ids[name] = api.upload(os.path.join(fixtures, "lantern-square.jpg"), name, tail=name.encode())
    wait_until_settled(api, ids)
    api.call("PUT", f"/api/assets/{ids['lantern-tower.jpg']}", {"description": DESCRIPTION})
    api.call("PUT", f"/api/assets/{ids['lantern-river.webp']}", {"description": ACCENTED})
    make_album(api, ids["lantern-square.jpg"])
    api.call("DELETE", "/api/assets", {"ids": [ids["lantern-discarded.jpg"]], "force": False})
    wait_until_settled(api, ids)
    secrets = make_keys(api)
    with open(tokens, "w", encoding="utf-8") as out:
        out.writelines(f"{name}={value}\n" for name, value in secrets.items())
        out.writelines(f"ID_{name}={asset}\n" for name, asset in ids.items())
    print(f"seeded Immich; keys and ids written to {tokens}")


if __name__ == "__main__":
    main()
