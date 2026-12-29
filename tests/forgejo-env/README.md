# Forgejo test environment

A real Forgejo (SQLite) in one container, for the server path of the sync wizard (SYNC-066, rabalyn/shale#469).
It listens on `127.0.0.1:13000` (web and API, plain http), `127.0.0.1:13443` (the same over HTTPS, see below) and `127.0.0.1:13022` (Forgejo's built-in SSH server, SYNC-081) only, has
no registration and no mail, Actions enabled (no runner unless a test starts one, see below), and one seeded administrator: user `shale`, password `shale-forgejo-test-1` (a test account of a throw-away server). The tests make
their own access tokens through the API (`POST /api/v1/users/shale/tokens`).

```sh
tests/forgejo-env/forgejo-env.sh up      # start, wait, make the administrator
cargo test -- --ignored forgejo_env      # the suite (one test thread is enough)
tests/forgejo-env/forgejo-env.sh reset   # stop and delete the data
```

What the suite checks (`src/gitsync/wizard/forgejo_env_tests.rs`, fixtures in `src/git/host/forgejo_fixture_tests.rs`):

- the API calls of the wizard: who the token belongs to, create a private repository, list, the clash of a second create,
  a wrong token;
- a real `git` syncs a vault with it, and git gets the token through **Shale's askpass helper** (the Shale executable
  with `SHALE_GIT_ASKPASS=1`, SYNC-054) from a pretend `secret-tool` (`tests/askpass/secret-tool`, a few lines of shell
  that keep secrets in a folder), as it would from a desktop's keyring;
- the words for a wrong token, a repository that is not there and no server;
- SSH (SYNC-081, SYNC-083): the test makes keys with `ssh-keygen` in a temporary folder and registers them through
  `POST /api/v1/user/keys`; a key without a passphrase syncs a vault; a key with a passphrase syncs when it is in an
  `ssh-agent` the test starts on a socket of its own (`ssh-add` gets the passphrase from a throw-away `SSH_ASKPASS`
  script, in the test only); without it the failure is told as "locked" or "no agent". The clone address is
  `ssh://git@127.0.0.1:13022/<owner>/<repo>.git` and the tests trust the host in a `known_hosts` file of their own.

- the publish of a vault as a Hugo site (SITE-062 to SITE-075, `src/site_export/publish/env_tests.rs`): with a token and
  over SSH one parentless snapshot replaces the last one (an unpublished note is in no commit of the server), a wrong token or a
  missing repository changes nothing and is told in plain words, a branch of another vault is taken over only when confirmed, and
  media go to the server's LFS store (`LFS_START_SERVER` in `compose.yaml`) once.

- the Forgejo Actions workflow of the server recipe in the user guide (SITE-049, #665, `src/site_export/publish/recipe_env_tests.rs`): the
  test starts a runner (`forgejo-env.sh runner-up <folder>`, `runner.yaml`, an image of `runner/Containerfile`: the official runner on Debian
  with Node.js, git, git-lfs and curl; its `docker` label is a `host` label, so the jobs run in the runner's container and no nested containers
  are needed; it registers with a token from the administrator's API and has the folder as `/srv/www`), pushes the note's own workflow to a
  second repository, publishes a vault with a song to the first, presses *Run workflow* through the API and checks the folder the workflow
  built: the page, the LFS file itself (not its pointer), the Pagefind index, the atomic swap, and that a press with nothing new builds nothing.
  The first run builds the image (a few minutes), and the workflow downloads Hugo and Pagefind from GitHub, as it would on a server.
  `forgejo-env.sh job-log <owner/repo>` prints the jobs' log (needs `zstd`); the test prints it when a run fails.

**HTTPS with the stack's own CA** (DEV-170, #1034): SYNC-004 allows plain `http://` for localhost only, so a wizard scenario of the UI tests
(`tests/ui/sync.conf`), which reaches the stack as `forgejo`, needs HTTPS. `up` runs `setup-certs.sh` (the recipe of the mail and CalDAV stacks: a
throw-away CA and a certificate for `localhost`, `forgejo` and `127.0.0.1` into `tests/forgejo-env/certs/`, git-ignored, never committed;
delete the folder when you are done) and starts a second container, `tls` (`httpd`, `httpd-tls.conf`), in Forgejo's network namespace: it
answers HTTPS on `3443` (`127.0.0.1:13443` on the host, `forgejo:3443` in the fence) and hands everything to Forgejo's plain port. The plain
`13000` stays, so the `forgejo_env` suite, the publish tests and the runner below need no change. The fence mounts `certs/ca.crt` at
`/certs/forgejo/ca.crt`; a scenario trusts it with `env = SSL_CERT_FILE=/certs/forgejo/ca.crt GIT_SSL_CAINFO=/certs/forgejo/ca.crt` (curl and git). Never trust this CA for anything else.

**`add-key`** (DEV-170): `forgejo-env.sh add-key` registers the public key that a window of the UI tests made, for the account `shale`
(what a person does on the server's "SSH keys" page). It takes nothing from its command line: it reads
`$SHALE_UI_SERVER_DIR/home/.ssh/shale_*.pub` (the runner sets the variable for a command a scenario prepared with
`server = <name> forgejo add-key`; the scenario's `env = HOME=/server/home` puts the wizard's key there) and sends the one `ssh-ed25519` line
without its comment. A different shape is exit 2; no key, or a server that refuses it, is exit 1. `tests/forgejo_env_files.rs` tests it with a stand-in `curl`.

**The seeded repository** (DEV-109, #962): `up` also makes the private repository `shale/ui-sync` with two commits on `main`
(`Alpha.md`, "A note on the server", then `Second.md`, "A second note on the server") through the API, so the UI tests
(`tests/ui/`) and a test that wants a server with notes in it have one; `reset` followed by `up` restores it. A second `up` leaves it alone.

The tests find the Shale executable that cargo built (`target/debug/shale`; `SHALE_ENV_TESTS_BIN` names another).
The container image is `codeberg.org/forgejo/forgejo:11.0.16-rootless`, pinned. With Docker the compose command is
`SHALE_FORGEJO_ENV_COMPOSE="docker compose"`. `up`, `down` and `reset` take the machine-wide lock of the podman stacks
(`tests/env-lock.sh`, DEV-034).

In CI the `env-tests` job runs it with the other suites (`.forgejo/scripts/env-tests.sh`).

## The suite's HTTPS copy (`forgejo_env_https_…`)

`SHALE_FORGEJO_ENV_HTTPS` (`yes` or `no`, default `no`; another value is exit 2) makes the TLS front the server's own address: `ROOT_URL` is `https://127.0.0.1:<TLS port>/`, so the file addresses of Git LFS
are HTTPS too and a remote over `https://` works as with a public server. Without it nothing changes. `.forgejo/scripts/env-tests.sh run` starts both copies for `forgejo_env`, the plain one (port 13000)
and then project `shale-forgejo-https` (port 15000, SSH 15022, HTTPS 15443), and takes both down. By hand:

```sh
SHALE_FORGEJO_ENV_PROJECT=shale-forgejo-https SHALE_FORGEJO_ENV_PORT=15000 SHALE_FORGEJO_ENV_HTTPS=yes tests/forgejo-env/forgejo-env.sh up
```

The tests trust the stack's CA only by git's `http.sslCAInfo` in a global configuration of their own; their own API calls use the plain port 15000. They check a vault's media up and down with a token,
a publish with media, a wrong token, a certificate that is not trusted and `http.sslVerify=false` (both refused).

## A second copy (the large seeding, #1448)

`SHALE_FORGEJO_ENV_PROJECT` (default `shale-forgejo-env`, must begin with `shale-forgejo-`) and `SHALE_FORGEJO_ENV_PORT` (the plain port, default 13000; SSH is that +22, HTTPS +443) give a copy of its own with its own volumes
(the clone links it prints use its port); `scripts/perf-memory/seed/seed.py forgejo` makes repositories and issues in it through the API. The runner (`runner-up`) is for the normal stack only.

`SHALE_FORGEJO_ENV_LOG_LEVEL` (`Trace`, `Debug`, `Info`, `Warn` or `Error`; default `Warn`, as always) sets Forgejo's log level. The router writes its `completed GET /api/v1/…` lines at `Info`, so the memory measurement
sets `Info` for its copy: that log is the proof that the forge add-on asked the server (`scripts/perf-memory/syncwatch.py`).
