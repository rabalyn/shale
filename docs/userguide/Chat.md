---
features:
  - "Chat: Matrix rooms"
created: 2026-11-26T19:52:22+01:00
---
![[chat-rooms.webp]]

Read your Matrix rooms next to your notes. The **Chat** icon (a speech bubble) is in the ribbon once
a Matrix account has been added in **Settings → Add-ons → Matrix**. Back to [[Start here]].

It shows rooms, threads, replies, edits, deleted messages, reactions, pictures and files, and you can write
(see **Writing messages** below: messages, replies, thread replies, reactions, and editing and deleting your own
messages). Nothing is sent that you did not start yourself in the box or in a menu, and "read" marks and typing notices
are off unless you turn them on. Messages can be saved into the vault as notes
(see **Saving chats into the vault** below). New to it? [[Matrix at Northfield University]] walks through the first
sign-in, the verification and the first archived room (for any server, not only Northfield's).
Related: [[Feeds]] (Mastodon and Bluesky), [[Mail]].

# The Matrix add-on

Matrix is an add-on ([[Add-ons]]): a helper program that Shale starts when you sign in or open a chat account, not a part of Shale itself. It is not installed by default. Install it in **Settings → Add-ons** and switch it on, and everything below works.

- **While it is switched off**, its page **Settings → Add-ons → Matrix** says "Matrix is switched off." with the button **Click here to enable Matrix**, and what is on the page is shown but cannot be changed. Your accounts stay on the list, shown as not connected, and nothing of them is lost; they connect again when the add-on is on. The `shale matrix-versions`, `matrix-signin`, `matrix-signout`, `matrix-whoami` and `matrix-accounts` commands also need it: without it they say so and exit with a failure.
- **Accounts from an earlier Shale move over by themselves.** The first time the chat starts after the update, your accounts, their local stores (with the device keys and the verification) and their saved sessions are moved into the add-on's own place. Nothing is copied, nothing needs signing in again, and if a step fails the old data stay where they were and Shale tries again at the next start.
- **It reaches only your servers.** The add-on talks to the server of each account, the account service that server names for the sign-in, and its media server, and to nothing else. When a server sends it on to another address, Shale asks first, as for every connection ([[Connection security and keys]]): **Allow redirects to the new server for this connector**, **This is the new address of my server** (the account then uses the new server) or **Refuse**. After you answer, or after a sign-in, the add-on starts again at the next quiet moment so that it can reach the new server.

# Accounts

**Settings → Add-ons → Matrix** lists the accounts and signs in to new ones.

![[chat-settings.webp]]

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
  the server ended shows why and **Sign in again**, which keeps the messages you had not sent yet and puts them back into their boxes once you are signed in again. When
  **Sign out**, **Forget locally** or **Remove** would delete messages that were not sent yet (held ones, ones that did not leave, text you typed in a box, files that were not
  handed over), Shale first asks **Delete unsent messages?** and says how many; **Cancel** (or Esc) changes nothing. While the sign-out runs, the boxes of that account are off and keep their text; if the sign-out fails they work again.
- **Add demo account** (under Advanced; on its own when no Matrix client can be had, with the reason) adds a
  made-up account with made-up rooms that talks to no server. **Remove** takes it off.

The first account puts the Chat icon in the ribbon; like Mail and Feeds it can be placed in the
right sidebar (see [[Window layout]]), where it is a compact list of accounts, spaces and rooms.
Messages in encrypted rooms from before this device existed cannot be read until the device is
verified (see **Verify this device** below).

Which of the connections and the encryption of Chat resist a future quantum computer: [[Connection security and keys]].

# Verify this device

![[chat-verify.webp]]

A new device cannot read the encrypted messages that were sent before it existed. Under each account
in **Settings → Add-ons → Matrix**, and in a banner above a room, Shale says whether **this device is verified**
and whether the **key backup** is on, and offers two ways:

- **Use another device**: another device that is signed in to the same account shows a request; accept
  it there (Shale starts the comparison by itself, no QR code needed). Both devices show **seven pictures with their names**. If they are the same, in the same
  order, click **They match** (otherwise **They do not match**, which stops everything and warns you).
  A request that another device of yours makes pops up in Shale the same way: **Accept** or **Decline**.
- **Enter recovery key or passphrase**: the key (letters and numbers in groups of four) or the
  passphrase you saved when you set up the key backup. The field is masked and paste works. Shale uses
  it once and does not keep it. A wrong key says so and changes nothing.

![[chat-recovery.webp]]

With the key the device is verified, the keys of the older messages come down from the key backup (the
settings show "restoring the keys of older messages… n of m rooms") and the messages in an open room turn
into text by themselves. A message that still cannot be read says why, with a button where something
helps: "this message was sent before this device was added" (enter the recovery key), "the sender did not
share the key because this device is not verified" (verify), "the account has no key backup, so its key is
gone", "sent before you joined the room". **Your devices** lists the account's devices and which are verified.
A device counts as verified only after you did one of these two steps on it, also when another app has marked it already.

Shale never creates or resets anything in this step: an account without a recovery key or a key backup is
told so; set them up in another Matrix client. A QR code is not offered, the pictures do the same.

# Rooms and messages

![[chat-thread.webp]]

- The Chat view works like a chat app: the **rooms** of every account are on the left (**Unread** and
  **Favourites** on top, then spaces with their rooms, direct messages, other rooms, with unread counts; a tooltip says which are encrypted; the list scrolls
  and its width can be dragged), the **chosen room** is on the right. A click on a room shows it in the same
  tab; Shift or middle click opens it in a tab of its own. Without a room the right side says "Choose a room."
  A pinned Chat tab stays pinned and shows the other room itself; notes you open from it still open in a new tab. Tabs come back after a restart with their room.
- **Notification settings are respected.** Shale reads each room's setting from your account (the "Notifications"
  of a room in Element: all messages, mentions and keywords only, or muted) and keeps it up to date, also when
  you change it in Element or on another device. A room with *all messages* shows how many messages are unread; with *mentions and keywords only*
  it counts only the messages that name you; a **muted** room has no count at all and shows a crossed-out
  speaker instead. A message that names you has its own look: `@1` in bold and in the warning colour (`4 @1`:
  four unread, one of them names you). The headings of the spaces, of the direct messages and of the other rooms,
  and the line under the room list ("Ada · Up to date · 6 @2 unread"), add up the rooms by the same rules: a
  muted room adds nothing to its space. A new message in a room you have open in a tab is announced by the notification
  center (see [[Notifications]]): the banner, the bell and, when you chose them, a sound and your system's
  notification. It says the room and who wrote, never what they wrote, and a click opens the room scrolled to
  the message. A muted room, or a room set to mentions only whose message does not name you, says nothing.
  *Settings → Notifications → Chat messages* switches it off or sets how often it may speak.
