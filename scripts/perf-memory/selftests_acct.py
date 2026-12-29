"""The tests of part C of the memory harness (#1448, DEV-208, DEV-209), TAP lines through `selftests.run_all`.

Fakes only: a fake `podman` and fake stack scripts are a function (`runner`) that records the commands and answers; the processes of a container are a folder
of files in the shape of /proc (`FakeProc`); the stores of Shale are files of a temporary folder; servers are not started. No test looks at the clock (DEV-130).
"""
import json
import os
import sqlite3
import tomllib

import accounts
import charts
import drivers
import fence
import memdata
import memory
import memsample as ms
import runenv
import stacks
import syncwatch
from selftests import Counter, FakeProc, P, Tmp, sample_record, test, write


# ---------------------------------------------------------------- the copies of the stacks


class FakeEngine:
    """A runner that records every command: images that exist, containers and volumes of a project, the result line of the seeding."""

    def __init__(self, images=(), seed_rc=0, real_seed=False):
        self.images, self.seed_rc, self.cmds, self.projects, self.real_seed = set(images), seed_rc, [], {}, real_seed

    def __call__(self, cmd, env=None, timeout=None, cwd=None):
        self.cmds.append((list(cmd), dict(env or {})))
        word = cmd[0] if cmd[0] in ("podman", "docker") else os.path.basename(cmd[0])
        if word == "podman" and cmd[1:3] == ["image", "exists"]:
            return (0 if cmd[3] in self.images else 1), "", ""
        if word == "podman" and cmd[1] in ("ps", "volume"):
            return 0, "", ""
        if cmd[1].endswith("seed.py") and self.real_seed:  # the real seeding with its own refusals; only podman and the env scripts are fake
            import subprocess

            p = subprocess.run(cmd, capture_output=True, text=True, env=env, timeout=300)
            return p.returncode, p.stdout, p.stderr
        if cmd[1].endswith("seed.py"):
            folder = cmd[cmd.index("--dir") + 1]  # the real seeding's refusal (DEV-192), also for the fake
            if cmd[2] in stacks.OWN_FOLDER and os.path.isdir(folder) and os.listdir(folder) and not os.path.exists(os.path.join(folder, ".shale-memory-seed")):
                return 2, "", "seed: refused: --dir is not empty and was not made by this seeding (no .shale-memory-seed)\n"
            os.makedirs(folder, exist_ok=True)
            write(folder, ".shale-memory-seed", "{}")
            line = json.dumps({"kind": cmd[2], "size": cmd[4], "complete": self.seed_rc == 0, "counts": {"messages": 20}, "in_window": 20})
            return self.seed_rc, line + "\n", "" if self.seed_rc == 0 else "seed: failed: the server said no\n"
        return 0, "", ""


def fake_root(tmp, kind="mail", image="docker.io/test/dovecot:1"):
    root = os.path.join(tmp, "checkout")
    stack = stacks.KINDS[kind]["stack"]
    os.makedirs(os.path.join(root, "tests", f"{stack}-env"))
    write(os.path.join(root, "tests", f"{stack}-env"), "compose.yaml", f"services:\n  a:\n    image: {image}\n  b:\n    image: ${{B_IMAGE:-docker.io/test/b:2}}\n  c:\n    image: ${{NODEFAULT}}\n")
    return root


def pool_for(tmp, engine, kind):
    """A pool whose checkout has the compose file of the kind's stack (the dokuwiki seeding has no stack: the mail one stands in for the images)."""
    sp, root = pool(tmp, engine, kind if stacks.KINDS[kind]["stack"] else "mail")
    os.symlink(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), os.path.join(root, "scripts"))
    return sp


def pool(tmp, engine, kind="mail", **kw):
    root = fake_root(tmp, kind)
    os.makedirs(os.path.join(tmp, "runs"), exist_ok=True)
    return stacks.Stacks(root, runenv.RunFolders(os.path.join(tmp, "runs"), home="/nonexistent-home"), runner=engine, **kw), root


# spec: DEV-209
@test
def an_image_that_is_not_here_skips_the_kind_by_name_and_starts_nothing():
    """a missing image: the kind is skipped with the image's name, nothing is pulled, no stack is started, no folder is made"""
    with Tmp() as tmp:
        eng = FakeEngine(images={"docker.io/test/dovecot:1"})
        sp, _ = pool(tmp, eng)
        try:
            sp.ensure("mail", "small", "2026-12-01", 100)
            raise AssertionError("must be skipped")
        except stacks.StackSkipped as e:
            assert "docker.io/test/b:2" in str(e) and "dovecot" not in str(e) and "NODEFAULT" not in str(e), str(e)
        assert not any(c[0] != "podman" or c[1] not in ("image",) for c, _ in eng.cmds), eng.cmds
        assert not any("pull" in c for c, _ in eng.cmds) and os.listdir(os.path.join(tmp, "runs")) == []
        assert stacks.images_of(os.path.join(tmp, "checkout", "tests", "mail-env", "compose.yaml")) == ["docker.io/test/dovecot:1", "docker.io/test/b:2"]


# spec: DEV-209
@test
def a_copy_is_made_in_the_order_of_its_kind_with_its_own_project_port_and_folder():
    """mail and calendar: seed, then up; matrix: up, e2ee, seed; the project is shale-<stack>-mem-<size>, the data are in the copy's folder"""
    with Tmp() as tmp:
        eng = FakeEngine(images={"docker.io/test/dovecot:1", "docker.io/test/b:2"})
        sp, root = pool(tmp, eng)
        copy = sp.ensure("mail", "small", "2026-12-01", 100)
        order = [("seed" if c[1].endswith("seed.py") else c[1]) for c, _ in eng.cmds if c[0] != "podman"]
        assert order == ["seed", "up"], order
        assert copy["project"] == "shale-mail-mem-small" and copy["port"] == 11110 and copy["env"]["SHALE_MAIL_ENV_PROJECT"] == "shale-mail-mem-small"
        assert copy["env"]["SHALE_MAIL_ENV_DATA"].startswith(copy["dir"]) and copy["env"]["SHALE_MAIL_ENV_PORT_OFFSET"] == str(11110 - 10993)
        seed = [c for c, _ in eng.cmds if len(c) > 1 and c[1].endswith("seed.py")][0]
        assert seed[seed.index("--project") + 1] == "shale-mail-mem-small" and "--now" in seed and seed[seed.index("--dir") + 1] == copy["dir"]
        assert sp.ensure("mail", "small", "2026-12-01", 100) is copy and len([1 for c, _ in eng.cmds if len(c) > 1 and c[1].endswith("seed.py")]) == 1
        eng2 = FakeEngine(images={"docker.io/test/dovecot:1", "docker.io/test/b:2"})
        sp2, _ = pool(os.path.join(tmp, "m"), eng2, kind="matrix", tools={"matrix-seed": "/x/matrix-seed"}) if os.makedirs(os.path.join(tmp, "m")) is None else (None, None)
        copy2 = sp2.ensure("matrix", "tiny", "2026-12-01", 100)
        order2 = [("seed" if c[1].endswith("seed.py") else c[1]) for c, _ in eng2.cmds if c[0] != "podman"]
        assert order2 == ["up", "e2ee", "seed"] and copy2["env"]["SHALE_MATRIX_ENV_DIR"] == copy2["dir"] and copy2["port"] == 19448


# spec: DEV-209
@test
def a_copy_is_taken_away_by_its_own_project_only_and_a_failed_seeding_is_not_tried_again():
    """release: `reset` of a project of ours (shale-<stack>-mem-) with our marker, the folder is gone; the normal project is never reset; a failed seeding records the reason"""
    with Tmp() as tmp:
        eng = FakeEngine(images={"docker.io/test/dovecot:1", "docker.io/test/b:2"})
        sp, _ = pool(tmp, eng)
        copy = sp.ensure("mail", "small", "2026-12-01", 100)
        sp.release(copy)
        resets = [c for c, _ in eng.cmds if c[0] != "podman" and c[1:2] == ["reset"]]
        assert len(resets) == 1 and not os.path.exists(copy["dir"]) and os.listdir(os.path.join(tmp, "runs")) == []
        assert stacks.ours("shale-mail-mem-small", "mail") and not stacks.ours("shale-mail-env", "mail") and not stacks.ours("shale-caldav-mem-x", "mail") and not stacks.ours("shale-mail-mem-", "mail")
        normal = {"kind": "mail", "size": "small", "dir": os.path.join(tmp, "runs"), "outer": os.path.join(tmp, "runs"), "project": "shale-mail-env", "env": {}, "key": ("x",)}
        before = len(eng.cmds)
        assert sp.release(normal) is False and len(eng.cmds) == before  # no marker, not ours: nothing is run
        bad = FakeEngine(images={"docker.io/test/dovecot:1", "docker.io/test/b:2"}, seed_rc=1)
        sp2, _ = pool(os.path.join(tmp, "b"), bad) if os.makedirs(os.path.join(tmp, "b")) is None else (None, None)
        for _ in range(2):
            try:
                sp2.ensure("mail", "medium", "2026-12-01", 100)
                raise AssertionError("must fail")
            except stacks.StackFailed as e:
                assert "seeding mail medium failed" in str(e) and "the server said no" in str(e)
        assert len([1 for c, _ in bad.cmds if len(c) > 1 and c[1].endswith("seed.py")]) == 2  # the one run of the seeding that is tried twice, and the second ensure did not try again
        assert os.listdir(os.path.join(tmp, "b", "runs")) == []


# spec: DEV-209, DEV-213
@test
def the_kinds_that_cannot_be_measured_here_are_skipped_with_the_reason():
    """xwiki has no copy, zammad needs the upstream folder (no download), matrix needs the matrix-seed tool; each is `skipped` with what is missing"""
    with Tmp() as tmp:
        eng = FakeEngine(images={"docker.io/test/dovecot:1", "docker.io/test/b:2"})
        os.environ["SHALE_XWIKI_ENV_CACHE"] = os.path.join(tmp, "nocache")
        for kind, word in (("xwiki", "offline snapshot"), ("zammad", "--zammad-upstream"), ("matrix", "--tool matrix-seed")):
            d = os.path.join(tmp, kind)
            os.makedirs(d)
            sp, _ = pool(d, eng, kind=kind) if kind != "xwiki" else pool(d, eng, kind="mail")
            try:
                sp.ensure(kind, "small" if kind != "matrix" else "tiny", "2026-12-01", 10)
                raise AssertionError(kind)
            except stacks.StackSkipped as e:
                assert word in str(e), (kind, str(e))
        assert not [c for c, _ in eng.cmds if c[0] != "podman"]
        del os.environ["SHALE_XWIKI_ENV_CACHE"]


