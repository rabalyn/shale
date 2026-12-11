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

#userguide #tags #people
