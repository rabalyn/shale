---
created: 2026-11-16T18:29:35+01:00
---
Back to [[Start here]].

# Export

Notes and drawings export to PDF from the note menu, with no external tools: the text stays
selectable (fonts are embedded), web links stay clickable and drawings are vector. A dialog
sets paper size, margins, fonts and more. The default path is `<vault>/exports/<name>.pdf`, so
the export shows up in the vault.
Two notes called the same share that path (`Work/Plan.md` and `Home/Plan.md` both go to `exports/Plan.pdf`), so a file that is there is never replaced
without asking: the first press of **Export** says so, and the second one, for the same note and file, replaces it.
The same note can also become a Word file: see [[Import#Export to Word]].

**A drawing in several pages.** The dialog of a drawing has the paper sizes A0 to A5, Letter and Legal, and a page
that fits the drawing. With an A format, **Pages at a scale** splits a large drawing into sheets instead of making it
smaller: choose the scale (100 % is the size on screen) and, to glue the sheets together, **Overlap 10 mm**. The
sheets are cut between your shapes, so that a shape with its label and a group stay on one sheet as long as they fit
on one. Sheets with nothing on them are left out, and each sheet says its place in the lower right corner, such as
*Page B2 of A1–C4* (second row, second column). The dialog says how many pages come out, also when the notices of
manufacturers need a page of their own. More than 100 pages are not made; choose a smaller scale or a larger paper.

A **Table of contents** (a checkbox in the dialog, on by default) puts a *Contents* page after the title: the
`#`–`###` headings, indented by level, with their numbers (see [[Notes and links]]), a dotted leader and the page
they start on; each line is a link to that page, and the text starts on the next page (the box **Page break after the table of
contents**, on by default, below the *Table of contents* box: off, the text follows the list on the same page). The PDF also has
bookmarks for the `#`–`######` headings in your PDF reader's outline, and the headings in the text carry
their numbers. A note without such headings gets no contents page. The title (the box "The note's name as a title") is the
title line without a `YYMMDD_` date prefix; when the note's first heading is a `#` that says the same, the title is
not printed a second time.

Paragraphs are reflowed as in Markdown: the lines of a paragraph you wrapped by hand in the note are joined and laid out to the page's width. A blank line, a heading, a list, a table, a code block, an embed on its own line and a line that ends in two spaces or a backslash still end a line. Arrows, check marks and similar symbols are printed too.

Highlights (`==text==`) and the colours of [[Editor]] (`<mark style="background: …">` behind the text, `<span style="color: …">` as the text colour) are printed as written, with the tags left out and the text still selectable.

Footnotes are printed as on screen: a reference is a small raised label that links to its definition, which is printed where it stands in the note with its label raised and its text a little smaller. `<u>` is underlined, `<sub>` and `<sup>` are lowered and raised in a smaller size, and `<br>` in a table cell starts a new line in the cell (see [[Editor]]).

**A footnote inside a footnote** (`[^1]: see also [^2]`) is printed where it stands in the built-in PDF. Word, LaTeX and Typst have no footnote in a footnote, so there the inner text goes into the outer footnote in parentheses (`see also (the inner words)`), once for each outer footnote; a mark that would only repeat words that are there already is left out. A footnote that holds a block (code, a list or a table), or that is nested too deep or too long, stays as its mark and the export's warnings say which.

A footnote definition that no mark uses (`[^9]: words` with no `[^9]` in the text) is not in a Word, LaTeX, Typst or website export, and the warnings of the export name it (the note, the label and the line, never the words). The built-in PDF prints definitions where they stand and says nothing.

**Raw HTML with an address** (#1504): in the built-in PDF, the LaTeX and Typst exports and the books of them, a tag you typed as HTML never prints its address. `<a href="https://example.org">the site</a>` becomes a link with the same words (also a mail or phone address); `<a href="Private/Plan.md">the plan</a>` and every other address (a note, a file, `file:///…`) is only the words. A tag that loads something and cannot be drawn (`<video>`, `<audio>`, `<source>`, `<iframe>`, `<object>`, `<embed>`, `<picture>`, `<img>` of the web …) goes and the words between stay, and so does any other tag with an address that is no web address. A word in angle brackets that is no real tag, as in `cp <source> <dest>`, is printed as you typed it. `<mark>`, `<u>`, `<sub>` and the other tags stay as before, and code and formulas are never changed. A link in angle brackets to a file (`<file:///home/…>`) is printed as "(link to a file)", also in the Word export. The warnings name the note and the lines where something was left out, never the address. The website has its own rule ([[Publishing a vault]]).

A note you **embed** (`![[Other]]`) keeps its own footnotes in an export: `[^1]` of the embedded note and `[^1]` of the note around it are two footnotes, each with its own text, also when the same note is embedded twice. `![[Other#Heading]]` and `![[Other#^block]]` bring the definitions their text uses along. A footnote mark whose definition the embedded note does not have is printed as its label in brackets; it never takes the text of a footnote of the note around it.

Math is typeset as on screen (see [[Editor]]): inline formulas sit on the baseline of their line, which is as tall as they need, display formulas are centred, and a formula in a table cell is drawn in its cell. The formulas are vector outlines of the glyphs of the math font and filled rules for bars and roots, so they stay sharp at any zoom; they are drawings, not text, so they cannot be selected or searched. A formula Shale cannot typeset is printed as code. A formula SVG (`![[… formula 1.svg]]`, see [[Editor#A formula as an SVG file]]) is printed as the math of the TeX in the file, in the line or centred on its own line, not as a picture.

Code looks as on screen: fenced code blocks and inline code are printed in their syntax colours on the same dark code background as in the reading view (see [[Editor]]), the text still selectable.

Pictures, drawings and PDFs embedded with `![[…]]` on a line of their own are drawn as
thumbnails with their link as a small caption below (the same caption as in the editor, see
[[Notes and links]]); so are the first frame of a video (needs ffmpeg) and the cover of a sound.
An embed with nothing to show keeps its link text. A **picture inside a line** of text (`an icon ![[icon.png]] here`, also in a table cell, a list or a footnote) is drawn in the line, as in the reading view: 0.9 of the line high and sitting on its baseline like a letter, never wider than the line (a wider one is made smaller with its proportions kept); the line is no taller for it. A **small size in the link** (`![[icon.png|18]]`, `|alt|18`, `|18x18`, up to one and a half lines high) is kept: the icon is drawn at that size, in proportion to the text as in the editor at its usual 15-point text, and its row is as tall as it needs. A picture that cannot be read, any other embed inside a line (a drawing, a PDF, a sound or video) and every picture while the embeds checkbox is off stay their link text.

The size is the one you see in the note, in proportion to the text (measured against the width
of the editor's text column as it is on your screen, so a wider or narrower window gives the
same look): a picture you made half as
wide (`![[photo.png|300]]`, see [[Notes and links]]) is about as wide in the PDF in proportion to
the text, a picture that is wider than the text fills the text width, and a sound or video is
drawn as its player (cover or first frame, name, bar and length) as big as it is in the editor. The checkbox "Embedded pictures, drawings,
PDFs, videos and sounds" in the dialog switches all of this off. Pictures from the web (`![alt](https://…)`) stay links unless you tick **Include
images from the web**: the export then downloads them (through the cache of [[Editor#Images from the web]]) and prints them, and an image that cannot be
downloaded is printed as a link and listed in the warnings.

Tables are exported as real tables: a bordered grid with a filled bold header row, aligned
columns and long cell text wrapping inside its column. A table that runs over a page break goes
on at the top of the next page with its header row again. Column widths and row heights you set
by dragging in the editor are used too: the widths as they are in the editor (scaled down together only when they are wider than the
page's text), the heights as least heights. Tick "Export plain text (tables as raw
text lines)" in the dialog to get the raw `| a | b |` lines instead; the box is off each time
the dialog opens, so nothing is stored in the settings.

![[pdf-export-dialog.webp]]

# Fonts of an export

![[pdf-export-fonts.webp]]

The row **Fonts** of the export dialog has three fields: the **Text** font, the **Headings** font (the title, the headings,
the contents and the page numbers) and the **Code** font. They start with what the note says (`print-font`,
`print-font-sans`, `print-font-mono`; a folder's dialog starts with its top note's), and you can change them for this
export without touching the note. The button beside a field opens the list of the families Shale found, on your computer
and in the vault's `fonts/` folder; what you type narrows the list, and any name you type or a path to a font file in the
vault (`fonts/Garamond.otf`) is a value too. An empty field is no value: the font then comes from the template set, from the
vault's setting (Settings → Vault → Fonts of the exports, see [[Settings reference]]) or is the default, which the
field's grey hint names.

Under the fields the dialog says which font each part will get and where it was found, and, in red, why a font cannot
be used (it is not there, it is not a font, its licence forbids embedding it). The export is never refused for a font: it
uses the next one and the PDF says so. The dialog looks the installed fonts up in the background ("Looking up
fonts…"), so it opens at once; an export that needs an installed font waits for that, a few seconds at most.

# Print properties of a note

A note can say how it is printed, in its properties (front matter, see [[Notes and links]]). The export dialog opens with the note's
paper, margins, text size, title and contents already filled in, and you can still change them there; the keys that
the dialog has no box for (the line and paragraph spacing, the alignment and the heading colour) are read from the note
when you export. `shale export pdf <note.md>` makes the PDF with what the dialog starts with. Every key is optional, and a value Shale cannot read is ignored, so the default stays. Any note can carry these keys; a Word file imported with
[[Import]] gets them from the document's page setup and styles.

| Key | Values | Default | Effect |
| --- | --- | --- | --- |
| `print-paper` | `A3`, `A4`, `A5`, `Letter`, `Legal`, or `<W>x<H>mm` such as `148x210mm`; a width larger than the height is landscape | `A4` | The paper size, and so its orientation. |
| `print-margins` | four numbers in mm: `top right bottom left` | `20 20 20 20` | The white space around the text. |
| `print-font` | `serif`, `sans`, `mono`, the name of a font family (installed, or in the vault's `fonts/` folder), or a vault path to a font file such as `fonts/Garamond.otf` | `sans` | The body font: `serif` is Liberation Serif (metric-compatible with Times New Roman), `sans` is Ubuntu Light, `mono` is Hack. A family is set with its own bold and italic faces; a face it lacks is imitated, and the export says so. A font that is not found, cannot be read or may not be embedded (its licence) is told as a warning and the next choice is used; the PDF is made anyway. Only the characters the PDF uses are embedded. |
| `print-font-sans` | a family name or a vault path | the body font | The font of headings, the title, the contents and the page numbers. |
| `print-font-mono` | a family name or a vault path | Hack | The font of code. |
| `print-font-size` | the body size in points, such as `12` | `11` | The size of the body text; headings and code keep their proportion to it. |
| `print-line-spacing` | a factor, such as `1.3` | built-in (1.45 of the text size) | The distance between lines; `1.0` is the font's own single line height. |
| `print-paragraph-spacing` | points, such as `8` | the built-in gap | The space after a body paragraph. |
| `print-align` | `left`, `justify` | `left` | Ragged right, or justified text. |
| `print-heading-color` | `#RRGGBB`, such as `#1F4E79` | black | The colour of the headings. |
| `print-heading-weight` | `normal`, `bold` | `bold` | `normal` prints the headings not bold. |
| `print-heading-sizes` | six sizes in points for the levels 1 to 6, such as `"16 13 12 11 11 11"` (each 4 to 72; spaces or commas) | the usual proportions of the body size | The size of each heading level. Fewer or more than six numbers, or one out of range, and the whole value is ignored. |
| `print-title` | `true`, `false` | `true` | Whether the note's name is printed as a title. |
| `print-toc` | `true`, `false` | `true` | Whether a *Contents* page is printed. |
| `print-include-books` | `true`, `false` | `false` | A book's top folder note: print the books of their own inside it as parts (the box "Include the books of their own as parts") and number their notes on the screen as that export does (BOOK-026); the box writes it, you do not have to; `shale export pdf <folder>` reads it too. |
| `print-toc-page-break` | `true`, `false` | `true` | Whether the text starts on a new page after the contents (the box "Page break after the table of contents"). It holds for the LaTeX export, the Word export and a folder book too; a book reads it from its top folder note. |
| `print-break-before` | a heading level, `1` to `6` | none | Every heading up to that level starts a new page: `1` is every `#` heading, `2` every `#` and `##`. The export dialog shows it as the box "Start each # heading on a new page" with the level next to it. |

```
---
print-paper: A5
print-margins: 25 20 25 20
print-font: serif
print-font-size: 12
print-line-spacing: 1.3
print-align: justify
print-heading-color: "#1F4E79"
---
```

**The paper look.** A note with any of these keys is printed like a document on paper, not in the app's colours: the bullets and
numbers of lists are in the text colour, a quote is indented without a bar, inline code is in the mono font without a dark box, a code block is on a light
grey box with dark text and no syntax colours, and a table looks like Word's: the full text width, thin black rules above it, under the bold header row, between the rows and at the bottom, no vertical lines and no fill. The export dialog's "From the note" line says "paper look" when it is on, and names the heading weight and sizes the note sets. A note without any of the keys
prints as before. A key that Shale does not know (a typo such as `print-colour`) does not count. The LaTeX export has its own styling and ignores this.

The properties apply to the export of a single note; a book ([[PDF#A folder as one PDF]]) uses the dialog's choices for all its notes.

# Aligned paragraphs

A paragraph or heading between a line `<div align="center">` and a line `</div>` is **centred**; with
`align="right"` it is flush right and with `align="justify"` it is justified (`align="left"` is read too).
This is the HTML Obsidian understands, so a note reads the same there. Put a blank line next to each of the two
lines, as in

```
<div align="center">

## A centred heading

Some centred text.

</div>
```

and one wrapper may hold several paragraphs and headings. The reading view, the PDF and the LaTeX export
(`center` and `flushright`; slides and posters have their own layout and leave it out) show it so; in the editor the two
lines are dimmed. A heading in a wrapper is still in the outline and the contents. An opening line without
a `</div>` after it is plain text, and so is a wrapper in a code block or the properties. Lists, quotes, tables and
pictures in a wrapper stay as they are.

The toolbar buttons **Align left**, **Centre the paragraph** and **Align the paragraph right** (see [[Editor]]) do it
for the paragraphs under the cursor or the selection: centre and right wrap them, another button changes the
wrapper, the same button again or left takes it off. A Word document gets a wrapper for every paragraph and heading
that is not aligned like its body text (see [[Import]]).

# Page breaks

A line of its own with `<div style="page-break-after: always;"></div>` is a **page break**: the PDF
goes on at the top of a new page there. This is the line Obsidian writes, and an imported Word
document gets one wherever Word had a page break (`page-break-before: always`, `break-after: page`
and `break-before: page` are read the same). It is no page break inside a code block or the
properties. The toolbar button **Page break** (Alt+J, see [[Editor]]) puts the line in after the line the cursor
is in. In the editor with the Markdown preview on, and in the reading view, the line is drawn as a thin dashed rule with the
label "Page break"; the line with the cursor shows the HTML. A page break at the top of a page, or at the end of the note,
adds no empty page. The LaTeX export writes `\newpage`.

The property `print-break-before` and the box "Start each # heading on a new page" in the export dialog do the same
before the headings: with `1` every `#` heading starts a new page, but the first thing of the first page does not
move. It is the same for the LaTeX export of an article or a book (slides, letters and posters have their own pages).

# A folder as one PDF

A folder of the vault, up to the vault itself, is exported as **one PDF**, a book: right-click the
folder in the file list (or the empty space under the tree, for the whole vault) and choose
**Export to PDF…**. The PDF has a title page, one **Contents** page, and every note one after the other,
each on a new page, with a running header (the chapter's title, small and grey, top right) from the
first chapter on. The paper, margins, text size, embeds, plain tables and page numbers of the dialog apply
to the whole book, **Include images from the web** too (a failed download is a link with its alt text and one warning, as for a note); **Title page**, **Table of contents**, **Page break after the table of contents** (the introduction starts a new page after the
contents) and **Each note on a new page** are boxes of the
dialog, and the folded **Reading order** shows the tree as it will be printed (the notes left out are
greyed), so you can check it before you export. You can change that order right there: drag a line by its
handle at its left onto another line of the same folder, or select a line and press **Alt+Up** or **Alt+Down**. A
part moves with its chapters, a note that is left out can be moved too, and the numbers and the export follow
at once. **Save as the folder's order** writes the new order into the `order:` property of the folder's
note (a folder without a folder note gets one, named like the folder, with only `order:`), **Reset** goes back
to the saved one. The dialog also says when something is wrong with the book's properties: a note that has
`order:`, `latex-template:`, a title page's `subtitle:` and the like but is not its folder's note, so a PDF of the whole folder would not read them (the note's own export still uses its template and title page; the button **Make
it the folder's note** adds `folder-note: true`), or a `bibliography:` that names a file the vault does not
have (it lists the `.bib` files that are there). The export runs in the background, with **Cancel**.
The dialog can also write the book through a LaTeX template (below). The LaTeX engine is the LaTeX add-on: without it the dialog says so and a button opens its page ([[Add-ons]]).
The default path is `<vault>/exports/<folder name>.pdf`.

Nothing has to be renamed: a folder prints as a book when it follows this convention.

```
Handbook/                     the book: its title is the folder note's `title`, else "Handbook"
  index.md                    the folder note: the introduction, the title page, the reading order
  Getting started.md          chapter 1 (index.md links it first)
  Writing/                    part 2, a folder
    Writing.md                its folder note (named like the folder)
    Lists.md                  2.1
    Tables.md                 2.2
  Appendix.md                 3 (not linked: after the linked ones, by name)
  Draft.md                    `export: false`: left out
  z_media/                    no notes: not a part (pictures come in through embeds)
```

- **Chapters are notes.** Every note of the folder and its subfolders is a chapter, except one with
  `export: false` in its properties, or one that Shale cannot read (damaged text): it is left out, and the warnings name it
  with the reason. Exporting such a note alone is an error that names it, and a note that embeds it shows "Note “X” could
  not be read" in its place. If the folder's own note cannot be read, the export stops and says so. Pictures, drawings, PDFs, sounds and videos are no chapters: they are
  printed where a note embeds them. Folders that start with `.` or `_`, the folders `exports` and `templates`
  of the vault and folders without a chapter are left out.
- **The folder note** introduces a folder: `index.md`, else `README.md`, else the note named like the
  folder, else the one note whose properties say `folder-note: true`. Its text is printed first in the
  folder's part, under the part's heading. The top folder's note also gives the title page its `title`,
  `subtitle`, `author` and `date`, and a picture above the title: `logo: z_media/logo.png` (a path in
  the vault, a file name or `![[logo.png]]`; PNG, JPEG, WebP, BMP or GIF, drawn 3.5 cm high and centred;
  a picture that is missing or unreadable is left out). This guide's title page shows Shale's logo that
  way. The LaTeX templates take their logo from the template set instead.
- **The reading order** is, in a folder: the notes and folders its folder note names in `order:` (a list
  of names without `.md`), else the ones its links point to, in the order of their first link (a link
  to a subfolder's folder note stands for the subfolder), then all others by name, numbers by value (`2 Lists`
  before `10 Tables`), notes and folders mixed. A note is printed once.
- **Titles and numbers.** A chapter is called by its `title:` property, else by its title line (the file
  name without a `YYMMDD_` date prefix). Parts and chapters are numbered by their place (`2`, `2.1`),
  the headings of a note continue its chapter's number (`2.1.1`), under the setting
  **Number headings** (see [[Notes and links]]); a note's own `numbered-headings:` does not change the book.
  A `#` heading at the start of a note that says the chapter's title is not printed a second time.
- **A book inside a book.** A subfolder whose folder note has `bibliography:`, `thesis-part:` or `latex-template:` is a book of its own
  (a thesis in a guide, for example). Exporting the folder around it leaves it out, greyed in the **Reading order** as "a book
  of its own, left out", so its citations and its bibliography stay out of the other book. The box **Include the books of
  their own as parts** prints it as a part instead, with its own front matter first, its appendix last and its own
  bibliography after the part (the built-in PDF and the LaTeX export). A label or a citation key inside the part links to the part's own place, and the same label in two books is two labels. The box remembers itself: when you change it, Shale writes `print-include-books: true` into the enclosing book's folder note (and takes the line away again when the box is off), so the numbers on the screen are always those of the next export. If that note cannot be saved, nothing changes and a message says why. `export: false` on a folder note is not
  this: it only hides that note's own text. A book whose top note has no `bibliography:`, in a vault with no default in Settings, uses the only `.bib` file of its folder, and the dialog says
  so.
- **Links between chapters** are links in the PDF: a wiki link to a note of the book (`[[Tables]]`,
  `[[Tables#Grid]]`) jumps to its page; a link to a note outside the book is its text. The contents and
  the bookmarks of your PDF reader nest parts, chapters and headings.

## A folder through a LaTeX template

The dialog of a folder has the same **Engine** choice as a note's: with **LaTeX template** the folder is
written as one LaTeX document of a template kind (see below for the templates and their setup), for a
thesis or a report kept as a folder of notes. Only kinds that hold a whole text can be chosen: the
publication, report and exercise (articles), the thesis and the PhD thesis (books); slides, letters and
posters are greyed, because they take a single note. The reading order, the folder notes and the titles are
the ones above.

- In a **thesis** each subfolder of the top folder is a `\part`, a folder inside it a `\chapter`, and the notes
  are chapters (one level below their folder); a note directly in the top folder is a chapter too, so a folder
  without subfolders is a thesis of chapters. The headings of a note go below its chapter.
- In an **article** kind the same starts at sections: a subfolder is a `\section`, its notes are
  subsections, and a note directly in the top folder is a section.
- A folder note's text is printed right after its part's heading, the top folder note's text before the
  first chapter; their headings are not numbered and not in the contents.
- The fields (title, subtitle, author, date, reviewers, …) start with the top folder note's properties, as
  a note's start with its own; the title is else the book's title.
- Links between the notes of the book go to the chapter or heading in the PDF; links to notes outside the
  book are their text. LaTeX numbers the parts, chapters and headings (under **Number headings**), makes the
  contents, the running heads and the bookmarks.
- Pictures with the same name in different folders stay two pictures.
- **The note of a book is the book.** When the folder note of a subfolder makes its folder a book of its own (it has
  `bibliography:`, `thesis-part:` or `latex-template:`, see "A book inside a book" above), **Export to PDF…** of that
  note exports the book, the same as **Export to PDF…** of the folder: the dialog says "the book “…” with 3 chapters",
  shows the **Reading order**, and has a box **Only this note**. Tick it for the note alone, which is only its title page
  and the text of the note itself; clear it to get the book again. A note in the top folder of the vault is no such note:
  it is always exported alone. (The command line, `export pdf <note>`, always exports the note it is given.)
- **A chapter on its own has its book's title page.** Export a single note of a book of its own through a template and the
  dialog starts from the book's folder note: the template of its `latex-template:` and every field of the kind that the
  note does not have itself (title, subtitle, author, reviewers, department, …), each marked **from the book “…”**
  beside the box. The note's own properties win, and a value you type is yours. The PDF is the chapter alone under the
  book's title page.

This guide is such a book (its thesis sample is a book of its own and is not in it): "Start here" is its folder note, and `scripts/userguide-pdf.sh` makes its PDF
(every release has it as `shale-userguide-<version>.pdf`).
On the command line, `shale export pdf <folder> -o <file.pdf>` writes the book of a folder without opening
a window (A4, title page, contents, each note on a new page; headings numbered as your setting says, and the folder note's
`print-toc-page-break` and `print-include-books` are followed), and `shale export pdf <note.md> -o <file.pdf>`
writes one note; it ends with 0, or with 1 and the reason on stderr (all commands: [[Command line]]). On Windows the
`shale.com` next to `shale.exe` makes `cmd.exe` wait for it, so the exit code is right.

# A board as one PDF

A board ([[Boards]]) exports as its own kind of book: the board on landscape pages, then the notes of its cards
(see [[Boards#Export as a PDF]]). It has the dialog of a folder's book; the board pages follow the paper of the dialog,
always landscape. The dialog has the **Engine** choice too: with **LaTeX template** the board and the notes are
written through a template kind of the article or book family (see [[Boards#Export as a PDF]]).

# Read

A PDF embedded with `![[Paper.pdf]]` is drawn inside the editor and the reading view (up to 50
pages, rendered in the background). PDFs dropped on the window go through [[Import]]; see
[[Notes and links]] for embeds.

#userguide #pdf

# Export with your university's LaTeX template: the guided setup

Besides the built-in export, a note (or a folder, above) can be exported through a **LaTeX template**, for example the
corporate design of the TU Darmstadt. You do not have to know what TeX is: **Settings → Add-ons → LaTeX → Set up
LaTeX export…** takes you through it in five steps, and it opens by itself the first time you choose
**LaTeX template** in the export dialog of a vault where something is still missing (and from the
**Set up…** button next to each hint of that dialog: no TeX, no templates, no logo). Each step says in
plain words what it is for, shows a green tick when it is done already, and **Next** passes it; **Back**
goes a step back and **Cancel** leaves, with the export dialog or Settings back where you were.

What it costs: the built-in export needs nothing. The LaTeX export needs a program called TeX, and if
your computer has none that is new enough, Shale installs its own in a folder of its own: **about
100 MB to download and 330 MB on disk**, shown before anything is downloaded. You can remove it again in
Settings → Add-ons → LaTeX.

![[setup-tex.webp]]

1. **TeX.** If a usable TeX is found, the step says "Found: … ✓" and you go on. If not, it says so in a
   sentence and offers **Install (about 100 MB download, 330 MB on disk)**; only that button downloads
   anything. A bar shows the progress, **Cancel** stops it and removes what was downloaded. On
   Linux and macOS the installer needs `perl`; a computer without it is told so in words before anything is
   downloaded.
2. **Templates.** Every entry of the template catalogue (it comes with the LaTeX add-on: without that add-on installed and
   switched on the list is empty and says so) is a choice, with a line about what it is, where it
   comes from and its licence: **TU Darmstadt (tuda-ci)** is the recommended one (the version Shale was
   tested with, its checksum is checked), then the Hochschule Hannover (thesis and slides), the
   FH Hagenberg, DHBW Mannheim, kaobook, the Universität Stuttgart, TU Dortmund, TU Dresden and the MIT thesis.
   **A thesis outside the TU Darmstadt (KOMA-Script)** is Shale's own set for a thesis (nothing is downloaded, no logo is needed).
   The templates of the others are downloaded when you import, at the version Shale tested. **The newest version from CTAN**, **From a file or a folder**
   and **From a GitHub repository** are there for the others. A set that is in the vault already is
   offered first (**Use this set**). Importing shows its progress and can be cancelled.

   ![[setup-templates.webp]]

3. **Logo.** The templates put the university's logo on the title page, and the logo may not be shipped
   with Shale or with the templates: members of the TU Darmstadt get it from the page of the university
   library about LaTeX (the same page the tuda-ci README names, linked in the step with **Open that
   page**) in the university network. Give it to Shale by **dragging the file onto the window** (a PDF or
   a PNG), or type or paste where it is. **Later** skips the step: exports then carry a grey
   placeholder and are not CI-conformant, and you can add the logo any time in Settings → Add-ons → LaTeX.

   Below it is an optional second field, **Department logo**: if your department or institution (the
   HRZ, a faculty, …) has a logo of its own, give it the same way (**Use this department logo**). A file
   dropped on this step is the university's logo while that is still missing, and the department logo
   after that; a message says which. See "The department logo" below.

   ![[setup-logo.webp]]

   ![[setup-logo-drop.webm]]

4. **Your details.** The **accent colour** (asked only for a set whose templates use one; the colours of the templates as swatches with their codes,
   `0a` to `11d`), the **language** of your documents (German, English, French, Spanish, Italian or Dutch), your **department** and,
   if you like, your **name**. They are written to the set's `settings.toml` and are kept when the set is
   updated (a field that you did not touch in this step keeps what `settings.toml` holds, also when you edited the file by hand meanwhile); the department and the name fill the fields of that name in the export dialog when a note
   gives none.

   ![[setup-details.webp]]

5. **Test page.** Shale makes a small PDF from a sample note with your templates and your details
   and opens it. When it works the step says **All set. Export a note with its ⋯ menu → Export to PDF… →
   Engine: LaTeX template.**

   ![[setup-test-done.webp]]

   When it does not, it shows what went
   wrong in words, **Run again** tries once more and **Save the .tex** writes the document into the vault's
   `exports` folder, to look at it or to ask someone.

   ![[setup-test-failed.webp]]

The files you drop on the window while the setup is open belong to it: on the logo step a PDF or PNG
becomes the university's logo (the department logo once that is there), on the templates step a `.zip`, a `.tar.gz` or a folder is imported as the templates; they
are never imported into the vault as notes. The same works in Settings → Add-ons → LaTeX: a dropped archive or
folder is imported, a dropped PDF or PNG becomes the logo of the only set that has a logo slot (or of the
set whose **Choose logo…** or **Choose department logo…** is open, for that logo).

The setup opens by itself only once per vault (finishing or cancelling it both count); run it again from
Settings → Add-ons → LaTeX whenever you like. The steps are the buttons of Settings → Add-ons → LaTeX (below), put in order.

# LaTeX export: the TeX it needs

A note can also be exported through LaTeX templates (the first ones are the TU Darmstadt classes
`tuda-ci`; they are imported into your vault, and the export dialog uses them: see "LaTeX export:
a note through a template" below). That needs **LuaLaTeX** and **biber**. **Settings → Add-ons → LaTeX** sets up
the TeX and checks it:

![[settings-latex.webp]]

- **Which TeX is used.** Shale looks for a `lualatex` on your computer (in `PATH`): it is accepted
  when its LaTeX kernel is from 2022-06-01 or newer (the templates need that) and `biber` is next
  to it. Shale also looks for the TeX Live it installed itself (below). The page says which one is
  used and why the other one is not, for example "the TeX of this computer misses roboto,
  xcharter; use the managed one". **Check again** looks again, for example after you installed a
  TeX Live; looking happens in the background and never stops the window.
- **Citations and references.** A document that cites works from a `.bib` file or refers to its own
  sections and figures is compiled in several passes: LuaLaTeX, then biber (only when there are
  citations), then LuaLaTeX again until the numbers and references no longer change, at most four
  LuaLaTeX runs. A citation key that is not in the `.bib` file is a warning of the export. When biber
  cannot be started, the PDF is made without a bibliography and the export says so; when biber fails
  on the file, the error names its log.
- **TeX to use** (`tex.engine`, see [[Settings reference]]): *Automatic* takes the TeX Live that
  Shale installed if there is one, else the one of your computer if it is complete;
  the other two choices force one of them.
- **Test** compiles a small document with the fonts the templates use and a bibliography, and
  shows the result, or, when it fails, the readable problems ("package x is missing", `file:line`
  and the message of an error) and the end of the log. The first LuaLaTeX run builds a font cache
  and takes longer; the page says so.
- **Install TeX Live…** installs a TeX Live of Shale's own, with only the packages the export
  needs. Before anything is downloaded, the page tells you the sizes (**about 100 MB to download and
  330 MB on disk**), where it comes from and the folder it goes to
  (`<data folder>/shale/texlive`, on Linux `~/.local/share/shale/texlive`), and only
  **Download and install** starts it; **Not now** changes nothing. A bar shows the progress with the
  package being installed, and **Cancel** stops it and removes what was downloaded so far.
  The folder is built under another name and renamed when it is complete, so a half-finished install is never
  used. It takes a few minutes. On Linux and macOS the installer needs `perl`; if there is none, the
  page says "install perl first" (for example `sudo apt install perl`) before downloading anything.
- **Update** brings Shale's TeX Live and its packages up to date (`tlmgr update --self --all`), and
  then installs the packages Shale needs that your TeX Live lacks.
- **The managed TeX Live misses: …** appears (in red, with an **Install** button) when the TeX Live
  Shale installed earlier lacks a package that a later version of Shale needs, for example
  `geometry` for the landscape pages of a board. **Install** runs `tlmgr install` for exactly those
  packages, with a progress bar and **Cancel**, and looks for TeX again, so the line disappears. The
  same line and button are in the LaTeX export dialog. A board that needs a missing package cannot
  be exported until it is installed; other documents can. When an export fails because such a
  package is missing, the dialog says so and points to the button. Nothing is downloaded until you
  press it.
  **Remove…** asks first, naming the folder and its size, and deletes that folder and nothing else.
- **Download address** (`tex.repository`) is the TeX Live repository the install and update use;
  the default is CTAN's mirror redirector. Only `https://` addresses are accepted (and `http://` addresses of this computer).
  The redirector sends each request to some mirror near you, so an install or update first asks it
  once which mirror to use and then downloads everything from that one mirror. If that mirror is
  behind your installation (mirrors catch up within a day or two), the update tries another mirror,
  three times at most. If the redirector sends Shale to a mirror that is down, Shale asks it for
  another one, three times at most; only then does the message say that the repository could not
  be reached and that trying again may help. An address of your own (a local mirror) is tried once.
  On Linux and macOS the TeX installer has no network of its own: its downloads go through the
  connection helper of the run ([[Connection security and keys]]), which reaches that one mirror and
  nothing else: a mirror that sends a file on to another server fails with an error (a redirect on
  the same server works).
  On Windows the installer downloads by itself.
- After an install or update Shale builds TeX's font list once and compiles the test document. If
  that fails because a font cannot be loaded (a mirror that handed out a package incompletely),
  Shale installs the font packages again from another mirror and tries once more. The message that
  ends the install or update names the mirror (or mirrors) the files came from. If the test document
  still does not compile, the message says so and names the mirror; TeX Live is installed anyway,
  and **Install TeX Live…** again, after **Remove…**, starts afresh from another mirror. A compile
  that stops at a font that cannot be loaded says in a line that the fonts or the font list of the TeX
  look incomplete.

Shale runs the programs without a shell, in a temporary folder that is removed afterwards, with
each run limited to two minutes; a document cannot start programs (`\write18` is off) and cannot
write outside its folder.

A template or a bibliography can carry code that TeX runs, so the programs are kept in a small space. They work
on a copy of TeX's font cache (the cache itself is only built by the check and the install above), and biber is not
given a bibliography from the web or from outside the template and bibliography folders (the export says so and
stops). **On Linux** (kernel 5.13 or newer, with Landlock) the kernel also keeps them to TeX's own folders, the
system's folders, the template folders and your fonts folders for reading, to their temporary folder for writing, and
away from the network (kernel 6.7 or newer); a template that reads a file elsewhere, for example a font in another
folder, then fails with a "cannot find file" message: put such fonts in `~/.local/share/fonts` or the template's folder.
The programs also get no network of their own to reach (not even UDP) where the system lets them. **On macOS** the system's `sandbox-exec` keeps them to the same folders and away from the network. **On Windows** a LaTeX compile whose work folder is a temporary folder runs at a low integrity level, which keeps it from writing outside that folder but not from reading your files or using the network (it reads the whole TeX tree, which an AppContainer cannot be given), and every other TeX program, including the install of the managed TeX tree, is not sandboxed; the same holds on a Linux kernel without Landlock or a Mac without `sandbox-exec`. The export then adds a warning, "The compile runs without a sandbox on this system", and you should compile only templates and documents you trust.

# LaTeX export: template sets

The templates a LaTeX export is made with are not part of TeX Live and not part of Shale: they are
**template sets in your vault**, in the folder `templates/tex/<set>/`. A vault therefore carries
the exact class files its documents were written for; they are synced and backed up with your
notes, and an update of TeX Live cannot change a document. TeX Live supplies only the engine and
the generic packages. A set looks like this:

```
templates/tex/tuda/
  set.toml            what the set is: name, version, where it came from and when
  settings.toml       your choices: accent colour, language, department, logo, department logo (kept when you update)
  tex/                the class and package files (tudapub.cls, tudabeamer.cls, ...)
  kinds/pub.toml      one file per document kind (publication, thesis, slides, letter, ...)
  starters/           optional: a starter note per kind (thesis.md) and the files it names (refs.bib), see "A new document from a template"
  logo/               the logos you supply: tuda_logo.pdf and department_logo.png (kept when you update)
  README.md           a note for people browsing the vault
```

**Settings → Add-ons → LaTeX → Template sets** lists the sets of the open vault with their name, version,
source, number of document kinds and the state of the logo (and "department logo: department_logo.png"
when there is one), and has these buttons:

- The **Template catalogue** comes with the LaTeX add-on (the list is empty and says so while the add-on is not installed or
  not switched on) and has an **Import …** button for every entry, one-click sets whose files
  Shale fetches at a fixed version (a commit) when you press it, and never ships: the Hochschule
  Hannover (**Abschlussarbeit** and **Folien**, in the colour and with the logo of your faculty), the FH
  Oberösterreich in Hagenberg, DHBW Mannheim (iodhbwm), kaobook, the Universität Stuttgart (cover and
  dissertation), TU Dortmund (tudothesis), TU Dresden (TUD-Script) and the MIT thesis. Each entry says what it
  is and its licence. If its templates need TeX Live packages that Shale's own TeX Live does not have, the
  notice of the import names them and **Install its TeX packages** on the set installs them. A field that
  a template cannot do without (the degree programme of a Hagenberg thesis, the faculty of an HsH one, …) is marked
  required in the export dialog; every other field may stay empty, and then its line is left out of the title
  page. The first entry:
  **Import TU Darmstadt (tuda-ci)** imports the corporate design of the TU Darmstadt
  ([tuda-ci](https://github.com/tudace/tuda_latex_templates), 11 kinds: publication, report,
  exercise sheet, thesis, doctoral thesis, slides, letter, poster, scientific poster, leaflet and
  announcement). It downloads the version Shale was tested with (4.06, a fixed commit whose
  checksum is checked: a different file is refused). Shale downloads it, and then the **LaTeX** add-on
  (Settings → Add-ons) builds the set in its sandbox, without a network connection: it reads the archive,
  makes the class files with docstrip using your TeX, and lays the files out. Shale checks what the add-on
  made and puts the finished set into the vault in one step. Every entry is imported the same way (and
  **Update set** fetches the same entry again). A progress bar shows where it is, and
  **Cancel** stops it; a cancelled or failed import leaves the vault as it was. Without the LaTeX add-on
  (not installed or switched off) these imports are not possible; Shale's own thesis set below needs no add-on.
- **Import thesis templates (KOMA-Script)** imports Shale's own set "Thesis (KOMA-Script)" for people
  outside the TU Darmstadt: two kinds, **Thesis (book)** (`scrbook`) and **Thesis (report)** (`scrreprt`),
  made with the KOMA-Script classes that every TeX Live has. Nothing is downloaded (the files are part of
  Shale) and the set needs no logo; see "The thesis set" below. **Update set** writes the files of Shale's
  version again.
- **Newest TU Darmstadt templates from CTAN** does the same with whatever version CTAN has today. It
  is not pinned and has no checksum, and the kinds were tested with 4.06 only; the page says so.
  CTAN hands the download to one of its mirrors; when that mirror is down or sends a broken file,
  Shale tries two other mirrors before it gives up, and the error names the mirrors it tried.
- **Import from GitHub…** takes a repository address (`https://github.com/owner/repository`) and
  optionally a branch, tag or commit. **Import from file or folder…** takes the path of a `.zip` or
  `.tar.gz` file or of a folder. Shale does not know the document kinds of such a set: it imports the
  files and says so; the kinds must be added by hand (see below). Archives are read by the LaTeX add-on
  in its sandbox, and anything that could write outside the set's folder (`..`, absolute paths, links)
  refuses the whole archive, as does an archive that would unpack to far more than its own size.
- **Update set** imports the set again from where it came from. The old folder of the set is
  moved to the vault's `.trash` (so changes you made by hand to a class or a kind are not lost),
  the new files are put in place, and your `settings.toml` and your logos are kept.
- **Choose department logo…** and **Remove department logo** are for the optional logo of your department
  (see "The department logo").
- **Test page** compiles a small document of the set's publication kind (`pub`; else its first article
  kind, or for the thesis set its book kind) with your TeX and opens the PDF, or shows the readable errors ("package x is missing", `file:line` and the message)
  and the end of the log.
- **Remove set…** asks first and then moves the set to the vault's `.trash` (never a hard delete);
  "Restore last deleted" in the file list puts it back.

## The thesis set

The set "Thesis (KOMA-Script)" is for a thesis at any university. It is a folder of your vault,
`templates/tex/thesis/`, like the TU Darmstadt set, and has two document kinds:

- **Thesis (book)** (`scrbook`) for a long thesis and **Thesis (report)** (`scrreprt`) for a shorter one.
  Both have a title page, front matter with roman page numbers (the abstract, the declaration and the
  preface of "A thesis through LaTeX" below), the chapters from page 1, and an appendix whose chapters
  are lettered A, B, …. The fields are the **title**, **subtitle**, **author**, **supervisor**,
  **institution** and **date** (empty: today), filled from the properties of the same names (see "How the
  note becomes the document"). The contents list the lists of figures and tables, the abbreviations and
  the glossary too.
- A document gets the settings of the set: the language (`en`, `de`, `fr`, `es`, `it` or `nl`, for the words "Chapter" and
  "Kapitel", the quotation marks and the hyphenation), the citation style, **the caption above a table
  and below a figure** (change `table_caption` and `figure_caption` to `above` or `below` when your
  institute asks for all captions on one side, see "Your choices"), and the fonts XCharter and Roboto
  (empty `font` and `font_sans` are the Latin Modern of KOMA-Script). A note's own
  `print-font` properties win over the set's.

Both come with every TeX Live: nothing has to be installed beyond the TeX of Shale. The guided setup
offers the set on its templates step (**A thesis outside the TU Darmstadt (KOMA-Script)**) and the export
dialog lists it under **Template set**.

![[export-dialog-thesis-set.webp]]

## The logo

The logo of the university, `tuda_logo.pdf`, may not be redistributed, so Shale does not ship it:
members of the TU Darmstadt get it from the page of the university library about LaTeX
(<https://www.ulb.tu-darmstadt.de/finden_nutzen/medien_nutzen/dokumente_erstellen/latex/index.de.jsp>,
as the README of tuda-ci says; in the university network the file is also at
<https://download.hrz.tu-darmstadt.de/protected/ULB/tuda_logo.pdf>). **Choose logo…** takes the path of
the PDF (or a PNG) and copies it into the set's `logo/` folder under the name the classes look for;
a PDF or PNG dropped on the window while **Choose logo…** is open (or while the guided setup is on its
logo step) does the same; you can also put `tuda_logo.pdf` there yourself. Until a logo is there, the set's status says
**logo missing: exports are not CI-conformant** and every compile uses a grey placeholder bar, so
slides, letters and posters still compile; the placeholder lives only in the temporary folder of the
compile, never in your vault. Documents with the placeholder must not be used as official documents.

## The department logo

Departments and institutions have a logo of their own, which documents show together with the
university's. Every set has an optional second slot for it, `logo/department_logo.pdf` or `.png`.
**Choose department logo…** (Settings → Add-ons → LaTeX → Template sets) takes the path of a PDF or PNG of at most
5 MB and copies it there (a PDF or PNG dropped on the window while its form is open does the same, and so
does the second field of the logo step of the guided setup); a logo that was there goes to the vault's
trash. **Remove department logo** moves it to the trash and clears the setting. The set's status says
**department logo: department_logo.png** when there is one; an empty slot is no warning and gets no placeholder.
Like the university's logo it is not redistributable by Shale, so it is yours to supply.

The placement follows the TU Darmstadt rule for a second logo (the HRZ's "Howto – HRZ-Logo"): **below**
the TU logo, right-aligned with it, as high as the TU logo (the clear space is part of the logo files),
about 5 mm apart. Where the class puts it:

| Kind | The department logo |
|---|---|
| publication, report, thesis, doctoral thesis, leaflet | in the title box under the TU logo |
| letter | in the letter head, under the TU logo, on the first page |
| poster | in the title's info box under the TU logo |
| scientific poster | as the class's title graphic, under the TU logo |
| slides | as the class's sublogo, under the TU logo on every slide |
| exercise sheet, announcement | not shown: the class has no room for a second logo under the TU logo |

In the export dialog a **Department logo** box appears when the set has a department logo: it is on by
default and greyed out (off) for a kind that does not show it. The test page of the set shows it too.

## Plain templates and their images

A template does not need a class or package: a folder, a zip or a GitHub repository with only `.tex` files
and their logos is imported as a template set too. Shale copies every picture a `\includegraphics{…}` in
those files names (a PDF, PNG, JPG or EPS, with or without its extension, and in the folders of a
`\graphicspath`) next to the files, so the logos on a title page are found. A name that leaves the
template's folder (`..`, an absolute path) is not followed. Such a set has no document kinds yet: add one in
the folder `kinds` of the set (see its `README.md`); **Test page** then compiles the first kind it has. **Update set** of
a set that came from a file or folder imports it from there again, and says so when that file or folder is gone.

## Your choices: `settings.toml`

Each set has its own `settings.toml`, which a re-import keeps:

| Key | Meaning |
|---|---|
| `accent` | the accent colour of the templates; for tuda-ci `0a` to `0d` and `1a` to `11d` (default `9c`) |
| `language` | `en`, `de`, `fr`, `es`, `it` or `nl`: the language of the documents (class option and babel; the captions and cross-reference names of a thesis exist in German and English, the other languages use the English ones) |
| `date` | text that fills the `date` field of a template when the note and the dialog give none (for example `Winter 2026`); empty: the class prints today's date |
| `department` | used for the `department` field of a kind when a note and the dialog give none |
| `author` | used for the `author` field of a kind when a note and the dialog give none |
| `logo` | the logo file in `logo/`, set by **Choose logo…** |
| `department_logo` | the department logo file in `logo/` (`department_logo.pdf` or `.png`), set by **Choose department logo…** |
| `citation_style` | `numeric`, `authoryear`, `alphabetic`, `ieee` or `apa`: the citation style of a thesis when the dialog and the note name none (see "A thesis through LaTeX" below); empty: `authoryear` |
| `table_caption`, `figure_caption` | `above` or `below`: where the caption of tables and of figures stands when the note says nothing; empty: tables above, figures below. A kind's file can have the same keys and then wins over the set |
| `font`, `font_sans`, `font_mono` | the fonts of the set for the text, the template's sans and the code: a font family name or a vault path to a font file (see "Fonts of the LaTeX export" below); used when a note names none and before the vault's settings; left out of the file while empty. The KOMA-Script set has `font = "XCharter"` and `font_sans = "Roboto"` |

## Fonts of the LaTeX export

A template brings its own fonts (the TU Darmstadt classes Roboto and XCharter). If your university, a
publisher or you require another typeface, name it in the note's properties and the export uses it
instead of the template's:

| Key | What it sets |
| --- | --- |
| `print-font` | the text (the template's main font) |
| `print-font-sans` | the template's sans: headings, the title, page numbers |
| `print-font-mono` | code |

```
---
print-font: Libertinus Serif
print-font-mono: fonts/Hack-Regular.ttf
---
```

A value is a font **family name** or a **vault path** to one font file (`fonts/Garamond.otf`, or a link
`[[Garamond.otf]]`). The words `sans`, `serif` and `mono` are the fonts of the built-in export; the LaTeX
export ignores them and keeps the template's font. The same three keys can be set once for a template set
(`font`, `font_sans`, `font_mono` in its `settings.toml`, above) or for the whole vault
(`print_font`, `print_font_sans`, `print_font_mono` in `.shale/settings.json`); the note wins over the set,
and the set over the vault, each of the three on its own. A folder exported as a book has **one font**: the
top folder note's (or the set's and the vault's); a chapter note's own `print-font*` is ignored, and the
export says so.

Where the font comes from, in this order: a file in the vault's `fonts/` folder (`.ttf`, `.otf`, `.ttc`; a
set's own `templates/tex/<set>/fonts/` after it), a font installed on your computer, then a font of the TeX
Live that is used. A font file of the vault travels with the export, so the vault stays reproducible on
another computer; put its licence file beside it. A family gives its regular, bold, italic and bold italic
faces; a font named by its path gives only that one face. A font whose licence (the embedding flags of the
file) forbids embedding is not used, with a warning.

A font that TeX cannot find is not a failed export: the export says "the font … was not found by TeX; the
template's font is used" and the PDF is made with the template's font (the document is compiled once more
without it, which costs one more run). The emoji of a note are still drawn with their own font, whatever font
you choose.

## Adding or changing a document kind: `kinds/<kind>.toml`

A kind says which LaTeX class a note is written to and which properties of the note go where. Shale
ships these files for tuda-ci and copies them into the vault; you can edit them, and for a set Shale
does not know you write them yourself (the README of the set has an example):

| Key | Meaning |
|---|---|
| `name`, `description` | what the export dialog shows |
| `mapping` | how the note becomes the document: `article` (`#` is a `\section`), `book` (`#` is a `\chapter`), `beamer` (`#` a section, `##` a frame), `letter`, `poster` (text without numbers; a class named `…sciposter` gets boxes); see below |
| `class` | the document class, a `<class>.cls` in `tex/` or in TeX Live |
| `before_class` | lines of LaTeX before `\documentclass` (for tuda-ci the PDF/A set-up that some kinds need) |
| `options` | the class options; `{accent}` and `{language}` are filled in from `settings.toml`, and an option whose `{accent}` is empty is left out |
| `preamble` | lines of LaTeX after `\documentclass` (`{language}` and `{lang}` are filled in too) |
| `logo` | `true` when the kind needs the set's logo |
| `department_logo` | lines of LaTeX written after the preamble, only when the set has a department logo and the export dialog's **Department logo** box is on; `{department_logo}` stands for the file's name without extension (`logo/` is searched). Without the key the kind does not show a department logo |
| `columns` | `poster` kinds: the text of the note in this many columns (the poster has 2) |
| `max_words` | about how many words of a note the kind holds (0: no limit): a longer note is marked with a warning sign in the dialog, which says so |
| `max_pages` | the most pages the kind has (0: no limit): a PDF with more gets a warning after the export, and so does a PDF with text outside its pages |
| `[[fields]]` | one table per value: `key` (the property of the note), `label`, `command` (the LaTeX command that gets it, `title` for `\title{…}`) or `komavar` (`\setkomavar{…}` of a letter), `required`, `choices` (the values the template accepts: the new-document dialog offers them as a list; a `default` must be one of them), `default` (LaTeX code used when the note has none) |

A kind that cannot be read is shown in red in the list of sets with the reason.

# Typst export: a note or a folder without TeX

Open the export dialog of a note (**⋯ → Export to PDF…**) or of a folder and choose **Typst** at the top, next to
**Built-in** and **LaTeX template**. Typst is a typesetting program that comes as an **add-on**, the **Typst** add-on
(Settings → Add-ons → Typst): the PDF is made by the add-on, shut in its sandbox, in a few seconds, with no TeX Live to install and
no download. The add-on is **not installed until you choose to**: while it is missing or switched off, the dialog says so under the
engine choice with a button (**Click here to open the install and setup of Typst**, or **Click here to enable Typst**) that opens the
add-on's page, and **Export** stays off for Typst only (the other engines and your note are untouched). A board
and a drawing have no Typst choice.

- **Template**: **Thesis** (a book: the first `#` heading is the title, `##` a chapter, with a title page and
  contents), **Article** (`##` is a section) and **Slides** (every `##` heading is a slide). They are Shale's
  own plain templates; the properties of the note fill them (`title`, `author`, `date`, `language`, as the template
  uses them).
- **Include images from the web** is the same box as in the other exports. **Save as** and **Open the PDF after
  exporting** work as always. The text under the choices lists what Typst does not do.
- What is carried over: headings, lists, tasks, quotes, code, tables with captions, pictures, labelled figures,
  tables and equations with their references (`@fig:id`), footnotes, citations from the note's `.bib` file
  (`bibliography:` in the properties, or the vault's default) and the bibliography, the contents and the lists of
  figures and tables, callouts (with the print colours of their type, as in the LaTeX export), the
  abbreviations and the glossary (`@abbr:key`, `@gls:key` and the markers `list-of-abbreviations` and
  `list-of-glossary`), `<details>` blocks (printed open) and formulas (the common TeX including matrices,
  `cases` and `align` is translated; one that is not is a warning).
- **Fonts**: the **Fonts** row of the dialog and the properties `print-font`, `print-font-sans` and
  `print-font-mono` (also the vault's setting) work as in the built-in export: a family of the vault's `fonts`
  folder or of the system, with its real bold and italic faces, or the words `serif`, `sans`, `mono`. Without
  them the text is set in Libertinus Serif, code in Hack. A font that cannot be used is a warning. A folder as a book has the fonts of its folder note, as in the other engines.
- **Limits**: the paper, margins and text size of the built-in export and the other `print-…` properties are
  not used. Besides the three, **HsH thesis (Typst)** (a thesis of the Hochschule Hannover, in German) is a template of Typst Universe: it is
  downloaded (with the three packages it imports, from packages.typst.org, pinned and checked) only when you press **Install** under the list (or run `shale typst-template install modern-hsh-thesis`, [[Command line]]); its fields are `author`, `subtitle`, `email`, `matriculation`, `supervisor`, `second-supervisor` and `date`; what was
  downloaded is listed as **Typst templates** in Data usage, where you can clear it. For a university's own
  template use **LaTeX template** (below).
- **A folder as a book**: the dialog of a folder shows the **Reading order** as for the other engines and the templates
  **Thesis** and **Article** (slides take a single note). The book is the one the LaTeX export makes: the folder note's
  properties (`title`, `author`, `date`, `bibliography:`) fill the template and its text comes before the first chapter,
  the notes are chapters in the reading order, a subfolder is a part (a heading one level above its chapters), a note with
  `thesis-part: abstract` (or `declaration`, `preface`) is front matter with roman page numbers and no heading number, a note with
  `thesis-part: appendix` is lettered (A, A.1), embedded notes are written out, and **Include images from the web** prints them
  too. Labels (`{#sec:id}`, `@fig:id`) work across the chapters. A folder that is a book of its own (the box **Include the
  books of their own as parts**) is a part whose labels are its own. **What differs from LaTeX**: Typst has one bibliography,
  so the books of their own share the one at the end (a key that two of their `.bib` files define differently is an error that
  names it), and a link `[[Note]]` to another note of the book jumps to its chapter (a link to a note outside the book prints its text). From the command line:
  `shale export pdf Thesis -o thesis.pdf --engine typst`.
- **What the Typst export leaves out, with a warning.** Only pictures of the vault itself are printed (a picture outside the vault, or one reached through a link, is left out), and from the web only those Shale fetched itself (and no PDF or SVG file from outside the vault); a picture over 64 MB is left out too. Only links to `http`, `https`, `mailto`, `tel` and places in the document are links in the PDF: any other address (a `file:` address, a path, `javascript:`) prints its link text. A compile that takes more than 60 seconds is ended with an error, and Cancel ends it too: the add-on is a program of its own, so nothing is left running.
- Typst is an add-on because the compiler is large: Shale without it is about 25 MB smaller. Pictures and fonts you chose are handed to the add-on as links to
  your own files where the system allows it, not as copies; the add-on sees only the files of this one export, no vault, no network and no other program. On Windows
  the add-on runs inside Shale for now, without that confinement; on macOS it is a program of its own in the sandbox, as on Linux. The decisions are in the Typst records (ADR-0053, ADR-0073).

# LaTeX export: a note through a template

![[pdf-export-dialog-latex.webp]]

Open the export dialog of a note (**⋯ → Export to PDF…**) and choose **LaTeX template** at the top, next to
**Built-in**, which stays the default and works as described under "Export" above. A drawing is
always exported with the built-in engine.

- **Template set** and **Kind** list the sets of the vault ([[PDF]], "template sets") and the kinds
  of the set: publication, report, exercise sheet, thesis, doctoral thesis, slides, letter, poster,
  scientific poster, leaflet and announcement for TU Darmstadt; Thesis (book) and Thesis (report) for the
  KOMA-Script set. A vault without a set says so and
  points to Settings → Add-ons → LaTeX → Template sets.
- The **fields** of the kind are text boxes, filled from the note's properties (below); a field
  with a star must have a value. The page size, margins, text size, title and page numbers are not
  in the dialog: the template decides them. **Table of contents** is there for the kinds that have
  one (publication, report, exercise sheet, thesis, doctoral thesis) and greyed out for the others,
  and so is **Page break after the table of contents** (on: the text starts on a new page after the contents);
  the box for embedded pictures stays. **Department logo** appears when the set has one (see "The
  department logo"): on by default, greyed out for a kind that does not show it.
  The boxes **List of figures**, **List of tables**, **List of abbreviations**, **Glossary** and
  **Bibliography** and the choice **Citation
  style** are for the thesis syntax (see "A thesis through LaTeX" below); the bibliography box is on
  when the note, or the vault in Settings, names a `.bib` file.
- A line under the fields says which TeX is used, or **No TeX: install it in Settings → Add-ons → LaTeX**
  (**Export** is off then). A red warning says that the set's logo is missing: the PDF then has a flat grey
  rectangle where the university's logo goes and is not CI-conformant; it says to choose the logo in
  Settings → Add-ons → LaTeX → Template sets → **Choose logo…** (see "The logo"). Next to the hints for a
  missing TeX, missing templates and a missing logo is a **Set up…** button that opens the guided setup
  (above) at that step.
- **Export** writes the note as a LaTeX document and compiles it in the background: the dialog shows
  that it is working and the window stays usable; **Cancel** (or closing the dialog) stops it. The PDF goes
  to the path of the dialog (`<vault>/exports/<name>.pdf` by default). The first export after an
  install is slower: LuaLaTeX builds a font cache.
- When it fails, the dialog stays open and shows what went wrong in words: the file and line of the
  error (`main.tex:21: Undefined control sequence.`), a package that is missing, and the end of the log.
  **Save the .tex** writes `main.tex`, its pictures and a `README.txt` with the command to compile it
  (for your system: the one-line form on Linux and macOS, the cmd and PowerShell forms on Windows)
  into a folder next to the PDF (`<name>-tex`), so you can look at it and run it with your own TeX.
- The fields **author** and **department** start with what you gave in the guided setup (`settings.toml`
  of the set) when the note has none.
- The dialog remembers the engine, set and kind you used last, per vault. A note can name its own
  template with the property `latex-template: tuda/thesis` (the folder of the set, a slash, the
  kind's file name); the dialog then opens on LaTeX with that kind. When the vault has no set or kind
  of that name (or the value has no `/kind`), a red line at the top says what was not found and what the
  dialog uses instead; choosing a set or kind yourself takes it away. The same line appears in the dialog of a folder when the top
  note names a kind a book cannot use (slides, letters and posters take a single note).
- A mark stands before the name of every kind in the list, and before the chosen kind: a **star** means
  the note was made for this kind (its `latex-template`), a **check mark** that the note has what the kind
  needs, a **hollow circle** that the note was made for another kind (hover the kind to see which; you
  can still export with this one), and a **warning sign** that something is missing (the hover says what:
  a field without a value, or headings of the wrong shape), or that the note is too long for a kind of one page (see "Poster, announcement and leaflet" below).
  A placeholder such as `<Title of the work>`, as a new document from a template has it until you fill it in, is **no value**: the field counts as
  missing, and under the fields a red line names every field that still holds a placeholder. It only warns: you can still export, and the
  placeholder is printed as it stands. A book needs a `#` chapter besides a
  first `#` that only repeats the title, so a slides note, which is a title over `##` frames, is not
  a book; slides need `##` frames (or only `#` headings). In the dialog of a folder only the star and the hollow circle show.

## A new document from a template

![[latex-new-document.webp]]

You do not have to write the properties of a template by hand. In the file list, right-click the empty
space below the list (the document goes to the top of the vault) or a folder (the document goes into
it), choose **New note from template**, and in its **LaTeX** group **New LaTeX document…**. (The other
groups of that menu are note templates, see [[Templates]].)

- The dialog lists, for every template set of the vault, its kinds with their descriptions. Choose one.
  A field of the kind that lists its values (the type of a thesis, the month of a degree) has a
  dropdown under the list; it starts on the first value.
- **Create** makes the note in the folder, named after the kind, and opens it. Its properties are
  `latex-template: <set>/<kind>` and **every field of the kind**: the label in angle brackets for you
  to replace (`title: <Title of the work>`), the chosen value for a list, and for the author and the
  department what you gave in the guided setup. Replace the placeholders in the properties (until you do, the export dialog names them and
  the kind is marked with a warning sign; a list of values such as the reviewers has a single `<Reviewers>`: write one name per line instead). Below stand the headings the kind expects: chapters
  (`#`) for a thesis, `##` frames for slides, sections for a paper or a poster. The note is made for
  its kind: the export dialog opens on it with a star.
- A set can ship its own starter notes, `starters/<kind>.md` in the set's folder, written by hand for
  the template (they may use more of its features). The dialog then says so, makes the note from that
  text as it is, and copies the other files of `starters/` (a `refs.bib`, a picture) next to it. A file
  that is in the folder already stays as it is, and Shale says so.
- A vault without a template set says so and has a **Set up…** button for the guided setup.

## A thesis through LaTeX

The thesis syntax of [[Editor]] ("The bibliography of a thesis") is written as the commands a thesis
is usually typeset with, for a publication, report, exercise sheet, thesis or doctoral thesis (the sample thesis of
this guide, [[Writing a thesis]], compiles with the KOMA-Script set and with the TU Darmstadt set):

- **Citations** become `biblatex` commands (`[@key]` `\autocite`, `@key` `\textcite`, a locator and a
  prefix as optional arguments) and the list of references is printed at the end, as a chapter in the
  contents headed "Literaturverzeichnis" or "References", or where the line
  `<!-- shale: bibliography -->` stands. The `.bib` file travels with the document and **biber**
  runs on it. The style is, in this order, the dialog's **Citation style**, the property
  `citation-style:`, the `citation_style` of the set and `authoryear`. A note with citations and no
  bibliography is written as plain text and the export warns; a key the file lacks is text and a warning.
- **Figures and tables** with a label (`![[plot.png|Results]]{#fig:results}`, a table followed by
  `: The caption {#tbl:runs}`) are numbered floats with their caption. Tables have the caption above and
  figures below, unless the properties `table-caption:` and `figure-caption:` (`above` or `below`), the
  `table_caption` and `figure_caption` of the kind or the set say otherwise. Numbers count per chapter
  in a thesis (book class) and continuously in a publication; the property `float-numbering:`
  (`continuous` or `chapter`) of the note, or of a folder's top note, changes that.
- **Equations** with a label (`$$ … $$ {#eq:energy}`) get one number, also when they have several lines.
- **References** (`@fig:results`, `@tbl:runs`, `@eq:energy`, `@sec:method`, several as
  `[@fig:a; @fig:b]`, the number alone as `[-@fig:a]`) are written with the word and the number in the
  language of the note ("Abbildung 3", "Figure 3"; the property `language:`, else the set's language). A
  reference to a label that does not exist stays text, and the export warns.
- **Lists** of figures and tables follow the contents when the boxes are on, or stand where
  `<!-- shale: list-of-figures -->` and `<!-- shale: list-of-tables -->` are.
- **Abbreviations and a glossary** (the blocks and `@abbr:ml`, see [[Editor#The bibliography of a thesis]]): the long form with the short
  one in brackets at the first use, the short form after it. The list of abbreviations and the glossary stand where
  `<!-- shale: list-of-abbreviations -->` and `<!-- shale: list-of-glossary -->` are; in the LaTeX export the boxes
  **List of abbreviations** and **Glossary** print them after the contents when no such line does. The blocks are
  not printed.

A folder with these properties in its top note is one thesis, and its export ([[PDF#A folder as one PDF]], and
the LaTeX export of the folder) is **one document**:

- **Numbers** count in reading order over all the notes: per chapter (`3.1`, `3.2`, the number before the
  title of the chapter, so `2.1.1` for the first figure of the chapter `2.1` of the second part) or
  continuously (`1`, `2`, `3`), as the top note's `float-numbering:` (`chapter` or `continuous`, `chapter` when it
  has none) says. The top note decides the caption positions (`table-caption:`, `figure-caption:`) and the
  language for every chapter; the same properties in a chapter are ignored.
- **References** find their label in any note of the book: `@fig:results` in chapter 1 can name a figure of
  chapter 4 and is written "Figure 4.2" (a link in the PDF).
  The LaTeX export of a book follows the setting **Number headings** (Settings, Editor): with it off the
  chapters have no numbers, so a reference to a chapter or section is written with its **title** (a link), never
  `??`, the figures, tables and equations count on from 1 instead of per chapter (the export says so), and each
  chapter title is the running head of its pages. The headings of the front matter (abstract, declaration) have
  no numbers either way and are referred to by their title.
- **One bibliography** for all the chapters: the top note's `bibliography:` (or the vault's default). A key cited
  in several chapters is one entry, only cited keys are printed, and the numbers of a numeric style follow the
  first citation in the whole book. The list is printed after the last chapter, in the contents, or where a
  note has the line `<!-- shale: bibliography -->`. A chapter that names a `bibliography:` of its own is
  ignored, and the export says so.
- **The export warns** when a label is used in two notes (the first counts), when a reference has no label in
  any note, when a key is not in the bibliography, and names the notes it is about.
- **Front matter and appendix.** A note of the folder with the property `thesis-part:` is not a chapter:
  `abstract`, `declaration` (the "Eidesstattliche Erklärung") and `preface` are **front matter**, `appendix`
  is an **appendix chapter**. The front matter comes before chapter 1 in the order of the notes among
  themselves, with unnumbered titles; in the contents it has an entry. The pages before chapter 1 are
  numbered **i, ii, iii, …** (the title page counts and prints none) and **chapter 1 is page 1** (the
  built-in PDF writes "1 / 120" and the page labels of the PDF say the same, the LaTeX export uses
  `\frontmatter` and `\mainmatter`; in an article kind the abstract is the class's own `abstract` environment).
  The appendix notes come after the last chapter as chapters **A, B, …**, with their figures and tables
  numbered `A.1`, and references to them read "Appendix A" or "Anhang A". Shale writes no wording of its own: the
  heading of a declaration is the note's title and its text is the note's text. The notes of parts (subfolders) keep their place; put the
  front matter and the appendix notes in the folder itself. A single note can do the same with the class of a
  heading: `# Abstract {.abstract}`, `# Declaration {.declaration}`, `# Appendix {.appendix}` (next to a label:
  `{.abstract} {#sec:abstract}`): front matter headings are not numbered and not counted, appendix headings are
  lettered. A book without such notes has the page numbers it had before.

The notes of the folder share the labels and the one bibliography. The packages `biblatex`, `caption` and `cleveref` come with the TeX Live of Shale (and
`biblatex-apa` and `biblatex-ieee` for those two styles); a managed TeX Live installed earlier lists what
it misses with an **Install** button.

## How the note becomes the document

The title is the note's name without a `YYMMDD_` date prefix (or the property `title`); a first
heading `#` that says the same is not printed again. The front matter is never printed; its
properties fill the fields of the kind:

| Kind | Properties (`*` must have a value) |
|---|---|
| Publication, report | `title`* (the note's name), `subtitle`, `author`*, `date` |
| Exercise sheet | `title`*, `subtitle`, `author`*, `term`, `sheet`, `date` |
| Thesis | `title`*, `subtitle`, `author`*, `reviewer`*, `department`* (the class stops without them; the department of the set's settings counts), `institute`, `group`, `submissiondate`, `examdate` |
| Thesis (book), Thesis (report) of the KOMA-Script set | `title`* (the note's name), `subtitle`, `author`*, `supervisor`, `institution`, `date` |
| Doctoral thesis | as the thesis, and `dedication` |
| Slides | `title`*, `subtitle`, `author`*, `department`, `institute`, `date` |
| Letter | `recipient`*, `subject`* (the note's name), `sender`, `sender_address`, `date`, `opening`, `closing` |
| Poster | `title`*, `subtitle`, `author`*, `footer` |
| Scientific poster | `title`*, `subtitle`, `author`*, `institute`, `footer` |
| Leaflet | `title`*, `subtitle` |
| Announcement | `title`*, `subtitle`, `author`*, `info`, `footer` |

A list (`author: [Ada, Bob]` or one `- name` per line) becomes `Ada \and Bob`; for the lines of an
address use a block:

```
---
recipient: |
  Dr. Grace Hopper
  Navy Street 1
---
```

or write `\\` between the lines in the dialog. Whatever you write in a field is text, never LaTeX: the
only exceptions are `\and` and `\\`. A field that is empty gets the default of the kind (for example the
thesis' `submissiondate` is today); `date` is not set when empty, and the class puts in today's.

**Headings** follow how they are nested, starting with `#`: in a publication, report or exercise
sheet `#` is a `\section`, `##` a `\subsection`, `###` a `\subsubsection`, deeper ones paragraphs;
in a thesis or doctoral thesis `#` is a `\chapter`, then `\section` and so on. A `###` directly under a `#`
is the next level down: no level is skipped. The numbers follow the note's property `numbered-headings` and the
setting (see [[Notes and links]]); without numbers the headings are still in the contents. The
contents list the `#` to `###` headings, and the PDF's bookmarks have all levels.

- **Slides:** `#` makes a section (for the navigation of the slides) and `##` a slide with that title and
  what is below it; smaller headings are bold lines in the slide. A note with only `#` headings has
  a slide for each. Text before the first heading, or between a `#` and its first `##`, gets a slide
  of its own. The title slide comes from the fields. A slide that is too full continues on the next
  page.
- **Letter:** the text of the note is the body of the letter; headings become bold lines. The recipient,
  subject (the note's name when you give none), opening and closing come from the properties.
- **Poster, announcement and leaflet:** the note's text with headings in the same nesting but without
  numbers; the poster sets its text in two columns. A **scientific poster** makes a box for every
  heading of the top level of the note, with its title and what is below it, in two columns.
  These kinds hold one page (the leaflet a folded sheet), so a long note does not fit: the poster holds about 800 words, the scientific poster
  500, the announcement 250 and the leaflet 1000. The dialog marks a longer note with a warning sign and says how many words it has;
  exporting is still possible, and when the PDF comes out with more pages than the kind has, when TeX stops with "Dimension too large", or
  when the text of a one-page kind runs below the edge of its page (a scientific poster with too much text is cut off at the bottom without an
  error), the export says that the note is too long for the kind instead of leaving it to you to find out.

Also exported: emphasis, strong, ~~strike-through~~, inline code, block quotes, lists, task lists
(a box, with a cross when done), rules, tables (with the alignment of their columns, a bold header and
the column widths you set in the editor), fenced code in its syntax colours on a light grey box (a long block goes on on the next page in
documents; on slides and posters it stays in one piece), web links (clickable), the highlights and colours of [[Editor]] as exact colours, and
`![[…]]` embeds on a line of their own: a picture as wide in proportion to the text as in the
note, a drawing as a vector graphic, all pages of a PDF, a sound or a video as its player card (the cover or the
first frame, the play button, the name and the empty bar with `0:00` and the length, as in the built-in export;
without ffmpeg a video is a grey tile with its name), each with its caption; a file that is
missing is a red line `[missing: name]` in the PDF and a note in the message afterwards. Block quotes have the violet
bar of the built-in export (a note with `print-*` properties has the plain indent, as there), tags are violet on a light
field, and emoji such as the 📅 of a task's due date are set in an emoji font that Shale puts next to the document
(the same Noto Emoji the built-in export draws with), not as an empty box. A **picture inside a line** of text (`an icon ![[icon.png]] here`, also in a
table cell) is drawn in the line, as high as the line, like a letter (or at the small size its link gives it, `![[icon.png|18]]`, as in the editor); a missing one is the red
`[missing: name]` in the line. Other embeds inside a line (a drawing, a PDF) stay their link text.

**Wiki links:** the PDF holds only this note. A link to one of its own headings (`[[#Results]]`,
`[[Report#Results|see the results]]`) is clickable and jumps to that heading. Links to other notes are
their text in the colour of links (red when the note does not exist), without a target, as in the
built-in export.

Also written through a template: `<u>` as underlined, `<sub>` and `<sup>` as lowered and raised text,
**footnotes** (a `[^1]` that has a definition becomes a real footnote at the bottom of the page with the
text of the definition, and the definition is not printed where it stands; a reference without a
definition stays as written; in a table cell the text comes below the table), `<br>` in a table cell as a
line break (the column then takes the room that is left, like a long text), and **math**: a formula
Shale can typeset (see [[Editor]]) is written to LaTeX as it is, `\(…\)` inline and `\[…\]` for `$$…$$` or a `math`
block on its own, and set by LuaLaTeX. A formula SVG is written the same way, as the TeX in its file, and its file is
not copied into the work folder. A formula Shale cannot read is written as code, as it is, and never
reaches TeX: a note cannot run TeX commands through a formula. In a `\text{…}` a `%`, `#`, `&`, `^`, `_`,
`$` or `~` must be written with a backslash (`\%`), else the formula is refused.

PDF, Word, LaTeX and book exports leave out the hidden check line of a note and your own versions between `<!-- shale: mine -->` and `<!-- /shale: mine -->`; the export says how many ("3 of your versions were not exported").