# spec: DEV-209
@test
def a_stack_copy_that_a_crash_left_is_taken_away_at_the_next_start_by_its_marker():
    """stale: a folder of the harness with the stack marker and a dead process is reset and removed; one whose process lives, and one without a marker, stay"""
    with Tmp() as tmp:
        eng = FakeEngine(images=set())
        sp, _ = pool(tmp, eng)
        runs = os.path.join(tmp, "runs")
        for name, pid, start in (("shale-memory-dead", 999999, 1), ("shale-memory-live", os.getpid(), runenv.start_ticks(os.getpid())), ("shale-memory-nomarker", 0, 0)):
            os.makedirs(os.path.join(runs, name))
            if name != "shale-memory-nomarker":
                write(os.path.join(runs, name), stacks.STACK_MARKER, json.dumps({"kind": "mail", "size": "small", "project": "shale-mail-mem-small", "pid": pid, "start": start}))
        assert sp.stale(runs) == ["shale-memory-dead"]
        assert sorted(os.listdir(runs)) == ["shale-memory-live", "shale-memory-nomarker"]
        assert len([c for c, _ in eng.cmds if c[0] != "podman" and c[1:2] == ["reset"]]) == 1


# ---------------------------------------------------------------- the container: a second proof


def container_tree(tmp):
    """The host's /proc with a container: conmon 50 (not ours) -> sh 60 (first process) -> xvfb-run 61 -> shale 62 (HOME /profile/home) -> helper 63, git 64 (HOME /profile/home);
    Xvfb 65 and socat 66 below the first process; a shale 70 of another container (HOME /profile/home too) below conmon 51."""
    fp = FakeProc(os.path.join(tmp, "proc"))
    fp.add(1, 0, "systemd", "systemd", start=1)
    fp.add(50, 1, "conmon", "conmon", start=500, kids=(60,))
    fp.add(60, 50, "sh", "sh", start=600, kids=(61, 65, 66), home="/profile/home")
    fp.add(61, 60, "sh", "sh", start=610, kids=(62,), home="/profile/home")
    fp.add(62, 61, "shale", "shale", start=620, ticks=100, home="/profile/home", pss=400000, kids=(63, 64), vm=(3000000, 3500000, 500000))
    fp.add(63, 62, "shale-source-matrix", "shale-source-matrix", start=630, ticks=200, home="/profile/home", pss=80000)
    fp.add(64, 62, "git", "git", start=640, home="/profile/home", pss=3000)
    fp.add(65, 60, "Xvfb", "Xvfb", start=650, pss=20000, home="/profile/home")
    fp.add(66, 60, "socat", "socat", start=660, pss=1000, home="/profile/home")
    fp.add(51, 1, "conmon", "conmon", start=510, kids=(70,))
    fp.add(70, 51, "shale", "shale", start=700, home="/profile/home", pss=999999)
    return fp


def info_of(pid=60, name="shale-ui-run-mem-rabc", token="rabc", source="/run/x/profile"):
    return {"Name": "/" + name, "State": {"Running": True, "Pid": pid}, "Config": {"Labels": {fence.LABEL: token}}, "Mounts": [{"Destination": "/profile", "Source": source}, {"Destination": "/vault", "Source": "/other"}]}


# spec: DEV-210
@test
def the_container_must_be_ours_by_name_label_and_mount():
    """prove_container: the name, the label of this run and /profile mounted from this run's folder; each wrong one is refused with its reason"""
    with Tmp() as tmp:
        prof = os.path.join(tmp, "profile")
        os.makedirs(prof)
        good = info_of(source=prof)
        assert fence.prove_container(good, "shale-ui-run-mem-rabc", "rabc", prof) is good
        for bad, word in ((info_of(name="shale-ui-run-mem-other", source=prof), "name"), (info_of(token="r999", source=prof), "label"), (info_of(source="/elsewhere"), "mounted from"), (None, "name")):
            try:
                fence.prove_container(bad, "shale-ui-run-mem-rabc", "rabc", prof)
                raise AssertionError(word)
            except fence.FenceError as e:
                assert word in str(e), str(e)


# spec: DEV-210
@test
def only_the_shale_below_our_containers_first_process_is_read_and_nothing_else_of_it():
    """root_of finds the topmost shale below the first pid; the root check accepts it and refuses another container's shale, a reused first pid, a helper and Xvfb; only the shale subtree is sampled"""
    with Tmp() as tmp:
        fp = container_tree(tmp)
        fs = ms.ProcFS(fp.root)
        info = info_of()
        assert fence.root_of(fs, info) == 62
        st, _ = fs.stat(60)
        check = ms.container_root_check(60, st["start"])
        assert check(fs, 62) == (62, 620)
        for pid in (70, 63, 65, 50):
            try:
                check(fs, pid)
                raise AssertionError(pid)
            except ms.Refused:
                pass
        try:
            ms.container_root_check(60, 12345)(fs, 62)
            raise AssertionError("a reused pid")
        except ms.Refused as e:
            assert "gone or is another process" in str(e)
        s = ms.Sampler([62], "/profile", P, fs=fs, clock=Counter(), root_check=check, home_ok=lambda h: h == fence.HOME_IN or h.startswith("/profile/"))
        s.step()
        got = {m.kind for m in s.members.values()}
        assert got == {"shale", "helper:matrix", "program:git"}, got  # Xvfb, socat, sh and the other container's shale are not in it
        assert s.series[-1]["total"] == 400000 + 80000 + 3000 and fence.inner_pid(fs, 62) is None


# spec: DEV-210
@test
def the_inner_pid_comes_from_nspid_and_a_stale_container_is_removed_by_name_and_label():
    """inner_pid reads the last number of NSpid; remove_stale removes only containers with our label AND our name prefix"""
    with Tmp() as tmp:
        fp = container_tree(tmp)
        write(os.path.join(fp.root, "62"), "status", "Name:\tshale\nNSpid:\t4242\t17\nVmSize:\t1 kB\n")
        assert fence.inner_pid(ms.ProcFS(fp.root), 62) == 17
        seen = []

        def run(cmd, env=None, timeout=None):
            seen.append(cmd)
            if cmd[1] == "ps":
                return 0, "shale-ui-run-mem-rold\nshale-ui-run-1234\nshale-mail-env-dovecot-1\n", ""
            return 0, "", ""

        assert fence.remove_stale(run, "podman") == ["shale-ui-run-mem-rold"]
        assert [c for c in seen if c[1] == "rm"] == [["podman", "rm", "-f", "-t", "0", "shale-ui-run-mem-rold"]] and f"label={fence.LABEL}" in seen[0]


# spec: DEV-210
@test
def the_command_of_the_container_has_our_name_label_and_profile():
    """Fence.command: ui-env.sh run with the name, the label, the profile folder, the options and the program's arguments after --"""
    f = fence.Fence("/x/ui-env.sh", "podman", None, "rabc", "/var/tmp/p")
    cmd = f.command(["--stacks", "mail"], ["--vault", "/vault"])
    assert cmd[:2] == ["/x/ui-env.sh", "run"] and cmd[cmd.index("--name") + 1] == "shale-ui-run-mem-rabc" and cmd[cmd.index("--label") + 1] == f"{fence.LABEL}=rabc"
    assert cmd[cmd.index("--profile") + 1] == "/var/tmp/p" and cmd[cmd.index("--") + 1:] == ["--vault", "/vault"] and cmd.index("--stacks") < cmd.index("--")


# ---------------------------------------------------------------- the accounts


def seeded(kind, tmp, **extra):
    d = os.path.join(tmp, kind)
    os.makedirs(os.path.join(d, ".work"), exist_ok=True)
    return {"kind": kind, "size": "small", "dir": d, "project": f"shale-{stacks.KINDS[kind]['stack']}-mem-small" if stacks.KINDS[kind]["stack"] else None, "port": 12345, "env": {}, "root": tmp, "seed": extra}


RUN = {"post_index_keep": 10000}


def parse(plan):
    return tomllib.loads(plan["config"])


# spec: DEV-210
@test
def mail_and_calendar_accounts_are_in_the_settings_and_the_keyring_not_clicked():
    """mail: [[mail_accounts]] and the keyring line of mail:<id>; calendar: a login, the add-on's account and one calendar of type addon per collection; the CA over the system's bundle for the helper"""
    with Tmp() as tmp:
        pm = accounts.plan("mail", seeded("mail", tmp, in_window=900, counts={"messages": 1000}), {}, RUN, tmp)
        cfg = parse(pm)
        acct = cfg["mail_accounts"][0]
        assert acct["host"] == "dovecot" and acct["port"] == 31993 and acct["auth"] == "Password" and acct["user"] == "alice@shale.test"
        assert pm["secrets"] == ["shale-addon/shale|mail:mem-mail|password|shale-test-pw"] and "shale-test-pw" not in pm["config"]
        assert pm["expect"] == {"sign": "mail-index", "count": 900, "account": "mem-mail"} and pm["stacks"] == ["mail"] and "SSL_CERT_FILE=/certs/mail/ca.crt" in pm["env"]
        assert pm["stack_args"] == ["--stack-project", "mail=shale-mail-mem-small"]
        pc = accounts.plan("calendar", seeded("calendar", tmp, in_window=100, calendars={"cal-01": 25, "cal-02": 25}), {}, RUN, tmp)
        cfg = parse(pc)
        assert cfg["enabled_addons"] == ["caldav"] and cfg["logins"][0]["id"] == "mem-radicale" and cfg["addons"]["caldav"]["accounts"][0]["login"] == "mem-radicale"
        assert [c["collection"] for c in cfg["calendars"]] == ["https://radicale:5232/shale/cal-01/", "https://radicale:5232/shale/cal-02/"] and all(c["type"] == "addon" and c["account"] == "mem-cal" for c in cfg["calendars"])
        assert pc["secrets"] == ["shale/login|mem-radicale|password|shale-test-pw"] and pc["mounts"][0][1] == "/etc/ssl/certs/ca-certificates.crt" and pc["mounts"][0][2] == "ro"


