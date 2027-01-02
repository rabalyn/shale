---
features:
  - "People (contact notes)"
  - "Tags found automatically (no server, no AI)"
created: 2026-11-16T18:29:35+01:00
---
Back to [[Start here]]. This note is itself tagged: #userguide #tags #people.

# Tags

Tags are `#tag` in the text (nested `a/b` is fine, not inside links or code) or `tags:` in the
front matter of a note, as the notes made by [[Import]] have. The task list filters
by `#tag` ([[Tasks]]).

While you write a tag, Shale lists the tags the vault already has: type `#` and a letter, or a word
in the `tags:` property at the top of the note. The list is fuzzy and the best match is first: `#prj`
finds `projects/shale`, and a tag that starts with what you typed comes before one that only has the
letters. Up and Down choose, Enter or Tab pick, a click picks, Esc closes the list. It does not open
in code, in a link, in a web address or on a heading (`# Title`).

# Tags found automatically

- Tags of the vault that are written in the imported text are set right away (`#lecture-hall-b`
  for "Lecture Hall B").
- Shale also learns, from the notes in the vault, which words are typical for each tag, and
  suggests those tags when an import contains several of these words. It is plain counting, with
  no server and no AI: the same notes always give the same suggestions. It is learned again in
  the background now and then and kept in `.shale/tag-words.json` in the vault, once the vault has a `.shale/` folder of its own.

# People

![[people-picker.webp]]

Contact notes live in the **address books** of the vault. Settings → Vault → Address books is a list of
books, each with a name and a folder; **Add address book** adds one, **Remove book** takes one off the list
(its notes stay in the vault; the last book stays). The first book is the **people folder** (default
`Adressbuch`; this guide uses `People`, set in its `.shale/settings.json`), where new contacts are made. A
vault from before the list shows its old people folder as one book called "People". A book of your own also has
an **ID property**: the property of its notes that holds your organisation's user ID (for example `personalnummer`), which
Shale compares with the user ID of a contact from an add-on such as Zammad when it looks for the same person in both ([[Zammad]]);
empty skips that step. A book that an add-on adds (Zammad contacts) has no such box and is never written by an import. An example is
[[Ada Example]].

- **A person from a new link**: click a red `[[John Doe]]` and choose **New person in <book>**: the note is `John Doe.md` in the
  book (a book sorts by name, so **a note in an address book has no `YYMMDD_` date prefix**; the day it was made is its `created:`
  property), with `type: person` and the empty keys `email`, `phone`, `organization` and `role` to fill in. When the folder of the
  book has a template rule ([[Templates]]) the note starts from that template instead. If a person with that name (or "Doe, John") is
  there already, **Use John Doe** comes first and the link points at them. See [[Notes and links]].
