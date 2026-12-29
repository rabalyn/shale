#!/usr/bin/env python3
"""Seed of Shale's KitchenOwl test environment: four invented people, two households, their lists, recipes, meal plan, expenses and tokens.

Usage: seed_kitchenowl.py URL TOKENS_FILE

It goes through the HTTP API only and adds what is missing: recipes and expenses posted twice would exist twice on this server, so
everything is looked up by name first. The tokens named "shale-seed ..." are made anew each run, and the tokens and the ids are written
to TOKENS_FILE.
"""

import json
import os
import struct
import sys
import time
import urllib.error
import urllib.request
import uuid
import zlib
from datetime import datetime, timedelta, timezone

# username: (name, password)
PEOPLE = {
    "anna": ("Anna", "Shale-Test-Anna-Pw-1"),
    "ben": ("Ben", "Shale-Test-Ben-Pw-1"),
    "carl": ("Carl", "Shale-Test-Carl-Pw-1"),
    "dana": ("Dana", "Shale-Test-Dana-Pw-1"),
}
HOME = "Home of Anna and Ben"
ALLOTMENT = "Allotment"
# the day the meal plan and the expenses count from (a Monday)
DAY_ZERO = datetime(2026, 3, 2, tzinfo=timezone.utc)

# (who adds it, item, description)
GROCERIES = [
    ("anna", "Milk", "2 l"),
    ("anna", "Cream", "0.5 l"),
    ("anna", "Yogurt", "0,5 l"),
    ("anna", "Eggs", "6"),
    ("anna", "Flour", "500 g"),
    ("anna", "Salad", "a handful"),
    ("anna", "Butter", ""),
    ("anna", "K\u00e4sebr\u00f6tchen", "4"),
    ("anna", "Birthday candles", "12"),
    ("anna", "Compost bags", "1 roll"),
    ("anna", "Moon dust", "a pinch"),
    ("ben", "Coffee", "1 pack"),
]
TICKED = ["Bananas", "Bread", "Cheese", "Tomatoes"]
HARDWARE = [("anna", "Screws", "4 x 40 mm"), ("anna", "Wood glue", ""), ("anna", "Sandpaper", "grit 120"), ("anna", "Light bulb", "E27")]
SEEDS = [("dana", "Radish seeds", "2 packs"), ("dana", "Basil seeds", ""), ("dana", "Pumpkin seeds (Hokkaido)", "6"), ("dana", "Twine", "1 roll")]

# name at the server's limit of 128 characters, with text a careless reader could take for markup
HOSTILE_NAME = ("<script>alert(1)</script> [[link]] ../../etc/passwd " + "very long soup " * 8)[:128]
HOSTILE_TEXT = """# <script>alert('x')</script>

See [[link]] and ![[embed]], or [click](javascript:alert(1)).

<img src=x onerror=alert(1)>

```
---
tags: [not-frontmatter]
```
"""

# (name, minutes, yields, tags, [(ingredient, amount, optional)], text); the first three get a picture
RECIPES = [
    ("Pancakes", 25, 4, ["quick", "sweet"], [("Flour", "250 g", False), ("Milk", "500 ml", False), ("Eggs", "3", False), ("Sugar", "1 tbsp", True)], "## Batter\n\nWhisk everything, rest **10 minutes**.\n\n1. Heat the pan.\n2. Fry both sides."),
    ("Tomato soup", 40, 4, ["soup", "vegetarian"], [("Tomatoes", "1 kg", False), ("Onions", "2", False), ("Cream", "100 ml", True)], "Roast the tomatoes, then *blend*."),
    ("Apple crumble", 60, 6, ["sweet", "oven"], [("Apples", "5", False), ("Butter", "100 g", False), ("Flour", "150 g", False), ("Cinnamon", "a handful", True)], "> Best warm.\n\nBake at 180 \u00b0C."),
    ("K\u00e4sesp\u00e4tzle", 45, 2, ["vegetarian"], [("Flour", "400 g", False), ("Eggs", "4", False), ("Cheese", "200 g", False)], "Sp\u00e4tzle schaben, mit K\u00e4se schichten."),
    ("Guacamole", 10, 2, ["quick", "vegan"], [("Avocado", "2", False), ("Lemon", "1", False), ("Chili", "", True)], "Mash with a fork."),
    ("Porridge", 8, 1, ["breakfast", "quick"], [("Oats", "50 g", False), ("Milk", "0,3 l", False)], "Simmer and stir."),
    ("Green salad", 5, 2, ["vegan"], [("Salad", "1", False), ("Olive oil", "2 tbsp", False)], "| Part | Amount |\n| --- | --- |\n| oil | 2 |\n| vinegar | 1 |"),
    ("Bread rolls", 180, 12, ["oven", "baking"], [("Flour", "1 kg", False), ("Yeast", "1 cube", False), ("Salt", "20 g", False)], "- knead\n- wait\n- bake"),
    ("Pumpkin curry", 50, 4, ["vegan", "dinner"], [("Pumpkin", "800 g", False), ("Coconut milk", "400 ml", False), ("Rice", "300 g", True)], "Serve with rice.\n\n- [ ] toast the spices"),
    ("Lemonade", 15, 8, ["drink"], [("Lemon", "6", False), ("Sugar", "150 g", False), ("Water", "1.5 l", False)], ""),
    ("Fried rice", 20, 3, ["quick", "dinner"], [("Rice", "300 g", False), ("Eggs", "2", False), ("Peas", "a handful", True)], "Use rice from yesterday."),
    (HOSTILE_NAME, 0, 1, ["<b>tag</b>"], [("Salt", "<i>one</i>", False)], HOSTILE_TEXT),
]
# (recipe, days after DAY_ZERO or None for undated, yields)
PLAN = [("Pancakes", 0, 4), ("Tomato soup", 1, 2), ("Pumpkin curry", 3, 4), ("Fried rice", 5, 3), ("Apple crumble", None, 6)]