- **Unread and Favourites on top of the list.** The list starts with **Unread**: the rooms and direct messages that
  are not muted and have something to count (an unread message in a room of *all messages*, an unread message that
  names you in a room of *mentions and keywords only*). Under it comes **Favourites**: the rooms and direct messages
  you marked as favourites. A room is shown **once**: an unread room is only in Unread (also a favourite one; it goes
  back to Favourites when you have read it or muted it), and a favourite is not repeated in its space, the direct
  messages or the other rooms. A space whose rooms all moved up keeps its heading. Inside each group the most recently
  active room is first, and the **Filter rooms** field narrows the two groups by name like the others. The headings
  carry the counts of the rooms they show (`Unread  (4 @1)`), so the line under the list is unchanged. A group
  without a room is left out; spaces are never in the two groups.
- **Mark a favourite**: **Add to favourites** (or **Remove from favourites** when the room is one) in the **⋯** menu of
  the room's header and in the right-click menu of the room in the list; a space has no such entry. A favourite is
  Matrix's `m.favourite` tag of the room in your account, so a room you marked in Element is a favourite in Shale and
  the other way round. The entry says **Saving…** until the server has taken the tag, and the room moves then, not at the
  click; if it could not be saved, a message says why and the room stays where it was. Only this tag is written (the
  `m.lowpriority` tag is removed when you add the favourite, as Matrix asks, and is not shown).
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
- **When the connection fails, it says why.** The line of the account reads "Sync problem: the room list could not be synced: …" followed by the reason the server or the library gave (for example the answer of the server), shortened to one line, with access tokens, passwords and the query part of addresses taken out. The add-on's own notes on it are in its log file (see [[Add-ons]], "What an add-on says when it fails").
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
file" first. Decrypted files stay in memory (a bounded cache; nothing decrypted is written to disk by Shale, except the file of a message that could not be delivered, see below) until you save one. Formatted messages keep bold, italic, code and code blocks.

Try it without an account: `shale --screenshot out.png --view chat` shows made-up rooms.

# Writing messages

![[chat-compose.webp]]

You can write in any room of a signed-in account, and in the demo account's rooms (**Settings → Add-ons → Matrix → Advanced → Add
demo account**) to try it without a server. Everything here is built so that a message does not go out by accident, and so
that you know who can read it.

- The **input box** is under the room's timeline. A long line breaks into rows at the width of the box, and the box grows with its rows to six, then it scrolls. What you type stays in
  the box of its room while Shale runs (switching rooms keeps each draft) and is **never written to disk**. A message that
  is empty or only white space is never sent.
- You write **Markdown**: `**bold**`, `*italic*`, `` `code` ``, fenced code blocks, quotes (`>`), lists, links, `~~struck~~`
  and tables with pipes. It goes out as the HTML subset that every Matrix client shows, and the plain text of the message is
  your Markdown as typed. Raw HTML you type is sent as text. A link is a link only with `https`, `http`, `mailto`, `ftp` or
  `magnet`; any other kind (`javascript:`, `file:`, `shale:`) is sent as its text.
- What only Shale knows is **not passed on as if it rendered**: a callout (`> [!note] Title`) becomes a quote with its
  title in bold, `[[a note]]` is its name (or its alias), never its path or content (but a link to exactly one file of your vault
  attaches that file, see **Files as attachments** below), an embed `![[note]]` is just the
  name (the note or picture is not inlined; an embed of one file of your vault attaches it like a link), comments (`%%comments%%` and `<!-- comments -->`, also over several lines) and your own versions are dropped (a quiet line under the buttons says how many stay in the box), and `$math$`, `==highlights==` and `#tags` stay the
  text you typed.
- **When Shale cannot tell what is private, nothing is sent.** A `%%` or a `<!--` that has no clear partner (`50 %% x` on one line
  and `%%a private note%%` on the next, an unclosed `<!--`, a comment inside a comment) could pair the wrong marks, so Send is off,
  the send key does nothing, no file dialog opens, the text stays where it is, and a line under the buttons names the line. Close the
  comment, or write the sign in code (`%%`), and it can go. Code, in backticks or a fenced block, keeps its signs.
- **Preview** (a toggle below the box, on by default): shows what other clients will show, as it will be sent, with
  every keystroke; a text over 20,000 characters says "Preview off for long text". Switch the default off with
  **Settings → Add-ons → Matrix → Sending → Show a preview below the box**.
- **Ctrl+Enter** (Cmd+Enter on macOS) sends and **Enter** adds a line; the hint under the box says which. Choose
  **Enter** to send and Shift+Enter for a new line in **Settings → Add-ons → Matrix → Sending**. Enter never sends while an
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
![[chat-emoji.webp]]

