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

- Type `[[p ` and a name to pick a person from any of the books. The link that is written is a normal `[[Name]]`
  link, so other markdown tools understand it too. "New contact" makes a note from a template
  (e-mail, phone, organization, notes).
- When importing ([[Import]]) and when writing a mail, every book is used: the sender, recipients, organizer and attendees are matched to
  contact notes (by e-mail address, else by name; "Müller, Hans" is "Hans Müller"). For ticked
  people without a note one is made, and the imported note gets a `people` property, so each contact
  note's backlinks show every mail and meeting with that person.

![[people-import.webp]]

# Colours of people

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
  in `.shale/person-colours.json` (a cache, see [[Data usage and caches]]; it is never written into a note). A person keeps their colour while
  they stay among the 12, a newcomer takes the lowest free colour, so colours change only when someone enters or leaves the 12. Renaming a
  person's note in Shale keeps the colour; deleting the cache only loses that. A rename outside Shale makes the person a new one.
- **The colour of a group** comes with the groups of the address books and is not here yet.

Every colour is adjusted to the theme until it reads: text in the colour has a contrast of at least 4.5 to 1 and a dot or a bar of at least
3 to 1, in every built-in and every theme of your own, and the 12 stay clearly apart from each other in every theme. A colour of your own as
`#rrggbb` is adjusted the same way.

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