# category: (colour as 0xAARRGGBB, budget, expense names)
EXPENSES = {
    "Groceries": (0xFF4CAF50, 400.0, ["Market", "Bakery", "Cheese stall", "Vegetable box", "Supermarket", "Coffee beans"]),
    "Household": (0xFF2196F3, 100.0, ["Detergent", "Light bulbs", "Sponges", "Water filter"]),
    "Leisure": (0xFFFF9800, None, ["Cinema", "Museum", "Bowling", "Board game", "Ice cream"]),
}


def png(width, height, seed):
    """A small colour gradient as a PNG file."""
    rows = b"".join(b"\x00" + bytes(c for x in range(width) for c in ((x * 4 + seed) % 256, (y * 6 + seed * 2) % 256, (seed * 3) % 256)) for y in range(height))

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    head = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")


def millis(days):
    return int((DAY_ZERO + timedelta(days=days)).timestamp() * 1000)


class Api:
    def __init__(self, base, token=""):
        self.base = base + "/api"
        self.token = token

    def call(self, method, path, body=None, content_type="application/json"):
        data = json.dumps(body).encode() if body is not None and content_type == "application/json" else body
        request = urllib.request.Request(self.base + path, data=data, method=method)
        if self.token:
            request.add_header("Authorization", f"Bearer {self.token}")
        if data is not None:
            request.add_header("Content-Type", content_type)
        try:
            with urllib.request.urlopen(request, timeout=120) as answer:
                return json.loads(answer.read())
        except urllib.error.HTTPError as error:
            raise SystemExit(f"{method} {path}: {error.code} {error.read().decode(errors='replace')}")

    def upload(self, name, data):
        boundary = uuid.uuid4().hex
        head = f'--{boundary}\r\nContent-Disposition: form-data; name="file"; filename="{name}"\r\nContent-Type: image/png\r\n\r\n'
        body = head.encode() + data + f"\r\n--{boundary}--\r\n".encode()
        return self.call("POST", "/upload", body, content_type=f"multipart/form-data; boundary={boundary}")["filename"]


def sign_in(base, user):
    """The API with a short-lived token of the user."""
    api = Api(base)
    api.token = api.call("POST", "/auth", {"username": user, "password": PEOPLE[user][1], "device": "shale-seed login"})["access_token"]
    return api


def accounts(base):
    """Makes the people that are missing and answers Anna's API and the ids by username."""
    api = Api(base)
    if api.call("GET", "/onboarding")["onboarding"]:
        name, password = PEOPLE["anna"]
        api.call("POST", "/onboarding", {"name": name, "username": "anna", "password": password, "device": "shale-seed setup"})
    anna = sign_in(base, "anna")
    there = {u["username"] for u in anna.call("GET", "/user/all")}
    for user, (name, password) in PEOPLE.items():
        if user not in there:
            anna.call("POST", "/user/new", {"name": name, "username": user, "password": password})
    return anna, {u["username"]: u["id"] for u in anna.call("GET", "/user/all")}