# spec: DEV-210
@test
def zammad_forgejo_and_mastodon_accounts_use_the_tokens_of_their_copies_and_never_print_them():
    """zammad: the agent token of tokens.env, never asked before a big first sync; forgejo: the repositories of the seeding and a token made through the API; mastodon: anna's entry of accounts.toml only"""
    with Tmp() as tmp:
        z = seeded("zammad", tmp, tickets_made_here=478, counts={"tickets": 500})
        try:
            accounts.plan("zammad", z, {}, RUN, tmp)
            raise AssertionError("no token file")
        except ValueError as e:
            assert "AGENT_TOKEN" in str(e)
        write(os.path.join(z["dir"], ".work"), "tokens.env", "ADMIN_TOKEN=adm-secret\nAGENT_TOKEN=agt-secret\n")
        pz = accounts.plan("zammad", z, {}, RUN, tmp)
        acct = parse(pz)["addons"]["zammad"]["accounts"][0]
        assert acct["ask_above"] == 0 and acct["url"] == "http://localhost:18095" and acct["queries"][0]["text"] == "state.name:*" and acct["max_age_days"] == 0
        assert pz["secrets"] == ["shale-addon/zammad|mem-zammad|token|agt-secret"] and "agt-secret" not in pz["config"] and "adm-secret" not in json.dumps(pz) and pz["expect"] == {"sign": "notes", "count": 496, "folder": accounts.ZAMMAD_FOLDER, "helper": "helper:zammad"}
        pf = accounts.plan("forgejo", seeded("forgejo", tmp, issues_per_repo={"mem-repo-00": 25, "mem-repo-01": 25}, counts={"issues": 50}), {}, RUN, tmp, token_of=lambda name: "fj-secret")
        acct = parse(pf)["addons"]["forge"]["accounts"][0]
        assert acct["kind"] == "forgejo" and acct["url"] == "https://forgejo:3443" and [r["name"] for r in acct["repos"]] == ["shale/mem-repo-00", "shale/mem-repo-01"]
        assert pf["secrets"] == ["shale-addon/forge|mem-forge|token|fj-secret"] and "fj-secret" not in pf["config"]
        m = seeded("mastodon", tmp, counts={"posts": 12000})
        os.makedirs(os.path.join(m["dir"], "out", "fake-secrets"))
        write(os.path.join(m["dir"], "out"), "accounts.toml", '[[social_accounts]]\nid = "mastodon:tom@social.shale.test"\nhandle = "tom"\n\n[[social_accounts]]\nid = "mastodon:anna@social.shale.test"\nhandle = "anna"\nserver = "https://social.shale.test"\n\n[[social_accounts]]\nid = "bluesky:anna.bsky.shale.test"\n')
        pm = accounts.plan("mastodon", m, {}, RUN, tmp)
        assert [a["id"] for a in parse(pm)["social_accounts"]] == ["mastodon:anna@social.shale.test"] and pm["expect"]["count"] == 10000 and pm["workload"] == "scroll"
        assert pm["mounts"][0][1] == "/fake-secrets" and "FAKE_SECRET_DIR=/fake-secrets" in pm["env"] and pm["stack_args"][2:] == ["--stack-dir", f"feeds={m['dir']}"]


# spec: DEV-210
@test
def matrix_dokuwiki_and_xwiki_have_their_own_ways_in():
    """matrix: only the add-on is on (the sign-in is driven); dokuwiki: the import command on the mounted folder; xwiki: the push command; the secrets file is mode 0600"""
    with Tmp() as tmp:
        pm = accounts.plan("matrix", seeded("matrix", tmp, counts={"messages": 1000}), {}, RUN, tmp)
        assert parse(pm) == {"enabled_addons": ["matrix"], "updates": {"release_notes": False}} and pm["workload"] == "cli-signin" and pm["stack_args"][-2:] == ["--stack-dir", f"matrix={tmp}/matrix"]
        pd = accounts.plan("dokuwiki", seeded("dokuwiki", tmp, counts={"pages": 100}), {}, RUN, tmp)
        assert pd["cli"][:3] == ["import", "dokuwiki/import", "/import"] and pd["mounts"] == [(os.path.join(tmp, "dokuwiki"), "/import", "ro")] and pd["stacks"] == [] and pd["expect"]["sign"] == "cli-notes"
        px = accounts.plan("xwiki", seeded("xwiki", tmp, counts={"pages": 50}), {}, RUN, tmp)
        assert px["cli"][:2] == ["publish", "xwiki"] and px["expect"]["sign"] == "cli-rest" and px["secrets"] == ["shale-addon/xwiki|push|password|shale-xwiki-env-user-1"] and px["expect"]["space"] == "MemorySeed"
        f = accounts.write_private(os.path.join(tmp, "secret"), "x\n")
        assert os.stat(f).st_mode & 0o777 == 0o600


# spec: DEV-211
@test
def the_archive_of_d14_is_switched_on_in_the_settings_as_shale_stores_it():
    """switch_archive_on: the consent and the room with since 0 are added to the first chat account and everything else of the file stays; no chat account is an error"""
    with Tmp() as tmp:
        path = os.path.join(tmp, "config.toml")
        write(tmp, "config.toml", 'enabled_addons = ["matrix"]\nchat_archive_folder = "Chat"\n\n[[chat_accounts]]\nid = "matrix:@anna:shale.test"\nuser_id = "@anna:shale.test"\nhomeserver = "https://matrix.shale.test:19448"\ndisplay_name = "Anna"\n')
        accounts.switch_archive_on(path, "!room:shale.test", "2026-12-01 00:00:00")
        got = tomllib.load(open(path, "rb"))
        a = got["chat_accounts"][0]
        assert a["archive_consent"] == "2026-12-01 00:00:00" and a["auto_archive"] == [{"room": "!room:shale.test", "since": 0}] and a["id"] == "matrix:@anna:shale.test" and got["chat_archive_folder"] == "Chat" and got["enabled_addons"] == ["matrix"]
        write(tmp, "none.toml", 'enabled_addons = ["matrix"]\n')
        try:
            accounts.switch_archive_on(os.path.join(tmp, "none.toml"), "!r", "d")
            raise AssertionError("no account")
        except ValueError as e:
            assert "did not happen" in str(e)


# ---------------------------------------------------------------- the end of a first sync


def make_mail_index(path, n):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    conn = sqlite3.connect(path)
    conn.execute("CREATE TABLE IF NOT EXISTS messages (id INTEGER PRIMARY KEY, subject TEXT)")
    conn.executemany("INSERT INTO messages (subject) VALUES (?)", [("m",)] * n)
    conn.commit()
    conn.close()


# spec: DEV-211
@test
def a_first_sync_is_over_when_the_store_has_what_the_seeding_made_or_when_it_is_quiet():
    """syncwatch: the count of the store reaches the number (mail rows, notes), a count that stops short is stuck, and without a count the fall-back needs a quiet processor, a still store and growth since the start"""
    with Tmp() as tmp:
        data, vault = os.path.join(tmp, "data"), os.path.join(tmp, "vault")
        assert syncwatch.read_count({"sign": "mail-index"}, data, vault) is None
        make_mail_index(os.path.join(data, "shale", "mail", "index.sqlite"), 5)
        assert syncwatch.read_count({"sign": "mail-index"}, data, vault) == 5
        os.makedirs(os.path.join(vault, "addons", "Zammad-Tickets", "2026"))
        for i in range(3):
            write(os.path.join(vault, "addons", "Zammad-Tickets", "2026"), f"t{i}.md", "x")
        write(os.path.join(vault, "addons"), "other.md", "x")
        assert syncwatch.count_notes(vault, "Zammad-Tickets") == 3 and syncwatch.read_count({"sign": "notes", "folder": "Zammad-Tickets"}, data, vault) == 3
        w = syncwatch.Watch({"sign": "mail-index", "count": 10}, 300, 0.1, stuck_s=600)
        w.feed(0, 0, 0, 5)
        assert w.state() == "going" and w.reached() == 0.5
        w.feed(100, 50, 0, 10)
        assert w.state() == "done"
        s = syncwatch.Watch({"sign": "mail-index", "count": 10}, 300, 0.1, stuck_s=600)
        s.feed(0, 0, 0, 4)
        s.feed(700, 10, 0, 4)
        assert s.state() == "stuck"
        busy = syncwatch.Watch({"sign": "quiet", "count": 0}, 300, 0.1)
        for t, cpu, size in ((0, 0, 1000), (150, 100, 5000), (300, 200, 9000), (450, 300, 12000), (600, 400, 15000)):
            busy.feed(t, cpu, size)
        assert busy.state() == "going"  # the processors work and the store grows
        calm = syncwatch.Watch({"sign": "quiet", "count": 0}, 300, 0.1)
        for t, cpu, size in ((0, 0, 1000), (150, 100, 5000), (300, 130, 9000), (450, 135, 9000), (600, 138, 9005)):
            calm.feed(t, cpu, size)
        assert calm.state() == "done"
        never = syncwatch.Watch({"sign": "quiet", "count": 0}, 300, 0.1)
        for t in (0, 150, 300, 450, 600):
            never.feed(t, 0, 0)
        assert never.state() == "going"  # nothing was written at all: not a first sync


class FakeSampler:
    """What `sync_loop` asks of a sampler; every look at the rows lets the store grow by `step` rows (the sync going on)."""

    def __init__(self, on_rows):
        self.t, self.on_rows = 0.0, on_rows

    def rows_since(self, since=None):
        self.on_rows()
        return [{"t": self.t, "cpu": 100.0 * ms.CLK, "total": 1}]

    def run_time(self):
        self.t += 60.0
        return self.t


def acct_env(tmp, stop_s=7200, poll=0):
    import acctrun

    cfg = memory.load_cfg()
    cfg["accounts"]["sync_poll_s"] = poll
    cfg["run"]["stop_s"] = stop_s
    cfg["guards"]["guard_poll_s"] = 10**9
    p = next(q for q in cfg["point"] if q["id"] == "C1-small")
    spec = {"point": p, "run_no": 1, "cfg": cfg, "run_dir": os.path.join(tmp, "run"), "podman": "podman", "token": "rabc", "ui_env": "/x/ui-env.sh", "build": {"version": "0.9.0", "commit": "abc", "profile": "release"}, "binary": "shale", "addons": None, "tools": {}, "vault_src": "", "series_dir": None}
    env = acctrun.AEnv(spec)
    env.rec = {"disturbances": [], "durations": {}}
    env.last_check = __import__("time").monotonic()
    os.makedirs(os.path.join(tmp, "run"))
    env.profile, env.vault = os.path.join(tmp, "run", "profile"), os.path.join(tmp, "run", "vault")
    return acctrun, env


