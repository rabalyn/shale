# Feeds test stack (DEV-179, DEV-180, DEV-181, #1350)

A local Mastodon-API server (GoToSocial 0.22.6), a small front that fills the few things GoToSocial lacks, and a
stand-in for Bluesky, for the Feeds view of Shale: the tests, and the clips of `docs/screenshots/` (RECORDING-PLAN.md,
domain 10). First started on the host on 2026-12-16 ("The first start" below); not used with Shale yet (#1350).


## What Shale asks a Mastodon server, and what GoToSocial 0.22.6 answers

Every request of `src/social/` to a Mastodon server, with the place in the source (`file:line` in this checkout), and the
verdict for GoToSocial 0.22.6. Sources of GoToSocial: `docs/api/swagger.yaml` and the files at the tag `v0.22.6` of
<https://codeberg.org/superseriousbusiness/gotosocial>. The verdicts come from the swagger file and the source at the tag. The running server
confirmed rows 1 to 9, 11 to 18 and 21 to 27 on 2026-12-16 (for 25: which kinds arrived is listed under "The first start"); the others are by
documentation. What the stub does is checked by its tests (`tests/feeds_env_script.rs`).

Verdicts: **served** (GoToSocial answers as Shale reads it), **differs** (answers, but not quite as Mastodon does: listed in
`docs/screenshots/mastodon-gaps.md` under "Worth a look"), **missing** (the stub fills it; one entry in `gaps.json` and in the report).

| # | Request | Shale | What it sends | What it reads | GoToSocial 0.22.6 | Verdict |
|---|---------|-------|---------------|---------------|-------------------|---------|
| 1 | `POST /api/v1/apps` | mastodon.rs:51 | JSON `client_name`, `redirect_uris` = `urn:ietf:wg:oauth:2.0:oob`, `scopes` = `read write` | `client_id`, `client_secret` | `POST /api/v1/apps`, form and JSON (`internal/api/model/application.go:60`); the `oob` redirect is served by `internal/api/auth/oob.go` | served |
| 2 | `GET /oauth/authorize` (in the browser) | mastodon.rs:63 | `client_id`, `scope`, `redirect_uri`, `response_type=code` | the page shows a code | sign-in page, then "Allow", then `/oauth/oob?code=…` (`web/template/authorize.tmpl`, `internal/api/auth/oob.go`) | served |
| 3 | `POST /oauth/token` | mastodon.rs:72 | JSON `client_id`, `client_secret`, `redirect_uri`, `grant_type`, `code`, `scope` | `access_token`, `scope` | form and JSON (`internal/api/auth/token.go:32`) | served |
| 4 | `GET /api/v1/accounts/verify_credentials` | mastodon.rs:89, :129 | token | `acct`, `display_name`, `id` | served (swagger); `acct` of a local account has no host, Shale adds the server's (mastodon.rs:97) | served |
| 5 | `GET /api/v1/lists` | mastodon.rs:114 | token | `id`, `title` | served (swagger `get /api/v1/lists`) | served |
| 6 | `GET /api/v1/timelines/home`, `/timelines/list/{id}`, `/accounts/{id}/statuses` | mastodon.rs:162 | `limit=20`, `max_id` | statuses (see 7) | all three in the swagger, with `max_id`, `min_id`, `since_id`, `limit` | served; own statuses: `min_id` is described as "newer", home as "immediately newer" (differs, by documentation) |
| 7 | the same, newer posts | mastodon.rs:188 | `limit=40`, `min_id` | statuses | `min_id` in the swagger of the home timeline and of the account's statuses | served (ids are ULIDs: longer-is-newer then text order in `newest_id` mastodon.rs:146 holds for them) |
| 8 | `GET /api/v1/statuses/{id}/context` | mastodon.rs:225, :239 | token | `ancestors[]`, `descendants[]` of statuses | served (swagger) | served |
| 9 | `GET /api/v1/statuses/{id}` | mastodon.rs:255 | token | a status | served | served |
| 10 | status fields Shale reads | mastodon.rs:268 to :330 | | `id`, `url`, `uri`, `created_at`, `content`, `spoiler_text`, `visibility`, `in_reply_to_id`, `account{id,acct,display_name,url,avatar}`, `media_attachments[]{type,url,preview_url,description}`, `replies_count`, `reblogs_count`, `favourites_count`, `favourited`, `reblogged`, `poll`, `reblog` | all in the model `status` (`internal/api/model/status.go`, swagger) | served |
| 11 | status field `card` | mastodon.rs:287 | | `card{url,title,description}` | always null: `Card: nil, // TODO: implement cards` (`internal/typeutils/internaltofrontend.go:1338`) | **missing** (`link-cards`) |
| 12 | status field `quote` | mastodon.rs:290 | | `quote{state, quoted_status}` | none in the model `status`; "GtS doesn't support quote posts yet" (`internal/typeutils/internaltoas.go:1889`) | **missing** (`quote-posts-read`) |
| 13 | `POST /api/v1/statuses/{id}/favourite`, `/unfavourite`, `/reblog`, `/unreblog` | mastodon.rs:359 | `{}` | `favourites_count` / `reblogs_count`, the boost's `reblog` | all four in the swagger; counts are "according to our instance" | served |
| 14 | `GET /api/v2/instance` | mastodon.rs:369, :374 | token | `configuration.statuses.{max_characters,max_media_attachments}`, `configuration.media_attachments.{image_size_limit,video_size_limit}`, `configuration.polls.{max_options,max_characters_per_option,min_expiration,max_expiration}` | all those fields exist (`internal/api/model/instance.go:73,77,99,110,142,146,150`); the limits are GoToSocial's (5000 characters, 6 files, 6 options: `docs/configuration/statuses.md`) | served (limits differ from Mastodon's) |
| 15 | `GET /api/v2/instance` field `api_versions.mastodon` | mastodon.rs:381 | | a number, 7 or more means quotes | no field `api_versions` (`internal/api/model/instancev2.go`) | **missing** (`instance-api-versions`) |
| 16 | `POST /api/v1/statuses` | mastodon.rs:436 | JSON `status`, `visibility`, `media_ids`, `in_reply_to_id`, `spoiler_text`, `poll{options,expires_in,multiple,hide_totals}`, `scheduled_at`, `language` | the status, or a scheduled status | all parameters in the swagger; JSON is bound by `parseStatusCreateForm` (`internal/api/client/statuses/statuscreate.go:350`); `scheduled_at` at least 5 minutes ahead gives a scheduled status, in the past it backdates the status (`internal/processing/status/create.go:105-135`) | served |
| 17 | `POST /api/v1/statuses` field `quoted_status_id` | mastodon.rs:400 | `quoted_status_id` | the post | no such parameter; an unknown JSON field is dropped, the post is made without a quote | **missing** (`quote-posts-write`) |
| 18 | `POST /api/v1/statuses` header `Idempotency-Key` | mastodon.rs:434 | the draft's key | the same post for the same key | not read: the model has `Idempotency … // Currently unused` (`internal/gtsmodel/scheduledstatus.go:42`); the header is only allowed by CORS (`internal/middleware/cors.go:60`) | **missing** (`retry-key`) |
| 19 | `POST /api/v2/media` | mastodon.rs:462 | multipart `file`, `description` | `id`, `url` (null while it processes) | `POST /api/{api_version}/media`, v2 answers 202 while it processes (`internal/api/client/media/mediacreate.go:150`) | served |
| 20 | `GET /api/v1/media/{id}` | mastodon.rs:473 | | `url` null or not | served (swagger `get /api/v1/media/{id}`) | served |
| 21 | `POST /api/v1/polls/{id}/votes` | mastodon.rs:489 | JSON `choices` (numbers) | the poll | JSON numbers are read (`internal/api/client/polls/polls_vote.go:142`) | served |
| 22 | `GET /api/v1/scheduled_statuses` | mastodon.rs:497 | | `id`, `scheduled_at`, `params{text,visibility,poll}`, `media_attachments[]` | the model `scheduledStatus` has exactly these (`internal/api/model/scheduledstatus.go`) | served (limits: 25 a day, 300 in all: `docs/configuration/statuses.md`) |
| 23 | `DELETE /api/v1/scheduled_statuses/{id}` | mastodon.rs:508 | | nothing | served | served |
| 24 | `GET /api/v1/notifications` | notifications.rs:300, :318 | `limit`, `max_id`, `min_id` | `id`, `type`, `created_at`, `account`, `status` | served; ids are ULIDs ("sequential IDs (bigger = newer)") | differs: ids are not numbers, see 27 |
| 25 | notification types | notifications.rs:254 to :267 | | `mention`, `status`, `reblog`, `favourite`, `follow`, `follow_request`, `poll`, `update`, `quoted_update`, `quote` | the swagger lists `follow`, `follow_request`, `mention`, `reblog`, `favourite`, `poll`, `status`, `admin.sign_up`; the source also has `update` (`internal/gtsmodel/notification.go:59`); no `quote`, no `quoted_update` | `update` served by documentation; **missing** `quote` (`quote-notifications`); `quoted_update` is not filled (see the report) |
| 26 | `GET /api/v1/markers?timeline[]=notifications` | notifications.rs:288 | | `notifications.last_read_id` read as a number | served (`internal/api/client/markers/markersget.go`), but the id is a ULID | differs, see 27 |
| 27 | `POST /api/v1/markers` | notifications.rs:330 | JSON `notifications.last_read_id`, only digits are accepted (notifications.rs:327) | nothing | served (JSON is bound, `markerspost.go`); a ULID is refused by Shale ("bad notification id"), and a ULID read as a number counts as 0 (notifications.rs:278, :289), so no dot is ever shown | **missing** (`notification-ids`) |
| 28 | pictures and videos of posts (not the API) | `media_download.rs:19` | `GET` of the address in the answer | the file | the address is `https://social.shale.test/fileserver/…`; **Shale refuses every address that is not public** for pictures and videos (`netguard.rs`, `http_redirect.rs:103`), see "The fence" below | served by GoToSocial, but blocked by the fence |

