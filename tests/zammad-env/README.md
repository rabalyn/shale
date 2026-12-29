# Zammad test environment

A throwaway **Zammad 7.2.2** (the official [zammad-docker-compose](https://github.com/zammad/zammad-docker-compose)
at a pinned commit, run with podman-compose) with fictional, German IT-support tickets, to test Shale's
Zammad add-on against a real server and to try it by hand (ZAM-088, ADR-0054 section 8, DEV-005).
It listens on `127.0.0.1:18095` only. Everything in it is made up; nothing leaves this computer.

It is the dev setup of the owner's `zammad-export` project (MIT: the copied files keep its notice,
`LICENSE-zammad-export`), extended with the cases of the Shale tests.

Needs `podman-compose` (or `docker compose`), `python3` with PyYAML (podman-compose brings it), `git` and
`curl`. The first `up` clones the compose project and pulls the images, about 5 minutes; later ones take
about 2. The images are pinned: `ghcr.io/zammad/zammad:7.2.2-0000`, `elasticsearch:9.5.5`,
`axllent/mailpit:v1.31.4` and what the compose commit names for Postgres, Redis and Memcached.

**It is heavy**: Zammad, Elasticsearch (heap 512 MB), Postgres, Redis and Memcached together take
about 4 GB of memory. Never run it beside a full `cargo test` or a clippy build on a small machine, and
never two copies of it.

## Start and stop

```sh
tests/zammad-env/zammad-env.sh up       # clone (first time), start, seed, make the tokens
tests/zammad-env/zammad-env.sh status
tests/zammad-env/zammad-env.sh down     # stop (data and tokens stay)
tests/zammad-env/zammad-env.sh reset    # stop and delete the data and the tokens; the next `up` seeds again
cargo build -p shale-addon-zammad     # the helper shale-source-zammad and its manifest (the suite needs them; env-tests.sh builds them)
cargo test -- --ignored zammad::env_tests --test-threads=1
```

The suite is the host's half of the add-on's tests (`src/addon_zammad/env_tests.rs`, EXT-109): every case runs twice against this stack, first with the add-on **in process**, then (Linux) with the **real helper as a child process in the sandbox**, found in `target/<profile>` as a shipped helper of a development build. A missing helper is a failure that names the build command, not a skip.

`SHALE_ZAMMAD_ENV_COMPOSE="docker compose"` and `SHALE_ZAMMAD_ENV_ENGINE=docker` select Docker.
`SHALE_ZAMMAD_ENV_INIT_WAIT=<seconds>` is how long `up` waits for `zammad-init` (default 2400, for a slow ARM64 runner); a failed init stops it at once, and either way it prints the last 40 lines of the init log.
The seeded tickets are dated relative to the first `up` (over the last 14 months), so after a long time
`reset` and `up` again.

**Two checkouts take turns.** `up`, `down` and `reset`, `.forgejo/scripts/env-tests.sh run` and the ignored
`cargo test` suite take the machine-wide lock of the podman stacks
(`${XDG_RUNTIME_DIR:-/tmp}/shale-env-stacks-<user>.lock`, DEV-034); a second checkout waits for the first.

## The tokens (ZAM-090)

`up` makes four API tokens and writes them to `tests/zammad-env/.work/tokens.env` (mode 600, ignored by
git, never printed): they belong to this stack and are deleted with it by `reset`. They are not
the user's settings or keyring: the tests read the file and never touch Shale's own configuration (DEV-047).

| Name | Whose | Permission | For |
|---|---|---|---|
| `AGENT_TOKEN` | Julia Agent | `ticket.agent` only, like a real personal token | the client under test |
| `NOAGENT_TOKEN` | Julia Agent | `user_preferences.access_token` only | "the token lacks `ticket.agent`" |
| `CUSTOMER_TOKEN` | Max Mustermann (customer) | `ticket.customer` | a customer is not an agent |
| `ADMIN_TOKEN` | the admin | `admin` and `ticket.agent` | seeding, and the tests that change or delete a ticket |

The web interface has no known password (the admin gets a random one, the seeded users none): use the
tokens, or set a password with `podman exec shale-zammad-env_zammad-railsserver_1 bundle exec rails r
'User.find_by(email: "admin@example.com").update!(password: "...")'`.

## What is seeded

- groups `1st Level`, `2nd Level`, `Netzwerk`; three organisations (`Kunde GmbH`,
  `Stadtwerke Musterstadt`, `Beispiel AG`); six customers with a department (a standard field) and an
  **org user number** (`org_user_number`, made with the object manager; a custom attribute may not end
  in `_id`)
- two agents: **Julia Agent** (`j.agent@example.com`, groups 1st and 2nd Level, not `Netzwerk`) and
  **Paul Netz** (`Netzwerk`, 2nd Level)
- 22 tickets: HTML mails with signatures and signature logos (inline images), phone numbers, an IBAN, quoted
  replies, agent replies, internal notes, tags, log, PDF and conf attachments, dates spread over about 14 months

The cases of the tests:

| Case | Seed |
|---|---|
| reopened old ticket | `Wiederkehrender Druckerfehler im Lager`: closed 9 months ago, a new internal note now, state open |
| merge | `Drucker PRN01 druckt leere Seiten (Doppelmeldung)` is merged into `Drucker im 2. OG druckt nur leere Seiten` |
| a big attachment | `Festplatte fileserver01 zu 95% voll` has a 1.2 MB CSV (the tests use a 1 MB cap) |
| a picture between two paragraphs (ZAM-058) | `Neuer Mitarbeiter: Zugänge einrichten`: the first mail has a pasted PNG between its two paragraphs (Zammad turns the `data:` image into an inline attachment) |
| a ticket the token may not read | the `Netzwerk` tickets are not Julia's |
| a token without `ticket.agent`, and a customer | `NOAGENT_TOKEN`, `CUSTOMER_TOKEN` |

The tests that change the server (a changed ticket, a deleted one) make their own scratch ticket and delete it
again, so the seed stays as it is. The throttling proxy of the `429` test is a small TCP forwarder in the test
itself.

## In CI

`.forgejo/scripts/env-tests.sh` names the suite `zammad::env_tests` for a change of `src/addon_zammad/`, `crates/shale-addon-zammad/` or
`tests/zammad-env/` (`land.sh`), and the tag CI and the weekly run run it with the others (DEV-011, #855: the stack came up in 188 s on the Forgejo arm64 runner and the 22 tests passed). The stack needs memory and
a container engine inside the job container, like the other stacks (`tests/caldav-env/README.md`, "In CI").

## A second copy (the large seeding, #1448)

`SHALE_ZAMMAD_ENV_PROJECT` (default `shale-zammad-env`, must begin with `shale-zammad-`), `SHALE_ZAMMAD_ENV_PORT` (default 18095) and `SHALE_ZAMMAD_ENV_DIR` (an absolute folder for `.work/`: the tokens and the clone of the compose project)
give a copy of its own with its own volumes (never two copies at once beside a build: about 4 GB each). The first `up` of a copy clones the compose project again unless `.work/upstream` is copied over.
`scripts/perf-memory/seed/seed.py zammad` adds tickets up to a total through the API with that copy's admin token.
