---
features:
  - "Notes and links"
aliases: [Note linking, Wiki links]
created: 2026-11-16T18:29:35+01:00
---
A vault is a folder of markdown files. Notes link to each other with `[[wiki links]]`.
Back to [[Start here]].

![[editor.webp]]

# Links

- `[[Note]]` is **blue** when the note exists and **red** when it does not. Click a blue link to
  open the note; click a red one to create it (next to the current note if you set
  "Create notes from red links next to the current note"). While you type `[[`, the last entry of the
  list, "+ Create “name”", makes the note at once (named the same way) and the link points at it; the
  note is not opened, so you go on typing.
- **By keyboard**, **Alt+Enter** follows the link under the cursor like a click.
- **Where a missing note is made.** A click on a red link (or Alt+Enter, or `gt` in Vim-lite) asks first, in the box of the command palette,
  where to make the note: **Use <person>** when a person of an address book has that name (also written "Last, First"; the link then
  points at the person and keeps what you wrote as its text), **New person in <address book>**, **New note in <usual folder>** and
  **New note in another folder…**. Enter alone takes the first line; Esc makes nothing. On a line under an **Attendees** heading
  (**Teilnehmer** in German) or in the `attendees` list of the properties the address books are offered first, elsewhere the usual folder.
  The same holds inside a callout: a list line under such a heading in the callout, or any list line of a callout whose title is that
  word (`> [!info] Attendees`), also in a table cell.
  A note made in an address book is named after the person, with no date prefix ([[Tags and people#People]]).
- `[[Note|shown text]]` shows another text, `[[Note#Heading]]` goes to a heading: the note opens with
  that heading at the top of the view, in the mode the tab is in (the cursor on the heading in the
  editor, the reading view scrolled to it in the reading view). `[[#Heading]]` is a heading of this
  note, and `[text](Note.md#Heading)` works too. The heading is found ignoring case, spaces and
  formatting (`#plan v2` finds `## **Plan** v2`); if there is none, the note opens at its top and a
  message says so.
- **Block links**: end a paragraph or list item with a space and `^id` (letters, digits and `-`), or put
  `^id` on a line of its own after a table or a quote, and `[[Note#^id]]` (or `[[#^id]]` in the same
  note) opens the note at that block, as in Obsidian. The `^id` is dimmed in the editor, not shown in the
  reading view and left out of every export; a rename keeps it in the links. In the LaTeX export, the PDF of a book and the site, a link to a block goes to the block.
- A link by name (`[[Editor]]`) finds the note wherever it is; a link by path
  (`[[Folder/Note]]`, `./Note`, `../Note`) is exact.
- **Nested headings**: `[[Note#A#B]]` goes to the heading B inside the section of the heading A, which helps when two sections have a heading of the same name.
- **Aliases**: a note whose properties hold `aliases: [Short name, Other name]` (a list, or
  `aliases: Short name`; `alias:` works too, and `aliases: a, b` in one line is two names, as in Obsidian) can be linked by those names: `[[Short name]]` is blue and
  opens it, and the note's backlinks, the unlinked mentions (the alias in plain text) and the `[[`
  suggestions know them (an entry `Short name → Note` writes `[[Note|Short name]]`; the same for a note's title, see "The title line" in [[Editor]]). A note or file
  with that name wins over an alias; if two notes share an alias, the one in the linking note's folder
  wins, as with two notes of one name, and the tooltip says so. A name with `/`, `|`, `#`, `[` or `]`
  cannot be a link and is ignored. A rename keeps such links working. A link written with an alias
  shows the alias as its text in the site, the PDF and the Word file (`[[Note|Text]]` shows its text). Blanks around the `|` do not count: `[[myNiceLink | Link A]]` links `myNiceLink` and shows just `Link A`, with no gap, in the Markdown preview and the reading view; the text you typed is not changed.
- The outgoing links of the right sidebar also list the note's **external links** (web and mail addresses, those of the properties first, each once); click one, or press Enter on it, to open it.
- Web links `[text](https://…)` open in your browser. A Markdown link or image may have a title,
  `[x](Note.md "title")`, `[x](Note.md 'title')` or `[x](Note.md (title))`: it is a link like any
  other, and renaming or moving what it points to changes only the address, never the title.
- Settings → Editor → Links: follow links only with Ctrl+click, create notes next to the
  current note, update links when renaming (see [[Settings reference]]).

# Suggestions while you type

![[link-suggestions.webp]]

![[link-completion.webm]]

- Type `[[` to get matching notes (notes first, then every other file of the vault: pictures, PDFs, videos, audio, drawings and
  the rest, each with its kind, and its folder when two listed files share a name); after `![[` the list offers every file a preview
  exists for, best match first. Typing `post`, `Post` or `pqr` finds `261202_Post-quantum readiness - status report.pdf`. The last entry creates a new note. Esc closes the list. With
  "Date prefix for new notes" on, the new note is named `YYMMDD_<name>` and the link you followed is
  rewritten to `[[261117_Plan|Plan]]` so it still reaches the note.
- Type `[!` to pick a file (at the start of a quote it lists the callout types instead, see [[Editor]]): `/` starts at the vault, `~/` at your home folder, and Tab
  completes like a shell. A file from outside the vault is copied to the media folder (`z_media/<year>/<month>/`, see [[Notes and links#The media folder]]) or, for a
  picture, PDF, sound or video, linked where it is, as **Settings → Import → Files from outside the
  vault** says; with **Ask** (the start value) the picker asks "Copy into the vault" (C or Enter) or
  "Link where it is" (L) after you pick, and Esc goes back to the list. The last line of the picker says what a
  pick does now; **Alt+Shift+L** (or the key you gave the action **Switch link and download for this pick**) changes it for this pick only. Pasting files copied in a file manager
  (Ctrl+V) does the same. See [[Sounds and videos]] for the links a linked file gets.
- Type `[[p ` and a name to link a person ([[Tags and people]]).
- **Insert a link without typing a prefix:** the command palette (Ctrl+Shift+P) has **Insert a link from …** for Paperless (when the vault
  has a server), for the forges and for every add-on that is a link source, such as [[NetBox]] and [[Immich]] (when their add-on is on). A list with its own search field opens at the cursor; selected text is searched
  for first and becomes the label of the link. Nothing changes until you pick, and one undo takes the link away. Esc closes the list.
- **Links to the things on a server:** an add-on can be a *link source* with a letter of its own after `[[`, which you choose on the add-on's
  page in Settings. Type `[[`, the letter, a space and at least 2 characters: a moment after your last key Shale asks the server of each
  account of the add-on and lists up to 8 finds (with several accounts, each row names its account). A pick writes an ordinary web link.
  Below the finds stand up to 3 notes whose names begin with what you typed, letter included, also without a network. Nothing of a search is
  written to disk. **Insert a link from …** opens the same list at the cursor, without the letter. Beside the list stands the card of
  the highlighted find (the one a link to it shows), where there is room.
- **Download instead of link:** a find that is a picture can be saved into your vault: press its **Download** button, or turn the list to
  Download with **Alt+Shift+L** and pick. While it stands on Download, two controls under the list choose the size (original, or at most
  1024, 2048 or 4096 pixels; **Alt+Shift+S**) and whether the place where it was taken is kept or removed (**Alt+Shift+G**); they start
  from the add-on's settings and apply to this pick only. The web link is written at once and becomes the picture when the file has
  arrived; one undo brings the link back. The first download of an add-on into a vault asks you first. The file is never saved over
  another, and one that the vault already has is linked. Where Shale cannot open a kind of file (HEIC, AVIF, RAW), a smaller copy without
  location is made from the server's own picture, the original with its location is saved as it is, and the other two choices are refused
  with a sentence saying why. If the note changed meanwhile, the file is saved and a message names it. An add-on that offers it also has
  a palette command, for example **Insert Picture from Immich (download into the vault)**, which opens the list with Download chosen. The toolbar's **Insert** menu and the right-click **Insert** menu offer it too.
- After `[[Note#` (or `[[#` for this note) the list shows that note's headings, indented by level
  and with their numbers, and typing narrows it; picking one inserts the heading's text. After `[[Note#^` the list shows the block IDs of that note, each with the start of its block, and then the paragraphs and list items that have no ID yet (marked with a plus): pick one and Shale writes a new short ID such as `^k3x9ab` at the end of that block, in that note, and completes the link.
- In these lists ↓ / ↑ or Ctrl+J / Ctrl+K move the highlight; Enter, Tab or a click picks the entry.

# Numbered headings

The headings of a note can show numbers before their text: `#` is 1, a `##` under it 1.1, the next
`##` 1.2, the next `#` 2. The note's title is the title line above the text ([[Editor]]), not a heading, so a `#` is
numbered like the others. The numbers
are only drawn, in a muted colour, never written into the file; you see them in the editor, the
Markdown preview, the [[Reading view]], the outline ([[Graph and backlinks]]), the link preview and
the [[PDF]]. Links stay `[[Note#Heading]]`, with the heading's text. Settings → Editor → "Number
headings" (on by default) switches it for all notes; put `numbered-headings: true` or `false` (or
`yes` / `no`) in a note's front matter to decide for that note alone (see [[Settings reference]]). A note that is a chapter of a book ([[Writing a thesis]]) shows the numbers of the book, the ones the export prints, also in the outline and the link preview.

# Embeds

Pictures `![[photo.png]]`, drawings `![[Sketch.excalidraw]]` and PDFs `![[Paper.pdf]]` are shown
inside the editor; the link text comes back while the cursor is in the link. The pictures in
this guide are embedded exactly like this. Switch it off in Settings → Appearance
("Show embedded images inside the editor").

**Notes.** `![[Note]]` on a line of its own shows the other note in the reading view, framed, with its name above it as a link to the source. `![[Note#Heading]]` shows that heading's section and `![[Note#^id]]` one block (see Block links above). A note that embeds itself, or embeds notes more than three levels deep, shows a short message instead, as does a note, heading or block that is not there. The PDF (also of a book), Word, LaTeX and site exports write the embedded text out where the line stands, with the same rules and a line in italics for what is not there; the figures, tables and equations in it are numbered with the note that embeds it.

**Text and code files.** `![[tool.rs]]` on a line of its own shows the file as a code block with line numbers, `![[tool.rs#L10-L40]]` lines 10 to 40 (`#L10` one line); the name above it opens the file in a tab ([[Text and code files]]). The PDF, Word and site exports draw it as a code block of its language.

**Captions.** Every embed that is shown has its link as a small caption below it: the file's
link (`z_media/photo.png`), or the words you give it after a `|`: `![[photo.png|Sea at dusk]]`
(and `![[photo.png|Sea at dusk|300]]` with a width). Click the caption to open the file. A file outside the vault has **Copy into the vault** at the
right end of its caption ([[Sounds and videos]]). The
[[PDF]] export draws the same thumbnails with the same captions.

**Resizing.** Pictures and videos can be resized by dragging; see [[Editor]].

**Outside the vault.** A picture, PDF, sound or video may stay where it is and be linked with a
library link `![[@Pictures/a.png]]` or a file link; see [[Sounds and videos]].

# The media folder

Everything Shale saves for a note goes to one folder of the vault, the **media folder**: a picture you paste, a file
you pick with `[!`, drop or import, the attachments of a mail, the picture of a formula, the files of a saved chat and
the pictures of a web clip. It starts as `z_media/<year>/<month>/`, the month of the file, with the date in front of the
file name (`261125_photo.png`).

**Settings → Vault → Media folder** changes it:

- **Folder**: any folder of the vault, for example `Attachments` or `assets/img`. It must be a path inside the vault:
  no `..`, nothing hidden (a name that starts with a dot, such as `.shale`) and no name that Windows forbids; the page
  says what is wrong and keeps the folder in use.
- **Year and month folders**: on, the files go to `Attachments/2026/11/`; off, into `Attachments/` itself.

A change **moves nothing**: the files that are in the old folder stay there, and every link to them keeps working. Only
the files you save from then on go to the new place. The old folder still counts as media for Data usage, the
list of folders in the Import dialog and the deletion of chat messages.

If you open a vault from Obsidian as it is, and Obsidian keeps its attachments in a folder (its setting "Default
location for new attachments", stored in `.obsidian/app.json`), the page offers that folder with **Use this folder**
(without year and month folders, as Obsidian has none). Obsidian's other choices, "vault folder" and "same folder as
current file" or a subfolder of it, have no counterpart in Shale, which has one media folder for the vault, and are not
offered.

# Opening a file with another program

A file that is not a note, picture, sound or video opens in your system's program when you open it from the file list, a
link or the text tab's **Open in default program** button. A document, picture, sound or video (PDF, `.docx`, `.xlsx`,
`.pptx`, OpenDocument, text, mp3, mp4 and the like) opens at once. **Every other type asks first**, whoever wrote the
file: "Open this file?" names the file and its type, **Cancel** is the default (Esc is No, Enter does not confirm), and
**Open anyway** goes on; Shale does not remember the answer, so the next time asks again. A program or script (`.exe`,
`.bat`, `.sh`, a shortcut, a disk image, an Office file with macros or an add-in, …) is never opened, and neither is a
file that is a program inside whatever its name says.

A file that Shale saves from a server (a chat, a ticket, a mail, a post, a Paperless document) is marked as coming from the
internet on Windows and macOS, and a type that does not open at once gets `.download` added to its name
(`setup.pyz` becomes `setup.pyz.download`), so the system never treats it as something to run.

# Moving and renaming

![[tree-drag.webp]]

Right-click an item in the file list (or the empty space below it, for the vault itself) and choose
**Open in file browser** to see it in your computer's file manager: a folder is opened, and for a note,
drawing or other file the folder that holds it is opened with the file selected (on Linux when your
file manager supports it, otherwise the folder alone). If it cannot be shown, a message says why.

**Linking a file by dragging it.** Drag a note, drawing, picture, PDF or other file from the file list onto the text of a
note you are editing: its link is put in where you let go, in the form the `[[` completion writes (`[[Note]]`; a picture,
drawing, PDF, sound or video as an embed `![[pic.png]]`; another file as `[[data.csv]]`), and nothing is copied or moved.
While you drag, the text is outlined and a small label says what the drop does ("Insert link", "Insert embed"); **Esc**
cancels. One Ctrl+Z takes the link out again. A folder cannot be linked: dropping it inserts nothing and a message says so.
Without the mouse, right-click the file and choose **Insert link into the open note** (it is there while a note is open in
the editor), or select it with Ctrl+Shift+E and press **Shift+I** (a definable key, Keyboard shortcuts): the link goes in at the
cursor.

Drag notes, drawings, files and folders in the file list into another folder. Rename a note from
its menu, or by typing a new name in its title line. In every case links in other notes (and in
drawings) are updated, so nothing breaks: `[[Note]]`, `[[Note|alias]]`, `[[Note#Heading]]`,
embeds of notes, pictures, PDFs and other files, Markdown links such as `[x](folder/Note.md)` and
`![x](pic.png)` (also with `../` paths, and with a title `[x](Note.md "title")`), and links in a note's properties such as
`related: "[[Note]]"`. A link by name stays a name, as long as that name still finds the same
file. A note you are editing keeps its unsaved changes while its links are updated. The whole
rename is one step in the note's history ([[File history]]). The formula SVGs made in a note follow its rename or move (see [[Formulas and the formula builder]]). The setting "Update links in other notes
when renaming" (on by default) turns this off.
A rename or move saves your open notes first (moving to the trash and restoring work the same way; what goes to the trash cannot be edited meanwhile). While it runs, a line at the top names what is being moved, and you
can go on writing in the open notes and text files and switch between their tabs; in a large vault it can take some
seconds. Everything else waits until it is done: opening and closing tabs, menus, keyboard shortcuts of the program,
the sidebars and other views, pasting files and following links. What you write is saved when the move is done, under
the new name; text that stays unsaved for a few seconds is also put into the recovery folder meanwhile. If a sync is
busy with the files, Shale waits for it first, and only that wait has **Cancel**.
A name with a character that does not work on Windows (such as `:` or `?`) is not refused: the file gets
a name without it and the message says so ([[Vault settings]]).
On Windows a folder cannot be moved or renamed while another program has a file of it open. Shale then names the file and leaves everything where it is: close it there and move again. On every system, a note or drawing that cannot be read during a rename is named too, because its links still have the old name.

If a move fails in the middle and an open note, drawing, text file or diagram is then neither at the old nor at the new place, Shale makes no file for it at a
guessed place. It stays open, and above it stands **Save as…**: pick a folder and a name, and its content is written into a new file there (never over one
that exists). A missing ending is added, so the file stays of the same kind. Only you can read the new file, and from then on it is a file like any other. A
diagram with changes may need a moment until they are checked; then choose **Save as…** again.
Until you have saved it, Shale treats the file as not saved, even if you typed nothing: closing Shale puts it into the recovery folder, and switching the vault
or moving or trashing its folder is refused. If a new file comes to the old place meanwhile (a new note of that name, a
sync), both are kept: yours becomes a conflict copy at the next save.

# The note menu

![[more-menu.webp]]

Export to PDF ([[PDF]]), export to Word ([[Import#Export to Word]]), insert a new drawing, rename, or move to the trash. The trash keeps
the original folder (`.trash/<date>/<path>`), and "Restore last deleted" in the file list's
context menu brings the last item back.

# The trash

The **Trash** tab shows what is in the trash of the vault. Open it with the Trash icon of the sidebar, or right-click the empty space of the file list and choose **Trash…**. It lists the items newest first, each
with its original path, its size, how long ago it was moved and when it is emptied, and a **Restore** button.

![[trash-view.webp]]

**Restore** puts the item back where it was, makes the folders it was in again and never replaces a file that is
there now: then the item stays in the trash and the window says why. The links of other notes that named it find it again, because
nothing was rewritten while it was in the trash. A folder you trash is kept whole: it is one row (with how many items it holds and their size) and **Restore folder** puts all of it back; the triangle in front of it opens the row to show its files, each with its own **Restore**. (Folders you trashed with an older Shale are listed by their files; each file goes back to its own place.)

**Empty trash now…** removes everything in the trash for good, at once. Shale first counts what is in it and asks: "Remove 12 items (3.4 MB) from the trash for good? This cannot be undone." **Delete forever** does it, **Cancel** leaves everything as it is.

Shale empties the trash by itself: a day of it (`.trash/<date>/`) that is 30 days old or older is removed for good, once a day while
Shale runs and when the vault opens, and a message says which days. Settings → Vault → **Trash** changes the number of days or
turns the emptying off (**Empty the trash after**, [[Settings reference]]). The text of a deleted note stays in the file history for
longer ([[File history]]).

# Files that several notes link to

A file can be linked by more than one note (a picture, a PDF or a drawing that mails, tickets, clips and your own notes all show). Shale keeps such a file once, so changing or deleting it reaches every note that links it, and it asks first.

- **Changing it.** When you change a file that more than one note links to (today: saving a drawing, [[Drawings]]), Shale lists every note that links to it and asks: **Change it for all these notes** changes the file where it is, so every note shows the new version; **Make a copy for this note** saves your change as a new file next to this note's files (in the note's own files folder, or in the media folder for a note of your own; a taken name gets a number) and changes only this note's link, keeping its text, so the other notes keep the old file. **Cancel** changes nothing and your edit is not saved. Nothing is written before you answer, and neither button is chosen for you: Enter does not answer.
- **In a batch.** When one action changes several files, the question is asked for each file that several notes link to, with the box **The same for the rest of this batch** to answer the rest the same way. **Cancel** stops the batch and keeps the files done so far.
- **Deleting it.** Moving a file that other notes link to to the trash first lists those notes; **Cancel** keeps the file. A file no note links to goes to the trash as before.
- **Limit.** Shale can only ask about what it writes itself. If another program changes the file (an image editor, a sync tool), every note that links it simply shows the new version; Shale notices afterwards and cannot ask.

# When some text is not saved yet

Shale saves the open notes before it publishes the site, pushes to a sink, exports to Word, PDF or LaTeX, restores an older version of a note, sets up or moves Git LFS or the git repository, or runs such a command from the command line. When a note cannot be saved (the files of the vault are busy with a sync or a move, or the write fails), **none of these starts**: a message says so, your text stays in the editor and is saved later, and you run the action again. A sync and the move of the source folders wait while the files are busy. A single file that cannot be written does not stop them: the sync keeps your text and writes it to a conflict copy, the move leaves that note where it is.

# When some text cannot be saved at all

When a save fails, Shale puts the text into the recovery folder instead. On a full disk that can fail too. Then closing the window does not lose the text: **Shale holds the close** and asks, with the window in front, in a dialog called **Some text could not be saved**. It names every text (a note, a drawing, a text file, the settings file, a dialog that is open, a mail draft, a post you are writing, a comment, issue or pull request for a forge) and says why, for example "the disk is full". Nothing under the dialog can be clicked or typed into while it is open, and its buttons work with the mouse (Esc cancels, Enter tries again).

- **Try again** saves again. When everything is kept, the window closes.
- **Save a copy elsewhere…** asks for a folder (a memory stick, another disk) and makes a new folder in it, `Shale unsaved text` and the day, with each text in it. A folder that is already there is never used. When everything is copied, the window closes; what could not be copied stays in the list with its reason.
- **Close without them** asks once more, naming what is lost (**Close and lose this text?**); **Close without them** then closes the window and the texts are gone. **Back** returns. The window can always be closed this way.
- **Cancel** (or Esc) keeps the window open and your texts as they are. Closing again asks again. Enter never gives a text up: it tries again.

A text that Shale already put into the recovery folder or into your copy is not written a second time when the program ends. If chat messages are waiting too, the texts come first, then the chat asks its own question. A logout or shutdown asks nothing (see below). On macOS, **Quit** in the app menu (Cmd+Q) cannot be held: it behaves as before.

# When the computer logs out or shuts down

Shale saves your open notes, drawings and text files when you close the window. It does the same when the system ends your session: a logout, a shutdown, a `kill`, or a closed terminal (Linux and macOS), the end of a Windows session, or a lost X server. It asks nothing and shows nothing, and it has about four seconds (Windows gives a program about five before it shows "this app is preventing shutdown").

- The files are saved first. If the vault is busy (a sync is changing files) for more than two seconds, the text goes to the recovery folder instead, and the next start tells you where.
- A drawing that several notes link to (see above) is not saved without your answer. Its text goes to the recovery folder too.
- Chat messages that were still waiting for their undo time are handed over first, at once, as if you had pressed **Send now**. The same happens when Shale ends because of an error or when macOS logs you out.
- No history snapshot is made then (it runs git, which could take too long). The files are saved. The history gets the missing version the next time you save the note or sync.
- No update restarts the program, and no sync starts. An update that was installed stays installed and is used at the next start.
- The text you typed in a dialog that is still open (the capture window, a question in the command palette that you have answered or typed into, an event, a formula, a rename, a pasted text that Shale asks about) goes to the recovery folder as `open-dialog.txt`, with the name of the dialog, the day and the vault. It is also kept when you leave the vault: Shale refuses to switch or close the vault while such a dialog is open and tells you which one, so finish or cancel the dialog first. The same goes for anything else that would open over such a dialog (files dropped on the window, F1, a click on Settings): Shale tells you which dialog is open and does nothing else, and for dropped files or a paste that nothing was imported or pasted, so you can do it again afterwards.
- Never saved: what you typed in an account dialog (calendars, mail, feed accounts, sign-in, "Turn on sync"), because it holds passwords and tokens. A post you are writing in a window that is not a note, and text in a chat box that you did not send, are not saved either.

# When Shale crashes

If Shale stops because of an error in the program, it saves nothing on the way out: what failed may be wrong, and saving it could damage a note. What limits the loss is the saving while you work: a note is saved a few seconds after you stop typing, and at the latest 5 seconds after the first change that is not saved yet.

- A small window opens at once, **Shale crashed**. It says what was open, where in the program the error happened, the version, where the report is saved and how much text can be missing. **Start again** starts Shale (it waits until the crashed one has let go of your vault), **Copy report** copies the version, the place and the facts about your setup, **Open folder** shows the reports and **Close** closes the window.
- The program's own message can hold text of your notes. It is shown in a part of its own, and **Copy report** leaves it out unless you tick **Also copy the program's message**.
- When Shale crashes a second time soon after it started, the window also offers **Start without the open tabs**, because the note or tab that opens by itself may be the cause. It never does that by itself. The list of tabs you had is saved whole in a file in the folder `tab-copies` of Shale's data folder, so it is not lost.
- The reports are in the folder `crashes` of Shale's data folder (on Linux `~/.local/share/shale/crashes/`), readable by you only, never in a vault, never synced and never sent. The 10 newest are kept. Settings → Data → **Data usage…** lists them as **Crash reports** and can clear them ([[Data usage and caches]]).
- A report holds the version and the facts about your setup, the time, the place in Shale's own program, the kind of the open view (not its name) and the program's message, cut after 2,000 characters. It holds no typed text, no list of recent actions, no environment and no file names.
- If the window cannot open, Shale says so on the terminal and on the desktop and keeps the report. The next start shows a notice with a link to the folder until you dismiss it.
- **Start again** waits until the crashed Shale has let go of your vault. If it never does (it hangs), a small window says so in plain words: the old Shale has not ended, end it in the task manager or system monitor or restart the computer, and the number of its process when it is known. **Try again** waits again. Shale never ends the old one by itself and never starts a second one on the same vault.
- If Shale's program file was replaced by an update while **Start again** waited for the old Shale, the wait ends, a window says that the old Shale has ended but Shale could not start itself again, and you start Shale by hand.
- An error that Shale can go on from is no crash. A background job that fails because of an error in Shale (the search, a command for a chat account, fetching mail, reading a font) does not end Shale: it ends with an error, and you get one notice at the bottom left that names the job, for example "The search failed because of an error in Shale.", with where its report is saved. If it fails again and again you still get one notice, which says how often. Where the feature already shows an error of its own (the chat accounts in Settings, the mail lists), there is no second notice, only the report. A search that failed says so in the list and never "Nothing found". The report is in the same folder as the reports of crashes, starts with "Shale job report", is never counted as a crash and is kept apart from them: the 10 newest of each kind are kept, so a job that fails again and again cannot push out a report of a crash. A damaged file or picture that Shale cannot read is not such an error and has its own message.
- When Shale was ended in another way (the system killed it because memory ran out, a fault in a graphics driver or another library, a power cut that the computer survived), there is no report. Shale notices at the next start, because the small mark it keeps in its data folder (`run-mark.json`: version, start of the run, start of the computer) was not removed, and shows a notice at the bottom left: "Shale did not end properly last time", with no reason, until you close it. A logout, a shutdown, a normal close, the restart after an update and a restart of the computer are no such end and say nothing. A crash that has a report says it once, in the crash window, and not a second time.

# Go back and forward

Mouse side buttons, the Back and Forward buttons in the header or Alt+← / Alt+→ (macOS: Cmd+[ / Cmd+]). They walk through notes and drawings alike: a drawing opened from a note is a step, and Back returns to the note. A link that switches to a tab where the target is already open, or that a pinned tab sends to a new tab, is a step too: Back there returns to the tab you came from, and Forward goes there again (clicking a tab yourself is not a step). Sort the file list by name, date modified or date
created (the sort icon above the list).

Next: [[Editor]], [[Tabs]], [[Search and pickers]].

#userguide #notes
