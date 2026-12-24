---
features:
  - "Notes and drawings without links"
created: 2026-11-26T00:54:22+01:00
---
![[unlinked.webp]]

The **Unlinked notes** view (the icon of two circles with a broken line, after the keyboard in the ribbon) lists the notes and
drawings that no link connects, so you can link them, merge them or let them go. Back to [[Start here]].

- A switch shows one group at a time: **Orphans** (no link in and none out) or **No backlinks** (nothing links to the file; it may link out).
- The sort button orders the list by **date changed** (newest first, the default, or oldest first) or by **name**.
  *Date changed* is the day the body of the note was last changed, the `modified:` property of [[Editor]]; a note
  without it and a drawing use the time of the file.
- Notes that a sync or an import filled are **not listed**: the folders of saved chats, Zammad tickets and contacts,
  the web clipper and the saved posts, as your settings name them, and the notes the Import made of a mail or an event (they carry the property `imported`; the notes you made from files or text do not, even in the same folder, and neither do notes imported before the property existed: they stay in the list). Mails, tickets and posts
  have no links of their own, so they would bury your own notes. A line under the title says how many files the list leaves
  out ("5 notes in source folders are not listed"). Your own address book (the people folder) is yours and stays in the list.
- Templates are never listed: the notes and drawings below `templates/notes` and `templates/tex` are left out of both groups, without a line, because a template is not meant to be linked.
- A click on a name opens the note or the drawing. With none, the view says so.
- A link to the note itself, a link to a note that does not exist, and a link to a picture, a PDF or another file do not
  count as links. A link from a drawing does ([[Drawings]]).
- The same two groups are the search words `orphan` and `no-backlinks` ([[Search syntax]]), which leave out the source folders and the imported notes too and also work in the
  sidebar, the quick switcher and the lanes of a [[Boards]] board.

# To approve

The third entry of the switch lists the values that wait for your answer, see [[Tags and people#Values that wait for your answer]]. It can be filtered by source and sorted by day or name, and the tab remembers it.

An Unlinked notes tab comes back after a restart with its switch and its sort, see [[Tabs]]. How the notes link: [[Notes and links]],
[[Graph and backlinks]].

#userguide #links
