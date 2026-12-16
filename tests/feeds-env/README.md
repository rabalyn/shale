# Feeds test stack (DEV-179, DEV-180, DEV-181, #1350)

A local Mastodon-API server (GoToSocial 0.22.6), a small front that fills the few things GoToSocial lacks, and a
stand-in for Bluesky, for the Feeds view of Shale: the tests, and the clips of `docs/screenshots/` (RECORDING-PLAN.md,
domain 10). Everything here was written without running it (#1350 stays open until the first start).

<!-- the sections after the table are added below it -->

## What Shale asks a Mastodon server, and what GoToSocial 0.22.6 answers

Every request of `src/social/` to a Mastodon server, with the place in the source (`file:line` in this checkout), and the
verdict for GoToSocial 0.22.6. Sources of GoToSocial: `docs/api/swagger.yaml` and the files at the tag `v0.22.6` of
<https://codeberg.org/superseriousbusiness/gotosocial>. **Nothing here was run against a server**: every verdict is
"by documentation, not run" (the swagger file and the source at the tag) until the stack has been started; the verdicts of the
stub are made certain by the tests of the stub (`tests/feeds_env_script.rs`).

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

