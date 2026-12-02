# ADR-0061: Paperless-ngx integration (DMS): find, link, download and upload documents behind a seam shaped like the Source Protocol

- **Status**: Accepted (2026-12-02, owner decision on #870; the answers of 2026-11-29, 2026-12-01 and 2026-12-02 are folded in; code per phase)
- **Date**: 2026-12-02
- **Specs**: DMS-001 to DMS-063 ([`docs/spec/dms.md`](../spec/dms.md), all SHOULD BE)
- **Issues**: #870 (the epic); phases #966 (test stack), #967 (client core), #968 (settings), #969 (`[[d` completion), #970 (download), #971 (upload), #972 (recognising links); related: #810 (the extension API), #842 (sources as optional plugins)
- **Builds on**: [ADR-0001](0001-spec-driven-development.md), [ADR-0005](0005-where-state-lives.md) (device-local state vs. vault data), [ADR-0007](0007-mail-client.md) and [ADR-0012](0012-social-feeds.md) (accounts, keyring secrets, curl on stdin, background jobs), [ADR-0030](0030-media-outside-the-vault.md) (files from outside the vault, the `[!` picker rule MEDIA-019), [ADR-0055](0055-confinement-at-the-program-chokepoint.md) (programs at one chokepoint), [ADR-0056](0056-addon-api-source-protocol.md) (the Source Protocol and its document family, decision 7)
- **Same pattern as**: [ADR-0054](0054-zammad-tickets.md) (Zammad: a client on curl, hostile remote text, a podman test stack)

## Context

The owner keeps scanned and born-digital documents in a Paperless-ngx server and wants to refer to
them from notes: find a document while typing, link to it or keep a copy in the vault, and put a
file of the vault into Paperless. Research (no code) found the API: version 10 of the REST API of
Paperless-ngx 3.x, a title search with a field list, the archived PDF/A at `/documents/<id>/download/`,
`post_document` for uploads, a task endpoint for the result and a `checksum` filter for duplicates.

What Shale has that this builds on: accounts with a keyring secret and a `curl` client that takes the
secret on standard input (`calendar::dav`, `social`, Zammad), background jobs with Cancel, the
hostile-input helpers (`sandbox.rs`, `limits.rs`, `remote_text.rs`; they are in `main`), the `[[`
completion and the `[!` picker with its link/copy choice (MEDIA-019), `media::save_bytes`, private
temporary files (SEC-026) and podman test stacks (`tests/zammad-env/`).

ADR-0056 (Accepted 2026-12-01) shapes extensions as helper executables speaking the Shale Source
Protocol and names this work in decision 7: a link-completion contribution (`remote_search` behind a
prefix) and a **document** family (a blob the host writes into the vault; an `upload` action on a host
blob handle). Its migration step 9 says Paperless-ngx is written against the protocol from the start.

## Options

1. **A core module with its own types.** Fast, but it would have to be rewritten when it moves out.
2. **A core module behind a seam shaped like the protocol** (chosen). The module is in the binary today
   and speaks in the protocol's terms (search, blob export, upload on a handle), so moving it into an
   extension later changes the transport, not the code.
3. **Wait for #810's code and build it as an extension.** Blocks the owner's need on an epic whose code
   has no go yet (ADR-0056 decision 15).

## Decision

Option 2. Everything below is a plan; the rows are in `docs/spec/dms.md`.

1. **Server and version.** Paperless-ngx 3.x only; every request sends `Accept: application/json;
   version=10`, and a 406 or another major version ends the calls with a clear message (DMS-001,
   DMS-013). **One server per vault** (owner, 2026-12-02): the settings are the vault's; the token is
   device-local in the keyring (DMS-011).
2. **The seam.** Three operations in the protocol's terms: `remote_search(query)`, a blob export that
   hands a file to the host, and an upload that takes a host-provided blob handle. The Paperless side
   never opens or writes a vault file; the host writes (`media::save_bytes`) and reads (the temporary
   copy). The module uses the protocol's types as soon as #810's code is released and defines none of its
   own (DMS-002).
3. **HTTP.** The system `curl`, started through the program chokepoint (ADR-0055) with an argument list
   and the token on standard input, as `calendar::dav` and `social` do; no new crate; `https` only (plain
   `http` for this computer); redirects never followed to another host (DMS-010 to DMS-012).
4. **Completion.** In `[[` only after a configurable prefix, default `[[d ` (`d` for documents; the
   prefix is changeable in Settings, and on a clash with another source the second one still installs
   and the person picks another prefix, owner 2026-12-01). Without the prefix no request goes out. Title
   search with a field list, a 250 ms debounce, at least 2 characters, a background worker that drops
   stale answers, a small session cache, a few hits under a "Paperless" header, and a muted one-line
   error (DMS-031 to DMS-038).
5. **Link format.** A plain Markdown link `[Title](https://<base>/documents/<id>/details)` (owner
   2026-12-02: the details page, label = title). It works in Obsidian, in a browser and in the site
   export. Shale recognises it by the configured base address plus aliases; a "rewrite Paperless links"
   action handles a server move. There is no custom `paperless:` scheme (DMS-057, DMS-060).
6. **Link or download.** A vault default, a `paperless:` front-matter key per note, and Alt+Shift+L per
   pick (as MEDIA-019 in the `[!` picker). A download inserts a **placeholder link** that stays a
   Paperless link until the file arrives. The origin of a downloaded copy is recorded **both** as a
   source link in the note and in `.shale/paperless.json` (owner 2026-12-02) (DMS-039 to DMS-047).
7. **Download.** The archived PDF/A only (`/documents/<id>/download/`); no Office originals. See the
   hostile-input rules below.
8. **Upload.** From the file browser's context menu and from a command on the link under the cursor,
   the selection or the hover. A **quick upload plus "with details"** (owner 2026-12-02). The duplicate
   check comes first (`?checksum__iexact=<sha256>`), then `POST /api/documents/post_document/` from a
   private temporary copy (SEC-026), then a task poll with a back-off; the new id is
   `related_document_ids[0]`. **After an upload the Paperless link is added next to the local one and
   the local file is kept** (owner 2026-12-02). Office files need Tika and Gotenberg on the server;
   Shale never converts anything itself (DMS-048 to DMS-056).
9. **Tests.** An own podman stack `tests/paperless-env/` (`ghcr.io/paperless-ngx/paperless-ngx` and
   Valkey, SQLite, the admin user from `PAPERLESS_ADMIN_USER` and `PAPERLESS_ADMIN_PASSWORD`, OCR off for
   seeding), never the owner's production instance. Seeded documents of varied titles and types and a
   duplicate. **Tika and Gotenberg are an opt-in profile** (about 2 GB of images), not part of the
   default env-test run (owner 2026-12-02) (DMS-006 to DMS-009).

### Hostile input

The server is not trusted: a compromised or misconfigured Paperless, or a document its owner did not
write, must not be able to write outside the vault, run anything or inject markup.

- **Size.** An answer and a download are read through a cap (the download 100 MiB by default); a body
  is refused from its announced length before it is read and cut while it streams (DMS-015, DMS-016).
- **Type from the bytes.** The download is accepted as PDF only when it starts with `%PDF-`; the
  server's `Content-Type` is not trusted (DMS-017).
- **Names Shale builds.** The vault file name is built from the title (the vault's name rules, one line,
  length-limited) and the type found in the bytes. The `Content-Disposition` header and any other name
  from the server are never used (DMS-018).
- **Text is inert** (SEC-041, SEC-042): titles and the names of correspondents, types and tags are one
  line of visible characters; they are drawn by the host and never rendered as markup; the label of an
  inserted link has its brackets and line breaks removed (DMS-015, DMS-037, DMS-038).
- **Private temporary files.** A download and an upload copy live in a folder only this user can enter
  (SEC-026) and are removed on success, failure and cancel (DMS-016, DMS-019, DMS-056).
- **No unasked traffic and no personal data in logs** (DMS-005, DMS-023).

### The stopgap consent and #810

Writing a fetched document into the vault, and sending a vault file to a server, need consent like the
mail import (ADR-0056 decision 7, EXT-025). The per-extension grant of #810 does not exist in code yet.
Until it does (owner 2026-12-02): the first download or upload **per vault** shows a consent prompt in
Shale (what is written or sent, where) and remembers the answer; a "no" leaves the Paperless link or
sends nothing (DMS-043, DMS-054). When #810's code lands, its per-extension consent replaces the prompt,
the stopgap and its stored answer are removed in the same change, and the rows DMS-043 and DMS-054 are
rewritten to name the grant.

### Out of scope

Thumbnails (`/thumb/`, WebP), a Paperless source in the search picker and share links (all "later", each
with its own issue when wanted); Office originals as downloads; several servers per vault; Paperless
versions before 3.x; writing anything to Paperless other than a document upload (no edits, no deletes,
no tag changes).

## Consequences

- Phases 1 (stack) and 2 (client) can run in parallel after this record is accepted; 3 (settings) needs
  2; 4 (completion) and 5 (download) need 2 and 3; 6 (upload) needs 2 and 5's temporary-file path; 7
  (links) needs 3.
- The seam costs a thin layer now and saves a rewrite when the module becomes an extension.
- The stopgap consent is code that is thrown away; it is small and named in the rows so the removal is
  not forgotten.
- The Tika/Gotenberg profile is opt-in, so Office upload is only tested when someone starts it.

## Alternatives

- **A `paperless:` link scheme.** Short, but it works nowhere outside Shale (Obsidian, the browser, the
  site export); a plain link works everywhere.
- **Downloading the original file.** Gives Office files, but they are an untrusted format with macros;
  the archived PDF/A is one type to check.
- **A file name from `Content-Disposition`.** It is the server's text; building the name from the title
  and the detected type keeps it ours.
- **Several servers per vault.** Not asked for; one per vault keeps links unambiguous.

## Decided by the owner (comments on #870)

- 2026-11-29: Paperless-ngx 3.x only; in the core now behind a seam shaped like the Source Protocol;
  completion only after a prefix; plain Markdown links; link or download by default, front matter and
  Alt+Shift+L; archived PDF/A only; upload with a duplicate check and task poll; system curl, token in the
  keyring; an own podman stack.
- 2026-12-01 (on #810): on a prefix clash the second extension still installs and the person picks another
  prefix; writing a fetched document needs consent like mail import, the first write per extension asks.
- 2026-12-02: the seven open points as suggested (placeholder link; origin recorded in the note and in
  `.shale/paperless.json`; after an upload the Paperless link is added next to the local one and the file
  is kept; `/documents/<id>/details` with the title as label; quick upload plus "with details"; one server
  per vault; Tika and Gotenberg as an opt-in suite); scope all phases 0 to 7, with the stopgap consent.
- 2026-12-02 (later): the provisional numbers of the rows are accepted (see "Still to decide"), and `.shale/paperless.json` goes into the ignore list and the push check (DMS-063); the ADR is Accepted.

## Still to decide

Nothing blocks the phases. The numbers below were chosen without a stated owner decision and are now decided
(owner, 2026-12-02): the download size cap of 100 MiB (DMS-016), 8 hits (DMS-034), the completion cache of 32
queries for 60 s (DMS-035), the task poll of 1 s doubling to 10 s for 5 minutes in total (DMS-021), the retry rule
of 3 times with `Retry-After` honoured up to 60 s (DMS-022) and the prefix of 1 to 3 letters or digits (DMS-029).
`.shale/paperless.json` **is** on the git sync's ignore list and in the personal-data check before a push (owner, 2026-12-02, later the same day; DMS-063, built with #970): it records which documents the vault holds.