# spec: DEV-211
@test
def the_sync_loop_ends_on_the_count_stops_at_the_stop_time_with_the_fraction_and_fails_when_stuck():
    """sync_loop: done at the expected count; `longer-than` at the stop time with the fraction reached in the record; a count that does not grow is a failure with its numbers"""
    with Tmp() as tmp:
        acctrun, env = acct_env(tmp)
        index = os.path.join(env.profile, "data", "shale", "mail", "index.sqlite")
        env.expect = {"sign": "mail-index", "count": 30}
        n = [0]

        def grow():
            n[0] += 10
            make_mail_index(index, 10)

        env.sampler = FakeSampler(grow)
        acctrun.sync_loop(env, syncwatch.Watch(env.expect, 300, 0.1, stuck_s=3600))
        assert syncwatch.read_count(env.expect, os.path.join(env.profile, "data"), env.vault) >= 30
        acctrun2, env2 = acct_env(os.path.join(tmp, "b"), stop_s=-1) if os.makedirs(os.path.join(tmp, "b")) is None else (None, None)
        index2 = os.path.join(env2.profile, "data", "shale", "mail", "index.sqlite")
        make_mail_index(index2, 5)
        env2.expect = {"sign": "mail-index", "count": 20}
        env2.sampler = FakeSampler(lambda: None)
        try:
            acctrun2.sync_loop(env2, syncwatch.Watch(env2.expect, 300, 0.1))
            raise AssertionError("longer than")
        except acctrun2.LongerThan:
            assert env2.rec["durations"]["sync_reached_pct"] == 25.0
        acctrun3, env3 = acct_env(os.path.join(tmp, "c")) if os.makedirs(os.path.join(tmp, "c")) is None else (None, None)
        make_mail_index(os.path.join(env3.profile, "data", "shale", "mail", "index.sqlite"), 5)
        env3.expect = {"sign": "mail-index", "count": 20}
        env3.sampler = FakeSampler(lambda: None)
        try:
            acctrun3.sync_loop(env3, syncwatch.Watch(env3.expect, 300, 0.1, stuck_s=100))
            raise AssertionError("stuck")
        except RuntimeError as e:
            assert "stopped at 5 of 20" in str(e)


# spec: DEV-211
@test
def a_restart_needs_the_account_to_be_there_and_says_when_the_first_sync_was_cut_off():
    """restart: the store of the kept profile must still hold what the first sync fetched, else failed with the numbers; a cut-off first sync is noted in the record"""
    with Tmp() as tmp:
        acctrun, env = acct_env(tmp)
        index = os.path.join(env.profile, "data", "shale", "mail", "index.sqlite")
        make_mail_index(index, 100)
        env.expect, env.keep, env.plan = {"sign": "mail-index", "count": 100}, {"cut_off": True}, {"workload": "none"}
        env.win = type("W", (), {"xr": lambda *a, **k: None, "screenshot": lambda *a, **k: None})()
        acctrun.wait_window = lambda e: None
        acctrun.settle = lambda e, since=None: {"state": "settled", "values": {"total_kb": 1, "kinds_kb": {"shale": 1}}}
        acctrun.restart(env)
        assert env.rec["durations"]["sync_count"] == 100 and env.rec["disturbances"] == ["restart from a first sync that was cut off at the stop time"]
        env.expect["count"] = 1000
        try:
            acctrun.restart(env)
            raise AssertionError("short")
        except RuntimeError as e:
            assert "holds 100 of 1000" in str(e)


# ---------------------------------------------------------------- the table, the estimate, the charts


# spec: DEV-211
@test
def part_c_has_the_runs_sizes_and_stages_of_the_plan_and_every_account_driver_has_its_place():
    """C1-C8 and D14 in points.toml: first + restart runs 3+3, 3+3, 2+3, 1+3, C6 3+3, C7 and C8 3, 3, 2; the minutes of the plan; account drivers run under `podman unshare`, the others under `unshare -rn`"""
    cfg = memory.load_cfg()
    by = {p["id"]: p for p in cfg["point"]}
    for c, mins in (("C1", 171), ("C2", 98), ("C3", 76), ("C4", 51), ("C5", 93)):
        rows = [by[f"{c}-{s}"] for s in ("small", "medium", "large", "very-large")]
        assert [(r["first_runs"], r["restart_runs"]) for r in rows] == [(3, 3), (3, 3), (2, 3), (1, 3)] and sum(r["minutes"] for r in rows) == mins and all(r["driver"] == "acct-sync" and r["runs"] == r["first_runs"] + r["restart_runs"] for r in rows)
    assert (by["C6-small"]["first_runs"], by["C6-small"]["restart_runs"], by["C6-large"]["first_runs"]) == (3, 3, 3) and sum(by[f"C6-{s}"]["minutes"] for s in ("small", "large")) == 24
    assert [by[f"C7-{s}"]["runs"] for s in ("small", "medium", "large")] == [3, 3, 2] and [by[f"C8-{s}"]["runs"] for s in ("small", "medium", "large")] == [3, 3, 2]
    assert by["D14"]["driver"] == "acct-archive" and by["D14"]["runs"] == 3 and by["D14"]["size"] == "archive" and "seed_extra" not in by["D14"]
    assert all(drivers.place_of(p) == "podman" for p in cfg["point"] if p["driver"].startswith("acct-")) and all(drivers.place_of(p) == ("unshare-kwin" if p.get("display") == "kwin" else "unshare") for p in cfg["point"] if not p["driver"].startswith("acct-"))  # (the joint driver too)
    assert {k: drivers.PLACES[k] for k in ("unshare", "podman")} == {"unshare": ["unshare", "-rn"], "podman": ["podman", "unshare"]}
    assert {p["id"] for p in cfg["point"] if p["stage"] == 1 and (p["part"] == "C" or p["id"] == "D14")} == {i for i in by if i.split("-")[0] in ("C2", "C4", "C5", "C6", "C7", "C8", "D14")}
    sizes = __import__("tomllib").load(open(os.path.join(os.path.dirname(memory.__file__), "seed", "sizes.toml"), "rb"))
    for p in cfg["point"]:
        if p["driver"].startswith("acct-"):
            for k in p.get("kinds") or [p["kind"]]:
                assert p["size"] in sizes[k] and k in cfg["accounts"]["seed_timeout_s"], (p["id"], k)
    assert cfg["accounts"]["seed_timeout_s"]["matrix"] >= 3 * 3600 * 1.5 and by["C2-very-large"]["seed_minutes"] >= 180


# spec: DEV-211
@test
def the_estimate_and_the_time_left_include_the_seeding():
    """memory.py estimate / list and state.seconds_left count the minutes of making and seeding the stacks, once per point"""
    import state

    cfg = memory.load_cfg()
    pts = memory.select(cfg, "C2-very-large,C2-large")
    with_seed = sum(p["minutes"] + p["seed_minutes"] for p in pts)
    left = state.seconds_left([pts[0], pts[0], pts[1]], [])
    assert left == (pts[0]["minutes"] * 60.0 / pts[0]["runs"]) * 2 + pts[1]["minutes"] * 60.0 / pts[1]["runs"] + (pts[0]["seed_minutes"] + pts[1]["seed_minutes"]) * 60.0
    assert with_seed > sum(p["minutes"] for p in pts)


# spec: DEV-209
@test
def the_reference_date_of_the_seeding_is_the_stage_day_kept_for_the_resume_and_never_too_new():
    """stage_now: the day of the start, written once (a resume reads it), the day before in the first 11 minutes after midnight UTC"""
    with Tmp() as tmp:
        noon = 1798804800.0  # 2027-01-01 12:00 UTC
        assert memory.stage_now(tmp, clock=lambda: noon) == "2027-01-01"
        assert memory.stage_now(tmp, clock=lambda: noon + 86400 * 5) == "2027-01-01"  # the file wins
        d2 = os.path.join(tmp, "b")
        os.makedirs(d2)
        assert memory.stage_now(d2, clock=lambda: 1798761600.0 + 300) == "2026-12-31"  # 00:05 UTC: the day before


# spec: DEV-211
@test
def part_c_charts_show_the_peak_of_first_syncs_and_the_settled_value_of_restarts_in_the_order_of_the_sizes():
    """charts: acct-sync points use their first syncs for the peak and their restarts for the settled bars; sizes sort small to very large; every label fits"""
    params = {"driver": "acct-sync", "kind": "mail", "size": "small", "first_runs": 1}

    def rec(point, size, run, total):
        r = sample_record(point=point, part="C", run=run, kinds={"shale": total})
        r["params"] = {**params, "size": size, "first_runs": 1}
        r["title"] = "Mail"
        return r

    records = [rec(f"C1-{s}", s, run, 100000 * (i + 1) * (run + 1)) for i, s in enumerate(("very-large", "small", "large", "medium")) for run in (1, 2)]
    out = charts.make_all(records)
    ids = [r.split("|")[1].strip() for r in out["memory-settled.md"].splitlines() if r.startswith("| C1")]
    assert ids == ["C1-small", "C1-medium", "C1-large", "C1-very-large"]
    peak_small = next(r for r in out["memory-peak.md"].splitlines() if r.startswith("| C1-small"))
    settled_small = next(r for r in out["memory-settled.md"].splitlines() if r.startswith("| C1-small"))
    # C1-small is the second size in the loop: run 1 is the first sync (peak: 1.3 x 400000 kB = 508 MB), run 2 the restart (settled: 600000 kB = 586 MB)
    assert " 1/1 " in peak_small and "508 MB" in peak_small and " 1/1 " in settled_small and "586 MB" in settled_small, (peak_small, settled_small)
    assert len(charts.fit("x" * 80)) == charts.LABEL_MAX and "C1-small  Mail small" in out["memory-settled.svg"] and len("C2-very-large  Matrix very large") <= charts.LABEL_MAX
    import re

    for m in re.finditer(r'class="tx" x="20" y="\d+" text-anchor="start">([^<]*)<', out["memory-settled.svg"]):
        assert len(m.group(1)) <= charts.LABEL_MAX


# ---------------------------------------------------------------- the stage: where a run is made, what it starts, what it skips


# spec: DEV-210
@test
def a_run_is_made_in_the_place_of_its_driver_under_the_test_lock():
    """child_run: `unshare -rn` for the old drivers, `podman unshare` for the account drivers, both behind scripts/test-lock.sh run --"""
    import selftests

    with Tmp() as tmp:
        script = os.path.join(tmp, "lock.sh")
        for place, want in (("unshare", ["unshare", "-rn"]), ("podman", ["podman", "unshare"])):
            out = os.path.join(tmp, place + ".txt")
            write(tmp, "lock.sh", f'#!/bin/sh\nprintf "%s\\n" "$@" > {out}\n')
            os.chmod(script, 0o755)
            old, memory.LOCK_SCRIPT = memory.LOCK_SCRIPT, script
            try:
                assert memory.child_run("spec.json", "result.json", 60, place) is None
            finally:
                memory.LOCK_SCRIPT = old
            words = open(out).read().split("\n")
            assert words[0] == "run" and words[1] == "--" and words[2:4] == want and words[-4:-1] == ["_one", "spec.json", "result.json"], words
        assert selftests  # the module is the one that registers these tests


