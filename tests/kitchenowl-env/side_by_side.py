#!/usr/bin/env python3
"""Shale and the official KitchenOwl app side by side on one household (KOW-011, #1794), step by step.

Usage: side_by_side.py relay | start | next [--play] [--accept] | where | list

Anna works in Shale, whose account points at the relay (http://localhost:18146). Ben works in the web version of the official app
(http://localhost:18145), or `--play` sends what that app was seen to send. After each step the whole content of the server is compared
with what it was, changed by exactly what the step says, and the writing requests of Shale with those the step allows.
Needs the stack of kitchenowl-env.sh, freshly seeded. README.md says how a run goes.
"""

import copy
import http.client
import http.server
import json
import pathlib
import re
import sys
import threading
import time

HERE = pathlib.Path(__file__).resolve().parent
WORK = HERE / ".work" / "side"
SERVER, RELAY = 18145, 18146
# noted by the server on its own, or worked out anew at each reading
TIMES = {"created_at", "updated_at", "created_by"}
WORKED_OUT = {"suggestion_score", "suggestion_rank"}
# how long a check waits for Shale: it asks every 30 seconds
PATIENCE = 90
G, H = "Groceries", "Hardware store"
# what the steps name and the server must have
KNOWN = ["Carrots", "Käsebrötchen", "Milk", "Eggs", "Flour", "Coffee", "Butter", "Salad", "Moon dust", "Sandpaper"]


# --- the relay between Shale and the server ---------------------------------------------------------------------------------------


