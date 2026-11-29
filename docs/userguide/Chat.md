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
  A pinned Chat tab stays pinned and shows the other room itself; notes you open from it still open in a new tab. Tabs come back after a restart with their room.
- **Notification settings are respected.** Shale reads each room's setting from your account (the "Notifications"
  of a room in Element: all messages, mentions and keywords only, or muted) and keeps it up to date, also when
  you change it in Element or on another device. A room with *all messages* shows how many messages are unread; with *mentions and keywords only*
  it counts only the messages that name you; a **muted** room has no count at all and shows a crossed-out
  speaker instead. A message that names you has its own look: `@1` in bold and in the warning colour (`4 @1`:
  four unread, one of them names you). The headings of the spaces, of the direct messages and of the other rooms,
  and the line under the room list ("Ada · Up to date · 7 @2 unread"), add up the rooms by the same rules: a
  muted room adds nothing to its space. A new message in a room you have open in a tab is announced by the notification
  center (see [[Notifications]]): the banner, the bell and, when you chose them, a sound and your system's
  notification. It says the room and who wrote, never what they wrote, and a click opens the room scrolled to
  the message. A muted room, or a room set to mentions only whose message does not name you, says nothing.
  *Settings → Notifications → Chat messages* switches it off or sets how often it may speak.
- **Change a room's notification setting** in the **⋯** menu of the room's header, under **Notifications**: *All
  messages*, *Mentions and keywords only* or *Mute*, the current one ticked (the room list's context menu, a
  right click on a room, has the same three). The setting is saved in your account, so Element and your other
  devices follow it. The room says **Saving…** until the server has taken it and the badge, the tick and the
  crossed-out speaker change then, not at the click; if it could not be saved, a message says why and the room
  stays as it was. Only this one setting is written: Shale creates no keyword and changes no setting for
  all your rooms.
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
- In an encrypted room a message that cannot be vouched for has a small badge by its time: "⚠ unverified"
  (the sender or their device is not verified), "⚠ not trusted" (the sending device is unknown or does
  not match the sender) or "⚠ not encrypted" (the message was sent in the clear into an encrypted room).
  Hover over it for the reason. Such a message may not be from who it says; verify the person (Settings →
  Matrix) to get rid of the first two. A saved chat gets a `> [!caution]` line at the end of that message.
- A message with a thread shows its number of replies; click it to read the thread beside the room.

# Pictures and files

Pictures load when they come into view. A file shows its name and size; **Download** fetches it
(decrypted), then **Save to…** copies it to a place you choose. Files of 25 MB or more say "Large
file" first. Decrypted files stay in memory (a bounded cache; nothing decrypted is written to disk by Shale) until you save one. Formatted messages keep bold, italic, code and code blocks.

Try it without an account: `shale --screenshot out.png --view chat` shows made-up rooms.

# Writing messages

![[chat-compose.png]]