# spec: DEV-210
@test
def the_options_of_the_container_carry_the_account_only_on_a_first_start():
    """options(): the stacks and the copy's project, the vault, the helpers beside the program, xrig and the account's files (mode 0600) on a first start; none of them on a restart"""
    with Tmp() as tmp:
        acctrun, env = acct_env(tmp)
        env.copy = seeded("mail", tmp, in_window=10, counts={"messages": 10})
        bin_dir = os.path.join(tmp, "run", "bin")
        os.makedirs(bin_dir)
        for n in ("shale", "shale-source-caldav", "shale-source-caldav.toml"):
            write(bin_dir, n, "x")
        env.shale = os.path.join(bin_dir, "shale")
        env.plan = accounts.plan("mail", env.copy, env.p, env.cfg["run"] | {"post_index_keep": 10000}, tmp)
        first = acctrun.options(env, True)
        assert first[first.index("--stacks") + 1] == "mail" and first[first.index("--stack-project") + 1] == "mail=shale-mail-mem-small" and "--no-display" not in first
        mounts = [first[i + 1] for i, w in enumerate(first) if w == "--mount"]
        assert f"{bin_dir}/shale-source-caldav:/usr/local/bin/shale-source-caldav:ro" in mounts and not any(m.endswith("/usr/local/bin/shale:ro") and "/bin/shale:" in m for m in mounts) and any(m.endswith("/xrig:ro") for m in mounts)
        cfg_file, sec_file = first[first.index("--config") + 1], first[first.index("--secrets") + 1]
        assert os.stat(cfg_file).st_mode & 0o777 == 0o600 and os.stat(sec_file).st_mode & 0o777 == 0o600 and "shale-test-pw" in open(sec_file).read() and "shale-test-pw" not in open(cfg_file).read()
        again = acctrun.options(env, False)
        assert "--config" not in again and "--secrets" not in again and "--stacks" in again
        env.plan = accounts.plan("dokuwiki", seeded("dokuwiki", tmp, counts={"pages": 3}), env.p, env.cfg["run"], tmp)
        assert "--no-display" in acctrun.options(env, True)


def stage_with(tmp, engine, points_ids, kind_tools=None):
    cfg = memory.load_cfg()
    pts = memory.select(cfg, points_ids)
    runs = os.path.join(tmp, "runs")
    os.makedirs(runs, exist_ok=True)
    from selftests import args_for

    st = memory.Stage(args_for(tmp, run_dir=runs, tool=kind_tools or []), cfg, pts, "test")
    folders = runenv.RunFolders(runs, home="/nonexistent-home")
    st.pool = stacks.Stacks(fake_root(tmp, "mail"), folders, runner=engine, tools=dict(t.split("=", 1) for t in (kind_tools or [])))
    st.now = "2026-12-01"
    return st, cfg, folders, pts


# spec: DEV-211
@test
def an_account_point_is_skipped_for_a_missing_image_failed_for_a_failed_seeding_and_starts_nothing_either_way():
    """Stage.one_account: the missing image is named in a `skipped` record, a failed seeding is a `failed` record with the reason; no run was made, no stack was left"""
    import runone

    with Tmp() as tmp:
        eng = FakeEngine(images=set())
        st, cfg, folders, pts = stage_with(tmp, eng, "C1-small")
        p = pts[0]
        stub = runone.skeleton(memory.make_spec(st.a, cfg, p, 1, "", "", {"version": "v", "commit": "c", "profile": "release"}))
        rec, guard = st.one_account(folders, p, 1, {}, {}, stub)
        assert rec["outcome"] == "skipped" and "docker.io/test/dovecot:1" in rec["reason"] and guard is None
        eng2 = FakeEngine(images={"docker.io/test/dovecot:1", "docker.io/test/b:2"}, seed_rc=1)
        st2, cfg2, folders2, pts2 = stage_with(os.path.join(tmp, "b"), eng2, "C1-small") if os.makedirs(os.path.join(tmp, "b")) is None else (None,) * 4
        stub2 = runone.skeleton(memory.make_spec(st2.a, cfg2, pts2[0], 1, "", "", {"version": "v", "commit": "c", "profile": "release"}))
        rec2, _ = st2.one_account(folders2, pts2[0], 1, {}, {}, stub2)
        assert rec2["outcome"] == "failed" and "seeding mail small failed" in rec2["reason"] and not st2.pool.copies
        assert not [c for c, _ in eng.cmds + eng2.cmds if c[0] != "podman" and c[1:2] == ["up"]]


# spec: DEV-211
@test
def a_restart_needs_the_kept_profile_of_its_own_attempt_and_the_row_end_takes_it_away():
    """keep_for: run 1 saves; a restart with no kept profile (the first sync failed) is failed with that reason and nothing is made again; a cut-off first sync is known"""
    with Tmp() as tmp:
        eng = FakeEngine(images=set())
        st, cfg, folders, pts = stage_with(tmp, eng, "C1-small")
        p = pts[0]
        keep, why = st.keep_for(folders, p, 1, "", {}, {})
        assert why is None and keep["save"] is True and os.path.isdir(keep["dir"]) and keep["cut_off"] is False
        keep, why = st.keep_for(folders, p, 4, "", {}, {})
        assert keep == {} and "left no profile to restart from" in why
        os.makedirs(os.path.join(keep_dir := st.keeps[p["id"]], "profile"))
        write(keep_dir, "state.json", '{"outcome": "longer-than"}')
        keep, why = st.keep_for(folders, p, 5, "", {}, {})
        assert why is None and keep["cut_off"] is True and keep["save"] is False
        st.end_row(folders, p)
        assert not os.path.exists(keep_dir) and p["id"] not in st.keeps


# spec: DEV-209
@test
def the_disk_guard_counts_podmans_own_storage_and_the_stage_names_the_images_it_misses():
    """least_free_gb takes the least of the run folder and podman's storage; the stage start says which images are missing and records them in the status"""
    with Tmp() as tmp:
        import guards

        # fixed numbers: the free space of a real disk changes between two looks while other programs write (DEV-130)
        store, real, sizes = os.path.join(tmp, "store"), guards.free_gb, {tmp: 50.0}
        sizes[store] = 20.0

        def fixed(path):
            if path not in sizes:
                raise FileNotFoundError(path)
            return sizes[path]

        guards.free_gb = fixed
        try:
            assert guards.least_free_gb(tmp, [os.path.join(tmp, "nowhere")]) == 50.0
            assert guards.least_free_gb(tmp, [store, os.path.join(tmp, "nowhere")]) == 20.0
            assert guards.quick(tmp, extra=[store])["free_gb"] == 20.0
        finally:
            guards.free_gb = real
        assert guards.free_gb(tmp) > 0
        assert memory.podman_storage(lambda *a, **k: (0, tmp + "\n", "")) == [tmp] and memory.podman_storage(lambda *a, **k: (1, "", "")) == []
        eng = FakeEngine(images={"docker.io/test/dovecot:1"})
        st, cfg, folders, pts = stage_with(tmp, eng, "C1-small,C7-small,C8-small")
        st.announce_images([(p, 1) for p in pts])
        assert st.status["missing_images"] == {"mail": ["docker.io/test/b:2"]}


# spec: DEV-209
@test
def containers_that_are_not_ours_on_the_fence_network_are_found_by_name_and_project():
    """foreign_on_net: our run containers and the projects shale-<stack>-mem-* are not foreign; a normal stack and a UI test's container are"""
    out = "shale-ui-run-mem-rabc \nshale-mail-mem-small-dovecot-1 shale-mail-mem-small\nshale-mail-env-dovecot-1 shale-mail-env\nshale-ui-run-4242 \n"
    assert fence.foreign_on_net(lambda cmd, *a, **k: (0, out, ""), "podman") == ["shale-mail-env-dovecot-1", "shale-ui-run-4242"]
    assert fence.foreign_on_net(lambda cmd, *a, **k: (1, "", ""), "podman") == []


@test
def the_real_seeding_accepts_the_folder_that_the_stack_copy_gives_it_and_the_plan_expects_what_it_made():
    """end to end with the real seed.py at tiny (dokuwiki, calendar, mail), only podman and the env scripts faked: the markers of the harness are outside the seeding's folder,
    the files are there, the expected count is more than 0 and a release removes everything"""
    with Tmp() as tmp:
        for kind in ("dokuwiki", "calendar", "mail"):
            d = os.path.join(tmp, kind)
            os.makedirs(d)
            eng = FakeEngine(images={"docker.io/test/dovecot:1", "docker.io/test/b:2"}, real_seed=True)
            sp = pool_for(d, eng, kind)
            copy = sp.ensure(kind, "tiny", "2026-12-01", 300)
            assert os.path.isfile(os.path.join(copy["outer"], stacks.STACK_MARKER)) and copy["dir"] == os.path.join(copy["outer"], "data") and os.path.isfile(os.path.join(copy["dir"], ".shale-memory-seed"))
            assert not os.path.exists(os.path.join(copy["dir"], stacks.STACK_MARKER)) and copy["seed"]["complete"] is True
            plan = accounts.plan(kind, copy, {}, RUN, tmp, token_of=lambda n: "t")
            assert plan["expect"]["count"] > 0, (kind, plan["expect"])
            if kind == "dokuwiki":
                assert plan["mounts"][0][0] == copy["dir"] and any(f.endswith(".txt") for _, _, fs in os.walk(os.path.join(copy["dir"], "data", "pages")) for f in fs)
            if kind == "calendar":
                assert any(f.endswith(".ics") for _, _, fs in os.walk(copy["dir"]) for f in fs) and copy["env"]["SHALE_CALDAV_ENV_DATA"] == copy["dir"]
            if kind == "mail":
                assert copy["env"]["SHALE_MAIL_ENV_DATA"] == os.path.join(copy["dir"], "vmail") and any(True for _, _, fs in os.walk(os.path.join(copy["dir"], "vmail")) for f in fs)
            sp.release(copy)
            assert not os.path.exists(copy["outer"]), kind


def attempt_records(point, attempt, runs, n_present, value, harness="h1", params=None, **kw):
    out = []
    for n in range(1, n_present + 1):
        r = sample_record(point=point, part="C", run=n, kinds={"shale": value}, **kw)
        r["params"] = params or {"driver": "settle", "notes": 1000}
        r["attempt"], r["harness"] = {"id": attempt, "runs": runs}, {"s": harness}
        out.append(r)
    return out