- **Links with `[[`**: typing `[[` opens the same list of your notes and files as the notes editor does, under the cursor
  (type a `.` in the name to see files too). Up and Down choose, **Tab or Enter** take an entry (Enter then does not send),
  Esc closes. The entry is written as a link, and when it names a file of your vault the **chip** of **Files as attachments**
  below appears under the box. The list shows only what that chip would accept: a name that two files have (write the folder),
  a file that is gone or has become a link to somewhere outside the vault, and anything in a hidden folder are left out. Nothing
  is completed inside code, in the address of a link, or when no vault is open. A box that sends no file (the box of a thread,
  a box with a "Replying to" strip, or one that edits a message) lists **notes only**, each row says "plain link, no file", and
  the link goes as the plain text of its name.
![[chat-link-list.webp]]

- **Undo window**: after the send key or **Send**, the message is **not** sent. It waits on your computer for 5 seconds
  (**Settings → Add-ons → Matrix → Sending → Undo window**, 0 to 30; 0 sends at once). A line under the timeline says "Sending in 4 s…"
  with **Undo** (the text comes back into the box and nothing has left your computer) and **Send now**. Messages leave
  in the order you wrote them, also when you change room, tab or view meanwhile (the line then names the room). When you
  close the window with messages waiting, Shale asks "N messages are waiting to be sent: Send now, Discard, Cancel"; signing
  out or removing the account asks first (see Accounts above); an account that only disappears from the settings keeps them (see below). A message that cannot be handed over when its time is up
  (the account is not connected, or the room is not encrypted any more) is not lost: it goes back into the box with the reason.
- **A message that could not leave when Shale closed**: when Shale ends (a shutdown, a logout, an error, or a close after
  **Send now**), messages that were waiting are sent at once. If the chat program does not confirm that it stored a message
  in time, Shale keeps it in a file in its data folder. With Matrix chat storage checks, it asks the account whether the
  message was stored when the account comes back; older chat programs that do not support this check follow the recovery
  path at once. It is **never sent by itself**. If the recovery notice says it **may have been sent**, look in the room first.
  If the chat program stops **while Shale waits for its answer** about a message, an edit or a file, Shale checks with
  the account whether it stored that send. For up to 60 seconds a line beside the box says it is checking; the message
  stays in the recovery file. If the account confirms the ID, Shale removes the entry without a warning: this means it
  is queued, not delivered, and a later send failure still appears as usual. If the account
  does not know the ID, does not come back, or does not answer in time, Shale says that the message **may have been sent**,
  and you should look in the room first. Should the account confirm the send after all, later, Shale says so: do not send it
  again. The text comes back into the box only when the box is empty, and then a note beside it says the same until you send or clear
  the text. If the box holds other text, nothing in it is touched: the message is shown above the box with **Put in the
  box**, **Copy** and **Delete…**, and it never goes into the box by itself. **Put in the box** is greyed out while you edit or answer a message (an edited or answered message goes only into an empty box). The note beside the text goes when you send or clear it. It is also kept in the file at once.
  Files that went with it are not kept: add them again. Only messages you sent are kept, never what you merely typed.
  **The file is not encrypted.** A message that could not be delivered lies readable on this computer until it is
  delivered or you delete it, also one for an encrypted room, and whoever can read your files or your backups can read it.
  Only your own account can open the file by the system's rules, and it is deleted as soon as no message is left in it.
  Removing an account, signing out of it or forgetting it (after the question **Delete unsent messages?**) deletes that account's messages from it; removing the last account deletes the file unless messages of another account that only dropped out of the settings are in it. A settings file that is edited, damaged, rolled back or replaced, or an empty list of accounts, deletes nothing. A damaged file that was set aside (its name has `.broken-` and a date) also holds readable messages: it is removed only when you remove the last account, and Shale names it when you sign out of one of several. If the file is damaged you are told and it
  is kept aside; a file of a newer Shale is left as it is.