Sending is being built (#847). In this version **only the demo account** has a working input box; the box of a real
account is greyed out and says "Sending is not enabled in this build.", and nothing you type there is kept or sent.
Try it with the demo account (**Settings → Matrix → Advanced → Add demo account**).

- The **input box** is under the room's timeline. It grows to six lines and then scrolls. What you type stays in
  the box of its room while Shale runs (switching rooms keeps each draft) and is **never written to disk**. A message that
  is empty or only white space is never sent.
- You write **Markdown**: `**bold**`, `*italic*`, `` `code` ``, fenced code blocks, quotes (`>`), lists, links, `~~struck~~`
  and tables with pipes. It goes out as the HTML subset that every Matrix client shows, and the plain text of the message is
  your Markdown as typed. Raw HTML you type is sent as text. A link is a link only with `https`, `http`, `mailto`, `ftp` or
  `magnet`; any other kind (`javascript:`, `file:`, `shale:`) is sent as its text.
- What only Shale knows is **not passed on as if it rendered**: a callout (`> [!note] Title`) becomes a quote with its
  title in bold, `[[a note]]` is its name (or its alias), never its path or content, an embed `![[note]]` is just the
  name (the note or picture is not sent), `%%comments%%` are dropped, and `$math$`, `==highlights==` and `#tags` stay the
  text you typed.
- **Preview** (a toggle below the box, on by default): shows what other clients will show, as it will be sent, with
  every keystroke; a text over 20,000 characters says "Preview off for long text". Switch the default off with
  **Settings → Matrix → Sending → Show a preview below the box**.
- **Ctrl+Enter** (Cmd+Enter on macOS) sends and **Enter** adds a line; the hint under the box says which. Choose
  **Enter** to send and Shift+Enter for a new line in **Settings → Matrix → Sending**. Enter never sends while an
  input method (for Japanese, Chinese, Korean) has its candidate list open. The **Send** button works with either setting.
- The **formatting bar** above the box has the buttons Bold, Italic, Code, Code block, Quote, List and Link. They write
  **Markdown into the text** and nothing else (no HTML, nothing that only Shale knows), so what a button writes is what
  you could have typed, and the preview shows it. With words selected a button wraps them (press again to unwrap them);
  with none it puts the markers in and the cursor between them. Quote and List act on every line you selected, and a second
  press takes the marker off. Code block puts a fence on lines of its own with the cursor after the opening fence, for the
  language; Link writes `[text](https://)` with the address selected. **Ctrl+B**, **Ctrl+I**, **Ctrl+E** (code) and
  **Ctrl+K** (link) press the buttons while the box has the keyboard (Cmd on macOS); you can change them in
  **Settings → Keybindings** (the group *Chat input box*), and the tooltips show them.
- **Emoji**: the smiley button under the box opens a picker with the emoji grouped as Unicode groups them and a search
  field that finds by name or shortcode, ignoring case and accents. A click or Enter puts the emoji at the cursor and the
  picker stays open until Esc or a click outside; a right click (or a long press) on an emoji that has skin tones offers
  them. The recently used emoji come first; that list is kept only while Shale runs and is never written to disk. Emoji
  that your fonts cannot draw are not offered. Typing `:` and two letters (`:sm`) opens a list of up to eight emoji under
  the cursor: Up and Down choose, **Tab or Enter** take one (Enter then does not send), Esc closes. A finished `:smile:`
  becomes the emoji when you type the last colon. The message carries the emoji itself, not the shortcode, and nothing
  is completed in code, in a link address or in a time like `10:30`.
![[chat-emoji.png]]

- Not built yet in this part: the undo window, the unencrypted-room warning, read receipts and typing notices (the settings
  for them are there and take effect with sending) and files as attachments.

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
- **Copy link to message** (in the same menu) copies a link like `[[Development 2026-11-27#^m-0f3a91c2d4b86e01]]`
  to paste into a note. A message that is not saved yet says **Save to vault and copy link**: it is saved first
  (with the consent above) and the link names the note it went to. The link opens the day's note; it will jump to
  the message itself once block links (`#^id`) are supported in links.
- **A range**: right-click the first message and choose **Select from here**, then right-click the last
  and choose **Select up to here** (or Shift-click both). A bar above the timeline says how many messages
  are selected: **Save to vault** or **Clear**.
- After a save, a line above the timeline names the note and **Open** shows it.
- A message is written **once**: saving it again does nothing, and a range that overlaps a saved one
  adds only the new messages to the note that has the others. The note's front matter has `type`
  (`chat-messages`, `chat-thread`, `chat-archive`), `network: matrix`, `account`, `room`, `room-id`,
  `date`, `senders` and the event ids. The messages read like a chat transcript, always **in the order they
  were sent**: a small heading for each new sender with the time and the name (`#### 14:05 · Ada Demo`, a
  muted line under it with the user id), the messages of the same sender within five minutes under that
  heading (each with its time, `*14:07*`), the id of each message (`^m-…`) at the end of its last line, a quote of what a message answers
  (`↩ Sender`), a mark for a message in a thread, the text (an edit shows the latest, with *(edited)* at its
  end), pictures embedded and files linked, reactions, and a plain note for a message that was deleted or could
  not be decrypted. A message that is saved later but is older is put where it belongs.
![[chat-archive-note.png]]

- **Archive this room automatically** (the **⋯** menu of the room): **one note per room and day**, in a folder
  per month: `Chat/<account>/<room>/2026-11/<room> 2026-11-27.md`, written as messages arrive, starting with
  this month. A later edit, deletion or reaction changes the message in its note. **Stop** in Settings →
  Matrix ends it.
  - **The archive follows the server.** An edit or a deletion of an archived message reaches its note **whatever
    its age**, also when the room is not open: the edited text replaces the old one in place (reactions, the
    quote of a reply and a saved file stay), a deleted message becomes *Message deleted*. A message that could not
    be decrypted when it was archived is written as a warning and its event id is listed in the note's
    properties (`undecrypted-ids`); when the keys arrive (recovery key, key backup, verification) the text is
    written in its place and the id leaves the list. Edits made while Shale was closed are found when it
    starts, for the latest 300 events of each archived room. Every rewrite is a normal save, so the
    [[File history]] keeps the earlier text of an edit. A deleted message is different: see
    **Deleted messages** below.
  - The name of a note has the room's name, so a link `[[Development 2026-11-27]]` (or its completion) goes to
    the right room; two rooms that share a name are told apart by a short code, `Development (3f9a) 2026-11-27`.
  - Each day's note has a line at the top and at the bottom that links the days of the room before and after
    it, `← [[Development 2026-11-26]] · [[Development 2026-11-28]] →`; when a day appears between two others,
    all three notes are brought up to date.
  - Every sender's heading is a link target: `[[Development 2026-11-27#09:12 · Ben Weber]]` goes to it (case,
    spaces and formatting do not matter). When the same time and sender appear twice in a day, the second
    heading ends in ` (2)`, the third in ` (3)`, so each link has one place. **Copy link to message** still
    copies the link to the message itself, `[[Development 2026-11-27#^m-…]]`.
  - The first version wrote one note per month (`2026-11.md`): those
    notes stay as they are, and their messages are not written again.
  - What you write above the first message of a note stays; a message you edited is not touched until it changes
    on the server.