# spec: DEV-212
@test
def the_point_is_the_unit_an_interrupted_attempt_is_named_and_the_newest_complete_one_counts():
    """usable/charts: a crash after run 2 of 3 and a resume under a new attempt; two attempts with different values (only the newest complete counts); an interrupted point is named, never a number"""
    import memdata as md

    old = attempt_records("C9", "a1", 3, 3, 100000)
    crashed = attempt_records("C9", "a2", 3, 2, 999999)
    new = attempt_records("C9", "a3", 3, 3, 200000)
    only_crashed = attempt_records("C8", "b1", 3, 2, 300000)
    good, incomplete = md.usable(old + crashed + only_crashed)
    assert {r["attempt"]["id"] for r in good} == {"a1"} and incomplete == {"C8": "interrupted: 2 of 3 runs of the newest attempt"}
    good, incomplete = md.usable(old + crashed + new + only_crashed)
    assert {r["attempt"]["id"] for r in good} == {"a3"} and [r["run"] for r in good] == [1, 2, 3] and set(incomplete) == {"C8"}
    out = charts.make_all(good, incomplete)
    assert "C9" in out["memory-settled.md"] and "interrupted" in out["memory-settled.md"] and "C8" in out["memory-peak.md"]
    c9 = next(l for l in out["memory-settled.md"].splitlines() if l.startswith("| C9"))
    assert "195 MB" in c9 and "976 MB" not in out["memory-settled.md"] and "293 MB" not in c9


# spec: DEV-212
@test
def a_torn_last_line_is_dropped_and_the_file_is_never_rewritten_by_the_stage_or_the_publish():
    """repair drops a half last line; publish writes only the complete attempts into the repository file after the private-data check and leaves the data file as it was"""
    with Tmp() as tmp:
        data = os.path.join(tmp, "memory.jsonl")
        for r in attempt_records("A2", "a1", 2, 2, 100000, params={"driver": "settle", "notes": 1000}) + attempt_records("A3", "a2", 3, 1, 100000, params={"driver": "settle", "notes": 10000}):
            memdata.append(data, r)
        with open(data, "a") as f:
            f.write('{"schema": 1, "poi')
        before = open(data).read()
        assert memdata.repair(data) is True and open(data).read() == before[: before.rindex("\n") + 1]
        out = os.path.join(tmp, "out.jsonl")
        a = type("A", (), {"data": data, "state_dir": tmp, "out": out})()
        assert memory.cmd_publish(a) == 0
        published = memdata.load(out)
        assert {r["point"] for r in published} == {"A2"} and len(published) == 2 and len(memdata.load(data)) == 3


# spec: DEV-212
@test
def results_and_state_must_be_on_disk_and_the_binary_must_not_change():
    """refuse_volatile: /tmp, /dev/shm and a tmpfs mount are refused, a disk is not; check_inputs hashes the binary; begin_point stops the stage when it changed"""
    with Tmp() as tmp:
        for bad in ("/tmp/x", "/dev/shm/y", "/run/user/1/z"):
            try:
                runenv.refuse_volatile(bad)
                raise AssertionError(bad)
            except ValueError as e:
                assert "memory" in str(e)
        mounts = os.path.join(tmp, "mounts")
        write(tmp, "mounts", f"tmpfs {tmp}/ram tmpfs rw 0 0\n/dev/sda1 / ext4 rw 0 0\n")
        os.makedirs(os.path.join(tmp, "ram"))
        try:
            runenv.refuse_volatile(os.path.join(tmp, "ram", "state"), mounts=mounts)
            raise AssertionError("tmpfs")
        except ValueError as e:
            assert "tmpfs" in str(e)
        runenv.refuse_volatile(os.path.join(tmp, "disk"), mounts=mounts)
        # a drive the desktop mounted below /run/media/<user>/<drive> is a disk; /run/media and /run/media/<user> are not, and a tmpfs there still is not
        write(tmp, "drives", "tmpfs /run tmpfs rw 0 0\n/dev/sdb1 /run/media/u/d ext4 rw 0 0\ntmpfs /run/media/u/ram tmpfs rw 0 0\n")
        drives = os.path.join(tmp, "drives")
        runenv.refuse_volatile("/run/media/u/d/state", mounts=drives)
        for bad in ("/run/media", "/run/media/u", "/run/media/u/ram/state"):
            try:
                runenv.refuse_volatile(bad, mounts=drives)
                raise AssertionError(bad)
            except ValueError:
                pass
        from selftests import args_for

        a = args_for(tmp)
        assert memory.check_inputs(a)["binary_sha256"] == a.inputs["binary_sha256"]
        st = memory.Stage(a, memory.load_cfg(), memory.select(memory.load_cfg(), "A2"), "t")
        st.begin_point(st.points[0])
        assert st.attempts["A2"]["runs"] == 5 and len(st.attempts["A2"]["id"]) == 12
        with open(a.binary, "wb") as f:
            f.write(b"changed")
        try:
            st.begin_point(st.points[0])
            raise AssertionError("changed")
        except memory.StageStop as e:
            assert "binary changed" in str(e)
        assert state_default_ok()


def state_default_ok():
    import state

    return state.default_state_dir({"XDG_STATE_HOME": "/x/s"}) == "/x/s/shale-memory" and state.default_state_dir({}).endswith(os.path.join(".local", "state", "shale-memory"))


@test
def a_failed_run_carries_no_token_and_a_restart_keeps_the_keyring_mount_of_mastodon():
    """redact: the values of the secrets file are removed from the reason and the notes; options(restart) has no --config or --secrets but still the fake-secrets mount of Mastodon"""
    assert memdata.redact("failed: Authorization: Token token=agt-secret-123 and fj-xyz1", ["agt-secret-123", "fj-xyz1", "ab"]) == "failed: Authorization: Token token=<secret> and <secret>"
    with Tmp() as tmp:
        acctrun, env = acct_env(tmp)
        env.p = {**env.p, "kind": "mastodon"}
        m = seeded("mastodon", tmp, counts={"posts": 5})
        os.makedirs(os.path.join(m["dir"], "out", "fake-secrets"))
        write(os.path.join(m["dir"], "out"), "accounts.toml", '[[social_accounts]]\nid = "mastodon:anna@social.shale.test"\n')
        env.copy = m
        bin_dir = os.path.join(tmp, "run", "bin")
        os.makedirs(bin_dir)
        write(bin_dir, "shale", "x")
        env.shale = os.path.join(bin_dir, "shale")
        env.plan = accounts.plan("mastodon", m, env.p, {"post_index_keep": 10000}, tmp)
        env.plan["secrets"] = ["shale-addon/zammad|x|token|tok-12345"]
        opts = acctrun.options(env, False)
        assert "--config" not in opts and "--secrets" not in opts and any(o.endswith(":/fake-secrets:ro") for o in opts)
        env.rec.update(reason="boom tok-12345", outcome="failed")
        env.rec["disturbances"] = ["tok-12345 seen"]
        env.fences, env.reg, env.sampler, env.vault = [], None, None, None
        acctrun.cleanup(env)
        assert "tok-12345" not in env.rec["reason"] and env.rec["disturbances"] == ["<secret> seen"]


@test
def the_workloads_are_built_from_the_state_file_the_keys_and_the_wheel_and_nothing_runs_for_a_count_of_zero():
    """feed tab in the state file (version 2, tab {feed}); the Matrix sign-in lines carry the copy's port; the wheel steps of the feed; a sign with an expected count of 0 fails before Shale starts;
    a helper that was never seen fails the run; Matrix rows are counted read-only"""
    with Tmp() as tmp:
        vault = os.path.join(tmp, "v")
        drivers.write_state(vault, ["a.md"], active=1, feeds=[{"account": "mastodon:anna@social.shale.test", "feed": "home"}])
        st = json.load(open(os.path.join(vault, ".shale", "state.json")))
        assert st["version"] == 2 and st["tabs"][1] == {"feed": {"account": "mastodon:anna@social.shale.test", "feed": "home"}} and st["panes"][0]["active"] == 1
        acctrun, env = acct_env(tmp)
        env.copy = {**seeded("matrix", tmp), "port": 19458}
        env.plan = accounts.plan("matrix", env.copy, env.p, RUN, tmp)
        assert env.plan["address"] == "https://matrix.shale.test" and env.plan["workload"] == "cli-signin"

        class Proc:
            def __init__(self, rc):
                self.rc = rc

            def poll(self):
                return self.rc

        class Fx:
            def __init__(self, rc):
                self.proc, self.stopped = Proc(rc), False

            def stop(self, grace=0):
                self.stopped = True

        book = os.path.join(env.profile, "data", "shale", "addons", "matrix")
        launched = []

        def fake_launch(e, first, args, sampled=True, extra=()):
            launched.append((first, args, sampled))
            e.fence = Fx(0)

        real_launch, acctrun.launch = acctrun.launch, fake_launch
        try:
            try:
                acctrun.cli_signin(env)
                raise AssertionError("no account in the list")
            except RuntimeError as e:
                assert "no @anna:shale.test" in str(e)
            state = os.path.join(env.profile, "data", "shale", "addon-state", "matrix", "none.none")  # the core's store (EXT-486, #1395)
            os.makedirs(state)
            write(state, "accounts.json", '{"a": {"user_id": "@anna:shale.test"}}')
            acctrun.cli_signin(env)
            os.unlink(os.path.join(state, "accounts.json"))
            os.makedirs(book)  # the add-on's own file of before it
            write(book, "accounts.json", '[{"user_id": "@anna:shale.test"}]')
            acctrun.cli_signin(env)
            assert launched[-1] == (True, ["matrix-signin", "--legacy", "https://matrix.shale.test"], False) and env.fence.stopped
            acctrun.launch = lambda e, first, args, sampled=True, extra=(): setattr(e, "fence", Fx(1))
            try:
                acctrun.cli_signin(env)
                raise AssertionError("exit 1")
            except RuntimeError as e:
                assert "exit code 1" in str(e)
        finally:
            acctrun.launch = real_launch
        sent = []
        env.win = type("W", (), {"xr": lambda self, lines, *a, **k: sent.append(lines)})()
        import forgeview

        forgeview.FeedScroll(env).round(0, [])
        a = env.acct  # one round is many bursts of the wheel, each with its own time: with one burst 1,000 posts take an hour, 10,000 do not end before the stop time
        assert sent[0][0] == f"0 M {a['feed_pointer']}" and len(sent) == 1 and a["feed_bursts"] >= 10
        assert sent[0][1:] == [f"{200 + i * a['feed_burst_ms']} W d {a['feed_wheel_clicks']}" for i in range(a["feed_bursts"])]
        env.p, env.copy = {**env.p, "kind": "zammad"}, seeded("zammad", tmp, tickets_made_here=0)
        write(os.path.join(env.copy["dir"], ".work"), "tokens.env", "AGENT_TOKEN=t-1234\n")
        env.spec["vault_src"] = os.path.join(tmp, "v")
        env.profile, env.vault = os.path.join(tmp, "run", "profile"), os.path.join(tmp, "run", "vault")
        os.makedirs(os.path.join(tmp, "v", "x"), exist_ok=True)
        write(os.path.join(tmp, "v"), "Note.md", "\n".join(["l"] * 20))
        env.plan = None
        import accounts as ac

        orig = ac.ZAMMAD_READABLE_BASELINE
        ac.ZAMMAD_READABLE_BASELINE = 0
        try:
            env.spec["binary"] = os.path.join(tmp, "b")
            write(tmp, "b", "x")
            try:
                acctrun.prepare(env)
                raise AssertionError("count 0")
            except (RuntimeError, OSError) as e:
                assert "would measure nothing" in str(e) or isinstance(e, OSError), str(e)
        finally:
            ac.ZAMMAD_READABLE_BASELINE = orig
        env.expect = {"helper": "helper:forge"}
        env.sampler = type("S", (), {"has_kind": lambda self, k: False})()
        try:
            acctrun.require_helper(env)
            raise AssertionError("no helper")
        except RuntimeError as e:
            assert "measured nothing" in str(e)
        db = os.path.join(tmp, "data", "shale", "addons", "matrix", "a1")
        os.makedirs(db)
        conn = sqlite3.connect(os.path.join(db, "matrix-sdk-event-cache.sqlite3"))
        conn.execute("CREATE TABLE events (id INTEGER)")
        conn.executemany("INSERT INTO events VALUES (?)", [(i,) for i in range(7)])
        conn.commit()
        conn.close()
        sqlite3.connect(os.path.join(db, "matrix-sdk-media.sqlite3")).execute("CREATE TABLE m (x)").connection.close()
        assert syncwatch.growth("matrix", os.path.join(tmp, "data"), "") == 7


