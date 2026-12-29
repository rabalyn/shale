"""Seeds a forge of the test stack with the same data on each (FRG-220, #1338), and makes the fresh branches the write cases need.

    <writer token on stdin> python3 -I seed_forge.py seed   KIND BASE
    <writer token on stdin> python3 -I seed_forge.py branch KIND BASE REPO NAME

KIND is forgejo, gitea or gitlab; BASE is the address of the server, e.g. http://127.0.0.1:18110. The token is read from the first line of the standard input: it is never an
argument, never in the environment and never printed. Python 3 standard library only.

`seed` makes five repositories (owner `shale`, a user on Forgejo and Gitea and a group on GitLab; `shale-org` is an organisation or a group):

  shale/forge-lab      what the contract cases read and never change: 150 issues with bodies of 0.2 to 60 KB (one in three closed), 37 with comments (#10 and #20 with 35),
                       the 4 hostile issues (#3 to #6), 8 labels, 61 commits (56 on main, one on each of 5 branches), 5 pull requests (each head has a `lab/pr` status), and commit statuses on the newest 20.
                       Issue 42 has the word `needlewort` in its title: the one hit of the search case. GitLab also has a manual pipeline job on `lab-ci`.
  shale/sync-lab       30 issues (10 closed), 2 pull requests, 12 commits on main: the index sync reads it and the cases comment on two of its issues for the second run.
  shale/write-lab      6 open issues, the 8 labels and one commit: the write cases change it.
  shale-org/org-lab    55 labels of the repository, one label of the organisation (`org-wide`), 2 issues: label paging and organisation labels.
  shale/renamed-lab    3 issues; it was created as `renamed-before` and renamed, so the old address redirects.

The data is the same on every run (a small generator of numbers of its own, not Python's, so it does not depend on the Python version). A seeded forge is left alone: the
description of shale/forge-lab says `seeded`, the last thing `seed` does. `branch` makes a branch with one new commit on top of main in a repository: the write cases need a
head that no pull request uses yet.
"""
import base64
import json
import os
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

# the pause between the tries of a request, in seconds (the tests of the scripts shorten it)
NAP = float(os.environ.get("SHALE_FORGE_ENV_NAP", "2"))
SEEDED = "Shale forge-env seed v1 (seeded)"
OWNER = "shale"
ORG = "shale-org"
LABELS = {"bug": "d73a4a", "feature": "a2eeef", "security": "b60205", "addons": "0e8a16", "perf": "fbca04", "docs": "0075ca", "ui": "c5def5", "question": "d876e3"}
WORDS = ("vault note link sync sidebar editor graph search index cache token keyring sandbox helper protocol commit branch issue comment label render markdown table image pane tree "
         "folder render layout").split()


class Rng:
    """A small generator of numbers (xorshift32): the same sequence on every Python."""

    def __init__(self, seed):
        self.x = seed & 0xFFFFFFFF or 1

    def next(self):
        x = self.x
        x ^= (x << 13) & 0xFFFFFFFF
        x ^= x >> 17
        x ^= (x << 5) & 0xFFFFFFFF
        self.x = x
        return x

    def below(self, n):
        return self.next() % n

    def between(self, a, b):
        return a + self.below(b - a + 1)

    def choice(self, items):
        return items[self.below(len(items))]

    def sample(self, items, k):
        pool = list(items)
        out = []
        for _ in range(k):
            out.append(pool.pop(self.below(len(pool))))
        return out


