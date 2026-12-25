"""How an account gets into Shale for the account points (#1448, part C, DEV-209): the settings file and the pretend keyring, not clicks.

`build(kind, copy, ...)` returns what `ui-env.sh run` needs for one kind: the text of `config.toml` as Shale stores it, the lines of the secrets file (`application|server|user|value`,
the three attributes of src/secrets/addon.rs: the application is `shale-addon/<add-on id>`, the server is the account, the user is the name of the secret), the stacks to attach,
the variables, the mounts and, for a command line point, the arguments. The stack's own test passwords and tokens are read from the copy's folder and go only into a file of the
run folder (mode 0600) that is mounted read-only; they are never printed, logged or recorded. The shapes were read in the source:

  mail      `[[mail_accounts]]` (src/config.rs `MailAccount`), secret `shale-addon/shale | mail:<id> | password`
  calendar  `[[logins]]` (EXT-194), `[[addons.caldav.accounts]]` with the login (src/extension/accounts/model.rs), one `[[calendars]]` of type `addon` per collection (the
            collection id is the calendar's address), secret `shale/login | <login id> | password`
  zammad    `[[addons.zammad.accounts]]` with a query for every ticket and `ask_above = 0` (never ask before a big first sync), secret `shale-addon/zammad | <id> | token`
  forgejo   `[[addons.forge.accounts]]` kind forgejo with `owner/repo` of the seeding, secret `shale-addon/forge | <id> | token` (a token of the copy, made through its API)
  mastodon  the `[[social_accounts]]` entry of `<feeds dir>/out/accounts.toml` for anna and the folder `out/fake-secrets` as the pretend keyring (feeds-env.sh signin)
Where each shape was compared (this checkout): `[[mail_accounts]]` with `MailAccount` (src/config.rs:159) and the fixture tests/ui/fixtures/config/mail-oauth.toml; the keyring
triple (application `shale-addon/<id>`, server = account, user = name) with `Name::triple` (src/secrets/addon.rs:65) and `CORE = "shale"` (src/registry/mod.rs:24), mail's account
`mail:<id>` and name `password` with `mail_name` (src/secrets.rs); `[[logins]]` with `Login` (src/logins.rs:23) and its keyring entry `shale/login|<id>|password` (src/secrets.rs `LOGIN_APP`);
`[[addons.<id>.accounts]]` with `Account::from_value` (src/extension/accounts/model.rs:63, host fields id, name, url, folder, sync_on_start, sync_hours; the rest are the manifest's
`account_schema`: crates/shale-addon-caldav|zammad|forge/manifest.toml); `[[calendars]]` type `addon` with `SourceKind::Addon` (src/calendar/store.rs:28; the collection id is the calendar's
address, as in src/addon_caldav/env_tests.rs); `[[social_accounts]]` is copied as `feeds-env.sh signin` wrote it (`SocialAccountEntry`, src/social/mod.rs:124); `[[chat_accounts]]` with
`ChatAccountEntry` (src/chat/mod.rs:63); the importer id `dokuwiki/import` (crates/shale-addon-dokuwiki/manifest.toml:19, `import.addon` of src/cli/table.rs:192) and the command
`publish xwiki` (sink `push`, manifest.toml:20, `publish.addon` of src/cli/table.rs:117); the sink's password is `credential::store(addon, sink id, field)` (src/extension/sink/net.rs:173).
NOT RUN in Shale: none of these files was loaded by a real Shale.
  matrix    only `enabled_addons`: Shale signs in through the browser (the stack's pretend browser is `xdg-open` in the fence); `acctrun.cli_signin` runs `shale matrix-signin --legacy <address>` before the measured start
  dokuwiki  no account: the command `shale import dokuwiki/import /import --folder <new folder>` (the importer is `dokuwiki/import`, EXT-145)
  xwiki     the vault of the seeding (its `.shale/settings.json` names the sink) and the command `shale publish xwiki`
"""
import json
import os
import re
import tomllib
import urllib.request

import syncwatch

