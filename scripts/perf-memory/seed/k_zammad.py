"""Zammad (DEV-199): tickets with a few articles each, through the API of a copy of the stack of tests/zammad-env, with the admin token that the
stack made for itself (`<folder>/.work/tokens.env`, mode 600; read here, never printed). The number asked for is the total of tickets of the
system: the 23 tickets of the stack (22 of its own seed and the welcome ticket) count, so `small` adds none. Our tickets are titled `Mem NNNNN ...` and a second run finds out from the
server which numbers exist and makes the others; the totals at the end are counted from the server (the ticket list, and the articles of our tickets).
Tickets are made now (the API dates them at the moment of the request; the rails script of the stack that dates the first 22 back is not run)."""
import re
import urllib.parse
from pathlib import Path

import common
import textgen

TITLE = re.compile(r"^Mem (\d{5}) ")
CUSTOMERS = 12
PER_PAGE = 200


def read_token(folder):
    path = Path(folder) / ".work" / "tokens.env"
    if not path.exists():
        raise common.SeedError("no %s: --dir must be the data folder of the copy (SHALE_ZAMMAD_ENV_DIR) after `up`" % path)
    for line in path.read_text().splitlines():
        if line.startswith("ADMIN_TOKEN="):
            return line.split("=", 1)[1].strip()
    raise common.SeedError("%s has no ADMIN_TOKEN: the stack's `up` did not finish" % path)


def api(ctx, base, token):
    return common.Http(base, headers={"Authorization": "Token token=" + token}, sleep=ctx.sleep)


def pages(http, path):
    """Every object of a list endpoint, page by page until an empty one: the server may give fewer per page than asked."""
    page = 1
    while True:
        status, rows = http.request("GET", path, params={"page": page, "per_page": PER_PAGE})
        if status != 200 or not isinstance(rows, list):
            raise common.SeedError("GET %s answered %d%s" % (path, status, common.reason_of(rows)))
        if not rows:
            return
        yield from rows
        page += 1


def customers(http):
    """The ids of CUSTOMERS invented customers (made when missing, found by e-mail address)."""
    have = {u.get("email"): u["id"] for u in pages(http, "/api/v1/users")}
    ids = []
    for n in range(CUSTOMERS):
        email = "memkunde%02d@example.test" % n
        if email not in have:
            made = http.need((200, 201), "POST", "/api/v1/users", {"firstname": textgen.FIRST[n], "lastname": textgen.LAST[n], "email": email, "roles": ["Customer"]}, replay=False)
            have[email] = made["id"]
        ids.append(have[email])
    return ids


def counts_of(http):
    tickets = list(pages(http, "/api/v1/tickets"))
    ours = {int(TITLE.match(t["title"]).group(1)): t["id"] for t in tickets if TITLE.match(t.get("title", ""))}
    return len(tickets), ours


def make_ticket(ctx, http, cust, i):
    r = common.item_rng(ctx.seed, "zammad", i)
    group = r.choice(["1st Level", "2nd Level"])
    who = cust[r.randrange(len(cust))]
    title = "Mem %05d %s" % (i, textgen.title(r))
    body = "".join("<p>%s</p>" % textgen.paragraph(r) for _ in range(r.randint(1, 3)))
    made = http.need((200, 201), "POST", "/api/v1/tickets", {"title": title, "group": group, "customer_id": who, "tags": r.choice(["vpn", "printer", "account", "network"]),
                     "article": {"subject": title, "body": body, "content_type": "text/html", "type": "note", "sender": "Customer", "internal": False}}, replay=False)
    for _ in range(r.randint(0, 3)):
        agent = r.random() < 0.6
        text = "".join("<p>%s</p>" % textgen.paragraph(r) for _ in range(r.randint(1, 2)))
        http.need((200, 201), "POST", "/api/v1/ticket_articles", {"ticket_id": made["id"], "type": "note", "sender": "Agent" if agent else "Customer", "internal": agent and r.random() < 0.3,
                  "content_type": "text/html", "body": text, "subject": "Re: " + title}, replay=False)
    if r.random() < 0.7:
        http.need((200,), "PUT", "/api/v1/tickets/%d" % made["id"], {"state": "closed"})


def count_articles(http, ids, workers):
    sizes = []
    common.run_parallel(ids, lambda t: sizes.append(len(http.need((200,), "GET", "/api/v1/ticket_articles/by_ticket/%d" % t))), workers, common.Budget(None))
    return sum(sizes)


def run(ctx):
    base = common.check_address(ctx.url, "zammad")
    http = api(ctx, base, read_token(ctx.folder))
    http.need((200,), "GET", "/api/v1/users/me")
    total, ours = counts_of(http)
    baseline = total - len(ours)
    want = max(0, ctx.counts["tickets"] - baseline)
    common.say("zammad: %d tickets of the stack, %d of ours, %d wanted of ours" % (baseline, len(ours), want))
    todo = [i for i in range(want) if i not in ours]
    cust = customers(http) if todo else []
    progress = common.Progress("zammad tickets", want, want - len(todo))
    partial = False
    try:
        common.run_parallel(todo, lambda i: make_ticket(ctx, http, cust, i), ctx.workers, ctx.budget, progress)
    except common.Partial:
        partial = True
    total, ours = counts_of(http)
    articles = count_articles(http, sorted(ours.values()), ctx.workers)
    return {"tickets": total}, {"tickets_of_the_stack": total - len(ours), "tickets_made_here": len(ours), "articles_of_ours": articles}, partial