class Relay(http.server.BaseHTTPRequestHandler):
    """Passes everything on and notes what could write. `cut`: no answer and nothing passed on. `lose`: the next writing request is
    passed on and its answer dropped; after that `pass` again. Tokens are not noted."""

    protocol_version = "HTTP/1.1"
    work, upstream, lock = WORK, SERVER, threading.Lock()

    def pass_on(self):
        size = int(self.headers.get("Content-Length") or 0)
        body = self.rfile.read(size) if size else None
        writing = self.command != "GET"
        with self.lock:
            mode = read(self.work / "mode", "pass")
            if mode == "lose" and writing:
                (self.work / "mode").write_text("pass")
            if mode != "cut" and writing:
                with open(self.work / "written.jsonl", "a", encoding="utf-8") as out:
                    out.write(json.dumps([self.command, self.path, json.loads(body or b"null")]) + "\n")
        self.close_connection = True
        if mode == "cut":
            return
        server = http.client.HTTPConnection("127.0.0.1", self.upstream, timeout=60)
        server.request(self.command, self.path, body, {k: v for k, v in self.headers.items() if k.lower() not in ("host", "connection")})
        answer = server.getresponse()
        data = answer.read()
        if mode == "lose" and writing:
            return
        self.send_response(answer.status)
        self.send_header("Content-Type", answer.getheader("Content-Type") or "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(data)

    do_GET = do_POST = do_PUT = do_DELETE = do_PATCH = pass_on

    def log_message(self, *_):
        pass


def read(path, otherwise):
    return path.read_text(encoding="utf-8").strip() if path.exists() else otherwise


# --- the content of the server ----------------------------------------------------------------------------------------------------


class Api:
    def __init__(self, port, token):
        self.port, self.token = port, token

    def call(self, method, path, body=None):
        server = http.client.HTTPConnection("127.0.0.1", self.port, timeout=60)
        head = {"Authorization": f"Bearer {self.token}", "Content-Type": "application/json"}
        server.request(method, f"/api/{path}", None if body is None else json.dumps(body), head)
        answer = server.getresponse()
        data = answer.read()
        if answer.status != 200:
            raise SystemExit(f"{method} {path}: {answer.status} {data[:200]!r}")
        return json.loads(data)


def by_id(rows):
    return {str(row["id"]): {k: v for k, v in row.items() if k not in WORKED_OUT} for row in rows}


def content(api, houses):
    """Everything of the households that Shale could have touched."""
    out = {}
    for house in houses:
        lists = api.call("GET", f"household/{house}/shoppinglist?recent_limit=120")
        rest = {what: api.call("GET", f"household/{house}/{what}") for what in ["category", "planner", "expense"]}
        out[str(house)] = {
            "lists": {str(l["id"]): {"name": l["name"], "open": by_id(l["items"]), "bought": by_id(l["recentItems"])} for l in lists},
            "items": by_id(api.call("GET", f"household/{house}/item")),
            "recipes": by_id(api.call("GET", f"household/{house}/recipe")),
            **rest,
        }
    return out


class Expected:
    """The content as it was, with the changes a step says."""

    def __init__(self, was, house):
        self.all = copy.deepcopy(was)
        self.home = self.all[str(house)]
        self.touched, self.new = set(), []

    def list_id(self, name):
        return next(i for i, l in self.home["lists"].items() if l["name"] == name)

    def item_id(self, name):
        return next(i for i, row in self.home["items"].items() if row["name"] == name)

    def take(self, where, name):
        found, one = self.home["lists"][self.list_id(where)], self.item_id(name)
        self.touched.add(one)
        return found, one, found["open"].pop(one, None) or found["bought"].pop(one, None) or dict(self.home["items"][one])

    def open(self, where, name, amount):
        """The item is on the list with this amount, wherever it was before."""
        found, one, row = self.take(where, name)
        found["open"][one] = {**row, "description": amount}

    def bought(self, where, name, amount):
        found, one, row = self.take(where, name)
        found["bought"][one] = {**row, "description": amount}

    def made(self, where, name, amount):
        """One new item, with its name and nothing else, on the list."""
        self.new.append((self.list_id(where), name, amount))

    def item(self, name, **fields):
        one = self.item_id(name)
        self.touched.add(one)
        for rows in [self.home["items"], *(l[part] for l in self.home["lists"].values() for part in ("open", "bought"))]:
            if one in rows:
                rows[one].update(fields)

    def list_gone(self, name):
        del self.home["lists"][self.list_id(name)]


def rows_differ(at, wanted, now, touched):
    for one in sorted(wanted.keys() | now.keys(), key=int):
        a, b = wanted.get(one), now.get(one)
        if a is None or b is None:
            yield f"{at} {one}: {'is new' if a is None else 'is gone'}: {(a or b).get('name')!r}"
        elif one in touched:
            # an entry that came onto the list or went from it has other fields than before: what both have must agree
            for key in sorted((a.keys() & b.keys()) - TIMES):
                if a[key] != b[key]:
                    yield f"{at} {one} {b.get('name')!r}, {key}: wanted {a[key]!r}, is {b[key]!r}"
        elif a != b:
            keys = [k for k in a.keys() | b.keys() if a.get(k) != b.get(k)]
            yield f"{at} {one} {b.get('name')!r} should not have changed: " + ", ".join(f"{k} {a.get(k)!r} -> {b.get(k)!r}" for k in sorted(keys))


def differences(expected, now):
    """What is not as expected, one line each."""
    out = []
    now = copy.deepcopy(now)
    home = next(house for house, there in expected.all.items() if there is expected.home)
    for where, name, amount in expected.new:
        there = now[home]
        made = [i for i, row in there["items"].items() if row["name"] == name and i not in expected.home["items"]]
        if len(made) != 1:
            out.append(f"{len(made)} new items {name!r}, wanted 1")
            continue
        item, entry = there["items"].pop(made[0]), there["lists"].get(where, {"open": {}})["open"].pop(made[0], None)
        if item.get("icon") or item.get("category"):
            out.append(f"the new item {name!r} has an icon or a category: {item}")
        if entry is None or entry["description"] != amount:
            out.append(f"the new item {name!r} should be on the list with {amount!r}, there is {entry}")
    for house, was in expected.all.items():
        there = now[house]
        for one in sorted(was["lists"].keys() | there["lists"].keys(), key=int):
            a, b = was["lists"].get(one), there["lists"].get(one)
            if a is None or b is None:
                out.append(f"list {one} {'is new' if a is None else 'is gone'}: {(a or b)['name']!r}")
                continue
            if a["name"] != b["name"]:
                out.append(f"list {one}: wanted {a['name']!r}, is {b['name']!r}")
            for part in ("open", "bought"):
                out += rows_differ(f"{a['name']}, {part}", a[part], b[part], expected.touched)
        out += rows_differ("item", was["items"], there["items"], expected.touched)
        out += rows_differ("recipe", was["recipes"], there["recipes"], set())
        out += [f"{part} of household {house} changed" for part in ("category", "planner", "expense") if was[part] != there[part]]
    return out


def requests_differ(wanted, sent):
    """Shale's writing requests: exactly the wanted ones, with exactly these bodies."""
    out = []
    for n in range(max(len(wanted), len(sent))):
        a, b = wanted[n] if n < len(wanted) else None, list(sent[n]) if n < len(sent) else None
        if a and b and a[0] == "DELETE" and isinstance(b[2], dict) and isinstance(b[2].get("removed_at"), int):
            b[2] = {k: v for k, v in b[2].items() if k != "removed_at"}
        if a is None:
            out.append(f"Shale wrote what it should not: {b}")
        elif b is None:
            out.append(f"Shale did not write: {list(a)}")
        elif list(a) != b:
            out.append(f"Shale wrote {b}, wanted {list(a)}")
    return out


# --- the steps --------------------------------------------------------------------------------------------------------------------


class Ben:
    """What the official app was seen to send (design notes of #1776, 2026-12-29)."""

    def __init__(self, api, house):
        self.api, self.house = api, house

    def list_id(self, name):
        return next(l["id"] for l in self.api.call("GET", f"household/{self.house}/shoppinglist") if l["name"] == name)

    def whole(self, name):
        return next(i for i in self.api.call("GET", f"household/{self.house}/item") if i["name"] == name)

    def tick(self, where, name):
        self.api.call("DELETE", f"shoppinglist/{self.list_id(where)}/item", {"item_id": self.whole(name)["id"], "removed_at": int(time.time() * 1000)})

    def amount(self, where, name, amount):
        """Also how the app puts a known item on a list."""
        self.api.call("PUT", f"shoppinglist/{self.list_id(where)}/item/{self.whole(name)['id']}", {"description": amount})

    def icon(self, name, icon):
        """The app sends the whole item when one field of it is changed."""
        item = self.whole(name)
        self.api.call("POST", f"item/{item['id']}", {"name": item["name"], "icon": icon, "category": item.get("category")})

    def delete_list(self, name):
        self.api.call("DELETE", f"shoppinglist/{self.list_id(name)}")


def add(where, name, amount=None):
    return lambda e: ["POST", f"/api/shoppinglist/{e.list_id(where)}/add-item-by-name", {"name": name, **({"description": amount} if amount else {})}]


def put(where, name, amount):
    return lambda e: ["PUT", f"/api/shoppinglist/{e.list_id(where)}/item/{e.item_id(name)}", {"description": amount}]


def off(where, name):
    return lambda e: ["DELETE", f"/api/shoppinglist/{e.list_id(where)}/item", {"item_id": int(e.item_id(name))}]


def nothing(_):
    pass


def anna(words):
    return ("anna", words)


def ben(words, play):
    return ("ben", words, play)


def see(words):
    return ("see", words)


def relay(mode):
    return ("relay", mode)


def check(change, *writes):
    return ("check", change, writes)


# (title, actions). Each step ends with a check; what it finds is the start of the next one.
STEPS = [
    ("Reading changes nothing", [
        anna(f"Open the lists and go through {G}, {H} and Seeds with the arrows. Fold and filter. Wait until the time of the last reading moved twice (about a minute)."),
        see(f"{G}: 12 entries, 4 bought. The names and amounts are the same in both; Moon dust has the sign for an unknown picture in Shale and none in the app."),
        check(nothing)]),
    ("Anna adds a known thing", [
        anna(f"{G}: A, type `carrots, 1 kg`, Enter."),
        see("Ben sees Carrots with 1 kg and the app's own picture and category."),
        check(lambda e: e.open(G, "Carrots", "1 kg"), add(G, "Carrots", "1 kg"))]),
    ("Ben ticks off, Anna puts back", [
        ben(f"{G}: tick off Carrots.", lambda b: b.tick(G, "Carrots")),
        anna("Wait until Carrots stands under bought, choose it there and press Space."),
        see("Ben sees Carrots on the list again, with 1 kg."),
        check(lambda e: e.open(G, "Carrots", "1 kg"), add(G, "Carrots", "1 kg"))]),
    ("No second one of what is there", [
        anna(f"{G}: A, type `kasebrotchen`, Enter. Then A, type `MILK`, Enter."),
        see("Shale shows Käsebrötchen with 4 and Milk with 2 l, once each, and nothing waits."),
        check(nothing)]),
    ("A bought thing, written without accents", [
        ben(f"{G}: tick off Käsebrötchen.", lambda b: b.tick(G, "Käsebrötchen")),
        anna("Wait until it stands under bought. A, type `kasebrotchen, 6`, Enter."),
        see("Ben sees Käsebrötchen with 6, once."),
        check(lambda e: e.open(G, "Käsebrötchen", "6"), add(G, "Käsebrötchen", "6"))]),
    ("Ben changes an amount, then Anna", [
        ben(f"{G}: type `milk, 3 l` and take the first find.", lambda b: b.amount(G, "Milk", "3 l")),
        anna("Wait until Milk shows 3 l. Choose it, E, `1.5 l`, Enter."),
        see("Ben sees Milk with 1.5 l."),
        check(lambda e: e.open(G, "Milk", "1.5 l"), put(G, "Milk", "1.5 l"))]),
    ("Both change the same amount, Anna without a connection", [
        relay("cut"),
        anna("Choose Eggs, E, `10`, Enter. The entry says `waiting`."),
        ben(f"{G}: change Eggs to 12.", lambda b: b.amount(G, "Eggs", "12")),
        relay("pass"),
        anna("F5. Do not answer the question yet."),
        see("Shale shows both: theirs 12, yours 10. Ben still sees 12."),
        check(lambda e: e.open(G, "Eggs", "12"))]),
    ("Anna takes her own, then takes it back", [
        anna("Answer with `take mine`. When nothing waits any more: Ctrl+Z."),
        see("Both show Eggs with 12."),
        check(lambda e: e.open(G, "Eggs", "12"), put(G, "Eggs", "10"), put(G, "Eggs", "12"))]),
    ("Ticked off here, changed there", [
        relay("cut"),
        anna("Choose Flour, Space. It says `waiting`."),
        ben(f"{G}: change Flour to 1 kg.", lambda b: b.amount(G, "Flour", "1 kg")),
        relay("pass"),
        anna("F5. Shale asks whether Flour is still needed: keep it."),
        see("Both show Flour open with 1 kg."),
        check(lambda e: e.open(G, "Flour", "1 kg"))]),
    ("Changed here, ticked off there", [
        relay("cut"),
        anna("Choose Coffee, E, `2 packs`, Enter."),
        ben(f"{G}: tick off Coffee.", lambda b: b.tick(G, "Coffee")),
        relay("pass"),
        anna("F5. Shale asks whether to put it back with your amount: put it back."),
        see("Both show Coffee open with 2 packs."),
        check(lambda e: e.open(G, "Coffee", "2 packs"), add(G, "Coffee", "2 packs"))]),
    ("A change waits while Shale is closed", [
        relay("cut"),
        anna("Choose Butter, Space. Close Shale and start it again. The entry still says `waiting`."),
        relay("pass"),
        anna("F5."),
        see("Both show Butter as bought."),
        check(lambda e: e.bought(G, "Butter", ""), off(G, "Butter"))]),
    ("A late tick-off does not take away what was added since", [
        relay("cut"),
        anna("Choose Salad, Space."),
        ben(f"{G}: tick off Salad, then add it again with 2.", lambda b: (b.tick(G, "Salad"), b.amount(G, "Salad", "2"))),
        relay("pass"),
        anna("F5. Shale asks whether Salad is still needed: keep it."),
        see("Both show Salad open with 2."),
        check(lambda e: e.open(G, "Salad", "2"))]),
    ("The answer is lost after the server has worked", [
        relay("lose"),
        anna(f"{H}: A, type `zip ties, 10`, Enter. Wait, press nothing."),
        see("Shale looks again by itself and then says nothing waits. Ben sees `zip ties` with 10, once, without a picture."),
        check(lambda e: e.made(H, "zip ties", "10"), add(H, "zip ties", "10"))]),
    ("Ben changes the picture, Anna the amount", [
        ben("Open the page of Carrots, choose the picture `apple`, save.", lambda b: b.icon("Carrots", "apple")),
        anna(f"Wait until {G} shows Carrots with the picture of an apple. Choose it, E, `2 kg`, Enter."),
        see("Ben sees Carrots with the apple and 2 kg."),
        check(lambda e: (e.item("Carrots", icon="apple", default=False), e.open(G, "Carrots", "2 kg")), put(G, "Carrots", "2 kg"))]),
    ("A picture name nobody knows stays", [
        anna(f"{G}: choose Moon dust, Space. Then choose it under bought, Space."),
        see("Both show Moon dust open with `a pinch`. Its details in Shale name `zz_unknown`."),
        check(lambda e: e.open(G, "Moon dust", "a pinch"), off(G, "Moon dust"), add(G, "Moon dust", "a pinch"))]),
    ("A name that is too long is not sent", [
        anna(f"{H}: A, type 130 times `x`, Enter."),
        see("Shale says that the name is too long. Discard the change under W."),
        check(nothing)]),
    ("The list is deleted while a change waits", [
        relay("cut"),
        anna(f"{H}: choose Sandpaper, Space."),
        ben(f"Delete the list {H}.", lambda b: b.delete_list(H)),
        relay("pass"),
        anna("F5, then W."),
        see("The change to Sandpaper stands under `Waiting changes` with the reason. Discard it; nothing waits any more."),
        check(lambda e: e.list_gone(H))]),
    ("Nothing is written while the lists are only open", [
        anna(f"Leave {G} open and touch nothing for ten minutes."),
        see("The time of the last reading moves on."),
        check(nothing)]),
]


# --- a run ------------------------------------------------------------------------------------------------------------------------


class Run:
    """Where a run is, kept in files, so that each `next` is a call of its own."""

    def __init__(self, work, tokens, server=SERVER, say=print):
        self.work, self.say = work, say
        env = dict(line.split("=", 1) for line in tokens.read_text(encoding="utf-8").splitlines() if "=" in line)
        self.home, self.houses = env["ID_HOME"], [env["ID_HOME"], env["ID_ALLOTMENT"]]
        self.look = Api(server, env["KITCHENOWL_ANNA"])
        self.ben = Ben(Api(server, env["KITCHENOWL_BEN"]), self.home)

    def start(self):
        self.work.mkdir(parents=True, exist_ok=True)
        was = content(self.look, self.houses)
        there = {row["name"] for row in was[self.home]["items"].values()}
        missing = [name for name in KNOWN if name not in there]
        if missing:
            raise SystemExit(f"the household has no {missing}: is the stack freshly seeded?")
        (self.work / "mode").write_text("pass")
        for name in ["written.jsonl", "report.txt"]:
            (self.work / name).write_text("")
        self.keep(0, 0, was, 0)
        self.say(f"{len(STEPS)} steps. Go on with `next`.")

    def keep(self, step, action, was, read_to):
        text = json.dumps({"step": step, "action": action, "was": was, "read_to": read_to})
        (self.work / "state.json").write_text(text, encoding="utf-8")

    def state(self):
        s = json.loads(read(self.work / "state.json", "null"))
        if s is None:
            raise SystemExit("no run has been started: `start`")
        return s["step"], s["action"], s["was"], s["read_to"]

    def report(self, line):
        self.say(line)
        with open(self.work / "report.txt", "a", encoding="utf-8") as out:
            out.write(line + "\n")

    def sent(self):
        return [json.loads(line) for line in read(self.work / "written.jsonl", "").splitlines()]

    def compare(self, change, writes, was, read_to):
        expected = Expected(was, self.home)
        wanted = [write(expected) for write in writes]
        change(expected)
        now = content(self.look, self.houses)
        sent = self.sent()
        return differences(expected, now) + requests_differ(wanted, sent[read_to:]), now, len(sent)

    def next(self, play=False, accept=False, patience=PATIENCE):
        """Goes on up to the next thing that a person does. False when the run is over or a check failed."""
        step, action, was, read_to = self.state()
        while step < len(STEPS):
            title, actions = STEPS[step]
            if action == 0:
                self.say(f"\n{step + 1}. {title}")
            kind, *what = actions[action]
            if kind == "check":
                end = time.monotonic() + patience
                wrong, now, sent = self.compare(*what, was, read_to)
                while wrong and not accept and time.monotonic() < end:
                    time.sleep(min(2, patience))
                    wrong, now, sent = self.compare(*what, was, read_to)
                self.report(f"{'ok  ' if not wrong else 'WRONG'} {step + 1}. {title}")
                for line in wrong:
                    self.report(f"      {line}")
                if wrong and not accept:
                    self.say("Look at it, then `next` compares again and `next --accept` goes on from what is there now.")
                    return False
                step, action, was, read_to = step + 1, 0, now, sent
                self.keep(step, action, was, read_to)
                continue
            action += 1
            if kind == "relay":
                (self.work / "mode").write_text(what[0])
                self.say(f"   Relay: {what[0]}")
            elif kind == "ben" and play:
                what[1](self.ben)
                self.say(f"   Ben (sent for him by this program): {what[0]}")
            else:
                self.say(f"   {dict(anna='Anna in Shale', ben='Ben in the app', see='Look')[kind]}: {what[0]}")
                self.keep(step, action, was, read_to)
                return True
            self.keep(step, action, was, read_to)
        self.say("The run is over. The report is .work/side/report.txt.")
        return False


def main(args):
    if args == ["list"]:
        for number, (title, actions) in enumerate(STEPS, 1):
            print(f"{number}. {title}")
            for kind, *what in actions:
                if kind != "check":
                    print(f"   {kind}: {what[0]}")
        return
    if args == ["relay"]:
        WORK.mkdir(parents=True, exist_ok=True)
        http.server.ThreadingHTTPServer(("127.0.0.1", RELAY), Relay).serve_forever()
    if args not in (["start"], ["where"]) and not (args[:1] == ["next"] and set(args[1:]) <= {"--play", "--accept"}):
        raise SystemExit(re.search(r"Usage: .*", __doc__).group(0))
    run = Run(WORK, HERE / ".work" / "tokens.env")
    if args == ["start"]:
        run.start()
    elif args == ["where"]:
        step, action, _, _ = run.state()
        print(f"step {min(step + 1, len(STEPS))} of {len(STEPS)}, action {action + 1}; relay: {read(WORK / 'mode', 'pass')}")
    else:
        run.next(play="--play" in args, accept="--accept" in args)


if __name__ == "__main__":
    main(sys.argv[1:])