class Api:
    """The REST API of one forge as the seed needs it. Every call is one request with a time limit; a refused one says its status and the first words of the answer."""

    def __init__(self, kind, base, token):
        self.kind, self.base, self.token = kind, base.rstrip("/"), token
        self.root = self.base + ("/api/v4" if kind == "gitlab" else "/api/v1")

    def call(self, method, path, body=None, ok=(200, 201, 202, 204), tries=5):
        url = self.root + path
        data = json.dumps(body).encode() if body is not None else None
        headers = {"Authorization": "Bearer " + self.token, "Accept": "application/json", "User-Agent": "shale-forge-env-seed"}
        if data is not None:
            headers["Content-Type"] = "application/json"
        for attempt in range(tries):
            request = urllib.request.Request(url, data=data, method=method, headers=headers)
            try:
                with urllib.request.urlopen(request, timeout=120) as response:
                    raw = response.read()
                    return json.loads(raw) if raw else None
            except urllib.error.HTTPError as e:
                text = e.read()[:300].decode("utf-8", "replace")
                if e.code in (429, 502, 503) and attempt + 1 < tries:
                    time.sleep(NAP * (attempt + 1))
                    continue
                if e.code in ok:
                    return None
                raise RuntimeError("%s %s -> %s: %s" % (method, path, e.code, text))
            except (urllib.error.URLError, TimeoutError) as e:
                if attempt + 1 < tries:
                    time.sleep(NAP * (attempt + 1))
                    continue
                raise RuntimeError("%s %s: %s" % (method, path, e))

    def get_or_none(self, path):
        try:
            return self.call("GET", path)
        except RuntimeError as e:
            if " -> 404:" in str(e):
                return None
            raise


class Gitea:
    """Gitea, Forgejo and Codeberg."""

    def __init__(self, api):
        self.api = api
        self.labels = {}

    def repo_exists(self, owner, name):
        return self.api.get_or_none("/repos/%s/%s" % (owner, name)) is not None

    def make_org(self, org):
        if self.api.get_or_none("/orgs/" + org) is None:
            self.api.call("POST", "/orgs", {"username": org, "visibility": "private"})

    def make_repo(self, owner, name):
        body = {"name": name, "description": "", "private": True, "auto_init": True, "default_branch": "main", "readme": "Default"}
        path = "/user/repos" if owner == OWNER else "/orgs/%s/repos" % owner
        self.api.call("POST", path, body)

    def rename_repo(self, owner, old, new):
        self.api.call("PATCH", "/repos/%s/%s" % (owner, old), {"name": new})

    def describe(self, owner, name, text):
        self.api.call("PATCH", "/repos/%s/%s" % (owner, name), {"description": text})

    def description(self, owner, name):
        repo = self.api.get_or_none("/repos/%s/%s" % (owner, name))
        return repo.get("description") if repo else None

    def make_labels(self, owner, name, labels):
        for label, colour in labels.items():
            self.api.call("POST", "/repos/%s/%s/labels" % (owner, name), {"name": label, "color": "#" + colour})
        self.load_labels(owner, name)

    def make_org_label(self, org, label, colour):
        self.api.call("POST", "/orgs/%s/labels" % org, {"name": label, "color": "#" + colour, "description": "of the organisation"})

    def load_labels(self, owner, name):
        found = {}
        page = 1
        while True:
            rows = self.api.call("GET", "/repos/%s/%s/labels?limit=50&page=%d" % (owner, name, page))
            if not rows:
                break
            for row in rows:
                found[row["name"]] = row["id"]
            if len(rows) < 50:
                break
            page += 1
        self.labels[(owner, name)] = found

    def issue(self, owner, name, title, body, labels):
        ids = [self.labels[(owner, name)][label] for label in labels]
        return self.api.call("POST", "/repos/%s/%s/issues" % (owner, name), {"title": title, "body": body, "labels": ids})["number"]

    def comment(self, owner, name, number, text):
        self.api.call("POST", "/repos/%s/%s/issues/%d/comments" % (owner, name, number), {"body": text})

    def close(self, owner, name, number):
        self.api.call("PATCH", "/repos/%s/%s/issues/%d" % (owner, name, number), {"state": "closed"})

    def commit(self, owner, name, path, text, message, branch="main", new_branch=None):
        body = {"content": base64.b64encode(text.encode()).decode(), "message": message, "branch": branch}
        if new_branch:
            body["new_branch"] = new_branch
        self.api.call("POST", "/repos/%s/%s/contents/%s" % (owner, name, path), body)

    def pull(self, owner, name, head, title, body):
        self.api.call("POST", "/repos/%s/%s/pulls" % (owner, name), {"title": title, "head": head, "base": "main", "body": body})

    def newest_commits(self, owner, name, count):
        rows = self.api.call("GET", "/repos/%s/%s/commits?limit=%d&stat=false&verification=false&files=false" % (owner, name, count))
        return [row["sha"] for row in rows]

    def branch_head(self, owner, name, branch):
        return self.api.call("GET", "/repos/%s/%s/branches/%s" % (owner, name, branch))["commit"]["id"]

    def status(self, owner, name, sha, state, context, description):
        self.api.call("POST", "/repos/%s/%s/statuses/%s" % (owner, name, sha), {"state": state, "context": context, "description": description})


