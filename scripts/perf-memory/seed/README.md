# The large seeding of the memory measurement (#1448, part C)

One command per kind of account, the same shape for all: `seed.py <kind> --size <size> --dir <folder> [...]`. The sizes are in `sizes.toml` (the numbers the owner
approved, plus `tiny` for the harness's dry run). Standard library only, Python 3.11 or newer. Spec rows DEV-190 to DEV-200
(`docs/spec/engineering.md`), tests: `bash scripts/test-perf-memory-seed.sh` (started by `tests/release_scripts.rs`; no container, no cargo, no
Shale: small invented data and stand-in servers on 127.0.0.1).

```
seed.py mail      --size large --dir /var/tmp/shale-mem/mail-large --project shale-mail-mem-large --port 11100 --now 2026-12-01
seed.py calendar  --size large --dir /var/tmp/shale-mem/cal-large  --project shale-caldav-mem-large --port 15300 --now 2026-12-01
seed.py matrix    --size large --dir /var/tmp/shale-mem/matrix-large --project shale-matrix-mem-large --port 19448      # --dir: SHALE_MATRIX_ENV_DIR of the copy, after `up` and `e2ee`
seed.py zammad    --size large --dir /var/tmp/shale-mem/zammad-large --project shale-zammad-mem-large --port 19095      # --dir: SHALE_ZAMMAD_ENV_DIR of the copy, after `up`
seed.py forgejo   --size large --dir /var/tmp/shale-mem/forgejo-large --project shale-forgejo-mem-large --port 14000
seed.py mastodon  --size large --dir /var/tmp/shale-mem/feeds-large  --project shale-feeds-mem-large --port 19444 --now 2026-12-01   # --dir: SHALE_FEEDS_ENV_DIR of the copy
seed.py dokuwiki  --size large --dir /var/tmp/shale-mem/doku-large --now 2026-12-01            # a folder to import, no server
seed.py xwiki     --size large --dir /var/tmp/shale-mem/xwiki-large                           # a vault to push, no server
```

Common options: `--count N` (replaces the main number: messages, events, tickets, issues, pages, posts), `--seed N` (default 1448), `--workers N` (bounded),
`--limit N` (make at most N new items in this run, then exit 3: for a time-boxed run and for the tests), `--url` (the address when it is not
`https://127.0.0.1:<port>`; still this computer). `--now` is the reference date: **there is no default**, so "now" is never hidden in the data (mail,
calendar, dokuwiki and mastodon need it).

**What a run does** (all kinds): standard error has progress (`seed: mail: 12000 of 50000`); the last line of standard output is one JSON line with `kind`, `size`,
`expected`, `counts` (asked of the server, or counted on disk, never assumed), `complete`, `seconds`, `bytes_on_disk`, `dir` and kind specific extras. Exit status 0 done, 1 failed
(the reason on standard error), 2 refused, 3 stopped by `--limit` with data missing, 130 interrupted. **The same seed and `--now` give the same data**
(each item comes from its own generator, `common.item_rng`, so what was made before does not matter). **Run the same command again to go on**: files are written whole or not at all
(a half-written `.tmp-` file of a killed run is removed), a server is asked what it holds and only the missing numbers are made.

## What is refused (DEV-192)

The folder (not `/tmp`, `/dev/shm`, `/run`: they are memory, except a drive the desktop mounted below `/run/media/<user>/<drive>`; not the home folder or a dot folder of it, so never `~/.config/shale-test`, the homelab stack's values; not a name with
`shale-test`; not a non-empty folder that has no marker `.shale-memory-seed` of ours; not a folder whose marker has other kind, seed, `--now` or counts), the compose project
(`shale-<stack>-mem-<name>`: never `shale-mail-env` and the like), the port (never the normal stack's: 18448, 18095, 13000, 19443, 10993, 15232) and the address (127.0.0.1, `localhost` or
`::1` only, an explicit port, no user, path or query). Nothing is written before the refusal.

## The kinds

| Kind | What is made | Counted by | `--dir` |
|---|---|---|---|
| `mail` | maildir files for the stack's Dovecot (`alice@shale.test`, layout `fs`), mean about 16 KB (most short, one in five HTML, a few with a base64 attachment of 40 to 400 KB), threads (In-Reply-To), INBOX, Sent, Work, Work/Projects, Archive, Newsletters, Trash, Junk, flags (S, F, R, some unseen in `new/`), received date = file time, spread over the 3 years before `--now` (Shale fetches `window_years = 3`, `src/mail/imap_sync.rs`: SINCE the same day 3 years back), none older | the files, per folder; `in_window` | the folder; `vmail/` below it is what the stack mounts |
| `calendar` | `.ics` files in Radicale's tree, 4 calendars `cal-01..04` of the account `shale`, about one in seven a series (daily, weekly, monthly; some began before the window) | the files; `in_window` | the folder, mounted as `/data` |
| `matrix` | rooms `Mem Room NNNN` (anna's, tom and grace join), messages by the three; **half of the rooms are end-to-end encrypted** (odd numbers) | rooms of anna named so, events per room (plain and encrypted) | the stack's `SHALE_MATRIX_ENV_DIR` |
| `zammad` | tickets `Mem NNNNN ...` with 1 to 4 articles, 70 % closed, 12 invented customers | the tickets and the articles of ours, from the API | the stack's `SHALE_ZAMMAD_ENV_DIR` (`.work/tokens.env`) |
| `forgejo` | repositories `mem-repo-NN` and issues `Mem NNNNN ...` (a third with a comment, a fifth closed) of the account `shale` | repositories and issues from the API | a folder of ours (marker only) |
| `mastodon` | posts of tom, grace and harbourpost (whom anna follows) with `(post N)` in the text, every third with a picture | the authors' statuses; `home_timeline_seen` is anna's own view, extra | the stack's `SHALE_FEEDS_ENV_DIR` |
| `dokuwiki` | `data/pages`, `data/media`, `data/meta/*.changes`, `conf/local.php` as `crates/shale-addon-dokuwiki/src/source.rs` reads them, `area_NN:section_NN:page` ids, media = pages / 20 | the `.txt` files | the folder to import |
| `xwiki` | a vault: notes in `Section NN/Part N/`, `Media/`, `.shale/settings.json` with the sink `xwiki`/`push` (no password) | the `.md` files | the vault is `<dir>/vault` |

How **calendar events are counted, as the code counts them**: Shale asks each calendar for the window (`crates/shale-addon-caldav/src/sync.rs`: 120 days back to 400 ahead) with
one `calendar-query` REPORT and every resource the server returns is one event; a series is one resource, whatever its occurrences. So `events` is the number of files, each has an
occurrence in the window (checked from the file by `occurrence_in_window`), and the first 10 days at each end are left out so the hour of the day does not matter.

## Copies of the stacks of their own (DEV-196)

A seeded stack never replaces or fills a normal test stack or the guide videos' data. What each stack lets you change (the defaults are unchanged):

| Stack | Variables | Added by this change |
|---|---|---|
| mail | `SHALE_MAIL_ENV_PROJECT`, `_PORT_OFFSET` (added to every published port), `_DATA` (absolute folder for `/srv/vmail`) | all three |
| caldav | `SHALE_CALDAV_ENV_PROJECT`, `_PORT`, `_DATA` (absolute folder for `/data`) | all three |
| matrix | `SHALE_MATRIX_ENV_PROJECT`, `_PORT`, `_DIR` (already there), `_DATA` (absolute folder for Synapse's data) | `_DATA` and the verb `bulk` |
| zammad | `SHALE_ZAMMAD_ENV_PROJECT`, `_PORT`, `_DIR` (`.work/`) | all three; the first `up` of a copy clones the compose project again (a download), unless `.work/upstream` is copied over |
| forgejo | `SHALE_FORGEJO_ENV_PROJECT`, `_PORT` (SSH is +22, TLS +443) | both |
| feeds (GoToSocial) | `SHALE_FEEDS_ENV_PROJECT`, `_PORT`, `_DIR` | none, it had them |

`mail` and `calendar` write `<dir>/stack.env` with the three variables to start the copy: `set -a; . <dir>/stack.env; set +a; tests/mail-env/mail-env.sh up`. Their folders
are written open (files 0666, folders 0777) because Dovecot and Radicale run as another user inside the container: a rootless container maps the host user to root and `uid 1000` to a
sub-uid, which cannot read a 0600 file. **Seed first, then `up`**: Radicale's start chowns `/data`, after which this user cannot add files (a run that then needs to write fails with a clear
reason; `podman unshare rm -rf <dir>` removes such a folder). The stack's own seed service leaves a folder alone that has `.seeded` (mail) or `collection-root/shale` (calendar), which the seeding writes first.
`ui-env.sh` finds a stack by the fixed project label (`stack_info`), so **a copy needs a project override there** (not changed: another lane owns that file).
Data on disk: only mail, calendar and Matrix (the bind folder) are outside podman's own storage; zammad, forgejo and the feeds stack keep their data in volumes of the project (podman's storage,
below the home folder: say if that is a problem for the 50 GB rule).

## Matrix: the encrypted half, and the keys (DEV-199)

Unencrypted rooms are made through the client API with `matrix-env.sh token <user>` (a new device of the user; never written or printed). The encrypted rooms need a real client:
`tools/matrix-seed seed-bulk --plan <file>` (new, `tools/matrix-seed/src/bulk.rs`, **not compiled here: rustfmt only**) reads a plan that `k_matrix.py` writes (which rooms, how many messages, how many
the server already has), creates the missing rooms (anna creates, tom joins; found again by name) and sends the missing messages, a few rooms at a time, tom sending every third. It reuses the
sessions of `seed-stack`, so run `matrix-env.sh e2ee <matrix-seed>` once for the copy first, and give the binary in `SHALE_MATRIX_SEED_BIN`. It waits for the key backup of anna to reach a steady state
at the end.

How Shale gets the keys in the fence: a new device has none. Anna's seeding device holds the room keys (her own, and tom's, which reach it through the sync) and `seed-stack` turned the key backup and the
recovery on, so a new device of anna can (a) be verified by the other device, `matrix-env.sh responder` (the path of the guide video: it runs `verify-responder` until one new device is verified), or (b) restore the
backup with the recovery key (`<SHALE_MATRIX_ENV_DIR>/.work/seed-config/matrix-recovery-alice.key`, mode 0600) if Shale's screen takes it. **Neither was tried.** If the keys do not arrive, the encrypted rooms are listed but
their messages show as undecryptable: the measurement would then miss the decrypted text of half of the rooms and read lower than a real account. Tom sends only every third message so that most keys are anna's own.
The encrypted messages are invented sentences of about the same spread of lengths as the unencrypted ones (mean about 200 characters).

