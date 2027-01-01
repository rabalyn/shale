#!/usr/bin/env python3
"""Tests of side_by_side.py without KitchenOwl and without Shale: `python3 side_by_side_test.py`.

A pretend server of a few lines takes the requests; what Shale should write is sent through the relay in its place.
"""

import copy
import http.client
import http.server
import json
import pathlib
import sys
import tempfile
import threading
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
sys.dont_write_bytecode = True
import side_by_side as sbs  # noqa: E402

HOUSE, OTHER = "7", "8"


class Pretend(http.server.BaseHTTPRequestHandler):
    """Lists and items of two households, with the writing requests the run uses."""

    lists = items = None

    def reply(self, value, status=200):
        data = json.dumps(value).encode()
        self.send_response(status)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        _, _, _, house, what = self.path.split("?")[0].split("/")
        there = {"shoppinglist": self.lists[house], "item": self.items[house]}
        self.reply(there.get(what, []))

    def write(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length") or 0)) or b"null")
        _, _, kind, number, *tail = self.path.split("/")
        items = self.items[HOUSE]
        if kind == "item":
            next(i for i in items if i["id"] == int(number)).update(body, default=False)
            return self.reply({})
        lists = self.lists[HOUSE]
        one = next(l for l in lists if l["id"] == int(number))
        if not tail:
            lists.remove(one)
        elif tail == ["add-item-by-name"]:
            item = next((i for i in items if i["name"].lower() == body["name"].lower()), None)
            if item is None:
                item = {"id": 900 + len(items), "name": body["name"], "icon": None, "default": False}
                items.append(item)
            self.put(one, item, body.get("description", ""), keep=True)
        elif self.command == "DELETE":
            row = next((r for r in one["items"] if r["id"] == body["item_id"]), None)
            if row:
                one["items"].remove(row)
                one["recentItems"].insert(0, row)
        else:
            self.put(one, next(i for i in items if i["id"] == int(tail[1])), body["description"], keep=False)
        self.reply({})

    do_POST = do_PUT = do_DELETE = write

    @staticmethod
    def put(one, item, amount, keep):
        there = next((r for r in one["items"] if r["id"] == item["id"]), None)
        if there and keep:
            return
        one["recentItems"] = [r for r in one["recentItems"] if r["id"] != item["id"]]
        one["items"] = [r for r in one["items"] if r["id"] != item["id"]] + [{**item, "description": amount, "created_by": 1}]

    def log_message(self, *_):
        pass


def seeded():
    """The entries the steps name, as the seed makes them."""
    items = [{"id": n, "name": name, "icon": icon, "default": True} for n, (name, icon) in enumerate([("Milk", "milk"), ("Eggs", None), ("Flour", None), ("Salad", None), ("Butter", None), ("Käsebrötchen", None), ("Moon dust", "zz_unknown"), ("Coffee", None), ("Carrots", "carrot"), ("Sandpaper", None)], 1)]
    amounts = {"Milk": "2 l", "Eggs": "6", "Flour": "500 g", "Salad": "a handful", "Butter": "", "Käsebrötchen": "4", "Moon dust": "a pinch", "Coffee": "1 pack"}
    groceries = [{**i, "description": amounts[i["name"]]} for i in items if i["name"] in amounts]
    hardware = [{**i, "description": "grit 120"} for i in items if i["name"] == "Sandpaper"]
    lists = [{"id": 1, "name": sbs.G, "items": groceries, "recentItems": []}, {"id": 2, "name": sbs.H, "items": hardware, "recentItems": []}]
    return {HOUSE: lists, OTHER: []}, {HOUSE: items, OTHER: []}


def serve(handler):
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


class SideBySide(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.work = pathlib.Path(folder.name) / "side"
        tokens = pathlib.Path(folder.name) / "tokens.env"
        tokens.write_text(f"KITCHENOWL_ANNA=a\nKITCHENOWL_BEN=b\nID_HOME={HOUSE}\nID_ALLOTMENT={OTHER}\n")
        lists, items = seeded()
        self.pretend = type("P", (Pretend,), {"lists": lists, "items": items})
        self.server = serve(self.pretend)
        self.relay = serve(type("R", (sbs.Relay,), {"work": self.work, "upstream": self.server.server_port}))
        for one in (self.server, self.relay):
            self.addCleanup(one.server_close)
            self.addCleanup(one.shutdown)
        self.said = []
        self.run_ = sbs.Run(self.work, tokens, self.server.server_port, self.said.append)
        self.run_.start()
        self.assertIn("steps", self.said[0])
        self.shale = sbs.Api(self.relay.server_port, "a")

    def instead_of_shale(self, writes, expected):
        for write in writes:
            method, path, body = write(expected)
            if method == "DELETE":
                body = {**body, "removed_at": 1}
            try:
                self.shale.call(method, path.removeprefix("/api/"), body)
            except (http.client.HTTPException, ConnectionError):
                pass  # the relay lost the answer on purpose

    def go(self, writes=True, **how):
        """Runs all steps; before each check the requests Shale should make are sent for it."""
        while True:
            step, action, was, _ = self.run_.state()
            if step == len(sbs.STEPS):
                return self.run_.next()
            kind, *what = sbs.STEPS[step][1][action]
            if kind == "check" and writes:
                self.instead_of_shale(what[1], sbs.Expected(was, HOUSE))
            if not self.run_.next(play=True, patience=0, **how):
                return False

    def test_a_run_in_which_shale_does_what_it_should_is_ok_to_the_end(self):
        # one action at a time, so that the requests come right before their check
        self.go()
        report = (self.work / "report.txt").read_text(encoding="utf-8")
        self.assertEqual(report.count("ok  "), len(sbs.STEPS), report)
        self.assertNotIn("WRONG", report)

    def test_a_request_that_shale_does_not_make_stops_the_run(self):
        self.go(writes=False)
        report = (self.work / "report.txt").read_text(encoding="utf-8")
        self.assertIn("WRONG 2.", report)
        self.assertIn("Shale did not write", report)

    def test_everything_that_changes_beside_a_step_is_named(self):
        was = sbs.content(self.run_.look, [HOUSE, OTHER])
        expected = sbs.Expected(was, HOUSE)
        expected.open(sbs.G, "Milk", "3 l")
        now = copy.deepcopy(expected.all)
        self.assertEqual(sbs.differences(expected, now), [])
        now[HOUSE]["lists"]["1"]["open"]["1"]["icon"] = None
        now[HOUSE]["items"]["2"]["icon"] = "egg"
        now[HOUSE]["items"]["99"] = {"id": 99, "name": "milk"}
        del now[HOUSE]["lists"]["1"]["open"]["3"]
        now[HOUSE]["expense"] = [1]
        found = "\n".join(sbs.differences(expected, now))
        for part in ["'Milk', icon: wanted 'milk', is None", "'Eggs' should not have changed: icon None -> 'egg'", "item 99: is new: 'milk'", "open 3: is gone: 'Flour'", "expense of household 7 changed"]:
            self.assertIn(part, found)

    def test_a_new_item_is_there_once_and_bare(self):
        expected = sbs.Expected(sbs.content(self.run_.look, [HOUSE, OTHER]), HOUSE)
        expected.made(sbs.H, "zip ties", "10")
        now = copy.deepcopy(expected.all)
        self.assertEqual(sbs.differences(expected, now), ["0 new items 'zip ties', wanted 1"])
        for one in ("50", "51"):
            now[HOUSE]["items"][one] = {"id": int(one), "name": "zip ties", "icon": None}
        self.assertIn("2 new items", sbs.differences(expected, now)[0])

    def test_one_request_too_many_and_a_field_too_many_are_wrong(self):
        put = ["PUT", "/api/shoppinglist/1/item/1", {"description": "3 l"}]
        self.assertEqual(sbs.requests_differ([put], [put]), [])
        self.assertEqual(len(sbs.requests_differ([put], [put, put])), 1)
        self.assertEqual(len(sbs.requests_differ([put], [[*put[:2], {"description": "3 l", "icon": "milk"}]])), 1)
        self.assertEqual(len(sbs.requests_differ([], [put])), 1)

    def test_a_server_without_the_things_of_the_steps_starts_no_run(self):
        self.pretend.items[HOUSE] = [i for i in self.pretend.items[HOUSE] if i["name"] != "Carrots"]
        with self.assertRaisesRegex(SystemExit, "Carrots"):
            self.run_.start()

    def test_the_relay_cuts_and_loses(self):
        body = {"name": "Milk"}
        (self.work / "mode").write_text("cut")
        with self.assertRaises((http.client.HTTPException, ConnectionError)):
            self.shale.call("POST", "shoppinglist/2/add-item-by-name", body)
        self.assertEqual((self.run_.sent(), len(self.pretend.lists[HOUSE][1]["items"])), ([], 1), "nothing came through")
        (self.work / "mode").write_text("lose")
        self.shale.call("GET", f"household/{HOUSE}/item")
        with self.assertRaises((http.client.HTTPException, ConnectionError)):
            self.shale.call("POST", "shoppinglist/2/add-item-by-name", body)
        self.assertEqual((len(self.run_.sent()), len(self.pretend.lists[HOUSE][1]["items"])), (1, 2), "the server has worked")
        self.shale.call("POST", "shoppinglist/2/add-item-by-name", body)


if __name__ == "__main__":
    unittest.main()
