# Spec: Zammad tickets as notes (ZAM)

**IS NOW** = true of the code today · **SHOULD BE** = agreed target. Format: [ADR-0001](../decisions/0001-spec-driven-development.md).
Design: [ADR-0054](../decisions/0054-zammad-tickets.md) (Proposed). Epic: #834 (phase 0: nothing here is built or approved yet;
every row is a draft). Related: #835 (a personal-data check before publishing), #836 (git sync ignore rules and warning).
The dev-Zammad experiments of phase 0 are in [`docs/zammad-api-findings.md`](../zammad-api-findings.md); a row says "measured" where they decided it and "untested" where they did not.
The rows that change existing files are listed in the appendix of the ADR, not edited in place.

## Account, token and client (ZAM-001 to ZAM-012)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| ZAM-001 | **A Zammad account** has a name, the instance URL (`https`; `http` only on this computer), the vault folder (default `Zammad-Tickets`), the queries (ZAM-013) and the sync settings (ZAM-030); it is edited in Settings → Zammad and saved in the global config without its token. (#834) | SHOULD BE | `zammad/account.rs`, `config.rs` | — |
| ZAM-002 | **The check** calls `GET /api/v1/users/me` and shows the user's name, roles and whether the token may read tickets (`ticket.agent`); a refused token, an unreachable or non-Zammad address and a certificate error each show their own message inline, and the dialog shows a spinner while it runs. (#834) | SHOULD BE | `zammad/client.rs`, `zammad/account_ui.rs` | — |
| ZAM-003 | **The token is a keyring secret** like the other accounts' (SEC-003, SEC-011, SEC-014, SEC-016): own keyring entry names, a `Secret`, never in the settings file when the keyring holds it, never in debug output or logs; it reaches `curl` on standard input, never on the command line (SEC-002, SEC-005). (#834) | SHOULD BE | `secrets.rs` (`zammad_*`), `zammad/client.rs` | — |
| ZAM-004 | **Only read requests exist:** the client has no `PUT`, `POST` or `DELETE` of tickets, articles, users or tags; a test lists the methods it can send. (#834) | SHOULD BE | `zammad/client.rs` | — |
| ZAM-005 | **The token goes only to the account's own server**, over `https` (SOC-015's rule), with redirects limited and not followed to another host; attachment and answer sizes are limited. (#834) | SHOULD BE | `zammad/client.rs`, `calendar::dav::request_bytes` | — |
| ZAM-006 | **Retries:** HTTP 429 and 5xx and network errors are retried with back-off up to 5 times, `Retry-After` is honoured (at most 300 s), and a run that still fails keeps its sync point (ZAM-032) and shows the error. Measured: the test Zammad never answered 429 and sends no `Retry-After` (600 requests in 13 s), so this is for a throttling proxy and is tested against the fake server. (#834) | SHOULD BE | `zammad/client.rs` | — |
| ZAM-007 | **Paging** uses `page` and `per_page` (no cap seen up to 155 tickets; the docs say there is one) in a stable order (measured: `sort_by=id&order_by=asc` is stable, `sort_by=updated_at` skips and repeats under change and is never used); a page that brings no new ticket id ends the query; both answer shapes of `tickets/search` (a list with `expand=true`; `{tickets, assets}`) are read. (#834) | SHOULD BE | `zammad/client.rs` | — |
| ZAM-008 | **A token that lacks a right** (users, organisations, links, tags, attachments) does not stop the sync: what could not be read is named in the run's result and the note is written without it. (#834) | SHOULD BE | `zammad/sync.rs` | — |
| ZAM-009 | **The account's secrets and personal fields never reach a log** (the token, ticket titles, names); the key recording is off while the token field is on screen (SEC-009). (#834) | SHOULD BE | `zammad/`, `input_log.rs` | — |
| ZAM-010 | **Removing an account** keeps every note, attachment and contact it made (ZAM-036), clears the token's keyring entry and the device-local state, and says so. (#834) | SHOULD BE | `zammad/account_ui.rs` | — |
| ZAM-011 | **A first Zammad account in a vault with a git remote** says that tickets and contacts will be pushed, and offers (a button, not unasked) to add them to `.gitignore`; the default answer is "exclude" and the dialog needs an answer (#836). (#834) | SHOULD BE | `zammad/account_ui.rs`, `gitsync/` | — |
| ZAM-012 | **The settings page** lists the accounts (add, edit, check, sync now, remove) with the last sync (time, counts or the error), and the account's state is on one line each. (#834) | SHOULD BE | `settings/zammad.rs` | — |

## Queries (ZAM-013 to ZAM-019)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| ZAM-013 | **Only configured queries are synced:** an account holds named queries in the Zammad search syntax; an account with none syncs nothing and says so; there is no "everything the token sees". (#834) | SHOULD BE | `zammad/query.rs` | — |
| ZAM-014 | **Example queries** (a button adds one for editing): by tag, group, state, title words, own tickets (the login from `users/me`), a time range, a text in articles. (#834) | SHOULD BE | `zammad/query.rs`, `settings/zammad.rs` | — |
| ZAM-015 | **A query preview** asks for the count (`only_total_count`) and the first five titles before the query is saved; a failed query shows Zammad's answer. Measured: `only_total_count=true` gives `{"total_count": N}`. (#834) | SHOULD BE | `zammad/query.rs` | — |
| ZAM-016 | **A ticket found by several queries is one note;** `zammad-queries` lists their names. (#834) | SHOULD BE | `zammad/sync.rs` | — |
| ZAM-017 | **A paused or removed query** only stops adding tickets; its notes stay and are still refreshed by id while open (ZAM-041). (#834) | SHOULD BE | `zammad/sync.rs` | — |
| ZAM-018 | **A query over the search cap** (untested here, about 10 000 by the exporter) is told to the person ("narrow the query") and the seed splits it by `created_at` ranges until each part fits. (#834) | SHOULD BE | `zammad/seed.rs` | — |
| ZAM-019 | **A Zammad without a search index** (plain database search) is detected by a probe and the check warns that the full syntax may not work. Untested. (#834) | SHOULD BE | `zammad/client.rs` | — |

## Quote levels (ZAM-020 to ZAM-024; a general Markdown feature)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| ZAM-020 | **A `>` block is drawn with one vertical bar per level** in the reading view, the live preview and the mail view: `>`, `> >` and `>>` are level 2; each level has its own colour, the colours repeat after 6 levels. (#834) | SHOULD BE | `reader.rs`, `editor_preview.rs` | — |
| ZAM-021 | **The level colours come from the theme** and are contrast-checked in every theme like the callout colours (ADR-0044); a theme test fails when a level is too close to the background or to the level next to it. (#834) | SHOULD BE | `callout/colour.rs` or `quote_colours.rs` | — |
| ZAM-022 | **A level folds with everything inside it:** the marker of EDIT-096 sits on the first line of each level; folding level 2 hides level 3 and deeper and shows `… n quoted lines`; the fold is not saved in the note. (#834) | SHOULD BE | `fold.rs`, `fold_ui.rs` | — |
| ZAM-023 | **A `zammad-ticket` note opens with the levels from 2 up folded,** as a mail note folds its quotes (EDIT-082); other notes keep every level open. (#834) | SHOULD BE | `fold.rs` | — |
| ZAM-024 | **The converter makes nested quotes:** an HTML `<blockquote>` inside a blockquote becomes `>` on every line of the level; a plain-text body keeps its `>` lines; the quote marker of the author's own text is not doubled. (#834) | SHOULD BE | `zammad/body.rs` | — |

## Sync (ZAM-030 to ZAM-049)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| ZAM-030 | **A sync is one background task per account** in the busy registry (JOB-*), with progress ("120 of 3 400"), Cancel, and no second run at the same time; closing the window or a failure leaves every note that was written complete. (#834) | SHOULD BE | `zammad/job.rs`, `busy-states.md` | — |
| ZAM-031 | **The seed** runs the query completely ordered by `id`, keeps a cursor (`last_id` per query) in the device-local state, resumes after a stop or failure, and shows the count and asks for a go-ahead above a limit (default 2 000). (#834) | SHOULD BE | `zammad/seed.rs` | — |
| ZAM-032 | **An incremental run** asks `(<query>) AND updated_at:>=<last_ok - margin>`; `last_ok` is the **start** time of the last run without a failed page, taken from the server's `Date` header; the margin is a setting (default one day). Measured: the query is `updated_at:[<ISO8601 UTC with Z> TO *]` (the `>=` form with a time finds nothing), and every answer carries a `Date` header. (#834) | SHOULD BE | `zammad/sync.rs` | — |
| ZAM-033 | **When it runs:** by hand, on start, and every N hours (off, on start, 1/3/6/24 h; default **at start and every hour**). (#834) | SHOULD BE | `zammad/job.rs`, `settings/zammad.rs` | — |
| ZAM-034 | **A ticket whose `updated_at` equals the note's `zammad-updated-at` is not fetched again;** the run counts it as unchanged. (#834) | SHOULD BE | `zammad/sync.rs` | — |
| ZAM-035 | **The result of a run** (new, changed, unchanged, marked removed, failed, files, the rights it lacked) is shown in the settings and once in a message when something failed. (#834) | SHOULD BE | `zammad/job.rs` | — |
| ZAM-036 | **The sync never deletes:** apart from the retention the person switched on (ZAM-046 to ZAM-049), no code path of it deletes, trashes or moves a note, a folder or an attachment; a test scans the module for the calls and allows them only in `zammad/retention.rs`. (#834) | SHOULD BE | `zammad/` | — |
| ZAM-037 | **The local copy follows Zammad:** a new article is appended, a changed one replaced, and state, title, priority, group, owner, tags, organisation, customer and the dates are written into the existing note; rendering is deterministic (the same ticket gives the same bytes, no time of the sync in the note). (#834) | SHOULD BE | `zammad/note.rs` | — |
| ZAM-038 | **The person's own text survives:** the sync owns the `zammad-*` keys, the standard keys of ZAM-050, the title and the article sections; everything else (other keys, `## My notes`, text below the last article) is kept byte for byte. (#834) | SHOULD BE | `zammad/note.rs` | — |
| ZAM-039 | **A note the person edited in a part the sync owns** (the file differs from the hash of what the sync wrote, `zammad-hash`) is written anew and the person's version is kept as a conflict copy (DATA-003, SYNC-008's naming); a note open in a tab reloads (DATA-002). (#834) | SHOULD BE | `zammad/note.rs`, `conflict.rs` | — |
| ZAM-040 | **A reopened old ticket is found:** a ticket older than the last sync gets a new article, a state change, a tag change, an owner change; each moves a field the incremental query uses and the next run updates the note. Measured: `updated_at` moves for all of them (also a link, on both tickets, and a merge, on both), so the plain query finds it; `last_contact_*` do not move and are not used. (#834) | SHOULD BE | `zammad/sync.rs` | — |
| ZAM-041 | **Known open tickets are refreshed by id** each run (a limit per run, oldest checked first) so that a ticket that no longer matches its query, or whose `updated_at` did not move, is still followed; Measured: not needed to find a reopened ticket, so this is a later, optional safety net. (#834) | SHOULD BE | `zammad/sync.rs` | — |
| ZAM-042 | **A ticket that disappears** (a known note, not found by the run) is asked for by id: not found or not allowed is **marked** (`zammad-removed: <date>` and a line "Removed from Zammad on <date>" under the title); a failed search page is no deletion; the mark is cleared when the ticket returns. Measured: deleted is 404, no access is 403, a merged source is 200 with `state: merged`; a ticket that left its query is still 200. (#834) | SHOULD BE | `zammad/sync.rs` | — |
| ZAM-043 | **A merged ticket** keeps its note with `zammad-merged-into` (a link to the target's note when it is in the vault) and the target gets the merged articles on its next update. Measured: the source keeps one article and a `parent` link, and the target gets the source's articles with the same ids, so the source's article list is replaced. (#834) | SHOULD BE | `zammad/sync.rs` | — |
| ZAM-044 | **One chosen device syncs:** the vault setting `zammad.sync-device` (in `.shale/settings.json`) names it, set by "Sync on this device" (only a device that has the token); the other devices never contact the server and show "Synced on <device>, last at <time>" (`zammad.last-sync`, written after a good run) on the account page and in the tickets' header; the notes reach them like any note. (#834) | SHOULD BE | `zammad/job.rs`, `vault_state.rs` | — |
| ZAM-045 | **A seed or a run in a vault without the folder** makes `Zammad-Tickets/` (VAULT-012 names); a folder name that escapes the vault is refused (VAULT-018). (#834) | SHOULD BE | `zammad/note.rs` | — |
| ZAM-046 | **Retention is optional and off by default:** an account setting "delete or anonymize tickets and Zammad contacts older than N months" (1 to 120); "older" is the ticket's `updated` date, a contact's is its last ticket. Turning it on shows how many notes it would touch, asks first, and says that git history and backups keep older copies. (#834) | SHOULD BE | `zammad/retention.rs`, `settings/zammad.rs` | — |
| ZAM-047 | **Delete** moves the ticket's note and its attachment folder to the vault's trash (VAULT-019) and records the id as retired (device-local) so no run fetches it again; it removes nothing else. (#834) | SHOULD BE | `zammad/retention.rs` | — |
| ZAM-048 | **Anonymize** keeps number, title, state, priority, group, dates, tags and the text, replaces names, addresses and phone numbers (front matter, `zammad-article` blocks and the known ones in the text) by stable pseudonyms (`Person-xxxxxx`, a hash with a vault-local salt), removes the people links and the attachment folder (trash), trashes the contact notes of people with no younger ticket, writes `zammad-anonymized: <date>`, and is never fetched or rewritten by the sync again. (#834) | SHOULD BE | `zammad/retention.rs` | — |
| ZAM-049 | **A ticket older than the horizon is not fetched** by the seed or a run; the result says how many were skipped, removed or anonymized; retention runs after each sync in the same task and can be cancelled between notes. (#834) | SHOULD BE | `zammad/retention.rs`, `zammad/job.rs` | — |

## Notes (ZAM-050 to ZAM-057)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| ZAM-050 | **One note per ticket** `Zammad-Tickets/<number> <title>.md` with the front matter of ADR-0054 §4.2 in that order, a key without a value left out; the title part of the name is frozen at creation, and a clash gets a number (DATA-013). (#834) | SHOULD BE | `zammad/note.rs` | — |
| ZAM-051 | **Each article is a heading** `## <n>. <who>, <date time>, <kind>` under the ticket's `# title`; a fenced block `zammad-article` below it holds `id`, `sender`, `type`, `internal`, `from`, `to`, `cc`, `subject`, `date` and the attachment names as plain YAML; the outline lists the articles. (#834) | SHOULD BE | `zammad/note.rs` | — |
| ZAM-052 | **The body is Markdown** made from the article's HTML or text: scripts, styles, tracking pixels and hidden content dropped, links kept, lists and tables kept, the signature marker turned into the `-- ` line (EDIT-083), quotes nested (ZAM-024); the text is kept complete (quotes included). (#834) | SHOULD BE | `zammad/body.rs` | — |
| ZAM-053 | **Attachments** are saved in `Zammad-Tickets/<number> files/` as `<article>-<attachment>-<name>` (link-safe, never overwritten), linked from the article (`![[…]]` for pictures) and not downloaded twice (same size). The cap is **25 MB per file** (a setting); a larger file is not downloaded and the article links back to the ticket in Zammad with its name and size. Measured: the agent token downloads attachments (200); inline images are in the list. (#834) | SHOULD BE | `zammad/attachments.rs` | — |
| ZAM-054 | **Inline images are kept,** except a tiny repeated signature logo: an inline image under 10 KB whose content hash was seen in an earlier article is not saved again and its embed is left out; the run counts them. (#834) | SHOULD BE | `zammad/attachments.rs` | — |
| ZAM-055 | **Zammad tags go into `tags`, prefixed `zammad/<tag>`** (link-safe); the sync owns those entries and keeps the person's other tags; there is no `zammad-tags` key. (#834) | SHOULD BE | `zammad/note.rs` | — |
| ZAM-056 | **The people of a ticket** (customer, owner, the people of the articles that Zammad knows) are properties `customer`, `owner` and `people` as `[[links]]` to their notes in the Zammad contacts book (ZAM-060); a person Zammad does not know stays text. (#834) | SHOULD BE | `zammad/note.rs`, `zammad/people.rs` | — |
| ZAM-057 | **Custom ticket attributes** named in the account's "extra fields" are written as `zammad-<name>`; others are not. Untested for ticket attributes (user attributes are plain keys). (#834) | SHOULD BE | `zammad/note.rs` | — |

## Contacts (ZAM-060 to ZAM-070)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| ZAM-060 | **Address books** are a named list (name + folder; later sources add theirs) in the vault settings (`address-books`, kinds `own` and `zammad`); the first `own` one is the people folder (PPL-001); the Zammad one is `Zammad-Kontakte/` and is made with the first ticket. (#834) | SHOULD BE | `vault_state.rs`, `import/people.rs` | — |
| ZAM-061 | **One note per Zammad user** the tickets name, `type: person`, `source: zammad`, with the fields the API gives (`name`, `email`, `emails`, `phone`, `mobile`, `department`, `organization`, role, vip, active, the organisation's user ID attribute); a field the token cannot read is left out. Measured: an agent reads every user with name, e-mail (one), phone, mobile, department, organisation (+ secondary `organization_ids`), vip, active, roles, note and custom attributes as plain keys. (#834) | SHOULD BE | `zammad/people.rs` | — |
| ZAM-062 | **A change in Zammad changes the note** (phone, department, organisation); a user deactivated in Zammad stays with `zammad-active: false`; the system user and robots get no note (`is_robot`). (#834) | SHOULD BE | `zammad/people.rs` | — |
| ZAM-063 | **Matching with the own address book** in this order: (1) the organisation's user ID attribute (the Zammad attribute and the own property are settings), (2) any e-mail address, (3) the normalised full name; case ignored. (#834) | SHOULD BE | `zammad/match.rs`, `import/people.rs` | — |
| ZAM-064 | **A name match is made only when it is unique on both sides;** otherwise (also an ID or address that fits more than one own note) it is not linked and is shown as a **possible match** that the person confirms (the link then becomes `manual`) or rejects (`own-contact: none`). (#834) | SHOULD BE | `zammad/match.rs` | — |
| ZAM-065 | **The link is kept up to date:** the result is written as `own-contact` and `own-contact-match` (`id`, `email`, `name`, `manual`) on the **Zammad** note after each sync and when an own note changes; a link set by hand (`manual`) or cut (`none`) is never changed by a run; **no run writes into the own notes** (ZAM-067). (#834) | SHOULD BE | `zammad/match.rs` | — |
| ZAM-066 | **It is always visible that another record exists:** an own contact shows "Also in Zammad: …" (chips, with the ticket count, computed, not stored) in the reading view, the properties card, the peek and the picker; a Zammad contact shows "Own contact: …" and how it was matched. (#834) | SHOULD BE | `reader.rs`, `peek`, `link_assist.rs` | — |
| ZAM-067 | **The own address book is never written by the Zammad sync** (a test compares a vault's own notes before and after a run). (#834) | SHOULD BE | `zammad/` | — |

## Address-book views (ZAM-070 to ZAM-079; see Appendix B of the ADR)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| ZAM-070 | **A person's tickets on a timeline** in the contact note's reading view: tickets where the person is customer, owner or in `people`, newest first, grouped by month, a dot per ticket coloured by state, a filter by role; a click opens the ticket. (#834) | SHOULD BE | `zammad/views.rs`, `reader.rs` | — |
| ZAM-071 | **The ticket count per person** (all, open, last ticket) is shown on the contact's chips and as a sortable column; it is computed from the notes and never stored. (#834) | SHOULD BE | `zammad/views.rs` | — |
| ZAM-072 | **An Address book tab** lists the people of the chosen book (own, Zammad, both) with name, organisation, department, e-mail, tickets, last ticket and "also in the other book", sortable, filtered by the query language; people only in Zammad are marked. (#834) | SHOULD BE | `zammad/views.rs`, `main_views` | — |
| ZAM-073 | **Departments:** people grouped by `department` with counts, a click filters; a second page lists the departments with their people and ticket counts. (#834) | SHOULD BE | `zammad/views.rs` | — |
| ZAM-074 | **Organisations** can be notes (`type: organization`, an option, off by default) whose page lists their people and tickets. (#834) | SHOULD BE | `zammad/people.rs`, `zammad/views.rs` | — |
| ZAM-075 | **Groups and agents:** a page per Zammad group (counts by state, tickets by month, owners) and tickets per owner. (#834) | SHOULD BE | `zammad/views.rs` | — |
| ZAM-076 | **Recurring problems:** tags with their ticket counts per month, and "tickets like this" under a ticket by tag and title words (no AI). (#834) | SHOULD BE | `zammad/views.rs` | — |

## The ticket card view (ZAM-100 to ZAM-103)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| ZAM-100 | **A `zammad-ticket` note is drawn as cards in the reading view** (a toggle "Cards / text", remembered per vault); the editor shows the Markdown; the cards are built from the notes' `zammad-article` blocks and are no second source of truth. (#834) | SHOULD BE | `zammad/cards.rs`, `reader.rs` | — |
| ZAM-101 | **A card has a header** (from, to, cc, date in local time, kind with an icon, the internal tint and mark, attachments as chips that open the file) **and a body** limited in height (default 14 lines) with "Show all" / "Show less"; the state of a card is not saved. (#834) | SHOULD BE | `zammad/cards.rs` | — |
| ZAM-102 | **The newest article is open,** older ones show the header and the first lines (a setting); a quote of level 2 and up is folded (ZAM-023). (#834) | SHOULD BE | `zammad/cards.rs` | — |
| ZAM-103 | **A note whose blocks cannot be read** (edited by hand) is shown as plain text with a line saying why; the cards never hide text. (#834) | SHOULD BE | `zammad/cards.rs` | — |

## Privacy (ZAM-080 to ZAM-085)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| ZAM-080 | **Excluded from publishing by default:** notes of type `zammad-ticket`, contacts with `source: zammad`, everything under `Zammad-Tickets/` and the attachment folders, and **every note of every address book folder**; a private note is chosen only by `publish: true` or a ticked type, **never by a folder or tag include rule**. (#834, #835) | SHOULD BE | `site_export/rules.rs` | — |
| ZAM-081 | **The Publishing page counts the private notes the rules would have chosen and held back,** and names the reason. (#834) | SHOULD BE | `settings/publishing.rs` | — |
| ZAM-082 | **Git sync warns** before a vault with these folders is pushed to a remote and offers the ignore rules (the editor and the exact behaviour are #836). (#834, #836) | SHOULD BE | `gitsync/` | — |
| ZAM-083 | **The personal-data check before publishing** (#835) treats the Zammad folders, `zammad-ticket` and `source: zammad` notes as personal data and their attachments with them. (#835) | SHOULD BE | `site_export/` | — |
| ZAM-084 | **Nothing of a ticket or contact is sent to Zammad or to any other service;** the only host the sync talks to is the account's own. (#834) | SHOULD BE | `zammad/client.rs` | — |
| ZAM-085 | **Data usage** lists "Zammad tickets of this vault" (count, size) with no delete button, and the device-local state as a cache that Clear removes. (#834) | SHOULD BE | `data_usage/scan.rs` | — |

## Tests and the test stack (ZAM-086 to ZAM-090)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| ZAM-086 | **A pretend Zammad server in Rust** (like `social/fake_server.rs`) serves tickets, articles, tags, users, attachments, paging, a `404`, a `403`, a `429` with `Retry-After` and a bad token, for the unit tests of the client, paging and error handling. (#834) | SHOULD BE | `zammad/fake_server.rs` | — |
| ZAM-087 | **The converter and the note writer are fuzzed** (DEV-042): any body gives valid Markdown, nested quotes keep their level, the same ticket gives the same bytes. (#834) | SHOULD BE | `zammad/body.rs`, `zammad/note.rs` | — |
| ZAM-088 | **`tests/zammad-env/`** starts a Zammad 7.2 in podman with the seed data of ADR-0054 §8 (from the exporter's dev setup, pinned versions, `127.0.0.1` only, the machine-wide lock of DEV-034, `up`/`status`/`down`/`reset`); the env-tests job and the ignored `cargo test` suites use it. (#834) | SHOULD BE | `tests/zammad-env/` | — |
| ZAM-089 | **The env suites cover:** the seed, an incremental run, a reopened old ticket, a new article, a state/title/tag/owner change, a merge, a vanished ticket, a ticket out of its query, attachments (and the cap), contacts and their matching, the 6-month window, a 429 and a token without `ticket.agent`. (#834) | SHOULD BE | `zammad/env_tests.rs` | — |
| ZAM-090 | **Test data is fictional and tests touch no real settings or secrets** (DEV-047); the stack's tokens are made at `up` and kept in the stack's own folder. (#834) | SHOULD BE | `tests/zammad-env/` | — |
