---
features:
  - "Mail"
created: 2026-11-16T18:29:35+01:00
---
![[mail-view.webp]]

Open the **Mail** button in the ribbon (or Ctrl+Shift+M): accounts and folders with unread
counts, the message list (newest first) and the message as plain text. Shale reads your mail
over IMAP and keeps a local copy next to the other program data (`~/.local/share/shale/mail`),
so it works offline and search is instant. Back to [[Start here]].

# Safe by design

- **Syncing only reads.** Fetching never changes the server; only your own actions are written
  back: read or unread, flag, move, delete (always to Trash) and, inside Trash, delete forever.
  A change shows at once and is sent in the background; without a network it waits.
- **A wrong security choice is named.** An account set to STARTTLS on a port that speaks TLS from the
  first byte (993, 465) fails after a few seconds with "choose SSL/TLS" instead of waiting for the timeout.
- **What the last sync did** is told in a line of its own under the toolbar ("Synced · 3 new", or
  "Sync problem: …" in red with the full text on hover), also in a narrow window.
- **A mail deleted on the server stays here**, dimmed, with a note. To clean up, choose **Delete
  local copy…** (button, right-click menu, or Shift+D; on several marked mails at once) and confirm.
  Only mail that is gone from the server has it, because Shale would fetch any other again. The
  server is not asked, the file goes to the `.trash` folder of the mail folder, and notes you
  imported from the mail stay as they are.
