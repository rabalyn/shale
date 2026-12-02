# Spec: Paperless-ngx documents (DMS)

**IS NOW** = true of the code today · **SHOULD BE** = agreed target. Format: [ADR-0001](../decisions/0001-spec-driven-development.md).
Design: [ADR-0061](../decisions/0061-paperless-ngx-integration.md) (Proposed 2026-12-02). Epic: #870; the rows name the phase issue that builds them: phase 1 #966 (test stack), 2 #967 (client core), 3 #968 (settings), 4 #969 (`[[d` completion), 5 #970 (download), 6 #971 (upload), 7 #972 (recognising links). Nothing of this is built yet, so every row is SHOULD BE. The owner's answers of 2026-12-02 to the seven open points are folded in.
The seam follows the Shale Source Protocol ([ADR-0056](../decisions/0056-addon-api-source-protocol.md), EXT-025: the document family).

## The design, the seam and the scope (DMS-001 to DMS-005)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| DMS-001 | **Paperless-ngx 3.x only** (REST API version 10: every request sends `Accept: application/json; version=10`); a server that answers 406 or reports another major is named in words and nothing else is sent to it. (#870, #967) | SHOULD BE | `dms/client.rs` | — |
| DMS-002 | **The code sits behind a seam shaped like the Shale Source Protocol** (ADR-0056 decisions 1 and 7): `remote_search(query)`, a blob export that hands a file to the host (the host writes it into the vault), and an `upload` that takes a host-provided blob handle. The Paperless side never opens or writes a vault file; it uses the protocol's types as soon as #810's code is released and defines none of its own. (#870, #810, #967) | SHOULD BE | `dms/seam.rs` | — |
| DMS-003 | **One Paperless server per vault** (owner decision 2026-12-02): the settings are the vault's, not the device's; the token is device-local in the keyring (DMS-011). (#870, #968) | SHOULD BE | `dms/settings.rs` | — |
| DMS-004 | **Out of scope for the phases 0 to 7:** thumbnails (`/thumb/`), a Paperless source in the search picker and share links; each gets its own issue when wanted. Office originals are never downloaded (DMS-016). (#870) | SHOULD BE | — | — |
| DMS-005 | **Nothing reaches a Paperless server unasked:** with no server configured, or while the prefix of DMS-031 is not typed, no request is made; there is no background sync and no polling except the task poll of one upload (DMS-021). (#870, #967, #969) | SHOULD BE | `dms/` | — |

## Phase 1: the test stack (DMS-006 to DMS-009)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| DMS-006 | **`tests/paperless-env/` is an own podman stack** (`ghcr.io/paperless-ngx/paperless-ngx` 3.x with Valkey, SQLite, the admin user from `PAPERLESS_ADMIN_USER` and `PAPERLESS_ADMIN_PASSWORD`, OCR switched off for seeding); the tests never use the owner's production instance. It follows the other stacks: one script (`up`, `down`, `seed`), a compose project named like the others, one checkout at a time (DEV-034) and the `up` time limit (DEV-095). (#966) | IS NOW | `tests/paperless-env/` | `tests/paperless_env_files.rs::dms_006_the_stack_is_pinned_listens_on_loopback_only_and_takes_the_lock_and_the_time_limit`, `paperless/env_tests.rs::dms_006_the_stack_answers_api_version_10_and_holds_the_seed` (`cargo test -- --ignored paperless::env_tests`) |
| DMS-007 | **The seed is fixed and repeatable:** documents of varied titles (accents, quotes, very long, markup-like text), several document types, correspondents and tags, and one document uploaded twice (the duplicate of DMS-020); running `seed` again changes nothing. (#966) | IS NOW | `tests/paperless-env/seed_paperless.py` | `tests/paperless_env_files.rs::dms_007_the_seed_is_fixed_keyed_by_serial_number_and_has_the_cases_the_spec_names`, `paperless/env_tests.rs::dms_006_the_stack_answers_api_version_10_and_holds_the_seed` (the counts, an accented title, the duplicate pair; a second `seed` was run by hand: 0 uploaded) |
| DMS-008 | **An opt-in profile adds Tika and Gotenberg** (about 2 GB of images) so Office files can be uploaded; it is not part of the default env-test run (owner decision 2026-12-02) and its tests are skipped, not failed, when the profile is down (the tests that need it come with phase 6, #971). (#966) | IS NOW | `tests/paperless-env/compose.yaml`, `tests/paperless-env/paperless-env.sh` | `tests/paperless_env_files.rs::dms_008_tika_and_gotenberg_are_an_opt_in_profile_the_default_run_never_starts` |
| DMS-009 | **The suite `paperless::env_tests` runs in `scripts/land.sh` (through `env-tests.sh`) only when Paperless code or the stack changed**, like the other stacks (DEV-011), and is listed in `.forgejo/scripts/env-tests.sh`; the explicit list of the tag CI leaves it out, as it leaves out `zammad::env_tests`, until the runner has been tried with the stack. (#966) | IS NOW | `.forgejo/scripts/env-tests.sh` | `tests/paperless_env_files.rs::dms_009_the_suite_is_in_the_list_of_env_tests_and_named_for_its_files`, `scripts/test-env-tests.sh` (`dev_011: suites the Paperless environment`, `run a Paperless list starts only the Paperless stack …`) |

## Phase 2: the client core (DMS-010 to DMS-024)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| DMS-010 | **HTTP is the system `curl`**, started through the one program chokepoint (SEC-060) with an argument list, `curl -q`, the token on standard input and never on the command line (SEC-002, SEC-005); no new crate. (#870, #967) | SHOULD BE | `dms/client.rs` | — |
| DMS-011 | **The token is a keyring secret** (SEC-003, SEC-014): its own keyring entry, a `Secret`, never in the settings file when the keyring holds it, never in debug output or a log. (#870, #967) | SHOULD BE | `secrets.rs`, `dms/client.rs` | — |
| DMS-012 | **The token goes only to the configured server**, over `https` (`http` only for this computer), with redirects limited and never followed to another host (SEC-051). (#870, #967) | SHOULD BE | `dms/client.rs` | — |
| DMS-013 | **The version check:** the first call of a session asks for the API version; a 406 or a version outside the supported one is reported as "this Paperless-ngx is not supported (needs 3.x)" and ends the calls. (#870, #967) | SHOULD BE | `dms/client.rs` | — |
| DMS-014 | **Title search** asks `/api/documents/?title_search=<query>&fields=id,title,created,correspondent,document_type,tags&page_size=<n>` and no other field; a query is percent-encoded as one value, never as part of the path. (#870, #967) | SHOULD BE | `dms/client.rs` | — |
| DMS-015 | **Every answer is hostile input** (SEC-041, SEC-042, SEC-059, [ADR-0055](../decisions/0055-confinement-at-the-program-chokepoint.md) for the program, the hostile-input helpers `limits.rs` and `remote_text.rs` for the text): a JSON answer is read within a size cap and a nesting depth; titles and the names of correspondents, types and tags are one line of visible characters (`remote_text::plain_name`); an id that is not a number or is out of range drops that hit, not the whole answer. (#870, #967) | SHOULD BE | `dms/client.rs`, `remote_text.rs`, `limits.rs` | — |
| DMS-016 | **A download is the archived PDF/A only** (`/api/documents/<id>/download/`): never the Office original and never `?original=true`. The body goes into a private temporary file (`fsutil::private_temp_root`) through a size cap (default 100 MiB: refused from `Content-Length` before the body, cut while it streams); a body larger or shorter than announced is an error and the file is removed. (#870, #967) | SHOULD BE | `dms/download.rs` | — |
| DMS-017 | **The type of a download is checked from its bytes** (`%PDF-`), not from the server's `Content-Type`; anything else is refused with the detected type named. (#870, #967) | SHOULD BE | `dms/download.rs` | — |
| DMS-018 | **The file name of a download is built by Shale** from the document's title (VAULT-026 name rules, one line, at most 80 characters) and the type found in the bytes; the `Content-Disposition` header and every other name from the server are never used. (#870, #967) | SHOULD BE | `dms/download.rs` | — |
| DMS-019 | **An upload is `POST /api/documents/post_document/`** (multipart) from a private temporary copy Shale made (SEC-026: a folder only this user can enter, a name of its own without `"`, `;`, a line break or a path separator); the title and the metadata ids of the details form go as form fields. (#870, #967) | SHOULD BE | `dms/upload.rs` | — |
| DMS-020 | **The duplicate check comes first:** the SHA-256 of the file asks `/api/documents/?checksum__iexact=<sha256>`; a hit is returned with the existing document's title and id, and nothing is uploaded unless the person says so. (#870, #967) | SHOULD BE | `dms/upload.rs` | — |
| DMS-021 | **The task poll** asks `/api/tasks/?task_id=<uuid>` with a growing wait (1 s, doubling to 10 s) up to a total of 5 minutes, can be cancelled, and ends with success (the new id is `related_document_ids[0]`), the server's failure text (as one plain line) or a timeout that says the upload may still finish. (#870, #967) | SHOULD BE | `dms/upload.rs` | — |
| DMS-022 | **Errors are mapped to words:** unreachable, certificate, 401 or 403 (token refused or lacking a right), 404, 406, 413, 429 and 5xx each get their own message; 429, 5xx and network errors are retried with a back-off at most 3 times, `Retry-After` honoured up to 60 s; a request that sent a body is never retried. (#870, #967) | SHOULD BE | `dms/client.rs` | — |
| DMS-023 | **Nothing personal reaches a log:** what a run reports holds ids and counts, never titles, names, the base address with its path or the token. (#870, #967) | SHOULD BE | `dms/` | — |
| DMS-024 | **The client runs as a background job** with Cancel (JOB-*), never on the frame thread; the busy registry lists a download, an upload and the task poll. (#870, #967) | SHOULD BE | `dms/job.rs`, `jobs.rs` | — |

## Phase 3: settings (DMS-025 to DMS-030)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| DMS-025 | **Settings → Paperless** holds the base address, the aliases (other addresses the same server is known by), the `[[` prefix (default `d`, so `[[d `), the default for a pick (link or download, DMS-039) and the upload defaults; it is saved in the vault's settings without the token. (#870, #968) | SHOULD BE | `settings/paperless.rs`, `dms/settings.rs` | — |
| DMS-026 | **The token is typed into a password field** (`secrets::password_edit`, SEC-009) and stored in the keyring; the field never shows it again and Remove clears the keyring entry. (#870, #968) | SHOULD BE | `settings/paperless.rs`, `secrets.rs` | — |
| DMS-027 | **The base address is checked in words:** `https` (or `http` for this computer only), no user name or password in it, no query or fragment, a trailing slash and a `/api` suffix are removed; an alias is checked the same way. (#870, #968) | SHOULD BE | `dms/settings.rs` | — |
| DMS-028 | **Test connection** runs the version check (DMS-013) and `/api/documents/?page_size=1`, then shows the server's version, the user name and whether the token may read documents, or the error in words (DMS-022), with a spinner while it runs. (#870, #968) | SHOULD BE | `dms/client.rs`, `settings/paperless.rs` | — |
| DMS-029 | **The prefix** is one to three letters or digits, not empty and not one the `[[` completion already uses (`p`, `!`, a heading marker); when an extension later claims the same prefix, the second one installs and the person picks another here (ADR-0056 decision 7). (#870, #968) | SHOULD BE | `dms/settings.rs` | — |
| DMS-030 | **A vault without a Paperless server shows no Paperless entry** in the completion, the context menus or the command list; removing the server removes them again without a restart. (#870, #968) | SHOULD BE | `settings/paperless.rs` | — |

## Phase 4: `[[d` completion (DMS-031 to DMS-038)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| DMS-031 | **Completion asks the server only after the configured prefix** (`[[d `); with the plain `[[` completion no request is made. (#870, #969) | SHOULD BE | `dms/completion.rs`, `editor/link_assist.rs` | — |
| DMS-032 | **The search is debounced and guarded against short input:** it starts 250 ms after the last key and only for at least 2 characters after the prefix; each key before that restarts the wait. (#870, #969) | SHOULD BE | `dms/completion.rs` | — |
| DMS-033 | **The search runs on a background worker**, never on the frame thread; typing is never blocked, and an answer to an older query than the one now typed is dropped (stale answers). (#870, #969) | SHOULD BE | `dms/completion.rs` | — |
| DMS-034 | **A few hits** (at most 8) are listed under a "Paperless" header, each with its title, created date, correspondent and document type; Enter or Tab picks one and Esc closes the list. (#870, #969) | SHOULD BE | `dms/completion.rs` | — |
| DMS-035 | **A cache** keeps the answers of the last queries for the session (at most 32 queries, 60 seconds), so going back by one letter asks no second time; it is never written to disk. (#870, #969) | SHOULD BE | `dms/completion.rs` | — |
| DMS-036 | **An error is one muted line** in the list ("Paperless: unreachable", "token refused", ...), never a dialog or a notification, and typing goes on. (#870, #969) | SHOULD BE | `dms/completion.rs` | — |
| DMS-037 | **A pick inserts the link** `[Title](https://<base>/documents/<id>/details)` (owner decision 2026-12-02: the details page, the label is the title with `[`, `]` and line breaks removed), or starts the download of DMS-040 when the default or Alt+Shift+L says so. (#870, #969, #970) | SHOULD BE | `dms/completion.rs` | — |
| DMS-038 | **The list is drawn by the host** with the keys and the theme of the other completions and a screen-reader label; the server's words never render as markup (SEC-041). (#870, #969) | SHOULD BE | `dms/completion.rs` | — |

## Phase 5: download into the vault (DMS-039 to DMS-047)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| DMS-039 | **Link or download:** the vault default (DMS-025), the front-matter key `paperless: link` or `paperless: download` of the note over it, and **Alt+Shift+L** on a pick for the other of the two (as MEDIA-019 in the `[!` picker). (#870, #970) | SHOULD BE | `dms/pick.rs` | — |
| DMS-040 | **A download first inserts a placeholder link** (owner decision 2026-12-02) that stays a working Paperless link until the file arrives, then becomes the link to the file; a download that fails or is cancelled leaves the Paperless link and says why. (#870, #970) | SHOULD BE | `dms/pick.rs`, `dms/download.rs` | — |
| DMS-041 | **The file is written by the host:** `media::save_bytes` into the media folder (`z_media/<YYYY>/<MM>/` by default), after the temporary file of DMS-016 passed its checks (DMS-017); the name is the one of DMS-018, made unique by the usual number. (#870, #970) | SHOULD BE | `dms/download.rs`, `media/` | — |
| DMS-042 | **The origin of the copy is recorded twice** (owner decision 2026-12-02): a source link to the Paperless document in the note next to the file link, and an entry in `.shale/paperless.json` (the file's path relative to the vault, document id, base address, time of the download, checksum) written atomically. (#870, #970) | SHOULD BE | `dms/origin.rs` | — |
| DMS-043 | **The first write asks for consent** (a stopgap, as the mail import does): Shale asks once per vault before the first fetched file is written and remembers the answer; "no" leaves the Paperless link. #810's per-extension consent replaces this prompt when its code lands, and the stopgap is then removed. (#870, #970, #810) | SHOULD BE | `dms/consent.rs` | — |
| DMS-044 | **A document downloaded before is not downloaded twice by mistake:** a document already in `.shale/paperless.json` with the same checksum offers the existing file after a question. (#870, #970) | SHOULD BE | `dms/origin.rs` | — |
| DMS-045 | **The download is a background job** with progress and Cancel; closing the note or the vault cancels it and removes its temporary file. (#870, #970) | SHOULD BE | `dms/download.rs` | — |
| DMS-046 | **The file lands in the media folder like any attachment**, not in the addons folder, and the ignore rules, publishing and the personal-data rules treat it as one (SEC-040). (#870, #970) | SHOULD BE | `dms/download.rs` | — |
| DMS-047 | **A downloaded PDF is an ordinary vault file** (the PDF viewer, the reading view's link); Shale keeps no link to the server for it beyond the record of DMS-042. (#870, #970) | SHOULD BE | `dms/origin.rs` | — |

## Phase 6: upload (DMS-048 to DMS-056)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| DMS-048 | **An upload starts** from the file browser's context menu on a file and from a command on the link under the cursor, on the selection or on the hover (the file it names). A file that is not a type Paperless takes is refused before anything is sent. (#870, #971) | SHOULD BE | `dms/upload_ui.rs`, `app/file_browser.rs` | — |
| DMS-049 | **Quick upload and "with details"** (owner decision 2026-12-02): the quick one sends the file with its name as the title and the server's defaults; "with details" opens a dialog for title, created date, correspondent, document type, tags and, when wanted, owner and view/change rights (the server's defaults otherwise), filled from the server's lists. (#870, #971) | SHOULD BE | `dms/upload_ui.rs` | — |
| DMS-050 | **The duplicate check of DMS-020 comes first** and shows the existing document with a link to it; the person may upload anyway or cancel. (#870, #971) | SHOULD BE | `dms/upload_ui.rs` | — |
| DMS-051 | **An Office file** is accepted by the server only with Tika and Gotenberg; when the server refuses it, the text says so and names the missing parts; Shale never converts the file itself. (#870, #971) | SHOULD BE | `dms/upload.rs` | — |
| DMS-052 | **After a successful upload the Paperless link is added next to the local one and the local file is kept** (owner decision 2026-12-02); the origin is recorded as in DMS-042 with the new id. A note is changed only where the upload started from a link or a selection. (#870, #971) | SHOULD BE | `dms/upload_ui.rs`, `dms/origin.rs` | — |
| DMS-053 | **A notification says how it ended** (done with a link to the document, duplicate, failed with the reason) through the notification center (NOTIF-*), without the title when privacy mode is on. (#870, #971) | SHOULD BE | `dms/upload_ui.rs`, `notifications/` | — |
| DMS-054 | **The first upload asks for consent** (the stopgap of DMS-043, one remembered answer for upload and download), because a vault file leaves the computer; "no" sends nothing. (#870, #971, #810) | SHOULD BE | `dms/consent.rs` | — |
| DMS-055 | **The upload runs as a background job** with progress and Cancel; a cancel before the server accepted the file sends nothing more, and one after it says that the server may still finish it. (#870, #971) | SHOULD BE | `dms/upload.rs` | — |
| DMS-056 | **Only the chosen file leaves the vault:** the temporary copy of DMS-019 is removed after the upload (also on failure and cancel), and a file outside the vault is uploaded only when the person picked it. (#870, #971) | SHOULD BE | `dms/upload.rs` | — |

## Phase 7: recognising Paperless links (DMS-057 to DMS-062)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| DMS-057 | **A Paperless link is a plain Markdown link** `[Title](<base>/documents/<id>/details)`; Shale recognises it by the configured base address and the aliases (DMS-025), also without `/details`; there is no custom scheme. Other addresses are ordinary links. (#870, #972) | SHOULD BE | `dms/links.rs`, `markdown.rs` | — |
| DMS-058 | **Open** a recognised link in the system browser (never a webview); its context menu offers Download and Copy address. (#870, #972) | SHOULD BE | `dms/links.rs` | — |
| DMS-059 | **A preview on hover** shows the title, created date, correspondent, type and tags from one `GET /api/documents/<id>/` read with the fields of DMS-014 only, cached for the session, on a background job; an unreachable server shows the link's own text and no error banner. (#870, #972) | SHOULD BE | `dms/links.rs` | — |
| DMS-060 | **Rewrite Paperless links** is an action for a server move: it replaces the old base address (or an alias) by the new one in the links of the chosen notes or of the whole vault, shows what it will change first, changes nothing inside code spans or fenced blocks, and writes each note through the normal write (undo, conflict handling). (#870, #972) | SHOULD BE | `dms/rewrite.rs` | — |
| DMS-061 | **An address that is neither the base nor an alias** is not touched by the rewrite and not previewed: no request goes to it. (#870, #972) | SHOULD BE | `dms/links.rs` | — |
| DMS-062 | **The links survive the exports:** the reading view, the site export and the PDF exports treat a Paperless link as an ordinary external link. (#870, #972) | SHOULD BE | `dms/links.rs` | — |
