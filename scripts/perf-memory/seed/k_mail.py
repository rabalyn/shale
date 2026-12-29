"""Mail (DEV-197): maildir files for the mail stack's Dovecot, written directly as tests/mail-env/seed/seed.sh does (the received date of a
message is the modification time of its file, a message in new/ is unseen). The same (seed, now, index) gives the same message.

Folder layout of the stack (mailbox_list_layout = fs): <folder>/vmail/alice@shale.test/mail/{cur,new,tmp} is the INBOX, a folder is a
folder below it, Work/Projects is a folder in a folder. The messages are dated over the 3 years before `--now` (Shale's first sync
fetches `window_years` = 3, src/mail/imap_sync.rs: SINCE the same day 3 years before; the stack's INBOX search counts the file's time)."""
import base64
import datetime
import email.header
import email.utils
import os
import re
from pathlib import Path

import common
import textgen

USER = "alice@shale.test"
# (folder, weight) of the conversations and of the bulk mail
CONVERSATION = [("", 0.55), ("Work", 0.15), ("Work/Projects", 0.10), ("Archive", 0.20)]
BULK = [("Newsletters", 0.6), ("Trash", 0.2), ("Junk", 0.2)]
PATTERNS = [(1,) * 8, (3, 1, 1, 1, 1, 1), (2, 2, 2, 2), (4, 4), (1, 1, 6), (5, 1, 1, 1), (3, 3, 2), (1,) * 8]
NAME = re.compile(r"\.M(\d+)P0\.mem,")


def window_days(now):
    """Days from the first day of Shale's window (3 years back, the same day) to `now`."""
    start = now.replace(year=now.year - 3, day=min(now.day, 28)) if now.month == 2 and now.day == 29 else now.replace(year=now.year - 3)
    return (now - start).days


def pick(r, table):
    x, acc = r.random(), 0.0
    for name, weight in table:
        acc += weight
        if x < acc:
            return name
    return table[-1][0]


def group_of(seed, i):
    """(group id, position in the group, size of the group) of message `i`: blocks of 8 are cut into groups (threads) by a pattern."""
    block, pos = divmod(i, 8)
    sizes = PATTERNS[common.item_rng(seed, "mail", block, "pattern").randrange(len(PATTERNS))]
    start = 0
    for n, size in enumerate(sizes):
        if pos < start + size:
            return (block, n), pos - start, size
        start += size
    raise AssertionError("a pattern covers its block")


def correspondent(r):
    first, last = textgen.person(r)
    return "%s %s" % (first, last), "%s.%s@example.test" % (first.lower(), last.lower().replace("-test", ""))


def make(seed, now, i):
    """The message `i`: (folder, bytes, unix time, flags, unseen)."""
    gid, k, size = group_of(seed, i)
    g = common.item_rng(seed, "mail", "%s.%s" % gid, "group")
    bulk = g.random() < 0.2
    folder = pick(g, BULK if bulk else CONVERSATION)
    name, address = correspondent(g)
    topic = textgen.title(g)
    days = window_days(now)
    base_age = 1.0 + (days - 3.0) * g.random() ** 1.4
    steps = [g.uniform(0.1, 2.0) for _ in range(8)]
    age = max(base_age - sum(steps[:k]), 1.0 / 24 + 0.01 * k)
    when = now - datetime.timedelta(days=age)
    r = common.item_rng(seed, "mail", i)
    reply = (not bulk) and k % 2 == 1
    if reply:
        folder = "Sent"
        sender, to = "Alice Test <%s>" % USER, "%s <%s>" % (name, address)
    else:
        sender, to = "%s <%s>" % (name, address), USER
    subject = ("Re: " if k else "") + topic
    headers = ["From: " + sender, "To: " + to, "Subject: " + encode_subject(subject, i), "Date: " + email.utils.format_datetime(when),
               "Message-ID: <mem-%d@mem.example.test>" % i, "MIME-Version: 1.0"]
    if k:
        first = i - k
        headers += ["In-Reply-To: <mem-%d@mem.example.test>" % (i - 1), "References: " + " ".join("<mem-%d@mem.example.test>" % j for j in range(first, i))]
    body = body_of(r, name)
    data = ("\r\n".join(headers) + "\r\n" + body).encode("utf-8")
    seen_roll = r.random()
    unseen = (not reply) and folder in ("", "Newsletters") and age < 30 and seen_roll < 0.12
    flags = "S" if not unseen else ""
    if r.random() < 0.02 and not unseen:
        flags = "FS"
    if (not reply) and k + 1 < size and not bulk and "S" in flags and r.random() < 0.4:
        flags = "".join(sorted(set(flags + "R")))
    return folder, data, int(when.timestamp()), flags, unseen


def encode_subject(text, i):
    if i % 20 == 7:
        return email.header.Header(text + " - Grüße", "utf-8").encode()
    return text


