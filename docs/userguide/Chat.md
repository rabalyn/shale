---
features:
  - "Chat: read Matrix rooms (read-only)"
---
![[chat-rooms.png]]

Read your Matrix rooms next to your notes. The **Chat** icon (a speech bubble) is in the ribbon once
a Matrix account has been added in **Settings → Matrix**. Back to [[Start here]].

This version is read-only: it shows rooms, threads, replies, edits, deleted messages, reactions,
pictures and files, and sends nothing you wrote to the server (no messages, no reactions, no "read"
marks, no typing notice). Messages can be saved into the vault as notes
(see **Saving chats into the vault** below). New to it? [[Matrix at TU Darmstadt]] walks through the first
sign-in, the verification and the first archived room (for any server, not only the TU's).
Related: [[Feeds]] (Mastodon and Bluesky), [[Mail]].

# Accounts

**Settings → Matrix** lists the accounts and signs in to new ones.

![[chat-settings.png]]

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
Messages in encrypted rooms from before this device existed cannot be read until the device is
verified (see **Verify this device** below).

# Verify this device

![[chat-verify.png]]

A new device cannot read the encrypted messages that were sent before it existed. Under each account
in **Settings → Matrix**, and in a banner above a room, Shale says whether **this device is verified**
and whether the **key backup** is on, and offers two ways:

- **Use another device**: another device that is signed in to the same account shows a request; accept
  it there (Shale starts the comparison by itself, no QR code needed). Both devices show **seven pictures with their names**. If they are the same, in the same
  order, click **They match** (otherwise **They do not match**, which stops everything and warns you).
  A request that another device of yours makes pops up in Shale the same way: **Accept** or **Decline**.
- **Enter recovery key or passphrase**: the key (letters and numbers in groups of four) or the
  passphrase you saved when you set up the key backup. The field is masked and paste works. Shale uses
  it once and does not keep it. A wrong key says so and changes nothing.

![[chat-recovery.png]]

With the key the device is verified, the keys of the older messages come down from the key backup (the
settings show "restoring the keys of older messages… n of m rooms") and the messages in an open room turn
into text by themselves. A message that still cannot be read says why, with a button where something
helps: "this message was sent before this device was added" (enter the recovery key), "the sender did not
share the key because this device is not verified" (verify), "the account has no key backup, so its key is
gone", "sent before you joined the room". **Your devices** lists the account's devices and which are verified.

Shale never creates or resets anything in this step: an account without a recovery key or a key backup is
told so; set them up in another Matrix client. A QR code is not offered, the pictures do the same.

# Rooms and messages

![[chat-thread.png]]

- The Chat view works like a chat app: the **rooms** of every account are on the left (spaces with their
  rooms, direct messages, other rooms, with unread counts; a tooltip says which are encrypted; the list scrolls
  and its width can be dragged), the **chosen room** is on the right. A click on a room shows it in the same
  tab; Shift or middle click opens it in a tab of its own. Without a room the right side says "Choose a room."
  Tabs come back after a restart with their room.
- **Find a room**: type in the **Filter rooms** field above the list. It narrows the list to the rooms
  and direct messages whose name contains what you typed; upper and lower case and accents do not matter
  ("cafe" finds "Café"), and a space stays in the list when one of its rooms matches. **Esc** clears the field,
  and **/** jumps to it while you are not typing somewhere else. The Chat pane in the sidebar has the same
  field; a click there opens the room in the chat view.
- The header shows the room, its topic, whether the connection is up to date, and what the device
  still needs to read old encrypted messages. The room list shows the beginning of each room's last
  message ("Encrypted message" while it cannot be read) and, after the name, when the room was last active:
  the time for today, the weekday for the last six days, else the date.
- **Dates**: a line with the day ("Today", "Yesterday", or the date) divides the messages of each day, in a
  room and in a thread. Each message shows who wrote it and when: the time for today's messages, the day and
  the time for older ones ("11 Nov, 14:05"); hover over the time for the full date and time
  ("Thu, 12 Nov 2026, 14:05"). Times are your computer's local time.
- Each message shows who wrote it and when. Replies quote the message they answer, an edited message
  says "(edited)", a deleted one says "Message deleted", reactions show their counts, and a message
  that cannot be read says why ("Unable to decrypt: …"). Scroll to the top for older messages.
- A message with a thread shows its number of replies; click it to read the thread beside the room.

# Pictures and files

Pictures load when they come into view. A file shows its name and size; **Download** fetches it
(decrypted), then **Save to…** copies it to a place you choose. Files of 25 MB or more say "Large
file" first. Decrypted files stay in memory (a bounded cache; nothing decrypted is written to disk by Shale) until you save one. Formatted messages keep bold, italic, code and code blocks.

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

- **Right-click a message** (anywhere on it, also on its text): **Copy text**, **Save to vault** (the message; on a message of a selection
  it reads **Save N selected messages to vault** and saves the whole selection, on one outside the selection
  **Save only this message to vault**), **Save thread to vault** (on a thread's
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
  edit, deletion or reaction changes the message in its note. **Stop** in Settings → Matrix ends it.
- **Attachments of an automatically archived room** are saved too, by themselves and in the background
  (Settings → Matrix → **Also save attachments of automatically archived rooms**, on by default): a picture or
  file goes into `z_media/` like one you save by hand and is linked in its message; until then, and for good
  when it failed, the message says `Attachment not saved`. A file larger than **Largest file saved by itself**
  (250 MB by default), or one whose size the message does not give, is left alone; save it by hand from its
  message, whatever its size. The room's header and Settings → Matrix say how many files are still being
  saved and which ones could not be, with **Retry**. A file is saved once: restarting Shale or the sync
  never fetches it again. Switch the setting off and nothing is fetched.

![[chat-archive-settings.png]]
- The folder (`Chat` by default) is set in Settings → Matrix. Chat notes are private for
  [[Publishing a vault|publishing]]: "all notes" leaves them out unless "chats" is ticked.
- **Search**: the notes are found by the search of the vault, also by their properties
  (`type:chat-archive room:Development`). **Search messages** in the **⋯** menu looks through the messages
  this window has loaded (nothing is indexed on disk). The search of everything (Ctrl+Shift+F, Space f g) lists these

  messages too, as the source **Chat** (prefix `c:`, fields `from:` and `in:`). A click on a hit, here or in the room's own search, opens the room
  scrolled to the message and marks it for a moment; a message further back is loaded first (a few pages
  at most, else Shale says it is not loaded), and a reply in a thread opens the thread.
Related: [[Settings reference]] lists what Settings → Matrix keeps.