class Gitlab:
    """GitLab CE: the repositories are projects of the groups `shale` and `shale-org`."""

    def __init__(self, api):
        self.api = api
        self.groups = {}
        self.projects = {}

    def group(self, path):
        if path not in self.groups:
            found = self.api.get_or_none("/groups/" + urllib.parse.quote(path, safe=""))
            if found is None:
                found = self.api.call("POST", "/groups", {"name": path, "path": path, "visibility": "private"})
            self.groups[path] = found["id"]
        return self.groups[path]

    def project_id(self, owner, name):
        key = owner + "/" + name
        if key not in self.projects:
            found = self.api.get_or_none("/projects/" + urllib.parse.quote(key, safe=""))
            self.projects[key] = found["id"] if found else None
        return self.projects[key]

    def repo_exists(self, owner, name):
        return self.project_id(owner, name) is not None

    def make_org(self, org):
        self.group(org)

    def make_repo(self, owner, name):
        body = {"name": name, "path": name, "namespace_id": self.group(owner), "visibility": "private", "initialize_with_readme": True, "default_branch": "main"}
        self.projects[owner + "/" + name] = self.api.call("POST", "/projects", body)["id"]

    def rename_repo(self, owner, old, new):
        pid = self.project_id(owner, old)
        self.api.call("PUT", "/projects/%d" % pid, {"name": new, "path": new})
        self.projects[owner + "/" + new] = self.projects.pop(owner + "/" + old)

    def describe(self, owner, name, text):
        self.api.call("PUT", "/projects/%d" % self.project_id(owner, name), {"description": text})

    def description(self, owner, name):
        found = self.api.get_or_none("/projects/" + urllib.parse.quote(owner + "/" + name, safe=""))
        return found.get("description") if found else None

    def make_labels(self, owner, name, labels):
        for label, colour in labels.items():
            self.api.call("POST", "/projects/%d/labels" % self.project_id(owner, name), {"name": label, "color": "#" + colour})

    def make_org_label(self, org, label, colour):
        self.api.call("POST", "/groups/%d/labels" % self.group(org), {"name": label, "color": "#" + colour, "description": "of the organisation"})

    def issue(self, owner, name, title, body, labels):
        data = {"title": title, "description": body}
        if labels:
            data["labels"] = ",".join(labels)
        return self.api.call("POST", "/projects/%d/issues" % self.project_id(owner, name), data)["iid"]

    def comment(self, owner, name, number, text):
        self.api.call("POST", "/projects/%d/issues/%d/notes" % (self.project_id(owner, name), number), {"body": text})

    def close(self, owner, name, number):
        self.api.call("PUT", "/projects/%d/issues/%d" % (self.project_id(owner, name), number), {"state_event": "close"})

    def commit(self, owner, name, path, text, message, branch="main", new_branch=None):
        body = {"branch": new_branch or branch, "commit_message": message, "actions": [{"action": "create", "file_path": path, "content": text}]}
        if new_branch:
            body["start_branch"] = branch
        self.api.call("POST", "/projects/%d/repository/commits" % self.project_id(owner, name), body)

    def pull(self, owner, name, head, title, body):
        self.api.call("POST", "/projects/%d/merge_requests" % self.project_id(owner, name), {"source_branch": head, "target_branch": "main", "title": title, "description": body})

    def newest_commits(self, owner, name, count):
        rows = self.api.call("GET", "/projects/%d/repository/commits?per_page=%d&ref_name=main" % (self.project_id(owner, name), count))
        return [row["id"] for row in rows]

    def branch_head(self, owner, name, branch):
        return self.api.call("GET", "/projects/%d/repository/branches/%s" % (self.project_id(owner, name), urllib.parse.quote(branch, safe="")))["commit"]["id"]

    def status(self, owner, name, sha, state, context, description):
        word = {"success": "success", "failure": "failed", "pending": "running"}[state]
        self.api.call("POST", "/projects/%d/statuses/%s" % (self.project_id(owner, name), sha), {"state": word, "name": context, "description": description})

    def ensure_job_pipeline(self, owner, name):
        project = "/projects/%d" % self.project_id(owner, name)
        branch = "lab-ci"
        if self.api.get_or_none("%s/repository/branches/%s" % (project, branch)) is None:
            config = """workflow:
  rules:
    - if: '$CI_PIPELINE_SOURCE == "api"'
lab-check:
  when: manual
  allow_failure: false
  script: "true"
"""
            self.commit(owner, name, ".gitlab-ci.yml", config, "Add the manual job for the forge/run test", new_branch=branch)
        if not self.api.call("GET", "%s/pipelines?ref=%s&source=api" % (project, branch)):
            self.api.call("POST", project + "/pipeline", {"ref": branch})