@test
def the_matrix_records_say_that_no_room_was_opened_and_the_encrypted_half_was_not_readable():
    """work(): a Matrix first sync or restart carries the note (not a disturbance, which would repeat the run); the record validates with it"""
    with Tmp() as tmp:
        acctrun, env = acct_env(tmp)
        env.p = {**env.p, "kind": "matrix", "driver": "acct-sync"}
        env.copy = seeded("matrix", tmp, counts={"messages": 1})
        acctrun.prepare = lambda e: (_ for _ in ()).throw(RuntimeError("stop here"))
        env.rec = sample_record(point="C2-small", part="C")
        try:
            acctrun.work(env)
        except RuntimeError:
            pass
        assert env.rec["notes"] and "undecryptable" in env.rec["notes"][0] and "no room is opened" in env.rec["notes"][0] and env.rec["disturbances"] == [] and memdata.validate(env.rec) == [], memdata.validate(env.rec)


@test
def the_xwiki_proof_asks_for_every_note_as_a_nested_page_without_a_cap():
    """xwiki_pages: one GET per note of the vault at its nested WebHome path (encoded), 404 is a page that is not there, any other error is raised"""
    import urllib.error

    with Tmp() as tmp:
        for rel in ("Section 01/Part 1/A b.md", "Section 01/Part 2/C.md", "Top.md"):
            os.makedirs(os.path.dirname(os.path.join(tmp, rel)) or tmp, exist_ok=True)
            write(tmp, rel, "x")
        os.makedirs(os.path.join(tmp, ".shale"))
        write(os.path.join(tmp, ".shale"), "x.md", "x")
        asked = []

        class R:
            status = 200

            def __enter__(self):
                return self

            def __exit__(self, *a):
                return False

        def opener(req, timeout=0):
            asked.append(req.full_url)
            if "C/pages" in req.full_url:
                raise urllib.error.HTTPError(req.full_url, 404, "no", {}, None)
            return R()

        found, n = syncwatch.xwiki_pages(19190, "MemorySeed", tmp, opener=opener, workers=1)
        assert (found, n) == (2, 3)
        assert "http://127.0.0.1:19190/rest/wikis/xwiki/spaces/MemorySeed/spaces/Section%2001/spaces/Part%201/spaces/A%20b/pages/WebHome" in asked
        assert not any("number=" in u for u in asked)


# spec: DEV-214
@test
def a_kind_without_a_store_is_done_on_the_servers_log_and_quiet_and_fails_fast_without_it():
    """server-log: proof + quiet processors without growth = done; no proof = `nothing` after proof_wait_s (data), never two hours; the log is read from our copy's container only"""
    expect = {"sign": "server-log", "count": 0, "helper": "helper:forge", "project": "shale-forgejo-mem-small", "service": "forgejo", "patterns": [syncwatch.FORGE_LIST], "pages_of": syncwatch.FORGE_LIST}
    w = syncwatch.Watch(expect, 300, 0.1, proof_wait_s=300)
    for t, cpu in ((0, 0), (150, 50), (300, 52), (450, 52)):
        w.feed(t, cpu, 0)
    assert w.state() == "nothing"  # the processors are quiet and the store has not grown (there is none), but no request was seen
    w2 = syncwatch.Watch(expect, 300, 0.1, proof_wait_s=300)
    for t, cpu in ((0, 0), (150, 50), (300, 52), (450, 52)):
        w2.feed(t, cpu, 0)
        w2.proof = t >= 150
    assert w2.state() == "done"
    busy = syncwatch.Watch(expect, 300, 0.1, proof_wait_s=300)
    for t, cpu in ((0, 0), (150, 100), (300, 200), (450, 300)):
        busy.feed(t, cpu, 0)
        busy.proof = True
    assert busy.state() == "going"  # proof, but the processors still work
    early = syncwatch.Watch(expect, 300, 0.1, proof_wait_s=300)
    early.feed(0, 0, 0)
    early.feed(100, 5, 0)
    assert early.state() == "going"
    seen = []

    forge = "/api/v1/repos/shale/mem-repo-00/issues?state=open&type=issues&sort=recentupdate"
    log = (f"2026/12/16 10:00:00 \x1b[36mrouter\x1b[0m: completed GET {forge}&limit=30&page=1 for 10.0.0.2:1, 200 OK in 4ms\n"
           f"2026/12/16 10:00:01 router: completed \x1b[1;32mGET\x1b[0m {forge}&limit=30&page=2 for 10.0.0.2:1, 200 OK in 4ms\n"
           f"2026/12/16 10:00:02 router: completed GET {forge}&limit=1&page=1&since=2026-12-16T09%3A00%3A00Z for 10.0.0.2:1, 200 OK in 2ms\n"
           f"2026/12/16 10:00:03 router: completed GET {forge}&limit=30&page=2 for 10.0.0.2:1, 200 OK in 4ms\n"
           "2026/12/16 10:00:04 router: completed GET /api/v1/repos/shale/mem-repo-00/actions/runs?limit=30&page=1 for x, 200 OK in 1ms\n")

    def run(cmd, env=None, timeout=None):
        seen.append(cmd)
        if cmd[1] == "ps":
            return 0, "shale-forgejo-mem-small-forgejo-1\n", ""
        return 0, log, ""

    # the list requests only (limit 30), the colour codes of a terminal logger removed; the poll with `since` and the runs are no list; the pages are the distinct numbers
    hits, pages = syncwatch.log_seen(run, "podman", "shale-forgejo-mem-small", "forgejo", 1700000000.5, expect["patterns"], expect["pages_of"])
    assert hits == {expect["patterns"][0]: 3} and pages == [1, 2], (hits, pages)
    assert syncwatch.log_hits(run, "podman", "shale-forgejo-mem-small", "forgejo", 1700000000.5, expect["patterns"]) == hits
    assert "label=com.docker.compose.project=shale-forgejo-mem-small" in seen[0] and seen[1][:4] == ["podman", "logs", "--since", "1700000000"]
    assert syncwatch.log_hits(lambda *a, **k: (1, "", ""), "podman", "p", "s", 0, ["x"]) == {"x": 0}
    only_poll = lambda cmd, env=None, timeout=None: (0, "n\n", "") if cmd[1] == "ps" else (0, f"completed GET {forge}&limit=1&page=1&since=2026\n", "")  # noqa: E731
    assert syncwatch.log_seen(only_poll, "podman", "p", "forgejo", 0, expect["patterns"], expect["pages_of"]) == ({expect["patterns"][0]: 0}, [])


# ---------------------------------------------------------------- the copies seeded ahead of a stage


class KeptEngine(FakeEngine):
    """A `FakeEngine` that has the containers and the volume of the kept copy of a project."""

    def __call__(self, cmd, env=None, timeout=None, cwd=None):
        rc = super().__call__(cmd, env, timeout, cwd)
        project = next((c.split("=", 2)[2] for c in cmd if c.startswith("label=com.docker.compose.project=")), None)
        if project and cmd[1] == "ps":
            return 0, f"{project}_a_1\n", ""
        if cmd[1:3] == ["volume", "ls"]:  # by name, with no label (the XWiki stack makes its volumes without one); another stack's volume is not the copy's
            return 0, "shale-mail-mem-kept-tiny_data\nshale-mail-mem-kept-tiny-db\nshale-mail-mem-kept-tinyish_data\nshale-other_data\n", ""
        if cmd[1:3] == ["volume", "inspect"]:
            return 0, f"/volumes/{cmd[-1]}/_data\n", ""
        return rc


def kept_copy(tmp):
    """A complete kept copy of mail tiny, and a pool that uses it."""
    import prefill

    engine = KeptEngine(images=("docker.io/test/dovecot:1", "docker.io/test/b:2"))
    sp, root = pool(tmp, engine, "mail", kept=os.path.join(tmp, "prefilled"))
    copy = sp.kept.copy_of(sp, "mail", "tiny", ())
    for d in (copy["outer"], sp.kept.folder("mail-tiny", "pristine", "folder")):
        os.makedirs(d, exist_ok=True)
        write(d, prefill.MARKER, "")
    sp.kept.write("mail-tiny", {"kind": "mail", "size": "tiny", "extra": [], "now": "2026-12-25", "version": prefill.version_of("mail", "tiny"), "complete": True, "seconds": 1,
                                "steps": [], "volumes": [f"{copy['project']}_data"], "dirty": None, "result": {"counts": {"messages": 20}, "complete": True}})
    return sp, engine, copy


def removals(engine):
    """The commands that would take a container, a volume or a folder of a copy away."""
    return [c for c, _ in engine.cmds if "reset" in c or c[1:2] == ["rm"] or c[1:3] == ["volume", "rm"] or c[1:4] == ["unshare", "rm", "-rf"]]


