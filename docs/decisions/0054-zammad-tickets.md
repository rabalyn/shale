# ADR-0054: Zammad tickets as notes: configured queries, an incremental sync that never deletes, ticket cards, quote bars, a contacts address book that links to the own one, and guards against publishing and syncing personal data

- **Status**: Accepted (2026-11-28; the owner accepted the proposal and the phased plan on #834 after phase 0; the answers to the open points, the findings of the dev Zammad and the later decisions on notifications, the views and #836 are folded in)
- **Date**: 2026-11-28
- **Specs**: ZAM-001 to ZAM-118 ([`docs/spec/zammad.md`](../spec/zammad.md), all SHOULD BE); proposed changes to PPL, SITE, EDIT, SYNC, USE and CFG rows are listed in the appendix below
- **Issues**: #834 (the epic); related and decided separately: #835 (a personal-data check before publishing), #836 (git sync ignore rules and a warning before personal data goes to a remote)
- **Builds on**: [ADR-0001](0001-spec-driven-development.md), [ADR-0003](0003-data-safety.md) (never lose a user's file, conflict copies), [ADR-0005](0005-where-state-lives.md) (device-local state vs. vault data), [ADR-0007](0007-mail-client.md) and [ADR-0012](0012-social-feeds.md) (accounts, keyring secrets, curl on stdin, background jobs), [ADR-0032](0032-thread-links-of-imported-items.md) (properties of imported items), [ADR-0038](0038-main-views-as-sidebar-companions.md) (views as tabs and companions), [ADR-0044](0044-callouts.md) (theme-derived colours)
- **Facts found in phase 0, part 2** (a throwaway Zammad 7.2.2, an agent token, 2026-11-28): [`docs/zammad-api-findings.md`](../zammad-api-findings.md); what is still untested is marked "untested" below

## Context

The owner uses Zammad at work. Tickets are deleted after about 6 months, but searching old tickets
("did this come up before?", "what do users struggle with?") is how recurring problems are found.
An earlier private exporter (Python, token, configurable search queries, privacy middleware,
Meilisearch; `zammad-export`, its ADR 0003 and 0006) proved the API side. The owner wants the same
data in Shale, as notes that link to the rest of the vault, like mail (IMP-003), feeds (SOC-011) and
calendar events.

What the code has today that this builds on:

- **Accounts with a secret in the keyring**: social accounts (`social/mod.rs`, `secrets::social_*`,
  SOC-003, SEC-003, SEC-011), mail accounts (MAIL-020, MAIL-021), all through the secret type of
  SEC-014 and a client that runs `curl` with the secret on standard input and only over `https`
  (SOC-015, `calendar::dav::request_bytes`, SEC-002, SEC-005).
- **Background jobs** with Cancel and a result or an error (`jobs::run`, JOB-*, SOC-010, JOB-037) and
  a periodic check inside Shale (SOC-025; MAIL-058).
- **Import as notes**: one note per item, properties written once (IMP-003, IMP-050 to IMP-058,
  IMP-067 to IMP-073), attachments next to it, `people` links (IMP-051, PPL-002, PPL-003),
  `type: email` notes fold their quotes and signatures (EDIT-082, EDIT-083).
- **The address book** is a folder of contact notes, the *people folder* (setting, default
  `Adressbuch`, PPL-001; `import/people.rs`: `Contacts::index` matches by any address found in the
  note text and by name, `ensure_note`, `addresses` for completion). There is **one** such folder
  today and no view of its own: the picker `[[p `, backlinks (LINK-007), the query language
  (`prop:value`, `links:[[X]]`, QUERY-002) and boards (BOARD-*) are what exist.
- **Publishing**: SITE-053 to SITE-057 choose notes by rules; SITE-056 already leaves the private
  types (`email`, `event`, `social-post`/`post`, `person`, every note in the people folder) out of
  "all notes".
- **Git sync** (SYNC-001 to SYNC-022) commits and pushes everything of the vault but temp files and
  undo histories (SYNC-006), with no ignore rules of its own.
- **Tests against real servers in podman** (`tests/mail-env/`, `tests/caldav-env/`, DEV rules, the
  env-tests job, DEV-034 lock).

The owner's decisions (2026-11-28, in #834): only **configured queries** are synced (every agent can
see every ticket on the owner's instance); a ticket that **disappears from Zammad stays in the vault,
marked**, sync never deletes local tickets; real names and contact data are stored, **guarded**:
`Zammad-Tickets/` and all address books are excluded from publishing by default, and git sync to a
remote gets a warning (#835, #836).

## Decision

### 1. The account and the client

1. A **Zammad account** (global config, like social accounts; the vault it feeds is chosen per
   account) holds: a name, the instance URL (`https` only, or `http` on this computer, SOC-015), the
   **user token** (keyring; `secrets::zammad_*` with its own keyring entry names, SEC-003, SEC-011, a
   `Secret`, SEC-014/016; `Authorization: Token token=<token>` goes to `curl` on standard input, never
   the command line), the queries (2), the vault folder (default `Zammad-Tickets`), and the sync
   settings (3). A **check** button calls `GET /api/v1/users/me`, shows the user's name and roles and
   whether the token has `ticket.agent`; the account cannot be saved with an unreachable URL without
   saying so.
2. The client is a small module `src/zammad/client.rs` over the same `curl` chokepoint as CalDAV and
   social (https only, limited redirects, size limits, a timeout), not a new HTTP stack. It follows
   the exporter's client: retries with back-off on HTTP 429 and 5xx and on network errors, honours
   `Retry-After`, a page that brings no new ticket id ends the paging (a guard against a server that
   ignores `page`). Attachments are streamed to a `.part` file and renamed (DATA-004, DATA-013).
3. Endpoints used (all read-only; **Shale never writes to Zammad**, so no `PUT`, `POST` or `DELETE`
   exists in the client, and a test says so):

   | Purpose | Endpoint |
   |---|---|
   | Check, own user | `GET /api/v1/users/me` |
   | Search | `GET /api/v1/tickets/search?query=…&expand=true&page=N&per_page=100&sort_by=…&order_by=…` |
   | One ticket (refresh by id) | `GET /api/v1/tickets/{id}?expand=true` |
   | Articles | `GET /api/v1/ticket_articles/by_ticket/{id}?expand=true` |
   | Tags | `GET /api/v1/tags?object=Ticket&o_id={id}` |
   | Attachment | `GET /api/v1/ticket_attachment/{ticket}/{article}/{attachment}` |
   | Users | `GET /api/v1/users/{id}` (measured: every user, all the fields of the findings §1) |
   | Organisations | `GET /api/v1/organizations/{id}` |
   | Links (merges) | `GET /api/v1/links?link_object=Ticket&link_object_value={id}` (measured: works, `parent`/`child` links of a merge) |
   | Count | `with_total_count=true` / `only_total_count=true` for progress (measured: both work on search) |

   A token with only `ticket.agent` is enough; the account says what it could not read (users,
   organisations, links) and goes on without it.

### 2. Which tickets: named queries

1. An account holds **named queries** in the Zammad search syntax (the one of the search box:
   `title:*VPN* OR tags:vpn`, `group.name:"2nd Level" AND state.name:closed`). There is **no query
   "everything the token sees"**: an account without a query syncs nothing and says so.
2. The settings offer **example queries** to start from (a button adds one, the person edits it):
   by tag, by group, by state, by title words, own tickets (`owner.login:<my login>` from `users/me`),
   a time range (`created_at:[2026-01-01 TO 2026-06-30]`), and a text in articles
   (`article.body:"…"`). A query has a **preview** that asks for the count only (`only_total_count`)
   and for the first five titles before it is saved.
3. A ticket found by several queries is **one note**; the note lists the names of the queries that
   found it (`zammad-queries`). A query can be paused or removed: its notes stay (never delete);
   a removed query only stops adding.
4. Search runs on Zammad's search index (Elasticsearch in a production setup; without it Zammad falls
   back to a plain database search that does not understand the full syntax; not tested, the account
   check warns when a probe query is refused). The hard cap on hits (the exporter's ADR 0003: often
   10 000) **could not be reached on the 155-ticket test stack** (no cap seen for `per_page` up to
   100 000, which returned all 155): it stays an assumption for a real instance, and a query that
   reaches the cap is told to the person ("narrow the query") and the seed splits it by `created_at`
   ranges automatically (3.1). The exact findings are in
   [`docs/zammad-api-findings.md`](../zammad-api-findings.md).

### 3. The sync model

State has two homes (ADR-0005): the **notes** carry what is needed to continue (`zammad-id`,
`zammad-updated-at`, the marks), so a vault synced to a second device is understood there too; the
**device-local** part is only the clock (`last_ok`, `seed` cursor per query) in
`<data folder>/shale/zammad/<account>.json` (versioned, written atomically, DATA-004).

1. **The seed** (the first run of an account or a new query): the query is run completely, ordered by
   `id` ascending (**measured**: `sort_by=id&order_by=asc` gave 155 of 155 unique, in order, and a
   new ticket joins at the end; the default order is id descending and also stable; but
   `sort_by=updated_at` skipped one ticket and repeated another when a ticket was touched between
   two pages, so it is never used for paging), in a background task with progress ("120 of 3 400"), Cancel, and a **cursor**
   (`seed.query.last_id`), so a stopped or failed seed resumes where it was and never starts over.
   A query whose hits exceed the search cap is split by `created_at` ranges (halving the range until
   each part fits). Per ticket: the ticket, its articles, tags, attachments (below), the people (6).
2. **The incremental run**: `(<query>) AND updated_at:[<last_ok - margin, ISO 8601 UTC with Z> TO *]`.
   **The `>=` form with a time does not work** (measured: `updated_at:>=2026-11-28T17:28:00Z` finds
   nothing, because the colons break Elasticsearch's range; only a date alone works with `>=`); the
   **range form `[<ISO> TO *]` works to the second**, and `updated_at:>now-90s` (server clock) works
   too. The margin defaults to one day (setting; the exporter used 7 days) and covers a clock
   difference between Zammad and this computer (the time comes from the server's `Date` header, which
   every answer carries, not the local clock), the search index lag (a few seconds after a change)
   and a run that failed halfway. `last_ok` is the **start** time of the last run that completed without a failed
   page, never its end, so what changed during the run is found by the next one. A ticket whose
   `updated_at` equals the note's `zammad-updated-at` is not fetched again (a count "unchanged").
3. **When it runs**: by hand ("Sync now"), on start, and every N hours (the setting of the other
   sources: off, on start, every 1/3/6/24 hours; **default: at start and every hour**, owner decision), a background
   job per account (JOB-*), never two at once, one task in the busy registry with Cancel; a network
   failure keeps `last_ok` and is shown (a message and the account's line), never a partial run
   recorded as complete. The notification center gets a source **"Zammad tickets"** (owner decision,
   phase N, ZAM-110 to ZAM-118): after a run wrote its notes, a pure comparison of the old note and the
   new ticket yields the events (a new article, a ticket that newly matches a query, a ticket assigned to
   the token's user, a state change to closed, reopened or merged) and the poster calls `Notifier::post`
   for each (never for the seed, retention or the first run of a query; only on the syncing device).
   The text follows NOTIF-011: the ticket number and title cut to 80, a name, never an article's text.
4. **What a ticket update writes**: a new article is appended, a changed article is replaced (measured: an agent's `PUT` on an article answers 200 but
   leaves the body unchanged, so articles are in practice immutable and a changed body is rare), and the front matter follows Zammad: state, title, priority,
   group, owner, tags, organisation, customer, `closed`, `updated`. Rendering is deterministic: the
   same ticket gives the same bytes, so two devices that both sync produce no git conflict (3.9).
5. **Reopened and old tickets.** The incremental query finds a ticket only when its `updated_at`
   moves, and **measured on Zammad 7.2.2, `updated_at` moves for every change tried**: a new article
   (agent note or customer reply), a state change, a tag added or removed (even a no-op removal), an
   owner change, a title change, a priority change, a link added (on **both** tickets) and a merge
   (on source **and** target). The `last_contact_*` fields did **not** move, so they are no use as a
   fallback and are not used. A closed ticket from the "6-month window" that gets a new article is
   therefore found by the plain incremental query. Two cheap safety nets stay, for a missed run, an
   admin's direct change in the database or a search-index fault: (a) a **refresh of the known open
   tickets** by id on every run (`GET /tickets/{id}` per open note, at most a setting's number per
   run, oldest-checked first), which also follows a ticket that left its query; (b) a weekly **full
   re-check** of the ids a query finds. Neither is needed for the reopened-ticket case, so they are
   built in a later phase than the sync itself (the plan below).
6. **Tickets that disappear.** Measured with an agent token: a **deleted** ticket answers `GET
   /tickets/{id}` with **404** (and its articles 404; it is out of the search); a ticket moved to a
   group the agent cannot read, or one never allowed, answers **403**, and leaves the search after a
   few seconds; a **merged** source stays readable (**200**, `state: merged`, one article left, a
   `parent` link to the target) and the target gets the source's articles; a ticket that left the
   query (a tag removed) stays readable. A ticket the sync knows (a note with `zammad-id`) and that a
   run no longer finds is therefore asked for by id: **404 or 403** → **removed from Zammad** (the note
   says "deleted or no longer accessible", because Zammad does not tell the two apart for an agent
   unless the id never existed: also 404); **`state: merged`** with its `parent` link →
   **merged into** `#number`, and the source's article list is **replaced** (the merge moves the
   same article ids to the target, so both notes would otherwise hold them); still readable but no
   longer matching the query → nothing is marked, it is **kept and refreshed** while it is open (5a),
   then left alone. A removed
   ticket's note gets `zammad-removed: 2026-11-28` and a line under the title ("Removed from Zammad
   on 2026-11-28") and is **never deleted or moved by sync**; the mark is cleared if the ticket
   returns. A merged note gets `zammad-merged-into: "[[<target note>]]"` when the target is in the
   vault. The mark is a decision the sync takes only after the by-id answer, not from absence in one
   search (a search page that failed is not a deletion).
7. **The never-delete rule.** Apart from the retention the person switched on (3.10), no code path of the Zammad sync calls delete or trash on a note, a
   folder or an attachment (a test scans for it, like MAIL-009's "no code deletes a `.eml`"). A removed
   query, a removed account and a ticket vanished in Zammad leave the notes as they are. "Remove
   account" asks whether to keep the notes (default) and never offers to delete them from the
   dialog: the person deletes `Zammad-Tickets/` in the Files panel, where the trash applies.
8. **The person's own text survives** (ADR-0003). The sync owns: the `zammad-*` front matter keys,
   the standard keys it writes (listed in 4.2), the title heading and the article sections. The
   person owns everything else: other front matter keys, the section `## My notes` at the end of the
   note (made empty at creation, kept byte for byte), and text below the last article that is not an
   article section. Before the sync rewrites a note it compares the file with the **fingerprint it
   wrote last** (DATA-003; kept in the front matter as `zammad-hash`, a hash of the owned parts):
   when the person edited an owned part, the sync writes the new version and keeps the person's
   version as a conflict copy (`<name> (my edit <date>).md`, SYNC-008's style) instead of
   overwriting silently. Notes open in a tab are reloaded by the normal outside-change path
   (DATA-002).
9. **One chosen device syncs** (owner decision). The vault setting `zammad.sync-device` (in
   `.shale/settings.json`, so it travels with the vault; the value is the device's name, set by a
   button "Sync on this device") names the one computer that talks to Zammad. The other devices
   never contact the server: their account page and the tickets' header line say "Synced on
   <device>, last at <time>" (`zammad.last-sync`, written after a good run), and the notes arrive
   by git sync or the shared folder like any note. Moving the sync is one click on the new device,
   which must have the token in its keyring. Rendering is deterministic (same bytes for the same
   ticket state, sorted keys, no "synced at" time in the note), so a short overlap while moving the
   sync produces no conflicts.
10. **Retention (optional, off by default; owner decision).** For a workplace that requires it, an
    account has "delete or anonymize tickets and Zammad contacts older than N months" (N 1 to 120).
    It is the **only** code that removes anything, and only when the person switched it on: turning
    it on shows how many notes it would touch, asks first, and says that git history and backups
    keep older copies. "Older" is the ticket's `updated` date; a contact's is its last ticket.
    - **Delete** moves the note and its attachment folder to the vault's trash (VAULT-019, the least
      destructive way) and records the ticket id as retired (device-local), so no run fetches it
      again. It removes nothing else.
    - **Anonymize** keeps the ticket as a skeleton that still answers "did this come up before?":
      number, title, state, priority, group, dates, tags and the text stay; the people go. Names and
      addresses in the front matter and the `zammad-article` blocks, and the known names, addresses
      and phone numbers in the text, become stable pseudonyms (`Person-1a2b3c`, a hash with a
      vault-local salt, so one person is one pseudonym everywhere); the people links go; the
      attachment folder goes to the trash; the contact notes of people with no younger ticket go to
      the trash; the note gets `zammad-anonymized: <date>` and the sync never fetches or rewrites it
      again.
    - A ticket older than the horizon is **not fetched** by the seed or a run; the result says how
      many were skipped, removed or anonymized. Retention runs after each sync in the same task and
      can be cancelled between notes (ZAM-046 to ZAM-049).

### 4. Notes

1. **One note per ticket**: `<vault>/Zammad-Tickets/<YYYY>/<MM>/<number> <title>.md` (the ticket number
   is unique and stays in the name, the title part is link-safe and cut, VAULT-012,
   `fsutil::MADE_NAME_MAX`). The **title part is frozen at creation** and never renamed by the sync (a
   rename would break the links of other notes; the `title` property follows Zammad, the file name
   does not). `<YYYY>/<MM>` is the month of the ticket's **creation** (`created_at`, in the local zone,
   like the imports' `z_media/<YYYY>/<MM>/`, IMP-004, EDIT-003; owner decision 2026-11-29, #875), never
   the day of the sync or `updated_at`, so a ticket stays in one place for its whole life and a new
   article does not move it. A note is found by its `zammad-id` anywhere below the folder (ZAM-050), so
   one that the person moved is still the note. There is no migration: ZAM-036 (the sync never moves
   anything) stays, and no flat ticket notes exist outside test data.
2. **Front matter** (written once as the one record of the header, IMP-058; keys in this order, a key
   without a value is left out):

   ```yaml
   ---
   type: zammad-ticket
   zammad-account: Work
   zammad-id: 4711
   zammad-url: https://zammad.example/#ticket/zoom/4711
   number: "20261014000123"
   title: VPN bricht ab
   state: closed
   priority: 2 normal
   group: 2nd Level
   owner: "[[Julia Agent]]"
   customer: "[[Max Mustermann]]"
   people: ["[[Max Mustermann]]", "[[Julia Agent]]", "[[Lisa Kollegin]]"]
   organization: Kunde GmbH
   tags: [zammad/vpn, zammad/zertifikat]
   created: 2026-10-14T08:00:00Z
   updated: 2026-10-20T09:30:00Z
   closed: 2026-10-20T09:30:00Z
   articles: 4
   zammad-queries: [vpn]
   zammad-updated-at: 2026-10-20T09:30:00.000Z
   zammad-removed: 2026-11-28
   zammad-merged-into: "[[20261014000124 Drucker]]"
   zammad-hash: 9f2c…
   ---
   ```

   **Zammad's tags are written into `tags`, prefixed** (`zammad/<tag>`, owner decision): the
   nested-tag rule (TAG-001, SITE-054) makes `#zammad` find all of them, a Zammad tag never collides
   with the person's own tags, and the tag list and learner treat them as normal tags. The sync owns
   the `zammad/…` entries of `tags` and keeps the person's other entries; a tag Shale's tags cannot
   hold is made link-safe (`zammad/second-level`). Custom ticket attributes
   (the object manager's, untested for tickets; user attributes appear as plain keys) are written as
   `zammad-<name>: value`, and only those listed in the account's "extra fields" setting.
3. **Each article is a heading** (the outline lists the articles, NAV-*):

   ````markdown
   # VPN bricht ab

   ## 1. Max Mustermann, 2026-10-14 08:00, mail

   ```zammad-article
   id: 11
   sender: Customer
   type: email
   internal: false
   from: Max Mustermann <max.mustermann@kunde.de>
   to: support@example.com
   cc: Lisa Kollegin <lisa.kollegin@kunde.de>
   subject: VPN bricht ab
   date: 2026-10-14T08:00:00Z
   attachments: [vpn-client.log]
   ```

   Hallo, seit heute bricht das VPN nach 5 Minuten ab.

   > Am 01.10.2026 schrieb Julia Agent:
   > > Bitte melden Sie sich, wenn es wieder auftritt.

   ## My notes
   ````

   The heading is `<n>. <who>, <date time>, <kind>` with the kind from the article type: `mail`,
   `phone`, `note`, `web`, `sms`, `chat`, and `internal note` when `internal: true`. A fenced block
   `zammad-article` holds the metadata as plain YAML **one per article**: it is plain text in any
   Markdown tool, searchable, and what the card view (5) and the contacts (6) read; there is no
   hidden state. (Alternative: visible bullet lines; see the open points.) The `from`, `to` and `cc`
   lines are the raw header text, so nothing is lost; the people of the article are linked from the
   `people` property, not inside the block.
4. **The body.** Zammad bodies are HTML (`content_type: text/html`) or text. HTML becomes Markdown by
   Shale's own converter (the one of `import/mail_text.rs` for mail, IMP-050, extended for what Zammad
   writes), **dropping** scripts, styles, tracking pixels and hidden content, and **turning
   `<blockquote>` into nested `>` quotes** (one `>` per level, which is what makes quote bars (5.4)
   work), the signature marker Zammad detects (`js-signatureMarker`) into the `-- ` line that
   EDIT-083 folds, and inline images into attachment embeds **at the place of their `<img>`**
   (`<img src="cid:<Content-ID>">`, or the address of Zammad's own download, `/api/v1/ticket_attachment/
   <ticket>/<article>/<attachment>`, ZAM-058; the file is then not listed below the article again). A plain-text body keeps its `>` lines as
   nested quotes. The converter is fuzzed and has a corpus of the exporter's fixtures (DEV-042).
   The text is **kept complete**, including the quoted replies (owner decision; the exporter cut them
   to save space, here the card view limits the height and the deeper quote levels fold, so nothing
   is lost).
5. **Attachments** "as for mail" (IMP-003, IMP-051): each file is saved next to the note, in a folder
   `Zammad-Tickets/data/<YYYY>/<MM>/<number> files/` (the month of the ticket's creation, as its note)
   named `<article id>-<attachment id>-<name>` (link-safe, a
   duplicate gets a number, never overwritten), and linked in the article as `![[…]]` for pictures and
   `[[…]]` for the rest. Files already present with the same size are not downloaded again. The
   **cap is 25 MB per file** (a setting, owner decision); a larger file is not downloaded and the
   article links back to the ticket in Zammad with the file's name and size ("not downloaded:
   name, 31 MB, open in Zammad"). **Inline images are kept** (a pasted screenshot is part of the
   conversation), **except tiny repeated signature logos**: an inline image under 10 KB whose content
   hash was seen in an earlier article is not saved again and its embed is left out (the run counts
   them). Zammad's attachments need the token to have the right to read them (the exporter noted
   failures with limited tokens: measured: the agent token downloads them, 200).
6. **Dates and times** are written as ISO 8601 in UTC (as Zammad gives them) and **shown** in the
   local time zone by the card view; the heading shows the local time at the moment of writing and
   is not rewritten when the zone changes (the `date` in the block is the truth).

**Callouts (#1285, ZAM-134, 2026-12-14).** The body of each article and the lines of its files stand in a callout of its kind
(`zammad-in`, `zammad-out`, `zammad-internal`, `zammad-system`) below the `zammad-article` block, so that scrolling through a ticket shows
what one is reading. The add-on only names the callout; the host writes it and quotes every line. No existing note is converted: an
unchanged article stays in the form it was written in.

### 5. The ticket card view and quote bars

1. **A ticket note is drawn as cards** in the reading view when its `type` is `zammad-ticket` (a
   toggle "Cards / text" in the note's header, remembered per vault; the editor shows the Markdown as
   always and the cards are a view, never a second source of truth). Cards are generated from the
   `zammad-article` blocks and the text under each heading by a pure function
   (`zammad/cards.rs`), so the tests need no window.
2. **A card** has a **header** (from, to, cc, date, kind with an icon, internal marked by a tint and a
   lock, attachments as chips that open the file) and a **body**. The body is **limited in height**
   (default 14 lines; setting) with a fade and "Show all" / "Show less"; the open state is screen
   state, not saved. The newest article is expanded by default, older ones collapsed to the header and
   the first lines (setting). The ticket's front matter is the properties card of EDIT-063 with the
   state, group, owner and tags first.
3. **Quote levels** are a general Markdown feature, **not tickets only**: in the editor's reading
   view, the live preview and the mail view, a `>` block is drawn with a **vertical bar per level**,
   one colour per level (level 1, 2, 3, then the colours repeat after 6), derived from the theme and
   contrast-checked in every theme like the callout colours (ADR-0044), colour-blind safe (the bars
   also differ in width/pattern: TEST by the owner's eyes). Today a quote is one block with one bar
   (EDIT-143 says "the bar of a quote"); the change makes a nested quote a block inside the block.
4. **Fold a level and everything inside it.** The fold marker of EDIT-096 sits at the first line of
   each quote level; folding level 2 hides level 2 and 3 and shows the badge `… n quoted lines`
   (EDIT-082). Folds are state of the screen, and in a mail or ticket note the **second level and up
   start folded** the way a mail note folds its quotes (EDIT-082 extended to `zammad-ticket`). `>`
   levels written as `> >` and `>>` are the same level.
5. **The import makes proper nested quotes** (4.4). Quotes that only exist as text ("Am … schrieb X:"
   followed by an indented reply) are not guessed at; Zammad marks its quotes as blockquotes, and a
   plain-text mail has `>` characters.
6. The card view is also what the **mail view** can reuse later for a thread; not part of this ADR.

### 6. Contacts: a "Zammad contacts" address book that links to the own one

1. **Several address books.** Today there is **one** people folder (PPL-001). An *address book* becomes
   a named folder in the vault settings (`address-books: [{name, folder, kind}]`; kinds `own` and
   `zammad`); the first `own` one is the people folder of PPL-001 and nothing changes for a vault
   that has only it. The "Zammad contacts" book is `Zammad-Kontakte/` (setting; created when the
   first ticket is synced). "All address books" in the privacy rule means every folder of this list.
2. **One note per Zammad user** the tickets name (customer, owner, the people in `from`, `to`, `cc` of
   the articles that match a Zammad user by address; an address Zammad does not know stays a name
   and address in the article, no note). Front matter, from what the API gives an agent token (measured:
   each field):

   ```yaml
   type: person
   source: zammad
   zammad-account: Work
   zammad-user-id: 77
   name: Max Mustermann
   email: max.mustermann@kunde.de
   emails: [max.mustermann@kunde.de, mmustermann@kunde.example]   # Zammad has ONE e-mail per user; the others are addresses seen in the articles for this person, added by the sync
   phone: "+49 30 12345678"
   mobile: "+49 171 1234567"
   department: Einkauf
   organization: "[[Kunde GmbH]]"
   zammad-role: customer            # customer | agent | admin
   zammad-vip: false
   zammad-active: true
   org-user-id: "K-4711"            # the organisation's own user ID attribute (a custom attribute; its name may not end in `_id`, so it is a setting, findings §1)
   own-contact: "[[Hans Müller]]"   # the match in the own address book (below)
   own-contact-match: email         # id | email | name | manual
   ```

   `type: person` keeps what SITE-056 and the people code already do for contact notes; `source:
   zammad` tells the book apart. The `organization` is a link to an organisation note when
   organisation notes are on (an option, see the views): otherwise plain text.
3. **Matching with the own address book**, in this order (the owner's order):
   1. the **organisation's user ID attribute** (the name of the Zammad attribute and of the property
      in the own notes is a setting, e.g. Zammad `employee_no` ↔ own `employee-no`; a Zammad attribute name cannot end in `_id`); equal, case
      ignored, after trimming;
   2. **any e-mail address** of the Zammad user (its `email`, and the addresses the articles show for
      that user: the API has no list of further addresses, findings §1) against any address of the own note (the addresses
      found in the note text, as `Contacts::index` reads them today, PPL-002), lower case;
   3. the **full name**, normalised (`clean_name`: "Müller, Hans" = "Hans Müller", case-folded).

   A match by (3) is taken only when it is **unique on both sides** (one own note, one Zammad user of
   that name); an ambiguous name is not linked and is listed ("2 possible: …") for the person to
   decide. A match by (1) or (2) that finds more than one own note is the same ambiguity. The person
   can **set the link by hand** (`own-contact-match: manual`, which no later run changes) or **cut it**
   (`own-contact: none`). The matching runs after every sync and when an own note changes (the people
   folder is indexed already); it only ever writes the **Zammad note's** `own-contact` and
   `own-contact-match`.
4. **The sync never writes into the person's own notes.** The own address book is the person's data;
   the link is a property of the Zammad note. The **backlink** from the own note comes for free
   (a wikilink in the property is a backlink, LINK-007).
5. **It is always visible that another record with personal data exists.** In the reading view and
   the properties card of an **own** contact note a chip row "Also in Zammad: Work, Einkauf, 12
   tickets" (computed from the index, not stored in the note) links to the Zammad note; on a Zammad
   note a chip "Own contact: Hans Müller (matched by e-mail)" links back. The chip is also in the
   hover peek and in the picker `[[p ` (a small Zammad mark). A matching that finds a Zammad user and
   an own note with different names or addresses shows the difference.
6. **Updating**: a field that changes in Zammad changes in the note (a phone number, a department, a
   new organisation); the previous value is not kept (the file history, SYNC-030, has it). The Zammad
   note is **owned by the sync** like a ticket note, with a `## My notes` section that is kept. A user
   that is deactivated in Zammad stays, `zammad-active: false`.
7. **No contact for "System"** and robots: the filter of `import/people.rs` (`is_robot`) applies, and
   Zammad's system user is skipped.

### 7. Privacy: real data, guarded

1. **Real names and contact data are stored** (the owner's decision); the guards are defaults and
   warnings (plus the optional retention, 3.10), because the data leaves the computer only by publishing, git sync, backup tools and
   sharing a folder.
2. **Excluded from publishing by default**: notes of the types `zammad-ticket` and `person` with
   `source: zammad`, everything under `Zammad-Tickets/` and the Zammad attachment folders, and **every
   note in any address book folder** (6.1) are private types for SITE-056; and the extension: SITE-056
   today only leaves them out of "all notes", while a rule that names the folder still includes them.
   **Proposed change**: a private note is chosen **only** by its own `publish: true` or by the type
   being ticked in the Publishing settings, never by a folder or tag include rule, and the Publishing
   page shows how many notes of private types the rules would have chosen and that they are held back
   (SITE-058's count), so the person sees why a count is smaller than expected. This is the ADR's
   part; the active **personal-data check with "go check, then allow"** is #835.
3. **Git sync (#836, owner decision 2026-11-28)**: Shale's **default ignore rules** (the address books,
   the mail, ticket and chat import folders and their attachments, `Zammad-Tickets/` among them) are
   **on by default** for a new sync, and each one can be turned off (ZAM-011). A **push that would
   send personal data** (those folders, or findings of the #835 check) is **blocked until checked**:
   the person chooses **exclude** or **push anyway (I checked)**, remembered per file until the file
   changes (ZAM-082). The editor, the preview and the already-tracked case are #836's own rows. The
   Zammad account is offered in a release only after #835 and #836 have landed.
4. **Not in the notification text, logs and debug output**: the token never, ticket titles and names
   never in the log files (JOB, SEC-009's rule extended to the Zammad account fields); the key
   recording stays off while the token field is on screen (SEC-009).
5. **Data usage and cleanup** (USE-*): the data usage dialog lists "Zammad tickets of this vault"
   (notes, attachments: count and size) under "Saved", with no delete button (USE-002's rule); the
   device-local state file is a cache that Clear removes (the next run is a seed again, which finds
   the notes by `zammad-id` and rewrites nothing that is equal).
6. **No sending of anything to Zammad**, no telemetry: the client is read-only (1.3) and talks only
   to the account's own server (SOC-015's rule: the token goes only there).

### 8. The test stack: `tests/zammad-env/`

Built like `tests/mail-env/` (a helper script `zammad-env.sh up|status|down|reset`, the machine-wide
lock of DEV-034, pinned image versions, `127.0.0.1` only, a README, env-tests job, ignored `cargo
test` suites that run only in the env job). The stack is the **exporter's dev setup**
(`dev/zammad-dev.sh`: Zammad 7.2.2 from the official zammad-docker-compose at a pinned commit, a
podman patch, Mailpit as the outgoing-mail sink, `bootstrap.rb`, `seed_zammad.py`, `finish_seed.rb`),
copied into Shale's repository (the exporter is the owner's own, MIT; the copied files keep their
notice) and extended with the cases this ADR needs. **Seeded data** (fictional, German as in the
exporter): groups, three organisations, six customers with departments and an org user ID attribute
(made with the object manager), two agents (one with a limited group set), ~20 tickets as in the
exporter, plus the cases of the tests:

| Case | Seed | Test checks |
|---|---|---|
| seed | the tickets of the queries | one note per ticket, front matter, headings, attachments, tags |
| incremental | a ticket changed after the seed | only that note is rewritten |
| **reopened old ticket** | a ticket closed 9 months ago (dates backdated as `finish_seed.rb` does) gets a new article | found by `updated_at:>=…` (ZAM-040) |
| new article | an article on a known ticket | appended, the others byte-identical |
| state, title, tag, owner | each changed | the note follows |
| **merge** | two tickets merged | the note of the source says where (ZAM-043) |
| **vanished** | a ticket deleted by the admin | marked, never deleted |
| out of the query | tag removed | kept, refreshed, not marked |
| attachments | file, picture, inline logo, a large file | saved, skipped by cap, not downloaded twice |
| contacts | users with the three match kinds, an ambiguous name | links as in 6.3 |
| **the 6-month window** | a ticket older than the last sync that changes | found |
| rate limit / 429 | a throttle in front (small proxy) | back-off, `Retry-After`, no partial run recorded |
| bad token / no permission | read-only token without `ticket.agent` | a clear error |

A **fake Zammad** (the exporter's `tests/fake_zammad.py`, in Rust here for unit tests: a small
HTTP server in the style of `social/fake_server.rs`) covers parsing, paging and errors without
podman, as the pretend IMAP server does for mail (`imap_fake_tests.rs`); the podman suite proves
what only a real Zammad shows (field semantics, `updated_at`, search cap). Tests need no real
Zammad and no real data, and the seeded users are fictional (DEV-047: tests never touch the user's
real settings or secrets).

## Consequences

- A ticket is a normal note: link, search, tag, backlinks, boards and the query language work on it
  with no new storage; the cost is that it can be edited, which 3.8 answers with owned parts and a
  conflict copy.
- The sync is read-only towards Zammad and never deletes in the vault; it can fill the vault (a
  query that matches 50 000 tickets). The seed shows the count first and asks for a go-ahead above a
  limit (setting, default 2 000), and the data usage dialog shows the size.
- Quote bars for all Markdown are a visible change in the reading view and the live preview: the
  change touches `reader.rs` and the fold code (EDIT-070, EDIT-082, EDIT-096) and is its own issue
  with its own screenshots.
- Several address books touch the people folder code (`import/people.rs`, the picker, mail
  completion): the first one is the unchanged people folder, so nothing existing changes meaning.
- Personal data of other people is now on disk: the guards reduce but do not remove the risk; #835
  and #836 are what make the rest safe, and the ADR depends on them being built before a release that
  offers the Zammad account (the order of work, below).
- Tickets are deleted in Zammad after 6 months for a reason (often a data-protection rule at the
  owner's workplace). **The owner decided to store them long-term in the vault**; for a workplace
  that requires deletion there is the optional retention (3.10). The exporter's privacy middleware
  (pseudonyms, scrubbing) is not taken over, but the anonymizing of the retention uses the same idea
  (stable pseudonyms) on old tickets only.

## Alternatives

- **One note per article, or one note for all tickets**: rejected; one note per ticket with
  headings keeps a conversation together, gives a useful outline and is what the owner asked for.
- **Store tickets in a SQLite index as the mail view does (`.eml` + index)** and only show them in a
  view: rejected for this source, because the owner wants linkable notes, and because tickets are
  conversations the person annotates; mail is different (huge volume, server is the master).
- **Ticket numbers as the only file name**: stable, but unreadable in the Files panel; the frozen
  title part fixes that, and a number prefix keeps the sort.
- **A privacy middleware as in the exporter** (HMAC pseudonyms, name scrubbing, signature
  cutting): rejected by the owner's decision to store real data; only its pseudonym idea returns in
  the optional retention (3.10).
- **A push by webhook instead of polling**: needs a server Shale does not have; Zammad's
  webhooks are the admin's, not the agent's.
- **Syncing everything the token sees**: rejected by the owner (every agent sees every ticket).

## Decided by the owner (2026-11-28, comment on #834) and the points I settled

The numbers are those of the first draft of the open-points list.

| # | Point | Decision |
|---|---|---|
| 1 | Store real data at all | **Yes**, long-term; plus an optional local retention (delete or anonymize after N months), 3.10, ZAM-046 to ZAM-049 |
| 6 | Article metadata | **One fenced YAML block per article** (4.3); the card view draws it as the header |
| 10 | Name matching | **Only when unique on both sides**; otherwise a "possible match" the person confirms (6.3, ZAM-064) |
| 11 | Several address books | **A named list** (name + folder), changes PPL-001, so later sources add theirs (6.1) |
| 13 | Stricter SITE-056 | **Yes**: a private note is published only by an explicit `publish: true` or a ticked type, never by a folder or tag rule (7.2) |
| 14 | Order of work | **#835 and #836 are both built before the next release** that offers the account (owner go for both) |
| 8 | Tags | **In `tags`, prefixed `zammad/<tag>`** (4.2); no `zammad-tags` |
| 9 | Quotes | **Kept** as nested quotes, deeper levels folded by default, card body height limited (4.4, 5) |
| 15 | Attachments | **25 MB cap** (setting), larger as a link back to Zammad; inline images kept except tiny repeated logos under 10 KB (4.5) |
| 16 | Interval | **Every hour and at start** (3.3) |
| 12 | Devices | **One chosen device syncs**, the others show the notes and say where the sync runs (3.9) |

**Settled by me, for a quick check:**

| # | Point | My choice |
|---|---|---|
| 7 | File name | `<number> <title>`, the title part kept from creation (4.1); confirmed by the owner |
| 17 | Seed size guard | Ask before a sync fetches more than 2 000 tickets (setting) (3.1, ZAM-031); confirmed by the owner |
| 18 | Notification source "Zammad" | **In this epic** (owner, later decision): phase N, ZAM-110 to ZAM-118 |

**The four points only the dev Zammad could answer, now measured** (details and requests in
[`docs/zammad-api-findings.md`](../zammad-api-findings.md); Zammad 7.2.2, an agent token):

| # | Point | Measured |
|---|---|---|
| 2 | User fields | An agent reads **every** user: name, e-mail, phone, mobile, department, organisation (+ `organization_ids`), vip, active, roles, `note`, and **custom attributes as plain keys** (searchable). **One** e-mail per user (no list of more). A custom attribute name may not end in `_id`. Organisations and groups are readable; `object_manager_attributes` is 403 |
| 3 | `updated_at` | **Moves for every change tried** (article, state, tag add and remove, owner, title, priority, link on both tickets, merge on both); `last_contact_*` do not move and are not used. **The incremental query must be `updated_at:[<ISO Z> TO *]`**: `>=` with a time finds nothing |
| 4 | Disappearing | Deleted: **404**; moved to an unreadable group / never allowed: **403**; merged: source stays (**200**, `state: merged`, one article left, `parent` link), the target gets the articles; left the query: still **200**. The search index lags a few seconds |
| 5 | Paging, rate limits | `sort_by=id asc` is stable (used for the seed), default order id desc, `sort_by=updated_at` skips and repeats under change (never used); **no `429`, no `Retry-After`, no rate-limit header** in 600 requests in 13 s; no `per_page` cap seen up to 155 tickets (the 10 000 window is **untested**); the `Date` header is present |

Still untested: the search cap on a big instance, custom **ticket** attributes in `expand=true`, `ticket_history`
(agent permission), Elasticsearch absent, a server that throttles.

**Later decisions of the owner (2026-11-28, #834, #836):** the file name `<number> <title>` (the title part kept from
creation), asking before a sync fetches more than 2 000 tickets, and retention "delete" moving notes to the vault's trash
stand as proposed; **a "Zammad" source in the notification center is part of this epic** (ZAM-110 to ZAM-118; it replaces "later
if wanted"); the address-book views are ready-made Bases and query blocks (Appendix B); and #836's rules are in
7.3 below.

## Order of work: the phases

Each phase is a landable unit with its spec rows and tests (ADR-0001, DEV rules). Start of the first batch
(`dev/batch-2026-11-28`): A, B, D, C+E and F.

| Phase | What | Rows | Needs |
|---|---|---|---|
| **A** | Quote levels: bars per level, folding a level, theme colours | ZAM-020..024 | none |
| **B** | Address books as a named list (name + folder) | ZAM-060 (PPL-001) | none |
| **C** | The stricter SITE-056 (private notes only by `publish: true` or a ticked type), with E | ZAM-080, 081 | none; B for the books |
| **D** | The Zammad client, the fake server, the HTML-to-Markdown converter, the token | ZAM-001..009, 013..019, 024, 084, 086, 087 | none |
| **E** | #835: the personal-data check before publishing, with C | ZAM-083 | C |
| **F** | #836: default ignore rules on, a push with personal data blocked until checked | ZAM-011, 082 | none (best after B) |
| **G** | `tests/zammad-env/` (the dev stack, seed, env suites) | ZAM-088..090 | D |
| **H** | Seed, incremental sync (the range query), notes, attachments, tags, one sync device | ZAM-010, 012, 030..040, 044, 045, 050..057, 085 | D, G; E and F before a release |
| **N** | **Notifications: a source "Zammad tickets"** (new article, newly matching, assigned to me, state change) | ZAM-110..118 | H |
| **I** | Vanished and merged tickets, retention (delete to the trash, anonymize) | ZAM-042, 043, 046..049 | H |
| **I2** | The optional safety nets: refresh of known open tickets, the weekly re-check | ZAM-041 | H (built last; §3.5 shows `updated_at` moves) |
| **J** | Contacts and matching, "also in Zammad" chips | ZAM-061..067 | B, H |
| **K** | The ticket card view | ZAM-100..103 | A, H |
| **L1** | Ready-made views: a person's tickets, the people views (Bases and blocks) | ZAM-070..073, 077 | J |
| **L2** | Departments, organisations, groups and owners, the cards view | ZAM-074, 076 | L1 |
| **L3** | Recurring problems (tags by month, "tickets like this") | ZAM-075 | L1 |

A, B, D, E, F and C are independent of each other and can run in parallel; the Zammad account is offered in a release only
after E and F have landed.

**Phase H as built (#834):** the sync lives in `src/zammad/` (`sync.rs` the runs, `note.rs` the note writer, `attachments.rs`,
`state.rs` the device-local cursor, `job.rs` the background tasks, `account.rs` and `account_ui.rs` the account and Settings →
Zammad). Two rows of the phase stay open on purpose: ZAM-056 (the people are plain text until the contacts of phase J turn
them into links) and ZAM-018 (a query over the search cap is not split by `created_at` yet; the seed fetches in order of the
ticket ids and keeps its place, so a cap is met only by a query the person should narrow).



## Appendix A: rows of existing spec files that would change

Proposed text only; nothing is edited in place (ADR-0001: they change in the same change as the code).

| Row | Today | Proposed change |
|---|---|---|
| **PPL-001** (`features.md`) | Contact notes live in the people folder (setting, default `Adressbuch`). | "…in the **address books** of the vault: a list of named folders (`address-books`); the first one of kind `own` is the people folder, default `Adressbuch`; the other kind is `zammad` (ZAM-060)." The old setting is read as the first entry. |
| **PPL-002** | On import, people are matched to contact notes by any e-mail, else name. | Matching runs against the **own** books only; add: "a Zammad contact is matched by the organisation's user ID, then e-mail, then unique full name" (ZAM-063) as a new row. |
| **PPL-003** | Ticked people get notes and `[[Name]]` links. | New people from an import are **never** made in a `zammad` book; the picker marks a person that is also in a Zammad book (ZAM-066). |
| **SITE-056** (`site-export.md`) | Private types (`email`, `event`, `social-post`, `person`, the people folder) are left out of "all notes" unless ticked. | Add `zammad-ticket`, `person` with `source: zammad`, `Zammad-Tickets/`, **and every address book folder**; a private note is chosen only by `publish: true` or a ticked type, **never by a folder or tag rule** (ZAM-080). |
| **SITE-058** | The page counts the notes the rules choose. | Also counts and names the **private notes held back** (ZAM-081). |
| **SITE-055/057** | Excludes win; `publish:` wins. | Unchanged; `publish: true` on a private note stays possible, and #835 asks before it is published. |
| **SYNC-006** and the sync settings (SYNC-015) | A sync commits every change of the vault but temp files and undo; no ignore rules of its own. | **#836, owner decision 2026-11-28:** Shale's default ignore rules (the address books, the mail, ticket and chat import folders and their attachments, `Zammad-Tickets/` among them) are **on by default** for a new sync, each one can be turned off (ZAM-011); a **push that would send personal data** (those folders, or findings of the #835 check) is **blocked until checked**: the person chooses **exclude**, or **push anyway (I checked)**, remembered per file until it changes (ZAM-082). New SYNC rows are written by #836 itself. |
| **NOTIF-001..028, NOTIF-011, the settings of ADR-0046** (`notifications.md`) | The sources are tasks, calendar, mail, feeds, timer, chat; Settings → Notifications has a line per source. | A source **Zammad tickets** (ZAM-110 to ZAM-118): a new article, a ticket that newly matches a query, a ticket assigned to the owner, a state change (closed, reopened, merged); a line with its own switches in Settings → Notifications; the privacy rule of NOTIF-011 holds (number, title, a name; no text). |
| **QUERY-044..050** (`search-queries.md`) | Bases are read, `shale-query` blocks are drawn. | No change to the engine; the Zammad views are `.base` files and blocks written once (ZAM-070 to ZAM-077). A formula or filter the engine lacks is named in the landing and dropped or replaced by a block. |
| **EDIT-070 / EDIT-082 / EDIT-096** (`links-and-editor.md`) | A quote is one foldable block; a `type: email` note starts with quotes folded; the marker is at the block's first line. | A nested quote is a block inside a block with its own marker and fold; folding a level folds all inside; `zammad-ticket` notes fold from level 2 (EDIT-082 extended); the badge counts quoted lines of the level (ZAM-020 to ZAM-023). |
| **EDIT-143** | The carousel is drawn with "the bar of a quote". | The bar is the one of the first level; unchanged otherwise. |
| **EDIT-016** (live preview) | Draws each line rendered. | A `>` line is drawn with one bar per level (ZAM-020). |
| **IMP-003 / IMP-058** | Properties written once. | Referenced as the model for `zammad-ticket`; no change. |
| **USE-002, USE-004** | "Saved" lists the vault by kind and data outside it. | Adds the line "Zammad tickets of this vault" and the device-local state file as a cache (ZAM-085). |
| **CFG-*** (`vault-and-files.md`) | Settings tabs by domain. | A settings page "Zammad" (accounts, queries with examples, sync, retention, address books; ZAM-001 to ZAM-012, ZAM-046 to ZAM-049); the vault settings `address-books` (a named list, name + folder), `zammad.sync-device` and `zammad.last-sync` (ZAM-044); the account's `retention-months` and `retention-action` are account config (global). |
| **SEC-003 / SEC-011 / SEC-016** | Lists the secrets that go to the keyring. | Add the Zammad token (ZAM-003). |
| **JOB / busy-states** | The inventory of long actions. | Adds "Zammad seed / sync / check" (ZAM-030, ZAM-035). |
| **DEV / BUILD** (`engineering.md`) | The env stacks (mail, caldav, …). | `tests/zammad-env/` joins the stacks, the env-tests job and the lock (ZAM-088). |

## Appendix B: the address-book views

**Decided (owner, 2026-11-28): no fixed screens.** The views below are built as **ready-made Bases and query blocks**
(ADR-0052: `.base` files, QUERY-044 to QUERY-048, and `shale-query` blocks, QUERY-032 to QUERY-038) that Shale writes once
into `Zammad-Tickets/Views/` and into the contact notes, in **three small landings after the contacts** (L1 a person's
tickets and the people views, L2 departments, organisations, groups and owners, L3 recurring problems; ZAM-070 to ZAM-077).
Where this appendix says "a tab" or "a page", read "a base view"; the timeline of the first item is a table grouped by
month, and the dots and the dedicated Address book tab are dropped. What a base cannot express is a `shale-query` block
with a fixed query, or is left out.

What exists to build on: the people folder; the picker `[[p `; backlinks, outgoing links and the
outline of the open note (LINK-007); the query language with `prop:value` and `links:[[X]]` (QUERY-002)
and its filter form; boards whose lanes are queries (BOARD-*, ADR-0034); a view as a sidebar
companion or a tab (ADR-0038); the data of a person is in the notes. **There is no address book view
today**, only notes. The views below are **derived from the notes** (an in-memory index of the front
matter, rebuilt when notes change, like the thread index of ADR-0032), never stored, so they cost no
sync and no conflict, and they work for the own contacts too wherever the property exists.

1. **A person's tickets on a timeline** (the first one the owner asked for). In a contact note's
   reading view a section "Tickets" (and a button that opens it as a tab): tickets where the person
   is `customer`, `owner` or in `people`, newest first, grouped by month, one row each (number, title,
   state chip, group, role of the person, the count of articles), a thin timeline line at the left
   with a dot per ticket coloured by state; a filter "as customer / as agent / cc"; a click opens the
   ticket, a hover shows the first lines (the peek). Built on `links:[[Person]]` + `type:zammad-ticket`.
2. **Ticket count per person**: on the contact note's chip row ("12 tickets, 2 open, last 2026-11-20")
   and as a sortable column in the list view below. Not stored in the note (it would churn the file
   and the git history at every sync).
3. **A list view of an address book** (new tab, "Address book", a ribbon icon like Unlinked notes,
   NAV-072): columns name, organisation, department, e-mail, tickets, last ticket, linked to own
   (a mark); sort by each; a search/filter field using the query language; a switch for **which
   book** (own, Zammad, both) and a mark where an own and a Zammad record are the same person (6.5);
   the persons without a match listed as "only in Zammad" so the person can decide to add a contact.
4. **People of a department**: grouped by `department` (the group header with a count); a click on a
   department filters the list; "Departments" is a second tab of the same view listing the departments
   with the number of people and tickets.
5. **Organisations**: an organisation as an optional **note** (`Zammad-Organisationen/<name>.md`,
   `type: organization`, fields from the API: domain, note, vip, active, shared; the members are the
   backlinks), so "organisation" in a contact is a link and the organisation note's page lists its
   people and tickets (a timeline as in 1). Off by default (an option), because it adds notes.
6. **Groups** (Zammad's ticket groups, not the person groups): a page of a group (from the tickets'
   `group` property, no note needed): open and closed counts, tickets by month, the agents that own
   tickets there. The same board idea: a **board** with one lane per state is a one-line query
   (`type:zammad-ticket group:"2nd Level"`), so tickets can be dragged for the person's own triage
   (a board property, never written to Zammad).
7. **Agents**: the owner and the other agents as people with a role chip; tickets per owner; "my
   tickets" is `owner:"[[Me]]"`.
8. **Recurring problems** (the owner's reason for all this): a view over the `zammad/…` tags and the title
   words: the tags with their ticket counts over time (a small bar per month), "similar tickets"
   under a ticket (same tag, or the best title-word matches by the search index, no AI), and a
   "this came up before" line in the header of a ticket note that lists the three nearest older
   tickets. This is the view that answers "did this come up before?".
9. **What the API makes possible and is not above, ranked by usefulness**: VIP customers
   (`zammad-vip`) as a mark and a filter; the **last contact** per person (from the articles), a
   "not heard from for N months" filter; **co-occurrence** (people who appear together in tickets,
   from the `people` property); a **response-time** line per ticket (first article of the customer to
   the first of an agent, from the article dates; Zammad has `first_response_at` too, and did not move on any change tried); the
   **ticket history** of a note (`/ticket_history/{id}`, untested) for "who changed
   the state when", off by default (more calls per ticket); **mentions and links** between tickets
   (`/links`); **time accounting** (`time_unit`) if the instance uses it. A map of organisations and
   departments as a graph (the existing graph view takes the `organization` link as an edge for free).
10. **Order**: 1 and 2 first (they are the owner's ask and need only the index), then 3 (the list),
    then 4 and 8, then 5 to 7 and 9. All of them are read-only views.

Each view needs a UI test with fixture notes (a person with tickets in several months, two
departments, an own and a Zammad contact that match), and a screenshot in `docs/screenshots/`.

## Appendix C: what the exporter's code taught

From `zammad_archive/zammad.py`, `exporter.py` and its ADRs 0003 and 0006: Authorization header
`Token token=…`; `tickets/search` with `expand=true`, `page`, `per_page=100` returns a **list** of
expanded tickets (older versions: `{"tickets": [ids], "assets": {...}}`), so both shapes are read;
paging stops on a short page or a page with no new id; retries on 429 and 5xx with `Retry-After`;
tags need a **separate call** per ticket; attachments are listed in each article (`attachments`,
inline images are in a separate list and carry a `Content-ID`); the exporter's incremental query
`(<query>) AND updated_at:>now-<N>d` with N = 7 and a per-ticket skip when `updated_at` is equal; the
Elasticsearch cap of about 10 000 hits (ADR 0003); a token only sees the groups of its owner; a
"log" lesson from ADR 0006: **look at real data first** (the inspect command), which is what part 2
does with dummy data. Its seed data (`dev/seed_zammad.py`, `finish_seed.rb` backdating tickets by
`update_columns`) is the base for `tests/zammad-env/`.