def body_of(r, name):
    """The part of the message after the headers: mostly short plain text, some HTML, some long, a few with an attachment (mean about 15 KB)."""
    x = r.random()
    if x < 0.70:
        return plain(textgen.text_of_size(r, r.randint(400, 3500)))
    if x < 0.895:
        text = textgen.text_of_size(r, r.randint(3000, 16000))
        html = "<html><body><h2>%s</h2>%s<p><a href=\"https://example.org/%s\">Open the page</a></p></body></html>" % (textgen.title(r), "".join("<p>%s</p>\r\n" % p for p in text.split("\n\n")) * 2, textgen.word(r))
        return alternative(text, html)
    if x < 0.98:
        return plain(textgen.text_of_size(r, r.randint(8000, 40000)))
    raw = r.randbytes(r.randint(40_000, 400_000))
    fname = "%s-%d.bin" % (textgen.word(r), r.randint(100, 999))
    text = textgen.text_of_size(r, r.randint(300, 1500))
    attached = base64.encodebytes(raw).decode().replace("\n", "\r\n")
    return ("Content-Type: multipart/mixed; boundary=\"MEMB\"\r\n\r\n--MEMB\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n%s\r\n--MEMB\r\nContent-Type: application/octet-stream; name=\"%s\"\r\n"
            "Content-Disposition: attachment; filename=\"%s\"\r\nContent-Transfer-Encoding: base64\r\n\r\n%s--MEMB--\r\n" % (crlf(text), fname, fname, attached))


def plain(text):
    return "Content-Type: text/plain; charset=utf-8\r\n\r\n" + crlf(text) + "\r\n"


def alternative(text, html):
    return ("Content-Type: multipart/alternative; boundary=\"MEMA\"\r\n\r\n--MEMA\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n%s\r\n--MEMA\r\n"
            "Content-Type: text/html; charset=utf-8\r\n\r\n%s\r\n--MEMA--\r\n" % (crlf(text), crlf(html)))


def crlf(text):
    return text.replace("\r\n", "\n").replace("\n", "\r\n")


def root_of(folder):
    return Path(folder) / "vmail" / USER / "mail"


def folder_path(root, name):
    return root / name if name else root


def existing(root):
    """The indexes of the messages that are on disk (their files are complete: written whole or not at all)."""
    found = set()
    if not root.exists():
        return found
    for dirpath, dirs, files in os.walk(root):
        if os.path.basename(dirpath) in ("cur", "new"):
            for name in files:
                m = NAME.search(name)
                if m:
                    found.add(int(m.group(1)))
    return found


def count_by_folder(root, window_start_ts):
    counts, in_window = {}, 0
    for dirpath, dirs, files in os.walk(root):
        if os.path.basename(dirpath) in ("cur", "new"):
            name = os.path.relpath(os.path.dirname(dirpath), root)
            name = "INBOX" if name == "." else name
            for f in files:
                if NAME.search(f):
                    counts[name] = counts.get(name, 0) + 1
                    if os.lstat(os.path.join(dirpath, f)).st_mtime >= window_start_ts:
                        in_window += 1
    return counts, in_window


def write_one(ctx, root, i):
    folder, data, ts, flags, unseen = make(ctx.seed, ctx.now, i)
    where = folder_path(root, folder)
    for sub in ("cur", "new", "tmp"):
        common.make_dirs(where / sub)
    base = "%d.M%dP0.mem,S=%d" % (ts, i, len(data))
    target = where / ("new" if unseen else "cur") / (base if unseen else base + ":2," + flags)
    common.atomic_write(target, data, 0o666)
    os.utime(target, (ts, ts))


def run(ctx):
    top = root_of(ctx.folder)
    common.make_dirs(top)
    common.make_dirs(top.parent.parent)
    # the stack's own seed service leaves a folder alone that has this file (tests/mail-env/seed/seed.sh): it would add its small mailboxes
    common.atomic_write(top.parent.parent / ".seeded", "seeded by scripts/perf-memory/seed (mail)\n")
    common.leftover_temp_files(ctx.folder)
    have = existing(top)
    total = ctx.counts["messages"]
    todo = [i for i in range(total) if i not in have]
    progress = common.Progress("mail", total, total - len(todo))
    try:
        common.run_parallel(todo, lambda i: write_one(ctx, top, i), ctx.workers, ctx.budget, progress)
        partial = False
    except common.Partial:
        partial = True
    start = ctx.now - datetime.timedelta(days=window_days(ctx.now))
    by_folder, in_window = count_by_folder(top, start.timestamp())
    write_stack_env(ctx)
    return {"messages": sum(by_folder.values())}, {"folders": by_folder, "in_window": in_window, "user": USER}, partial


def write_stack_env(ctx):
    lines = ["SHALE_MAIL_ENV_PROJECT=%s" % ctx.project, "SHALE_MAIL_ENV_DATA=%s" % (ctx.folder / "vmail"), "SHALE_MAIL_ENV_PORT_OFFSET=%d" % (ctx.port - 10993)]
    common.atomic_write(ctx.folder / "stack.env", "\n".join(lines) + "\n", 0o644)