Not asked by Shale (so not a gap): search, lists' members, edits, bookmarks, follows, tags, filters.
Shale does not call `/api/v2/search`; the search of the Feeds view is the local post index.

## The parts

| File | What |
|------|------|
| `feeds-env.sh` | `up`, `down`, `reset`, `status`, `logs`, `seed`, `signin`, `token <user>`, `code <url> <user>`, `now`; unknown verbs exit 2. `up`, `down`, `reset`, `seed` and `signin` take the machine-wide lock (`tests/env-lock.sh`, DEV-034). |
| `compose.yaml` | GoToSocial 0.22.6 and the front container (Python 3.14.11 on Alpine), both images pinned by tag **and** digest; the port is published on `127.0.0.1` only. |
| `front.py`, `gaps.json` | the Mastodon front: every request goes to GoToSocial unchanged (only hop-by-hop headers and `Accept-Encoding` differ); the gaps of `gaps.json` are the only things it answers or changes. Each entry has one handler; it refuses to start when an entry has no handler or a handler has no entry (`front.py --check`, exit 1). |
| `bsky.py` | the Bluesky stand-in: the XRPC methods Shale calls, state in memory and in one file (`state/bsky/bsky.json`), so a like, a repost, a reply, a quote, a post and the deletion of a like show their effect; it also answers as `plc.directory` and as the video service. |
| `serve.py` | the one TLS listener: the host name of the request chooses the front (`social.shale.test`, `localhost`, `127.0.0.1`) or the Bluesky stand-in (`bsky.shale.test`, `plc.directory`, `video.bsky.app`). |
| `seed.py` | seeds the invented people and posts (once), makes access tokens through GoToSocial's own sign-in forms. |
| `setup-certs.sh` | the stack's own test CA and certificate (git-ignored, never trust it elsewhere). |
| `selftest.py` | the checks of the Python parts, run by `tests/feeds_env_script.rs` with `python3 -I`. |
| `media_gen.py` | small generated pictures (standard library only). |

