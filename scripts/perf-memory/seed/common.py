"""The parts every kind of the seeding shares (#1448, part C; spec DEV-190 to DEV-199): sizes, the guards of folders, projects and
addresses, progress, the bounded parallel loop, bounded HTTP, the result line. Standard library only. Invented data only."""
import concurrent.futures
import datetime
import ipaddress
import json
import os
import random
import re
import ssl
import sys
import threading
import time
import tomllib
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
MARKER = ".shale-memory-seed"
VERSION = 1
# the ports of the normal test stacks: a seeding of a big copy never goes to them (DEV-192)
DEFAULT_PORTS = {"matrix": (18448, 18480), "zammad": (18095,), "forgejo": (13000, 13022, 13443), "mastodon": (19443,), "mail": (10993,), "calendar": (15232,)}
# the compose project of a stack kind and what a copy of it must be called (DEV-192): shale-<stack>-mem-<anything>
STACK_OF = {"mail": "mail", "calendar": "caldav", "matrix": "matrix", "zammad": "zammad", "forgejo": "forgejo", "mastodon": "feeds"}


class SeedError(Exception):
    """A failure with a reason for the person; the command ends with status 1."""


class UsageError(SeedError):
    """A wrong command line or refused target; status 2."""


class Partial(Exception):
    """`--limit` was reached: what is there is right, more is missing; status 3."""


def say(text):
    print("seed: " + text, file=sys.stderr, flush=True)


# ---- sizes (DEV-190) ----

def load_sizes(path=None):
    with open(path or HERE / "sizes.toml", "rb") as f:
        return tomllib.load(f)


def plan(kind, size, count, sizes):
    """The numbers to make for `kind` at `size`; `count` replaces the primary number (messages, events, tickets ...)."""
    table = sizes.get(kind)
    if table is None:
        raise UsageError("unknown kind %r (known: %s)" % (kind, ", ".join(sorted(sizes))))
    named = {k: v for k, v in table.items() if isinstance(v, dict)}
    if size not in named:
        raise UsageError("%s has no size %r (it has: %s)" % (kind, size, ", ".join(named)))
    numbers = dict(named[size])
    if count is not None:
        if count < 1:
            raise UsageError("--count must be at least 1")
        numbers[table["primary"]] = count
    if "rooms" in numbers and numbers["rooms"] > numbers["messages"]:
        raise UsageError("more rooms than messages: every room needs a message")
    return numbers


def parse_now(text):
    """The reference date as a UTC time (the 'now' of the data: never read from the clock, DEV-191)."""
    if not text:
        raise UsageError("--now is needed: the reference date the dates of the data count back from (for example 2026-12-01)")
    try:
        when = datetime.datetime.fromisoformat(text)
    except ValueError:
        raise UsageError("--now %r is not a date (2026-12-01 or 2026-12-01T08:30:00)" % text) from None
    return when.replace(tzinfo=datetime.timezone.utc) if when.tzinfo is None else when.astimezone(datetime.timezone.utc)


# ---- what is refused (DEV-192) ----

def check_project(kind, project):
    stack = STACK_OF[kind]
    if not project or not re.fullmatch(r"shale-%s-mem-[a-z0-9][a-z0-9_-]*" % stack, project):
        raise UsageError("--project must be shale-%s-mem-<name> (lower case letters, digits, - and _): a copy of its own, never the normal stack %r" % (stack, "shale-%s-env" % stack))


def refused_folder(path):
    """Why a folder is not for the seeding, or None."""
    home = Path.home().resolve()
    real = Path(os.path.abspath(path))
    parts = real.parts
    if not os.path.isabs(path):
        return "the folder must be an absolute path"
    if real == home or real == Path("/"):
        return "the home folder itself is not a place for seeded data"
    # a drive the desktop mounted (/run/media/<user>/<drive>, and below it) is a disk
    drive = len(parts) >= 5 and parts[1:3] == ("run", "media")
    for top in ("/tmp", "/dev/shm", "/run"):
        if not drive and (real == Path(top) or Path(top) in real.parents):
            return "%s is memory (tmpfs), the data is large: use a folder on disk, for example below /var/tmp" % top
    if home in real.parents:
        below = real.relative_to(home).parts
        if any(p.startswith(".") for p in below):
            return "a dot folder of the home folder (%s) holds the person's own settings and accounts: not here" % below[0]
    if "shale-test" in parts:
        return "the folder of the homelab stack's test values (shale-test) is never used"
    return None