## Mastodon: dates and Shale's index (DEV-199)

GoToSocial 0.22.6 backdates a status whose `scheduled_at` lies in the past (`instance-allow-backdating-statuses`, set in `tests/feeds-env/compose.yaml`; documented in its swagger, **never run**), and a status id (a ULID)
follows that date, so the home timeline is by date. The posts are dated over `--days` (default 300) before `--now`. Shale's post index (`src/social/post_index.rs`) keeps 10,000 posts per account and drops posts older than
`KEEP_DAYS = 365` days: a measurement run more than 65 days after `--now` would lose the oldest, so the harness must run soon after the seeding (or seed again with a later `--now`). If the first answer shows that the server did NOT backdate (the created date is the time of the request),
the seeding stops and says so; `--no-backdate` then seeds without past dates: all posts carry the time of the seeding, nothing is pruned by age, only by the 10,000 limit (the largest size is exactly that, so the last posts of a
second run on the same account would push the oldest out). `--now` must be 10 minutes or more in the past of this computer's clock (a later one makes scheduled statuses). Pictures: 6 base pictures of 960 x 600 with a band of random noise, 120 to 700 KB each, all different (the server limit is 10 MiB); **they load in Shale only inside the fence**
(`ui-env.sh` gives the stack a public-looking subnet, `tests/feeds-env/README.md`). Assumed, not verified: the front's certificate has `127.0.0.1` among its names (the Host header `127.0.0.1` is answered by the Mastodon side), `feeds-env.sh token` is usable without the lock, and the author statuses list
accepts `exclude_replies` and `exclude_reblogs`.

