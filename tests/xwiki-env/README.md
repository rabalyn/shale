# XWiki test environment

A throwaway, stock **XWiki Standard 17.10.15** (the current LTS, DEV-098) with PostgreSQL 17, run with
podman-compose, to test Shale's XWiki export (#869, `docs/xwiki-evaluation.md`) against a real server and
to try it by hand. It has **no extension** beyond what the official image ships, because the office's XWiki
may not get any. It listens on `127.0.0.1:18080` only, nothing leaves this computer, and all its pages are made up.

The image `xwiki:17.10.15-postgres-tomcat` is the one the Docker tag `lts-postgres-tomcat` pointed to on
2026-12-01 (checked at Docker Hub: both tags had the digest `sha256:6083d482…`). Move the pin in
`compose.yaml` and in `xwiki-env.sh` (`IMAGE`) when the office's version is known (#864).

Needs `podman-compose` (or `docker compose`), `curl` and `sed`. The first `up` pulls the images
(about 1.5 GB) and XWiki builds its database, which takes 2 to 5 minutes; later ones take about 1 minute.

**It is heavy**: XWiki's JVM (heap 1 GB), its embedded Solr and PostgreSQL together take about 2 GB of
memory. Never run it beside a full `cargo test` or a clippy build on a small machine, and never two copies of it.

## Start and stop

```sh
tests/xwiki-env/xwiki-env.sh up       # write .work/xwiki.cfg, start, wait for /rest/, seed the pages
tests/xwiki-env/xwiki-env.sh status
tests/xwiki-env/xwiki-env.sh down     # stop (the data stays in the volumes)
tests/xwiki-env/xwiki-env.sh reset    # stop and delete the data and .work/; the next `up` starts fresh
cargo test -- --ignored xwiki_env --test-threads=1
```

`SHALE_XWIKI_ENV_COMPOSE="docker compose"` selects Docker. `SHALE_XWIKI_ENV_WAIT` (seconds, default 600) is how
long `up` waits for XWiki's own start-up; `SHALE_ENV_UP_TIMEOUT` (default 180) limits the start of the containers
(DEV-095).

**Two checkouts take turns.** `up`, `down` and `reset`, `.forgejo/scripts/env-tests.sh run` and the ignored
`cargo test` suite take the machine-wide lock of the podman stacks
(`${XDG_RUNTIME_DIR:-/tmp}/shale-env-stacks-<user>.lock`, DEV-034); a second checkout waits for the first.

## The account

User `superadmin`, password `shale-xwiki-env-admin-1`: a test account of a throw-away server that listens on
`127.0.0.1` only. XWiki's built-in administrator is switched on by one line of `xwiki.cfg`
(`xwiki.superadminpassword`), which `up` writes into `.work/xwiki.cfg` (the image's own file plus that line, ignored
by git). The image copies a `xwiki.cfg` that it finds in its data folder over the stock one at every start, so the
file is bind-mounted there. HTTP Basic over plain `http` works because the server is on this computer (the
HTTP client of Shale allows `http://` for localhost only, SEC-001).

## What is in it

The space `ShaleEnvSeed`: a home page (`ShaleEnvSeed.WebHome`) with one attachment (`seed-note.txt`), and the
nested pages `ShaleEnvSeed.Handbook` and `ShaleEnvSeed.Handbook.Printers` (XWiki 2.1 syntax, a link between
them). The tests of the export make their own spaces and leave the seed alone.
