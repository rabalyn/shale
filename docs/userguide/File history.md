---
features:
  - "File history"
created: 2026-11-21T17:51:55+01:00
---
Shale keeps earlier versions of your notes and drawings, so that you can go back. Back to [[Start here]]. It works with or without a git server ([[Git sync]]).

# What is kept

- A version of a note or drawing is kept when you save it (at most one per note every 10 minutes while
  you type), when you stop typing for a minute, when you close it and when the window closes.
  Only saved text is kept, never what is still being typed. Two saves with the same text make one version.
- Notes and drawings are kept, and so are the **text files you edit in Shale** ([[Text and code files]]) up to 2 MiB: the file as it was before your first edit is the first version, and every save is kept like a note's, in the file's own encoding and line ends. Sounds, videos and pictures are not kept (they are big, and they do not change).
  Temporary files of cloud folders and network shares are never kept.
- A version **another program** wrote into a file that you have open is kept before Shale saves over it, so
  you can undo that change and type on without losing it. It goes into the history; when the history is off or
  cannot take its exact bytes, into the trash ([[Notes and links#The trash]]) as *Name (from another program)*, and when the
  trash cannot take it, into a conflict copy next to the file, which a message names.
- A history kept on this computer is **thinned** once a day: every version of the last day stays, of the
  last month one per hour (the newest of each hour), of the six months before that one per day, up to two years
  one per week (the newest of each week) and before that one per month. Versions that you restored,
  the version before a deleted note's deletion, and renames always stay, so a deleted note can still be
  restored and a restored text never disappears. The start of the history and the newest version stay too.
  Days and hours are counted in UTC. Thinning makes the history smaller ([[Data usage and caches]]) and never
  touches your notes.
- A vault's own git repository ([[Git sync]]) is **never** thinned or rewritten: its versions go to the server
  as they are, and stay there. Settings → Add-ons → Sync says which of the two applies to the open vault. The versions of held-back
  notes (below) are thinned like every history on this computer.

# Where it is kept

- A vault that syncs with a git server (or is a git repository already) keeps its versions in that
  repository, and the sync sends them to the server together with everything else.
- Any other vault keeps its history on this computer, in the folder `shale/history/<vault id>` of your data
  folder, **outside the vault**. The vault holds only the small file `.shale/history-id` that names its
  history; it travels with the vault, so the same vault on two computers has the same name for its
  history and each computer keeps its own. Moving or renaming the vault folder keeps the history; a copy of
  a vault gets a history of its own.
- When you connect a server to a vault whose history is kept on this computer ([[Turn on sync]], or Settings →
  Sync → Advanced → **Connect**), Shale **moves** those versions into the vault's new git repository: it copies
  them, checks the copy, and only then removes the folder in your data folder. Afterwards the versions have one
  place, they stay in the history panel, and the first sync sends them to the server with your notes. If anything
  fails, nothing is moved and Shale says why; the history on this computer stays as it was. From then on the
  history is the vault's own and is no longer thinned. The file `.shale/history-id` stays in the vault; it is
  only used again if the repository is moved out of the vault again.
- A new history starts with a version of every note and drawing as they are. Settings → Add-ons → Sync shows where it is
  kept. [[Data usage and caches]] shows how big it is.

# Notes that are held back

In a vault that syncs, the personal-data check keeps some files off the server ([[Git sync]]). Their versions are
not put into the vault's repository either: they are kept on this computer only, below
`shale/held-history` in your data folder, and are never uploaded. The history of a note shows both, in the
order of time, and restoring works as for every other version. Once a note is no longer held back, its new versions
go into the repository again; the older ones stay on this computer. Because these versions exist on one computer only,
they are not on your other devices, and a backup of the vault folder does not hold them.

A version that was already committed before the note was held back is not rewritten: the push then stops and says
which file it is, as before. When the check is switched off for your own server, nothing is kept apart.

# See the history of a note

- With one note open in a wide window, the history is a slim column in the empty margin at the right of the
  note. In a narrower window, with several notes side by side or for a drawing, it is the **History** panel of
  the right sidebar (the clock icon, next to the outline and the calendar). The **×** of the column hides it;
  **Show it here** in the panel, or **History of this note** in the note's **⋯** menu, shows it again, and Shale
  remembers your choice.

![[history-margin.webp]]

![[history-sidebar.webp]]

- The list is grouped by day (Today, Yesterday, then the date). Each version says when ("5 min ago", then the time), where
  it came from in words (edited here, synced from your laptop, restored version of …, merged after a conflict, renamed from …)
  and how much changed: five small ticks, green for added and red for removed lines, with the counts beside them
  (`+12 −3`). Hold the pointer on a version for the exact time and "12 lines added, 3 removed". A file that is not text just says
  "changed".
- Without history (switched off, or no git) the panel says why and has a button to Settings → Add-ons → Sync.
- When the versions can't be read, the panel says why. **Try again** reads them again.
- The history holds notes, drawings and the text files you edit only; restoring an old version of a text file writes its bytes back as they were. Media files that a note links from outside the vault ([[Sounds and videos]]) are never part of it.

![[file-history.webm]]

# Go back to a version

- Click a version: **Changes since 11:05** shows your note with the changes marked. Words that were added are
  highlighted and underlined, words that were deleted are struck through, and a small mark at the left of every changed
  paragraph, heading, list item or table row says **+** (added), **−** (removed) or **~** (changed), so you never need
  the colours to tell them apart. Parts that did not change are folded ("… 34 unchanged paragraphs"); click to open them.

![[history-changes.webp]]

- The **slider** moves the older end over all versions, and the list at the right (**to**) picks the newer end, so you can
  compare any two versions. **Next change** and **Previous change** jump from change to change.
- **Restore this version** puts that version into the note as a new change: the text you have now is kept as a version first, the
  note shows the old text, and one undo (vim-style `u`) brings back what you had. Earlier versions stay as they were.
- **Copy text** copies that version to the clipboard. **Read-only** shows it in the window without changing the note.
- For experts: **Source, side by side** shows the Markdown, old on the left and new on the right, with line numbers
  and the changed words marked, and **Copy as patch** copies the change as text for other tools.

![[history-source.webp]]

- A drawing shows the drawing before and after. A note that was renamed or moved keeps its versions together; they are listed
  under the new name.

# Restore a deleted note

Settings → Add-ons → Sync → **Restore a deleted note…** (also at the bottom of the history panel) lists notes
that were deleted or moved to the trash, newest first. **Restore** writes the last text back at its place, or as
`Name (restored).md` when something is there already.

# Settings

Settings → Add-ons → Sync, **File history** ([[Settings reference]]): switch it off, or change how often versions are kept
(`history.enabled`, `history.coalesce_minutes`, `history.idle_seconds`, and `history.show_panel` for the column beside the note). Without git the history is off and the
page says so ([[Git sync]] explains how Shale can install one). Thinning has no setting: the rules above are fixed.

#userguide #git
