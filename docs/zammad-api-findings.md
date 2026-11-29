# Zammad REST API: findings from a throwaway Zammad 7.2.2 (phase 0 of #834)

Measured on 2026-11-28 against the exporter's dev stack (Zammad 7.2.2 from zammad-docker-compose, Elasticsearch,
podman, fictional German IT tickets), with the **agent token** of the seeded agent "Julia Agent" (role Agent, groups
1st Level and 2nd Level, not Netzwerk; permission `ticket.agent` only) and, where a change had to be made, the admin
token. Dummy data only; no token or real data appears here. The stack was removed afterwards (containers and volumes).
These answer the **TEST** points of [ADR-0054](decisions/0054-zammad-tickets.md). A real instance may differ in
versions, in Elasticsearch settings and in what the admins changed; the test stack `tests/zammad-env/` (ZAM-088)
keeps these checks repeatable. Requests are `GET`/`PUT`/`POST` with `Authorization: Token token=<token>`.

## 1. User fields an agent token gets

| Question | Answer |
|---|---|
| `GET /api/v1/users/me` | 200: `id, login, firstname, lastname, email, phone, fax, mobile, department, street, zip, city, country, address, web, vip, verified, active, note, last_login, source, out_of_office*, preferences, organization_id` (+ role/group ids) |
| `GET /api/v1/users/{id}` (any user) | **200 for any user, customers and agents**, not only the caller (the docs say "own information"; on 7.2 the agent sees all). Same fields as above plus `organization_ids` (secondary organisations), `role_ids`, `group_ids` (an agent's own groups are visible: `{"2": ["full"], "3": ["full"]}`; a customer's is `{}`) |
| `GET /api/v1/users` | 200, paged, all users |
| `GET /api/v1/users/search?query=…` | 200; finds by name, e-mail, department word, phone (`mobile:*5550100`), **a custom attribute** (`org_userref:K-4711`); `expand=true` adds `organization` (name) and `roles` |
| Fields filled in the seed | only name, e-mail, organisation. `phone`, `mobile`, `department` were empty or `null` until set; set by the admin, all three were then visible to the agent |
| **Custom attributes** | An attribute made by the admin through `POST /object_manager_attributes` + `POST /object_manager_attributes_execute_migrations` (+ restart of the rails server) appears **as a plain key on the user** (`org_userref`) and is readable by the agent and searchable. **A name ending in `_id` or `_ids` is refused** ("*_id and *_ids are not allowed"), so an "organisation user ID" attribute is named something else (here `org_userref`); the Shale setting for it is therefore a free attribute name, never a fixed one |
| Secondary e-mail addresses | There is **no list of further e-mail addresses on a user** in the API (one `email` and `login`); `organization_ids` is the only plural. So "any e-mail address" in the match is the one address, plus the addresses seen in an article's `from`/`to`/`cc` for that user's name |
| `GET /api/v1/organizations`, `/{id}` | 200 for the agent: `id, name, domain, domain_assignment, shared, active, vip, note, member_ids, secondary_member_ids` |
| `GET /api/v1/groups` | 200 for the agent (names of all groups, also those it cannot read tickets of) |
| `GET /api/v1/object_manager_attributes` | **403** for the agent (admin only); so the list of custom attributes cannot be read: the settings take the attribute name by hand and the first user record shows if it exists |

Consequence: the contacts note can carry name, e-mail, phone, mobile, department, organisation (name from `expand`, plus
`organization_ids`), vip, active, role, an extra attribute by name, and the Zammad user id. Notes about a person
(`note`) are visible too and are **not** copied by default (they can hold private remarks).

## 2. Does `updated_at` move?

Each case was done with the agent token on an old closed ticket (`updated_at` months in the past); "found" is the
incremental query of §3 right afterwards.

| Change | `updated_at` | Other fields that moved | Found by `updated_at:[…]` |
|---|---|---|---|
| tag added (`POST /tags/add`) | **moves** | none | yes |
| tag removed (`DELETE /tags/remove`) | **moves** (also when the tag did not exist: a no-op still touches the ticket) | none | yes |
| owner changed | **moves** | `owner` | yes |
| state changed (closed to open) | **moves** | `state` | yes |
| new internal article (`PUT /tickets/{id}` with `article`) | **moves** | `article_count` | yes |
| new customer article (`POST /ticket_articles`, sender Customer) | **moves** | `article_count` | yes |
| title changed | **moves** | `title` | yes |
| priority changed | **moves** | none | yes |
| link added (`POST /links/add`) | **moves on both tickets** | none | yes |
| merge (`PUT /ticket_merge/{source}/{target number}`) | **moves on source and target** | source: `state: merged`, `article_count` 1; target: `article_count` + the source's | yes |
| article edit (`PUT /ticket_articles/{id}`) | the ticket's moved | **the body did not change** (200, but unchanged): articles are immutable for an agent | n/a |