## How an account of each kind gets into Shale in the fence (what the existing scenarios do)

`tests/ui-env/ui-env.sh run --stacks "<stacks>" --vault DIR --config FILE --secrets FILE -- ...` (README of `tests/ui-env`): `--config` is the settings file of the profile, `--secrets` the lines
`application|server|user|value` for the pretend keyring, `--mount` makes a folder visible. Per kind:
- **mail**: `tests/ui/mail.conf` types the account into the dialog (`dovecot`, port 31993, `alice@shale.test`, the stack's test password); a settings file has `[[mail_accounts]]` (`tests/ui/fixtures/config/mail-oauth.toml`) and the password is a secrets line. `SSL_CERT_FILE=/certs/mail/ca.crt`.
- **calendar**: `tests/ui/caldav.conf`: Settings, Calendars, `https://radicale:5232/`, user `shale`, "Find calendars", "Add selected calendars"; `SSL_CERT_FILE=/certs/caldav/ca.crt`.
- **matrix**: "Add account" with the address `https://matrix.shale.test:<port>`, the stack mounts a pretend `xdg-open` and the CA bundle (`ui-env.sh run --stacks matrix`, `tests/matrix-env/README.md`); then the keys, above.
- **mastodon**: `feeds-env.sh signin` writes `<dir>/out/accounts.toml` and `out/fake-secrets/` (a config to append and `FAKE_SECRET_DIR`), `tests/feeds-env/README.md`.
- **zammad, forgejo**: the add-on's and the wizard's own dialogs, with the stack's address (`localhost:18095` forwarded in the fence; `forgejo:3443` with `SSL_CERT_FILE=/certs/forgejo/ca.crt`) and a token or the test account (the Forgejo token is made through the API; the Zammad agent and admin tokens are in `<dir>/.work/tokens.env`).
- **dokuwiki**: the import dialog on a folder: `--mount <dir>:/import:ro` (the seeding makes the folder; the helper reads it as untrusted input, EXT-145).
- **xwiki**: `--vault <dir>/vault` (settings included), the password as a secrets line of the add-on's keyring entry, the `xwiki` stack for the server; push with the "Push to the XWiki" button or `publish xwiki`.
Which of these lines the harness assembles is the harness's (the other lane); this lane only provides the data and, with `stack.env`, the stack variables.

## Estimates (not measurements)

Measured here, on small samples on this machine (file kinds, Python generation only): mail 2,300 messages/s and 17.6 KB on disk each (4 KB blocks), calendar 7,500 events/s and 4 KB, dokuwiki 2,500 pages/s and 9.7 KB, xwiki 3,300 notes/s and 5.6 KB.
All numbers below for servers are **estimates from the plan's assumptions and what is known of the servers; the first real run replaces them**.

| Size | mail | calendar | matrix | zammad | forgejo | mastodon | dokuwiki | xwiki |
|---|---|---|---|---|---|---|---|---|
| tiny | seconds | seconds | 1 min | 1 min | 1 min | 1 min | seconds | seconds |
| small | 1 s, 20 MB | 1 s | 1 min, 10 MB | none to add | 1 min | 2 min, 50 MB | 1 s | 1 s |
| medium | 5 s, 0.2 GB | 1 s | 6 min (10,000 at 30/s), 0.1 GB | 3 min, 0.4 GB | 2 min (500 issues in 5 repositories, for the joint run F2) | 6 min + pictures 5 min, 0.5 GB | 5 s | 1 s |
| large | 25 s, 1 GB | 2 s | 1 h 15 (25,000 plain at 30/s about 15 min; 25,000 encrypted at 5/s about 80 min), 0.5 GB | 12 min, 1.5 GB | 5 min | 30 min + pictures 20 min, 1.7 GB | 5 s | 2 s |
| very large | 2 min, 3.6 GB | 10 s | 2 h 20 (50,000 plain about 30 min; 50,000 encrypted at 5/s about 2 h 45 on one tool), 1 GB | 30 min, 3 GB | - | 1 h + pictures 40 min, 3.5 GB | - | - |

The least certain: encrypted messages per second (the matrix-sdk sends, may be much slower with many devices and the backup), the rate of GoToSocial's media processing, and the time Dovecot needs for its first indexing of 200,000 files (not part of the seeding).
