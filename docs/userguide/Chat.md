---
features:
  - "Chat: read Matrix rooms (read-only)"
---
![[chat-rooms.png]]

Read your Matrix rooms next to your notes. The **Chat** icon (a speech bubble) is in the ribbon once
a Matrix account has been added in **Settings → Matrix**. Back to [[Start here]].

This version is read-only: it shows rooms, threads, replies, edits, deleted messages, reactions,
pictures and files, and sends nothing to the server. Related: [[Feeds]] (Mastodon and Bluesky), [[Mail]].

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
