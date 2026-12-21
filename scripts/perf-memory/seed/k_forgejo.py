"""Forgejo (DEV-199): issues in repositories of the account `shale` of a copy of the stack of tests/forgejo-env, through its API with the account's
own test password (the stack has no seeded token; `POST /user/repos`, `POST /repos/{owner}/{repo}/issues`, plain HTTP on 127.0.0.1). Repositories are
`mem-repo-NN` (empty, with issues on), issues are titled `Mem NNNNN ...`, about a third have a comment, a fifth are closed. A second run lists the
issues of each repository, finds the numbers that exist and makes the rest. Counts at the end are the repositories and issues of the server.
The user and password are the test values of tests/forgejo-env/forgejo-env.sh (a throw-away server on 127.0.0.1); SHALE_SEED_FORGEJO_USER and
SHALE_SEED_FORGEJO_PASSWORD name others."""
import base64
import os
import re

import common
import textgen

USER, PASSWORD = "shale", "shale-forgejo-test-1"
TITLE = re.compile(r"^Mem (\d{5}) ")


def client(ctx, base):
    user = os.environ.get("SHALE_SEED_FORGEJO_USER", USER)
    password = os.environ.get("SHALE_SEED_FORGEJO_PASSWORD", PASSWORD)
    http = common.Http(base, sleep=ctx.sleep)
    return http, "Basic " + base64.b64encode(("%s:%s" % (user, password)).encode()).decode(), user


def repo_of(ctx, i, repos):
    return "mem-repo-%02d" % (i % repos)


def issues_of(http, auth, owner, repo):
    """{index: issue number} of our issues of one repository (open and closed)."""
    found, page = {}, 1
    while True:
        status, rows = http.request("GET", "/api/v1/repos/%s/%s/issues" % (owner, repo), params={"state": "all", "type": "issues", "limit": 50, "page": page}, auth=auth)
        if status != 200 or not isinstance(rows, list):
            raise common.SeedError("listing the issues of %s answered %d%s" % (repo, status, common.reason_of(rows)))
        if not rows:  # the server may give fewer per page than asked
            return found
        for row in rows:
            m = TITLE.match(row.get("title", ""))
            if m:
                found[int(m.group(1))] = row["number"]
        page += 1


def ensure_repo(http, auth, owner, name):
    status, _ = http.request("GET", "/api/v1/repos/%s/%s" % (owner, name), auth=auth)
    if status == 404:
        status, payload = http.request("POST", "/api/v1/user/repos", {"name": name, "private": True, "has_issues": True, "description": "Invented repository of the memory measurement"}, auth=auth, replay=False)
        if status not in (201, 409):
            raise common.SeedError("making the repository %s answered %d%s" % (name, status, common.reason_of(payload)))
    elif status != 200:
        raise common.SeedError("looking for the repository %s answered %d" % (name, status))


def make_issue(ctx, http, auth, owner, repos, i):
    r = common.item_rng(ctx.seed, "forgejo", i)
    repo = repo_of(ctx, i, repos)
    body = textgen.text_of_size(r, r.randint(200, 1800)) + "\n\n- [ ] %s\n- [x] %s\n" % (textgen.sentence(r), textgen.sentence(r))
    made = http.request("POST", "/api/v1/repos/%s/%s/issues" % (owner, repo), {"title": "Mem %05d %s" % (i, textgen.title(r)), "body": body}, auth=auth, replay=False)
    if made[0] != 201:
        raise common.SeedError("making issue %d in %s answered %d%s" % (i, repo, made[0], common.reason_of(made[1])))
    number = made[1]["number"]
    if r.random() < 0.33:
        http.need((201,), "POST", "/api/v1/repos/%s/%s/issues/%d/comments" % (owner, repo, number), {"body": textgen.paragraph(r)}, auth=auth, replay=False)
    if r.random() < 0.2:
        http.need((201,), "PATCH", "/api/v1/repos/%s/%s/issues/%d" % (owner, repo, number), {"state": "closed"}, auth=auth)


def run(ctx):
    base = common.check_address(ctx.url, "forgejo")
    http, auth, owner = client(ctx, base)
    http.need((200,), "GET", "/api/v1/user", auth=auth)
    repos, total = ctx.counts["repos"], ctx.counts["issues"]
    for n in range(repos):
        ensure_repo(http, auth, owner, repo_of(ctx, n, repos))
    have = {}
    for n in range(repos):
        have.update(issues_of(http, auth, owner, repo_of(ctx, n, repos)))
    todo = [i for i in range(total) if i not in have]
    progress = common.Progress("forgejo issues", total, total - len(todo))
    partial = False
    try:
        common.run_parallel(todo, lambda i: make_issue(ctx, http, auth, owner, repos, i), ctx.workers, ctx.budget, progress)
    except common.Partial:
        partial = True
    per = {repo_of(ctx, n, repos): len(issues_of(http, auth, owner, repo_of(ctx, n, repos))) for n in range(repos)}
    return {"issues": sum(per.values()), "repos": len(per)}, {"issues_per_repo": per, "owner": owner}, partial
