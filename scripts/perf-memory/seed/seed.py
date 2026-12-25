#!/usr/bin/env python3
"""The large seeding of the memory measurement (#1448, part C: the size of the accounts). One command for every kind of account:

    seed.py <kind> --size tiny|small|medium|large|very-large [--count N] --dir DIR [--project P --port N] [--now DATE] [--seed N] ...

Kinds: mail calendar matrix zammad forgejo dokuwiki xwiki mastodon. The sizes are in sizes.toml. The same seed (and --now) gives the same data;
an interrupted run is gone on by running the same command again; every wait has a limit; the last line of standard output is one JSON line with
what is there (counted from the server or on disk), the time and the bytes on disk. Exit status: 0 done, 1 failed (the reason is on
standard error), 2 refused or wrong command line, 3 stopped by --limit with data missing, 130 interrupted. README.md has the rest."""
import argparse
import sys
import time
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

import common  # noqa: E402
import k_calendar, k_dokuwiki, k_forgejo, k_mail, k_mastodon, k_matrix, k_xwiki, k_zammad  # noqa: E402

# module, makes its own folder, runs against a stack (needs --project and --port), dated (needs --now), the scheme of the address, workers
KINDS = {
    "mail": (k_mail, True, True, True, None, 4),
    "calendar": (k_calendar, True, True, True, None, 4),
    "dokuwiki": (k_dokuwiki, True, False, True, None, 4),
    "xwiki": (k_xwiki, True, False, False, None, 4),
    "matrix": (k_matrix, False, True, False, "https", 6),
    "zammad": (k_zammad, False, True, False, "http", 4),
    "forgejo": (k_forgejo, True, True, False, "http", 4),
    "mastodon": (k_mastodon, False, True, True, "https", 4),
}


class Context:
    """What a kind needs to know; plain fields."""

    def __init__(self, **kw):
        self.__dict__.update(kw)


def parser():
    p = argparse.ArgumentParser(description=__doc__.split("\n")[0], formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("kind", choices=sorted(KINDS))
    p.add_argument("--size", required=True, help="tiny, small, medium, large or very-large (the sizes of sizes.toml; a kind has some of them)")
    p.add_argument("--count", type=int, help="replace the main number of the size (messages, events, tickets, issues, pages, posts)")
    p.add_argument("--dir", required=True, help="the folder of the data (files kinds: made here, on disk, never /tmp or a dot folder of the home folder); for matrix, zammad and mastodon the data folder of the stack's copy")
    p.add_argument("--project", help="the compose project of the copy of the stack: shale-<stack>-mem-<name> (stack kinds)")
    p.add_argument("--port", type=int, help="the port of the copy of the stack on 127.0.0.1 (stack kinds); never the one of the normal stack")
    p.add_argument("--url", help="the address of the server when it is not https/http://127.0.0.1:<port> (tests; still this computer, still not the normal port)")
    p.add_argument("--now", help="the reference date the dates count back from, 2026-12-01 or 2026-12-01T08:30:00 (mail, calendar, dokuwiki, mastodon)")
    p.add_argument("--seed", type=int, default=1448)
    p.add_argument("--workers", type=int, help="how many requests or files at once (a bounded number, default by kind)")
    p.add_argument("--limit", type=int, help="make at most this many new items in this run (then exit 3); run again to go on")
    p.add_argument("--count-only", action="store_true", help="make nothing: count what is there (a kept copy, DEV-228)")
    p.add_argument("--days", type=int, default=300, help="mastodon: the posts are dated over this many days before --now (at most 360)")
    p.add_argument("--no-backdate", action="store_true", help="mastodon: do not date the posts in the past")
    p.add_argument("--tool-timeout", type=int, default=6 * 3600, help="matrix: seconds the encrypted half (matrix-seed) may take")
    p.add_argument("--media-wait", type=int, default=120, help="mastodon: seconds to wait for the server to process a picture")
    return p


def build(args, sizes):
    module, own, stack, dated, scheme, workers = KINDS[args.kind]
    counts = common.plan(args.kind, args.size, args.count, sizes)
    if stack:
        common.check_project(args.kind, args.project)
        if args.port is None and not args.url:
            raise common.UsageError("--port is needed: the port of the copy of the stack")
    elif args.project or args.port or args.url:
        raise common.UsageError("%s needs no stack: no --project, --port or --url" % args.kind)
    now = common.parse_now(args.now) if dated else None
    url = None
    if scheme:
        url = args.url or "%s://127.0.0.1:%d" % (scheme, args.port)
        url = common.check_address(url, args.kind)
    if args.port is not None and args.port in common.DEFAULT_PORTS.get(args.kind, ()):
        raise common.UsageError("port %d is the one of the normal %s stack: a seeded copy has a port of its own" % (args.port, args.kind))
    if args.kind == "mail" and args.port is not None and args.port < 10993:
        raise common.UsageError("--port of the mail copy must be above 10993 (the other ports of the stack are counted from it)")
    if args.limit is not None and args.limit < 1:
        raise common.UsageError("--limit must be at least 1")
    if args.days < 1 or args.days > 360:
        raise common.UsageError("--days must be 1 to 360 (Shale's post index keeps 365 days)")
    folder = common.check_dir(args.dir, args.kind, args.seed, now, counts, own)
    return module, counts, Context(kind=args.kind, size=args.size, counts=counts, seed=args.seed, now=now, folder=folder, project=args.project, port=args.port if args.port else 0, url=url,
                                   workers=args.workers or workers, budget=common.Budget(0 if args.count_only else args.limit), count_only=args.count_only, sleep=time.sleep, tool_timeout=args.tool_timeout, media_wait=args.media_wait,
                                   days=args.days, no_backdate=args.no_backdate)


def main(argv=None, sizes=None, sleep=None):
    args = parser().parse_args(argv)
    started = time.monotonic()
    try:
        module, expected, ctx = build(args, sizes or common.load_sizes())
        if sleep:
            ctx.sleep = sleep
        found, extra, partial = module.run(ctx)
    except common.UsageError as e:
        print("seed: refused: %s" % e, file=sys.stderr)
        return 2
    except common.SeedError as e:
        print("seed: failed: %s" % e, file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        print("seed: interrupted; what is there stays, run the same command again to go on", file=sys.stderr)
        return 130
    complete = (not partial) and all(found.get(k) == v for k, v in expected.items() if k in found)
    print(common.result_line(args.kind, args.size, args.seed, ctx.now, found, {k: v for k, v in expected.items() if k in found}, started, ctx.folder, complete, extra))
    if complete:
        return 0
    if partial:
        print("seed: stopped before the end (--limit, or the encrypted half); run the same command again to go on", file=sys.stderr)
        return 3
    print("seed: failed: counted %s, asked for %s" % (found, {k: v for k, v in expected.items() if k in found}), file=sys.stderr)
    return 1


if __name__ == "__main__":
    sys.exit(main())