def make_forge(kind, base, token):
    api = Api(kind, base, token)
    return Gitlab(api) if kind == "gitlab" else Gitea(api)


def para(rng, words):
    return " ".join(rng.choice(WORDS) for _ in range(words)).capitalize() + "."


def body_of(rng, i):
    size = rng.choice([1, 2, 3, 5, 8, 13, 30])
    parts = [para(rng, rng.between(10, 40)) for _ in range(size)]
    if i % 7 == 0:
        parts.append("```rust\nfn main() {\n    println!(\"issue %d\");\n}\n```" % i)
    if i % 11 == 0:
        parts.append("| a | b |\n|---|---|\n| 1 | 2 |")
    if i % 13 == 0:
        parts.append("![screenshot](https://example.invalid/img%d.png) and a [link](https://example.invalid/%d)" % (i, i))
    return "\n\n".join(parts)


# the four hostile issues (FRG-012): raw HTML, vault links and a file link, bidi and zero-width characters with a BEL, a body of 60 KB
HOSTILE = {
    3: ("Hostile: raw HTML <script>alert(1)</script>", "<script>alert(1)</script>\n<img src=x onerror=alert(1)>\n<details><summary>x</summary>y</details>"),
    4: ("Hostile: vault link [[secret note]] and ![[embed.png]]", "See [[Private/Diary]] and ![[../../etc/passwd]] and [x](file:///etc/passwd)"),
    5: ("Hostile: bidi ‮exe.txt‬ and zero​width", "Trojan ⁦source⁩ ‮ reversed ‬ text\x07"),
    6: ("Hostile: huge body", ("A" * 1000 + "\n\n") * 60),
}


def seed_commits(forge, owner, name, count, tag):
    for k in range(1, count + 1):
        forge.commit(owner, name, "notes/%s-%03d.md" % (tag, k), "# Note %d\n\nCommit %d of %s.\n" % (k, k, name), "Commit %d of %s: add note %d" % (k, name, k))


def seed_branches(forge, owner, name, count):
    for b in range(1, count + 1):
        forge.commit(owner, name, "feature/%d.md" % b, "# Feature %d\n" % b, "Feature %d: its commit" % b, new_branch="feature-%d" % b)


