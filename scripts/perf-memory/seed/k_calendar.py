"""Calendar (DEV-198): .ics files in the file tree of Radicale (tests/caldav-env: `filesystem_folder = /data/collections`, the account `shale`).

How the events are counted, as the code counts them: Shale asks each calendar for the events of a window with one calendar-query REPORT
(`crates/shale-addon-caldav/src/sync.rs`: DAYS_BACK = 120, DAYS_AHEAD = 400 around the day of `now`) and every resource the server returns is
one event of the status line ("CalDAV . N events"); a recurring series is ONE resource however many occurrences it has. So `events` is the number
of .ics files, every one has at least one occurrence inside the window, and about one in seven is a series (daily, weekly, monthly; some begin
before the window and run into it, some have an exception). `report` says how many files are series and how many have an occurrence in the window."""
import datetime
import os
import re
from pathlib import Path

import common
import textgen

DAYS_BACK, DAYS_AHEAD = 120, 400
# the last days of the window are left out, so that an event is inside whatever the hour of the day
MARGIN = 10
CALENDARS = 4
PROPS = '{"tag": "VCALENDAR", "D:displayname": "%s", "C:supported-calendar-component-set": "VEVENT", "ICAL:calendar-color": "%s"}'
COLOURS = ["#1971c2", "#2f9e44", "#e8590c", "#9c36b5"]
FILE = re.compile(r"^mem-(\d+)\.ics$")


def fmt(t):
    return t.strftime("%Y%m%dT%H%M%SZ")


def make(seed, now, i):
    """Event `i`: (calendar index, file text). Its first occurrence is inside the window; a series may begin before it."""
    r = common.item_rng(seed, "calendar", i)
    day0 = now.replace(hour=0, minute=0, second=0, microsecond=0)
    kind = r.random()
    all_day = r.random() < 0.08
    rule = ""
    if kind < 0.02:
        # a series that began before the window and runs into it
        start = day0 - datetime.timedelta(days=r.randint(DAYS_BACK + 20, 360))
        rule = "FREQ=WEEKLY;UNTIL=%s" % fmt(day0 + datetime.timedelta(days=r.randint(60, DAYS_AHEAD - MARGIN)))
    else:
        start = day0 + datetime.timedelta(days=r.randint(-(DAYS_BACK - MARGIN), DAYS_AHEAD - MARGIN))
        if kind < 0.14:
            rule = r.choice(["FREQ=DAILY;COUNT=%d" % r.randint(3, 20), "FREQ=WEEKLY;COUNT=%d" % r.randint(4, 30), "FREQ=MONTHLY;COUNT=%d" % r.randint(3, 9)])
    if all_day:
        lines = ["DTSTART;VALUE=DATE:%s" % start.strftime("%Y%m%d"), "DTEND;VALUE=DATE:%s" % (start + datetime.timedelta(days=r.randint(1, 3))).strftime("%Y%m%d")]
    else:
        start = start.replace(hour=r.randint(7, 18), minute=r.choice([0, 15, 30, 45]))
        lines = ["DTSTART:" + fmt(start), "DTEND:" + fmt(start + datetime.timedelta(minutes=r.choice([30, 45, 60, 90, 120])))]
    if rule:
        lines.append("RRULE:" + rule)
        if "COUNT" in rule and r.random() < 0.3:
            lines.append("EXDATE:" + fmt(start + datetime.timedelta(days=7 if "WEEKLY" in rule else 1)))
    summary = textgen.title(r)
    lines += ["SUMMARY:" + summary, "LOCATION:Room %d, %s" % (r.randint(1, 40), textgen.word(r).capitalize()), "DESCRIPTION:" + textgen.paragraph(r, r.randint(1, 4)),
              "CATEGORIES:" + r.choice(["Meeting", "Personal", "Travel", "Review"])]
    if r.random() < 0.3:
        lines += ["ATTENDEE;CN=%s:mailto:%s@example.test" % (" ".join(textgen.person(r)), textgen.word(r))]
    if not all_day and r.random() < 0.25:
        lines += ["BEGIN:VALARM", "ACTION:DISPLAY", "DESCRIPTION:Reminder", "TRIGGER:-PT15M", "END:VALARM"]
    head = ["BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//Shale//memory seeding//EN", "BEGIN:VEVENT", "UID:mem-%d@example.test" % i, "DTSTAMP:" + fmt(now)]
    return i % CALENDARS, "\r\n".join(head + lines + ["END:VEVENT", "END:VCALENDAR"]) + "\r\n"


