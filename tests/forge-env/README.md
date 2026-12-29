# Forge test environment

Four real forges in podman, for the contract cases of the forge add-on (FRG-220 to FRG-229, ADR-0081 decision 8, #1338). Every forge is seeded with the same data, listens on `127.0.0.1` only,
has no registration and no mail, and needs no network once its image is pulled. Nothing in here leaves this computer.

| Forge | Image (pinned by the digest of its multi-arch index, checked 2026-12-16) | Port | Suite |
|---|---|---|---|
| `forgejo` | `codeberg.org/forgejo/forgejo:17.0.3-rootless` (amd64, arm64) | 18110 | `forge_env` |
| `lts` | `codeberg.org/forgejo/forgejo:15.0.13-rootless` (amd64, arm64; the LTS runs to 2027-07-15) | 18111 | `forge_env` |
| `gitea` | `docker.io/gitea/gitea:1.27.3-rootless` (amd64, arm64) | 18112 | `forge_env` |
| `gitlab` | `docker.io/gitlab/gitlab-ce:19.6.3-ce.0` (amd64, arm64) | 18113 | `forge_gitlab_env` |

The compose project is `shale-forge-env`, the containers are `shale-forge-env-<forge>`, the volumes `shale-forge-env-<forge>-data` and `-conf` (GitLab: `-data`, `-conf`, `-logs`). Servers with a
newer version are a row change in `docs/spec/forges.md` (FRG-022) and a new digest here: `tests/forge_env_files.rs` checks that every image has one.

```sh
tests/forge-env/forge-env.sh up            # forgejo, lts and gitea: start, wait, make the tokens, seed (about 3 minutes the first time, with the pulls)
tests/forge-env/forge-env.sh up gitlab     # GitLab CE as well: about 5 GB of memory, several minutes to start; the script says so and stops when less is free
tests/forge-env/forge-env.sh status
tests/forge-env/forge-env.sh down          # stop (data and tokens stay)
tests/forge-env/forge-env.sh reset         # stop and delete the data and the tokens; the next `up` seeds again

cargo test -p shale-addon-forge --test env -- --ignored forge_env --test-threads=1          # the three small forges
cargo test -p shale-addon-forge --test env -- --ignored forge_gitlab_env --test-threads=1   # GitLab
```

`up`, `down` and `reset` take the machine-wide lock of the podman stacks (`tests/env-lock.sh`, DEV-034); `.forgejo/scripts/env-tests.sh run` holds it for the whole run and starts the stack for the
suites it was asked for (`forge_env`, `forge_gitlab_env`; one `up` for both). `SHALE_FORGE_ENV_COMPOSE="docker compose"` and `SHALE_FORGE_ENV_ENGINE=docker` select Docker; `SHALE_ENV_UP_TIMEOUT`
(seconds, default 900 and 2400 with GitLab) is the limit of the image pulls and the start; `SHALE_FORGE_ENV_GITLAB_WAIT` (default 1500) is how long GitLab may take to answer.
The ignored Rust cases themselves do not take the lock (the add-on crate has no access to the host's `env_lock`): start them with `env-tests.sh run`, or when no other checkout uses the stacks.

It runs rootless here and as root on the arm64 Debian runner (the images are the rootless images of the forges; nothing assumes a CPU or `sudo`, FRG-224).

## The tokens (FRG-225)

`up` makes the administrator `shale` (GitLab: `root`) and, for each forge, a **writer** (scope `all` / `api`) and a **reader** (`read:repository`, `read:issue`, `read:user`, `read:organization` /
`read_api`) with the server's own command (`podman exec ... admin user generate-access-token`; GitLab: `gitlab-rails runner gitlab-tokens.rb`). They go to `tests/forge-env/.work/tokens.env`
(mode 600, ignored by git, deleted by `reset`) as `FORGEJO_URL`, `FORGEJO_WRITER`, `FORGEJO_READER`, `LTS_*`, `GITEA_*` and `GITLAB_*`. They are never printed and never an argument of any
process: the seeder gets the writer on its standard input, the test's stand-in for the host hands it to `curl` on its standard input. The administrator's password is random and nobody knows it.
The tests read the file (`SHALE_FORGE_ENV_TOKENS` names another) and never touch Shale's own settings or keyring (DEV-047). A forge without tokens fails its tests with the `up` command to run.

## What is seeded (FRG-220, FRG-226)

`seed_forge.py` (Python 3, standard library only; `up` runs it as `python3 -I`, the token on stdin) makes five repositories on each forge. Its numbers come from a small generator of its own, so the
data is the same on every Python and every forge. The description of `shale/forge-lab` says `seeded` when the initial seed completes. A later `up gitlab` also adds the `lab-ci` fixture if it is missing.
A half-made initial seed is refused and `reset` starts over.

| Repository | What | Who uses it |
|---|---|---|
| `shale/forge-lab` | 150 issues (bodies 0.2 to 60 KB, every third one closed, 8 labels), 39 of them with comments (#10 and #20 with 35), the 4 hostile ones (#3 raw HTML, #4 vault links and a file link, #5 bidi and zero-width characters and a BEL, #6 a body of 60 KB), `needlewort` in the title of #42, 56 commits on `main` and 5 branches of one commit each (61), 5 pull requests, statuses (`lab/build`, `lab/lint`) on the newest 20 commits and `lab/pr` on the head of each pull request | the read cases; nothing changes it |
| `shale/sync-lab` | 30 issues (10 closed), 12 commits on `main`, 2 pull requests | the index sync; the case comments on #1 and #2 for its second run |
| `shale/write-lab` | 6 open issues, the 8 labels | the write cases; every run adds an issue, a pull request, comments |
| `shale-org/org-lab` | 55 labels of the repository, one label of the organisation (`org-wide`), 2 issues (more with every run of the write cases) | label paging and organisation labels |
| `shale/renamed-lab` | 3 issues; made as `renamed-before` and renamed | the redirect of a renamed repository |

On GitLab, `shale/forge-lab` also has a dedicated `lab-ci` branch with a pipeline and one manual job, `lab-check`. The job is visible through the API without a runner.

`seed_forge.py branch <kind> <address> <repository> <name>` makes a branch with one commit on top of `main` (the token on stdin): the write cases need a head that no pull request uses yet, and the
helper writes no branch. On the Gitea family a pull request takes the next number of the issues (the five are #151 to #155); GitLab numbers merge requests apart (1 to 5).

## The contract cases (FRG-221, FRG-222, FRG-227, FRG-229)

`crates/shale-addon-forge/tests/env.rs` runs the helper's engine in process (a manual executor and a controlled clock, no thread, no sleep) against each forge. The stand-in for the host
(`tests/common/mod.rs`) sends every `http/request` with `curl` and the account's token, the way the host does, counts the requests and adds the 510 ms of GitHub's median to the clock before each
one in the latency case. The module `forge_env` holds the cases for the three small forges, `forge_gitlab_env` the same for GitLab (`macro_rules! contract_tests`); both are `#[ignore]`.

The cases: the repositories, the account check, the list pages of issues in each state, pull requests and commits to the end, one issue, pull request and commit, 35 comments over the pages, the search, the hostile
items, the second read of a stale list (the Gitea family sends no `ETag`: one probe with `since`, no list again; GitLab answers 304), the empty runs view and `forge/run` (GitLab's pipelines with their jobs; Forgejo and Gitea have no runner here, so no run is faked and the jobs fall-back of Forgejo 15 is not run), the commit statuses, the head commit of each pull request, the index sync with its cursor
and a second run, the writes (comment, state, labels, reactions, an issue and a pull request with an unusual title, a draft pull request), a write without permission, a renamed repository and the browsing
script of ADR-0081 with the simulated delay. The four tests of the stand-in itself (`frg_221_the_stand_in_*`) need no stack.

**What the cases found** (they assert what the helper does today; when it changes, the case says which row to change):

- The Gitea family keeps the labels of an organisation apart (`GET /orgs/<org>/labels`; the repository's list does not hold them, measured on Forgejo 15, 17 and Gitea 1.27). The helper reads that list
  too, once, when a name is not among the repository's (FRG-193, #1520), so the case sets `org-wide` alone and with `label-01`, and a new issue of `shale-org/org-lab` carries both: the issues of that repository grow
  with every run (the other cases do not count them). GitLab lists a group's labels with the project's.
- The count of all requests of the browsing script is not the 20 of the measurements of ADR-0081: the helper fetches the comments of every commented item of a page (FRG-105), the measurement only the first
  eight. What FRG-222 asserts is what the person waits for, the requests one after another.

**GitLab was not started in the change that made the stack** (its seed and its cases were written from the helper's code and GitLab's documentation, and are unverified): the first `up gitlab` may find
what the other three did not. Where the answer of GitLab is not known the case says so in its doc comment (the old name of a renamed project).

## The live GitHub test (FRG-223)

`crates/shale-addon-forge/tests/github_live.rs` is the one test that calls a real forge, the private repository `rabalyn/shale-forge-api-lab`. It is `#[ignore]`, in no suite and in no workflow, and it needs a file with the token
(mode 600) named by `SHALE_FORGE_LIVE_TOKEN_FILE`; without the variable it says "not run" and passes:

```sh
SHALE_FORGE_LIVE_TOKEN_FILE=$HOME/.config/shale-test/github-lab.token cargo test -p shale-addon-forge --test github_live -- --ignored
```

It reads (the user, the repository, a page of issues, an item with comments, a hostile issue, the commits, their statuses, the runs) and in one case makes an issue "shale smoke test <time>", comments on it
and closes it. A guard in front of `curl` refuses before a request leaves anything but those requests in that repository (the checks of the guard are tests that need no token), follows no redirect and
stops at 60 requests. A fine-grained token for it needs, on that repository only, read access to issues, pull requests, contents, commit statuses and Actions, and write access to issues.

## In CI

Neither suite is in the tag CI or the weekly run: the runner has not been tried with them, and a red suite would hold up a release (#1522). A manual run of `ci.yml` can name either in `env_suites`.
A change of `crates/shale-addon-forge/`, `src/extension/forge*` or this folder makes `scripts/land.sh` run `forge_env`; GitLab is never
picked by a change. `tests/forge_env_files.rs` checks the files (pins, ports, tokens, seeder, the live test in no suite); `scripts/test-env-tests.sh` checks the suites of `env-tests.sh`.