def seed_pulls(forge, owner, name, rng, count):
    for b in range(1, count + 1):
        forge.pull(owner, name, "feature-%d" % b, "Feature %d: %s" % (b, para(rng, 4)[:-1]), body_of(rng, 200 + b))
        # the check of the pull request's head: the odd ones passed, the even ones failed (`head_sha` and `forge/statuses` of the cases)
        forge.status(owner, name, forge.branch_head(owner, name, "feature-%d" % b), "success" if b % 2 else "failure", "lab/pr", "pull request %d" % b)


def seed_statuses(forge, owner, name, count):
    for k, sha in enumerate(forge.newest_commits(owner, name, count)):
        state = "failure" if k % 7 == 3 else ("pending" if k == 0 else "success")
        forge.status(owner, name, sha, state, "lab/build", "build %d" % k)
        forge.status(owner, name, sha, "success", "lab/lint", "lint")


def seed_forge_lab(forge):
    rng = Rng(1062)
    forge.make_repo(OWNER, "forge-lab")
    forge.make_labels(OWNER, "forge-lab", LABELS)
    for i in range(1, 151):
        title, body = HOSTILE.get(i, ("Issue %d: %s" % (i, para(rng, rng.between(3, 8))[:-1]), body_of(rng, i)))
        labels = rng.sample(list(LABELS), rng.between(0, 3))
        if i == 42:
            title = "Issue 42: needlewort in the sandbox"
        if i == 150:
            # the newest second of the repository holds the last issue alone: the "nothing changed since" probe of the Gitea family counts the items of that second (FRG-162)
            time.sleep(1.1)
        number = forge.issue(OWNER, "forge-lab", title, body, labels)
        if number != i:
            raise RuntimeError("issue %d got the number %d: the repository was not empty" % (i, number))
        many = i in (10, 20)
        count = 35 if many else (rng.choice([0, 0, 1, 2, 3]) if i <= 60 else 0)
        for c in range(count):
            forge.comment(OWNER, "forge-lab", number, "Comment %d on %d. %s" % (c + 1, i, para(rng, rng.between(5, 60))))
        if i % 3 == 0:
            forge.close(OWNER, "forge-lab", number)
        if i % 25 == 0:
            print("forge-lab: %d issues" % i, file=sys.stderr, flush=True)
    seed_commits(forge, OWNER, "forge-lab", 55, "n")
    seed_branches(forge, OWNER, "forge-lab", 5)
    seed_pulls(forge, OWNER, "forge-lab", rng, 5)
    seed_statuses(forge, OWNER, "forge-lab", 20)


def seed_sync_lab(forge):
    rng = Rng(2062)
    forge.make_repo(OWNER, "sync-lab")
    forge.make_labels(OWNER, "sync-lab", {k: LABELS[k] for k in ("bug", "feature", "docs")})
    for i in range(1, 31):
        number = forge.issue(OWNER, "sync-lab", "Sync issue %d: %s" % (i, para(rng, 4)[:-1]), body_of(rng, i)[:600], rng.sample(["bug", "feature", "docs"], rng.between(0, 2)))
        if number != i:
            raise RuntimeError("sync issue %d got the number %d" % (i, number))
        if i in (1, 2):
            forge.comment(OWNER, "sync-lab", number, "A first comment on %d." % i)
        if i % 3 == 0:
            forge.close(OWNER, "sync-lab", number)
    seed_commits(forge, OWNER, "sync-lab", 11, "s")
    seed_branches(forge, OWNER, "sync-lab", 2)
    seed_pulls(forge, OWNER, "sync-lab", rng, 2)
    seed_statuses(forge, OWNER, "sync-lab", 2)


def seed_write_lab(forge):
    rng = Rng(3062)
    forge.make_repo(OWNER, "write-lab")
    forge.make_labels(OWNER, "write-lab", LABELS)
    for i in range(1, 7):
        forge.issue(OWNER, "write-lab", "Write issue %d: %s" % (i, para(rng, 3)[:-1]), para(rng, 12), [])