Standard library only, no pip, no new crates. Nothing here starts a browser or reaches a network outside the stack.

## Settings, and two copies side by side

`SHALE_FEEDS_ENV_PROJECT` (compose project name; default `shale-feeds-env`; it must begin with `shale-feeds-` and have only lower-case letters, digits and `-`, else exit 2, because `reset` deletes the project's volumes), `SHALE_FEEDS_ENV_PORT` (HTTPS on 127.0.0.1, default 19443), `SHALE_FEEDS_ENV_DIR` (certificates, state and written values, default `tests/feeds-env/data/`, git-ignored), `SHALE_FEEDS_ENV_COMPOSE` (for example `docker compose`). No container has a fixed name and the volumes belong to the project, so two copies with other values never share containers, volumes or files. `reset` and `down` touch only the chosen project; `reset` refuses a data folder that has no marker file `.shale-feeds-env` (one the script made). The scripts inside the front container read only `FEEDS_*` (set in `compose.yaml`) and `SHALE_FEEDS_NO_BACKDATE` (passed with `exec -e`). A larger copy with its own seed is another lane's: nothing here has a setting for large amounts of posts.

**GoToSocial's rate limit and throttling are OFF** (`GTS_ADVANCED_RATE_LIMIT_REQUESTS=0`, `GTS_ADVANCED_THROTTLING_MULTIPLIER=0`): a seed and a test make many requests from one address. Federation is closed (`allowlist`, empty), registration is closed.

## Names, accounts and signing in

Hosts: `social.shale.test` (Mastodon) and `bsky.shale.test` (Bluesky), both on the port 443 of the front container, `127.0.0.1:19443` on the host. Two names are fixed in Shale's code and are answered by the same container when the fence gives them to it (see "What the program fixes").

Accounts (invented; all five exist on both sides; the first two are the ones to sign in with): `anna` (Anna Vogt), `tom` (Tom Berger), `grace` (Grace Lindqvist), `mira` (Mira Okafor), `harbourpost` (Harbour Post). Mastodon: `anna@social.shale.test`, password `Quay-lantern-77-ferry-orchard`, e-mail `anna@example.test` (a throw-away server on 127.0.0.1). Bluesky: handle `anna.bsky.shale.test`, app password `tcvw-3mpa-qk7n-hd2x`.

**Without a browser:** `feeds-env.sh signin` (done by `up`) makes a token of `anna` and `tom` through GoToSocial's own forms (`/oauth/authorize`, `/auth/sign_in`, the "Allow" button, `/oauth/oob`) and writes to `<data folder>/out/`:

* `accounts.toml`: the `[[social_accounts]]` entries for `config.toml` (id `mastodon:anna@social.shale.test`, network, server, handle, display name, scopes `read write`; the same for Bluesky), to append to the file of `ui-env.sh run --config`.
* `fake-secrets/<key>`: the secret entries for the pretend `secret-tool` of `tests/ui-env` (`FAKE_SECRET_DIR`), named by the checksum of the attributes `application shale-addon/shale server social:<length of the address>:<address>:<handle> user secret` (`src/secrets.rs:124`, `src/secrets/secret_tool.rs:15`, `src/secrets/addon.rs`). The test `dev_179_the_sign_in_entries_are_what_shale_reads…` asks the real `tests/ui-env/secret-tool` for them. The folder is mode 0700, the tokens are secrets of a throw-away server.
* `feeds-env.sh token <user>` prints one token for scripts.

**Shale's own sign-in dialog** (Step 1 "Open sign-in page in browser", Step 2 "paste the code", `accounts_ui.rs:162`, `:424`) can be shown: Shale registers its app and calls `opener::open_signin_url` (`accounts_ui.rs:171`). In the fence there is no browser, so a stand-in `xdg-open` that writes the address to a file is needed (the lead's lane, #1347); then `feeds-env.sh code <that address> anna` prints the code (it signs in by the forms and reads the code off `/oauth/oob`) to type into Step 2. The "I already have an access token" checkbox takes `feeds-env.sh token anna` without any of that. The dialog's text "Shale only asks for permission to read" (`accounts_ui.rs:431`) is out of date: the code asks for `read write` (found in passing, not changed here).

## The seed, and its dates

Invented, believable English: a self-thread of three posts (Grace, the ferry timetable board), a post with three pictures with descriptions (Tom, generated PNGs), a post with a video (Tom; `src/testdata/media/clip.mp4`, mounted), a content warning (Grace, "Book club spoilers"), a quote (Tom quotes Anna), a link post with a preview card, replies, a mention, a poll with two votes and a second poll that ends five minutes after the seeding (its "poll ended" notification arrives then), boosts, favourites (grouped), an edit of a boosted post (the "update" notification), a follow request (Anna's account is locked; Mira asked), a list "Harbour people". Bluesky: the same people with a thread, three pictures, a video, a quote, replies, a repost, likes, a follow, a mention and a custom feed "Harbour news".

**Dates.** GoToSocial 0.22.6 accepts a `scheduled_at` in the past and then backdates the status (swagger text of `POST /api/v1/statuses`; `internal/processing/status/create.go:105-135`; allowed by default, `instance-allow-backdating-statuses: true`). The seed uses it: most posts are 10 to 40 hours before the seeding, so the days that the clips show are real days, not "now". The server refuses a past date for a reply to somebody else, a mention and a poll (`internal/processing/status/create.go`), so those carry the seeding time; so does the quoting post, because a back-dated post notifies nobody. Things GoToSocial makes at the moment of the action (a boost, a favourite, a follow, every notification) carry the seeding time. Why not the recordings' frozen clock directly: a backdated status needs a date in the past of the server's real clock, and the server's clock cannot be frozen. So the seed is relative to the day it ran, and `feeds-env.sh now` prints the value for `SHALE_FAKE_NOW`: one hour after the seeding, so no notification lies in the future of the frozen clock. `SHALE_FEEDS_NO_BACKDATE=1` seeds without past dates if a server refuses them. Bluesky's records carry their dates in the same way (hours before the first start). Back-dated posts are in the Home feed of the follower, in the order of their dates.

## The fence (tests/ui-env)

`tests/ui-env/ui-env.sh run --stacks feeds` gives the stack its names on the internal network (project `shale-feeds-env`, the service `front` holds the network, the CA is `data/certs/ca.crt`; with another data folder the path changes), and mounts the CA at `/certs/feeds/ca.crt`. A recipe adds `env = SSL_CERT_FILE=/certs/feeds/ca.crt`, the account entries `out/accounts.toml` as the `--config`, and `out/fake-secrets` as `FAKE_SECRET_DIR` (a mount at the place the pretend tool reads). `plc.directory` and `video.bsky.app` are aliases only inside the fence, where they lead to this container and nowhere else.

**The fence gives the stack a public-looking address.** Shale loads every picture, avatar and video of a post with `media_download::download_up_to`, which talks only to hosts whose addresses are *public* (`netguard.rs`, SEC-050), and so does the Bluesky DID lookup (`bluesky.rs`, `api_public`). Podman's default subnet is private, so every picture would be refused. `ui-env.sh` therefore makes the internal network with the subnet `198.51.100.0/24` (TEST-NET-2, which nobody on the internet has), which `netguard.rs::public_v4` takes as public.

## What the program fixes (listed, not changed)

* `src/social/video.rs:20` (`VIDEO_SERVICE = "https://video.bsky.app"`, used at `bluesky.rs:114`): the video service of a Bluesky post. Nothing sets it outside the program's tests. The stand-in answers `app.bsky.video.getUploadLimits`, `uploadVideo` and `getJobStatus` when the request is for the host `video.bsky.app`, which the fence gives to this container (alias plus the certificate name).
* `src/social/bluesky.rs:551` (`https://plc.directory/{did}`) and `:563`: the lookup of the data server of an author, used only to download the original file of a Bluesky video (`download_blob`, `clips.rs:78`). The accounts are `did:plc:`; `plc.directory` is aliased in the fence to this container, which serves `GET /did:plc:…` (a `did:web` would need its own host name per account, and Shale refuses `did:web` with a path). Sign-in itself needs no lookup: `createSession` answers with the DID document (`bluesky.rs:77`).
* The addresses of avatars and links on `bsky.app` (`bluesky.rs:381`, `:387`) are only links to open in a browser.

## Tests

`tests/feeds_env_script.rs` (no container, no network; `python3` is needed for the Python checks, a test without it says so and passes): images pinned, ports on 127.0.0.1, unknown verbs refused, the lock, two copies and the marker, the project prefix, the sign-in entries read back by the real pretend `secret-tool`, no real names or hosts in the seed, the front passes a request through unchanged and fills only listed gaps, refuses a gap in one place only, `gaps.json` and `docs/screenshots/mastodon-gaps.md` hold the same ids, and the Bluesky stand-in keeps a like, a post and its deletion. The running stack is proven by "The first start" below.

## The first start (2026-12-16)

Done on the host, without Shale: GoToSocial starts as user 1000 with SQLite; accounts, the sign-in by forms, `token`, `code` (a foreign address is
refused), the whole seed, a second `up` ("already seeded") and `reset`. Anna's Home has 14 posts. Her notifications: two follows, a follow request, three mentions, a
quote, three favourites, a boost, an edit, and "poll ended" five minutes later. The pictures and the video load, with their descriptions. Every gap of `gaps.json` was asked of
GoToSocial directly and through the front: the server lacks all seven, the front fills them. The Bluesky stand-in answers over TLS: sign-in, the timeline,
notifications, pictures, the DID document. The stack takes about 260 MB of memory.

Found and corrected there: the clip's mount, the key identifiers of the certificate (Python 3.14 asks for them), accounts that are locked when new, the posts
that take no past date, and the `User-Agent` the front's own look-ups need (without it GoToSocial answers 418 and no quote was shown).

Still to look at:

1. In the fence: the public-looking subnet, the names, the CA, then pictures and a video in a post, all with Shale itself.
2. Shale's sign-in dialog with the pretend browser and `code`.
3. A second copy next to the first.
