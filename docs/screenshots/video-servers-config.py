#!/usr/bin/env python3
"""The settings and secrets files of videos-servers.conf (#1351), made for each take and never committed: video-settings.toml plus the
accounts of the test stacks. The passwords are those of the throw-away stacks (their README files); the Zammad token and the feeds
account are read from what the stacks' own `up` and `signin` wrote. Nothing is printed but the names of the files.

  video-servers-config.py [calendar mail zammad feeds forge netbox paperless sync]
    (default: calendar mail; all but those two need their stack up, feeds also signed in; forge and sync write to the test Forgejo)
"""
import base64
import json
import os
import re
import shutil
import subprocess
import sys
import urllib.error
import urllib.request

SHOTS = os.path.dirname(os.path.realpath(__file__))
ROOT = os.path.dirname(os.path.dirname(SHOTS))
OUT = os.path.join(SHOTS, "fixtures", "video-servers")


def calendar():
    cal = '[[calendars]]\nid = "{0}"\nname = "{1}"\ncolor = "{2}"\nenabled = true\nsync_minutes = 15\ntype = "addon"\naddon = "caldav"\naccount = "team"\ncollection = "https://radicale:5232/shale/{0}/"\n'
    config = ('[[logins]]\nid = "radicale"\nname = "Team server"\nurl = "https://radicale:5232"\nuser = "shale"\n\n'
              '[[addons.caldav.accounts]]\nid = "team"\nname = "Team server"\nurl = "https://radicale:5232/"\nfolder = "Calendar"\nsync_on_start = true\nsync_hours = 1\nlogin = "radicale"\naddress = ""\n\n'
              + cal.format("work", "Work", "#3366cc") + "\n" + cal.format("private", "Private", "#3b8f5a"))
    return config, "shale/login|radicale|password|shale-test-pw\n"


def mail():
    config = ('mail_undo_secs = 10\n\n[[mail_accounts]]\nid = "team"\nname = "Alex"\nhost = "dovecot"\nport = 31993\nuser = "alice@shale.test"\nauth = "Password"\n'
              'security = "ImplicitTls"\nsmtp_host = "dovecot"\nsmtp_port = 31465\nsmtp_security = "ImplicitTls"\nfrom_name = "Alex Winter"\n')
    return config, "shale-addon/shale|mail:team|password|shale-test-pw\n"


def zammad():
    tokens = open(os.path.join(ROOT, "tests", "zammad-env", ".work", "tokens.env")).read()
    token = re.search(r"^AGENT_TOKEN=(\S+)", tokens, re.M).group(1).strip("\"'")
    auth = {"Authorization": f"Token token={token}"}
    zammad_url = "http://127.0.0.1:18095/api/v1/tickets"
    # the tickets of the clip: the seed of the stack has none about room panels
    titles = {t["title"] for t in request(zammad_url + "?per_page=200", headers=auth)}
    for title, body in (("Display flickers", "The panel in room A1|22/224 flickers since Monday."),
                        ("Panel shows the wrong room name", "After the move the sign still names the old room.")):
        if title not in titles:
            request(zammad_url, {"title": title, "group": "2nd Level", "customer_id": "guess:alex.winter@example.org", "tags": "panel",
                                 "article": {"body": body, "type": "note", "internal": False}}, auth)
    config = ('[[addons.zammad.accounts]]\nid = "desk"\nname = "Help desk"\nurl = "http://localhost:18095"\nfolder = "Zammad-Tickets"\nsync_on_start = true\nsync_hours = 1\n'
              'max_file_mb = 25\nask_above = 0\nmax_age_days = 0\nqueries = [{ name = "Room panels", text = "tags:panel", paused = false }]\n')
    return config, f"shale-addon/zammad|desk|token|{token}\n"


def feeds():
    out = os.path.join(ROOT, "tests", "feeds-env", "data", "out")
    text = open(os.path.join(out, "accounts.toml"), encoding="utf-8").read()
    secrets = ""
    # feeds-env.sh names each secret file by the checksum of the attributes it belongs to (put_account)
    for server, handle in re.findall(r'^server = "([^"]+)"\nhandle = "([^"]+)"', text, re.M):
        user = f"social:{len(server)}:{server}:{handle}"
        attributes = f"application\nshale-addon/shale\nserver\n{user}\nuser\nsecret\n"
        key = subprocess.run(["cksum"], input=attributes, capture_output=True, text=True, check=True).stdout.split()[0]
        with open(os.path.join(out, "fake-secrets", key), encoding="utf-8") as f:
            secrets += f"shale-addon/shale|{user}|secret|{f.read()}\n"
    return text, secrets


def request(url, data=None, headers=None, user=None):
    """One call to a test stack on this computer; None for a 404."""
    head = {"Content-Type": "application/json", **(headers or {})}
    if user:
        head["Authorization"] = "Basic " + base64.b64encode(f"{user[0]}:{user[1]}".encode()).decode()
    body = None if data is None else json.dumps(data).encode()
    try:
        with urllib.request.urlopen(urllib.request.Request(url, data=body, headers=head), timeout=60) as r:
            return json.loads(r.read() or "null")
    except urllib.error.HTTPError as e:
        if e.code == 404:
            return None
        raise