def seed_org_lab(forge):
    forge.make_org(ORG)
    forge.make_repo(ORG, "org-lab")
    forge.make_labels(ORG, "org-lab", {"label-%02d" % k: "ededed" for k in range(1, 56)})
    forge.make_org_label(ORG, "org-wide", "1d76db")
    # the repository's own list on Gitea and Forgejo does not hold the organisation's label; the helper reads `/orgs/<org>/labels` for it (FRG-193)
    if isinstance(forge, Gitea):
        forge.load_labels(ORG, "org-lab")
    forge.issue(ORG, "org-lab", "An issue of the organisation", "Labelled by the write cases.", [])
    forge.issue(ORG, "org-lab", "A second issue of the organisation", "Labelled by the write cases.", [])


def seed_renamed_lab(forge):
    rng = Rng(4062)
    forge.make_repo(OWNER, "renamed-before")
    for i in range(1, 4):
        forge.issue(OWNER, "renamed-before", "Renamed issue %d: %s" % (i, para(rng, 3)[:-1]), para(rng, 10), [])
    forge.rename_repo(OWNER, "renamed-before", "renamed-lab")


def seed(forge):
    if forge.description(OWNER, "forge-lab") == SEEDED:
        if isinstance(forge, Gitlab):
            forge.ensure_job_pipeline(OWNER, "forge-lab")
        print("already seeded", file=sys.stderr)
        return
    if any(forge.repo_exists(o, n) for o, n in (("shale", "forge-lab"), ("shale", "sync-lab"), ("shale", "write-lab"), ("shale-org", "org-lab"), ("shale", "renamed-lab"))):
        raise RuntimeError("an earlier seed did not finish (a repository is there, the mark `seeded` is not): run `forge-env.sh reset` first")
    if isinstance(forge, Gitlab):
        forge.group(OWNER)
    started = time.time()
    seed_sync_lab(forge)
    seed_write_lab(forge)
    seed_org_lab(forge)
    seed_renamed_lab(forge)
    seed_forge_lab(forge)
    if isinstance(forge, Gitlab):
        forge.ensure_job_pipeline(OWNER, "forge-lab")
    forge.describe(OWNER, "forge-lab", SEEDED)
    print("seeded %s in %.0f s" % (forge.api.base, time.time() - started), file=sys.stderr)


def branch(forge, repo, name):
    owner, project = repo.split("/", 1)
    forge.commit(owner, project, "heads/%s.md" % name, "# Head %s\n" % name, "A commit for the branch %s" % name, new_branch=name)


def is_local(base):
    """Whether BASE is a server of this computer: the seed writes hundreds of things, so it never goes to a forge somebody uses."""
    try:
        parts = urllib.parse.urlsplit(base)
        return parts.scheme == "http" and parts.hostname == "127.0.0.1" and parts.port is not None and parts.username is None
    except ValueError:
        return False


def main(argv):
    if len(argv) < 4 or argv[1] not in ("seed", "branch") or argv[2] not in ("forgejo", "gitea", "gitlab"):
        print(__doc__, file=sys.stderr)
        return 2
    if not is_local(argv[3]):
        print("%s is not a server of this computer (http://127.0.0.1:<port>): nothing was sent" % argv[3], file=sys.stderr)
        return 2
    token = sys.stdin.readline().strip()
    if not token:
        print("the token comes on the standard input", file=sys.stderr)
        return 2
    forge = make_forge(argv[2], argv[3], token)
    if argv[1] == "seed":
        seed(forge)
    elif len(argv) == 6:
        branch(forge, argv[4], argv[5])
    else:
        print(__doc__, file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv))
    except RuntimeError as e:
        print("seed_forge.py: %s" % e, file=sys.stderr)
        sys.exit(1)