MAIL_USER, MAIL_PASSWORD = "alice@shale.test", "shale-test-pw"
CALDAV_USER, CALDAV_PASSWORD = "shale", "shale-test-pw"
XWIKI_USER, XWIKI_PASSWORD = "shale", "shale-xwiki-env-user-1"  # the test account of tests/xwiki-env/xwiki-env.sh
FORGEJO_USER, FORGEJO_PASSWORD = "shale", "shale-forgejo-test-1"
ZAMMAD_READABLE_BASELINE = 18  # the tickets of the stack's own seed that the agent token reads (1st and 2nd Level; src/addon_zammad/env_tests.rs, READABLE)
ZAMMAD_FOLDER = "Zammad-Mem"  # not a folder the generated vault has: that one holds 60 notes called Zammad-Tickets, which counted as synced before the first start
ADDON_OF = {"calendar": "caldav", "zammad": "zammad", "forgejo": "forge", "matrix": "matrix", "dokuwiki": "dokuwiki", "xwiki": "xwiki"}


def q(text):
    """A TOML basic string."""
    return json.dumps(str(text))


def lit(value):
    """A TOML value of a Python value (strings, numbers, booleans, lists of those and of tables as inline tables)."""
    if isinstance(value, bool):
        return "true" if value else "false"
    if isinstance(value, (int, float)):
        return str(value)
    if isinstance(value, (list, tuple)):
        return "[" + ", ".join(lit(v) for v in value) + "]"
    if isinstance(value, dict):
        return "{ " + ", ".join(f"{k} = {lit(v)}" for k, v in value.items()) + " }"
    return q(value)


def table(header, values):
    return f"[[{header}]]\n" + "".join(f"{k} = {lit(v)}\n" for k, v in values.items()) + "\n"


def read_env_file(path, name):
    """A `NAME=value` line of an env file (tokens.env of a Zammad copy); None when it is not there."""
    try:
        for line in open(path, encoding="utf-8").read().splitlines():
            if line.startswith(name + "="):
                return line.split("=", 1)[1].strip()
    except OSError:
        pass
    return None


# the address of the copy's Synapse inside the fence: its second listener on 443 (stacks.env_of sets SHALE_MATRIX_ENV_PUBLIC_PORT). Not the copy's own port: `shale matrix-signin`
# gives its connection broker port 443 of the typed host only, and a command cannot start the helper again for another port
MATRIX_ADDRESS = "https://matrix.shale.test"


def forgejo_token(port, opener=urllib.request.urlopen, tag=None):
    """A read-only token of the user of the copy, made through its API (plain HTTP on 127.0.0.1); the value is returned and never shown."""
    import base64

    body = json.dumps({"name": "memory-" + (tag or os.urandom(4).hex()), "scopes": ["read:issue", "read:repository", "read:user"]}).encode()
    auth = base64.b64encode(f"{FORGEJO_USER}:{FORGEJO_PASSWORD}".encode()).decode()
    req = urllib.request.Request(f"http://127.0.0.1:{port}/api/v1/users/{FORGEJO_USER}/tokens", data=body, method="POST",
                                 headers={"Authorization": "Basic " + auth, "Content-Type": "application/json"})
    with opener(req, timeout=60) as r:
        return json.loads(r.read())["sha1"]


def social_entry(feeds_dir):
    """The `[[social_accounts]]` block of anna on Mastodon from `out/accounts.toml` (as the text of the file holds it), without the other accounts."""
    text = open(os.path.join(feeds_dir, "out", "accounts.toml"), encoding="utf-8").read()
    blocks = re.split(r"(?m)^(?=\[\[social_accounts\]\])", text)
    mine = [b for b in blocks if b.startswith("[[social_accounts]]") and re.search(r'(?m)^id\s*=\s*"mastodon:anna@', b)]
    if not mine:
        raise ValueError("out/accounts.toml has no Mastodon account of anna")
    return mine[0].rstrip() + "\n"


NO_RELEASE_NOTES = "[updates]\nrelease_notes = false\n"  # a profile with a settings file is not a new install: without this the first start opens the notes in a tab over the view of the point (UPD-033)


def mail_synced(seed):
    """The messages a first sync stores: Trash and Junk are never synced by itself (MAIL-031). `ValueError` when the seeding left messages outside the window, because which folders
    they are in is not said."""
    total = int(seed.get("counts", {}).get("messages", 0))
    in_window = int(seed.get("in_window", total))
    folders = seed.get("folders") or {}
    skipped = int(folders.get("Trash", 0)) + int(folders.get("Junk", 0))
    if skipped and in_window != total:
        raise ValueError(f"mail copy: {total - in_window} messages lie outside the window and {skipped} in Trash and Junk: the count of the sync cannot be told")
    return in_window - skipped


