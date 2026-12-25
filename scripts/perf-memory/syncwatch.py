"""When is a first sync over? (#1448, part C, DEV-209)

The end of a first sync is Shale having everything it fetches by itself. Each kind has its own sign, the first that applies:

  mail         the rows of `messages` in `<data>/shale/mail/index.sqlite` reach the number of messages of the seeding that lie in Shale's window (3 years, `window_years`)
  mastodon     the rows of `posts` in `<data>/shale/social-posts.db` reach the number of posts of the seeding, at most the 10,000 the index keeps. Shale loads only what is
               scrolled to, so the workload presses Page Down in the Feeds view until the count is reached or grows no more (the index also takes at most 200 new posts per check)
  zammad       the notes below the add-on's folder of the vault reach the number of tickets the seeding made (the account never asks before a big first sync)
  dokuwiki     the import command ended with exit 0 and the notes of the new folder are as many as the pages
  xwiki        the push command ended with exit 0
  calendar, forgejo, matrix
               there is no count that is known and readable on disk (the add-ons keep their caches in places the harness has not verified, and Matrix pages its rooms): the
               fall-back is *quiet*: the tree of processes used at most `settle_cpu_low_cores` cores on average for `quiet_min` minutes while the store on disk grew by less than
               1 % in that time, and the store grew at all since the start (a sync that wrote nothing is not a first sync). `quiet_min` is data of points.toml.

`Watch` is fed with what the run sees (time, processor seconds of the tree, bytes of the store, the count) and answers `done`, `going` or `stuck`; it reads no clock itself.
"""
import os
import re
import sqlite3

COUNTED = ("mail-index", "posts-index", "notes", "cli-notes", "cli-rest")  # the signs that have a count to reach
SQL = {"mail-index": ("shale/mail/index.sqlite", "SELECT count(*) FROM messages"), "posts-index": ("shale/social-posts.db", "SELECT count(*) FROM posts")}


def count_rows(data_dir, sign):
    """The rows of a store of Shale, read-only; None while the file or the table is not there yet (or Shale holds it: a read that fails is tried again later)."""
    rel, query = SQL[sign]
    path = os.path.join(data_dir, rel)
    if not os.path.exists(path):
        return None
    try:
        conn = sqlite3.connect(f"file:{path}?mode=ro", uri=True, timeout=2)
        try:
            return conn.execute(query).fetchone()[0]
        finally:
            conn.close()
    except sqlite3.Error:
        return None


def count_notes(vault, folder):
    """The notes (`.md`) below any folder of the vault called `folder` (the add-ons' folder lies below the add-ons folder, ADDON-006)."""
    total = 0
    for dp, dn, fn in os.walk(vault):
        dn[:] = [d for d in dn if d != ".shale" and d != ".git"]
        if folder in dp.split(os.sep):
            total += sum(1 for f in fn if f.endswith(".md"))
    return total


def store_bytes(*folders):
    """Bytes of files below the folders (links not followed): the size of the store on disk."""
    total = 0
    for folder in folders:
        for dp, dn, fn in os.walk(folder, followlinks=False):
            for f in fn:
                try:
                    total += os.lstat(os.path.join(dp, f)).st_size
                except OSError:
                    pass
    return total


def store_rows(folder):
    """Rows of the SDK's databases of the Matrix add-on (`<data>/shale/addons/matrix/<account>/*.sqlite3`, plain SQLite: Shale passes no passphrase, crates/shale-addon-matrix/src/hub.rs),
    the media cache and the tables of locks left out, read-only. A count of rows does not wobble as the bytes of a database do (pages, the write-ahead log). 0 when there is none."""
    total = 0
    for dp, _, fn in os.walk(folder):
        for f in fn:
            if not f.endswith(".sqlite3") or f.startswith("matrix-sdk-media"):
                continue
            try:
                conn = sqlite3.connect(f"file:{os.path.join(dp, f)}?mode=ro", uri=True, timeout=2)
                try:
                    for (name,) in conn.execute("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name <> 'lease_locks'").fetchall():
                        total += conn.execute(f'SELECT count(*) FROM "{name}"').fetchone()[0]
                finally:
                    conn.close()
            except sqlite3.Error:
                continue
    return total