`last_contact_at`, `last_contact_agent_at`, `last_contact_customer_at` and `first_response_at` did **not** move for any
of these (they hold the time of the seed, not of the change), so they are **not** a substitute: they are not needed as
fallbacks, `updated_at` is the one field, and it also moves for a pure tag change, a link, and a merge. The
"refresh known open tickets" and the weekly re-check of ADR-0054 §3.5 stay as cheap safety nets (a missed run, a
search-index lag, an admin's direct database change) but are no longer needed to find a reopened ticket.

## 3. The incremental query: syntax matters

| Query | Result |
|---|---|
| `updated_at:>=2026-11-27` | works (a date only) |
| `updated_at:>=2026-11-28T00:00:00Z` | **returns nothing** (the time with colons breaks the `query_string` range; quoting does not help) |
| `updated_at:>"2026-11-28T17:00:00Z"` | nothing |
| **`updated_at:[2026-11-28T17:28:00Z TO *]`** | **works, to the second** (inclusive); `…T17:28:00.000Z` works too; a space instead of `T` does not |
| `updated_at:[<from> TO <to>]` | works |
| `updated_at:>now-1d`, `>now-2h`, `>now-3m`, `>now-90s` | work (relative to the server's clock) |
| `(tags:a OR title:*VPN*) AND updated_at:[… TO *]` | works |
| `created_at:>now-30d` | works |

So the sync writes **`(<query>) AND updated_at:[<ISO8601 UTC with Z> TO *]`**, not `>=` with a time. The server is
the clock: relative `now-Nm` needs no clock sync at all and could replace the margin; the absolute form uses the `Date`
header of the last response (present on every answer) minus the margin.

**Search index lag.** After a change the search index took a few seconds (more than 3, fewer than 8) to follow for a
group move; a tag search followed at once. A run that starts right after a change may not see it, so `last_ok` is the
**start** of the run and the margin (one day by default) makes the next run find it.

## 4. How a ticket disappears

| Case | What the agent token sees |
|---|---|
| **Deleted** (admin `DELETE /tickets/{id}`) | `GET /tickets/{id}` **404** `Couldn't find Ticket`; `ticket_articles/by_ticket/{id}` 404; not in the search. A ticket id that never existed answers the same 404 |
| Agent `DELETE` | **403** (only an admin can delete) |
| **Merged** | the source stays: **200**, `state: merged`, `updated_at` moved, **one** article left (a system note), links `parent` to the target; the target gets the source's articles (the same article ids, now with the target's `ticket_id`) and a `child` link; `state.name:merged` finds the source. So after a merge the same article ids are on **both** notes until the source is rewritten: the sync must replace the source's article list, and not treat the ids as new |
| **Access lost** (the ticket moved to a group the agent cannot read) | `GET /tickets/{id}` **403** `Not authorized`; the articles 403; the search stops listing it after a few seconds (just after the change it still listed it once). Indistinguishable from "never allowed" (a Netzwerk ticket the agent never could read is also 403) |
| **No longer matching the query** (tag removed) | not in the search any more; `GET /tickets/{id}` **200** |
| `GET /tickets` list | paged (`per_page=100`, `page=2` gave the remaining 55), the same visibility |

So the rule of ADR-0054 §3.6 holds: **404 means deleted, 403 means lost access (or deleted rights), `state: merged` means
merged**; the notes of 404 and 403 are marked "removed from Zammad" (the text says "deleted or no longer
accessible"), a merge is a state, and a ticket that left a query is simply still readable.

## 5. Search, paging and rate limits

| Question | Answer |
|---|---|
| `per_page` | accepted at 10, 100, 101, 150, 200, 500, 1000 and 100000 (155 tickets existed, all returned for 200 and up): **no cap seen up to 155**; the docs say there is a hard maximum without naming it. The test did not create the thousands of tickets needed to reach the Elasticsearch window of about 10 000 hits (open: the real instance) |
| Result shape | `tickets/search` with `expand=true` is a **list of tickets**; without it also a list (of the plain objects, with ids); `with_total_count=true` gives `{"records": […], "total_count": N}`; `only_total_count=true` gives `{"total_count": N}`; `limit=7` works |
| **Default order** | **newest id first** (id descending), the same on every page; no overlap, no gap when a ticket was touched between two pages |
| `sort_by=id&order_by=asc` | stable, **155 of 155 unique, in order**; a new ticket (highest id) joins at the end, so a seed that pages by id never skips or repeats. **Recommended for the seed** |
| `sort_by=updated_at` | **not stable while tickets change**: after one ticket was touched between page 1 and page 2 one ticket was missed and one repeated. Not used for paging |
| Page beyond the end | 200 with an empty list |
| Search for text in articles | `article.body:word` works |
| **Rate limits** | 600 requests in 12.8 s from 8 threads: **all 200**, **no `429`, no `Retry-After`, no `X-RateLimit-*` header**. The default instance does not throttle the API; an operator's proxy may (the client keeps its `429`/`Retry-After` handling, tested against the fake server) |
| Response headers | `Date`, `ETag`, `Cache-Control`, `X-Request-Id`, `X-Runtime` and the usual security headers; `Date` is the server clock for `last_ok` |
| Speed | creating 140 tickets one by one took 146 s; reading is fast (a search page of 100 tickets and 600 `users/me` calls at about 47 per second) |

## 6. Articles, attachments, tags

| Question | Answer |
|---|---|
| Article fields | `id, ticket_id, type, sender, internal, from, to, cc, subject, body, content_type, created_at, updated_at, created_by, message_id, in_reply_to, attachments, preferences, origin_by_id, detected_language, time_unit` |
| `from` | the display form of an agent reply is `Julia Agent via Support <support@example.com>` ("via <group>"), so the name part is not the user's name; match by address |
| HTML bodies | `content_type: text/html`; quotes are `<blockquote type="cite">…</blockquote>` as the exporter's tests assumed; signatures carry the marker class |
| Attachments | listed in `attachments` with `id, filename, size, preferences` (`Mime-Type`; inline images have `Content-ID` and `Content-Disposition: inline`); **inline images are in the list too** on 7.2; `GET /ticket_attachment/{ticket}/{article}/{attachment}` with the agent token: **200**, the declared size, `Content-Type` and a `Content-Disposition` with the file name |
| Tags | **not in the ticket**, not in `expand=true`: one `GET /tags?object=Ticket&o_id=…` per ticket (`{"tags": ["vpn", …]}`), as the exporter did |
| Custom ticket attributes | not tested (needs another migration round); user attributes appear as plain keys (§1), ticket ones are expected to |

## 7. Notes on the stack itself

- `dev/zammad-dev.sh up` took about 6 minutes from cold, with images pulled, to a seeded instance; it needs the rails
  server restarted after an object manager change (about 30 s).
- The seed backdates `created_at`/`updated_at` with `update_columns` but not `last_contact_*`, so those fields show the
  time of the seed. `tests/zammad-env/` must backdate them too if a test depends on them (none should, §2).
- Elasticsearch must be up for the search syntax; without it the searches above would not work (not tested).

## 8. A token without `ticket.agent` (measured in `tests/zammad-env/`, phase G)

A personal token of an agent that has another permission only (`user_preferences.access_token`) is **not refused**:

| Request | Answer |
|---|---|
| `GET /users/me` | `200`, the roles still say `Agent` (so the roles alone do not show the missing permission) |
| `GET /tickets/search?query=…` | `200` with an **empty list** (`only_total_count`: `0`), never an error |
| `GET /tickets/{id}`, `/ticket_articles/by_ticket/{id}`, `/tags?object=Ticket&o_id={id}` | `403 Not authorized` |
| `GET /users/{another id}` | `403 Not authorized` (every user is readable with `ticket.agent`, §1) |
| `GET /users/{its own id}` | `200` |

So a check that only calls `users/me` or a search says "fine" and the sync finds nothing. A request that tells the two
apart is `GET /users/<another user>` (`1`, the system user, always exists): `200` with `ticket.agent`, `403` without.
A customer's token (`ticket.customer`) is a customer by role and searches only its own organisation's tickets.

The same stack showed that `PUT /ticket_merge/{source id}/{target number}` takes the **number** of the target ticket,
not its id; with an id the call answered without an error status and merged nothing, so the seed checks the `result` of the answer.
