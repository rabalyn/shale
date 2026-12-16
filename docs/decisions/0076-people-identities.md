# ADR-0076: People and identities: one person note per human, sources attach identities

- **Status**: Accepted (owner, 2026-12-13: "Yes, #1253 all accepted"; every recommended option of decisions 1 to 12 stands, 13 and 14 were answered earlier the same day). Nothing is built yet
- **Date**: 2026-12-13
- **Specs**: PPL-028 to PPL-038, EXT-188, EXT-189, EXT-245 (all SHOULD BE). Touches PPL-001 to PPL-004, PPL-022 ([`docs/spec/features.md`](../spec/features.md)), ZAM-038, ZAM-060 to ZAM-067 ([`docs/spec/zammad.md`](../spec/zammad.md)), EXT-111, EXT-114 to EXT-116 ([`docs/spec/addon-api.md`](../spec/addon-api.md)), LINK-020 to LINK-022 (aliases), VAULT-013, VAULT-016 (rename rewrites links)
- **Issues**: #1253 (this decision; its corrected body is the plan followed here), #1237 (CardDAV add-on, whose interfaces follow this record), #1255 (LDAP lookup add-on, read-only), #1215 (calendar attendees), #1211 (`merge_owned`, the owned-keys merge), #1187 and ADR-0070 (person colours), #1204 (person link flow), #1254 (Exchange through DavMail)
- **Builds on**: [ADR-0056](0056-addon-api-source-protocol.md) (add-ons draw nothing and never read the vault), [ADR-0058](0058-addons-folder.md) (what a source brings lives below the addons folder), [ADR-0070](0070-person-colours.md) (one colour per person, resolved by the core)
- **Related**: ADR-0074 and ADR-0075 are reserved for other work

## Context

The goal of #1253: `[[Jane Doe]]` means the same address-book note everywhere. Today one human can be
several notes, and one has to remember which holds what ("split brain"):

- **The own note** in an `own` address book (PPL-001, `Adressbuch/`). The person writes it, mail import
  makes it for a ticked sender (PPL-003), the `[[` picker and the new-person flow make it (LINK-042,
  PPL-022 to PPL-026). The colour lives here (ADR-0070). Nothing syncs into it.
- **The Zammad contact notes**: the add-on's family `contact`, an address book of kind `zammad` below the
  addons folder (EXT-111, EXT-114, ZAM-060, ZAM-061): one note per Zammad user, `type: person`, keys
  `emails`, `phone`, `mobile`, `department`, `organization`, `zammad-*` owned by the sync (ZAM-038), the
  rest of the note the person's. The add-on **never reads or writes the own notes** (ZAM-067).
- **The matching** (EXT-115, `src/contacts/`, ZAM-063 to ZAM-065): the host matches a Zammad note to an own
  note by organisation user id, then e-mail, then unique full name, and writes the result **on the Zammad
  note** (`own-contact`, `own-contact-match`, `own-contact-possible`). A doubtful match is a suggestion
  to Confirm or Reject (ZAM-064); a link made by hand or cut with `none` is never changed by a run. "Also
  in Zammad" is computed from the index (ZAM-066).
- **Mail, calendar, Matrix** have no person notes. Import, attendees and organizer are matched to a person
  note by any e-mail address found in the note, else by name (PPL-002, `import/people.rs`); chat colours
  match any `@user:server` in the note (PPL-016). No list of a person's addresses or ids is stored:
  matching greps the note.
- **Duplicates have no tool.** Rename rewrites links (VAULT-013, VAULT-016) and `aliases:` gives a note
  other names (LINK-020), but nothing joins two notes, so links, colours and the 90-day link count
  (ADR-0070) split.

