"""The copies of the test stacks of the account points (#1448, part C, DEV-209).

For each kind of account and size the harness makes a copy of its stack of its own (the compose project `shale-<stack>-mem-<size>`, a port, a data
folder below the run folder with a marker), starts it, seeds it with `seed/seed.py`, lets all runs of that size use it, and takes it away with its
volumes afterwards. It never touches the normal stacks (`shale-<stack>-env`), nor the stacks of the guide videos: a project is acted on only when its
name begins with `shale-<stack>-mem-` AND the folder of the copy carries our marker. Nothing is downloaded: an image that is not there makes the points
of the kind `skipped` with its name; the first `up` of a Zammad copy would clone a compose project, so it is copied from a folder that the person gave.
The order of the seeding is the one of the seeding's README (mail and calendar: seed, then `up`; matrix: `up`, `e2ee`, seed; the rest: `up`, seed).

Everything that starts a program goes through `runner(cmd, env, timeout)` so a test puts a fake in its place; the folder of the checkout is `root`.
"""
import json
import os
import re
import shutil
import socket
import subprocess
import sys
import time

import runenv

STACK_MARKER = ".shale-memory-stack"
SIZES = ("tiny", "small", "medium", "large", "very-large", "archive")
# kind of account -> its stack (None: no server), the script, the first port of the copies (+10 per size), the order of up and seed, what else it needs
KINDS = {
    "mail": {"stack": "mail", "script": "tests/mail-env/mail-env.sh", "port": 11100, "order": "seed-up", "fence": "mail"},
    "calendar": {"stack": "caldav", "script": "tests/caldav-env/caldav-env.sh", "port": 15300, "order": "seed-up", "fence": "caldav"},
    "matrix": {"stack": "matrix", "script": "tests/matrix-env/matrix-env.sh", "port": 19448, "order": "up-e2ee-seed", "fence": "matrix", "tool": "matrix-seed"},
    "zammad": {"stack": "zammad", "script": "tests/zammad-env/zammad-env.sh", "port": 19095, "order": "up-seed", "fence": "zammad", "upstream": True},
    "forgejo": {"stack": "forgejo", "script": "tests/forgejo-env/forgejo-env.sh", "port": 14000, "order": "up-seed", "fence": "forgejo"},
    "mastodon": {"stack": "feeds", "script": "tests/feeds-env/feeds-env.sh", "port": 19444, "order": "up-seed", "fence": "feeds"},
    "dokuwiki": {"stack": None, "order": "seed"},
    # a copy restores the offline snapshot of the stack (`snapshot_present`) and never installs the flavor from the network (tests/xwiki-env/xwiki-env.sh, DEV-213)
    "xwiki": {"stack": "xwiki", "script": "tests/xwiki-env/xwiki-env.sh", "port": 18290, "order": "up-seed", "fence": "xwiki", "snapshot": True},
}
# the kinds whose folder the seeding makes itself and refuses to use when it is not empty and has no marker of its own (DEV-192): the harness's marker and the run
# folder's marker are in the outer folder, the seeding gets a folder `data` below it
# and mastodon: `feeds-env.sh up` takes a data folder only when it is new, empty or its own, which the folder with the harness's marker is not
OWN_FOLDER = ("mail", "calendar", "dokuwiki", "xwiki", "forgejo", "mastodon")
SEED_KIND = {"mail": "mail", "calendar": "calendar", "matrix": "matrix", "zammad": "zammad", "forgejo": "forgejo", "mastodon": "mastodon", "dokuwiki": "dokuwiki", "xwiki": "xwiki"}


class StackSkipped(Exception):
    """The kind cannot be measured here (a missing image, tool or setting): the reason becomes `skipped`."""


class StackFailed(Exception):
    """Making or seeding the copy failed: the reason becomes `failed` for the points of that size."""


def snapshot_present(env=None):
    """Whether the XWiki stack's offline snapshot (the two volumes as tar files in `$SHALE_XWIKI_ENV_CACHE`, default `~/.cache/shale-xwiki-env`) is there: a copy restores from it."""
    env = os.environ if env is None else env
    cache = env.get("SHALE_XWIKI_ENV_CACHE") or os.path.join(env.get("XDG_CACHE_HOME") or os.path.join(os.path.expanduser("~"), ".cache"), "shale-xwiki-env")
    try:
        return any(os.path.isfile(os.path.join(cache, d, "data.tar")) and os.path.isfile(os.path.join(cache, d, "db.tar")) for d in os.listdir(cache))
    except OSError:
        return False


