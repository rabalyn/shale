---
features:
  - "Importing e-mails, events and files (for project tracking)"
created: 2026-11-16T18:29:35+01:00
---
Turn mails, events and files into notes. Back to [[Start here]].

![[import-dialog.webp]]

- Drag e-mails from Thunderbird, events from a calendar, `.eml` or `.ics` files, or any other
  files (plans, PDFs, …) onto the window. The ribbon's Import button opens the same dialog; so
  do **Import to vault** in [[Mail]] and **Save to vault** in [[Feeds]]. A web page saved with the browser
  extension ([[Web clipper]]) comes to the same dialog when you ask for it (or when the vault is set to show it).
  An event of Shale's own calendar is imported when you let go of it outside the calendar (on a note, a folder or the editor);
  let go of it inside the calendar and it is moved instead ([[Calendar]]).
- **Add files…** (below the list) opens the file picker: choose one file or several at once; the
  kinds of the import are the filters (mail, events, notes, pictures, PDFs, sounds and videos, Word
  files). Your system's own dialog opens first; see [[Vault settings]] for the picker. You can still
  type or paste a path in the field next to it.
  A right-click on a field of the Import dialog, or of an importer's form on its add-on's page, opens a small menu with Cut, Copy, Paste and Select all.
- A `.md` or `.markdown` file becomes a note with its text unchanged ("Markdown note"). When it has headings
  but no `#`, a ticked box "Lift headings (## → #, ### → ##, …)" moves them all up so that the highest
  becomes `#` (code and front matter stay as they are). A board or a chat note is never lifted.
- A diagram of an add-on that is on (draw.io: `.drawio`, `.dio`, `.drawio.xml` and the `.drawio.svg` and `.drawio.png` pictures) is saved as that file in the media folder and opened, without a note ([[Diagrams]]). Without the add-on it is an attachment like any other file.
- A `.docx` file (Word) becomes a note too ("Word document"), when you have turned on **Settings →
  Import → Import Word files as notes** and pandoc is installed (see below). Otherwise it is saved as an
  attachment, as before; if the box is ticked but pandoc is missing, the dialog says "pandoc was not found
  (Settings → Import)".
- Notes made of a mail or an event also get the property `imported` with the day of the import; it is what keeps them out of [[Unlinked notes]] and the search words `orphan` and `no-backlinks`. Files, text and Word files you import get none, they are your own notes.
- **Text from other people stays text.** What a mail, an event (its title, place, organizer, attendees and
  description), a saved post or a Word file says never becomes a link or an embed of your vault: `[[…]]`,
  `![[…]]` and `file:` addresses are made inert, names, handles and addresses are written on one line, and a
  Word file embeds only the pictures it brought itself (a picture it points at elsewhere is left out and the
  note says so). A Word file whose pictures add up to more than 256 MB, or more than 2000 files, is not
  imported. A `.eml` or `.ics` file larger than 64 MB is skipped with a message.
- **A file is typed by what it contains.** A program or script that is called like a document or a picture
  (`invoice.pdf` that is really a program) is saved as `invoice.pdf.bin`, and the import says so.
- Imported notes keep their details (sender, date, event time, Word page setup, tags) as properties at the
  top. The reading view shows them as a card, not as raw lines (see [[Reading view]]); the editor folds
  them to one line, and an imported mail also starts with its quoted replies and signature folded (see [[Editor]]).
- Choose the folder (one per project, for example) and tags. For mails, events and saved posts the folder
  box is a **subfolder** of their source folder (`addons/Mail/` or `addons/Social/`, shown before the box; see
  [[Vault settings]]): leave it empty, or type one per project. The note is made below it in the folders of
  its year and month, by the date of the mail, the start of the event or the date of the post (for example
  `addons/Mail/Project B/2026/11/2026-11-13 Subject.md`), and its attachments, the kept original `.eml` /
  `.ics` and a post's pictures go to the source's own `data/` folder (`addons/Mail/data/2026/11/<note name>
  files/`), never to `z_media/`, which stays for your own files. A name that is taken gets a number. The
  dialog remembers the subfolder for the next time. For your own notes and files (a Markdown or Word file, text,
  files saved as attachments) the box is a folder of the vault as before; in a mix the mails, events and posts
  still go to their source folder. Small pictures from signatures are
  left out by default, and each attachment can be ticked on or off. Nothing is written until you
  press Import.
