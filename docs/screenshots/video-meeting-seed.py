#!/usr/bin/env python3
"""The made-up tickets of the meeting video (#1351), put into the running Zammad test stack (tests/zammad-env, port 18095)
before part 1 is recorded. A ticket that is there already is left."""
import json, sys, re
import os
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.realpath(__file__))))  # the repository
sys.path.insert(0, os.path.join(ROOT, "tests", "zammad-env"))
from seed_zammad import Api
tok = re.search(r"^ADMIN_TOKEN=(\S+)", open(os.path.join(ROOT, "tests", "zammad-env", ".work", "tokens.env")).read(), re.M).group(1).strip("\"'")
api = Api("http://127.0.0.1:18095", tok)
org = api.find_or_create("organizations", {"query": "Example Labs"}, {"name": "Example Labs"}, "name")
def user(first, last, email):
    return api.find_or_create("users", {"query": email}, {"firstname": first, "lastname": last, "email": email,
        "organization": "Example Labs", "roles": ["Customer"]}, "email")
def ticket(title, cust, body, tags, state):
    if any(t.get("title") == title for t in (api.call("GET", "/api/v1/tickets/search", params={"query": f'title:"{title.split()[0]}"'}) or []) if isinstance(t, dict)):
        return
    t = api.call("POST", "/api/v1/tickets", data=json.dumps({"title": title, "group": "2nd Level", "customer_id": cust["id"], "tags": tags,
        "article": {"subject": title, "body": body, "content_type": "text/html", "type": "email", "sender": "Customer",
                    "from": f'{cust["firstname"]} {cust["lastname"]} <{cust["email"]}>', "to": "Support <support@example.com>", "internal": False}}))
    if state != "new":
        api.call("PUT", f"/api/v1/tickets/{t['id']}", data=json.dumps({"state": state}))
    print("ticket", t["number"], title)
nora = user("Nora", "Finch", "nora@shale.test")
ben = user("Ben", "Okafor", "ben@shale.test")
ticket("Display flickers in room A1|22/224", nora,
       "<p>Hello,</p><p>the room panel next to the door of A1|22/224 flickers since Monday. Sometimes it stays dark for a few seconds.</p><p>Could somebody have a look?</p><p>Thanks<br>Nora</p>", "panel", "open")
ticket("Room panel shows yesterday's bookings", ben,
       "<p>Hi,</p><p>the panel in A1|22/230 still shows the bookings of yesterday.</p><p>Ben</p>", "panel", "new")
