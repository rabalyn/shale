# CalDAV test environment

A local CalDAV server ([Radicale](https://radicale.org/)) behind TLS with a seeded user and
calendars, to test Shale's calendar code against a real server and to try it by hand (CALENV-001,
DEV-005). It listens on `127.0.0.1:15232` only. The credentials below are test values; the
certificate authority is made here and is for this environment only.

Needs `podman-compose` (or `docker compose`), `openssl` and `curl`. The images are pinned:
`docker.io/tomsquest/docker-radicale:3.5.4.0` and `alpine:3.24.2` (for seeding).

## Start and stop

```sh
tests/caldav-env/caldav-env.sh up       # certificates (first time), containers, seeded calendars
tests/caldav-env/caldav-env.sh status
tests/caldav-env/caldav-env.sh down     # stop (the calendars stay in the volume)
tests/caldav-env/caldav-env.sh reset    # stop and delete the calendars; the next `up` seeds them again
```

```sh
tests/caldav-env/caldav-env.sh change-event work "Server lunch" "Server lunch by others"
```

`change-event <calendar> <title> <new title>` (DEV-107) does what another CalDAV client does: the event of `work`, `private` or `moves` whose title is exactly `<title>` is given the new title on the server (a `PUT` with the ETag it just read), so a window that still shows the old version has a conflict (CAL-004). Titles hold letters, digits, space and `. : _ -` only. The UI test runner calls it for the `server` key of a scenario (DEV-105, DEV-106, `tests/ui/README.md`); its tests are `tests/caldav_env_files.rs` (a stand-in `curl`).

`SHALE_CALDAV_ENV_COMPOSE="docker compose"` selects Docker. The seeded events are dated relative
to the first `up` (a few days around today, so they are inside the window Shale loads, 4 months
back to 13 months ahead), and the certificate lasts a year: after a long time, `rm -r
tests/caldav-env/certs`, then `reset` and `up`.

**Two checkouts take turns.** The stacks have fixed names per machine, so everything that uses or changes them (the `up`, `down` and `reset` commands of the helper script, `.forgejo/scripts/env-tests.sh run`, and the ignored `cargo test` suites) takes one machine-wide lock (`${XDG_RUNTIME_DIR:-/tmp}/shale-env-stacks-<user>.lock`, DEV-034, #420); a second checkout (another worktree, or `scripts/land.sh`) waits for the first.

## The account and calendars

User name `shale`, password `shale-test-pw`. Server address `https://localhost:15232/` (Shale finds
the calendars by itself), or a calendar directly:

| Calendar | Address | Holds |
|---|---|---|
| Work | `https://localhost:15232/shale/work/` | Standup and Design review (single events), "Übergabe: Café & Größe" (non-ASCII title), "Call with reminder" (a `VALARM` 15 minutes before), "Company day" (all-day), "Weekly sync" (weekly, 6 times starting two weeks ago, one date skipped with `EXDATE`, one date moved and renamed with `RECURRENCE-ID`) |
| Private | `https://localhost:15232/shale/private/` | Doctor, Birthday (all-day) |
| Moves | `https://localhost:15232/shale/moves/` | empty: a target for moving events |

The data is in `seed/data/` (`.ics` files with day markers like `@+3@` that `seed/seed.sh`
turns into dates when it fills the volume).

A resource **without ETag** cannot be made: Radicale sends a version tag for everything. Shale's
no-tag path (CAL-016: fetch and compare before saving or deleting) is tested against it by passing
no tag. A server that really sends none would need a small proxy that strips the `ETag` header;
not built.

## Trust the certificate

Shale checks server certificates through `curl` with the operating system's trust store and has
no switch to skip that. The test CA is `tests/caldav-env/certs/ca.crt`. Either:

- start Shale with `SSL_CERT_FILE=$PWD/tests/caldav-env/certs/ca.crt shale` (or `cargo run`):
  that run trusts **only** this CA, so other HTTPS sites fail in that run; or
- add the CA to the system store for as long as you test (Arch: `sudo trust anchor --store
  tests/caldav-env/certs/ca.crt`, Debian/Ubuntu: copy it to `/usr/local/share/ca-certificates/`
  and run `sudo update-ca-certificates`) and remove it afterwards.

Then make a login with server `https://localhost:15232/`, user `shale` and password `shale-test-pw` (Settings, Add-ons, Logins),
add an account of the CalDAV add-on that names it (Settings, Calendars, Add a CalDAV account) and press Find calendars.

## The automated tests

```sh
tests/caldav-env/caldav-env.sh up
cargo build -p shale-addon-caldav        # the helper `shale-source-caldav` and its manifest (env-tests.sh does it for the suite)
cargo test -- --ignored addon_caldav::env_tests
```

The tests are in `src/addon_caldav/env_tests.rs`, `env_tests/store.rs` and `env_tests/drag.rs` (ignored by default, so `cargo test`
never needs containers). Each runs twice, `<case>::in_process` and, on Linux, `<case>::in_the_sandbox` (the real helper as a child
process with no network of its own, EXT-198), through the host's own connection service. At the add-on's level: discovery and loading
of the seeded calendars; create, edit and delete; changing and removing one date of a repeating event; a change made on the server
meanwhile (the save and the delete are refused, with and without a version); the changes since a token; a wrong login; and the https and
certificate rules (without the test CA the certificate is refused). At the calendar store's level, over the add-on: the views of the
loaded calendars, saving, moving between calendars and deleting, one date of a repeating event, the attendees of an event, the stop of a
sync, the drag and the undo (CAL-036 to CAL-040), the finding of the account's calendars, and a redirect to another host. They take
turns, give every event they make a unique UID starting with `caldav-env-` and remove what they made (also what a failed earlier run
left), so they can be run again at once; the seeded events are only read. The tests trust the CA through `http_curl::TEST_CA`, which
exists only in test builds. Use `SHALE_CALDAV_ENV_COMPOSE` as above for Docker.

## In CI

The `env-tests` job of `.forgejo/workflows/ci.yml` (DEV-011, CALENV-004, MAIL-093) runs both this
suite and the mail suite (`tests/mail-env/`) with `.forgejo/scripts/env-tests.sh run`: on pushes to
`main`, on pull requests that touch `src/calendar/`, `src/addon_caldav/`, `crates/shale-addon-caldav/`, `src/imap*`, `src/mail*`,
`src/smtp*` or `tests/{caldav,mail}-env/`, and weekly. It starts both stacks (and the TeX image build) at the same time, runs the ignored
suites at the same time, each with its own log (one test thread each, except the TeX compiles of `tex_env`, which run with four, `SHALE_ENV_TESTS_TEX_THREADS`; it fails if a suite ran no test) and always takes the stacks down.

The job runs in the `rust` container like the other jobs, so it needs a container engine **inside**
that container. It installs `podman` with apt and `podman-compose` 1.2.0 with pip (bookworm's 1.0.3 lacks
`network_mode: "service:…"`) and then asks `podman info`
(then `docker info`) and starts a small `alpine` container with it (an unprivileged job
container answers `info` but cannot unpack images). If neither works, the job prints `SKIPPED: this runner cannot run containers
…` and ends green: the real-server tests did not run. What the runner must offer for them to run:

- the job container must be allowed to run containers: for the runner's `container.options` in the
  `act_runner` configuration, `--privileged` (and a rootful or a user-namespace-capable Podman; the
  image storage inside the job container is thrown away after the run unless the runner offers a
  volume for it: the homelab runner's `cache/shale/containers` is mounted as `/var/lib/containers`,
  ADR-0022), **or**
- a Docker socket mounted into the job container (`container.valid_volumes` and
  `container.options: -v /var/run/docker.sock:/var/run/docker.sock`, then install `docker.io` and
  `docker-compose`) **and** host networking for the job container (`container.network: host`), because
  the stacks publish their ports on the host's `127.0.0.1` and the tests connect to them there; the
  repository's bind mounts then also need the same path on the host, which is why the first way is
  the supported one, **or**
- a runner without the container layer: a job with a label that runs on the host itself (a `host`
  label whose runner has Podman, `openssl`, `curl` and a Rust toolchain). Then change `runs-on` of
  `env-tests` to that label and drop the `container:`.

Inside the job container Podman stores images with the `vfs` driver (the job writes
`/etc/containers/storage.conf` before Podman first runs): its default `overlay` driver does not work on top of the job container's own overlayfs.

The job has not yet been confirmed on the homelab runner (it is only known to work where Podman
works, e.g. a developer machine: run `sh .forgejo/scripts/env-tests.sh run`).

## How it is built

- `compose.yaml`: `seed` (Alpine, once) copies `seed/data/` into the volume with the dates filled
  in, only when the volume is empty; `radicale` serves it.
- `radicale/config`: TLS from `certs/`, `htpasswd` authentication with the plain test password in
  `radicale/users`, owner-only rights (the user sees only `/shale/`), no web interface.
- `setup-certs.sh`: a CA and a server certificate for `localhost` / `127.0.0.1` into `certs/`
  (git-ignored).

## A second copy (the large seeding, #1448)

`SHALE_CALDAV_ENV_PROJECT` (default `shale-caldav-env`, must begin with `shale-caldav-`), `SHALE_CALDAV_ENV_PORT` (published on 127.0.0.1, default 15232) and `SHALE_CALDAV_ENV_DATA` (an absolute folder on disk for
`/data` instead of the volume) give a copy of its own; `scripts/perf-memory/seed/seed.py calendar` fills the folder (the stack's seed leaves a folder that has `collection-root/shale` alone). Seed first, then `up`: Radicale takes the folder over.