def growth(kind, data_dir, vault):
    """What grows while a sync without a count goes on: the rows of the Matrix store, else the bytes of the store and the vault."""
    if kind == "matrix":
        return store_rows(os.path.join(data_dir, "shale", "addons", "matrix"))
    return store_bytes(data_dir, vault)


def xwiki_pages(port, space, vault, opener=None, workers=8):
    """How many of the vault's notes exist as pages on the server, asked over its REST API as the stack's test user (127.0.0.1, the copy's port). One note is one page `WebHome` of
    nested spaces below `space` (the form the add-on uses: `.../spaces/Docs/spaces/Printers/spaces/Old/spaces/Notes/pages/WebHome`, crates/shale-addon-xwiki, its tests, XWIKI-021),
    so every nested page is counted and there is no cap on a page size or a number of results: each page is a GET that answers 200 or 404. Returns (found, asked)."""
    import base64
    import concurrent.futures
    import urllib.error
    import urllib.parse
    import urllib.request

    notes = []
    for dp, dn, fn in os.walk(vault):
        dn[:] = [d for d in dn if not d.startswith(".")]
        notes += [os.path.relpath(os.path.join(dp, f), vault) for f in fn if f.endswith(".md")]
    auth = "Basic " + base64.b64encode(b"shale:shale-xwiki-env-user-1").decode()

    def exists(rel):
        parts = [space] + rel[: -len(".md")].split(os.sep)
        path = "".join("/spaces/" + urllib.parse.quote(p, safe="") for p in parts) + "/pages/WebHome"
        req = urllib.request.Request(f"http://127.0.0.1:{port}/rest/wikis/xwiki{path}", headers={"Authorization": auth, "Accept": "application/json"})
        try:
            with (opener or urllib.request.urlopen)(req, timeout=60) as r:
                return r.status == 200
        except urllib.error.HTTPError as e:
            if e.code == 404:
                return False
            raise

    with concurrent.futures.ThreadPoolExecutor(workers) as pool:
        return sum(pool.map(exists, notes)), len(notes)


def read_count(expect, data_dir, vault):
    """The count of the kind's sign now, or None (no count: the fall-back)."""
    sign = expect["sign"]
    if sign in SQL:
        return count_rows(data_dir, sign)
    if sign in ("notes", "cli-notes"):
        return count_notes(vault, expect["folder"])
    return None


ANSI = re.compile(r"\x1b\[[0-9;?]*[ -/]*[@-~]")  # colour and cursor codes of a terminal logger
# the list requests of the forge view: `…/issues?state=open&type=issues&sort=recentupdate&limit=30&page=N` (crates/shale-addon-forge/src/gitea/mod.rs: `limit` is VIEW_PAGE, 30,
# crates/shale-addon-forge/src/page.rs). The background "did anything change" request has `limit=1&page=1&since=…` (`unchanged`) and is not matched, so a hit is a page of a list that was asked for.
FORGE_LIST = r"completed GET /api/v1/repos/\S+/issues\?\S*?&limit=30&page=(\d+)(?=[&\s]|$)"


def log_text(run, podman, project, service, since):
    """The log of the stack copy's container `service` since `since` (unix seconds), without colour codes: the container is found by the compose project and service labels of OUR
    copy, read-only (`podman ps`, `podman logs`). Empty when the container or the log is not there."""
    rc, out, _ = run([podman, "ps", "--filter", f"label=com.docker.compose.project={project}", "--filter", f"label=com.docker.compose.service={service}", "--format", "{{.Names}}"])
    names = out.split() if rc == 0 else []
    text = ""
    for name in names[:1]:
        rc, out, err = run([podman, "logs", "--since", str(int(since)), name])
        text = out + err
    return ANSI.sub("", text)


def log_seen(run, podman, project, service, since, patterns, pages_of=None):
    """({pattern: lines}, [the distinct values of group 1 of `pages_of`, as numbers, sorted]) of the server's log since `since`. The server's own log is the proof that an add-on's
    helper really asked it (Forgejo logs `completed GET /api/v1/repos/…/issues…` at level Info, which the harness sets for its copy; Radicale `REPORT request for '/shale/cal-01/'`)."""
    text = log_text(run, podman, project, service, since)
    pages = sorted({int(m) for m in re.findall(pages_of, text)}) if pages_of else []
    return {p: len(re.findall(p, text)) for p in patterns}, pages


