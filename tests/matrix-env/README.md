# Matrix test environment (DEV-177, #1349)

A real Synapse (SQLite, image pinned by tag and digest) with invented users, rooms and history, for the
guide videos (`docs/screenshots/RECORDING-PLAN.md`, domain 10) and the UI tests in the fence of `tests/ui-env`. It reaches no other server: no
federation, no key servers, no identity server, no statistics, no URL previews, registration closed. It stands alone (it does not use the mail
stack's OAuth server).

```
tests/matrix-env/matrix-env.sh up | down | reset | status | logs | token <user> | e2ee [matrix-seed] | responder [matrix-seed]
```

`up` makes a test CA and certificate (`setup-certs.sh`), the secrets and the configuration (folder `.work/`), starts Synapse and the pretend
sign-in provider, waits for both and seeds. A second `up` changes nothing; `reset` deletes the volume (the next `up` seeds again).
`up`, `down` and `reset` take the machine-wide lock of the podman stacks (`tests/env-lock.sh`, DEV-034). Needs podman-compose or docker compose,
openssl and curl on the host.

## Where it is

| | on the host | in the fence (`ui-env.sh`) |
|---|---|---|
| Matrix (TLS, one port) | `https://matrix.shale.test:18448` (`127.0.0.1:18448`) | `https://matrix.shale.test:18448` |
| the pretend sign-in provider | `http://matrix.shale.test:18480` (`127.0.0.1:18480`) | the same name and port |

Server name `shale.test`, users `@anna:shale.test`, `@tom:shale.test`, `@grace:shale.test`. The ports are published on `127.0.0.1` only. The name
`matrix.shale.test` is in the certificate, together with `shale.test`, `localhost` and `127.0.0.1`; on the host it is not in DNS (curl:
`--resolve matrix.shale.test:18448:127.0.0.1`, or an entry in `/etc/hosts`). `certs/ca.crt` is the CA (git-ignored; never trust it for anything
else); `certs/ca-bundle.crt` is the CA alone, a file for the fence (below).

## How Shale itself signs in

Shale never asks for a password. In **Add account** the person types the address `https://matrix.shale.test:18448` (not a user ID: the server
name `shale.test` has no `.well-known` of its own). This Synapse has no account service (no MAS), so Shale takes the older way, `m.login.sso`,
then `m.login.token` (CHAT-213): it opens Synapse's single sign-on address in the browser, Synapse sends the browser to the stack's one provider,
which lists the three users and asks for no password, and the browser ends at `http://127.0.0.1:<port>/?loginToken=...` on the computer, where Shale
listens (CHAT-211). The fence has no browser: Shale starts `xdg-open <address>` (`src/opener.rs`), and `pretend-browser.sh` is that program.

## The pretend sign-in provider (`seed/provider.py`)

A very small OAuth 2.0 provider in the standard library, run by the image's own Python as a second container that shares Synapse's network. Synapse is
configured with it as its one provider (`oidc_providers`, without the OpenID scope: Synapse reads the user from the userinfo endpoint, so no signed id
token is needed). `/authorize` lists the seeded users as links, `/token` and `/userinfo` answer Synapse. It knows one redirect address (this Synapse's),
the users of `seed/users.json` and one client secret from a file, and makes no request of its own. The pretend browser picks the user; nobody types a password.

## The pretend browser (`pretend-browser.sh`)

`curl` with a cookie jar, as a person's browser: follows the redirects, picks the account on the provider's page, presses the link of Synapse's
confirmation page if there is one (Synapse skips it: `sso.client_whitelist` has the loopback answer), and fetches Shale's loopback answer like a browser
so that Shale's listener gets it. It refuses every address that is not of the stack (host not in `SHALE_MATRIX_PRETEND_HOSTS`, default
`matrix.shale.test`, on the first address and on every redirect; userinfo in an address; schemes other than http and https). It prints nothing on success and
names only host and path in an error, never a query. Variables: `SHALE_MATRIX_PRETEND_USER` (default `anna`), `SHALE_MATRIX_PRETEND_CA`
(default `/certs/matrix/ca.crt`), `SHALE_MATRIX_PRETEND_LOCAL=1` (the stack's name is `127.0.0.1` of this computer: a run on the host).

**In the fence** (`ui-env.sh run --stacks matrix` does all of this): the stack is `shale-matrix-env`, service `synapse`, host name `matrix.shale.test`, CA
`tests/matrix-env/certs/ca.crt` (`/certs/matrix/ca.crt`), no forwarded port; the pretend browser is mounted as `/usr/local/bin/xdg-open:ro` (it
picks `anna`; `--env SHALE_MATRIX_PRETEND_USER=tom` picks another). **The add-on's helper does not see `SSL_CERT_FILE`** (`src/extension/chat/broker.rs` clears its
environment) and reads the system's bundle only, so the fence also mounts `certs/ca-bundle.crt` over `/etc/ssl/certs/ca-certificates.crt:ro` (the
image's bundle is a link on Arch: the engine mounts onto its target).

## What is seeded

Everything is English, invented, at the fictional Northfield University, dated back from `SHALE_MATRIX_STACK_NOW` (default `2026-11-16T08:30:00`
UTC, the clock the recordings freeze with `SHALE_FAKE_NOW`; set the variable before `up` for another day):

- **Anna Vogt** (the person who signs in), **Tom Berger**, **Grace Lindqvist**, with small generated avatars.
- A direct chat Anna and Tom (three unread messages from Tom).
- **Thesis Project**: replies, reactions, an edited message, Markdown and a code block, a picture, a file (`chapter-status.csv`), a thread, a
  message that mentions Anna and is unread, and it is Anna's favourite.
- **Campus Lunch** (two unread messages, no mention), and an invitation to **Open Day Planning** that Anna has not accepted.
- The end-to-end encrypted room **Supervisor Notes**, cross-signing, a key backup and a second device of Anna that can verify Shale's new device:
  `matrix-env.sh e2ee` and `matrix-env.sh responder` (below).

**Dates.** Synapse lets only an application service give an event a time (`?ts=`). So the stack registers one (`.work/secrets/appservice.yaml`, no
URL, it receives nothing) and the Python seeding acts as it: messages, edits, reactions and joins carry the dates of the story (a join is sent
as a state event: Synapse drops the date of the join call). The creation of a room, its maker's own join and the accounts
carry the real time of the seeding. What a **client** sends (the encrypted room, made with the real SDK) carries the real time too: show it with a
`SHALE_FAKE_NOW` later than the moment of `e2ee`, or not in the same clip as the dated rooms.

With the default clock one such row is left for Anna at the very top of each room: its maker "joined", dated the day of the seeding, above older
messages. (The invitations, the name and the topic do not reach her: members see only what came after their own join.) **For a clip, put the story
after the day of the seeding**: `SHALE_MATRIX_STACK_NOW` at least 7 days later, for example

    SHALE_MATRIX_STACK_NOW=$(date -u -d '+8 days' +%Y-%m-%dT08:30:00) tests/matrix-env/matrix-env.sh up

(after a `reset` when it was seeded before) and the same value as `SHALE_FAKE_NOW`. Then every row is in order, and what `e2ee` sends is older than
the frozen clock too. Synapse takes dates of the future (tried on 2026-12-16). Otherwise do not scroll to the top of a room in a picture.

## The encrypted room and the second device (DEV-178)

`matrix-env.sh e2ee <matrix-seed>` runs `matrix-seed seed-stack` with the values of this stack (`.work/matrix-env.env`, written by `up`, git-ignored:
`SHALE_MATRIX_TEST_LOGIN=password` and the test passwords of this stack, never anything of `~/.config`). `matrix-env.sh responder <matrix-seed>` runs
`verify-responder` as Anna's seeding device and stays until it has verified a new device of hers. Build the tool first
(`cargo build --manifest-path tools/matrix-seed/Cargo.toml`) or give its path in `SHALE_MATRIX_SEED_BIN`.

## For scripts

`matrix-env.sh token <user>` prints an access token of a seeded user (`anna`, `tom`, `grace`) and nothing else: a new device, made through
Synapse's own login with the password that `up` generated for that user (the users themselves were made with Synapse's registration shared secret), so
a seeding script needs no browser. **Rate limits are off** for everyone on this server (`rc_*` in `synapse/homeserver.yaml`).