def plan(kind, copy, p, run, secrets_dir, token_of=None):
    """What one run of an account point needs. `copy` is the seeded copy (`stacks.ensure`), `p` the point, `run` the run-wide table, `secrets_dir` where the
    files with passwords may be written; `token_of(name)` gives a token (tests put a fake)."""
    seed = copy.get("seed") or {}
    cfg, secrets, env, mounts, stacks = [], [], [], [], []
    out = {"kind": kind, "cli": None, "stack_args": [], "expect": {}, "feeds": [], "views": [], "addons": [ADDON_OF[kind]] if kind in ADDON_OF else [], "workload": "none"}
    if kind == "mail":
        stacks, env = ["mail"], ["SSL_CERT_FILE=/certs/mail/ca.crt"]
        cfg.append(table("mail_accounts", {"id": "mem-mail", "name": "Memory mail", "host": "dovecot", "port": 31993, "user": MAIL_USER, "auth": "Password", "security": "ImplicitTls"}))
        secrets.append(f"shale-addon/shale|mail:mem-mail|password|{MAIL_PASSWORD}")
        out["expect"] = {"sign": "mail-index", "count": mail_synced(seed), "account": "mem-mail"}
    elif kind == "calendar":
        stacks, base = ["caldav"], "https://radicale:5232"
        out["views"] = ["calendar"]
        cfg.append(table("logins", {"id": "mem-radicale", "name": "Memory Radicale", "url": base, "user": CALDAV_USER}))
        cfg.append("[[addons.caldav.accounts]]\n" + "".join(f"{k} = {lit(v)}\n" for k, v in {"id": "mem-cal", "name": "Memory calendars", "url": base + "/", "folder": "Calendar", "sync_on_start": True, "sync_hours": 1, "login": "mem-radicale", "address": ""}.items()) + "\n")
        for c in sorted((seed.get("calendars") or {"cal-01": 0, "cal-02": 0, "cal-03": 0, "cal-04": 0})):
            cfg.append(table("calendars", {"id": "mem-" + c, "name": "Memory " + c, "color": "#3366cc", "enabled": True, "sync_minutes": 15, "type": "addon", "addon": "caldav", "account": "mem-cal", "collection": f"{base}/{CALDAV_USER}/{c}/"}))
        secrets.append(f"shale/login|mem-radicale|password|{CALDAV_PASSWORD}")
        mounts.append(("tests/caldav-env/certs/ca.crt", "/etc/ssl/certs/ca-certificates.crt", "ro"))  # the helper gets no SSL_CERT_FILE
        cals = sorted(seed.get("calendars") or {"cal-01": 0, "cal-02": 0, "cal-03": 0, "cal-04": 0})
        # the window polls every source that was never loaded by itself (`due_sources`, src/app.rs:4722), the helper asks Radicale once per collection: its log is the proof
        out["expect"] = {"sign": "server-log", "count": int(seed.get("in_window", 0)), "helper": "helper:caldav", "project": copy.get("project"), "service": "radicale",
                         "patterns": [rf"(REPORT|PROPFIND) request for '/{CALDAV_USER}/{c}/?'" for c in cals]}
    elif kind == "zammad":
        stacks = ["zammad"]
        token = read_env_file(os.path.join(copy["dir"], ".work", "tokens.env"), "AGENT_TOKEN")
        if not token:
            raise ValueError("the Zammad copy has no AGENT_TOKEN (its `up` did not finish)")
        cfg.append("[[addons.zammad.accounts]]\n" + "".join(f"{k} = {lit(v)}\n" for k, v in {"id": "mem-zammad", "name": "Memory Zammad", "url": "http://localhost:18095", "folder": ZAMMAD_FOLDER, "sync_on_start": True, "sync_hours": 1,
                                                                                         "queries": [{"name": "all", "text": "state.name:*", "paused": False}], "max_file_mb": 25, "ask_above": 0, "max_age_days": 0}.items()) + "\n")
        secrets.append(f"shale-addon/zammad|mem-zammad|token|{token}")
        out["claims"] = ["zammad"]  # its accounts are synced by the scheduler, which runs only on the computer the vault names (EXT-105)
        out["expect"] = {"sign": "notes", "count": ZAMMAD_READABLE_BASELINE + int(seed.get("tickets_made_here", 0)), "folder": ZAMMAD_FOLDER, "helper": "helper:zammad"}
    elif kind == "forgejo":
        stacks, env = ["forgejo"], ["SSL_CERT_FILE=/certs/forgejo/ca.crt"]
        repos = sorted((seed.get("issues_per_repo") or {}))
        token = (token_of or (lambda name: forgejo_token(copy["port"])))("forgejo")
        cfg.append("[[addons.forge.accounts]]\n" + "".join(f"{k} = {lit(v)}\n" for k, v in {"id": "mem-forge", "name": "Memory forge", "url": "https://forgejo:3443", "folder": "Forge", "sync_on_start": True, "sync_hours": 1, "kind": "forgejo",
                                                                                      "repos": [{"name": f"{FORGEJO_USER}/{r}"} for r in repos]}.items()) + "\n")
        secrets.append(f"shale-addon/forge|mem-forge|token|{token}")
        mounts.append(("tests/forgejo-env/certs/ca.crt", "/etc/ssl/certs/ca-certificates.crt", "ro"))
        out["views"] = ["forge"]  # a forge tab (`{"view": "forge"}`) is restored; a ForgeRef is not saved, so clicks in its tree choose the repository (forgeview.py)
        out["repo"] = f"{FORGEJO_USER}/{repos[0]}" if repos else ""  # the first favourite of the tree (they are sorted by name), whose Issues list is scrolled
        out["workload"] = "forge"
        out["requires"] = ["forge"]  # the Forges icon of the ribbon, which the clicks start at, is drawn only in a vault that records the add-on (FRG-301)
        # the proof is the server's log of the LIST requests of the view (`limit=30&page=N`, syncwatch.FORGE_LIST), not the background "did anything change" request (`limit=1&since=`)
        out["expect"] = {"sign": "server-log", "count": int(seed.get("counts", {}).get("issues", 0)), "helper": "helper:forge", "project": copy.get("project"), "service": "forgejo",
                         "patterns": [syncwatch.FORGE_LIST], "pages_of": syncwatch.FORGE_LIST}
    elif kind == "mastodon":
        stacks, env = ["feeds"], ["SSL_CERT_FILE=/certs/feeds/ca.crt", "FAKE_SECRET_DIR=/fake-secrets"]
        entry = social_entry(copy["dir"])
        cfg.append(entry)
        out["feeds"] = [{"account": tomllib.loads(entry)["social_accounts"][0]["id"], "feed": "home"}]  # the Feeds tab that the vault's state file restores
        mounts.append((os.path.join(copy["dir"], "out", "fake-secrets"), "/fake-secrets", "ro"))
        out["expect"] = {"sign": "posts-index", "count": min(int(seed.get("counts", {}).get("posts", 0)), run["post_index_keep"])}
        out["workload"] = "scroll"
    elif kind == "matrix":
        stacks, env = ["matrix"], ["SSL_CERT_FILE=/certs/matrix/ca.crt"]
        out["expect"] = {"sign": "quiet", "count": int(seed.get("counts", {}).get("messages", 0)), "helper": "helper:matrix"}
        out["workload"] = "cli-signin"
        out["address"] = MATRIX_ADDRESS
    elif kind == "dokuwiki":
        mounts.append((copy["dir"], "/import", "ro"))
        out["cli"] = ["import", "dokuwiki/import", "/import", "--folder", "DokuWiki", "--vault", "/vault"]
        out["expect"] = {"sign": "cli-notes", "count": int(seed.get("counts", {}).get("pages", 0)), "folder": "DokuWiki"}
    elif kind == "xwiki":
        stacks = ["xwiki"]
        out["cli"] = ["publish", "xwiki", "--vault", "/vault"]
        # the sink's password: `credential::store(addon, sink id, field)` (src/extension/sink/net.rs), the user and URL are in the vault's settings (the seeding wrote them);
        # inside the fence the server is `localhost:18190` whatever the port of the copy, because ui-env forwards that port to `xwiki:8080`
        secrets.append(f"shale-addon/xwiki|push|password|{XWIKI_PASSWORD}")
        out["expect"] = {"sign": "cli-rest", "count": int(seed.get("counts", {}).get("pages", 0)), "port": copy.get("port"), "space": "MemorySeed"}
    out["blocks"] = cfg
    out["config"] = "".join(["enabled_addons = " + lit(out["addons"]) + "\n\n" if out["addons"] else ""] + cfg + [NO_RELEASE_NOTES])
    out["secrets"], out["env"], out["mounts"], out["stacks"] = secrets, env, mounts, stacks
    if copy.get("project") and stacks:
        out["stack_args"] += ["--stack-project", f"{stacks[0]}={copy['project']}"]
    if kind in ("matrix", "mastodon") and copy.get("dir"):
        out["stack_args"] += ["--stack-dir", f"{stacks[0]}={copy['dir']}"]
    return out