def log_hits(run, podman, project, service, since, patterns):
    """{pattern: lines} of the server's log (see `log_seen`); empty counts when the container or the log is not there."""
    return log_seen(run, podman, project, service, since, patterns)[0]


class Watch:
    """The end of a first sync from what is seen. `quiet_s`: the window of the fall-back; `low_cores`: the processor use that is quiet;
    `grow_tol`: the store may grow by this fraction in the window and still be quiet."""

    def __init__(self, expect, quiet_s, low_cores, grow_tol=0.01, stuck_s=None, proof_wait_s=None):
        self.expect, self.quiet_s, self.low, self.tol, self.stuck_s = expect, quiet_s, low_cores, grow_tol, stuck_s
        self.hist, self.count, self.last_growth = [], None, None
        # what the store held before the sampled start, when it had a store (the Matrix sign-in makes one): a sync that is over before the first sample has grown it all the same
        self.base = None
        # `server-log`: there is no store on disk to grow (the forge helper's cache is in memory, the calendar's events are not cached), so the end is: the server's log shows the
        # requests the kind must have made (`proof`), then the processors quiet. Without a proof after `proof_wait_s` the state is `nothing`, not two hours of waiting.
        self.proof, self.proof_wait_s, self.armed_at = False, proof_wait_s, None

    def arm(self, t):
        """The time the wait for the proof counts from (a list that is opened later than the start of the run: the forge of a joint run is clicked after the feed was scrolled)."""
        self.armed_at = t

    def feed(self, t, cpu_s, nbytes, count=None):
        self.hist.append((t, cpu_s, nbytes))
        if count is not None:
            if self.count is None or count > self.count:
                self.last_growth = t
            self.count = count
        elif len(self.hist) == 1 or nbytes > self.hist[-2][2]:
            self.last_growth = t

    def reached(self):
        """The fraction of the expected count that the store has (None when the sign has no count)."""
        want = self.expect.get("count") or 0
        if self.expect["sign"] not in SQL and self.expect["sign"] not in ("notes", "cli-notes") or want <= 0 or self.count is None:
            return None
        return min(1.0, self.count / want)

    def quiet(self):
        """The fall-back: for the last `quiet_s` the tree was nearly idle and the store hardly grew, and it had grown since the start."""
        if len(self.hist) < 2 or self.hist[-1][0] - self.hist[0][0] < self.quiet_s:
            return False
        t_end = self.hist[-1][0]
        window = [h for h in self.hist if t_end - h[0] <= self.quiet_s]
        first = window[0]
        if t_end - first[0] < self.quiet_s * 0.9:
            return False
        cores = (self.hist[-1][1] - first[1]) / max(1e-9, t_end - first[0])
        grew = self.hist[-1][2] - first[2]
        base = max(1, self.hist[-1][2])
        needs_growth = self.expect["sign"] != "server-log"
        start = self.hist[0][2] if self.base is None else self.base
        return cores <= self.low and (grew <= self.tol * base) and (not needs_growth or self.hist[-1][2] > start)

    def state(self):
        """`done`, `going`, `stuck` or `nothing` (a count that has not grown for `stuck_s` seconds and is short of the expected number)."""
        if self.expect["sign"] == "server-log":
            if not self.proof:
                start = self.hist[0][0] if self.armed_at is None and self.hist else self.armed_at
                return "nothing" if self.proof_wait_s is not None and self.hist and start is not None and self.hist[-1][0] - start >= self.proof_wait_s else "going"
            return "done" if self.quiet() else "going"
        frac = self.reached()
        if frac is not None:
            if frac >= 1.0:
                return "done"
            if self.stuck_s and self.last_growth is not None and self.hist and self.hist[-1][0] - self.last_growth >= self.stuck_s:
                return "stuck"
            return "going"
        return "done" if self.quiet() else "going"
