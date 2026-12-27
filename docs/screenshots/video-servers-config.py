#!/usr/bin/env python3
"""The settings and secrets files of videos-servers.conf (#1351), made for each take and never committed: video-settings.toml plus the
accounts of the test stacks. The passwords are those of the throw-away stacks (their README files); the Zammad token and the feeds
account are read from what the stacks' own `up` and `signin` wrote. Nothing is printed but the names of the files.

  video-servers-config.py [calendar mail zammad feeds]    (default: calendar mail; zammad and feeds need their stack up and signed in)
"""
import os
import re
import sys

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
    config = ('[[addons.zammad.accounts]]\nid = "desk"\nname = "Help desk"\nurl = "http://localhost:18095"\nfolder = "Zammad-Tickets"\nsync_on_start = true\nsync_hours = 1\n'
              'max_file_mb = 25\nask_above = 0\nmax_age_days = 0\nqueries = [{ name = "Room panels", text = "tags:panel", paused = false }]\n')
    return config, f"shale-addon/zammad|desk|token|{token}\n"


def feeds():
    text = open(os.path.join(ROOT, "tests", "feeds-env", "out", "accounts.toml"), encoding="utf-8").read()
    return text, ""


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
        config, secrets = {"calendar": calendar, "mail": mail, "zammad": zammad, "feeds": feeds}[kind]()
        top, mark, blocks = config.partition("[[")
        write(os.path.join(OUT, kind + ".toml"), head + "\n" + top + sep + tables + "\n" + mark + blocks)
        if secrets:
            write(os.path.join(OUT, kind + "-secrets"), secrets)


if __name__ == "__main__":
    main(sys.argv[1:])
