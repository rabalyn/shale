---
created: 2026-11-27T13:45:02+01:00
---
The step-by-step first run of the [[Chat]] view with an account at a made-up university, Northfield University, from the first sign-in to
the first saved room, and what to know about other Matrix servers. Back to [[Start here]].

# Before you start

- Use a Shale with the Matrix add-on installed and switched on (Settings → Add-ons; it is not installed by default). Without it
  Settings → Add-ons → Matrix shows a note, "Matrix chat needs the add-on Matrix, which is not installed.", and a button that opens the
  add-on's page; it cannot sign in until the add-on is on. If you used Matrix in Shale before it became an add-on, your accounts
  move over by themselves and need no new sign-in.
- Your account is `@<your user ID>:northfield.example`, the server `matrix.northfield.example`. You sign in with
  your normal university login in the browser, so Shale never sees your password.
- Have the **recovery key** of your Matrix account at hand (or its passphrase), the one that was shown
  when the key backup was set up, usually in Element. Without it the encrypted history from before this
  sign-in stays unreadable. Also useful: Element (or another Matrix client) on a device that is already
  signed in.

# Sign in

1. Open **Settings → Add-ons → Matrix**, type `@<your user ID>:northfield.example` or `matrix.northfield.example` and press
   **Sign in**.
2. The browser opens `auth.matrix.northfield.example`, which hands you on to `login.northfield.example`. Log
   in there as you always do (with the second factor, if you use one).
3. Back in Shale the account says **Up to date** and the rooms appear in the **Chat** view (the speech
   bubble in the ribbon). If the browser did not open, the settings show the address as a link to click or
   copy; **Cancel** gives up.

![[chat-settings.webp]]

# Verify this device

A new device cannot read what was written before it existed. Under the account in Settings → Add-ons → Matrix, and in
a banner above a room, Shale says **This device is not verified**. Choose one of the two ways:

- **Use another device**: Shale sends the request to your other devices. In Element or Element X **accept**
  the request on the other device (Shale then starts the comparison itself; you do not scan a QR code, Shale
  does not use one), compare the **seven pictures** on both sides, and confirm on both if they are the same.
  If you start the verification on the other device instead, accept it in Shale and compare the same way.
- **Enter recovery key or passphrase**: type or paste it into the masked field.

Shale then says **This device is verified**.

![[chat-verify.webp]]

**Never choose "reset" in Element** for cross-signing, the key backup or the recovery key: a reset creates new
keys and makes your old history unreadable for good. Shale itself never creates or resets any of them; an
account without a recovery key or key backup is told so.

# The recovery key

If the older messages' keys are still missing after the verification, Shale says **Enter the recovery key to
read older encrypted messages**. Enter the key or passphrase (it is used once and not stored). The settings
then show **Key backup: restoring the keys of older messages…** with the progress ("n of m rooms") and end with
**Key backup: on**.

![[chat-recovery.webp]]

# Read the past history

Open a room you have been in for a long time and scroll up: messages from before this sign-in are text now.
A message may still say **Unable to decrypt**: it says why. That is normal only where Element cannot read
the message either (it was sent before you joined, or its key was never backed up). Everything else
means something is wrong: check that the device is verified and the key backup is on.

# Look around

Spaces and their rooms, direct messages, a thread (it opens beside the room), a picture, a file (**Download**,
then **Save to…**). **Filter rooms** narrows the list. A room you muted (in Shale's room menu or in Element) shows a crossed-out speaker and no count; a room set to mentions and keywords only counts just the messages that name you, shown as `@1`. See [[Chat]].

# Archive a room

Nothing of the chat is written to your vault until you agree to it, because an encrypted room's messages
are decrypted when they are saved and then lie in your vault as plain text.

1. Right-click a message and choose **Save to vault**. Shale asks once for this account that you type the
   sentence `I agree to decrypted local storage`. The note appears (`type: chat-messages`).
2. For a room you want kept up to date: the room's **⋯** menu, **Archive this room automatically**. The
   notes `Chat/<account>/<room>/YYYY-MM/<room> YYYY-MM-DD.md` fill with the messages, one note per day, in
   the order they were sent, each linked to the day before and after.
   Pictures and files of such a room are saved too, by themselves and in the background, into `z_media/`
   and linked in their message: Settings → Add-ons → Matrix → **Also save attachments of automatically archived
   rooms** (on by default) with **Largest file saved by itself** (250 MB by default). A larger file, or one
   whose size the message does not give, is not fetched; the note says `Attachment not saved` and you can
   save it from the message by hand.
   To link a message from a note, right-click it and choose **Copy link to message** (or **Save to vault and
   copy link**) and paste: the link opens that day's note and will jump to the message once block links work. A link to the
   heading of a sender's messages, `[[Development 2026-11-27#09:12 · Ben Weber]]`, jumps there today.
3. Search finds them: `network:matrix` in the search of the vault, `in:<room>` for one room's notes, and `c:`
   in the picker for the messages that are loaded. To look through one room only, use **Search this room's
   history** in its **⋯** menu (Ctrl+F): it searches the loaded messages and the notes of that room.

**Withdraw consent** in Settings → Add-ons → Matrix stops the automatic archive; the notes stay.

# Sign out

**Settings → Add-ons → Matrix → Sign out** ends this device at the server and removes the account from this
computer. Element's list of sessions no longer shows the Shale session. (If the server cannot be reached,
nothing is removed and **Forget locally** removes the account here only.) If messages of that account were not sent yet, Shale asks **Delete unsent messages?**
first and says how many; they are deleted only after the sign-out worked.

# Matrix in general

Other homeservers work the same way: type `@you:example.org` or just `example.org`.

- **Servers with an account service (OAuth, Matrix Authentication Service)**, like Northfield's: the browser opens
  the server's login, Shale registers itself with the server once and remembers it.
- **Older servers with single sign-on (SSO) only**: open **Advanced** and tick **Sign in with the older single
  sign-on**; the browser then shows the homeserver's own login page. A server that only knows passwords
  (no browser login) cannot be used.
- Several accounts can be signed in at once.
- **Read-only**: this version writes nothing to a server except what signing in, verifying and the key backup
  need: no messages, reactions, read marks or typing notices. Sending comes in a later version.
- A server without a key backup or recovery key still works; its encrypted history from before this
  device cannot be read, and Shale says so per message.

Related: [[Settings reference]] (what Settings → Add-ons → Matrix keeps), [[Mail]].