def household(api, name, members, extra):
    """The household's id; it is made when missing, and missing members are added."""
    found = next((h for h in api.call("GET", "/household") if h["name"] == name), None)
    if not found:
        found = api.call("POST", "/household", {"name": name, "member": members, **extra})
    present = {m["id"] for m in api.call("GET", f"/household/{found['id']}")["member"]}
    for user in members:
        if user not in present:
            api.call("PUT", f"/household/{found['id']}/member/{user}", {"admin": False})
    return found["id"]


def wait_for_supplied_items(api, house):
    """The server creates the items of the household's language in the background, in one step."""
    # (a long deadline that only guards against a hang)
    end = time.monotonic() + 120
    while len(api.call("GET", f"/household/{house}/item")) < 500:
        if time.monotonic() > end:
            raise SystemExit("the server did not create the items of the language")
        time.sleep(0.5)


def shopping_list(api, house, name, rename_default=False):
    lists = {entry["name"]: entry["id"] for entry in api.call("GET", f"/household/{house}/shoppinglist")}
    if name in lists:
        return lists[name]
    if rename_default and "Default" in lists:
        api.call("POST", f"/shoppinglist/{lists['Default']}", {"name": name})
        return lists["Default"]
    return api.call("POST", f"/household/{house}/shoppinglist", {"name": name})["id"]


def own_item(api, house, name, icon=None, category=None):
    """Makes an item the server does not supply, unless it is there."""
    if any(i["name"] == name for i in api.call("GET", f"/household/{house}/item")):
        return
    body = {"name": name}
    if icon:
        body["icon"] = icon
    if category:
        body["category"] = {"id": category}
    api.call("POST", f"/household/{house}/item", body)


def fill_list(apis, house, list_id, entries, ticked=()):
    """Adds the entries that are not on the list, and ticks off (adds and removes) those never ticked."""
    anna = apis["anna"]
    state = next(entry for entry in anna.call("GET", f"/household/{house}/shoppinglist?recent_limit=120") if entry["id"] == list_id)
    on_list = {i["name"] for i in state["items"]}
    recent = {i["name"] for i in state["recentItems"]}
    for user, name, description in entries:
        if name not in on_list:
            apis[user].call("POST", f"/shoppinglist/{list_id}/add-item-by-name", {"name": name, "description": description})
    for name in ticked:
        if name not in on_list and name not in recent:
            item = anna.call("POST", f"/shoppinglist/{list_id}/add-item-by-name", {"name": name, "description": "1"})
            anna.call("DELETE", f"/shoppinglist/{list_id}/item", {"item_id": item["id"]})


def recipes(api, house):
    ids = {r["name"]: r["id"] for r in api.call("GET", f"/household/{house}/recipe")}
    for number, (name, minutes, yields, tags, items, text) in enumerate(RECIPES):
        if name in ids:
            continue
        body = {
            "name": name,
            "description": text,
            "time": minutes,
            "cook_time": minutes // 2,
            "prep_time": minutes - minutes // 2,
            "yields": yields,
            "source": "invented for Shale's tests",
            "visibility": 0,
            "items": [{"name": item, "description": amount, "optional": optional} for item, amount, optional in items],
            "tags": tags,
        }
        if number < 3:
            body["photo"] = api.upload(f"gradient-{number}.png", png(64, 48, 40 + number * 70))
        ids[name] = api.call("POST", f"/household/{house}/recipe", body)["id"]
    return ids


def meal_plan(api, house, recipe_ids):
    # (the server answers an undated entry with a date before 1970)
    planned = {(p["recipe"]["id"], p["cooking_date"] if p["cooking_date"] >= 0 else None) for p in api.call("GET", f"/household/{house}/planner")}
    for name, days, yields in PLAN:
        date = None if days is None else millis(days)
        if (recipe_ids[name], date) in planned:
            continue
        body = {"recipe_id": recipe_ids[name], "yields": yields}
        if date is not None:
            body["cooking_date"] = date
        api.call("POST", f"/household/{house}/planner/recipe", body)


def all_expenses(api, house):
    """Every expense: the server answers 30 at a time, newest first."""
    found = api.call("GET", f"/household/{house}/expense")
    page = found
    while len(page) == 30:
        page = api.call("GET", f"/household/{house}/expense?startAfterDate={page[-1]['date']}")
        found += page
    return found


