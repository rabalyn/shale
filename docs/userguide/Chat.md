---
features:
  - "Chat: read Matrix rooms (read-only)"
---
![[chat-rooms.png]]

Read your Matrix rooms next to your notes. The **Chat** icon (a speech bubble) is in the ribbon once
a Matrix account has been added in **Settings → Matrix**. Back to [[Start here]].

This version is read-only: it shows rooms, threads, replies, edits, deleted messages, reactions,
pictures and files, and sends nothing you wrote to the server (no messages, no reactions, no "read"
marks, no typing notice). Related: [[Feeds]] (Mastodon and Bluesky), [[Mail]].

# Accounts

**Settings → Matrix** lists the accounts and signs in to new ones.

- **Sign in**: type your user ID (`@you:example.org`) or just the server (`example.org`) and press
  **Sign in**. Your browser opens the server's own login page; you type the password there, never in
  Shale. While Shale waits it says so, and if the browser did not open it shows the address as a link
  you can click or copy. **Cancel** gives up. A problem (the server cannot be found, the sign-in was
  refused) is written out under the field.
- If the server's account service does not work, open **Advanced** and tick **Sign in with the older
  single sign-on**: the browser then opens the homeserver's own login page.
- Accounts come back at the next start without the browser. **Sign out** ends this device on the
  server and removes the account from this computer; if the server cannot be reached nothing is
  removed, and the message points to **Forget locally**, which removes the account here only (the
  device stays on the server, where you can end it in the account service). An account whose session
  the server ended shows why and **Sign in again**.
- **Add demo account** (under Advanced, or on its own in a build without Matrix support) adds a
  made-up account with made-up rooms that talks to no server. **Remove** takes it off.

The first account puts the Chat icon in the ribbon; like Mail and Feeds it can be placed in the
right sidebar (see [[Window layout]]), where it is a compact list of accounts, spaces and rooms.
Messages in encrypted rooms from before this device existed cannot be read yet and say so ("Unable
to decrypt: …"); reading them with the recovery key is the next step of Chat.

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

Related: [[Settings reference]] lists what Settings → Matrix keeps.