FORGE_URL = "http://127.0.0.1:13000"
FORGE_USER = ("shale", "shale-forgejo-test-1")  # the test user of tests/forgejo-env (its README)


def forge_token(scopes):
    body = {"name": "video-" + os.urandom(4).hex(), "scopes": scopes}
    return request(f"{FORGE_URL}/api/v1/users/{FORGE_USER[0]}/tokens", body, user=FORGE_USER)["sha1"]


def forge():
    """Seeds the made-up repository `shale/room-tech` (files and two issues, once) and gives the account a read-only token."""
    api = FORGE_URL + "/api/v1"
    repo = api + "/repos/shale/room-tech"
    if request(repo, user=FORGE_USER) is None:
        request(api + "/user/repos", {"name": "room-tech", "private": True, "auto_init": True, "default_branch": "main", "description": "Panels and screens of the rooms"}, user=FORGE_USER)
        for name, text, message in [("panels.md", "# Panels\n\nOne panel beside each door.\n", "Add the list of panels"),
                                    ("setup.md", "# Setup\n\nFlash, then enter the room number.\n", "Describe the setup of a panel")]:
            request(repo + "/contents/" + name, {"content": base64.b64encode(text.encode()).decode(), "message": message}, user=FORGE_USER)
        for title, text in [("Panel in room A1|22/224 stays dark", "Since Monday. The power supply is on."),
                            ("Show the next booking on the panel", "One line below the room name.")]:
            request(repo + "/issues", {"title": title, "body": text}, user=FORGE_USER)
    # the Forges icon starts hidden: a ribbon that names it shows it
    config = ('[sidebars]\nribbon = ["files", "forge"]\n\n[[addons.forge.accounts]]\nid = "code"\nname = "Team forge"\nurl = "http://127.0.0.1:13000"\nfolder = "Forge"\nkind = "forgejo"\n'
              'repos = [{ name = "shale/room-tech" }]\nsync_on_start = true\nsync_hours = 1\n')
    return config, f"shale-addon/forge|code|token|{forge_token(['read:issue', 'read:repository', 'read:user'])}\n"


def netbox():
    tokens = open(os.path.join(ROOT, "tests", "netbox-env", ".work", "tokens.env"), encoding="utf-8").read()
    token = re.search(r"^NETBOX_VIEWER_V2=(\S+)", tokens, re.M).group(1)
    config = '[[addons.netbox.accounts]]\nid = "dc"\nname = "Inventory"\nurl = "http://localhost:18120"\nfolder = "NetBox"\n'
    return config, f"shale-addon/netbox|dc|token|{token}\n"


def paperless():
    # the admin of the throw-away stack (tests/paperless-env/compose.yaml); the server's address is in the vault's own settings
    token = request("http://127.0.0.1:18100/api/token/", {"username": "admin", "password": "shale-test-pw"})["token"]
    return "", f"shale-paperless|http://localhost:18100|token|{token}\n"


def sync():
    """A vault that is a fresh clone of the seeded `shale/ui-sync`, with the remote as the program in the fence reaches it."""
    vault = os.path.join(OUT, "sync-vault")
    shutil.rmtree(vault, ignore_errors=True)
    token = forge_token(["write:repository", "read:user"])
    header = "Authorization: Basic " + base64.b64encode(f"shale:{token}".encode()).decode()
    env = {**os.environ, "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_SYSTEM": os.devnull, "GIT_TERMINAL_PROMPT": "0",
           "GIT_CONFIG_COUNT": "1", "GIT_CONFIG_KEY_0": "http.extraHeader", "GIT_CONFIG_VALUE_0": header}
    subprocess.run(["git", "clone", "--quiet", FORGE_URL + "/shale/ui-sync.git", vault], check=True, env=env)
    for args in (["remote", "set-url", "origin", "http://localhost:13000/shale/ui-sync.git"], ["config", "user.name", "Alex Winter"], ["config", "user.email", "alex@example.org"], ["config", "credential.username", "shale"]):
        subprocess.run(["git", "-C", vault, *args], check=True, env=env)
    return "", f"shale-git|http://localhost:13000|shale|{token}\n"


def write(path, text):
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, "w") as f:
        f.write(text)
    print(os.path.relpath(path, ROOT))


def main(kinds):
    base = open(os.path.join(SHOTS, "fixtures", "video-settings.toml"), encoding="utf-8").read()
    # top-level keys must stand before the first table of the base settings
    head, sep, tables = base.partition("\n[fonts]")
    for kind in kinds or ["calendar", "mail"]:
        config, secrets = {"calendar": calendar, "mail": mail, "zammad": zammad, "feeds": feeds,
                           "forge": forge, "netbox": netbox, "paperless": paperless, "sync": sync}[kind]()
        top, mark, blocks = config.partition("[[")
        write(os.path.join(OUT, kind + ".toml"), head + "\n" + top + sep + tables + "\n" + mark + blocks)
        if secrets:
            write(os.path.join(OUT, kind + "-secrets"), secrets)


if __name__ == "__main__":
    main(sys.argv[1:])