def check_dir(path, kind, seed, now, counts, own):
    """The folder of this seeding. `own`: the seeding makes the folder (files kinds), else it is the stack's own data folder and must exist.
    Returns the folder as a Path; writes or compares the marker."""
    why = refused_folder(path)
    if why:
        raise UsageError("--dir %s: %s" % (path, why))
    folder = Path(os.path.abspath(path))
    marker = folder / MARKER
    params = {"version": VERSION, "kind": kind, "seed": seed, "now": now.isoformat() if now else None, "counts": counts}
    if marker.exists():
        try:
            old = json.loads(marker.read_text())
        except ValueError:
            raise SeedError("%s is not readable: remove the folder or fix the file" % marker) from None
        if old != params:
            raise UsageError("%s holds a seeding with other parameters (%s); this one is %s. Use a new folder, or the same parameters to go on" % (folder, json.dumps(old, sort_keys=True), json.dumps(params, sort_keys=True)))
        return folder
    if folder.exists():
        if not folder.is_dir():
            raise UsageError("--dir %s is not a folder" % folder)
        if own and any(folder.iterdir()):
            raise UsageError("--dir %s is not empty and was not made by this seeding (no %s): not touching it" % (folder, MARKER))
        if not own and not any(folder.iterdir()):
            raise UsageError("--dir %s is empty: it must be the data folder of the stack (the one in SHALE_*_ENV_DIR, after `up`)" % folder)
    elif own:
        folder.mkdir(parents=True)
    else:
        raise UsageError("--dir %s does not exist: it must be the data folder of the stack (after `up`)" % folder)
    marker.write_text(json.dumps(params))
    return folder


def check_address(url, kind):
    """The stack's own address only: this computer, an explicit port that is not the one of the normal stack."""
    try:
        parts = urllib.parse.urlsplit(url)
        port = parts.port
    except ValueError:
        raise UsageError("%r is not an address" % url) from None
    if parts.scheme not in ("http", "https") or parts.username or parts.password or parts.path not in ("", "/") or parts.query or parts.fragment:
        raise UsageError("%r is not a plain address of a stack (http or https, no user, path or query)" % url)
    host = parts.hostname or ""
    try:
        loopback = ipaddress.ip_address(host).is_loopback
    except ValueError:
        loopback = host == "localhost"
    if not loopback:
        raise UsageError("%s is not this computer: the seeding talks to a test stack on 127.0.0.1 only" % host)
    if port is None:
        raise UsageError("the address needs the port of the copy of the stack")
    if port in DEFAULT_PORTS.get(kind, ()):
        raise UsageError("port %d is the one of the normal %s stack: a seeded copy has a port of its own" % (port, kind))
    return "%s://%s:%d" % (parts.scheme, host if ":" not in host else "[%s]" % host, port)


# ---- the data ----

def item_rng(seed, kind, index, salt=""):
    """The generator of one item: the same (seed, kind, index) gives the same data, whatever was made before (resumable)."""
    return random.Random("%s/%s/%s/%s" % (seed, kind, salt, index))


def atomic_write(path, data, file_mode=0o666, dir_mode=0o777):
    """Write a file that is there complete or not at all; folders and files are open for the user the container runs as (DEV-193)."""
    path = Path(path)
    data = data if isinstance(data, bytes) else data.encode("utf-8")
    try:
        if path.read_bytes() == data:  # nothing to write: counting a filled copy whose folder the container took over must not need to (DEV-228)
            return
    except OSError:
        pass
    make_dirs(path.parent, dir_mode)
    tmp = path.with_name(".tmp-%d-%s" % (os.getpid(), path.name))
    with open(tmp, "wb") as f:
        f.write(data)
    os.chmod(tmp, file_mode)
    os.replace(tmp, path)


def make_dirs(path, mode=0o777):
    path = Path(path)
    missing = []
    while not path.exists():
        missing.append(path)
        path = path.parent
    for p in reversed(missing):
        try:
            p.mkdir()
        except FileExistsError:
            pass
        os.chmod(p, mode)


def disk_bytes(path):
    """Bytes on disk below `path` (blocks, as `du`), without following links."""
    total = 0
    for root, dirs, files in os.walk(path):
        for name in files:
            try:
                total += os.lstat(os.path.join(root, name)).st_blocks * 512
            except OSError:
                pass
    return total


def leftover_temp_files(folder):
    """Files a killed run left half written (they never carry a final name); removed before going on."""
    n = 0
    for root, _, files in os.walk(folder):
        for name in files:
            if name.startswith(".tmp-"):
                try:
                    os.unlink(os.path.join(root, name))
                    n += 1
                except OSError:
                    pass
    return n


# ---- progress, the bounded loop ----

class Budget:
    """At most `limit` new items in this run (None: no limit)."""

    def __init__(self, limit):
        self.left = limit
        self.lock = threading.Lock()

    def take(self):
        with self.lock:
            if self.left is None:
                return True
            if self.left <= 0:
                return False
            self.left -= 1
            return True