CardDAV (#1237: each server address book into its own folder, photos to the media folder, a deleted
contact's note kept and marked, lists of e-mails and phones, organisation, role, address, birthday) and
LDAP (#1255) would each add one more note and one more matching.

## The plan of #1253 (the issue wins where the first brief differed)

- **The person note is the person.** Sources (Zammad, CardDAV, mail, Matrix, calendar attendees, later
  LDAP) attach **identities** to it, written like `identities: [zammad:<id>, carddav:<book>/<uid>,
  mailto:..., matrix:..., ldap:...]`, and keep their synced fields in **keys they own** (the owned-keys
  idea of #1211, `merge_owned`). The body stays the person's.
- **Matching** by mail address and phone first; if unsure, **ask once** ("same person as ...? Merge /
  keep separate") and **remember the answer**.
- **"Merge into..."** moves the identities into the chosen note; the other note becomes an alias or a
  redirect, so old links still land on the same person.
- **One view:** a panel per source (tickets, card fields, recent mails, meetings, chats).
- To decide: ownership per field, conflicts, a contact deleted at its source, colours.

The issue differs from the first brief in these points: the attach point is an **`identities` key on the
person note** (the brief had it on a record only); source fields live in **owned keys of the person note**
(the brief left it open between namespaced and shared keys); an unsure match is **asked once and
remembered**; the merged note is **an alias or a redirect**; **LDAP creates or links a person note with an
`ldap:` identity**, keeping the results in memory only. Where the issue is silent this ADR adds a
proposal, marked as such.

## Decisions

Each decision gives the options, a recommendation (R) and its cost. 1 to 5 are the five questions of
#1253; 6 to 9 the rest of what the owner asked for.

### 1. Field ownership

**What the person themself owns:** the plain keys and all the text of the person note (`name`, `emails`,
`phones`, `org`, `role`, `address`, `birthday`, `matrix`, `aliases`, `colour`, `groups`, anything the
person adds). A source never writes them.

**Options:**

- **A. Namespaced owned keys in the person note, plus `identities` (the issue's plan; R).** A source's
  fields sit in keys of its own prefix (`zammad-department`, `carddav-org`, `carddav-birthday`,
  `ldap-department`; the prefix convention of ZAM-038 and EXT-111's owned keys), written by the **host**
  from the add-on's identity records with the `merge_owned` rule (only the owned keys change, everything
  else byte for byte, one write, the conflict copy of DATA-003 when the file changed meanwhile). The
  `identities` list is the attach point; it holds one entry per identity, and is written by the host when
  a match is confirmed or automatic (decision 6), never by an add-on. The add-on itself still writes only
  its own family notes (the retention, the ticket links and the anonymize of ZAM-048 stay as they are) and
  never reads or writes an own note (ZAM-067 is not weakened: it is the host that projects).
- **B. Shared keys with provenance.** `emails: [a, b]` merged from every source with a sidecar saying who
  gave which value. Rejected as default: the person's own edits and the syncs share one list, and "who
  owns this value" needs a sidecar that can drift.
- **C. Nothing written into the person note.** Source data stays only in the source's identity note, the
  attachment is a key on it (today's `own-contact`), the panels are computed (ZAM-066 style). The lightest
  option and keeps ZAM-067 literally, but the person note shows nothing without the index and "one note
  per human" stays two files; it is **not** what #1253 asks for.

**R: A, with four guards that are part of the proposal, not optional:**

1. The host writes only keys with a **registered source prefix** and the `identities` key; never a plain key.
2. **Every exporter leaves source-owned keys out** (site, PDF, TeX, Typst, Word, XWiki, git-sync front
   matter keep to an allow-list of the person's keys): without it a ticket system's `zammad-vip` or a
   birthday from an address book would be **published with the person note** (SITE-003 to SITE-010,
   ADR-0070 §7). This is the main risk of A.
3. The source's keys are written **after** the person's own, in one block order, and a **sync never
   rewrites a note while it is open with unsaved typing** (the window's existing guard, EXT-118).
4. A deleted or anonymized identity (ZAM-048) removes **its owned keys** and its `identities` entry from
   the person note, not the note.

*Costs of A:* the host starts to write into a note the person edits (ZAM-067 becomes "no add-on writes an
own note; the host writes only owned keys"); two copies of source data exist (the family note and the
projection); anonymize and retention must scrub both. *Costs of C:* see above; it is the fallback if the
owner finds the guards too heavy.

**How note layouts (EXT-111) fit.** An address-book family declares, in its layout, an `identity` table:
the key that holds the source id, the prefix of its owned keys, and a map from its keys to the shared
vocabulary of decision 8 (Zammad: `phones = ["phone", "mobile"]`, `org = "organization"`,
`role = "department"`). The host builds the projection from that map. A new contact kind (`carddav`) is
added to the closed set of EXT-114, as that row requires for a new contact source.

### 2. Source conflicts

With A no source overwrites another source or the person: each source's fields are in its own prefix.
Only the **effective value** shown can be in doubt.

- **Lists** (`emails`, `phones`, `matrix`, `urls`): the **union**; the person's own values first, each with
  the sources that have it.
- **Single values** (`name`, `org`, `role`, `birthday`, `photo`): the person's own plain key if present,
  else the first identity in the **source order** (a vault setting; proposed default: curated address
  books (CardDAV, LDAP), then Zammad, then observed sources (mail, calendar, Matrix): a person writes an
  address book about a person, an agent a ticket system, a sender a mail header).
- **Shown:** the effective value, and a marker "also: Hans Mueller (Zammad)" that opens the panels. A
  differing **birthday** shows both with a warning and is never silently chosen.
- **A source never overwrites the person's edit.** Adopting a source value is the person's act: "Take into
  this note" on a panel field writes the plain key (one undo step); from then on the person's value wins
  and the panel says "differs".
- Alternatives for single values: newest change wins (vCard and LDAP give no trustworthy times); show
  all, pick none (honest, noisier). *Cost of R:* a bad default order shows a stale name until the person
  takes one.

### 3. A contact deleted at its source

(#1237 default 3: kept and marked, never deleted.) For every stored source:

- The identity stays in `identities`, its owned keys stay, and one owned key says `deleted` with the date
  (`carddav: deleted` is #1237's; the layout's `state_key` and `gone_value` name it). Its panel is greyed:
  "deleted at <source> on <date>".
- Matching keeps its addresses (a mail from an old address still finds the person), but a deleted identity
  no longer provides the **effective single value** of a field.
- **One source left:** nothing changes for the person.
- **None left:** the person note **stays**. It is the person's own (text, links, colour); no source may
  take it away, and a note Shale made itself is not deleted either. A filter lists "People with no live
  source".
- **Forget** (on request, with confirmation) removes the identity's entry and owned keys from the person
  note and retires the add-on's family note through the retention path (EXT-102, EXT-117).
- A contact that **reappears** (same id) clears the mark.
- Rejected: delete the identity at once (loses the last seen data, breaks #1237); delete the person when
  nothing remains (deletes the person's text).

### 4. Aliases for merged notes ("Merge into...")

An action on **person notes** of own address books (a family note of a source is never merged; two source
records of one human are two identities of one person). In one undoable step with a preview:

1. **Identities move:** the old note's `identities` entries and owned keys go to the winner; the host
   re-projects them (decision 1). Matching decisions move too (the remembered answers of decision 6).
2. **Links:** every link to the old note is rewritten to the winner by the rename routine (VAULT-016, every
   link form VAULT-041); an unlabelled link becomes `[[Winner|Old name]]` so the text still reads as written.
3. **Aliases:** the old **file name, title and its own `aliases`** are added to the winner's `aliases`
   (LINK-020): `[[Old Name]]` still resolves, completion offers `Old Name -> Winner` (LINK-021), unlinked
   mentions find the old name (LINK-022).
4. **Provenance:** the winner gets `merged-from: [<old path>, ...]` with the date (text, not links, so no
   backlink to a gone file).
5. **Text and keys:** the old text is appended under `From <old name>`, never dropped; list keys are
   unioned; a plain single key that differs keeps the winner's and the old value goes into the appended
   section: nothing is lost, nothing silently chosen.
6. **The old file:** to the vault trash (recoverable). Options for what the issue calls "alias or
   redirect": **(a) trash + aliases (R)**; **(b) a redirect stub** `merged-into: [[Winner]]` (links keep
   working with no rewrite, but a ghost per merge stays, the graph has two nodes, the colour count
   splits again); **(c) links only** (a later `[[Old Name]]` is a red link).
- **Backlinks** of the winner show every note that linked to either, with the label as written; the old
  note has none. A merge can touch many notes (as a rename does; its undo holds).

### 5. Person colours (#1187, ADR-0070)

- `colour` is a plain key of the person: the person's. Group colours stay with the groups (#1183). Sources
  **never supply a colour** (add-ons draw nothing; vCard and LDAP have none), so "which source's colour
  wins" has no case.
- **After a merge:** the winner's colour stays; if it had none, the old note's moves over; if both had
  one, the winner's wins and the preview offers the other. Groups are unioned, the winner's first.
- **Automatic colours:** links to both notes now point at the winner, so its 90-day count is the union of
  distinct notes. The winner keeps its sticky slot; if it had none, the old note's slot moves
  (ADR-0070 §4); the old entry leaves the cache.
- A link to a **source's family note** (a ticket's `customer: [[contact]]`, ZAM-056) resolves to **its
  attached person** for colour, graph node and counting (`person_of(note)`, one lookup for PPL-013 to
  PPL-017), and to itself when unattached.

### 6. Matching

**Normalising (computed keys, never written over the person's text):**

- **E-mail:** trim, strip `mailto:`, lowercase, IDN domain in Unicode form. No `+tag` stripping and no
  provider dot rules (a heuristic wrong for some hosts): an address differing only so is a suggestion.
- **Phone:** **E.164** (`+` and digits): drop spaces, dashes, brackets, dots and an extension (`x`,
  `;ext=`); `00` becomes `+`; a number with one leading `0` takes the vault's **default country code** (a
  setting, default from the locale; unset means not normalised and not matched). Equal E.164 is a match.
  **No crate decided here:** a libphonenumber port carries megabytes of metadata (#1118); a small own
  normaliser covers the cases, and a crate is a separate decision after the research of maintainers, age
  and size.
- **Name:** as today (`Last, First` read as `First Last`, case ignored, NFC); never enough alone.
- **Matrix id, organisation user id, source id:** exact string.

**Automatic or asked:**

| Evidence | Result |
|---|---|
| Same source and id (a re-sync) | the existing attachment |
| Organisation user id equal (ZAM-063 step 1) | **automatic** |
| E-mail equal, one person on each side, names equal or one empty | **automatic** |
| E-mail equal but names differ, or it fits two or more | **asked once** (the "possible" of ZAM-064) |
| A phone equal | **asked once**, never automatic |
| Name equal, unique on both sides, nothing else | **asked once** |
| Two person notes sharing an address or number | **duplicate hint**, offering "Merge into..." |

"Asked once": a panel "Possible: same person as ...?" with **Merge / Keep separate**; the answer is
**remembered** (a merge by the identities moving; "keep separate" as `not-same-as` on both notes, as the cut
of ZAM-065 is today) and a run never asks again nor changes it. "Automatic" only attaches the identity (an
`identities` entry and the owned keys); it copies nothing into the person's plain keys and Reject undoes it.

**False positives:** shared and role addresses (`info@`, `support@`, `sales@`, lists; the robot list of
PPL-002 is the start) are never automatic, and an address seen on two or more different names in the vault
loses automatic power; family phones and landlines are never automatic; a reused address of a leaver stays
a question while the names differ.

### 7. The view of a person

- The note opens as today: the card on top with the **effective values** and the "also:" marker, the
  colour row (ADR-0070), then the text.
- **A panel per attached identity**, collapsed to a header (source, account or book, "synced 3 h ago",
  state). Open: the fields as last seen, read-only; per field **Take into this note**; **Open in <source>**
  where the source has a web address (EXT-125). A source's own text (the vCard note, a Zammad note) is
  shown apart from the person's text.
- Panels for **observed** sources (no family note): mail (addresses seen, counts, last mail), calendar
  (meetings, #1215), Matrix (id, display name, chats), tickets for Zammad. Action: **Add this address /
  id to this person** (writes the person's `emails` or `matrix`).
- **Editable:** the person's card and text only; a source panel is read-only in the first version (write
  back to CardDAV or LDAP is a later decision with its own conflict rules). Every value is untrusted text
  drawn through the host's inert-text rule (EXT-116).

### 8. Interfaces: what CardDAV (#1237) and LDAP (#1255) must deliver

One **identity record**; each field's provenance is structural (it is inside one identity).

```
identity {
  source:   "carddav" | "zammad" | "ldap" | "mail" | "matrix" | "calendar"
  account:  string      // the account or address book
  id:       string      // stable: CardDAV UID, Zammad user id, LDAP entryUUID, Matrix id, normalised address
  kind:     "stored" | "observed"
  state:    "present" | "gone" (+ gone_at)
  revision: string      // etag / updated_at / modifyTimestamp
  fields: {             // closed vocabulary; every value untrusted text (EXT-116)
    name, emails[], phones[], org, role, address, birthday, photo, note, urls[], matrix[]
    <source>.<key>      // source-only (zammad.role, zammad.vip): shown, never matched
  }
}
```

The `identities` entry on the person is its address: `<source>:<account>/<id>` (`mailto:` and `matrix:`
for the observed ones).

**#1237 must:**

1. Declare each server address book as a family with `address_book: {kind: "carddav", name}` and a folder
   per book.
2. Write each contact as a family note with an id key (`carddav-uid`), the account/book key, the vCard
   `REV` or etag (`carddav-etag`) and the vocabulary keys as plain list-valued keys (`emails`, `phones`,
   `org`, `role`, `address`, `birthday`, `photo` as a media link); the vCard note in its own fenced section.
   All **owned** by the sync, and none of the matching's keys (`own-contact*`, `not-same-as`, `identities`),
   which the host already refuses (EXT-114).
3. Declare the layout's `identity` table (decision 1) with the delete mark (`state_key = "carddav"`,
   `gone_value = "deleted"`).
4. Never read a person note, never match, never decide an attachment; the host does.
5. Photos to the media folder; the person's own `photo` is untouched.

**Zammad** changes only its layout (the `identity` table); its notes keep their shape.

**LDAP (#1255)** is a lookup with no sync, so it delivers the same record from one request,
`identity/find {query}` (an optional protocol feature `identities`). Results stay **in memory** and show as
hits in `[[` and `@`. **Picking one creates or links the person note** and writes the `ldap:` entry of
`identities` and the `ldap-*` owned keys through the host. It never matches, never writes a note itself,
never writes to the directory.

**Mail, calendar and Matrix** stay core code and produce observed identities from the index; the match
looks at the person's plain keys **and** the addresses of the attached identities.

### 9. Privacy and migration

**Privacy.** No source sees another's data:

- An add-on never reads the vault, a person note or another source's data (EXT-020, EXT-072); the host
  matches and projects; an add-on gets no match result and no other source's addresses (EXT-094's
  principle: the host holds what a source must not see).
- The data of two sources meets only in the host and on the person's screen, never in a message to an
  add-on.
- Source-owned keys are kept out of every export (guard 2 of decision 1); a link an export turns into
  plain text has no colour (ADR-0070 §7).
- An LDAP query is the person's typing; results are not kept.

**Migration of today's notes.**

- Zammad family notes keep their shape. The host adds the matching person's `identities` entry from the
  existing `own-contact` link (the reverse of today's direction), once, then projects owned keys; it
  keeps `own-contact*` while the family needs them. An unattached note stays as it is.
- Own person notes gain `identities` and owned keys only through a confirmed or automatic match, never
  by a bulk rewrite; their plain keys are unchanged.
- Existing duplicates appear as **duplicate hints** with "Merge into...", never merged on their own.
- Colour caches keep their slots.
- A CardDAV contact with no person is **not** turned into a person note on its own: a family note acts as
  its own person until attached (as a Zammad note does today); "Make a person" or the first link (PPL-003
  style) makes the own note and attaches. One person note per contact at once is rejected for the first
  version (hundreds of unasked notes; ADR-0070 refused a colour for every contact for the same reason).

## Consequences

- One resolver, `person_of(note)`, serves every place that shows a person; the index keeps the
  identity-to-person map and the effective values.
- ZAM-067 becomes "no add-on writes an own note; the host writes only registered owned keys and
  `identities`".
- Spec rows (all SHOULD BE, flipped to IS NOW by the lanes that build them): PPL-028 (export allow-list),
  PPL-029 (field ownership), PPL-030 (own keys, "Take into this note"), PPL-031 (effective value),
  PPL-032 (deleted at source), PPL-033 (merge), PPL-034 (colours in a merge), PPL-035 (matching),
  PPL-036 (the view), PPL-037 (person on demand), PPL-038 (migration); EXT-188 (identity record and
  layout table), EXT-189 (privacy), EXT-245 (the host writes the owned keys). Still to do in the lanes: a
  guide note, the settings (source order, default country code), the closed kind `carddav` in EXT-114.
- Later: write back to CardDAV and LDAP, a "split a person" action, a setting that makes person notes for
  every contact, DavMail needs nothing more (#1254).

## What the owner decided

On 2026-12-13 the owner answered "Yes, #1253 all accepted": every recommended option of decisions 1 to 12
stands. Decisions 13 and 14 were answered earlier the same day.

1. **Where source data lives.** Decided by the owner: A, the `identities` key and the owned keys in the
   person note, with the four guards (PPL-029, EXT-245).
2. **Single-value conflicts.** Decided by the owner: source order, the person's value first, nothing
   written without a click (PPL-031).
3. **Default source order.** Decided by the owner: CardDAV, LDAP, Zammad, then observed sources (PPL-031).
4. **A source value into the person's own key.** Decided by the owner: only by the person's click (PPL-030).
5. **Deleted at source.** Decided by the owner: kept and marked, greyed, the person note never removed,
   "Forget" on request (PPL-032).
6. **Merge, the old note.** Decided by the owner: trash plus aliases plus `merged-from` (PPL-033).
7. **Merge, differing values.** Decided by the owner: the winner's value, the old appended under a heading
   (PPL-033).
8. **Colour in a merge.** Decided by the owner: the winner's, the old one when the winner has none
   (PPL-034).
9. **Automatic matches.** Decided by the owner: organisation id and an unambiguous e-mail with compatible
   names; all else asked once and remembered; a phone never automatic (PPL-035).
10. **Phone normalisation.** Decided by the owner: an own small E.164 normaliser with a default country
    setting, no crate (PPL-035).
11. **Person notes for CardDAV contacts.** Decided by the owner: on demand (PPL-037).
12. **First version of panels.** Decided by the owner: read-only (PPL-036).
13. **Decided by the owner, 2026-12-13: "Yes, as drafted".** Interfaces for #1237 and #1255 as in
    decision 8 (EXT-188).
14. **Decided by the owner, 2026-12-13: "Allow-list, yes".** The person note exports only the person's own
    keys (PPL-028).

## Rejected

- **A hidden identity store in `.shale/`**: invisible, not synced with the vault, no retention.
- **Automatic merge of duplicates**: a wrong merge loses a human's text.
- **A phone number or a name as proof of identity**: family phones and common names are where a wrong
  automatic match does the most harm.
