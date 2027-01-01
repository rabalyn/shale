---
features:
  - "Paperless-ngx: the server of a vault"
created: 2026-12-02T17:14:55+01:00
---
![[settings-paperless.webp]]

Shale can work with the documents of a [Paperless-ngx](https://docs.paperless-ngx.com) server (version 3.x): find a document while you
type a note, link to it, keep a copy of its PDF in the vault, and put a file of the vault into Paperless. Back to [[Start here]];
every setting is in [[Settings reference]].

**What works today:** setting up the server of a vault, testing the connection, finding a document while you type a note, the download of a picked document, the upload of a file of the vault, and what a link to a Paperless document does in a note (a preview, opening it, downloading it, and moving it when the server moves).

# Set it up

1. In Paperless, open your user menu, **My Profile**, and copy the **API Auth Token**.
2. **Settings → Add-ons → Paperless.** Type the **address** of the server as you open it in the browser (`https://…`; plain `http` only for a
   server on this computer; no user name or password in it) and paste the **token**. The token goes to the system keyring of this
   computer, never into the vault: another computer asks for it again. Without a keyring Shale keeps it for this run only and tells you.
3. **Other addresses of the same server** (one per line): a link to one of them counts as a Paperless link too, for example the
   address you use at home and the one you use on the road.
4. **Prefix:** one to three letters or digits, `d` by default. Shale will ask the server only after you type `[[d ` and a space in a
   note, so a plain `[[` never sends anything. A prefix that another completion uses (`p`, the people) is refused.
5. **A picked document** says what picking a document will do by default: put a link to it in the note, or download the PDF
   into the vault and link that. A note can choose the other one with the front matter key `paperless: link` or `paperless: download`.
6. **Test connection** asks the server with what you typed, without saving it: it says that the server speaks API version 10, who the
   token belongs to and how many documents it may read. A refused token, an address that is not reachable and a Paperless that is too
   old (before 3.x) each have their own message. **Save** keeps the settings.

# Find a document while you type

Type `[[`, the prefix and a space, then a few words of the title or the text: `[[d rechnung`. After the last key Shale waits a quarter of a
second and, from two characters on, asks the server in the background (typing is never blocked). The documents found are listed
under a **Paperless** header with their date, correspondent and type, eight in sight. Every hit of the server is there: scroll, or go
down with the arrow keys, and near the end the next ones are loaded; the last line says whether there are more, that these are all,
or that loading failed (move on to try again). **Enter** or **Tab** (or a click) writes a link at the place of the `[[`:
`[Title](https://paperless.example/documents/12/details)`; **Esc** closes the list and you keep what you typed.

- **The whole text is searched too**, with the search of Paperless itself. Documents whose title matches are listed first, the hits
  in the text below them. The last word may be unfinished: `rechn` searches for `rechn*`.
- **Useful search words:** `*` for any letters (`rech*ng`), `"a phrase"`, `tag:paid`, `correspondent:acme`, `type:invoice`,
  `created:2024`, and `AND`, `OR`, `NOT` in capitals. A text with one of these is sent as you typed it. While it is half typed
  (`tag:`, an open quote) you see only the title matches.
- **Several words** may stand anywhere in the title, in any order: `[[d 2024 rechnung`. Words in quotes must stand together:
  `"room 1"`.
- A word that is the **name of a correspondent, document type or tag** also finds the documents that have it and hold your other
  words in the title: `rechnung acme` finds the invoices of Acme. Write a name with blanks in quotes: `"tax office" 2023`. A single
  word is not read as a name.
- With quoted words Shale looks through a limited number of the server's answers at a time; when none of them fits and there are
  more, the list says **none found yet**: press the down arrow or **More results** below it.
- The plain `[[` completion of your notes never asks the server, and neither does a vault without a server or a `[[d` without the
  space after it.
- Shale remembers the answers to your last queries for a minute, so deleting a letter does not ask again.
- If the server cannot be asked, the list shows one muted line, for example **Paperless: token refused**, **Paperless: unreachable**
  or **Paperless: certificate not trusted**; typing goes on. Check the address and token in **Settings → Add-ons → Paperless** ([[Settings reference]]).
- What the server calls the document (`[`, `]` and line breaks in the title are left out of the link text) is only ever shown as plain text.

# A picked document: link or download

When you pick a document (from the `[[d ` completion), Shale puts a link to it in the note. With
**download** the link is only a placeholder: when the PDF has arrived, the link in the note becomes a link to the **file in the
vault** and, next to it, a link back to the document in Paperless, for example
`[[z_media/2026/12/261202_Rechnung.pdf]] ([Rechnung in Paperless](https://paperless.example/documents/12/details))`.

- **Which one:** the **A picked document** setting decides; a note can say `paperless: link` or `paperless: download` in its front
  matter, and **Alt+Shift+L** on a pick (a key you can change in the keybindings) takes the other one of the two.
- **Without typing the prefix:** the command palette has **Insert a link from Paperless**: a list with its own search field opens at the
  cursor, and selected text becomes the label of the link.
- **Only the archived PDF** is downloaded, never a Word or Excel original. The file is checked from its first bytes, may be at most
  100 MB, and its name is made from the title (never from what the server says) and saved in the media folder of the vault, like
  any other attachment.
- **The first time in a vault Shale asks** whether Paperless documents may be saved there. The answer is kept for that vault on this
  computer; a no leaves the link. (This question is replaced by the one of the extensions when they arrive.)
- **Where a copy came from** is recorded in `.shale/paperless.json`, which git sync leaves out by default and holds back from a push until
  you checked it. Picking the same unchanged document again links the copy that is there instead of saving it twice.
- If the download fails (a refused token, a document that is gone, a file that is no PDF), the note keeps the link and a message says why.

# Links to Paperless documents

A link to a document of your server, `[Title](https://paperless.example/documents/12/details)` (also without `/details`), is recognised
by the **address and the other addresses** of **Settings → Add-ons → Paperless**, in the editor and in the reading view. Nothing else is ever
recognised: a link to another address, even one that only looks like your server's, is an ordinary link and Shale never asks it anything.

- **Open:** a click, as on every web link, opens it in your system browser (never inside Shale).
- **Right click** on the link: **Open in your browser**, **Download the PDF into the vault** (as after a pick in download mode: the link is the
  placeholder that becomes the file with the Paperless link next to it, after the question of the first time in a vault; a link to one of the other
  addresses is downloaded from the address in the settings) and **Copy address**.
- **Preview:** rest the pointer on the link and a small frame shows the document's title, its date, correspondent, type and tags. Shale reads
  them once from the server in the background and keeps them while Shale runs. If the server cannot be asked, the frame shows the link's own text
  and nothing else: no error pops up.
- **The server moved?** Keep the old address under **Other addresses** and save the new one as the **address**. Then
  **Settings → Add-ons → Paperless → Rewrite Paperless links…** lists the links of this note or of the whole vault that use an old address and shows the
  first changes; **Rewrite** turns them into links on the new address, each note as a normal change you can undo. Code (inline or in a fenced block)
  and other servers' links are left alone, and a note you changed while the dialog was open is skipped and named.
- A Paperless link is an ordinary link in the reading view, in the site export and in the PDF export, so it works there as anywhere.

# Upload a file of the vault

A PDF, a picture, a text file or an Office file of the vault can be put into Paperless. The file **stays in the vault**; Shale adds a
link to the new document next to the local one and records it in `.shale/paperless.json`.

- **From the file tree:** right-click the file, **Upload to Paperless** (the file's name, without its type, is the title and the server's own
  settings decide the rest) or **Upload to Paperless with details…**. Both entries are there only in a vault with a server, and only for a type
  Paperless takes.
- **From a note:** put the cursor on a link to the file (or select its name) and choose **Upload the linked file to Paperless** in the
  note's **⋯** menu. When it is done, the link in the note becomes `[the scan](Scan.pdf) ([the scan in Paperless](https://paperless.example/documents/77/details))`.
- **With details** asks for the title, the date (`YYYY-MM-DD`), the correspondent, the document type, the tags and, when the token may list
  users, the owner. What you leave empty is what the server decides. Rights to view and change are the server's own for now.
- **The first upload in a vault asks** whether files may leave the computer for the server (the answer is the same one the download asks, kept
  for that vault on this computer); **Not now** sends nothing.
- **Has the server this file already?** Shale asks the server by the file's checksum first. If it has, you see the document (with a link to open it)
  and choose **Upload anyway** or **Cancel**.
- **It runs in the background**, listed in the corner indicator, where **Cancel** stops it before the file is sent; after that the server may
  still finish what it began. A message says how it ended and gives the address of the document.
- **A file is sent whole.** While a sync, a restore, a move or an import is changing files, the upload waits (up to a minute), and while
  an unfinished pull has not been repaired nothing is sent. Changes you typed into the file are saved first.
- **Office files** (Word, Excel, PowerPoint, OpenDocument) are converted by Paperless only if Tika and Gotenberg are set up on the server.
  If the server refuses one, Shale says so; it never converts files itself (export a PDF and upload that).
- **Only a file of the vault is sent.** A link to a file outside the vault is refused: copy it into the vault first. A file bigger than
  100 MB is not sent.

# One server per vault

The address, the aliases, the prefix and the choice of a pick are **settings of the vault** (`.shale/settings.json`, [[Vault settings]]): they
travel with it, so every computer that opens the vault knows the server. The token does not. **Remove the server** forgets the settings
and the token of this computer; notes, links and files stay as they are.

The token is removed only after the vault's settings are saved without the server, so a save that fails leaves you with a server and a token that work.
The same goes when you save another address. The token is kept by server, not by vault: while another vault you have opened uses the same server, or cannot be
looked at (its folder is not there, or its settings cannot be read), the token stays in the keyring and Shale tells you because of which vault. If the keyring
does not let the token be removed, Shale says so; you can then delete the entry there yourself.

A Paperless link is a plain Markdown link, `[Title](https://paperless.example/documents/12/details)`, so it also works in Obsidian and in
the browser.
