"""Tests of the seeding (spec DEV-190 to DEV-200), in TAP: `python3 selftest.py` (run by scripts/test-perf-memory-seed.sh). Invented small data, local stand-in
servers on 127.0.0.1, folders below /var/tmp. No test asserts how long anything took (DEV-130): they count work."""
import contextlib
import datetime
import email
import http.server
import io
import json
import os
import re
import shutil
import socket
import ssl
import stat
import subprocess
import sys
import tempfile
import threading
import time
import unittest
import zlib
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

import common  # noqa: E402
import k_calendar, k_mail, k_mastodon, k_matrix, textgen, standins  # noqa: E402
import seed  # noqa: E402

NOW = "2026-12-01"
NOW_DT = datetime.datetime(2026, 12, 1, tzinfo=datetime.timezone.utc)


def run(*argv, env=None):
    """seed.main in this process: (exit status, JSON line or None, standard error)."""
    out, err = io.StringIO(), io.StringIO()
    old = dict(os.environ)
    os.environ.update(env or {})
    try:
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = seed.main([str(a) for a in argv], sleep=lambda s: None)
    finally:
        os.environ.clear()
        os.environ.update(old)
    lines = out.getvalue().strip().splitlines()
    return code, json.loads(lines[-1]) if lines else None, err.getvalue()


def tree_hash(folder, times=False):
    """What is in a folder: names and bytes of every file; the modification times (`times`) only where they are data: the received date of a message in `cur` or `new`."""
    out = {}
    for root, _, files in os.walk(folder):
        for f in sorted(files):
            p = Path(root, f)
            out[str(p.relative_to(folder))] = (p.read_bytes(), int(p.stat().st_mtime) if times and p.parent.name in ("cur", "new") else 0)
    return out


class Base(unittest.TestCase):
    def setUp(self):
        if not os.path.isdir("/var/tmp"):
            self.skipTest("no /var/tmp")
        self.tmp = Path(tempfile.mkdtemp(dir="/var/tmp", prefix="shale-seedtest-"))
        self.addCleanup(shutil.rmtree, self.tmp, True)

    def path(self, name):
        return str(self.tmp / name)


class Sizes(Base):
    def test_dev_190_the_sizes_are_those_of_the_plan_and_every_kind_has_a_tiny_one(self):
        s = common.load_sizes()
        want = {"mail": [1000, 10000, 50000, 200000], "calendar": [100, 1000, 5000, 20000], "zammad": [23, 500, 2000, 5000], "mastodon": [100, 1000, 5000, 10000]}
        for kind, numbers in want.items():
            self.assertEqual([common.plan(kind, z, None, s)[s[kind]["primary"]] for z in ("small", "medium", "large", "very-large")], numbers, kind)
        self.assertEqual([(common.plan("matrix", z, None, s)["rooms"], common.plan("matrix", z, None, s)["messages"]) for z in ("small", "medium", "large", "very-large")],
                         [(10, 1000), (100, 10000), (500, 50000), (2000, 100000)])
        self.assertEqual((common.plan("forgejo", "small", None, s), common.plan("forgejo", "large", None, s)), ({"issues": 50, "repos": 1}, {"issues": 2000, "repos": 20}))
        self.assertEqual([common.plan("dokuwiki", z, None, s)["pages"] for z in ("small", "medium", "large")], [100, 1000, 10000])
        self.assertEqual([common.plan("xwiki", z, None, s)["pages"] for z in ("small", "medium", "large")], [50, 500, 2000])
        for kind in s:
            self.assertIn("tiny", s[kind], kind)
        # D14 of the memory harness: one plain room (room 0 is plain, only odd numbers are encrypted) of 10,000 messages
        self.assertEqual(common.plan("matrix", "archive", None, s), {"rooms": 1, "messages": 10000})

    def test_dev_190_a_size_a_kind_does_not_have_is_refused_with_the_ones_it_has_and_count_replaces_the_main_number(self):
        s = common.load_sizes()
        with self.assertRaises(common.UsageError) as e:
            common.plan("forgejo", "very-large", None, s)
        self.assertIn("tiny, small, medium, large", str(e.exception))
        self.assertEqual(common.plan("mail", "small", 7, s), {"messages": 7})
        with self.assertRaises(common.UsageError):
            common.plan("matrix", "tiny", 1, s)  # fewer messages than rooms