- A signed mail has a signature file (`smime.p7s`, `signature.asc`), and a signature block has logos and
  social icons. They start unticked, with the reason after the name ("S/MIME signature", "signature
  picture"); tick one to bring it along. The box **Skip signatures** in the dialog (on at first; its
  start value is **Settings → Import → Skip signatures**) lets them start ticked when it is off.
  A real picture or file attached to the mail stays ticked. Keep the original message keeps every part.
- **Skip signatures** also cuts the signature **text**. A reply holds several signatures: the sender's own
  and one for each earlier mail it quotes. Shale reads the mail as parts (the own text, then each quoted
  mail: lines with `>`, "On … wrote:", "Am … schrieb …:", `-----Original Message-----`, Outlook's
  From / Sent / To / Subject block) and looks for the signature in each part: a line `-- ` (also inside
  a quote, `> -- `), the signature blocks that Thunderbird, Gmail, Outlook and Apple Mail mark in HTML mails,
  or a closing greeting ("Viele Grüße", "Best regards") followed by a few short lines with a phone number,
  address or web site, and a disclaimer at the end. The signatures go; the quoted text stays, with its
  reply header line. Shale cuts only what is clearly a signature: a mail with answers between the quoted
  lines, a `-- ` in a code block or a greeting with nothing to reach the sender below it stays as it is.
  Untick the box to keep the text as the mail had it (the editor still folds the signatures, see [[Editor]]).
- **Leave out quoted mails** (off at first; **Settings → Import → Leave out quoted mails** sets the start
  value) drops the earlier mails of the thread from the note and keeps what the sender wrote, with the
  answers between the quoted lines. A thread is often imported mail by mail.
- **A follow-up mail continues its thread.** Shale looks, by the reply headers of the mail
  (`In-Reply-To` and `References`, never the subject, the sender or the text), for notes of your vault that
  belong to the same thread. When it finds one, the mail shows **Continues** and the note's name with a tick box
  (ticked; with several notes a choice, the note the mail answers first). Ticked, the new note goes
  into the folder of that note, as far as it lies below the mail folder (a folder you dropped it on or typed stays), gets `previous` and
  `next` links in the date order of the thread, and the last note of the thread gets its `next`; only
  that one line of the neighbour changes. Unticked, the note only gets its ids (`message-id`,
  `in-reply-to`, `references`, `thread-id`) and no other note is touched. A mail that is **older** than a
  note of the thread asks "Keep the thread in date order?": **Update** puts it at its place (its two
  neighbours get a new `next` / `previous` line), **Leave the chain** writes it without links. The new
  note and the neighbour lines are one entry of the file history (see [[File history]]). Renaming a
  note keeps the chain, because `previous` and `next` are links. See [[Thread view]].
  **A saved post works the same way:** when the post answers a post you saved before (or you saved
  an answer to it earlier), the Import dialog shows **Continues** for it, in the same network only,
  with the same tick box, `previous` / `next` links in time order and the question for an older post.
  **A whole thread dropped at once is chained too:** the mails (or posts) of the drop are put in date order
  together with the notes already in the vault, so each new note gets `previous` / `next` links to the others,
  whatever the order of the drop. An item that answers another item of the same drop shows **Continues:
  <its title> (in this import)**. The question for older mails is asked once per thread, on the first item
  that needs it, and the answer counts for the whole thread; **Leave the chain** then writes the thread
  without links. Notes already in the vault change only their `previous` / `next` line.
- Drop onto a folder in the file list to import into it, or onto a note to also add links to the
  new notes there.
