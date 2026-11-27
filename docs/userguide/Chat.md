---
features:
  - "Chat: read Matrix rooms (read-only)"
---
![[chat-rooms.png]]

Read your Matrix rooms next to your notes. The **Chat** icon (a speech bubble) is in the ribbon once
a Matrix account has been added in **Settings → Matrix**. Back to [[Start here]].

This version is read-only: it shows rooms, threads, replies, edits, deleted messages, reactions,
pictures and files, and sends nothing to the server. Messages can be saved into the vault as notes
(see **Saving chats into the vault** below). Related: [[Feeds]] (Mastodon and Bluesky), [[Mail]].

# Accounts

**Settings → Matrix** lists the accounts. **Add demo account** adds a made-up account with made-up
rooms, which talks to no server; this build has no Matrix sign-in yet. **Remove** forgets an account.
The first account puts the Chat icon in the ribbon; like Mail and Feeds it can be placed in the
right sidebar (see [[Window layout]]), where it is a compact list of accounts, spaces and rooms.

# Rooms and messages

![[chat-thread.png]]

- Without a room, a Chat tab lists the rooms of every account: spaces with their rooms, direct
  messages, other rooms, with unread counts (a tooltip says which are encrypted). A click opens a room in the
  tab; Shift or middle click in a new tab. Tabs come back after a restart.
- The header shows the room, its topic, whether the connection is up to date, and what the device
  still needs to read old encrypted messages.
- Each message shows who wrote it and when. Replies quote the message they answer, an edited message
  says "(edited)", a deleted one says "Message deleted", reactions show their counts, and a message
  that cannot be read says why ("Unable to decrypt: …"). Scroll to the top for older messages.
- A message with a thread shows its number of replies; click it to read the thread beside the room.

# Pictures and files

Pictures load when they come into view. A file shows its name and size; **Download** fetches it
(decrypted), then **Save to…** copies it to a place you choose. Files of 25 MB or more say "Large
file" first. Decrypted files stay in memory (a bounded cache, nothing is written to disk) until you save one. Formatted messages keep bold, italic, code and code blocks.

Try it without an account: `shale --screenshot out.png --view chat` shows made-up rooms.

# Saving chats into the vault

![[chat-archive.png]]

Saved messages are notes like any other: they are found by the search, linked and edited. Because the
messages of an encrypted room are decrypted when they are saved, a note holds them as **plain text**
in your vault, in its sync and its history. So Shale asks once for each account, in **Settings →
Matrix → Saving chats into the vault**, that you type the sentence `I agree to decrypted local storage`
(the same one as for decrypted [[Mail]]); the first save, or **Archive this room automatically**, asks
for it in a small window if you have not. **Withdraw consent** there stops the automatic archive; notes
already written stay. Nothing is written before the consent.

- **Right-click a message** (anywhere on it, also on its text): **Copy text**, **Save to vault** (the message), **Save thread to vault** (on a thread's
  root or a reply), **Save *file* to vault** (the file goes into `z_media/`, linked in the note).
- **A range**: right-click the first message and choose **Select from here**, then right-click the last
  and choose **Select up to here** (or Shift-click both). A bar above the timeline says how many messages
  are selected: **Save to vault** or **Clear**.
- After a save, a line above the timeline names the note and **Open** shows it.
- A message is written **once**: saving it again does nothing, and a range that overlaps a saved one
  adds only the new messages to the note that has the others. The note's front matter has `type`
  (`chat-messages`, `chat-thread`, `chat-archive`), `network: matrix`, `account`, `room`, `room-id`,
  `date`, `senders` and the event ids; each message is a block with its sender and time, a quote of what
  it answers, its text (an edit shows the latest), reactions, and a plain note for a message that was
  deleted or could not be decrypted.
- **Archive this room automatically** (the **⋯** menu of the room): one note per room and month in
  `Chat/<account>/<room>/` (`2026-11.md`), written as messages arrive, starting with this month. A later
  edit, deletion or reaction changes the message in its note. Files are not fetched by themselves: save
  one from its message. **Stop** in Settings → Matrix ends it.
- The folder (`Chat` by default) is set in Settings → Matrix. Chat notes are private for
  [[Publishing a vault|publishing]]: "all notes" leaves them out unless "chats" is ticked.
- **Search**: the notes are found by the search of the vault, also by their properties
  (`type:chat-archive room:Development`). **Search messages** in the **⋯** menu looks through the messages
  this window has loaded (nothing is indexed on disk). The search of everything (Ctrl+Shift+F, Space f g) lists these
  messages too, as the source **Chat** (prefix `c:`, fields `from:` and `in:`); a click opens the room.
