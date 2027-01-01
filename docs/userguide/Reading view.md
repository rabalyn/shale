---
created: 2026-11-16T18:29:35+01:00
features:
  - Selecting and copying text
---
**Ctrl+E** switches between editing and the reading view of a note. Back to [[Start here]].

![[reading.webp]]

![[inline-icons-reading.webp]]

The reading view shows the note rendered: headings, lists, links (blue and red as in the
editor), embedded pictures, drawings and PDFs, and task boxes you can tick (the change is saved
in the note). A picture embedded inside a line of text (`an icon ![[icon.png]] here`, also in a table cell) is drawn in the line, as high as the text of the line and sitting on its baseline like a letter, never wider than the column (with a **small size** in its link, `![[icon.png|18]]`, `![[icon.png|alt|18]]` or `![[icon.png|18x18]]`, up to one and a half lines high, it has that size, as Obsidian draws it; this is how the web clipper keeps the icons of a page); the pointer and a click on it work as on the link. A picture that is missing or cannot be read, and any other embed inside a line (a drawing, a PDF, a sound), stay their link text, and an embed on a line of its own is shown as a block as before. Coloured highlights and font colours (`<mark style="background: …">`, `<span style="color: …">`, see [[Editor]]) are shown with their tags hidden. Footnote references are small raised labels: a click on one scrolls to its definition, a click on the label of a definition scrolls back (see [[Editor]]). Formulas between dollar signs are typeset: `$…$` in the text, `$$…$$` on lines of their own and fenced code blocks with the language `math` centred (see [[Editor]]), also in table cells; one Shale cannot typeset stays as its TeX in the code style and says why when you point at it. `<u>`, `<sub>` and `<sup>` give underlined, lowered and raised text, and `<br>` in a table cell starts a new line. Tables are drawn as grids, with a bold header row and aligned columns. Headings carry their numbers when numbering is on, and a link to a heading (`[[Note#Heading]]`) scrolls the reading view to it without leaving it (see [[Notes and links]]). The properties at the top of a note (the front matter between two `---` lines) are drawn as a card made for the kind of note instead of raw lines: an imported mail as a mail header (sender in bold, date at the right (a link that shows that day in the calendar), "to …", tags as chips), an event with its time (a link to its day in the calendar), place, attendees and a "repeats" badge, a Word import with one chip for its page ("A4 · 2.5 cm margins · 11 pt"), any other note as key and value rows. Names that are notes (your contacts) are links. Ids and print settings are left out; the small ▸ under the card shows every property. **Settings → Appearance → Properties in the reading view** changes this to a one-line summary or the raw lines. Fenced code blocks are drawn as boxes with the language in a badge at the top right (see [[Editor]]); point at one and a copy icon left of the badge copies its code. Blocks fold here as in the editor (see [[Editor]]): hover the first line of a heading section, quote, list item, list, code block or signature and click the small ▾ left of it, or click the `… n lines` badge under a folded block (a folded code block is one row, its badge at the left of the box; in a mail the quotes say `… n quoted lines`). The folds are the editor's: fold a section while editing and it is folded here, and the other way round, for as long as Shale runs; nothing is written into the note. **Ctrl+Shift+O** folds every block and **Ctrl+Shift+I** unfolds all; the keys that fold at the cursor work in the editor only. A click on a footnote mark, or on a heading in the outline, opens the fold that hides its target. The properties card at the top has its own ▸ toggle. If you only want to read, this is the quiet way to do it. A picture, PDF or player whose file is outside the vault ([[Sounds and videos]]) has **Copy into the vault**: a button beside **Open** on a picture or PDF, a line under a player. The always-rendered
alternative while you edit is the Markdown preview in [[Editor]].

![[reading-folds.webp]]

![[table-reading.webp]]

![[math-reading.webp]]

# Selecting and copying

Drag over the text to select it, across headings, lists, tables and code. A double click takes a word, a triple click a line, and **Ctrl+C** copies (macOS: Cmd+C). A plain click still follows a link or ticks a box. Right-click for **Copy** and **Select all**, which takes the whole note, also the parts that are not on the screen. A drag that you scroll along (with the wheel, or by dragging past the edge) keeps what went out of sight.

The same works in tickets, forge items, chat messages, mail, feeds, lists, panels and dialogs. An open mail message, an open post and an open calendar event are one thing each: **Select all** takes their headers and whole text. Buttons, badges (such as labels, states and reactions), drawings and players are not text and are not copied. In a list, **Copy line** in the right-click menu copies the row under the pointer.

# Carousel

Several pictures that belong together, such as the layers of a keyboard or the steps of a setup, can be a carousel: a quote whose first line is `[!carousel]` and whose other lines are each one picture. In the reading view it shows **one picture at a time**, at the size its link gives it, with its caption (the text after the `|` of the link, or the alt text of `![alt](file.png)`), the buttons **Previous image** and **Next image**, a dot per picture and "2 / 3". Click a dot to go to that picture. **← and → work while the pointer is over the carousel**, and the pictures go round: after the last comes the first. Which picture is shown is not saved in the note, and each carousel of a note has its own.

```markdown
> [!carousel] Calendar views
> ![[calendar-month.webp|Month]]
> ![[calendar-week.webp|Week]]
> ![[calendar-sidebar.webp|In the sidebar]]
```