## A second copy

`SHALE_MATRIX_ENV_PROJECT` (compose project and volume name, default `shale-matrix-env`; it must begin with `shale-matrix-`, because `reset` deletes the volume `<project>-data`), `SHALE_MATRIX_ENV_PORT` (TLS port, default `18448`),
`SHALE_MATRIX_ENV_PUBLIC_PORT` (the port of the public address when it is not the TLS port: a second listener inside the container; `443` for an address without a port, used by the memory
measurement; the provider's port is that plus 32 unless `SHALE_MATRIX_ENV_OIDC_PORT` says otherwise) and `SHALE_MATRIX_ENV_DIR` (an absolute folder for `certs/` and
`.work/`, default this folder) give a copy that shares no container, volume or file with the first. `down` and `reset` touch only the chosen project;
`reset` refuses a folder whose `.work/` has no `.shale-matrix-env` file (one it did not make itself). No compose container has a fixed name.

## Never contacted

Nothing here reaches the internet or the homelab: the container needs no outside address after the image is there, Synapse has no federation
resource and an empty list of federation domains, no trusted key servers, no identity server, no e-mail, no statistics, no URL previews.

## The first start (2026-12-16)

Done on the host: Synapse starts with TLS on its own listener; `up` seeds (dates, edits, reactions, uploads, the unread counts above, one mention, one
invitation); a second `up` changes nothing; `token` works for all three users; `status`; `pretend-browser.sh` with `SHALE_MATRIX_PRETEND_LOCAL=1` goes from
Synapse's sign-in address to the loopback answer; `down`. The server offers the sliding sync Shale uses (`org.matrix.simplified_msc3575`). The two
containers take about 160 MB of memory.

Still to look at:

1. In the fence: the bundle's mount lands on the target of the link, the add-on's helper trusts it, Shale signs in and syncs.
2. How Shale shows a room whose story lies after the day of the seeding ("Dates" above).
3. A second copy next to the first, and `reset` of one of them.
4. `matrix-env.sh e2ee` and `responder`, once `tools/matrix-seed` is built.

## A large copy (#1448)

`SHALE_MATRIX_ENV_DATA` (an absolute folder on disk for Synapse's data instead of the volume `<project>-data`; `reset` empties it when it holds this script's marker) goes with the project, port and folder above.
`matrix-env.sh bulk <matrix-seed> --plan FILE` runs `matrix-seed seed-bulk` with the stack's folders (the encrypted rooms of `scripts/perf-memory/seed/seed.py matrix`; run `e2ee` first).