def default_runner(cmd, env=None, timeout=None, cwd=None):
    """(return code, standard output, standard error); a program that is missing or too slow is a code of 127 or 124, never an exception."""
    try:
        p = subprocess.run(cmd, env=env, capture_output=True, text=True, timeout=timeout, cwd=cwd, stdin=subprocess.DEVNULL)
        return p.returncode, p.stdout, p.stderr
    except subprocess.TimeoutExpired as e:
        return 124, e.stdout.decode() if isinstance(e.stdout, bytes) else (e.stdout or ""), "timed out after %s s" % timeout
    except OSError as e:
        return 127, "", f"{type(e).__name__}: {e.strerror or e}"


def data_dir(kind, outer):
    """The folder the seeding of a kind gets: `<outer>/data` when it makes the folder itself (it must not exist yet), else the outer folder (the stack's own data folder)."""
    return os.path.join(outer, "data") if kind in OWN_FOLDER else outer


def project_of(kind, size):
    """`shale-<stack>-mem-<size>`: never the name of a normal stack."""
    stack = KINDS[kind]["stack"]
    if not stack or size not in SIZES:
        raise ValueError(f"no stack project for {kind} {size}")
    return f"shale-{stack}-mem-{size}"


def ours(project, kind):
    """Whether a compose project is one of ours: `shale-<stack>-mem-` and a name of lower case letters, digits and `-`."""
    stack = KINDS[kind]["stack"]
    return bool(stack) and re.fullmatch(rf"shale-{re.escape(stack)}-mem-[a-z0-9][a-z0-9-]*", project or "") is not None


def port_of(kind, size):
    return KINDS[kind]["port"] + 10 * SIZES.index(size)


def port_free(port):
    with socket.socket() as s:
        try:
            s.bind(("127.0.0.1", port))
            return True
        except OSError:
            return False


def images_of(path, env=None):
    """The images a compose file names (`image: X`; `${NAME:-default}` takes its default, a name with no default is left out)."""
    out = []
    try:
        text = open(path, encoding="utf-8").read()
    except OSError:
        return out
    for line in text.splitlines():
        m = re.match(r"\s*image:\s*[\"']?([^\s\"'#]+)", line)
        if not m:
            continue
        ref = re.sub(r"\$\{[A-Za-z_0-9]+:?-([^}]*)\}", r"\1", m.group(1))
        if "$" not in ref and ref not in out:
            out.append(ref)
    return out


def compose_files(root, kind, upstream=None):
    """The compose files whose images the copy of this kind needs: the stack's own, and for Zammad the cloned upstream project."""
    stack = KINDS[kind]["stack"]
    files = [os.path.join(root, "tests", f"{stack}-env", "compose.yaml")] if stack else []
    if upstream and KINDS[kind].get("upstream"):
        files += [os.path.join(upstream, n) for n in ("docker-compose.yml", "docker-compose.yaml", "compose.yaml") if os.path.isfile(os.path.join(upstream, n))]
    return files