class Progress:
    def __init__(self, label, total, done=0):
        self.label, self.total, self.done = label, total, done
        self.step = max(1, total // 20)
        self.lock = threading.Lock()
        say("%s: %d of %d there already" % (label, done, total))

    def one(self):
        with self.lock:
            self.done += 1
            if self.done % self.step == 0 or self.done == self.total:
                say("%s: %d of %d" % (self.label, self.done, self.total))


def run_parallel(items, work, workers, budget, progress=None):
    """`work(item)` for the items, at most `workers` at a time, at most the budget; the first error ends it. Raises Partial when the
    budget stopped it with items left."""
    stopped = False
    pending = set()
    with concurrent.futures.ThreadPoolExecutor(max_workers=max(1, workers)) as pool:
        def drain(block):
            nonlocal pending
            done, pending = concurrent.futures.wait(pending, return_when=concurrent.futures.FIRST_COMPLETED if block else concurrent.futures.ALL_COMPLETED)
            for f in done:
                f.result()
                if progress:
                    progress.one()
        try:
            for item in items:
                if not budget.take():
                    stopped = True
                    break
                pending.add(pool.submit(work, item))
                while len(pending) >= workers * 4:
                    drain(True)
            while pending:
                drain(False)
        except BaseException:
            for f in pending:
                f.cancel()
            raise
    if stopped:
        raise Partial()


# ---- bounded HTTP (DEV-195) ----

class Http:
    """JSON over http or https to one server of this computer. Every wait is bounded: a timeout per request, a number of tries, a pause
    that is the server's own Retry-After at most `max_pause` long."""

    def __init__(self, base, cafile=None, headers=None, timeout=30, tries=4, max_pause=30, sleep=time.sleep):
        self.base, self.timeout, self.tries, self.max_pause, self.sleep = base.rstrip("/"), timeout, tries, max_pause, sleep
        self.headers = dict(headers or {})
        self.context = ssl.create_default_context(cafile=str(cafile)) if base.startswith("https") and cafile else None

    def request(self, method, path, body=None, params=None, raw=None, ctype=None, headers=None, replay=True, auth=None):
        """(status, parsed JSON or {}). 4xx other than 429 is returned to the caller, who knows what it means. `replay=False` (a request
        that makes something): only an answer that says the server did not do it (429, 503) or a refused connection is tried again."""
        url = self.base + path + ("?" + urllib.parse.urlencode(params) if params else "")
        data = raw if raw is not None else (json.dumps(body).encode() if body is not None else None)
        last = "no answer"
        for attempt in range(self.tries):
            req = urllib.request.Request(url, data=data, method=method)
            for k, v in {**self.headers, **(headers or {})}.items():
                req.add_header(k, v)
            if auth:
                req.add_header("Authorization", auth)
            if data is not None:
                req.add_header("Content-Type", ctype or "application/json")
            pause = min(2 ** attempt, self.max_pause)
            try:
                with urllib.request.urlopen(req, timeout=self.timeout, context=self.context) as answer:
                    return answer.status, parse_json(answer.read())
            except urllib.error.HTTPError as e:
                payload = parse_json(e.read())
                if e.code not in (429, 502, 503, 504) or (not replay and e.code not in (429, 503)):
                    return e.code, payload
                last = "answered %d" % e.code
                pause = min(retry_after(e, payload) or pause, self.max_pause)
            except (urllib.error.URLError, TimeoutError, ConnectionError, ssl.SSLError, OSError) as e:
                refused = isinstance(getattr(e, "reason", e), ConnectionRefusedError) or isinstance(e, ConnectionRefusedError)
                last = "no connection (%s)" % (getattr(e, "reason", e),)
                if not replay and not refused:
                    raise SeedError("%s %s: %s; not repeated, because it may have been done: run again to go on" % (method, path, last)) from None
            if attempt + 1 < self.tries:
                self.sleep(pause)
        raise SeedError("%s %s%s: %s after %d tries" % (method, self.base, path, last, self.tries))

    def need(self, status_ok, method, path, *args, **kw):
        """request, and a failure with its reason unless the status is one of `status_ok`."""
        status, payload = self.request(method, path, *args, **kw)
        if status not in status_ok:
            raise SeedError("%s %s answered %d%s" % (method, path, status, reason_of(payload)))
        return payload


def parse_json(blob):
    try:
        value = json.loads(blob or b"{}")
    except ValueError:
        return {}
    return value


def reason_of(payload):
    if isinstance(payload, dict):
        text = payload.get("errcode") or payload.get("error") or payload.get("message") or ""
        return ": %s" % str(text)[:120] if text else ""
    return ""


def retry_after(error, payload):
    value = error.headers.get("Retry-After") if error.headers else None
    if value and value.isdigit():
        return int(value)
    ms = payload.get("retry_after_ms") if isinstance(payload, dict) else None
    return -(-int(ms) // 1000) if isinstance(ms, int) else None


def wait_for(check, what, seconds, sleep=time.sleep, every=2):
    """Until `check()` is true, at most `seconds` (counted in the pauses, not by a clock); else a failure that names `what`."""
    waited = 0
    while not check():
        if waited >= seconds:
            raise SeedError("%s did not happen within %d seconds" % (what, seconds))
        sleep(every)
        waited += every


# ---- the result (DEV-194) ----

def result_line(kind, size, seed, now, counts, expected, started, folder, complete, extra=None):
    line = {"kind": kind, "size": size, "seed": seed, "now": now.isoformat() if now else None, "expected": expected, "counts": counts,
            "complete": complete, "seconds": round(time.monotonic() - started, 1), "bytes_on_disk": disk_bytes(folder) if folder else 0, "dir": str(folder)}
    if extra:
        line.update(extra)
    return json.dumps(line, sort_keys=True)
