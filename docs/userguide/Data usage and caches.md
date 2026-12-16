---
features:
  - "Data usage and caches"
created: 2026-11-16T18:29:35+01:00
---
![[data-usage.webp]]

The cache rows further down, with the row of the [[Zammad]] add-on and its retention (the add-on reports it, so it is listed while the add-on runs):

![[data-usage-caches.webp]]

Settings → Data → **How long caches are kept** has the same limits, the retention and the fetch window of the [[Zammad]] tickets (listed while the add-on runs), and the fixed windows of mail and calendars:

![[settings-data.webp]]

Settings → Data → **Data usage…** (or Ctrl+Shift+D) shows what Shale keeps
on disk. Back to [[Start here]].

- **Saved**: the vault by kind (notes, drawings, pictures, PDFs, other files, `.shale/`,
  `.trash/`, `.git/`), its 10 largest files and folders, and your data outside the vault: mail
  per account, drafts, outbox, calendars, recovered notes and, for a vault that is not a git
  repository, its file history ([[File history]]; it is thinned once a day, so its size stops growing without end; in a git repository it is in `.git/`, counted with the
  vault and never thinned). When the notes link pictures, PDFs, sounds or videos from outside the vault
  ([[Sounds and videos]]), **Outside media linked by this vault** shows how many such files there are
  (each once) and their size, and in red how many are not found or not set up on this computer; the
  files are not in the vault and not synced. **Chat messages that could not be sent** is the file of messages that Shale could not hand over when it closed (see [[Chat]]): it is there only while such messages wait for you, and it is **not encrypted**: it is readable on this computer by whoever can read your files or backups. With the Matrix add-on installed ([[Chat]]), each Matrix account has
  a line **Matrix store of @you:server**: its encrypted local store (room state, the cache of events, the
  end-to-end keys and the cache of pictures and files). If the vault holds saved chats, **Chat archive: notes
  and the files they link** shows how much the notes of the chat archive and the files in `z_media/` that they
  link take (they are counted in the vault's lines above too). **Web clips** counts the notes of the [[Web clipper]] and the files they link in the same way (the clipper keeps no cache; clips that wait for Shale are a queue, not a cache). **Saved social posts** counts the notes that Save to vault made from posts (see [[Feeds]]) and the files they link, each file once (also part of the lines above). **Zammad tickets of this vault** does the same for the ticket notes and their files, and **Addon …** lines list each source by its folder below the addons folder (its notes and, in `data/`, their files), and the folder `shared` below it, which holds the files a cleanup kept because other notes still link to them (see [[Zammad]]). **Zammad tickets retired by the retention** counts the ids that this computer remembers of deleted tickets. Nothing here can be deleted from this window.
- **Caches of add-ons**: while an add-on is on and has reported its caches, each is a row named "Add-on: name" with its size as the add-on gave it last and a **Clear** that asks the add-on to empty it (see [[Add-ons]]); the row is gone while the add-on is off.
- **Caches** are what Shale can build or fetch again: social pictures and videos, pictures from the web (images of notes written `![](https://…)`, see [[Editor]]), the social post index,
  the mail index and its backups, damaged copies of the mail index, learned tag words, the
  choice of the automatic colours of people (`.shale/person-colours.json`, counted again from the notes; [[Tags and people#Colours of people]]), the
  keyboard debug log, and the undo histories of notes (vim `u` / Ctrl+R; for a vault in a cloud-synced or network folder they are kept in Shale's data folder, not in the vault). Each row shows its size and has a **Clear** button.
- With Matrix support, each account also has a **Matrix media cache** row under the caches: the pictures and
  files the Matrix client keeps in its store (at most 1 GB, nothing older than 30 days). **Clear** empties
  that cache only; the account stays signed in and keeps its keys, rooms and messages, and a file is fetched
  again the next time you look at it. The rest of the store (the keys, the cache of events) is not a cache you
  can clear here, and it has no retention setting.
- How long each cache is kept is a setting (on its row, and in Settings under "How long caches
  are kept"): social pictures and videos 30 days and 500 MB, pictures from the web 30 days and 200 MB, social posts 365 days and 10 000 per account,
  the newest 3 mail index backups, damaged copies forever, the debug log 10 MB, undo steps of notes 30 days. Every value can
  also be "forever" or "no limit". The keys are in [[Settings reference]] (`caches`).
- A **data-collection window** that is fixed in Shale is shown under the settings: mail's first sync fetches the last 3 years of a folder, newest first (it is not a setting; the row of the mail index says it too), and a CalDAV calendar loads events from 4 months back to 13 months ahead. A CalDAV calendar keeps no cache on disk: its events are loaded again at every start, so it has no row and no retention.
- **Media index** is the list of checksums of the media files in the vault that imports use to store the same file once (see [[Import]]). It is read again from the files when it is missing or when you clear it; nothing is lost. It is kept current, so it has no retention setting.
- **Crash reports** are the reports Shale writes when it stops because of an error in the program (see "When Shale crashes" in [[Notes and links]]). The row shows their size, and **Clear** deletes them after asking; they cannot be made again. The 10 newest are kept, so there is no retention setting.
- **Zammad: …** is the row of the [[Zammad]] add-on, which it reports itself while it runs (what it holds on this computer, including what it remembers of the syncs), for the retention of its tickets (off by default): *keep tickets for N months* (1 to 120, "forever" = off) and what happens to an older ticket, its note and files moved to the vault's trash or the ticket kept without its names, addresses and phone numbers. It does nothing until you said yes on the row, which says what it would do (git history and backups keep older copies); **Clean up now** runs it at once. *Fetch tickets updated within* is how far back the sync fetches ("all tickets" by default). Clear on this row is the same cleanup: it never removes more than the settings allow. An add-on does one thing at a time, so the cleanup of a second account may wait for the first; it then uses the setting you have **when its turn comes**: if you switched the retention off, or took your yes back, meanwhile, it does not begin and retires nothing, and if you changed the months or the action, the new ones count. A cleanup that has begun goes on with the setting it began with.
- A cleanup runs a minute after the start and then daily. It never touches your notes, files or
  mail, except the Zammad retention you switched on and confirmed.

#userguide #data