class Stacks:
    """The copies of one stage: `ensure` makes and seeds one (once per kind and size), `release` takes it away, `release_all` is the cleanup."""

    def __init__(self, root, folders, runner=default_runner, podman="podman", run_dir=None, upstream=None, tools=None, say=lambda text: None, kept=None):
        self.root, self.folders, self.run, self.podman = root, folders, runner, podman
        self.upstream, self.tools, self.say = upstream, tools or {}, say
        self.copies = {}
        self.failed = {}
        import prefill  # it imports this module

        kept = kept or os.environ.get(prefill.ENV_VAR)
        self.kept = prefill.Kept(kept) if kept else None  # the copies seeded ahead of the stage (DEV-228)

    # ---- what is needed, before anything is made
    def missing_images(self, kind):
        """The images of the kind's stack that this computer does not have (`podman image exists`); nothing is pulled."""
        miss = []
        for f in compose_files(self.root, kind, self.upstream):
            for ref in images_of(f):
                rc, _, _ = self.run([self.podman, "image", "exists", ref])
                if rc != 0 and ref not in miss:
                    miss.append(ref)
        return miss

    def check(self, kind, size):
        """Raises `StackSkipped` with the reason when the copy cannot be made here; nothing has been changed then."""
        k = KINDS[kind]
        if size not in SIZES:
            raise StackSkipped(f"{kind}: unknown size {size}")
        if k.get("snapshot") and not snapshot_present():
            raise StackSkipped("the XWiki stack has no offline snapshot (~/.cache/shale-xwiki-env): a copy only restores it and never installs the flavor from the network; start the normal stack once to make one")
        if k.get("tool") and not self.tools.get(k["tool"]):
            raise StackSkipped(f"the tool {k['tool']} was not given (--tool {k['tool']}=PATH; nothing is downloaded)")
        if k.get("upstream") and not (self.upstream and os.path.isdir(self.upstream)):
            raise StackSkipped("the first start of a Zammad copy clones its compose project from the internet; give --zammad-upstream DIR (the folder tests/zammad-env/.work/upstream of a checkout) so that nothing is downloaded")
        if k["stack"]:
            miss = self.missing_images(kind)
            if miss:
                raise StackSkipped("images that are not here (nothing is pulled): " + ", ".join(miss))
            if not port_free(port_of(kind, size)):
                raise StackFailed(f"the port {port_of(kind, size)} of the copy is in use")

    # ---- making a copy
    def env_of(self, kind, size, folder, project=None, port=None):
        k = KINDS[kind]
        if not k["stack"]:
            return {}
        project, port = project or project_of(kind, size), port or port_of(kind, size)
        s = k["stack"]
        env = {f"SHALE_{s.upper()}_ENV_PROJECT": project}
        if kind == "mail":
            env.update({"SHALE_MAIL_ENV_DATA": os.path.join(folder, "vmail"), "SHALE_MAIL_ENV_PORT_OFFSET": str(port - 10993)})
        elif kind == "calendar":
            env.update({"SHALE_CALDAV_ENV_DATA": folder, "SHALE_CALDAV_ENV_PORT": str(port)})
        elif kind == "matrix":
            env.update({"SHALE_MATRIX_ENV_PORT": str(port), "SHALE_MATRIX_ENV_DIR": folder, "SHALE_MATRIX_ENV_DATA": os.path.join(folder, "synapse-data"),
                        "SHALE_MATRIX_ENV_PUBLIC_PORT": "443"})  # accounts.MATRIX_ADDRESS
        elif kind == "zammad":
            env.update({"SHALE_ZAMMAD_ENV_PORT": str(port), "SHALE_ZAMMAD_ENV_DIR": folder})
        elif kind == "forgejo":
            # Info: the router logs `completed GET …` at that level only, and that line is the proof that the add-on asked (syncwatch.log_hits); the normal stack stays at Warn
            env.update({"SHALE_FORGEJO_ENV_PORT": str(port), "SHALE_FORGEJO_ENV_LOG_LEVEL": "Info"})
        elif kind == "xwiki":
            env.update({"SHALE_XWIKI_ENV_PORT": str(port), "SHALE_XWIKI_ENV_DIR": os.path.join(os.path.dirname(folder), "stack")})
        elif kind == "mastodon":
            env.update({"SHALE_FEEDS_ENV_PORT": str(port), "SHALE_FEEDS_ENV_DIR": folder})
        return env

    def script_env(self, copy):
        tool = {"SHALE_MATRIX_SEED_BIN": self.tools["matrix-seed"]} if copy["kind"] == "matrix" and self.tools.get("matrix-seed") else {}  # the encrypted rooms are made by it
        return {**{k: v for k, v in os.environ.items() if k in ("PATH", "XDG_RUNTIME_DIR", "HOME", "LANG", "TMPDIR")}, **copy["env"], **tool}  # TMPDIR: scratch must not land in /tmp, which is memory

    def seed_cmd(self, copy, now, extra):
        cmd = [sys.executable, os.path.join(self.root, "scripts", "perf-memory", "seed", "seed.py"), SEED_KIND[copy["kind"]], "--size", copy["size"], "--dir", copy["dir"]]
        if copy["project"] and copy["kind"] != "xwiki":  # the xwiki seeding only writes a vault: it refuses a project and a port
            cmd += ["--project", copy["project"], "--port", str(copy["port"])]
        if copy["kind"] in ("mail", "calendar", "dokuwiki", "mastodon"):
            cmd += ["--now", now]
        return cmd + list(extra)

    def script(self, copy, *verb):
        return [os.path.join(self.root, KINDS[copy["kind"]]["script"]), *verb]

    def seed(self, copy, now, extra, limit_s):
        """Runs the seeding until it is complete, within `limit_s` seconds in all; a run that failed is run again once (the seeding goes on where it
        stopped, DEV-193) unless it was refused (exit 2). Returns the result line (one JSON object) of the last run."""
        end, reason = time.monotonic() + limit_s, "no message"
        for attempt in range(2):
            left = end - time.monotonic()
            if left <= 0:
                break
            rc, out, err = self.run(self.seed_cmd(copy, now, extra), self.script_env(copy), timeout=left)
            try:
                result = json.loads((out.strip().splitlines() or [""])[-1])
            except ValueError:
                result = None
            if rc == 0 and result is not None and result.get("complete"):
                return result
            reason = f"exit {rc}: " + (err.strip().splitlines() or ["no message"])[-1][:200]
            if rc == 2:
                break
        raise StackFailed(f"seeding {copy['kind']} {copy['size']} failed ({reason}), within {limit_s} s")

    def up_steps(self, copy, now, extra, limit_s, only=None):
        kind, order = copy["kind"], only or KINDS[copy["kind"]]["order"]
        result = None
        for step in order.split("-"):
            if step == "seed":
                result = self.seed(copy, now, extra, limit_s)
            elif step == "up":
                rc, out, err = self.run(self.script(copy, "up"), self.script_env(copy), timeout=3600)
                if rc != 0:
                    raise StackFailed(f"`{KINDS[kind]['stack']}-env.sh up` failed (exit {rc}): {(err.strip().splitlines() or ['no message'])[-1][:200]}")
            elif step == "e2ee":
                rc, out, err = self.run(self.script(copy, "e2ee", self.tools["matrix-seed"]), self.script_env(copy), timeout=3600)
                if rc != 0:
                    raise StackFailed(f"`matrix-env.sh e2ee` failed (exit {rc}): {(err.strip().splitlines() or ['no message'])[-1][:200]}")
        return result

    def ensure(self, kind, size, now, limit_s, extra=(), tag=None, keep=()):
        """The copy of `kind` and `size`, made and seeded (a second call returns the same one; a seeding that failed is not tried again in this stage). The copies that are not this one
        and not in `keep` (keys `(kind, size, extra)`) are taken away first: a copy of the same kind and another size never stands beside it (their host names would be the same).
        Raises `StackSkipped` or `StackFailed`; a failed copy is taken away again at once."""
        key = (kind, size, tuple(extra))
        self.release_except({key, *keep})
        if key in self.copies:
            return self.copies[key]
        if key in self.failed:
            raise StackFailed(self.failed[key])
        prefilled = "no: no kept copies were named"
        if self.kept:
            copy, why = self.kept.take(self, kind, size, extra, now)
            if copy:
                copy["prefilled"] = "yes"
                self.copies[key] = copy
                self.say(f"{kind} {size}: the kept copy is used")
                return copy
            prefilled = "no: " + why
            self.say(f"{kind} {size}: filled by the stage itself ({why})")
        self.check(kind, size)
        outer = self.folders.make()
        folder = data_dir(kind, outer)
        copy = {"kind": kind, "size": size, "dir": folder, "outer": outer, "project": project_of(kind, size) if KINDS[kind]["stack"] else None,
                "port": port_of(kind, size) if KINDS[kind]["stack"] else None, "env": {}, "key": key, "root": self.root, "prefilled": prefilled}
        copy["env"] = self.env_of(kind, size, folder)
        with open(os.path.join(outer, STACK_MARKER), "w") as f:
            json.dump({"kind": kind, "size": size, "project": copy["project"], "pid": os.getpid(), "start": runenv.start_ticks(os.getpid()), "tag": tag}, f)
        if KINDS[kind].get("upstream"):
            self.say(f"zammad copy: the compose project is copied from {os.path.basename(self.upstream)}, not cloned")
            shutil.copytree(self.upstream, os.path.join(outer, ".work", "upstream"), symlinks=True)
        self.copies[key] = copy
        t0 = time.monotonic()
        try:
            copy["seed"] = self.up_steps(copy, now, extra, limit_s)
            copy["seed_s"] = round(time.monotonic() - t0, 1)  # what making and seeding it took, for the estimate (DEV-220)
        except (StackFailed, StackSkipped) as e:
            self.failed[key] = str(e)
            self.release(copy)
            raise
        return copy

    def ensure_many(self, wanted, now, limits, tag=None, gate=None):
        """The copies of several kinds at once (a joint run: `wanted` is [(kind, size, extra)], `limits` {kind: seconds of seeding}); {kind: copy}. They stand side by side, so the
        servers are all up while the run goes on; one that cannot be made raises its `StackSkipped` or `StackFailed` and the point is not run (the others stay for the next point)."""
        keys = {(k, sz, tuple(ex)) for k, sz, ex in wanted}
        for kind, size, extra in wanted:
            if gate and (kind, size, tuple(extra)) not in self.copies:
                gate(kind, size)  # the memory of the machine, before a server is started (it raises StackFailed when it stays tight)
            self.ensure(kind, size, now, limits[kind], extra, tag, keep=keys)
        return {k: self.copies[(k, sz, tuple(ex))] for k, sz, ex in wanted}

    def release_except(self, keys):
        """Takes away every copy whose key is not in `keys` (the copy of the next point is kept, so it is not seeded twice)."""
        for copy in list(self.copies.values()):
            if copy["key"] not in keys:
                self.release(copy)

    # ---- taking a copy away
    def release(self, copy):
        """Takes the copy away: `reset` of its stack (containers and volumes of its project), the leftovers of the project by label, and its folder."""
        self.copies.pop(copy["key"], None)
        if copy.get("kept"):  # a kept copy is stopped and restored, never removed
            try:
                self.kept.put_back(self, copy)
            except (StackFailed, OSError) as e:
                self.say(f"kept copy {copy['kept']}: not put back ({e}); it is restored before its next use")
            return True
        marker = os.path.join(copy["outer"], STACK_MARKER)
        if not os.path.isfile(marker):
            return False
        if copy["project"] and ours(copy["project"], copy["kind"]):
            rc, _, _ = self.run(self.script(copy, "reset"), self.script_env(copy), timeout=1800)
            self.remove_project(copy["project"])
        self.remove_dir(copy["outer"])
        return True

    def remove_project(self, project):
        """What `reset` left of a project of ours: its containers and volumes by the label of compose, never another project and never a kept copy."""
        import prefill

        if prefill.is_kept(project):
            return
        label = f"label=com.docker.compose.project={project}"
        rc, out, _ = self.run([self.podman, "ps", "-a", "--filter", label, "--format", "{{.Names}}"])
        for name in out.split() if rc == 0 else []:
            self.run([self.podman, "rm", "-f", "-t", "0", name])
        rc, out, _ = self.run([self.podman, "volume", "ls", "--filter", label, "--format", "{{.Name}}"])
        for name in out.split() if rc == 0 else []:
            self.run([self.podman, "volume", "rm", "-f", name])

    def remove_dir(self, folder):
        """The folder of a copy (only with our marker): a file that a container made belongs to a sub-uid, so `podman unshare rm -rf` removes it."""
        if not os.path.isfile(os.path.join(folder, STACK_MARKER)):
            return
        self.run([self.podman, "unshare", "rm", "-rf", "--", folder])
        if not self.folders.remove(folder) and os.path.isdir(folder) and not os.path.islink(folder):
            shutil.rmtree(folder, ignore_errors=True)

    def release_all(self):
        for copy in list(self.copies.values()):
            self.release(copy)

    def stale(self, parent):
        """After a crash: the copies an earlier stage left directly in `parent` (no link, ours, marker, its process gone) are taken away the same way."""
        done = []
        if self.kept:
            self.kept.recover(self)
        try:
            names = sorted(os.listdir(parent))
        except OSError:
            return done
        for name in names:
            path = os.path.join(parent, name)
            try:
                if not name.startswith(runenv.PREFIX) or os.path.islink(path) or os.lstat(path).st_uid != os.getuid():
                    continue
                with open(os.path.join(path, STACK_MARKER)) as f:
                    mark = json.load(f)
            except (OSError, ValueError):
                continue
            if mark.get("start") is not None and runenv.start_ticks(mark.get("pid")) == mark["start"]:
                continue
            kind = mark.get("kind")
            import prefill

            if kind in KINDS and ours(mark.get("project"), kind) and not prefill.is_kept(mark.get("project")):
                copy = {"kind": kind, "size": mark.get("size"), "dir": data_dir(kind, path), "outer": path, "project": mark["project"], "env": self.env_of(kind, mark.get("size"), data_dir(kind, path)), "key": ("stale", path)}
                self.run(self.script(copy, "reset"), self.script_env(copy), timeout=1800)
                self.remove_project(mark["project"])
            self.remove_dir(path)
            done.append(name)
        return done


def default_runner_env(cmd, env=None, timeout=None):
    """`default_runner` for a program whose environment is given whole (a TeX of the tree under test: its own PATH, no HOME of ours)."""
    return default_runner(cmd, env=env, timeout=timeout)