def occurrence_in_window(text, now):
    """Whether the event of this file has an occurrence inside Shale's window (read back from the file, as the server judges it)."""
    day = now.replace(hour=0, minute=0, second=0, microsecond=0)
    lo, hi = day - datetime.timedelta(days=DAYS_BACK), day + datetime.timedelta(days=DAYS_AHEAD)
    start = parse_time(re.search(r"^DTSTART[^:]*:(\S+)", text, re.M).group(1))
    rule = re.search(r"^RRULE:(\S+)", text, re.M)
    if not rule:
        return lo <= start < hi
    parts = dict(p.split("=") for p in rule.group(1).split(";"))
    step = {"DAILY": datetime.timedelta(days=1), "WEEKLY": datetime.timedelta(days=7), "MONTHLY": datetime.timedelta(days=30)}[parts["FREQ"]]
    n = int(parts["COUNT"]) if "COUNT" in parts else None
    until = parse_time(parts["UNTIL"]) if "UNTIL" in parts else None
    t, k = start, 0
    while (n is None or k < n) and (until is None or t <= until) and t < hi:
        if t >= lo:
            return True
        t, k = t + step, k + 1
    return False


def parse_time(text):
    text = text.rstrip("Z")
    fmt_ = "%Y%m%dT%H%M%S" if "T" in text else "%Y%m%d"
    return datetime.datetime.strptime(text, fmt_).replace(tzinfo=datetime.timezone.utc)


def tree(folder):
    return Path(folder) / "collections" / "collection-root" / "shale"


def cal_name(c):
    return "cal-%02d" % (c + 1)


def have(root):
    found = set()
    if root.exists():
        for dirpath, _, files in os.walk(root):
            for f in files:
                m = FILE.match(f)
                if m:
                    found.add(int(m.group(1)))
    return found


def write_one(ctx, root, i):
    c, text = make(ctx.seed, ctx.now, i)
    common.atomic_write(root / cal_name(c) / ("mem-%d.ics" % i), text.encode(), 0o666)


def run(ctx):
    root = tree(ctx.folder)
    common.make_dirs(root)
    for c in range(CALENDARS):
        d = root / cal_name(c)
        common.make_dirs(d)
        common.atomic_write(d / ".Radicale.props", PROPS % ("Memory %d" % (c + 1), COLOURS[c]), 0o666)
    common.leftover_temp_files(ctx.folder)
    done = have(root)
    total = ctx.counts["events"]
    todo = [i for i in range(total) if i not in done]
    progress = common.Progress("calendar", total, total - len(todo))
    try:
        common.run_parallel(todo, lambda i: write_one(ctx, root, i), ctx.workers, ctx.budget, progress)
        partial = False
    except common.Partial:
        partial = True
    events, series, inside, per = 0, 0, 0, {}
    for dirpath, _, files in os.walk(root):
        for f in files:
            if FILE.match(f):
                text = Path(dirpath, f).read_text()
                events += 1
                series += "RRULE:" in text
                inside += occurrence_in_window(text, ctx.now)
                per[os.path.basename(dirpath)] = per.get(os.path.basename(dirpath), 0) + 1
    common.atomic_write(ctx.folder / "stack.env", "SHALE_CALDAV_ENV_PROJECT=%s\nSHALE_CALDAV_ENV_DATA=%s\nSHALE_CALDAV_ENV_PORT=%d\n" % (ctx.project, ctx.folder, ctx.port), 0o644)
    return {"events": events}, {"series": series, "in_window": inside, "calendars": per, "account": "shale"}, partial