def write_private(path, text):
    """A file of the run folder with a secret in it: mode 0600, never anywhere else."""
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, "w") as f:
        f.write(text)
    return path


# ---------------------------------------------------------------- the settings file as Shale wrote it, changed for the archive (D14)


def dump_toml(d, prefix=""):
    """TOML text of a dict of scalars, lists of scalars, tables and lists of tables (what Shale's settings file is made of)."""
    flat = [f"{k} = {lit(v)}\n" for k, v in d.items() if not isinstance(v, dict) and not (isinstance(v, list) and v and all(isinstance(x, dict) for x in v))]
    out = "".join(flat)
    for k, v in d.items():
        name = f"{prefix}.{k}" if prefix else k
        if isinstance(v, dict):
            out += f"\n[{name}]\n" + dump_toml(v, name)
        elif isinstance(v, list) and v and all(isinstance(x, dict) for x in v):
            for x in v:
                out += f"\n[[{name}]]\n" + dump_toml(x, name)
    return out


def switch_archive_on(path, room, consent_date):
    """The settings file of the signed-in profile with the consent of the account and the room in its automatic archive from the beginning (`since` 0), in the
    shape of `ChatAccountEntry` (src/chat/mod.rs, src/chat/archive/mod.rs). Raises `ValueError` when the file has no chat account (the sign-in did not happen)."""
    import tomllib

    with open(path, "rb") as f:
        cfg = tomllib.load(f)
    accts = cfg.get("chat_accounts") or []
    if not accts:
        raise ValueError("the settings have no chat account: the sign-in did not happen")
    accts[0]["archive_consent"] = consent_date
    accts[0]["auto_archive"] = [{"room": room, "since": 0}]
    write_private(path, dump_toml(cfg))