A slide does not have to be a picture: any embed that can stand alone on a line can be a slide, drawn the way it is drawn on its own and with its own controls. A PDF with a page (`![[manual.pdf#page=3|The setup]]`) shows that page, a video or a sound has its player, a drawing is drawn, a text or code file (`![[tool.rs]]`, or one line range of it, `![[tool.rs#L10-L20]]`) shows its lines as highlighted source with an **Open** button, and so does a web page (`.html`), whose page is never drawn; a note shows its text in a frame with its name above it. While a video or sound has the keyboard (after a click on its controls) **← and →** are the player's and the carousel leaves them alone; click a button of the carousel to give the arrows back to it.

Writing one: with the cursor at the end of a slide line **Enter** starts the next slide, `> ![[`, and the list of files opens; **Enter** on an empty slide line ends the carousel, as on an empty list item. In vim-style editing **o** on a slide line does the same (see [[Editor]]).

Here it is, made from the pictures of this guide:

> [!carousel] Calendar views
> ![[calendar-month.webp|Month]]
> ![[calendar-week.webp|Week]]
> ![[calendar-sidebar.webp|In the sidebar]]

Callouts (`> [!note] Title`) are drawn as boxes in the colour of their type, and one with a fold mark (`-` or `+`) folds with a click on its title; that writes the mark into the note, see [[Callouts]].

The note stays plain Markdown: Obsidian and GitHub show the same lines as a quote with all the pictures, and Shale's exports (PDF, LaTeX, Word and the Hugo site, see [[PDF]] and [[Publishing a vault]]) print or publish every slide in order, the title in bold and each caption below its slide. A `[!carousel]` line with no picture after it, is a callout of the type note, and any other quote stays an ordinary quote. The editor has the same carousel in its rendered state: one picture with the buttons below it. While the cursor is in the quote its lines are shown as written so you can edit them, and ← and → work under the pointer only while the text does not have the keyboard.

# Query blocks

A fenced block `shale-query` is drawn as the list or the table of the notes its query finds; the lines of the query stay in the note and are not shown. Let the pointer rest on an entry, or click it, to preview the note; double-click it to open it. See [[Query blocks]]. The editor draws the same block when the Markdown preview is on ([[Editor]]).

# Comments

Text between two percent-sign pairs is a **comment**, a remark for yourself, as in Obsidian: `%%like this%%` inside a line, or a block over several lines with the two marks on lines of their own:

```markdown
This is shown. %%This is not.%%

%%
A longer remark,
over several lines.
%%
```

The reading view does not show a comment, and **no export has it**: not the PDF, the LaTeX and Word files, the Hugo site (see [[Publishing a vault]]) or a book (see [[PDF]]). So a private note to yourself cannot end up in a published page. The editor shows a comment dimmed. A comment is not looked at inside code (an inline `%%` in backticks or a fenced block stays as it is), and a `%%` or `<!--` that nothing closes is plain text (a comment further down is still a comment). One shape is treated with care, because a stray `%%` above can shift which marks belong together: when a lone `%%` follows a comment that closed on the same line (`text %%a%% more %%`), the text from that comment to the lone mark is hidden as well, and in an export the text between a `%%` alone on its line and an earlier one alone on its line (`%%`, text, `%%` with no partner) is left out. Every export says so in its warnings, with the note's name and the line, and also warns about an unclosed `<!--` or `%%` and about an HTML comment that holds another `<!--` (it ends at the first `-->`, as in CommonMark, so text you meant to keep may be inside). The warning never repeats the text itself. A link, a `#tag` or a task box inside a comment does not count (no backlink, no graph edge, no entry in the tag list or the tasks panel), while search still finds the words of a comment. The note itself is not changed; delete the marks to show the text again.

An HTML comment, `<!-- like this -->` (also over several lines), is a comment in the same way. The markers Shale writes and reads itself are not comments: `<!-- shale: mine -->` and its closing line and `<!-- shale: check … -->` (only when the `<!--` starts the line; the same words in the middle of a line are a comment), `<!-- shale: bibliography -->` and the other list markers (`list-of-figures`, `list-of-tables`, `list-of-abbreviations`, `list-of-glossary`), `<!-- shale-table edit=… cols=… rows=… -->` and `<!-- shale-list … -->`. Any other HTML comment is one, also `<!-- shale is too slow here -->`. A line is read from left to right: inside a comment a backtick means nothing, and inside a code span a `%%` means nothing.

**Without the mouse.** Run **Text cursor in the reading view, mail or message** from the [[Command palette]] (or give it a
key in the settings): a caret appears at the first visible line. Arrows move it (with Ctrl by word), **Shift** selects and
**Ctrl+C** copies. **Tab** jumps to the next link or formula, **Enter** follows it, the menu key opens its menu, and
**Esc** leaves. A dialog or menu that opens ends it too. It works the same in an open mail and a chat message; a
plain-text mail has no links to jump to.

#userguide #reading

A note that Shale keeps up to date for an add-on, an import or the chat archive may hold your own versions between `<!-- shale: mine -->` and `<!-- /shale: mine -->`. The reading view shows what is between them as text under the caption *Your version* and hides the two marker lines and the check line at the end of the note; the source view shows all of them as they are, so no text of yours is hidden there. In the editor's Markdown preview the check line is one short dimmed row, *Shale's check line*; put the cursor in it to see it in full. The file is not changed.
