# ADR-0070: Person colours: one colour per person, resolved by the core, used everywhere a person shows

- **Status**: Accepted (2026-12-11, owner answers on #1182)
- **Date**: 2026-12-11
- **Specs**: PPL-004 to PPL-021 ([`docs/spec/features.md`](../spec/features.md), all SHOULD BE)
- **Issues**: #1182 (this feature); lanes #1184 (A, core), #1185 (B, links), #1186 (C, mail, card, live chat), #1187 (D, graph), #1188 (E, site/paper/Word), #1189 (F, XWiki), #1190 (Zammad add-on); #846 (part 3, the chat colours, moves here); #1183 (groups and the address-book tree); #1132 (graph type colours); #691 (contrast); #834 / EXT-114 (named address books)
- **Builds on**: PPL-001 (address books), CFG-082 and CFG-085 (contrast and the callout colour derivation), ADR-0044 (print palette), ADR-0056 (add-ons draw nothing), ADR-0062 and ADR-0069 (XWiki export and pull)

## Context

The owner wants the same person to have the same colour everywhere in Shale: the sender of a mail, a chat message, a
Zammad article, the participants of a meeting note, the graph and every `[[person]]` link, in the views and in the
exports. No person colour exists today. The live Matrix timeline hashes each sender to a colour of its own
(`chat/item_ui.rs`), which is unchecked for contrast and unrelated to contacts. Callouts already have the piece this
needs: a user colour, lifted per theme until it reads (CFG-085, EDIT-162).

#846 decided on 2026-11-28 that the colour lives on the address-book contact. A vault has hundreds of contacts from
mails and tickets, so a hash colour for all of them would make colour meaningless (owner, 2026-12-11).

## Decision

### 1. Who is a person

A **person note** is a note in an address-book folder (PPL-001) **or** a note with `type: person` (owner answer 3). One
function decides this, and every use below asks it.

### 2. Where a colour comes from

A person can have three colours:

1. **Own colour**: the key `colour` in the person note's front matter (`color` is read too; Shale writes `colour`). The
   value is one of the 12 palette names (section 3) or `#rrggbb`. It is set by the owner in the contact card or by hand.
   Shale never writes it on its own.
2. **Group colour**: the colour of a group the person belongs to (#1183 defines groups and their notes; the group's
   colour is read the same way). With several coloured groups, the first one listed wins.
3. **Automatic colour**: the **12 people linked from the most notes dated in the last 90 days** each get one palette
   colour. People with an own colour take no automatic slot. The choice is kept in a cache in `.shale/`, never in a note.

The **personal colour** is the own colour, or else the automatic one. What is drawn:

- a person with a group colour **and** a personal colour shows **both, split**: left half the group colour, right half
  the personal colour, with a soft blend between (owner wish, 2026-12-11). This is drawn wherever there is a surface:
  a graph node, the dot beside a sender, a callout bar, the underline of a link;
- where only one colour fits (the text of a link, and every export to paper, Word and XWiki), the personal colour, else
  the group colour;
- a person with none of the three has no colour and is drawn as before.

This replaces the owner's first answer "own > group > automatic" of the same day: after the split wish the owner chose
the personal colour wherever only one colour fits, so an automatic colour beats a group colour there, and a group colour
alone shows only for a person without a personal colour (PPL-010).

### 3. One palette, readable in every theme

Twelve named hues (`red`, `orange`, `amber`, `lime`, `green`, `teal`, `cyan`, `blue`, `indigo`, `violet`, `magenta`,
`pink`). They are derived per theme the way callouts are (`tokens_of_hue`, CFG-085). The text form reaches 4.5:1 and the
surface form 3:1 against the backgrounds it is drawn on, in every built-in theme and any user theme (CFG-082). The 12
stay apart from each other in every theme. A `#rrggbb` own colour is lifted the same way. Exports use fixed variants: a
light, paper form (PDF, TeX, Typst, Word, XWiki) and the site's light and dark forms, like the print palette of
ADR-0044.

### 4. Automatic colours are sticky

The count is the number of distinct notes that link to the person (links, aliases and front-matter links alike) whose
date (the `date` key, else the file's modification time) lies in the last 90 days. It is recounted in the background
after the vault changed, at most every 10 minutes. A person keeps their palette index while they stay among the 12. A
newcomer takes the lowest free index, and ties go by count, then by name. So colours change only when someone enters or
leaves the 12. This also keeps exports stable: an XWiki push re-sends a page only when a colour really changed
(XWiki orchestrator, 2026-12-11). Deleting the cache loses nothing but the stickiness. A rename done in Shale moves the
entry; a rename outside Shale counts as a new person.

A vault setting turns the feature to `auto` (default), `set` (own and group colours only) or `off`.

### 5. The core resolves; nobody else reads contacts

The core resolves a colour when it draws: from a link target, or from an e-mail address, Matrix id or name matched like
PPL-002. Add-ons draw nothing and never read contacts (ADR-0056; add-ons lead, 2026-12-11). The Zammad add-on only
writes what the core needs to match: the sender's e-mail in each article block. Later, the add-on layout note may name
which key of a part is "the person", so the core can colour it without knowing the source (the add-ons lead's own EXT
row).

### 6. Where a person shows

- **Links**: a link to a person note is drawn in its colour in the editor and the reading view. The note gets no markup.
  A missing link stays a missing link.
- **Properties card**: person values (from, to, cc, attendees, organizer, Zammad customer, owner, people). The contact
  card itself gets a colour row: the 12 swatches, "Automatic" (removes the key), a hex field, and where the colour
  comes from.
- **Mail**: the sender in the mail list and the From/To/Cc lines of the open mail, matched by address.
- **Chat**: the senders of chat archive notes and the chat callouts of #846, matched by Matrix id (any `@user:server` in
  the person note) or name. In the live timeline a known person shows their colour, and others keep today's hash colour.
- **Zammad**: the article's person in the ticket card view (ZAM-100), matched by the e-mail the add-on writes, else by a
  name that is unique.
- **Meeting notes**: participants are links and attendees are properties, so the two rows above cover them.
- **Graph**: a person node is filled with its colour, split when it has two. A person colour beats the type colour of
  #1132.

### 7. Exports: each format in its own safe form

Exports show the colours as they are at the time of the export, automatic colours included (owner answer 4). A colour
is written only as a value Shale computed from the palette or from a strictly parsed `#rrggbb`, never as text taken
from the note. **A link that an export turns into plain text** (a person note that is not published, SITE-007,
XWIKI-035) **gets no colour**, so an export never shows who is a frequent contact without showing the contact.

- **Site**: the link carries the class `shale-person` and its computed colours as CSS custom properties for light and
  dark; the stylesheet draws the text in the personal colour and the underline split.
- **PDF (built-in), TeX, Typst and their book forms**: the link text in the paper form of the colour.
- **Word**: the link text in a `Shale colour RRGGBB` character style (DOCX-004).
- **XWiki**: exactly `(% class="shale-person" style="color:#rrggbb" %)[[…]](%%)`, with the light form of the colour.
  No StyleSheetExtension object: it needs more rights, and its on-demand form needs a script macro, which XWIKI-023
  refuses. The pull returns the bare link for exactly this shape, so a pull adds no markup to the note (XWIKI-156,
  ADR-0069).

## Consequences

- One resolver serves every view and export, so a new place that shows a person needs one call.
- The cache is per device, so two devices may pick different automatic colours until a colour is set on purpose. Own
  and group colours travel with the notes.
- Colour is never the only sign: the name is always there.
- An export changes when the 12 change. That is the owner's choice; stickiness keeps it rare.

## Rejected

- **A hash colour for every contact**: with hundreds of contacts, colours repeat and stop meaning anything (owner).
- **Writing automatic colours into the notes**: notes would change on their own. The cache keeps them out (owner).
- **A host call for add-ons**: add-ons draw nothing, so they need no colour.
- **An XWiki stylesheet object**: see section 7.