def matrix_room(copy, name, opener=urllib.request.urlopen):
    """The id of the room called `name` that anna is in, from the server of the copy (its own CA, 127.0.0.1): anna's token is made by `matrix-env.sh token anna`."""
    import ssl
    import subprocess

    script = os.path.join(copy["root"], "tests", "matrix-env", "matrix-env.sh")
    env = {**os.environ, **copy["env"]}
    token = subprocess.run([script, "token", "anna"], capture_output=True, text=True, env=env, timeout=120).stdout.strip()
    ctx = ssl.create_default_context(cafile=os.path.join(copy["dir"], "certs", "ca.crt"))

    def get(path):
        req = urllib.request.Request(f"https://127.0.0.1:{copy['port']}/_matrix/client/v3{path}", headers={"Authorization": "Bearer " + token})
        with opener(req, timeout=60, context=ctx) as r:
            return json.loads(r.read())

    for room in get("/joined_rooms")["joined_rooms"]:
        try:
            if get(f"/rooms/{urllib.request.quote(room, safe='')}/state/m.room.name").get("name", "").split()[:len(name.split())] == name.split():  # the seeding adds words to the name: "Mem Room 0000 Repeat invoice ..."
                return room
        except OSError:
            continue
    raise ValueError(f"anna is in no room called {name}")


# ---------------------------------------------------------------- several accounts in one profile (E2, F, G; DEV-216)

CA_BUNDLE = "/etc/ssl/certs/ca-certificates.crt"  # one file in the container that holds every CA of the run: the helpers read it, and so does Shale through SSL_CERT_FILE
JOINT_ORDER = ("mail", "matrix", "mastodon", "calendar", "zammad", "forgejo")


CHECKOUT_CA = {"mail": "tests/mail-env/certs/ca.crt", "calendar": "tests/caldav-env/certs/ca.crt", "forgejo": "tests/forgejo-env/certs/ca.crt"}


def ca_file_of(kind, copy, root):
    """The CA file of a stack's copy on the host (None: the stack speaks plain http): the checkout's own for mail, CalDAV and Forgejo, the copy's `certs/` for Matrix and Mastodon."""
    if kind in ("matrix", "mastodon"):
        return os.path.join(copy["dir"], "certs", "ca.crt")
    return os.path.join(root, CHECKOUT_CA[kind]) if kind in CHECKOUT_CA else None