- **Messages that wait for their account** (an account that is missing from the settings): when an account disappears from the settings while messages were held or not
  confirmed, Shale does not drop them and does not send them through another account. It writes them to the same file at once (so the file now holds the Matrix user ID
  and the room's name too, readable like the rest), says "2 messages for @you:example.org were not sent…" and shows a line **"2 messages wait for an account that is not in the
  settings."** with **Show…** at the top of the chat view, in the chat pane of the sidebar and in Settings → Add-ons → Matrix. The window **Messages that wait for their account** lists each
  one with its user, its room, the text and **Copy** and **Delete…**. When the account is there again, under the same id or when you sign in again as the same Matrix user, the
  messages go back into their boxes with a notice and are **never sent by themselves**. Text you merely typed stays in its box for as long as Shale runs and is never written to the
  file. If the file cannot be written (a full disk, a file of a newer Shale), Shale says that the messages are kept only until Shale is closed.
- **Sending, failing, retrying**: once the hold is over the message shows in the timeline at once, as yours, with
  "Sending…". When the server has it, it is a normal message (no second copy). If the connection is down it says "Waiting for
  the connection…" and goes out by itself when it is back; a message still waiting when you quit goes out the next time the
  account connects (the timeline says so). **Cancel** takes back a message that has not been sent. A message that failed says
  "Not sent:" with the reason in words (no connection, the server refused it, too large, a trust problem, or something else)
  and offers **Retry** and **Discard**. A message you sent is saved to a chat note (see below) only when the server's own copy
  comes back with the sync: one that was undone or discarded is in no note.
- **Messages that have waited more than a day**: what you wrote goes out by itself when the connection is back, also after a
  restart and in rooms you do not open, as long as it is less than a day old. If something in a room is older than 24 hours, or
  Shale cannot tell how old it is, **nothing of that room is sent** until you answer, so the order stays. This holds for messages,
  replies, edits, reactions and files. A deletion is never asked about, however old: a message you deleted should not stay for others. It
  goes out by itself, or right after your answer when something older holds its room, and **Delete…** leaves it in place. A window **Messages that have waited** names each room with the number:
  **Send**, **Delete…** (it asks once; only the old entries are removed, and what is younger then goes out. If another entry became old
  while the question was open, nothing happens and you are asked again with the new number), **Show room** and
  **Later**. While something is held, a line "N messages wait for your answer." with **Show…** stays above the chat. A new
  message in such a room brings the window up again. **Send** counts until Shale is closed: after a restart you are asked again. An older Matrix add-on sends the waiting messages as before and does not ask.
- **Edit your own message**: right-click a message of yours that is a text (not a file, not one that is still sending) and choose
  **Edit**. The box then holds the message as you typed it, a strip says "Editing your message" with **Cancel**, and **Send** is
  **Save**. Saving works like sending: the same Markdown rules, the same key, the same undo window ("Saving in 4 s…" with
  **Undo**, which puts the box back in edit mode). A text you did not change sends nothing. What you had typed before is kept and comes back
  when the edit ends. The message then shows the new text with "(edited)". An edit is **not** a deletion: the earlier text stays
  visible to others in their edit history ("Earlier versions stay visible to others"), on the server, and in your vault's file
  history for as long as the holding window of deleted messages allows. If Shale cannot hand the edit over, it goes back into
  the box with the reason. You edit only your own messages, at any age. **If the server refuses the edit later** (Shale's
  send queue hands it over after the undo window, and it may fail then, for example without the right to write there), the message
  says "Edit not saved:" with the reason in words and two buttons. **Retry** tries again. **Discard** drops the edit: the message shows
  its earlier text again, and the text you typed goes back into the box in edit mode, so it is not lost (**Cancel** on the strip
  ends the edit). While the queue is still at it, the message says "Saving your edit…", or "Waiting for the connection to save your
  edit…" when you are offline; the queue sends by itself when the connection is back. An edit that waited when Shale was closed
  is still there after the restart, with the same line.
- **Delete your own message**: right-click it and choose **Delete…**. A question names the room: "Delete this message for
  everyone in ‹room›? Other clients will show it as deleted." It also says that Shale removes its own copies of the text
  once the server confirms the deletion, and lists what no deletion can reach (see [[Chat#Deleted messages]]). You may add a reason, which the room
  sees. **Cancel** has the keyboard; there is no undo window, because a deletion cannot be taken back. The message says
  "Deleting…" until the server's deletion arrives and then "Message deleted". **Shale purges its copies when that deletion
  arrives from the server, not when you click**: a deletion the server refuses (you may not delete it) purges nothing, and the message
  stays. A deletion that the server refuses **later** (after the question) says "Not deleted:" with the reason, **Retry** and
  **Discard**; Discard keeps the message as it was. Offline, it says "Waiting for the connection to delete…" and goes out when you are
  back, also after a restart. A message that is not sent yet is not deleted but cancelled (**Cancel** under it). Messages of other people are not
  deleted or edited from Shale.
![[chat-edit.webp]]
![[chat-delete.webp]]
- **Reply to a message**: right-click any message you can read (not a deleted one, not one that cannot be decrypted) and choose
  **Reply**. A strip above the box says "Replying to Ben: the first line of his message" with a **✕** that drops it. The reply
  goes through the same Markdown rules, the same key and the same undo window as any message (**Undo** puts the strip back too);
  other clients show it with a quote of the message, and the person you answer is mentioned, so their client may notify them
  (not when you answer yourself). Your own timeline shows the reply with the quote above it.
![[chat-reply.webp]]
- **Reply in a thread**: **Reply in thread** in the same menu opens the thread's panel beside the room for that message, with
  the keyboard in the panel's box. A message that has no thread yet becomes the root of one with your first reply. The panel's box
  is a box like the room's (its own draft per thread, the same key, undo window, warnings and states, and the same **Reply**
  for a message inside the thread); what you write there is a reply in the thread, shown in the panel, and as the count and the
  latest reply under the root in the room. If the thread's first message was deleted, the box says so and is off. In the panel
  your own replies can be deleted and edited like in the room: **Edit** opens the reply in the panel's box, and an edit that cannot be handed over goes back to that box.
![[chat-thread-box.webp]]
- **React to a message**: move the pointer over a message: a bar at its top right offers six emoji (👍 ❤ 😂 😮 😢 🎉) and a button for the
  whole emoji picker; **React…** in the message's menu opens the same picker. A click on an emoji puts your reaction on the message; a click on a
  chip under a message (it shows who reacted on hover, and is highlighted when it is yours) adds yours or takes it back. There is no undo window and
  no question: click again to undo. If the server refuses it, a message says why and the chip is as it was. A deleted message and one that cannot
  be read take no reaction.
![[chat-react.webp]]
- **In your chat notes** (see below) all of this arrives with the sync like anyone else's messages: a reply has its quote line (with a link when the
  message it answers is in the note), a thread reply says it is one, reactions are counted under the message, and a reaction you add or take back, or
  a message you edit, changes the block where it is. The local echo of a message you just sent is never in a note.
- **Is the room encrypted?** A room that is **not encrypted** says so above the box, in the warning colour: "This room is
  not encrypted. The server and its administrators can read what you send.", and the **Send** button carries an open lock.
  An encrypted room says "Encrypted" with a closed lock. While the device cannot tell yet, the box is off and says why.
- **Your device**: a device that is not verified may send, but other people see a warning on your messages, and the box says
  so. Sending never starts a verification or creates keys; the banner above the box (see [[Chat#Verify this device]]) stays.
- **Who gets the key of an encrypted message** follows **Element X**: the message goes to every device of the people in the room,
  except that a send **fails** when a person *you verified* has a new device that is not signed by them, or has a new identity.
  Shale then says whose device or identity it is and offers **Withdraw verification…** or **Pin the new identity…** (each asks first, naming
  the person), then **Retry**; it never does either by itself and never sends to that device without one of them. The switch
  **Settings → Add-ons → Matrix → Sending → Exclude insecure devices when sending** (off by default, as in Element X) sends keys only to
  devices that their owner has signed and shows messages of devices that are not cross-signed as unreadable; the box then says
  "Devices that are not cross-signed cannot read your messages." Changing it ends the connection of the accounts and builds it
  again; messages that wait are not lost.
- **Read receipts** (**Settings → Add-ons → Matrix → Sending → Read receipts**, `off` by default): `private` or `public` tells the
  server that you read the room **only** for the room that is open in the focused window, scrolled to its last message, after it was shown for 2 seconds. Never for a room in the
  background and never by the archive. With `off` Shale's own unread counts still reset when you read a room here; other clients
  keep showing it as unread.
- **Typing notices** (**Settings → Add-ons → Matrix → Sending → Tell the room while I type**, off by default): when on, the room sees that you type
  (at most one notice every 4 seconds, ended when the box is idle for 5 seconds, sent, emptied, left or the account goes offline).
  Off sends nothing, not even the end of a notice. The notices of others are not shown.
- **Saving a chat to notes stays read-only** toward the server: archiving, searching and the notification center never send a
  message, a receipt or a typing notice; only what you start in the box and the menu of a message does.
- **Files as attachments**: a `[[link]]` or an embed `![[…]]` in the box to **one file of your vault** (`[[Report.pdf]]`, `![[Report.pdf]]`, `[[Notes/Plan]]`, a note
  or a picture) sends that file, as a message of its own **after** your text. Under the box a **chip** shows the file's name,
  kind and size, with a cross that takes the link out of the text (an embed leaves with its `!`). A link that names no file, several files of the same name
  (write the folder too), a folder, or something outside the vault is shown in red with the reason and goes as the plain text of
  its name, never as a file; an embed that names no such file stays its plain name, with no chip. Only the file you linked leaves: the notes and files that a note links or embeds, its backlinks,
  its folder and its attachments are **not** sent (a chip for a note says "It links to 3 other files; they are not sent."). Files
  are read through the vault only: nothing outside it, nothing hidden (`.shale/` and other folders whose name starts with a
  dot), and a symbolic link, or a file in a folder that is a link, is not followed and is refused with the reason on its chip. A file is read within a size limit (the server's, never more than 25 MB), and the name that goes out is one line without hidden or control characters. The message carries the file's **name** and type, not its path,
  front matter or note id; a note goes as `m.file` with its Markdown exactly as it is on disk, a picture as `m.image`. In an
  encrypted room the file is encrypted before it leaves.
![[chat-confirm.webp]]
- **A file is sent whole.** While a sync, a restore, a move or an import is changing files, or while an unfinished pull has not
  been repaired, it is not read: the question for the file says why, and nothing leaves. Changes you typed into the file are saved first.
- **Every file asks first**: pressing Send opens a **question for each file**, one after the other, also for a file you sent a moment
  ago. It names the room and the account, whether the room is encrypted ("Encrypted: only the room's devices can read it", or
  "**NOT encrypted: the server and its administrators can read it**" in the warning colour), how many people will receive the file,
  the file and its size (and the most that can be sent: what the server takes, never more than 25 MB). **Cancel has the focus**, so Enter says no, and the key that sends the box
  does not answer it. Nothing is remembered: there is no "don't ask again" and no "yes to all". **Cancel** at any of them ends the whole
  send: nothing was sent, and the text and the chips stay in the box. Only after the last **Send file** does the text go (through the undo
  window above) and the files after it. A file larger than the server takes, or larger than the 25 MB that Shale sends at most, is refused, naming the file and the limit. If a file changed after you
  answered, it is **not** sent: the question comes again with the file as it is now.
  A note goes as the file is on disk, so its comments (`%%…%%`, `<!-- … -->`) and your own versions go along. The question says so in the
  warning colour ("This note holds 2 comments and 1 version of your own. They are sent with the file."): how many, never what they say.
  It is a warning, **Send file** still works, and the file is not changed.
- **The personal-data check**: for a note the question runs the same check as publishing a site (see [[Publishing a vault]]) before
  its button is enabled, on this computer and offline. When it finds something (an address, a phone number, an IBAN…) it lists
  what, where and a preview, and **Send anyway (I checked)** works only after you used **Open the note** (it opens in a tab) and the
  question was asked again. Notes of the chat archive (below your chat folder, `type: chat-messages`) and guarded data (address books,
  the ticket folder, imported mail and tickets) always need this step, finding or not. The check also looks for the full names and
  street addresses of your own contacts (your address books and the notes with `type: person`), in the note and in the name of the
  file, also of a picture. If your list of contacts is too long to be checked to the end, the question says so, and the step is needed
  for every file. The same holds when a note in one of your address books cannot be read (for example its text is damaged): the question names the note and says that its names and addresses were not looked for; open the note, convert it to UTF-8, or check the file yourself. A choice that publishing remembers is not used
  here. A note is read the way the vault reads it, so a note in Windows-1252 is checked with its umlauts; one that cannot be read as text (for example UTF-16 or damaged text) is **not sent** and the question says why. If the check cannot run, fails or takes too long, the note is **not sent** and the question says why; there is no switch that
  skips it. A picture, a PDF or an archive is not read for personal data ("Not checked for personal data (a picture)"); it is only
  checked by where it lies.
- **While it uploads**: the file is a task in the **corner indicator** ("Sending *name*… (40 %)") with **Cancel**, and the timeline
  shows your file as yours with "Uploading *name* 40 %" and **Cancel**; when it has gone it is a normal message. Cancel before the
  file left sends nothing. Closing the window while a file waits asks first, like for a message that is held. When the server refuses
  a file, or it cannot be handed over, you are told in words what happened; an error never holds the text of a message or the
  content of a file.

# Saving chats into the vault

![[chat-archive.webp]]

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
  root or a reply), **Save *file* to vault** (the file goes into the chat folder's `data/` folder, below the year and month, in a folder named like the note, linked in the note).
- **Copy link to message** (in the same menu) copies a link like `[[Development 2026-11-27#^m-0f3a91c2d4b86e01]]`
  to paste into a note. A message that is not saved yet says **Save to vault and copy link**: it is saved first
  (with the consent above) and the link names the note it went to. The link opens the day's note; it will jump to
  the message itself once block links (`#^id`) are supported in links.
- **A range**: right-click the first message and choose **Select from here**, then right-click the last
  and choose **Select up to here** (or Shift-click both). A bar above the timeline says how many messages
  are selected: **Save to vault** or **Clear**.
- After a save, a line above the timeline names the note and **Open** shows it.
- A save never stops the window. When the files of the vault are busy (a sync is running) or a file of a message is still on its way, the save **waits**: a line above the
  timeline says what for ("Saving 3 messages waits for the sync to finish"), with **Cancel**. It is written as soon as it can be, with the messages as they are then.
  Leaving the vault waits for it, and the vault stays open when the save cannot be made. When you close Shale while a save still waits, Shale asks: it lists the save and what it
  waits for, and closes by itself when it is written. **Try again** tries it now, **Save a copy elsewhere…** writes the messages into a folder you choose, **Close without them**
  (it asks once more) gives the save up, and **Cancel** keeps Shale open and the save waiting. A save that cannot be written when Shale closes goes into the recovery folder.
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
![[chat-archive-note.webp]]

- **Archive this room automatically** (the **⋯** menu of the room): **one note per room and day**, in a folder
  per month: `addons/Chat/<account>/<room>/2026/11/<room> 2026-11-27.md`, written as messages arrive, starting with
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
  - What you write above the first message of a note stays, and so does what you write below the heading of a day
    (`## 2026-11-20 Fri`) in a saved range or thread; a message you edited is not touched until it changes on the server.
- **Attachments of an automatically archived room** are saved too, by themselves and in the background
  (Settings → Add-ons → Matrix → **Also save attachments of automatically archived rooms**, on by default): a picture or
  file goes into the chat folder's `data/` folder like one you save by hand and is linked in its message; until then, and for good
  when it failed, the message says `Attachment not saved`. A file larger than **Largest file saved by itself**
  (250 MB by default), or one whose size the message does not give, is left alone; save it by hand from its
  message, whatever its size. The room's header and Settings → Add-ons → Matrix say how many files are still being
  saved and which ones could not be, with **Retry**. A file is saved once: restarting Shale or the sync
  never fetches it again. Switch the setting off and nothing is fetched, unless a room says otherwise (below).
- **Right-click a room** in the room list (the Chat tab or the sidebar's Chat pane) for its archive menu:
  **Archive this room automatically** (ticked while on; switching it on asks for the consent, as the ⋯ menu does),
  **Save attachments** (**On**, **Off** or **As the account**, which says what the account's setting is now),
  **Search this room's history**, **Open the room's archive folder** (only when the room has one; your file manager
  shows it), **Archive settings…** (Settings → Add-ons → Matrix), and at the end the room's notification setting and
  **Add to favourites** / **Remove from favourites**. A room's own choice for attachments overrules the
  account's setting for that room only, so a room can save its files while the account does not, or the other way
  round. It is kept with the room's automatic archive, so the choices are dimmed until the room is archived, and
  **Stop** brings the room back to **As the account**.

![[chat-archive-settings.webp]]
- The folder (`Chat` by default) is set in Settings → Add-ons → Matrix. Chat notes are private for
  [[Publishing a vault|publishing]]: "all notes" leaves them out unless "chats" is ticked.
- **Search**: the notes are found by the search of the vault, also by their properties
  (`type:chat-archive room:Development`, `in:Development`, or `room-id:"…"` for exactly one room; see [[Search syntax]]).
  **Search this room's history** in the **⋯** menu of a room (**Ctrl+F** while a room is shown) looks through
  the messages this window has loaded **and** through the notes saved from this room, newest first
  (nothing is indexed on disk). The first 60 hits are listed; scroll to the end of the list, or click
  the line there, for the next 60, up to every hit. A click on a loaded message opens the room scrolled to it and marks it for a
  moment (a message further back is loaded first, a few pages at most, else Shale says it is not loaded; a
  reply in a thread opens the thread); a click on a message of a note opens the note on that message.
  The search of everything (Ctrl+Shift+F, Space f g) lists the loaded messages too, as the source **Chat**
  (prefix `c:`, fields `from:` and `in:`).
# Deleted messages

Sometimes a password is shared in a chat and deleted a minute later. A message that is deleted in Matrix
must not stay in your vault, so Shale removes it from **everything it keeps**, without asking. This is the same
for a message of **yours** that you delete from Shale (see [[Chat#Writing messages]]): the purge starts when the server's deletion comes
back with the sync, not at your click.

- **What you wrote under it stays, and Shale asks.** If you wrote under the message, or changed it, in its note, your text is kept
  between `<!-- shale: mine -->` and `<!-- /shale: mine -->` below the *Message deleted* line, because Shale cannot tell your words from
  the sender's. A window asks (when you are not typing, and from **Settings → Add-ons → Matrix → Deleted messages → Show**): "This message was
  deleted. Your text below it may contain parts of it. Delete your text too?" with **Keep** or **Delete** for each message and **Later**; closing
  the window is Later, never Delete. Keep is remembered and is not asked again by itself. The window says what Delete does: your text below the message is deleted, also from the earlier versions of the note in its history. Delete takes exactly the text that was shown out of the note, its undo
  steps, its copies (`(conflict …)`) and the copies in `.trash/`; **the earlier versions of the note in the file history and the git history are cleaned of every block below that message by the next purge of the history**, the newest version and a copy on the server too (with your yes, as for the message itself): only text you wrote after your answer stays (also when you edited it since), on every device and in every copy, and so does any block whose text is not one of the deleted ones or of the older drafts of them. When Shale finds no note in your vault outside the trash that holds the message (a copy in the trash is not your note), it cannot tell what you wrote below it: then no older draft is removed, only the text you chose to delete, and the report says how many earlier versions may still hold it. Versions with a damaged or newer check line are left as they are and the report of the purge says how many; it also says while a question is open that the message waits for your answer.
  Notes that were saved before this version have no record of what Shale wrote, so the first deletion in them asks too.
- Its note says *Message deleted* (the open note changes in its tab). A reply that quotes it, in any note of the vault, keeps its link
  to it, but not the preview of its text; a copy of the message saved by hand loses it too.
- The picture or file that Shale saved for that message (in the chat folder's `data/` folder, or in `z_media/` for one saved by an older Shale) is deleted, and only that one (never a file the text of a message names, and not when anything else in your vault uses it: a note that links it by its path, by its short name or by a relative link, a canvas, a drawing, a diagram of an add-on such as draw.io, a base or a text file, also when the link is in an open file that is not saved yet; when in doubt the file stays: a compressed diagram, for example, cannot be searched, so its file stays and is named in the report).
- The undo steps of that note are dropped, so no **Undo** brings the text back. The copies of the note and of the
  file in `.trash/` lose it too. If the clipboard holds the text, it is emptied.
- **The file history and git history on your computer.** The older versions of the note are rewritten without the
  message (every version stays, only the text goes), and the old data is deleted from the repository. This
  runs in the background, at most once an hour; **Settings → Add-ons → Matrix → Deleted messages → Purge now** runs it at
  once (it says how many deletions wait). It never runs during a [[Git sync|sync]].
- **Every version of the history is searched, whatever the note was called then.** A note that you moved or renamed
  has its earlier versions under the earlier name; Shale finds the message in them by its block id (`m-` and 16
  hex digits) and takes the text out, but only from a version that is the same chat note: the same kind, account,
  room and day (a note of a month and the note of a day of it count as the same). A version of another room, account
  or day with the same id, a note of yours that only links to the message, and a note whose properties are missing
  are not changed. In the quote of a reply the preview text of the message goes (the link stays); nothing else of
  that note changes. Whatever holds the block id and is **not** cleaned is counted and said, never passed over: a
  version that cannot be read as text or written back in its encoding, one that starts with two byte order marks,
  one larger than 64 MB, a chat note that is not known to be the same note, and a quoted, indented or hand-made copy
  of the message's block (Shale does not change a copy it did not write). The history is then not said to be clean:
  the deletion leaves the queue with a **report** in Settings → Add-ons → Matrix → Deleted messages (notes and counts, never
  the text), which stays until you press **Dismiss report**. The report also names a file that is still in your vault with the text under another name (Shale does not change your files: delete or edit it, or the next save commits the text again), a quote from a note that is not known to be the same, and, on a device that takes in a rewrite from another one, what the remote's history still holds (that device does not rewrite the remote's commits). A version in the current form that has the message taken out is written with `\n` line ends. Not found: a copy of a message
  that has lost its block id, and attachments saved under an earlier name. A UTF-16 note that holds the message (with or without a byte order mark) is only counted, never read or changed.

**What the clean-up of your files could not do is named.** When a message is deleted, Shale cleans every note that holds it: the note itself, other notes that quote or copy it, and the
copies in the trash. A note in a single-byte encoding (Windows-1252, ISO-8859-1 and the like) is cleaned in its own encoding, with every other byte as it was; a byte order mark stays.
A note that Shale **cannot clean** is left exactly as it is and is named in the **report** (Settings → Add-ons → Matrix → Deleted messages), and a toast says so once: a note in UTF-16 or another
form that cannot be read as text and may hold the message (a note that does not hold it is not named), a note that cannot be read at all, a note that another program saved while Shale
cleaned it, a text that the note's encoding cannot hold, and a folder that cannot be listed. For such a note nothing is rewritten in the history (a save would write the text there again),
and the status never says that everything is clean while a line of the report is open. **Shale keeps such a deletion in a small list** on this computer (next to the queue of the purge, never a text) and tries the note again when Shale starts and then every hour: when you have saved the note as UTF-8 again (or moved it), the deletion is made, the history is queued, and the entry goes. A note that still cannot be changed keeps its entry and says nothing new; so does a note somewhere in the vault that cannot be read and may hold the message (the entry stays until it can be told that nothing holds it). If Shale was closed, or the history queue could not be written, after the note was changed, the retry makes good what is missing (the saved file of such a message is not found again: delete it yourself). Messages that you deleted and whose note is in UTF-16 are asked for by Shale all the same, so the note is named. While the list has entries the status says that the history is not clean. Until a note is clean, nothing else is written into it: a sync leaves that day's note out, and says so, and a save into it stops with a message. The lines of the report stay until you press **Dismiss report**. **A saved attachment** of the deleted message is removed only when no note names it; a note in a single-byte encoding that names it keeps it, and a file that stays
because a note or drawing that cannot be read may use it is named in the report as well.
**While a drive or share inside the vault is not connected** ([[Git sync]] says how Shale knows), its notes may use the file or hold the message, so the file stays, the deletion waits
in the list, the history is not rewritten and the search for messages deleted earlier is not finished. Connect the drive: Shale goes on by itself within the hour.

**While the history is cleaned, you can keep working.** Searching the history and building the new one take a while for a long history or a very large chat note. Shale does that
in the background **without holding up your saves and the autosave**: it holds your vault's files only for a moment, to check that nothing moved meanwhile (if it did, the work is
started again, at most three times) and to move the branches to the new history. Before it moves anything it writes a small note into the git folder of the vault (or of Shale's own
history folder) and it removes the note last. If Shale is closed or the computer stops at any moment of this, the next run (or the next sync) **finishes the job first**, before it
searches again: it never leaves a half-moved history behind and never says "clean" while the old text is still in the repository. **Cancel** in the corner indicator stops the run
while it searches and builds: nothing is changed and the deleted messages stay queued; once the branches are about to move, it can no longer be stopped. Old versions that git keeps
for a stash, an annotated tag or a pack that is kept are named in the report by the note they belong to.
In a vault with its own git repository, git can also hold a copy of a chat note that no commit names. Shale removes that copy from the `.git` folder when nothing in the repository
uses it. A copy that a stash, git's staging area or a commit you lost still uses stays, and the report names it, so you can still get that commit back.
**A version that only git's staging area holds** (you ran `git add` on a note and then edited it again, so the staged text is in no commit and no file) would be lost by the clean-up,
which makes the staging area follow the branch. So when Shale finds such a version in your vault's own `.git` it **changes nothing**, names the files in the message and leaves the deleted
messages queued: **commit those files first** (`git commit`), and the next run goes on. Do not unstage them with `git restore --staged`: that throws the staged version away, which is the one thing that exists nowhere else. The message says where the run stands: before anything moved it says that nothing was changed; a run that was cut off after the branches moved says that they have moved already and that its note stays, so the next run finishes the clean-up once you committed.
If a run keeps failing, Shale tries again at the hourly pace, not at once, and tells you the same error once; it keeps that pace in memory too, so a folder it cannot write to does not start a run at every look (Purge now and a newly queued deletion start one at once).

**Messages that were deleted earlier: one search of the history, and one question.** A message can show "Message deleted" in its note while older versions of the note in the
history still hold what it said, and nothing in the queue names it (the note came in by a sync, was written by another program, or was copied). Once for each vault and each
device Shale looks once more through the whole history for such messages. It does this in the background, when nothing else runs (nothing queued, no sync, no snapshot), after
Shale has been open for a few minutes; **Cancel** in the corner indicator stops it and changes nothing. **The search changes and writes nothing**: no queue entry, no object in the
repository. What it looks for is only what your own notes on this computer say: a message block in a saved chat note whose text is exactly "Message deleted". **A message whose
entry is still in the note's check line was typed by you** (Shale's own deletion takes that entry out), so it is left out and counted; a note with no check line, or one that cannot
be read, cannot tell, and its message is listed. The marker of a remote (`.shale/rewrites.json`) is never a source. It then asks **one question, always, also for history that never
left this computer**: how many messages, notes and commits, and the list of the notes with the day and time of each message, scrolled when it is long. **It never shows a text, a
sender's words or an event id.** Look at the list: a vault that is synced or shared can hold a note whose "Message deleted" did not come from you, and Shale cannot tell. **Clean the
history** replaces the text of exactly those messages in every older version and removes the old objects, as a normal purge does; what you wrote below those messages, and every note
as it is now, keep their bytes (a version whose check line cannot be read for sure is counted and left as it is). The pictures and files of these messages are not known any more, so
none is removed. A quote of such a message in another chat note loses the quoted text too; those notes are named in the question as quotes. A deletion that waits in the queue does not hold the search back, and a message that is in the queue is not asked about twice. If the history changed since you were asked (a new version with the text, another deleted message, a version taken away), nothing is changed and you are asked again;
an unrelated commit or an autosave does not ask again. If the vault is synced, the first yes alone rewrites and pushes nothing: its own question (the one above, with the commit
count, the branch and the remote) comes after it, and only the setting with the typed sentence allows it. **Not now** (or closing the window) is not asked again at a start; **Settings →
Matrix → Deleted messages** shows a line with the numbers and **Search again and ask** (also after it found nothing: a later sync can bring such messages in). What the search finds is said once, with numbers, also when there is nothing to clean. **Update
every device first:** a device with an older Shale takes in the rewritten history, but does not know the block ids in the marker and cleans nothing of its own unsynced commits.

Most of this is not even needed: **chat notes wait before the history takes them.** A note of a chat and the
files it links are **not committed** by the file history or by a git sync until they were unchanged for
**24 hours** (**Keep chat notes out of the history for … hours**; 0 switches the wait off). A password that is
deleted within the day never reaches any history. The files stay in your vault the whole time; they are only
not committed yet. The cost: for that day the chat exists only in the vault folder, so a backup of the vault
folder (and a Syncthing or Nextcloud copy of it) sees it, but your git server does not.

**The git history that other devices and the server already have** is a different matter: removing text from
it means rewriting the history and replacing it on the server (a **force push**), which Shale otherwise never
does. So it is **off** until you turn on **Also purge deleted chat messages from the synced history (rewrites
history and force-pushes)** in Settings → Add-ons → Matrix → Deleted messages, by typing the sentence
`I agree to rewrite the synced history`. Even then Shale **asks before every run**: it shows how many commits it
rewrites and where it pushes, and does it only when you say **Rewrite and push**. The push is made only while
the server still is as it was when you were asked; if it moved, nothing happens and Shale says so. Every commit
after the first rewritten one gets a new id. Your **other devices** with Shale notice the rewrite in their next
sync (a file `.shale/rewrites.json` in the vault tells them, and Shale believes it only when the remote's history really lost what it names, and then only for notes of the vault and files below `z_media/` and `.trash/`) and rewrite their own copy: what they have not
synced yet is kept and put on top, and nothing is merged back from the old history. Until then, and on a device
that is off, the old history is still there.

**What no purge can reach** (Settings and this guide say it so you do not rely on it): annotated tags and stashes of the repository (they are not rewritten, and Shale does not touch them either: when a stash still holds deleted text, the message of the purge or of the next sync says so and how to drop it), the git server's own copies until it collects them, clones and forks of others, devices that are offline or run no Shale, Syncthing or Nextcloud file versions, backups of the computer and of the server, sites and exports already published, other chat clients, and the Matrix server itself. Shale
removes what it keeps, and leaves a deleted message in the Matrix server's hands (a redaction is the server's job).

Related: [[Settings reference]] lists what Settings → Add-ons → Matrix keeps.

Saved chat notes and the pictures and files saved with them are readable only by you (file mode 0600 on Linux and macOS; on Windows the access list names only you). A note you edit later keeps that.