def expenses(api, house, user_ids):
    categories = {c["name"]: c["id"] for c in api.call("GET", f"/household/{house}/expense/categories")}
    for name, (color, budget, _) in EXPENSES.items():
        if name not in categories:
            body = {"name": name, "color": color}
            if budget is not None:
                body["budget"] = budget
            categories[name] = api.call("POST", f"/household/{house}/expense/categories", body)["id"]
    there = {e["name"] for e in all_expenses(api, house)}
    payers = ["anna", "ben", "carl"]
    shares = [{"anna": 1, "ben": 1, "carl": 1}, {"anna": 1, "ben": 1}, {"anna": 2, "ben": 1, "carl": 1}, {"carl": 1}]
    for number in range(40):
        category = list(EXPENSES)[number % 3]
        titles = EXPENSES[category][2]
        name = f"{titles[number // 3 % len(titles)]} #{number + 1}"
        if name in there:
            continue
        body = {
            "name": name,
            "amount": round(3.5 + (number * 7.35) % 90, 2),
            "date": millis(-number),
            "description": "" if number % 4 else "shared, see the receipt",
            "category": categories[category],
            "paid_by": {"id": user_ids[payers[number % 3]]},
            "paid_for": [{"id": user_ids[user], "factor": factor} for user, factor in shares[number % 4].items()],
        }
        api.call("POST", f"/household/{house}/expense", body)


def long_lived(api, device):
    return api.call("POST", "/auth/llt", {"device": device})["longlived_token"]


def make_tokens(base, apis):
    """A new long-lived token for Anna, Ben and Dana, and a revoked one; the old ones and the seed's logins are removed."""
    secrets = {}
    for user in ["anna", "ben", "dana"]:
        api = apis[user]
        for old in api.call("GET", "/user")["tokens"]:
            if old["type"] == "llt" and old["name"].startswith("shale-seed "):
                api.call("DELETE", f"/auth/llt/{old['id']}")
        secrets[f"KITCHENOWL_{user.upper()}"] = long_lived(api, f"shale-seed {user}")
    revoked = long_lived(apis["anna"], "shale-seed revoked")
    secrets["KITCHENOWL_REVOKED"] = revoked
    for old in apis["anna"].call("GET", "/user")["tokens"]:
        if old["name"] == "shale-seed revoked":
            apis["anna"].call("DELETE", f"/auth/llt/{old['id']}")
    for user in ["anna", "ben", "dana"]:
        own = Api(base, secrets[f"KITCHENOWL_{user.upper()}"])
        for old in own.call("GET", "/user")["tokens"]:
            if old["type"] == "refresh" and old["name"].startswith("shale-seed "):
                own.call("DELETE", f"/auth/{old['id']}")
    return secrets


def main():
    base, tokens = sys.argv[1].rstrip("/"), sys.argv[2]
    anna, user_ids = accounts(base)
    apis = {"anna": anna, "ben": sign_in(base, "ben"), "dana": sign_in(base, "dana")}

    # "currency" is a locale, not a currency code: with "EUR" the official app shows an empty page.
    home = household(anna, HOME, [user_ids["ben"], user_ids["carl"]], {"language": "en", "currency": "de"})
    wait_for_supplied_items(anna, home)
    groceries = shopping_list(anna, home, "Groceries", rename_default=True)
    hardware = shopping_list(anna, home, "Hardware store")
    categories = sorted(anna.call("GET", f"/household/{home}/category"), key=lambda c: c["name"])
    own_item(anna, home, "Compost bags", icon="trash_bag")
    own_item(anna, home, "Moon dust", icon="zz_unknown", category=categories[0]["id"])
    fill_list(apis, home, groceries, GROCERIES, TICKED)
    fill_list(apis, home, hardware, HARDWARE)
    meal_plan(anna, home, recipes(anna, home))
    expenses(anna, home, user_ids)

    allotment = household(anna, ALLOTMENT, [user_ids["dana"]], {"currency": "de", "expenses_feature": False})
    seeds = shopping_list(anna, allotment, "Seeds", rename_default=True)
    for name in ["Radish seeds", "Basil seeds", "Twine", "Watering can"]:
        own_item(anna, allotment, name)
    fill_list(apis, allotment, seeds, SEEDS)

    secrets = make_tokens(base, apis)
    ids = {"ID_HOME": home, "ID_ALLOTMENT": allotment, "ID_GROCERIES": groceries, "ID_HARDWARE": hardware, "ID_SEEDS": seeds}
    with os.fdopen(os.open(tokens, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600), "w", encoding="utf-8") as out:
        os.fchmod(out.fileno(), 0o600)
        out.writelines(f"{name}={value}\n" for name, value in {**secrets, **ids}.items())
    print(f"seeded KitchenOwl; tokens and ids written to {tokens}")


if __name__ == "__main__":
    main()