def append_cas(bundle, ca_files):
    """Adds the certificates of `ca_files` to the bundle of the Matrix copy (`<copy>/certs/ca-bundle.crt`, a file of our own copy: ui-env mounts it over the system bundle for
    the matrix stack, and only one file can be mounted there). A certificate that is in the bundle already is not added again. Returns how many were added."""
    with open(bundle, encoding="utf-8") as f:
        text = f.read()
    added = 0
    for path in ca_files:
        with open(path, encoding="utf-8") as f:
            pem = f.read().strip()
        if pem and pem not in text:
            text = text.rstrip("\n") + "\n" + pem + "\n"
            added += 1
    if added:
        tmp = bundle + ".tmp"
        with open(tmp, "w", encoding="utf-8") as f:
            f.write(text)
        os.replace(tmp, bundle)
    return added


def plan_joint(kinds, copies, p, run, secrets_dir, extra_addons=(), root=None, token_of=None):
    """What one run with several accounts needs: the plans of the kinds, merged. One settings file (`enabled_addons` of the helpers of the accounts and of the switched-on add-ons that
    have no account here, then every block), one secrets file, the stacks and their copies, one CA bundle (the Matrix copy's, with the others' certificates added: `ca_bundle` is
    its place and `ca_files` the certificates to add) in place of one `SSL_CERT_FILE` and one CA mount for each stack, the keyring of Mastodon's copy merged into the profile
    (`fake_secrets`) instead of `FAKE_SECRET_DIR` (which would hide the other accounts' secrets), and per kind its expectation and workload. `ValueError` when Matrix is not
    among the kinds (its bundle is the one that ui-env mounts) or a kind is not known."""
    import drivers

    root = root or drivers.ROOT
    if "matrix" not in kinds:
        raise ValueError("a joint run needs the Matrix copy: its CA bundle is the one that ui-env mounts over the system's, and the other certificates are added to it")
    subs = {k: plan(k, copies[k], p, run, secrets_dir, token_of) for k in JOINT_ORDER if k in kinds}
    if set(kinds) - set(subs):
        raise ValueError("a joint run knows the kinds " + ", ".join(JOINT_ORDER))
    addons = sorted({a for sp in subs.values() for a in sp["addons"]} | set(extra_addons))
    out = {"kind": "joint", "cli": None, "kinds": list(subs), "parts": {k: sp["expect"] for k, sp in subs.items()}, "workloads": {k: sp["workload"] for k, sp in subs.items()},
           "addons": addons, "feeds": [f for sp in subs.values() for f in sp["feeds"]], "views": [], "workload": "joint", "expect": {"sign": "joint", "count": 1}, "address": subs["matrix"].get("address"), "repo": subs.get("forgejo", {}).get("repo", "")}
    out["config"] = "enabled_addons = " + lit(addons) + "\n\n" + "".join(b for sp in subs.values() for b in sp["blocks"]) + NO_RELEASE_NOTES
    out["secrets"] = [x for sp in subs.values() for x in sp["secrets"]]
    out["env"] = [f"SSL_CERT_FILE={CA_BUNDLE}"] + [e for sp in subs.values() for e in sp["env"] if not e.startswith(("SSL_CERT_FILE=", "FAKE_SECRET_DIR="))]
    out["mounts"] = [m for sp in subs.values() for m in sp["mounts"] if m[1] not in (CA_BUNDLE, "/fake-secrets")]
    out["stacks"] = [st for sp in subs.values() for st in sp["stacks"]]
    out["stack_args"] = [a for sp in subs.values() for a in sp["stack_args"]]
    out["fake_secrets"] = os.path.join(copies["mastodon"]["dir"], "out", "fake-secrets") if "mastodon" in subs else None
    out["ca_bundle"] = os.path.join(copies["matrix"]["dir"], "certs", "ca-bundle.crt")
    out["ca_files"] = [f for k in subs if k != "matrix" for f in [ca_file_of(k, copies[k], root)] if f]
    out["requires"] = sorted({r for sp in subs.values() for r in sp.get("requires", ())})
    out["claims"] = sorted({r for sp in subs.values() for r in sp.get("claims", ())})
    return out