- **Attachments of an automatically archived room** are saved too, by themselves and in the background
  (Settings → Matrix → **Also save attachments of automatically archived rooms**, on by default): a picture or
  file goes into `z_media/` like one you save by hand and is linked in its message; until then, and for good
  when it failed, the message says `Attachment not saved`. A file larger than **Largest file saved by itself**
  (250 MB by default), or one whose size the message does not give, is left alone; save it by hand from its
  message, whatever its size. The room's header and Settings → Matrix say how many files are still being
  saved and which ones could not be, with **Retry**. A file is saved once: restarting Shale or the sync
  never fetches it again. Switch the setting off and nothing is fetched, unless a room says otherwise (below).
- **Right-click a room** in the room list (the Chat tab or the sidebar's Chat pane) for its archive menu:
  **Archive this room automatically** (ticked while on; switching it on asks for the consent, as the ⋯ menu does),
  **Save attachments** (**On**, **Off** or **As the account**, which says what the account's setting is now),
  **Search this room's history**, **Open the room's archive folder** (only when the room has one; your file manager
  shows it) and **Archive settings…** (Settings → Matrix). A room's own choice for attachments overrules the
  account's setting for that room only, so a room can save its files while the account does not, or the other way
  round. It is kept with the room's automatic archive, so the choices are dimmed until the room is archived, and
  **Stop** brings the room back to **As the account**.

![[chat-archive-settings.png]]
- The folder (`Chat` by default) is set in Settings → Matrix. Chat notes are private for
  [[Publishing a vault|publishing]]: "all notes" leaves them out unless "chats" is ticked.
- **Search**: the notes are found by the search of the vault, also by their properties
  (`type:chat-archive room:Development`, `in:Development`, or `room-id:"…"` for exactly one room; see [[Search syntax]]).
  **Search this room's history** in the **⋯** menu of a room (**Ctrl+F** while a room is shown) looks through
  the messages this window has loaded **and** through the notes saved from this room, newest first
  (nothing is indexed on disk). A click on a loaded message opens the room scrolled to it and marks it for a
  moment (a message further back is loaded first, a few pages at most, else Shale says it is not loaded; a
  reply in a thread opens the thread); a click on a message of a note opens the note on that message.
  The search of everything (Ctrl+Shift+F, Space f g) lists the loaded messages too, as the source **Chat**
  (prefix `c:`, fields `from:` and `in:`).
# Deleted messages

Sometimes a password is shared in a chat and deleted a minute later. A message that is deleted in Matrix
must not stay in your vault, so Shale removes it from **everything it keeps**, without asking:

- Its note says *Message deleted* (the open note changes in its tab). A reply that quotes it, in any note of the vault, keeps its link
  to it, but not the preview of its text; a copy of the message saved by hand loses it too.
- The picture or file that Shale saved for that message into `z_media/` is deleted, and only that one (never a file the text of a message names, and not when any note of yours, a board or a link in another message names it).
- The undo steps of that note are dropped, so no **Undo** brings the text back. The copies of the note and of the
  file in `.trash/` lose it too. If the clipboard holds the text, it is emptied.
- **The file history and git history on your computer.** The older versions of the note are rewritten without the
  message (every version stays, only the text goes), and the old data is deleted from the repository. This
  runs in the background, at most once an hour; **Settings → Matrix → Deleted messages → Purge now** runs it at
  once (it says how many deletions wait). It never runs during a [[Git sync|sync]].

Most of this is not even needed: **chat notes wait before the history takes them.** A note of a chat and the
files it links are **not committed** by the file history or by a git sync until they were unchanged for
**24 hours** (**Keep chat notes out of the history for … hours**; 0 switches the wait off). A password that is
deleted within the day never reaches any history. The files stay in your vault the whole time; they are only
not committed yet. The cost: for that day the chat exists only in the vault folder, so a backup of the vault
folder (and a Syncthing or Nextcloud copy of it) sees it, but your git server does not.

**The git history that other devices and the server already have** is a different matter: removing text from
it means rewriting the history and replacing it on the server (a **force push**), which Shale otherwise never
does. So it is **off** until you turn on **Also purge deleted chat messages from the synced history (rewrites
history and force-pushes)** in Settings → Matrix → Deleted messages, by typing the sentence
`I agree to rewrite the synced history`. Even then Shale **asks before every run**: it shows how many commits it
rewrites and where it pushes, and does it only when you say **Rewrite and push**. The push is made only while
the server still is as it was when you were asked; if it moved, nothing happens and Shale says so. Every commit
after the first rewritten one gets a new id. Your **other devices** with Shale notice the rewrite in their next
sync (a file `.shale/rewrites.json` in the vault tells them, and Shale believes it only when the remote's history really lost what it names, and then only for notes of the vault and files below `z_media/` and `.trash/`) and rewrite their own copy: what they have not
synced yet is kept and put on top, and nothing is merged back from the old history. Until then, and on a device
that is off, the old history is still there.

**What no purge can reach** (Settings and this guide say it so you do not rely on it): annotated tags and stashes of the repository (they are not rewritten), the git server's own copies until it collects them, clones and forks of others, devices that are offline or run no Shale, Syncthing or Nextcloud file versions, backups of the computer and of the server, sites and exports already published, other chat clients, and the Matrix server itself. Shale
removes what it keeps, and leaves a deleted message in the Matrix server's hands (a redaction is the server's job).

Related: [[Settings reference]] lists what Settings → Matrix keeps.

Saved chat notes and the pictures and files saved with them are readable only by you (file mode 0600 on Linux and macOS; on Windows the access list names only you). A note you edit later keeps that.