- A picture, PDF, sound or video from outside the vault has a choice in the dialog: **Copy into the
  vault** (a copy in the media folder, `z_media/` unless you chose another in Settings → Vault) or **Link where it is** (nothing is copied, the note links the file
  where it is). With two or more such files a line above the folder chooses for all of them. The
  choice starts as **Settings → Import → Files from outside the vault** says (Ask starts at Copy: the
  dialog is the question). A linked file keeps its name, so its title cannot be edited; the toast says
  "Linked N files where they are", and the summary lists them under "Linked where they are". See
  [[Sounds and videos]] for the links.

  ![[import-outside.webp]]

- Messages that were imported before are recognised and left out unless you tick them again. Ticked again, a mail, an event or a post **replaces its note** (and its files of the same name) where it is, also when you moved it within its source folder; no second note is made. Edits you had not saved in an open tab are saved first, then the tab shows the new text. What the note or a file held before, when it differs from what the import writes, is first copied to the trash (`.trash/<date>/…` in the vault); when that copy cannot be made, that note or file is not replaced and the import says why. Your own edits are still gone from the note, so leave it unticked when you changed the note.
- After an import of two or more items the window **Import summary** lists what was made: each new
  note with a line about it (an e-mail: sender and date; an event: time and place; other notes: their
  first line) and an **Open** button, the files saved in the media folder, and anything that went
  wrong. **Open all in tabs** opens every new note in a tab of its own ([[Tabs]]); **Close** leaves
  them closed. One item is opened right away.

![[import-summary.webp]]

![[drag-event.webp]]

Each e-mail becomes a note named "date subject". The sender, recipients, date, people (links to their
contact notes), the link to the original message and the tags are in its properties (see [[Editor]]);
the text starts with the subject as a heading, then the attachments and the message. An event is
written the same way: start, end, place, calendar, repeat rule, organizer, attendees, status and
link are properties, the text is its title and its notes. Notes you imported earlier keep their
list of **From:** / **Date:** lines.

Shale reads `Müller, Hans <h@example.org>` as one person named Hans Müller in attendee and recipient lists.

The text of a mail is tidied while it is imported: blank lines in long runs become one, a very long
tracking link becomes a short link with the host as its text, and the pictures among the attachments
are shown small (200 points wide: `![[photo.jpg|200]]`; change the number to make one bigger). The signature of the mail starts
at a line that is exactly `-- ` and earlier messages stay quoted with `>`, as in the mail.

Text that comes from other people (a mail, a post, a chat message) is made safe when it is written into a
note: a `[[…]]` link or `![[…]]` embed in it is shown as plain text (with a backslash before it) and never
links or embeds a file of your vault, a `file:` address is not a link to a file on your computer, and names
lose line breaks and invisible or direction-changing characters. Notes made from a mail or a post have the
property `source: email` or `source: social`. An attachment that is a Markdown file is saved as a file
with `.txt` added (`plan.md.txt`), so it does not become a note of the vault.

If you read your notes in a program that does not show properties, tick **Header list in the note
body** in the Import dialog: the list of From, To, Date (event: When, Where, Attendees, …) is then also
written below the title (a saved post: Author, Posted, Source, …). **Settings → Import → Header list in the note body** sets whether the box starts
ticked.

![[imported-note.webp]]

# A DokuWiki