- **Moving a note into an address book** (drag it onto the book's folder) makes it a person note: the date prefix is dropped from
  its name (links are updated; a name that exists asks), its day becomes `created:` when it has none, and the person keys are added
  without changing a key it has. Moving it out again changes nothing back.
- Type `[[p ` and a name to pick a person from any of the books. The link that is written is a normal `[[Name]]`
  link, so other markdown tools understand it too. "New contact" makes a note from a template
  (e-mail, phone, organization, notes).
- When importing ([[Import]]) and when writing a mail, every book is used: the sender, recipients, organizer and attendees are matched to
  contact notes (by e-mail address, else by name; "Müller, Hans" is "Hans Müller"). For ticked
  people without a note one is made, and the imported note gets a `people` property, so each contact
  note's backlinks show every mail and meeting with that person.

# One person on two computers

When the sync includes an address book (the books are left out of git unless you take them in, [[Git sync]]) and a person or a group was changed on two computers, Shale merges the note instead of keeping two:

- Every property is merged on its own: what one computer changed, added or removed is taken. Lists (`emails`, `phones`, `members`, `links`) get what either added and lose what either removed. The text below the properties is merged line by line.
- **The same property set to two different values**: the value that reached the server first stays in the note, and the sync names the note and the property. Your value of a simple one-line property waits for your answer (see below). For every other kind of value your whole version is kept as a conflict copy next to the note: compare the two and keep what you want. A conflict copy is not a second person: it is not offered in the lists of people and groups and nothing is matched to it.
- **What a source (such as [[Zammad]]) wrote** is taken from the later run. An identity that was forgotten or anonymized on one computer is never brought back by such an update. When one computer forgot or anonymized a person's identity and the other changed one of your own properties that the first removed or changed, Shale cannot tell which came last: you get the conflict copy.
- **The same line of a group block marked on both computers** (removed, added or changed, when nothing else on the line differs) is settled: the later day wins, on one day removed beats added beats changed. Otherwise you get the conflict copy.
- **When Shale is not sure** (a note it cannot read for certain, a group on one computer and a person on the other, two changes of the same lines of text, two new notes of one name), you get the conflict copy as for any note.
- Older versions in the history of a synced address book still contain the data of a person who was removed, forgotten or anonymized.

# Values that wait for your answer

Some changes are not made on their own: a one-line property of a person that two computers set differently, new data of a source that differs from yours or that you do not have yet, and the lines of a [[Tags and people#Contact groups|group]] marked as added or removed. Nothing of it changes a note until you say so.

![[to-approve.webp]]

- They are listed under **To approve** in [[Unlinked notes]], with the person, the field, the value in the note, the waiting value, where it comes from and its day. The message after a sync leads there. The person's own note shows them at the top of its properties card, marked **not accepted yet**, with the same buttons; the editor shows the card for such a note even where it shows the properties as one line (not in the Raw view).
- The answers: **Take new value** writes the waiting value into the note; **Keep mine** (or **Leave empty**) leaves the note as it is; for a phone or mail list, **Add as second number** or **address**; for a group, **Update the list** or **Keep as it is** (**OK, remove the marks** when people were only added), and **Remove here too** or **Keep this person**; a note with several blocks of one group has a row for each. **Take new value** and **Keep mine** speak of the note: after a sync, the value in the note can be the one the other computer sent first, and the waiting one yours, so read both before you click.
- Tick several rows to answer them at once; only the answers that all of them allow are offered. **Undo** in the message, or Ctrl+Z in the list, takes the last answers back; a note you changed since is left as it is and the value waits again.
- The [[Search syntax|search]] finds a waiting value too and says that it is not accepted yet. The quick switcher and the matching of people use accepted values only.
- A renamed or moved note takes its waiting values along. Moving a person to the trash names them in the question, and they are thrown away with the note: restoring the note does not bring them back. A value whose note cannot be found stays in the list with **Discard**, which asks first.
- A value in a form of property that Shale does not edit can only be kept. A waiting file that cannot be read is named at the top of the list and never deleted.
- The values are small files in the hidden folder `.waiting` of the address book. They are synced exactly when the book is, and no export, published site or wiki holds them. An **older Shale** on another computer does not show them: it keeps the files and syncs them, and if it renames a person there the value may be listed as belonging to a missing note.

# Contact groups

A **group** is a note in an address book with `type: group` or a `members` list of links to person notes:

```
---
type: group
members:
  - "[[Anna]]"
  - "[[Ben]]"
---
```

Written by hand, the members may also stand in one line: `members: [[Anna]], [[Ben]]`.

A group is not a person: it is not offered as a person, not matched to mail senders and has no contact card of its own. A person's card
shows a **Groups** line with a link to each group the person is in.

- **Inserting a group**: **Contact group…** in the Insert menu (formatting toolbar or right-click) and the `!` menu, or **Insert group…** in the command palette ([[Command palette]]), puts a group at the cursor; the question for people of a
  template ([[Templates]]) lists the groups too, marked "(group)". When two groups have the same name, each is listed with the name of its address book (`Team A (Work)`), or with its place in the vault when that does not tell them apart. Shale asks **Insert the link to the group** (one `[[Team A]]` line),
  **Insert all its people with tick boxes** (to tick off who is there; a member added later gets a box too) or **Insert all its people**, which writes a **group block**, a callout with one line for each member in the order of `members`:

```
> [!group] [[Team A]]
> - [[Anna]]
> - [[Ben]]
```

  Each person is written with the name the group gives them (`[[261212_Anna|Anna]]`). A member that no person note answers to is left
  out, and Shale says how many there are and names them.

  In a template, put the question on a line of its own or behind a list marker: the group block takes the place of the marker.
  On a line `- [ ] {{people:Attendees}}`, **Insert all its people** writes the tick boxes too.
- **In an event**: the **Attendees** field of the event dialog suggests groups too and adds all their people ([[Calendar]]).
- **The block follows the group**: when the members of a group change, or the note of a member really changes, Shale marks the group blocks
  in the notes that link to the group (the backlinks of the group), and nothing else in those notes:
  `~~[[Anna]]~~ (removed 2026-12-14)` for a person who left, a green `(added 2026-12-14)` line at the end of the block for a new member, a
  yellow `(changed 2026-12-14)` line for a member whose note changed. Shale draws these markers as a soft tint of the theme with the date small behind the name, and in the editor the mouse over an added one says why it is there. Only the net change is marked: a person who is back before you answered the removal gets the line as it was, and a group note you are typing in is compared when you are done. The word is in the language of the window, and a line shows only the
  latest state; the earlier ones are in the file history ([[File history]]). Text you wrote on a person's line (a note after the name, a tick box) stays: Shale replaces only the link and its own marker, and leaves a line alone whose
  `~~` or `<mark>` is not exactly its own. A person you deleted from a block by hand is not written
  again. A change is a real one only when the note differs in more than `created`, `modified`, `updated` and `synced` (and the `synced` of
  an identity), so saving without an edit changes no note. What a ticket system or a source keeps for itself about a contact (hashes,
  accounts, ids) does not count either. A note that is open gets the change as one undo step (Ctrl+Z takes it back);
  the other notes are updated in the background.
- **Changes from elsewhere**: the lists also follow changes that were not saved in this window: from a sync, from another program or from an
  add-on. Such a change gets the date of the commit that brought it, and the marks are written after the sync, so your other devices get
  them with the sync after that. A change to a contact of a ticket system that is linked to one of your own contacts marks your contact.
  To know what changed, Shale keeps a record of hashes (no text of your notes) in `.shale/groups-seen.json`, on this computer only. The
  first time it sees a note it marks nobody, and when in doubt it leaves your notes alone.
- **Leaving while it updates**: switching to another vault, closing a vault and going back to the start screen wait for the notes that are
  still being updated, as they wait for a sync. If Shale closes before it could update a note, it writes the notes and what to do into the
  recovery folder (`group-updates.txt`); the next start tells you about it, and the markers are not added later by themselves.

![[people-import.webp]]

# Colours of people

![[people-colours.webp]]

A person can have a colour, so that the same person looks the same wherever Shale shows them. A **person note** is a note in one of the
address books or a note with `type: person`. There are three kinds of colour, and the first that applies is used:

- **Your own colour**: the property `colour` of the person's note (`color` is read too). Its value is one of the 12 names `red`, `orange`,
  `amber`, `lime`, `green`, `teal`, `cyan`, `blue`, `indigo`, `violet`, `magenta` or `pink`, or `#rrggbb` (six hex digits; write it in quotes
  in the note). Any other value is ignored, and the card says so. Shale never writes the property on its own. The card of a person note has a
  **colour row** under its properties: click one of the 12 swatches to set the colour, **Automatic** takes the property away, the field takes a
  name or `#rrggbb`, and the row shows the colour as it comes out and where it comes from (own colour, automatic colour or none). Only the
  property `colour` is written, like any change in the edited card.
- **An automatic colour**: the 12 people that are linked from the most distinct notes dated in the last 90 days (the property `date` of the note,
  else its file's modification time; links in the text, through an alias and in properties all count) each get one of the 12 colours. People
  with an own colour take no place. Shale counts in the background after a change of the vault, at most every 10 minutes, and keeps the choice
  in `.shale/person-colours.json` (a cache, see [[Data usage and caches]]; it is never written into a note). The cache stays on this computer: the git sync leaves it out, because
  it holds the names of people, so two computers may choose different automatic colours. A person keeps their colour while
  they stay among the 12, a newcomer takes the lowest free colour, so colours change only when someone enters or leaves the 12. Renaming a
  person's note in Shale keeps the colour; deleting the cache only loses that. A rename outside Shale makes the person a new one.
- **The colour of a group** comes with the groups of the address books and is not here yet.
- **In the graph**: a person's node, in the vault graph and the local graph and in both layouts (force and year rings), is filled with their
  colour. The open note and the node you point at keep their accent as a ring around the person's colour.

**Links to people are coloured by themselves.** A link to a person's note, written with the note's name, an alias or its path, is drawn in
that person's colour in the editor and in the reading view: the link text in the colour, the underline paler. Nothing is added to the note.
A person with no colour, a note that is no person and a link to a note that does not exist (it keeps the colour of missing links) look
like any other link. With *No colours* in the settings no link is coloured. The colour follows the person: change it in the card and every
link to them changes. (The underline of a person with a group colour and a personal one is split, left the group, right the personal colour;
the reading view draws it, the editor draws one underline in the personal colour.)

Every colour is adjusted to the theme until it reads: text in the colour has a contrast of at least 4.5 to 1 and a dot or a bar of at least
3 to 1, in every built-in and every theme of your own, and the 12 stay clearly apart from each other in every theme. A colour of your own as
`#rrggbb` is adjusted the same way.

Where Shale shows a person, it uses their colour: the names in the properties card of a note (the sender and recipients of a mail, the
organizer and attendees of an event, `customer`, `owner` and `people` of a ticket) are drawn in it with a small dot before the name; in the
mail list the sender of a row, and in an open mail the From, To and Cc lines, take the colour of the person with that e-mail address, with a
dot before the name (the row of the cursor keeps the usual text colour, so it reads on its fill); and in a chat the name and avatar circle of a
sender known as a person, by Matrix id or by name. A person with no colour and anybody unknown are shown as before.
**In exports** a link to a person note has the person's colour as it is at the moment of the export, an automatic colour too, and
Shale always works the colour out itself from the palette or from a valid `#rrggbb`, never from other text of the note. On a **site** the
link text is in the colour and underlined in it, with a lighter colour for the dark scheme of the site; in **TeX**, **Typst** and **Word**
the link text has the colour (in Word as a character style `Shale colour RRGGBB`). A link that the export turns into plain text, such as a
link to a person note that is not published on a site, gets no colour, so a site never shows who is a frequent contact without showing the
contact. The person's colour is the personal one; a group colour is used only when there is no personal one.

**Settings → Vault → Person colours** chooses what the vault uses: *Own, group and automatic colours* (the default), *Only own and group
colours* or *No colours*. It is stored in the vault's `.shale/settings.json` as `person_colours` (`auto`, `set` or `off`), so it travels with
the vault ([[Settings reference]]).

#userguide #tags #people