# spec: DEV-228
@test
def a_kept_copy_is_used_then_stopped_and_restored_and_no_cleanup_removes_it():
    """a complete kept copy stands for the point (no seeding, only a counting run); release, release_all and the cleanup after a crash stop and restore it and never remove its containers, volumes or folder"""
    with Tmp() as tmp:
        sp, engine, kept = kept_copy(tmp)
        copy = sp.ensure("mail", "tiny", "2026-12-27", 60)
        assert copy["prefilled"] == "yes" and copy["project"] == "shale-mail-mem-kept-tiny" and copy["port"] == stacks.port_of("mail", "tiny") + 5 and copy["seed"]["counts"] == {"messages": 20}
        seeds = [c for c, _ in engine.cmds if len(c) > 1 and c[1].endswith("seed.py")]
        assert len(seeds) == 1 and "--count-only" in seeds[0] and seeds[0][seeds[0].index("--now") + 1] == "2026-12-25"
        assert sp.kept.record("mail-tiny")["dirty"] and "seed_s" not in copy
        engine.cmds.clear()
        sp.release_all()
        verbs = [c[1] for c, _ in engine.cmds]
        assert "stop" in verbs and any(c[1:3] == ["unshare", "sh"] for c, _ in engine.cmds) and not removals(engine), engine.cmds
        assert sp.kept.record("mail-tiny")["dirty"] is None and os.path.isdir(kept["outer"])
        # a crash: the copy is left started by a process that is gone; the next stage puts it back, also when it was told to clean the folder of the kept copies
        rec = sp.kept.record("mail-tiny")
        rec["dirty"] = {"pid": 999999999, "start": 1}
        sp.kept.write("mail-tiny", rec)
        engine.cmds.clear()
        assert sp.stale(os.path.join(tmp, "prefilled")) == [] and not removals(engine)
        assert sp.kept.record("mail-tiny")["dirty"] is None
        # neither a folder with the harness's marker nor the project's name leads to a removal
        write(kept["outer"], stacks.STACK_MARKER, json.dumps({"kind": "mail", "size": "tiny", "project": kept["project"]}))
        engine.cmds.clear()
        sp.remove_project(kept["project"])
        assert not engine.cmds


# spec: DEV-228
@test
def a_kept_copy_that_does_not_match_leaves_the_stage_to_fill_its_own_and_says_why():
    """a kept copy of an older date or other seeding is not used: the stage seeds its own copy, with the reason in the copy"""
    with Tmp() as tmp:
        sp, engine, _ = kept_copy(tmp)
        assert sp.kept.why_not("mail-tiny", "mail", "tiny", (), "2027-01-05").startswith("the kept copy is dated")
        assert sp.kept.why_not("mail-small", "mail", "small", (), "2026-12-27") == "no kept copy"
        rec = sp.kept.record("mail-tiny")
        rec["version"] = "old"
        sp.kept.write("mail-tiny", rec)
        os.symlink(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), os.path.join(sp.root, "scripts"))
        copy = sp.ensure("mail", "tiny", "2026-12-27", 60)
        assert copy["project"] == "shale-mail-mem-tiny" and copy["prefilled"] == "no: the seeding has changed since the kept copy was filled"


# spec: DEV-209
@test
def the_matrix_seeding_is_given_the_tool_and_a_mastodon_copy_gets_a_data_folder_of_its_own():
    """the encrypted rooms need tools/matrix-seed, so the seeding gets its path; `feeds-env.sh up` refuses the folder that holds the harness's marker, so the stack's data folder is below it"""
    with Tmp() as tmp:
        sp, _ = pool(tmp, FakeEngine(), "matrix", tools={"matrix-seed": "/tools/matrix-seed"})
        assert sp.script_env({"kind": "matrix", "env": {}})["SHALE_MATRIX_SEED_BIN"] == "/tools/matrix-seed"
        assert "SHALE_MATRIX_SEED_BIN" not in sp.script_env({"kind": "mail", "env": {}})
        assert stacks.data_dir("mastodon", "/o") == os.path.join("/o", "data")


# spec: DEV-228
@test
def filling_stands_still_only_when_memory_is_short_and_dates_a_day_that_is_past():
    """less than 6 GB available: nothing starts and what runs stands still, until 6.5 GB are there; in the first 11 minutes of a UTC day the day before is the reference date; the xwiki seeding gets no project"""
    import datetime

    import prefill

    assert not prefill.paused_now(False, 6000) and prefill.paused_now(False, 5999) and prefill.paused_now(True, 6400) and not prefill.paused_now(True, 6500)
    at = lambda h, m: prefill.today(datetime.datetime(2026, 12, 25, h, m, tzinfo=datetime.timezone.utc))
    assert at(0, 5) == "2026-12-24" and at(0, 20) == "2026-12-25"
    with Tmp() as tmp:
        sp, _ = pool(tmp, FakeEngine(), "xwiki")
        cmd = sp.seed_cmd({"kind": "xwiki", "size": "tiny", "dir": "/d", "project": "shale-xwiki-mem-tiny", "port": 1}, "2026-12-25", [])
        assert "--project" not in cmd and "--port" not in cmd


# spec: DEV-228
@test
def only_remove_takes_a_kept_copy_away_and_it_takes_containers_that_depend_on_each_other():
    """`remove` takes containers (with those that depend on them), volumes and folders of the named copy, and says so when something stays"""
    with Tmp() as tmp:
        sp, engine, kept = kept_copy(tmp)
        try:
            sp.kept.remove(sp, "mail-tiny")
            raise AssertionError("the fake engine still lists the containers")
        except stacks.StackFailed as e:
            assert "could not be taken away" in str(e)
        assert ["podman", "rm", "-f", "--depend", "-t", "10", f"{kept['project']}_a_1"] in [c for c, _ in engine.cmds]


# spec: DEV-228
@test
def writing_a_file_that_already_holds_the_data_leaves_it_alone():
    """counting a filled copy writes nothing: its folder may belong to the container's user by then"""
    import importlib.util

    spec = importlib.util.spec_from_file_location("seed_common", os.path.join(os.path.dirname(os.path.abspath(__file__)), "seed", "common.py"))
    common = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(common)
    with Tmp() as tmp:
        f = os.path.join(tmp, "stack.env")
        common.atomic_write(f, "A=1\n", 0o644)
        before = os.stat(f).st_ino
        common.atomic_write(f, "A=1\n", 0o644)
        assert os.stat(f).st_ino == before
        common.atomic_write(f, "A=2\n", 0o644)
        with open(f) as r:
            assert r.read() == "A=2\n"


# spec: DEV-226
@test
def the_scripts_that_fill_a_server_get_the_scratch_folder():
    """TMPDIR reaches the stack scripts and the seeding: without it their scratch lands in /tmp, which is memory"""
    old = os.environ.get("TMPDIR")
    with Tmp() as tmp:
        sp, _ = pool(tmp, FakeEngine(), "mail")
        os.environ["TMPDIR"] = tmp
        try:
            assert sp.script_env({"kind": "mail", "env": {}})["TMPDIR"] == tmp
        finally:
            if old is None:
                del os.environ["TMPDIR"]
            else:
                os.environ["TMPDIR"] = old


# spec: DEV-228
@test
def a_copy_made_by_another_version_of_the_seeding_is_filled_again():
    """`make` leaves only a copy that is complete and made by the seeding of today: the stage would not use another one"""
    import prefill

    now = prefill.version_of("mail", "tiny")
    assert prefill.filled({"complete": True, "version": now}, "mail", "tiny")
    assert not prefill.filled({"complete": True, "version": "0"}, "mail", "tiny")
    assert not prefill.filled({"complete": False, "version": now}, "mail", "tiny") and not prefill.filled(None, "mail", "tiny")


# spec: DEV-233
@test
def the_estimate_counts_the_longer_settle_and_says_what_kept_copies_save():
    """A2 settles 4 minutes longer per run, a joint point twice that; a copy that the point before stands on is started once"""
    pts = [{"id": "A2", "runs": 5, "minutes": 15, "driver": "settle"},
           {"id": "C1-small", "runs": 2, "minutes": 10, "driver": "acct-mail", "kind": "mail", "size": "small", "seed_minutes": 7},
           {"id": "C1-again", "runs": 2, "minutes": 10, "driver": "acct-mail", "kind": "mail", "size": "small", "seed_minutes": 7},
           {"id": "F1", "runs": 1, "minutes": 5, "driver": "acct-joint", "kinds": ["mail"], "size": "small", "seed_by_kind": {"mail": 7}}]
    assert memory.totals(pts) == {"runs_min": 40, "settle_min": 28, "seed_min": 7, "start_min": 2}


# spec: DEV-228
@test
def only_a_matrix_server_being_filled_commits_without_waiting_for_the_disk():
    """the folder the variable names holds the module that does it, and a connection it opens has synchronous off"""
    import sqlite3
    import subprocess
    import sys

    import prefill

    assert prefill.filling_env("zammad") == {} and prefill.filling_env("matrix") == {"SHALE_MATRIX_ENV_PYTHONPATH": "/seed/fastsqlite"}
    folder = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "tests", "matrix-env", "seed", "fastsqlite")
    with Tmp() as tmp:
        code = "import sqlite3, sys; print(sqlite3.connect(sys.argv[1]).execute('PRAGMA synchronous').fetchone()[0])"
        out = subprocess.run([sys.executable, "-c", code, os.path.join(tmp, "a.db")], env={**os.environ, "PYTHONPATH": folder}, capture_output=True, text=True, check=True).stdout
        assert out.strip() == "0"


# spec: DEV-201
@test
def every_push_to_the_kept_xwiki_goes_to_a_space_of_its_own():
    """own_space: only the space of the push sink changes, the rest of the vault's settings stays"""
    import acctrun

    with Tmp() as tmp:
        os.makedirs(os.path.join(tmp, ".shale"))
        path = os.path.join(tmp, ".shale", "settings.json")
        before = {"version": 1, "sinks": {"xwiki": {"push": {"enabled": True, "space": "MemorySeed", "user": "shale"}}}}
        with open(path, "w") as f:
            json.dump(before, f)
        assert acctrun.own_space(tmp, "MemorySeed17") == "MemorySeed17"
        with open(path) as f:
            after = json.load(f)
        assert after["sinks"]["xwiki"]["push"].pop("space") == "MemorySeed17"
        del before["sinks"]["xwiki"]["push"]["space"]
        assert after == before


# spec: DEV-204
@test
def a_vault_with_more_people_than_the_lists_have_plain_names_is_made():
    """make-vault.py: 15,300 notes have 408 contacts, more than the 400 plain names (it looped for ever before): 408 different contact notes"""
    import subprocess
    import sys

    with Tmp() as tmp:
        script = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "perf-window", "make-vault.py")
        subprocess.run([sys.executable, script, os.path.join(tmp, "v"), "--notes", "15300", "--links", "100", "--seed", "5"], check=True, stdout=subprocess.DEVNULL, timeout=300)
        assert len(os.listdir(os.path.join(tmp, "v", "addons", "Zammad-Kontakte", "2026", "09"))) == 408