The data of a **DokuWiki** can be imported once, from its own page, **Settings → Add-ons → DokuWiki** (the link **DokuWiki import…** in the Import dialog's row **More ways to import**, and at the end of Settings → Import, opens it), or from the command line: the folder of the wiki, or a tar of it that the
administrator makes with `tar czf wiki.tar.gz data conf`. The import is done by the **DokuWiki add-on** that ships with Shale
([[Add-ons]]): Shale reads the folder or the tar itself and hands the add-on only what it checked. The add-on needs `data/pages`, and
uses `data/media` (pictures and files), `data/meta` (who changed a page, and when) and `conf/` (how the file names are encoded, the
start page, the interwiki shortcuts and the plugins) when they are there.

On the page, **Read from** takes the folder or the tar (choose it with **Choose folder…** or **Choose file…**, or type its path) and
**Into a new folder** the folder of the vault that gets the notes; the media folder is shown under them. **Import a DokuWiki…**
starts the run, which shows its steps and can be cancelled; **Cancel** clears the form, and when the import is done the page
says what was made and has **Open the report**. Without an open vault the form is off, and while the add-on is switched off the page
says so and offers to switch it on.

![Settings, Add-ons, DokuWiki: the add-on's page with its state and the import form](z_media/screenshots/settings-addon-dokuwiki.webp)

The same from the command line:

```sh
shale import dokuwiki wiki.tar.gz --folder "Old wiki" --dry-run   # read and convert everything, write nothing
shale import dokuwiki wiki.tar.gz --folder "Old wiki"
```

- The **folder must not exist yet**; nothing in the vault is replaced, and nothing is written when the import fails. Naming the
  new folder is your permission for this one import: nothing is asked and nothing is kept for the next one.
- A **namespace is a folder**, a page is a note, and the start page of a namespace is the folder note of its folder (`ns/ns.md`).
  The first start page is the note named like the import folder.
- Pictures and files go to the **media folder** of the vault ([[Vault settings]]), and a file the vault already has is linked, not
  copied again. Links between pages are wikilinks with the full path of the note.
- The text is converted from DokuWiki syntax to Markdown: headings, lists, tables, code, quotes, footnotes, links, images,
  and the plugins **note**, **wrap**, **tag**, **folded**, **mermaid** and **include** (callouts, `<details>`, tags). Every
  note gets the property `dokuwiki` with its old id, and `created`, `modified` and `author` when `data/meta` has them.
- What has no clean Markdown form is written as well as it goes, and **the note "DokuWiki import report"** in the folder
  lists it: markup of unknown plugins (it stays as it was written), tables with merged cells (they stay tables), underlined text, image captions
  and alignment, links to pages or files that are not in the data, and names that had to change. **HTML in a page is written as text**
  (the angle brackets are escaped) as in every note an add-on writes, except `<u>`, `<sub>`, `<sup>`, `<details>` and `<summary>`
  without attributes and the tags of a table (`<table>`, `<tr>`, `<td>`, `<th>`) with only `colspan` and `rowspan`, which stay. A link to a page that is not in the data is written as its words, not as a link.
  For a large wiki the message after the import names only the most frequent things and says how many more there are; the
  report note lists them.
- One import takes at most **20,000 pages**, **1 GB** of page text and **20,000 media files**; a page over **2 MB** or a media file
  over **100 MB** is not taken. Whenever a page, a media file or a link is left out, for one of these limits or because it cannot be
  read or its name cannot be used, the message after the import says **NOT complete** with the number, and the report begins with the
  section **This import is not complete**, which names each of them and why.
- The source may be a stranger's file: a tar with a path that climbs out of its folder, a device file or a very big
  file is refused as a whole before the add-on is started and before anything is written ([[Command line]], limits as in the size
  limits above). The add-on runs in a sandbox that lets it read only that folder, and it has no network.
- **Links are never followed.** Only `data/pages`, `data/media`, `data/meta` and four files of `conf/` (`local.php`, `interwiki.conf`,
  `plugins.local.php`, `plugins.required.php`) are looked at, so an export of the official DokuWiki Docker image works, although its
  `conf/license.php` and its plugins are links into the program. A link inside what is read is left out and named in the report note
  under "About the source"; a link among the pages or media files also makes the import **not complete**.

# Word files

![[settings-import.webp]]

1. Install **pandoc**: Linux `sudo pacman -S pandoc-cli` or `sudo apt install pandoc`, macOS
   `brew install pandoc`, Windows `winget install JohnMacFarlane.Pandoc`, or <https://pandoc.org/installing.html>.
2. In **Settings → Import** tick "Import Word files as notes (needs pandoc)". The page shows where pandoc was
   found and its version. If it is somewhere unusual, type the path in "pandoc program"; **Check again**
   looks once more after an install.
3. Drop a `.docx` on the window. Import runs pandoc in the background (a file that takes longer than
   two minutes is stopped, and so is one for which pandoc needs more than 2 GB of memory; the message says so and
   nothing is written).
   pandoc runs confined where your system can (see Settings reference → Programs run confined): it sees the Word file, its own folders and a temporary folder, no other file of yours, and has no network, so a crafted Word file cannot make it read your other files.

The note is made in the folder of the dialog. It keeps headings, bold, italic, underline, strike-through,
sub- and superscript, links, lists, tables (tables with merged cells become plain tables, a cell with
several lines is shown with line breaks), quotes, footnotes, math (written as `$…$` and `$$…$$`, typeset as [[Editor]] says) and highlights. A picture
becomes an embed with its caption in italics below it, its alternative text and the width it had on the Word page
(`![[…|alt text|360]]`: 360 is half the text, as in [[Editor]]), so it comes out in the same size when the note is
exported to Word again.
A list that Word numbers with letters (`a.`, `A.`) or roman numerals (`i.`, `I.`) is a numbered list in the note, with a
line `<!-- list: lower-alpha -->` above it (`upper-alpha`, `lower-roman`, `upper-roman`) that says how Word numbered it;
the line is a comment, so the reading view hides it and the editor dims it, and the export to Word turns it back into
letters or roman numerals. A list that starts at another number, or that Word restarts after another list, keeps its start.
A box "Lift headings" does what it does for a Markdown
file, for a document without a `#` heading.

The look of the document comes along as far as Shale can show it: the colour of text (`<span style="color: …">`; also when it comes from a character, paragraph or table
style or from a theme colour, but not the body colour, a heading's or a link's)
and of highlights, in Word's own colour and yellow too (`<mark style="background: …">`, see [[Editor]]), a title and
subtitle (a `#` heading and an italic line) and the page breaks: a manual page break, a paragraph with "page break before" and a section break that starts a new page each become a line `<div style="page-break-after: always;"></div>` where the new page begins (a break at the very start or end is left out). When Heading 1 starts a new page in Word, the note gets `print-break-before: 1` instead of a line before each heading; when Heading 1 and 2 both do, `2` (the deepest level of the run from Heading 1); a Heading 2 alone gets a line before each of its headings. The page and the body are written into the note's properties
for the [[PDF]] export: `print-paper` (A4, A5, Letter, Legal or `<width>x<height>mm`, wider than tall is
landscape), `print-margins` (top, right, bottom, left in mm), `print-font` (serif, sans or mono),
`print-font-size` (pt), `print-line-spacing` (a factor such as 1.15), `print-paragraph-spacing` (pt after a
paragraph), `print-align` (left or justify), `print-heading-color`, `print-heading-weight` (`normal` or `bold`) and `print-heading-sizes` (pt of Heading 1 to 6), `print-break-before` (the deepest heading level, counted from Heading 1, that starts a page, when Word's style says so), `print-title` (always `false`, the title
is in the text) `print-toc` (`false`, left out when the document has a table of contents) and `numbered-headings: false` (Word does not number headings unless the style does). Edit them like any
property. Page breaks come along: a manual page break, a paragraph with "page break before" and a section break that starts a new page each become a line `<div style="page-break-after: always;"></div>` where the new page begins (a break at the very start or end is left out). When Heading 1 starts a new page in Word, the note gets `print-break-before: 1` instead of a line before each heading; when Heading 1 and 2 both do, `2` (the deepest level of the run from Heading 1); a Heading 2 alone gets a line before each of its headings. A Word table of contents (its title and the lines of entries) is not imported as text, because the
PDF export makes its own contents page. A paragraph or heading that is centred, flush right or justified in Word (in itself or by its style) while the body text is not
becomes a `<div align="center">` … `</div>` wrapper, as does a left-aligned paragraph in a justified document ([[PDF#Aligned paragraphs]]);
neighbours with the same alignment share one wrapper. Paragraphs in tables and text boxes are left as they are.

Everything one Word file brings goes into one folder, `z_media/<year>/<month>/import_docx_<name>/` (in the media folder of the vault), named
after the file (spaces become `-`; a number is added when the name is taken): the pictures in `media/` and, with
"Keep the original .docx" ticked, the original, which the note names in its properties as `source`. If pandoc
cannot read the file, nothing is written and a message names the file and pandoc's first error line. A file whose XML is nested
more than 256 levels deep (no real document is) is refused the same way, before pandoc starts.

# Export to Word

A note becomes a Word file again with **⋯ → Export to Word…** in the note's menu (also in the context menu of a note in the
file list), by the same **pandoc** that imports Word files; the setting "Import Word files as notes" does not have to be on.
The dialog asks where to save (`<vault>/exports/<name>.docx`, so the export shows up in the vault), whether to put a **Table of
contents** in (on or off as the [[PDF]] dialog has it for the note; Word asks to update its fields when it opens the file, say
yes to fill the contents in) and a **Page break after the table of contents** (on, so the text starts on a new page; the
note's `print-toc-page-break: false` starts it off), whether to **Include images from the web** (off: they stay links in the file; on: they are
downloaded and put in, and an image that cannot be had stays a link and is named in the message after the export), whether to **Open the file afterwards**, and says where pandoc was found, or that it was not
(Export then waits). The export runs in the background: closing the dialog, or **Cancel**, stops it, and a file is written only
when it is whole; if pandoc fails, nothing is written and the dialog shows pandoc's first error line (the same when it
takes more than two minutes or needs more than 2 GB of memory, which is where it is stopped). The note is exported as
the window has it, typing you have not saved yet included.

Export to Word needs pandoc 3.0 or newer (January 2023); with an older one it stops and says so, and nothing is written. The pandoc that some Linux distributions ship is older (Debian 12 and Ubuntu 22.04 have a 2.x): install a current one from <https://pandoc.org/installing.html>. The Word *import* is not affected by this.

A picture is found the same way whether you write `![[name.png]]` or `![](name.png)`: by its name anywhere in the vault, or by its path from the note's folder or the vault's top folder; only pictures of the vault go into the file. One that is not in the file (not found, outside the vault, or an `![[…]]` of a folder whose name holds `#`, `|`, `[` or `]`) is named in the message after the export.

A picture written as an HTML tag, `<img src="x.png" alt="text" width="300">`, goes to Word the same way, as wide as its `width` says (as `![[x.png|300]]` is), with its alt text; the text below it stays. The same goes for a note's HTML blocks (`<p align="center">…</p>`, `<center>`, `<div>`, `<table>`, `<h2>`, lists): their words, pictures and links are in the file, with the alignment (a blank line ends an HTML block, so an alignment that a block does not close, as in `<center>` over several paragraphs, is named in the message after the export); a table is lines of text, and `<script>`, `<style>` and comments stay out. A frame, video or object loads nothing (a web address in it is a link); anything that could not be kept is named in the message after the export. A tag with a web address becomes a link to the address (nothing is downloaded for it), and a tag that spreads over several lines is not read as a picture (write it on one line); both, and a picture that is not in the file, are named in the message after the export.

A formula SVG in the note (`![[… formula 1.svg]]`, see [[Editor#A formula as an SVG file]]) goes to Word as the math of the TeX in the file, `$…$` in a line and `$$…$$` alone on its line, so it becomes an equation that Word can edit, not a picture.

A note that was imported from a Word file, with its original kept, has the box **Use the original Word file as the template**
(ticked, with the file's name shown under it): the new file takes the styles, fonts, numbering, headers and footers of the original, so a Word file that goes into
Shale and comes out again looks like itself (an original in the Strict format of Word, ISO 29500, is converted to the usual one first).
Only what styles the file comes from the original: its text, remote templates, links to other files, embedded objects, macros and fields that fetch
something are left out, and so is any link in your note that is not a web, mail or phone address or a place in the file (it stays as its words). Without it, or for a note you wrote, the look comes from the note's `print-*`
properties ([[PDF#Print properties of a note]]): the paper and margins of the page, the font, size, line and paragraph
spacing, justified text, the colour, weight and sizes of the headings and the headings that start a page. A note that says
nothing gets pandoc's own look.

What comes through: headings, bold, italic, underline, strike-through, sub- and superscript, lists, tasks (as boxes), tables,
quotes, code, footnotes, math (as Word's equations), web links, highlights (`==text==` and yellow are Word's highlight; other
background colours and text colours are kept as colours), page breaks, centred, right-aligned and justified paragraphs, and
the title block the import makes (a centred `#` heading with an italic line, as Word's *Title* and *Subtitle*). A picture is
as wide in proportion to the text as in the editor, and a picture followed by an italic paragraph has it as its caption and
as its alternative text. A link to another note is its words, and an embed of a note, a PDF or a sound is its name in
italics: Word has no place for them.

A note with the thesis syntax ([[Editor#The bibliography of a thesis]]) is exported with its citations and references too.
The `bibliography:` file and the style (`citation-style:`: one of the five named styles, or the name of a `.csl` file in
the vault) go to pandoc's `--citeproc`, so `[@key]`, `[@key, p. 12]`, `[-@key]` and `@key` come out as the style writes them,
and the list of references stands at the end under "Literaturverzeichnis" or "References" (by the note's `language:`), or
where the line `<!-- shale: bibliography -->` is. Figures, tables and equations with a label get their numbers and captions
as in the other exports ("Abbildung 3: …" in Word's caption styles, above or below as `figure-caption:` and `table-caption:`
say; an equation ends in its number in brackets), a labelled heading has its number in front of its title, and the references
`@fig:x`, `@tbl:x`, `@eq:x` and `@sec:x` are written as "Abbildung 3" or "Figure 3" in the language of the note. The numbers
are text, not Word fields, so Word does not update them. A key the bibliography lacks, a reference to a label nobody has and
a label used twice are named in the toast after the export, and they stay as written. The citations need no other program than pandoc.

What the import already lost cannot come back: the cells that were merged in a table (they come back as empty cells),
the numbers of figures and tables (Word fields), tab stops, the line spacing of single paragraphs, small caps, and the page
setup of every section but the last. Whatever else is in the file, check it in Word; `scripts/roundtrip-docx.sh <file.docx>`
shows developers the share of the words that came back.

People and tags are found automatically: [[Tags and people]]. On Wayland Shale reads what
Thunderbird hands over; when that is only a link to the message, Shale finds the message in
Thunderbird's local copy (IMAP accounts need "Keep messages for this account on this
computer").

**The same file once.** Shale remembers the checksum of the files in `z_media/` and the addons folder (a cache, read in the background: "Reading the media of the vault…"). When a mail attachment, a file you import, a web clip's picture or a Zammad attachment has the same bytes as a file that is already there, Shale does not save it again: the note links the existing file and shows the file's own name as the text of the link, for example `[[z_media/2026/11/report.pdf|Bericht Q4.pdf]]`. Files below 4 KiB (icons, tracking pixels) and files in your other folders are never linked this way, and files already in the vault are not touched.

Before Shale links an existing file it **reads it** and compares its content; the same name, size and time are not enough, because another program can change a file and keep both. In the Import dialog this happens before anything is imported: you see "Looking for files the vault has already…", Import is off meanwhile, and **Cancel** ends it with nothing imported. On a slow network folder it takes as long as reading those files. A file that cannot be read, or that changes while or after it is read, is not linked: Shale saves the new file instead. A picture you bring in with **Paste as Markdown** is always saved as a new file.

**Size limits.** Shale refuses an input that is far bigger than any real one, and says so instead of using all the memory: a Word or PDF file over 256 MB, an iCalendar file over 32 MB (or with more than 100 000 events), a chat file that is longer than its message said. A mailbox of Thunderbird is searched up to 16 GB and a search keeps at most 1 000 messages.

#userguide #import