- **No HTML, no tracking.** Nothing is rendered, no pictures are fetched, no scripts run.
- **The local copy is not encrypted** (like Thunderbird's): use full-disk encryption.

# Accounts

![[mail-accounts.webp]]

The **Notify** box of each folder in the list chooses whose new mail the bell announces ([[Notifications]]).

**Accounts…** adds an account: server, port (993 with TLS, 143 with STARTTLS), user name and
password. The password goes into the system keyring, never into the settings file. **Test
connection** checks the login. Sign in with **OAuth2** (Google, Microsoft or your own provider)
with your own client ID; the provider setup steps are in the README. Folders to sync are chosen
with tick boxes; Trash, Junk and "All Mail" load on demand: the newest 1000 messages come first,
and scrolling to the end of the list (or going there with the keys) loads the next ones, until there
are no more. A message moved there late can be older than the ones above it; it takes its place
by date. New mail is fetched every 10 minutes (0 = off). "Mark as read when opened" is on, after
2 seconds.

# Changes made in another program

While the mail view is open, Shale keeps the folder you have open and the Inbox of each account
fresh. It asks the server to say when something changes (IMAP IDLE), so a flag you remove, a
mail you read or a new mail in Thunderbird or on your phone shows here within a few seconds,
without pressing Sync. This connection only reads. A server without IDLE is asked once a
minute instead. When you leave the mail view (or open another folder), the connection of the
folder you left is closed. The regular sync every 10 minutes still looks at all folders.

# New mail in the bell

New unread mail in the Inbox of each account (or in the folders ticked **Notify** in the account dialog's folder list) is announced by the bell in the status bar, also while you work in a note: the regular sync finds
it. See [[Notifications]].

![[notification-mail.webp]]

# Reading and keys

Search with `/` (words, `"phrases"` and fields such as `from:` and `subject:`: [[Search syntax]]). In Trash, Junk and All Mail a message the server gives no headers for is left out, and
the end of the list says how many. The list shows the newest 2000 hits; scroll to its end (or click the line there)
for the next 2000, up to every match. One of the three
panes has the keyboard and is framed; **h** / **l** move it out of / into the pane. j / k, `u` read or unread, `s`
or `f` flag, `d` delete, Shift+D delete the local copy of a mail deleted on the server, `m` move, `i` import to the vault ([[Import]]). All mail keys are in
[[Keyboard shortcuts]] and can be changed in Settings → Keybindings.

**Opening an attachment.** **Open** opens a document, picture, sound or video (PDF, Word, Excel and
PowerPoint files of the newer kinds, text, OpenDocument, mp3, mp4 and the like) at once, from a private
temporary copy. Any other type (an archive, a web page, an older Office file that can hold macros, a
file with no type) first asks "Open this attachment?"; **Cancel** is the default (Esc is No, Enter does not
confirm), **Open anyway** goes on. A program or script (`.exe`, `.bat`, `.sh`, a shortcut,
a disk image, an Office file with macros, …) is never opened, and neither is a file that is a program
inside whatever its name says, or whose name hides its type behind invisible or right-to-left
characters. On Windows and macOS the copy (and a file you **Save to vault**) is marked as coming from
the internet (Mark of the Web, quarantine), so the system asks again before it runs anything. A file you save into the vault whose type does not open at once gets `.download` added to its name, and opening any such file from the vault asks too ([[Notes and links]]). A `mailto:` link keeps only the recipient, subject, body, cc and bcc; anything else in it, such as a file to attach, is dropped.

![[mail-audio.webp]]

**Sounds in a mail.** An attached sound (mp3, ogg, oga, opus, m4a, aac, wav or flac, also a `.wav` that the
sender's program called a plain file) gets the same player as in your notes ([[Sounds and videos]]) under its
line in the message, next to **Open** and **Save to vault**. It plays from a private temporary copy that is
removed when you open another message; nothing is fetched from the internet and nothing starts by itself. A file whose content is not a sound (whatever it is called) gets no player, only **Open** and **Save to vault**. A
mail you send with a sound attached tells the receiver that it is a sound (`audio/wav`, `audio/mpeg`, …).

After a restart a Mail tab comes back on the folder and the message you had open (the first folder if
that folder or account is gone), without asking for anything. See [[Tabs]].

# Writing and sending

- `c` compose, `r` reply, `Shift+R` reply all, `Shift+F` forward. You can type on right away: what
  you type while the mail to answer is still being read goes into the answer, and **Esc** gives the
  answer up. Plain text, with attachments
  (a file, a file of the vault or a note). To, Cc and Bcc complete from your people notes
  ([[Tags and people]]) and from the people you wrote to (the mail in your Sent folder), not from
  everybody who wrote to you. In the list under the field ↑ and ↓ move the mark, **Enter** or **Tab** takes the marked
  address and **Esc** closes the list and keeps what you typed. **Ctrl+Enter** sends.
- **Changing From of a saved draft.** The draft is saved under the new account, and the old copy under the
  account it was in before goes to Shale's trash folder once the new draft is whole. If a file attached to the
  draft could not be read when you opened it, the new draft lacks it, so the old draft stays as it is under the
  old account, and the window says which attachment it is and what to do: attach the file again or remove it, and the
  old draft is put away at the next save. If the old draft cannot be put away, the window says so, names the
  folder and tries again at the next save; when you have sent the mail already, a message names the account and
  the folder where the old draft, or a part of it, may still be, and says that it must not be sent again.
- **Drag a file from the file list into the mail you are writing** to attach it: a drop anywhere on the window except the
  text of the body attaches it (a note as "Attach note", its markdown as `text/markdown`; the compose window tells you, under its
  other notices, how many comments and own versions a note attachment holds, such as "Plan.md: This note holds 2 comments. They are sent
  with the file.", and never what they say). A note in an older encoding such as Windows-1252
  is attached as UTF-8 text. A note that Shale cannot read as text (UTF-16, damaged text) is not attached, and the window says so:
  convert it, or attach it from disk with **Choose files…**, which sends the file as it is. A note dropped **on the text of
  the body** puts a link to it there instead (`[[Note]]`, where you let go); a file that is no note is attached wherever
  you drop it. A folder is refused with a message. While you drag, the place is outlined and a label says what happens
  ("Attach", "Insert link"); **Esc** cancels the drag and keeps the window open. Without the mouse, right-click the file
  in the file list and choose **Attach to the mail being written**.
- **A file of the vault is attached whole.** While a sync, a restore, a move or an import is changing files, or while an unfinished
  pull has not been repaired, it is not attached and the window says so: try again in a moment. Changes you typed into the file are
  saved first (with **Choose files…** or a typed path, wait for the automatic save).
- **A note file from your disk that holds your private parts asks first.** When you attach a `.md` file with **Choose files…**
  or by typing its path, and the file holds comments (`%%…%%`, `<!-- … -->`) or versions of your own, a window shows each of
  those parts, with its kind and its line ("Comment, line 12", "Your version, lines 20 to 31") and its text, and one click
  decides: **Attach without them** (a copy without the parts, in the same encoding as the file), **Attach the whole note**
  (the file as it is, parts included) or **Cancel**. Nothing is attached before you click, the file on your disk is never
  changed, and with several files each one has its own choice. If Shale cannot take the parts out for sure (a `%%` or a marker
  without its partner, or a text it cannot read), the window says why and offers only the whole note or nothing. Until you have
  decided, the mail cannot be sent or closed (the window says which note it waits for). Afterwards the compose window says what
  you chose, for example "Plan.md: attached without 2 comments and 1 version of your own." or "Plan.md: the whole note is
  attached, with 2 comments and 1 version of your own." A note with no such part is attached at once, and **Attach note…**
  and **From vault…** work as before (see above).
- Set up sending in the account settings ("Sending (SMTP)": TLS 465 or STARTTLS 587, your name,
  address and signature). The wait before sending ("Undo send", 10 seconds) is set there too.
- **Never lost, never twice.** Drafts are saved as you type: 1.5 seconds after your last change, or at the latest 5 seconds after the first change that is not saved yet, even if you do not pause. **Send** puts the mail into the
  Outbox with an **Undo send** bar. If the server refuses it stays there and you choose Retry,
  Edit or Discard; nothing is retried by itself.

![[outbox-failed.webp]]

If the connection ends after the whole mail was handed over, nobody can know whether it went
out: Shale never sends it again by itself.

![[outbox-unsure.webp]]

- **Drafts and mails that cannot be read.** If a file of a draft or of an outbox mail is damaged, Shale has no
  permission for it, or its folder cannot be read, the **Drafts** and **Outbox** lists show a line in the warning
  colour above the list, also when nothing else is there: how many cannot be read, where their files are (the
  path, or the folder when there are several), and for the Outbox that a mail may have been **sent already**, so
  look in **Sent** before you send it again. The number beside **Drafts** and **Outbox** counts them too. Shale only
  tells you: it never deletes, moves, repairs or sends these files. The line goes away when the file can be read
  again or is gone. Removing an account whose mails cannot be read asks first and counts them too.

- **When an account is missing.** If a mail account is not in Shale's settings any more (the settings file
  was edited, damaged, rolled back or synced from another computer), its drafts and unsent mails stay on
  your computer. Mail shows them below your accounts under **Not in the settings** with the same **Drafts**
  and **Outbox**. A mail that was waiting to be sent is **not sent**, not even when the account comes back:
  it becomes a mail that was not sent, with the reason, and Shale tells you how many there are. Look at it,
  and choose **Retry** when you want it to go. While the account is missing, **Retry** and **Send again**
  are off, and nothing is sent until the same account is back in the settings. An account that you add
  again in the settings is a new account, so these mails stay under **Not in the settings**. To send a mail
  now, choose **Edit** and pick another account in **From**. You can still open, edit, copy and discard the
  drafts and mails. When you remove an account yourself and it has drafts or unsent mails, Shale asks first and
  names how many there are; they stay on your computer and nothing is sent from them.

- Questions before sending: no subject, no text, or "attached" but nothing attached.

# Signed and encrypted mail

Which keys to choose, and how mail connections and GnuPG keys stand against a future quantum computer: [[Connection security and keys]].

Shale uses the **GnuPG on your computer** (`gpg` for OpenPGP, `gpgsm` for S/MIME) with your own
keys and passphrase dialog; it never sees a key or passphrase. A strip above a mail says what
GnuPG found (valid, bad, unknown signer, expired). Writing: Sign and Encrypt in a new mail, the
key of an account in Accounts…, "Signing and encrypting".

**Read this first:** with encryption switched on, **encrypted mails will always be stored decrypted locally**, next
to the encrypted original. It is on only after you type `I agree to decrypted local storage`
in Accounts…, Encryption. Without it nothing is decrypted.

**Reading S/MIME mail asks nothing.** A signature is checked in a private, throw-away copy of your
GnuPG settings, so opening a mail never asks you to trust a certificate authority, never adds the
certificates of the mail to your keyring and never fetches anything from the network (revocation
lists that GnuPG already has are used; when it has none, the signature strip says that revocation was not checked). This also works when GnuPG keeps your certificates in keyboxd (`use-keyboxd`). To trust an authority or to write encrypted mail to
somebody, import the certificate yourself with `gpgsm --import`; a certificate counts for
encrypting only when its chain leads to an authority you trust.

**GnuPG runs in a sandbox** (Linux: Landlock, macOS: `sandbox-exec`; Settings, Help says whether your system can). `gpg`, `gpgsm` and `gpgconf` may read only the system and their own program folders and write only in your GnuPG home (the one folder with your keys), its socket folder and a private temporary folder, and they have no network connection of their own. Reading a mail does not touch your home at all: it uses the throw-away copy above. The passphrase dialog is not affected: Shale starts your `gpg-agent` (and `dirmngr`, `keyboxd`) as you would, outside the sandbox, and the sandboxed `gpg` only talks to it. Where the system cannot confine a program, GnuPG runs as before and Shale says so once.

**Answering an encrypted mail.** Reply, Reply all and Forward of a mail that was decrypted start
with Encrypt on. If you send such an answer unencrypted, Shale asks first, because it quotes what
was kept secret.

The subject and addresses of an encrypted mail are not encrypted. Without GnuPG installed Shale
says so and everything else works.

## Keep the key unlocked

GnuPG's agent forgets a passphrase after 10 minutes without use and after 2 hours at the latest, and
always when it is restarted, so a signing key has to be unlocked again and again. Shale never handles
the passphrase; the times are GnuPG's own setting (`gpg-agent.conf`), not a Shale setting. Accounts…,
Encryption, "Keeping the key unlocked" shows the current times in words. Two ways to make them longer:

- **With Shale.** Choose "Ask for the passphrase again after" (8 hours, 1 day or 1 week) and click
  "Change with gpgconf…". Shale shows the file, the two lines and what GnuPG's `gpgconf` does with them
  (a marked block; older lines for these two options are commented out; nothing else changes) and writes
  nothing yet. "Write with gpgconf" writes and reloads the agent; Cancel writes nothing.
- **By hand**, if you do not want an app to edit your configs: put `default-cache-ttl N` and
  `max-cache-ttl N` (in seconds) into `gpg-agent.conf` in GnuPG's home folder (the section shows the
  lines for your choice, with a Copy button) and run `gpgconf --reload gpg-agent`.

To keep the passphrase across restarts, let the passphrase dialog save it in the system keyring: on Linux
tick "Save in password manager" (Qt and GNOME pinentry; KWallet or GNOME Keyring), on macOS "Save in
Keychain" (pinentry-mac). Gpg4win's dialog on Windows has no such option: use the longer times. If
`no-allow-external-cache` is set in `gpg-agent.conf`, the section says so: the dialog then cannot save to
the keyring.

#userguide #mail