class Files(Base):
    def mail(self, name, *more):
        return run("mail", "--size", "tiny", "--dir", self.path(name), "--project", "shale-mail-mem-t", "--port", 11100, "--now", NOW, *more)

    def test_dev_191_the_same_seed_gives_the_same_files_and_another_seed_other_ones(self):
        for kind, extra in (("mail", ["--project", "shale-mail-mem-t", "--port", "11100"]), ("calendar", ["--project", "shale-caldav-mem-t", "--port", "15300"]), ("dokuwiki", []), ("xwiki", [])):
            a, b, c = (self.path("%s-%s" % (kind, n)) for n in "abc")
            for d, seed_ in ((a, 1), (b, 1), (c, 2)):
                code, line, err = run(kind, "--size", "tiny", "--dir", d, "--now", NOW, "--seed", seed_, *extra)
                self.assertEqual(code, 0, err)
            ta, tb, tc = (tree_hash(d, kind == "mail") for d in (a, b, c))
            for t in (ta, tb, tc):
                t.pop(common.MARKER)
            self.assertEqual(ta.keys() | {"x"}, tb.keys() | {"x"}, kind)
            self.assertEqual({k: v for k, v in ta.items() if k != "stack.env"}, {k: v for k, v in tb.items() if k != "stack.env"}, kind)
            self.assertNotEqual({k: v[0] for k, v in ta.items() if k != "stack.env"}, {k: v[0] for k, v in tc.items() if k != "stack.env"}, kind)

    def test_dev_191_the_reference_date_is_needed_and_moves_the_dates(self):
        code, _, err = run("mail", "--size", "tiny", "--dir", self.path("m"), "--project", "shale-mail-mem-t", "--port", 11100)
        self.assertEqual(code, 2)
        self.assertIn("--now is needed", err)
        a = k_mail.make(1, NOW_DT, 3)[2]
        b = k_mail.make(1, NOW_DT + datetime.timedelta(days=10), 3)[2]
        self.assertEqual(b - a, 10 * 86400)

    def test_dev_193_an_interrupted_run_goes_on_and_ends_as_a_run_that_was_not_interrupted(self):
        for kind, extra in (("mail", ["--project", "shale-mail-mem-t", "--port", "11100"]), ("calendar", ["--project", "shale-caldav-mem-t", "--port", "15300"]), ("dokuwiki", []), ("xwiki", [])):
            whole, parts = self.path(kind + "-whole"), self.path(kind + "-parts")
            self.assertEqual(run(kind, "--size", "small", "--count", 40, "--dir", whole, "--now", NOW, *extra)[0], 0)
            code, line, err = run(kind, "--size", "small", "--count", 40, "--dir", parts, "--now", NOW, "--limit", 15, *extra)
            self.assertEqual(code, 3, err)
            self.assertFalse(line["complete"])
            self.assertLess(list(line["counts"].values())[0], 40)
            # a half written file of a killed run is not a message, and goes
            junk = Path(parts) / ".tmp-1-leftover"
            junk.write_text("half")
            code, line, err = run(kind, "--size", "small", "--count", 40, "--dir", parts, "--now", NOW, *extra)
            self.assertEqual(code, 0, err)
            self.assertTrue(line["complete"])
            self.assertFalse(junk.exists())
            a, b = tree_hash(whole, kind == "mail"), tree_hash(parts, kind == "mail")
            for t in (a, b):
                t.pop(common.MARKER, None)
            self.assertEqual({k: v for k, v in a.items() if k != "stack.env"}, {k: v for k, v in b.items() if k != "stack.env"}, kind)

    def test_dev_197_the_mail_is_dated_in_the_three_years_before_now_in_several_folders_with_threads_and_flags(self):
        code, line, err = run("mail", "--size", "small", "--count", 400, "--dir", self.path("m"), "--project", "shale-mail-mem-t", "--port", 11100, "--now", NOW)
        self.assertEqual(code, 0, err)
        self.assertEqual(line["counts"], {"messages": 400})
        self.assertEqual(line["in_window"], 400)
        self.assertGreaterEqual(len(line["folders"]), 6)
        self.assertIn("Work/Projects", line["folders"])
        root = k_mail.root_of(self.path("m"))
        start = (NOW_DT.replace(year=2023)).timestamp()
        threads = unseen = flagged = 0
        for d in ("cur", "new"):
            for p in root.rglob(d + "/*"):
                if p.parent.name != d or p.name.startswith("."):
                    continue
                msg = email.message_from_bytes(p.read_bytes())
                self.assertGreaterEqual(p.stat().st_mtime, start)
                self.assertLessEqual(p.stat().st_mtime, NOW_DT.timestamp())
                self.assertEqual(int(email.utils.parsedate_to_datetime(msg["Date"]).timestamp()), int(p.stat().st_mtime))
                self.assertEqual(stat.S_IMODE(p.stat().st_mode), 0o666, "open for the user of the container")
                threads += msg["In-Reply-To"] is not None
                unseen += d == "new"
                flagged += ":2," in p.name and "F" in p.name.split(":2,")[1]
                if ":2," in p.name:
                    flags = p.name.split(":2,")[1]
                    self.assertEqual(flags, "".join(sorted(flags)), "maildir flags are in ASCII order")
        self.assertGreater(threads, 100)
        self.assertGreater(flagged, 0)
        self.assertTrue((Path(self.path("m")) / "vmail" / ".seeded").exists(), "the stack's own seed leaves the folder alone")
        env = (Path(self.path("m")) / "stack.env").read_text()
        self.assertIn("SHALE_MAIL_ENV_PROJECT=shale-mail-mem-t", env)
        self.assertIn("SHALE_MAIL_ENV_PORT_OFFSET=107", env)

    def test_dev_197_the_mean_message_is_about_fifteen_kilobytes_and_most_are_short(self):
        sizes = [len(k_mail.make(1448, NOW_DT, i)[1]) for i in range(3000)]
        self.assertTrue(11_000 < sum(sizes) / len(sizes) < 20_000, sum(sizes) / len(sizes))
        self.assertLess(sorted(sizes)[len(sizes) // 2], 6000)
        self.assertGreater(max(sizes), 100_000, "a few have an attachment")

    def test_dev_198_every_event_has_an_occurrence_in_shales_window_and_a_series_is_one_event(self):
        code, line, err = run("calendar", "--size", "small", "--count", 300, "--dir", self.path("c"), "--project", "shale-caldav-mem-t", "--port", 15300, "--now", NOW)
        self.assertEqual(code, 0, err)
        self.assertEqual((line["counts"], line["in_window"]), ({"events": 300}, 300))
        self.assertGreater(line["series"], 10)
        self.assertEqual(sum(line["calendars"].values()), 300, "files, not occurrences")
        texts = [k_calendar.make(1448, NOW_DT, i)[1] for i in range(1500)]
        self.assertTrue(all(k_calendar.occurrence_in_window(t, NOW_DT) for t in texts))
        self.assertTrue(any("UNTIL" in t and "FREQ=WEEKLY" in t for t in texts), "a series that began before the window")
        # an event outside the window is recognised as outside
        outside = "BEGIN:VEVENT\r\nDTSTART:20240101T100000Z\r\nEND:VEVENT"
        self.assertFalse(k_calendar.occurrence_in_window(outside, NOW_DT))
        self.assertTrue(k_calendar.occurrence_in_window(outside.replace("\r\nEND", "\r\nRRULE:FREQ=WEEKLY;UNTIL=20270101T000000Z\r\nEND"), NOW_DT))
        root = k_calendar.tree(self.path("c"))
        self.assertTrue(json.loads((root / "cal-01" / ".Radicale.props").read_text())["tag"] == "VCALENDAR")

    def test_dev_198_the_dokuwiki_folder_is_in_the_shape_the_importer_reads(self):
        code, line, err = run("dokuwiki", "--size", "small", "--count", 120, "--dir", self.path("d"), "--now", NOW)
        self.assertEqual(code, 0, err)
        root = Path(self.path("d"))
        pages = {p.relative_to(root / "data" / "pages").with_suffix("").as_posix().replace("/", ":"): p.read_text() for p in (root / "data" / "pages").rglob("*.txt")}
        self.assertEqual(len(pages), 120)
        self.assertTrue(all(re.fullmatch(r"[a-z0-9_:]+", i) for i in pages))
        links = {m for t in pages.values() for m in re.findall(r"\[\[([a-z0-9_:]+)\|", t)}
        self.assertTrue(links and links <= set(pages), "every link goes to a page that exists")
        self.assertTrue(all(t.startswith("====== ") for t in pages.values()))
        media = {p.relative_to(root / "data" / "media").as_posix().replace("/", ":") for p in (root / "data" / "media").rglob("*.png")}
        self.assertEqual(len(media), line["media_expected"])
        used = {m for t in pages.values() for m in re.findall(r"\{\{([a-z0-9_:.]+)\?", t)}
        self.assertTrue(used <= media)
        for p in (root / "data" / "meta").rglob("*.changes"):
            first = p.read_text().splitlines()[0].split("\t")
            self.assertTrue(first[0].isdigit() and first[2] == "C" and first[3].count(":") == 2, first)
        self.assertIn("$conf['start']", (root / "conf" / "local.php").read_text())
        self.assertEqual(line["counts"], {"pages": 120})

    def test_dev_198_the_xwiki_vault_has_the_settings_of_the_sink_no_password_and_notes_that_link_to_notes(self):
        code, line, err = run("xwiki", "--size", "small", "--count", 60, "--dir", self.path("x"))
        self.assertEqual(code, 0, err)
        vault = Path(self.path("x")) / "vault"
        settings = json.loads((vault / ".shale" / "settings.json").read_text())
        sink = settings["sinks"]["xwiki"]["push"]
        self.assertTrue(sink["enabled"] and sink["rules"] == {"all_notes": True} and sink["login"] == "basic")
        self.assertNotIn("password", json.dumps(settings).lower())
        notes = {p.stem: p.read_text() for p in vault.rglob("*.md")}
        self.assertEqual(len(notes), 60)
        targets = {m for t in notes.values() for m in re.findall(r"\[\[([^\]]+)\]\]", t) if not m.endswith(".png")}
        self.assertTrue(targets and targets <= set(notes), "every wikilink goes to a note")
        self.assertEqual(line["counts"], {"pages": 60})
        self.assertEqual(sum(1 for _ in (vault / "Media").glob("*.png")), line["pictures_expected"])

    def test_dev_198_a_generated_picture_is_a_valid_png_and_noise_makes_two_of_a_base_differ(self):
        rows = textgen.base_rows(40, 30, 7)
        a, b = textgen.png(40, 30, rows, b"\x01" * 600), textgen.png(40, 30, rows, b"\x02" * 600)
        self.assertNotEqual(a, b)
        for blob in (a, b):
            self.assertEqual(blob[:8], b"\x89PNG\r\n\x1a\n")
            idat = blob[blob.index(b"IDAT") + 4:blob.index(b"IEND") - 8]
            raw = zlib.decompress(idat)
            self.assertEqual(len(raw), 30 * (1 + 40 * 3))
            self.assertTrue(all(raw[y * 121] == 0 for y in range(30)), "no filter byte was overwritten")


class Refusals(Base):
    def refuse(self, *argv, why):
        code, _, err = run(*argv)
        self.assertEqual(code, 2, err)
        self.assertIn(why, err)

    def test_dev_192_a_folder_in_memory_or_in_a_dot_folder_or_of_the_homelab_stack_is_refused(self):
        base = ["dokuwiki", "--size", "tiny", "--now", NOW, "--dir"]
        self.refuse(*base, "/tmp/shale-seed-x", why="tmpfs")
        self.refuse(*base, "/dev/shm/x", why="tmpfs")
        self.refuse(*base, "/run/user/1000/x", why="tmpfs")
        self.refuse(*base, "/run/media/u", why="tmpfs")
        self.assertIsNone(common.refused_folder("/run/media/u/drive/x"))
        self.refuse(*base, str(Path.home() / ".config" / "shale-test" / "x"), why="dot folder")
        self.refuse(*base, str(Path.home() / ".local" / "share" / "x"), why="dot folder")
        self.refuse(*base, "/var/tmp/shale-test/x", why="shale-test")
        self.refuse(*base, "relative/folder", why="absolute")
        self.refuse(*base, str(Path.home()), why="home folder")
        self.assertFalse((Path.home() / ".config" / "shale-test" / "x").exists())

    def test_dev_192_a_folder_that_is_not_ours_or_holds_another_seeding_is_not_touched(self):
        foreign = self.tmp / "foreign"
        foreign.mkdir()
        (foreign / "precious.txt").write_text("mine")
        self.refuse("xwiki", "--size", "tiny", "--dir", str(foreign), why="not empty")
        self.assertEqual(os.listdir(foreign), ["precious.txt"])
        self.assertEqual(run("xwiki", "--size", "tiny", "--dir", self.path("ok"))[0], 0)
        self.refuse("xwiki", "--size", "tiny", "--dir", self.path("ok"), "--seed", 5, why="other parameters")
        self.refuse("xwiki", "--size", "small", "--dir", self.path("ok"), why="other parameters")
        self.refuse("matrix", "--size", "tiny", "--dir", self.path("nope"), "--project", "shale-matrix-mem-t", "--port", 19000, why="does not exist")

    def test_dev_192_only_a_copy_of_its_own_project_and_port_is_taken_never_the_normal_stack(self):
        a = ["--size", "tiny", "--dir", self.path("p"), "--now", NOW]
        for project in ("shale-mail-env", "shale-matrix-env", "shale-mail-mem-", "shale-caldav-mem-x", "mail-mem-x", "shale-mail-mem-X"):
            self.refuse("mail", *a, "--project", project, "--port", 11100, why="--project must be")
        self.refuse("mail", *a, "--project", "shale-mail-mem-x", "--port", 10993, why="normal mail stack")
        self.refuse("mail", *a, "--project", "shale-mail-mem-x", why="--port is needed")
        self.refuse("matrix", *a, "--project", "shale-matrix-mem-x", "--port", 18448, why="normal matrix stack")
        self.refuse("zammad", *a, "--project", "shale-zammad-mem-x", "--port", 18095, why="normal zammad stack")
        self.refuse("mastodon", *a, "--project", "shale-feeds-mem-x", "--port", 19443, why="normal mastodon stack")
        self.refuse("xwiki", *a, "--project", "shale-xwiki-mem-x", why="needs no stack")
        self.assertFalse(os.path.exists(self.path("p")), "nothing was made before the refusal")

    def test_dev_192_an_address_that_is_not_this_computer_is_refused(self):
        for url in ("https://matrix-test.home.rabalyn.de:18000", "https://192.0.2.1:18000", "http://user:pw@127.0.0.1:18000", "ftp://127.0.0.1:18000", "http://127.0.0.1", "http://127.0.0.1:18000/path"):
            with self.assertRaises(common.UsageError, msg=url):
                common.check_address(url, "matrix")
        self.assertEqual(common.check_address("https://127.0.0.1:19000", "matrix"), "https://127.0.0.1:19000")
        self.assertEqual(common.check_address("http://localhost:19000", "zammad"), "http://localhost:19000")
        self.refuse("zammad", "--size", "tiny", "--dir", self.path("z"), "--project", "shale-zammad-mem-x", "--port", 19001, "--url", "http://192.0.2.7:19001", why="not this computer")


class Waiting(Base):
    def test_dev_195_a_failing_server_is_tried_a_limited_number_of_times_with_limited_pauses(self):
        server = standins.zammad().start()
        self.addCleanup(server.stop)
        server.fail_next = [503] * 10
        pauses = []
        http = common.Http(server.url, tries=3, max_pause=5, sleep=pauses.append)
        with self.assertRaises(common.SeedError) as e:
            http.request("GET", "/api/v1/users/me")
        self.assertIn("after 3 tries", str(e.exception))
        self.assertEqual(len(server.log), 3)
        self.assertEqual(len(pauses), 2)
        self.assertTrue(all(0 < p <= 5 for p in pauses))

    def test_dev_195_a_rate_limit_is_waited_out_and_a_request_that_makes_something_is_not_repeated_after_a_lost_answer(self):
        server = standins.zammad().start()
        self.addCleanup(server.stop)
        server.fail_next = [429, 429]
        pauses = []
        http = common.Http(server.url, tries=4, sleep=pauses.append)
        self.assertEqual(http.request("GET", "/api/v1/users/me")[0], 200)
        self.assertEqual(len(pauses), 2)
        # a 502 on a request that makes something may have been done: it is not repeated, the caller sees the status
        server.fail_next = [502]
        status, _ = common.Http(server.url, tries=4, sleep=pauses.append).request("POST", "/api/v1/users", {"email": "x"}, replay=False)
        self.assertEqual(status, 502)
        self.assertEqual(len(server.log), 4)

    def test_dev_195_a_server_that_never_answers_ends_with_a_reason_after_the_tries(self):
        silent = socket.socket()
        silent.bind(("127.0.0.1", 0))
        silent.listen(8)
        self.addCleanup(silent.close)
        http = common.Http("http://127.0.0.1:%d" % silent.getsockname()[1], timeout=0.2, tries=2, sleep=lambda s: None)
        with self.assertRaises(common.SeedError) as e:
            http.request("GET", "/x")
        self.assertIn("after 2 tries", str(e.exception))
        with self.assertRaises(common.SeedError) as e:
            http.request("POST", "/x", {}, replay=False)
        self.assertIn("not repeated", str(e.exception))

    def test_dev_195_wait_for_counts_its_pauses_and_gives_up(self):
        pauses = []
        with self.assertRaises(common.SeedError) as e:
            common.wait_for(lambda: False, "the picture", 6, pauses.append, every=2)
        self.assertIn("the picture did not happen within 6 seconds", str(e.exception))
        self.assertEqual(pauses, [2, 2, 2])
        state = iter([False, False, True])
        common.wait_for(lambda: next(state), "x", 10, lambda s: None)

    def test_dev_195_a_stack_that_is_not_there_is_a_failure_with_a_reason_and_status_1(self):
        z = self.tmp / "zdir" / ".work"
        z.mkdir(parents=True)
        (z / "tokens.env").write_text("ADMIN_TOKEN=tok-admin\n")
        closed = socket.socket()
        closed.bind(("127.0.0.1", 0))
        port = closed.getsockname()[1]
        closed.close()
        code, _, err = run("zammad", "--size", "tiny", "--dir", str(self.tmp / "zdir"), "--project", "shale-zammad-mem-x", "--port", port)
        self.assertEqual(code, 1)
        self.assertIn("failed:", err)
        self.assertIn("tries", err)
        self.assertNotIn("tok-admin", err)


class Servers(Base):
    def stub(self, matrix_bulk=None):
        """A matrix-env.sh and a feeds-env.sh of the stand-in kind: `token <user>` prints tok-<user>; `bulk <binary> ...` runs the binary."""
        script = self.tmp / "env.sh"
        script.write_text('case $1 in token) echo "tok-$2" ;; bulk) shift; bin=$1; shift; "$bin" "$@" ;; esac\n')
        return {"SHALE_SEED_MATRIX_ENV_SH": str(script), "SHALE_SEED_FEEDS_ENV_SH": str(script)}

    def test_dev_199_zammad_tickets_are_made_up_to_the_total_counted_from_the_server_and_a_second_run_makes_none(self):
        server = standins.zammad().start()
        self.addCleanup(server.stop)
        d = self.tmp / "z"
        (d / ".work").mkdir(parents=True)
        (d / ".work" / "tokens.env").write_text("ADMIN_TOKEN=tok-admin\nAGENT_TOKEN=tok-agent\n")
        args = ["zammad", "--size", "small", "--count", 30, "--dir", str(d), "--project", "shale-zammad-mem-t", "--port", server.server_address[1]]
        code, line, err = run(*args)
        self.assertEqual(code, 0, err)
        self.assertEqual(line["counts"], {"tickets": 30})
        self.assertEqual((line["tickets_of_the_stack"], line["tickets_made_here"]), (22, 8))
        self.assertGreaterEqual(line["articles_of_ours"], 8)
        posts = sum(1 for m, p in server.log if m == "POST" and p == "/api/v1/tickets")
        self.assertEqual(posts, 8)
        self.assertEqual(run(*args)[1]["counts"], {"tickets": 30})
        self.assertEqual(sum(1 for m, p in server.log if m == "POST" and p == "/api/v1/tickets"), 8, "nothing was made twice")
        self.assertNotIn("tok-admin", json.dumps(line))

    def test_dev_199_zammad_goes_on_after_a_stop_with_the_missing_numbers_only(self):
        server = standins.zammad().start()
        self.addCleanup(server.stop)
        d = self.tmp / "z"
        (d / ".work").mkdir(parents=True)
        (d / ".work" / "tokens.env").write_text("ADMIN_TOKEN=tok-admin\n")
        args = ["zammad", "--size", "small", "--count", 40, "--dir", str(d), "--project", "shale-zammad-mem-t", "--port", server.server_address[1]]
        code, line, _ = run(*args, "--limit", 5)
        self.assertEqual((code, line["counts"]), (3, {"tickets": 27}))
        code, line, err = run(*args)
        self.assertEqual((code, line["counts"]), (0, {"tickets": 40}))
        titles = [t["title"] for t in server.state["tickets"] if t["title"].startswith("Mem ")]
        self.assertEqual(sorted(titles), sorted(set(titles)))
        self.assertEqual(len(titles), 18)

    def test_dev_199_forgejo_issues_are_spread_over_the_repositories_counted_and_not_made_twice(self):
        server = standins.forgejo().start()
        self.addCleanup(server.stop)
        args = ["forgejo", "--size", "tiny", "--dir", self.path("f"), "--project", "shale-forgejo-mem-t", "--port", server.server_address[1]]
        code, line, err = run(*args, "--limit", 4)
        self.assertEqual(code, 3, err)
        code, line, err = run(*args)
        self.assertEqual(code, 0, err)
        self.assertEqual(line["counts"], {"issues": 6, "repos": 2})
        self.assertEqual(line["issues_per_repo"], {"mem-repo-00": 3, "mem-repo-01": 3})
        before = len(server.log)
        self.assertEqual(run(*args)[1]["counts"], {"issues": 6, "repos": 2})
        self.assertFalse([1 for m, p in server.log[before:] if m == "POST"])

    def matrix_dir(self):
        d = self.tmp / "mx"
        (d / "certs").mkdir(parents=True)
        (d / "certs" / "ca.crt").write_text("not used by the plain stand-in")
        (d / ".work" / "seed-state" / "alice").mkdir(parents=True)
        (d / ".work" / "seed-state" / "alice" / "session.json").write_text("{}")
        return d

    def test_dev_199_matrix_makes_half_the_rooms_by_the_api_and_half_by_the_tool_and_counts_both_from_the_server(self):
        server = standins.matrix().start()
        self.addCleanup(server.stop)
        tool = self.tmp / "tool"
        tool.write_text("#!%s\nimport json, sys, urllib.request\nplan = json.load(open(sys.argv[sys.argv.index('--plan') + 1]))\n"
                        "urllib.request.urlopen(urllib.request.Request('%s/__bulk', json.dumps(plan).encode(), {'Content-Type': 'application/json'})).read()\n" % (sys.executable, server.url))
        tool.chmod(0o755)
        d = self.matrix_dir()
        args = ["matrix", "--size", "small", "--count", 40, "--dir", str(d), "--project", "shale-matrix-mem-t", "--port", server.server_address[1], "--url", server.url]
        # small is 10 rooms; 40 messages: 4 per room
        env = {**self.stub(), "SHALE_MATRIX_SEED_BIN": str(tool)}
        code, line, err = run(*args, env=env)
        self.assertEqual(code, 0, err)
        self.assertEqual(line["counts"], {"rooms": 10, "messages": 40})
        self.assertEqual((line["encrypted_rooms"], line["messages_unencrypted"], line["messages_encrypted"]), (5, 20, 20))
        plain = [r for r in server.state["rooms"].values() if not r["encrypted"]]
        for r in plain:
            self.assertEqual([c["memseed"] for _, c in r["events"]], [0, 1, 2, 3], "in order, none twice")
            self.assertEqual(r["members"], {"anna", "tom", "grace"})
        sends = sum(1 for m, p in server.log if m == "PUT")
        code, line, err = run(*args, env=env)
        self.assertEqual((code, line["counts"]), (0, {"rooms": 10, "messages": 40}))
        self.assertEqual(sum(1 for m, p in server.log if m == "PUT"), sends, "a second run sends nothing")
        self.assertNotIn("tok-", err + json.dumps(line))

    def test_dev_199_matrix_goes_on_where_it_stopped_and_says_what_the_encrypted_half_needs(self):
        server = standins.matrix().start()
        self.addCleanup(server.stop)
        d = self.matrix_dir()
        args = ["matrix", "--size", "tiny", "--dir", str(d), "--project", "shale-matrix-mem-t", "--port", server.server_address[1], "--url", server.url]
        env = self.stub()
        code, line, err = run(*args, "--limit", 3, env=env)
        self.assertEqual((code, line["counts"]["messages"]), (3, 3))
        code, line, err = run(*args, env=env)
        self.assertEqual(code, 1)
        self.assertIn("matrix-seed", err)
        self.assertIn("SHALE_MATRIX_SEED_BIN", err)
        events = [c["memseed"] for r in server.state["rooms"].values() if not r["encrypted"] for _, c in r["events"]]
        self.assertEqual(events, list(range(10)), "the plain room is complete and in order after the stop and the failure")

    def test_dev_199_mastodon_posts_are_dated_in_the_past_every_third_has_a_picture_and_the_count_is_the_servers(self):
        k_mastodon.WIDTH, k_mastodon.HEIGHT = 96, 60
        server = standins.mastodon().start()
        self.addCleanup(server.stop)
        d = self.tmp / "ms"
        (d / "certs").mkdir(parents=True)
        (d / "certs" / "ca.crt").write_text("x")
        now = (datetime.datetime.now(datetime.timezone.utc) - datetime.timedelta(days=3)).strftime("%Y-%m-%dT%H:%M:%S")
        args = ["mastodon", "--size", "small", "--count", 12, "--dir", str(d), "--project", "shale-feeds-mem-t", "--port", server.server_address[1], "--url", server.url, "--now", now]
        code, line, err = run(*args, "--limit", 5, env=self.stub())
        self.assertEqual(code, 3, err)
        code, line, err = run(*args, env=self.stub())
        self.assertEqual(code, 0, err)
        self.assertEqual(line["counts"], {"posts": 12})
        self.assertEqual(line["with_picture"], 4)
        self.assertEqual(sum(line["posts_per_author"].values()), 12)
        self.assertEqual(line["home_timeline_seen"], 12)
        dates = [p["created_at"] for p in server.state["posts"]]
        asked = datetime.datetime.fromisoformat(now).replace(tzinfo=datetime.timezone.utc)
        self.assertTrue(all(datetime.datetime.fromisoformat(t.replace("Z", "+00:00")) < asked for t in dates), "every post is older than --now")
        self.assertTrue(all(asked - datetime.datetime.fromisoformat(t.replace("Z", "+00:00")) <= datetime.timedelta(days=300, seconds=1) for t in dates), "inside KEEP_DAYS")
        self.assertEqual(len(set(dates)), len(dates))
        self.assertEqual(len(server.state["posts"]), 12, "none twice")

    def test_dev_199_a_server_that_does_not_backdate_stops_the_seeding_with_the_reason_and_no_backdate_goes_on(self):
        k_mastodon.WIDTH, k_mastodon.HEIGHT = 96, 60
        server = standins.mastodon(backdates=False).start()
        self.addCleanup(server.stop)
        d = self.tmp / "ms"
        (d / "certs").mkdir(parents=True)
        (d / "certs" / "ca.crt").write_text("x")
        now = (datetime.datetime.now(datetime.timezone.utc) - datetime.timedelta(days=3)).strftime("%Y-%m-%dT%H:%M:%S")
        args = ["mastodon", "--size", "small", "--count", 4, "--dir", str(d), "--project", "shale-feeds-mem-t", "--port", server.server_address[1], "--url", server.url, "--now", now]
        code, _, err = run(*args, "--workers", 1, env=self.stub())
        self.assertEqual(code, 1)
        self.assertIn("did not backdate", err)
        self.assertIn("--no-backdate", err)
        code, line, err = run(*args, "--no-backdate", env=self.stub())
        self.assertEqual((code, line["counts"], line["backdated"]), (0, {"posts": 4}, False))
        future = args[:-1] + ["2999-01-01"]
        self.assertEqual(run(*future, env=self.stub())[0], 2, "a date after the server's clock would make scheduled statuses")

    def test_dev_199_the_token_scripts_get_their_stack_in_the_environment_and_a_failing_one_is_a_failure(self):
        server = standins.zammad().start()
        self.addCleanup(server.stop)
        bad = self.tmp / "bad.sh"
        bad.write_text("echo 'no stack' >&2; exit 4\n")
        d = self.matrix_dir()
        code, _, err = run("matrix", "--size", "tiny", "--dir", str(d), "--project", "shale-matrix-mem-t", "--port", 19050, "--url", "http://127.0.0.1:19050", env={"SHALE_SEED_MATRIX_ENV_SH": str(bad)})
        self.assertEqual(code, 1)
        self.assertIn("no token for anna", err)
        self.assertIn("shale-matrix-mem-t", err)


class Certificates(unittest.TestCase):
    """The seeding speaks TLS to two stacks from the host, with the stack's own CA."""

    def test_dev_199_the_certificates_of_the_matrix_and_feeds_stacks_pass_the_check_of_this_python(self):
        for stack, variable in (("matrix-env", "SHALE_MATRIX_ENV_DIR"), ("feeds-env", "SHALE_FEEDS_ENV_DIR")):
            with self.subTest(stack=stack), tempfile.TemporaryDirectory(prefix="shale-seedtest-", dir="/var/tmp") as folder:
                script = common.HERE.parents[2] / "tests" / stack / "setup-certs.sh"
                subprocess.run(["sh", str(script)], env={**os.environ, variable: folder}, check=True, capture_output=True, timeout=120)
                certs = Path(folder) / "certs"
                server = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
                server.load_cert_chain(certs / "tls.crt", certs / "tls.key")
                web = http.server.HTTPServer(("127.0.0.1", 0), Hello)
                web.socket = server.wrap_socket(web.socket, server_side=True)
                threading.Thread(target=web.serve_forever, daemon=True).start()
                try:
                    client = common.Http("https://127.0.0.1:%d" % web.server_port, certs / "ca.crt", tries=1)
                    self.assertEqual(client.request("GET", "/"), (200, {"hello": True}))
                finally:
                    web.shutdown()
                    web.server_close()


class Hello(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'{"hello": true}')

    def log_message(self, *args):
        pass


class Tap(unittest.TextTestResult):
    pass


def main():
    suite = unittest.defaultTestLoader.loadTestsFromModule(sys.modules[__name__])
    failed, n = 0, 0

    def each(s):
        for t in s:
            if isinstance(t, unittest.TestSuite):
                yield from each(t)
            else:
                yield t

    for test in each(suite):
        n += 1
        result = unittest.TestResult()
        test.run(result)
        name = test.id().split(".")[-1]
        if result.wasSuccessful():
            print("ok %d - %s%s" % (n, name, " # SKIP" if result.skipped else ""))
        else:
            failed += 1
            print("not ok %d - %s" % (n, name))
            for _, trace in result.failures + result.errors:
                print("# " + trace.strip().replace("\n", "\n# "))
    print("1..%d" % n)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
