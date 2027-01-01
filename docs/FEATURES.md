# Shale features

Shale is a notes app for the Linux, macOS and Windows desktop (what differs per system: the README, "Supported systems"). Your vault is a plain folder of markdown files,
and notes link to each other with `[[wiki links]]`. The screenshots below come from the app's
demo vault, a temporary copy of the user guide (`shale --screenshot out.png`); `docs/screenshots/regen.sh` makes them all
again from the recipes in `docs/screenshots/recipes.conf`; the pictures live in the media folder of the
[user guide](userguide/Start%20here.md), a vault you can open in Shale (`docs/userguide`), which explains every feature too; its [glossary](userguide/Glossary.md) lists the features from A to Z with their keys and the
section of Settings → Keybindings that holds them.

## Notes and links

![The editor](userguide/z_media/screenshots/editor.webp)

- `[[Note]]` links are **blue** when the note exists and **red** when it doesn't. Click a blue
  link to open the note, or a red one to create it.
- Pictures (`![[photo.png]]`), drawings (`![[Sketch.excalidraw]]`) and PDFs are shown inside the
  editor. A PDF is drawn in the background within limits (PDF-045, PDF-048): `#page=N` draws that page alone, at most two documents render at a time, a document keeps at most 256 MB of pages and gets 60 s, and what is left out is said in a line. The actions "Picture at the cursor: wider / narrower" resize them by keyboard. Pictures and videos have draggable edges and corners (the width goes into the link,
  `![[photo.png|300]]`), a round **100%** button for the natural size and a round fullscreen button.
  Every shown embed has its link as a one-line caption below it (the words of an alias,
  `![[photo.png|Sea at dusk]]`, else the file's link); a click on the caption opens the file.
  A picture embedded inside a line of text (`an icon ![[icon.png]] here`) is drawn in the line in the reading view and the
  PDF export, 0.9 of the line high and set a little below its baseline like a letter, as in the LaTeX export; the editor shows it as a picture of its own size (unless its link gives it a small size, see below).
![A source file in its tab](userguide/z_media/screenshots/text-file.webp)

![The lines of a file embedded in a note](userguide/z_media/screenshots/text-embed.webp)

- **A note that makes Shale's reading fail is an unreadable note, not a crash** (#1506, DATA-034, extends DATA-008, CRASH-012): a panic in the reading of one note's text for the index is caught for that note alone, so the vault opens whatever one note does to the parser; the note opens read-only with a plain reason, stays in the file list, is told once by a toast, is read again only when its file changes, and its file is never changed by any save, rename, link fix, checkbox or property edit; a push of a sink is refused with the note named and the site export names it as not published, so it never looks deleted. A text you type that fails to read stays in your buffer and is saved whole.
- **Text and source files** (#1002, VAULT-061, VAULT-062, EDIT-202 to EDIT-205, EDIT-315, LINK-025, LINK-026, PDF-046, SEC-069): a `.txt`, `.log`, `.csv`, `.json`, `.yaml`, `.toml` or source code file (`.rs`, `.py`, `.js`, … ) is a text file of its own kind, no note and no link target of the graph. It opens in a **tab you can edit** (#1320, EDIT-315: saved as typed, with no front matter and no stamps, CRLF and the byte order mark kept, Ctrl+S and autosave, a `.bib` is read again after a save; encoding detected as Notepad++ does (UTF-8, UTF-16, Windows-1252, ISO-8859-1/-2/-15, Windows-1250/-1251, KOI8-R) and chosen per file from the status line, LF/CRLF/CR and mixed line ends kept line by line with a question to convert; a file over 2 MiB or with control characters stays read-only and the status line says why) with line numbers, coloured by its language through the same grammars as the code blocks (plain for `.txt`, logs and tables); a file counts as text when it has no NUL in its first 8 KiB (valid UTF-8, UTF-16, or any other bytes read in the single-byte set that fits), and a file over 2 MiB shows its start with a note. The text is inert (control characters and direction marks are replaced, markup is never read). `![[tool.rs]]` embeds it as a numbered code block (in a frame with its name as a link in the reading view, in place of the link in the editor), `![[tool.rs#L10-L40]]`, `#L10-40` and `#L10` choose lines, `[[tool.rs#L120]]` opens the tab at that line, and the PDF, LaTeX, Word and site exports write an embed as a fenced code block of the file's language. Dropped or imported code files are copied unchanged.
- **Comments** (#735, EDIT-154 to EDIT-157): `%%inline%%` and `%%` blocks over several lines (as in Obsidian) are not shown in the
  reading view, dimmed in the editor, and in no export: the built-in PDF, LaTeX, Word, the Hugo site and a book all read the note
  through one pass first (`prepare_for_export`: PDF-043, TEX-067, DOCX-020, SITE-085, BOOK-023), and so does every sink, the XWiki push too, through one gate (EXT-159, XWIKI-190, #1460): a comment that never closes, or that holds another `<!--`, stops that note there. Code stays, and so does a `%%` or `<!--` that no closer follows (it is text, and a comment below it still counts: EDIT-316); an
  export warns about such an opener, about an HTML comment that holds another `<!--` and about text held back next to a lone `%%` (EDIT-317); a link, a `#tag` or a task in a comment is no link, tag or task.
- **Shale's check line** (EDIT-466): in the editor's Markdown preview the line of hashes at the end of an add-on, import or chat note is one short dimmed row; with the cursor in it, and without the preview, it is shown in full. The reading view does not show it.
- **Callouts in the reading view** (#730, EDIT-158, EDIT-159): a quote that starts `> [!note]` (Obsidian's syntax; 13 types with their
  aliases, an unknown type is a note) is one box with a bar and tint in the colour of its type, its icon, the bold title (no title: the
  name of the type in the language of the note) and its body as note text, with callouts inside callouts. `-` after the type starts it
  folded, `+` open; a click on the title, or Enter and Space with it focused, folds it, and that **writes the other mark into the
  note** (one character, one undo step, saved like any edit). No mark: it cannot fold. A note that cannot be written (read-only, an
  open conflict) folds in the view only and says so. The exports follow in the next phases.
- **Callouts in the editor** (#730, EDIT-160): the lines of a callout have the bar and the tint of its type, the title is bold with the
  icon, and the `[!type]` marker hides while the cursor is outside the title line. A callout with a mark has a chevron at the start of
  its title line; a click flips the mark in the note (an edit like typing, one undo step) and hides or shows the body, a folded body
  is one dimmed `…` line (a click on it opens the callout). The arrow keys jump over it, a selection across it takes its hidden lines,
  and find, vim-lite's `:` + number and a jump of the cursor open a folded callout that holds the target (writing `+`).
- **Custom callout types** (#730, EDIT-162): a vault can define its own types in `callout_types` of `.shale/settings.json`, edited in
  Settings → Vault → Callout types: a name, a colour (adjusted in every theme until it reads), the shape of a built-in type and
  aliases. A built-in word always wins; a bad entry is skipped with the reason shown under its row. The reading view and the editor
  draw them like the built-in types; the exports follow with their callouts.
- **Attendee lists** (#1689, EDIT-467 to EDIT-472, CFG-097): `> [!attendees]` with a tick box per person shows who is present
  ("2 of 4 present", green ticks, no struck-through names); its ticks are no tasks. Insert menus and command palette make one,
  "Add person" adds a line, "Turn into attendee list" boxes a list under an "Attendees" heading, and the meeting examples,
  "Update from event" and groups write into it. A vault can add its own words (`presence`).
- **Raw HTML tags with an address in the PDF, LaTeX, Typst and Word exports** (#1504, PDF-051, DOCX-029): the built-in PDF, LaTeX, Typst and their books no longer print the address of a tag typed as HTML (`<a href="Private/Plan.md">`, `<video src=…>`, `<file:///home/…>`): an `<a>` with a web, mail or phone address is a link with its words, any other address leaves the words alone, a tag that loads something and cannot be drawn goes with the words staying, and a link in angle brackets to a file is the word "(link to a file)", also in Word. The warnings name the note and the lines, never the address; other tags and all code and math stay as they were.
- **Callouts in the built-in PDF, the site and Word** (#730, PDF-044, SITE-086, DOCX-021): the exports draw a callout as a box in the
  colours of its type (one light print palette, the same in every theme), with its title in bold and its body laid out as text; a
  folded callout is printed open. The PDF and the site draw the icon; the site uses the classes of Obsidian Publish and `<details>`
  for a callout with a fold mark.
- **The LaTeX export is an add-on** (#1239, ADR-0078, EXT-267 to EXT-280): the compile and the template sets are made by the LaTeX add-on in a sandbox (no network, no vault access); without it the LaTeX places show a note with a button to its page, and the command line exits 1 with a hint.
- **Callouts in the LaTeX export** (#730, TEX-068): a box of the style of its type in every set (`tcolorbox`, the print palette, the icon as a
  TikZ path in the title), a nested callout a box in the box, a folded callout printed open.
![Callouts in the reading view, one folded](userguide/z_media/screenshots/callouts-reading.webp)
![Callouts in the editor, with chevrons and a folded callout](userguide/z_media/screenshots/callouts-editor.webp)
- **Carousel** (#711, #1003, EDIT-142, EDIT-143): a quote that starts `> [!carousel] Title` and whose other lines are each one
  embed (`> ![[a.png|Caption]]`, `> ![alt](a.png)`) is shown in the reading view one slide at a time, at the size of its
  link, with its caption, the buttons *Previous image* and *Next image*, a dot per picture and "2 / 6"; ← and → go through
  the pictures while the pointer is over it, and they go round at the ends. The shown picture is not saved in the note. The
  Markdown stays as written, so other editors show a quote with all the pictures; the PDF, LaTeX, Word and site exports show every
  picture in order with its caption (PDF-040, TEX-060, DOCX-018, SITE-083). The editor's rendered state has the same carousel (EDIT-144): one picture
  with the buttons below it; the cursor in the quote shows its lines as written, and ← and → work under the pointer while the text has no keyboard.
  A slide can be any embed that stands alone on a line, drawn as it is alone: a picture, a drawing, a PDF page (`![[doc.pdf#page=3]]`), a video or sound with its player, a note, a text or code file (highlighted source and an Open button);
  an `.html` file is its highlighted source and an Open button, never rendered (EDIT-208, LINK-027). While a player has the keyboard ← and → are its own (EDIT-209).
  **Enter** at the end of a slide starts the next one and opens the list of files, on an empty slide it ends the carousel; vim-lite's **o** does the same (EDIT-206, EDIT-207).

- **Obsidian searches and more query terms** (#744, QUERY-039 to QUERY-043, QUERY-049): a fenced block `query` holds an Obsidian
  search that is translated and listed like a query block (the matching lines are not drawn yet); the language gained `file:`
  (file names, everywhere), `[prop]`, `[prop:null]`, `prop:>5`, `line:()`, `block:()`, `section:()`, `task:`, `task-todo:`,
  `task-done:`, `/regular expressions/` and `match-case:`.
- **Bases, read-only** (#744, QUERY-044 to QUERY-048): a `.base` file opens in a tab as a table or as cards of each of its views
  (filters, display names, columns, sort, limit, groups and summaries), with a switcher; `![[x.base]]`, `![[x.base#View]]` and a
  fenced block `base` draw a view in a note and in the exports. Formulas and the filters a search cannot say are run by a small
  evaluator of Obsidian's expression language (an unknown function or a failing formula is an error cell); cards show a cover image
  (a picture of the vault, or from the web as the setting "Load images from the web" says). A list or map view says it is not
  supported yet. Shale never writes a `.base` file.
- **Query block** (#664, QUERY-032 to QUERY-038): a fenced block `shale-query` lists the notes a query finds, as a list or a
  table, in the reading view, in the editor's Markdown preview and in a peek. Its lines are those of a board lane: `query:`,
  `sort:`, `show: list|table`, `columns:` (default `due, status, priority`) and `limit:` (1 to 200, default 50), or `board:` and
  `lane:` to follow the query of a lane of a board (a board or a lane that is missing is said to be). A body with no such line is
  one plain query. The list is only drawn, never written into the note, and follows the vault through the search worker. The pointer
  resting on an entry (`peek_hover_delay_ms`) or a click peeks the note, a double click opens it; in vim-style normal mode the block
  stays drawn: `j`/`k` move along the entries, Shift+K peeks, Enter opens, `i`/`a`/`o` edit the query. The exports write the notes
  the block finds at that moment as a list or a table (QUERY-037).

![A picture with its resize buttons](userguide/z_media/screenshots/image-resize.webp)

- **Small icons stay in the line** (EDIT-191): a picture with a small size in its link and text around it on its line
  (`![[icon.png|18]]`, `![[icon.png|alt|18]]`, `![[icon.png|18x18]]` or Obsidian's `![alt|18](icon.png)`, up to one and a half lines high, of the heading's lines on a heading) is drawn inside the line at that
  size, in the reading view and in the editor, so the words around it flow as one line; a picture alone on its line, or with
  a larger size, is a block as before. The web clipper writes the icons of a page this way. The PDF and LaTeX exports draw the icon at that size too (PDF-030, TEX-031).

![Two small icons in a line, in the reading view](userguide/z_media/screenshots/inline-icons-reading.webp)

![The same note in the editor](userguide/z_media/screenshots/inline-icons-editor.webp)

- **Syntax highlighting**: a fenced code block is coloured by the language on its opening fence
  (```` ```js ````, ```` ```rust ````, `python`, `ts`, `toml`, `sh`, `json`, `yaml`, `c++`, … about 140 languages, with the usual aliases) in the
  editor and the reading view; a block without a language or with an unknown one stays plain.
  A block closes at a fence of the same character that is at least as long as its opening one, so a
  fence of four backticks holds ```` ``` ```` blocks as text (EDIT-189).
  Inline code colours its strings, numbers and called names. The PDF export draws code the same way,
  on the same dark code background (PDF-007). A long block (20 lines or more) is plain for a moment and then coloured,
  highlighted on a background thread so typing and scrolling do not stall; exports are coloured at once.
- Line numbers are shown left of the text (Settings → Editor, on by default); a wrapped
  line keeps one number. The first line after the properties (the front matter) is 1; `:N`, `NG` and the
  line numbers of search results count the same way.
- **Folding.** Headings (up to the next heading of the same or a higher level), quotes, list items and whole lists can be
  folded away: a folded block shows its first line and a muted `… n lines` badge; the rest is hidden (no line
  numbers for it), with the Markdown preview on and off. Hover a line that starts a block and click the ▾ marker left of
  it (a folded block always shows ▸) to fold it; click the marker or the badge to unfold. Keys (Settings →
  Keybindings → Note view): **Ctrl+Shift+[** fold, **Ctrl+Shift+]** unfold, **Ctrl+K Ctrl+0** fold all,
  **Ctrl+K Ctrl+J** unfold all (Ctrl+F8 / Ctrl+F11 for fold and unfold on the layouts that type the brackets with AltGr); with Vim-style editing `zc` `zo` `zM` `zR`. The cursor never stays in hidden
  text: moving into a fold (or a link or search jumping there) opens it. Folds are kept per note across restarts (EDIT-079, in the vault's `.shale/state.json`; a fold whose block is gone and a note that is gone are dropped, a renamed or moved note keeps its folds) and
  are never written into the file. Also foldable (EDIT-080 to EDIT-085): **code blocks**, the **front matter** and a
  **signature** (a line `-- ` up to the next heading). A note's front matter starts folded to one muted line
  `▸ Properties · email · Anna Müller · 2026-11-12` (the setting "Properties in the editor": folded, or card, which draws the reading view's typed card there instead of the line; raw leaves it
  open); the cursor moving into it opens the YAML and folds it again when it leaves, whoever opened it (no fold marker: the raw lines are for editing). A tall card is clipped after a few lines; its marker switches between the clipped and the full card (EDIT-084). In a **mail note**
  (`type: email`) the quotes (`… n quoted lines`) and the signature start folded too.
- **Quote levels** (ZAM-020 to ZAM-023, #834): a quote inside a quote (`> >` or `>>`) is drawn with **one bar per level**, each in its own
  colour (six hues of the theme, lifted until they read on the background in every light and dark theme, ZAM-021) and width, in the
  reading view (indented by the level) and in the editor's Markdown preview (at the left of the text); a plain quote keeps its one bar.
  Each level folds with everything inside it (the ▾ marker at its first line; the badge `… n lines`), and a note of the type
  `zammad-ticket` starts with the levels from the second up folded (`… n quoted lines`).
![Nested quotes in the reading view](userguide/z_media/screenshots/quotes-reading.webp)
![Nested quotes in the editor](userguide/z_media/screenshots/quotes-editor.webp)
- **Folding in the reading view** (EDIT-095 to EDIT-099, rabalyn/shale#364): the reading view folds the same blocks with
  the same folds as the editor of the note (fold in one, it is folded in the other; kept across restarts, never written into the note).
  Hover a block's first line and click the ▾ marker left of it, or the `… n lines` badge under a folded block (a folded code block is one row with its badge in the box, EDIT-103);
  **Ctrl+K Ctrl+0** / **Ctrl+K Ctrl+J** fold and unfold all there (fold and unfold at the cursor are editor keys). A footnote
  jump or a click in the outline on a heading that a fold hides opens the fold. The front matter card keeps its own toggle.
  Large notes stay quick (EDIT-099 to EDIT-102, rabalyn/shale#369): the folds of an unchanged text are not found again, and
  from 2 000 lines on the reading view draws only what is near the visible part. The editor keeps the laid-out note, the
  parsed tables and footnotes and the counts of the status bar while nothing changes (EDIT-104 to EDIT-107, rabalyn/shale#372),
  so a frame of a 20 000-line note takes a few milliseconds, and the text is formatted block by block, so a typed key or a
  move of the cursor to another line formats one or two blocks instead of the whole note (EDIT-109, rabalyn/shale#375).
  The editor shows a window of the note (EDIT-245 to EDIT-256, #399): the text box holds the blocks in view and about a screen
  above and below, whatever the length of the note; the others are empty space as high as they are, every block is measured once
  in the background when the note opens, and a key lays out the same blocks in a note of a thousand lines and of a hundred thousand.

![Folded code blocks, quote and signature in the reading view](userguide/z_media/screenshots/reading-folds.webp)
- **Code blocks as boxes** (EDIT-080, EDIT-086, rabalyn/shale#356): with the Markdown preview on, a fenced code block is a
  rounded box on the code background with a thin border and a badge at its top right with the language (`code` when there is
  none); the ``` lines are hidden and show again when the cursor is in the block. The reading view draws the same box.
  A small **copy button** (EDIT-090 to EDIT-094, rabalyn/shale#365) at its top right, left of the badge, copies the code
  without the fences and the last newline; it shows on hover (in the editor also with the cursor in the block, and on a
  folded block), in the editor and the reading view. **Ctrl+Shift+C** copies the block at the cursor.

![Code boxes, folded properties, quote and signature](userguide/z_media/screenshots/editor-code-box.webp)

- The **text cursor** (Settings → Editor → Cursor) is one of four shapes: a bar before the character (default), a bar after it,
  a block or an underline; with Vim-style editing the cursor of normal mode has its own choice (default: block).
  "Blinking cursor" (on by default) makes it steady when off; when on, it stands still (shown) after 10 seconds without a key or a click and blinks again with the next input. The Vim tab (listed under Editor) holds the Vim settings: the switch, the cursor of normal mode, "Esc from insert mode" (the cursor stays after the typing by default, or steps back like Vim) and the link preview size. Exactly one cursor is drawn in every mode.
- A **formatting toolbar** above the text (Settings → Editor, on by default, button size 80–200 %), one row that never
  wraps: bold, italic, strikethrough, highlight colour, font colour, headings (a menu from Normal text to H6), bullet
  and numbered lists, tasks, quotes, **Link**, **Insert** and **⋯**. **Link** offers a note, a person, a web address
  and every link source in use in the vault, each opening a search box at the cursor. **Insert** offers file or
  picture, image carousel, table, callout, code block, formula, rule, page break and template, and what an add-on can
  insert. Highlight, inline code,
  alignment and "Clear formatting" are in **⋯**, where buttons of a narrow pane go too; **Choose buttons** there keeps
  only the ones you use. Menus and tooltips show what you can type for each entry and the key bound now. With a
  selection a button wraps it (or takes the markers off again); with none it puts the markers in and the
  cursor between them, and the same key again just before the closing marker steps out behind it (an empty
  pair is taken off); a line button works on every line the selection touches. Each click is one undo
  step and the keyboard stays in the note, also with the Markdown preview and with vim-style editing.

  ![The Link menu of the toolbar with what to type and the key of each entry](userguide/z_media/screenshots/editor-link-menu.webp)

  ![The toolbar of a narrow pane with the ⋯ menu open](userguide/z_media/screenshots/editor-toolbar-narrow.webp)
- **The thesis bar** (EDIT-130 to EDIT-132, EDIT-150, CFG-078, #656, #715): a second row of buttons under the formatting
  toolbar for the syntax of a thesis, off by default (no button of the toolbar moves). It shows with the setting
  **Show thesis toolbar** (Settings → Editor, `thesis_toolbar`), for a note with `bibliography:`, `thesis-part:`,
  `float-numbering:` or `latex-template:` in its properties (a book: its folder's note), or on one tab through the
  entry **Thesis tools** of the ⋯ menu or the action `note.thesis_bar`. **Insert citation** and **Insert reference**
  open a filtered list (the keys of the bibliography; the labels of the note or book with word, number and caption)
  and write `[@key]` (or `; @key` inside a group; a selection like `p. 12` goes after the key) and `@fig:x` (or
  `[-@fig:x]`, the number only); **Label** asks for an id for the figure, table, equation or heading under the cursor
  and writes `{#fig:id}` where ADR-0039 puts it; the menus **Insert** (the markers of the bibliography and the lists
  of figures, tables, abbreviations and glossary, once each; the blocks `abbreviations` and `glossary`), **Part**
  (`thesis-part:` of a note of a book, or `{.abstract}` and the like on the heading) and **Captions** (`table-caption:`
  and `figure-caption:`); and **Formula…**, which opens the formula builder (EDIT-150) on the formula at the cursor or
  the table cell being edited. Each button is a definable action with a default key (none on macOS); Insert, Part and Captions open as a list with the keyboard in it, as the Link menu does (Alt+Shift+K), also while the bar is not shown.

  ![The thesis bar with its Insert menu](userguide/z_media/screenshots/thesis-bar.webp)

  Every button of the toolbar, the view header (edit / reading view, preview, ⋯ menu), the tab bar (New tab)
  and the ribbon has an Alt key (Alt+B bold, Alt+V reading view, Alt+1 … Alt+0 ribbon items, Alt+, and Alt+.
  sidebars, see Keyboard below), shown as a badge at the button while Alt is held; after a button or key that
  only changes the view, the editor has the keyboard again with the cursor and selection unchanged.
- **Colours.** The toolbar's highlight and font colour buttons are split buttons: a click on the colour applies the
  current colour at once (the colours are remembered in the vault, also after a restart), the ▾ beside it opens a palette (four neon highlights, a
  "No highlight" entry and a colour picker; font colours you set in Settings → Editor; Alt+Y / Alt+F apply the current colour,
  Alt+Shift+Y / Alt+Shift+F open the palette, where the digits 1 to 8 pick a swatch and 0 picks none) and write plain
  HTML that other markdown apps understand: `<mark style="background: #FFFF00;">text</mark>` and
  `<span style="color: #E53E3E;">text</span>`. They show in the editor (the tags dimmed, or hidden by
  the Markdown preview), the reading view, table cells and the PDF export, and nest with bold and italic.
- **Footnotes, underline, sub and superscript.** A footnote reference `[^1]` with a definition
  `[^1]: text` (continuation lines indented by four spaces or a tab) is a small raised label in the
  link colour, the definition shows its label raised and its text a little smaller; in the reading
  view a click on a reference jumps to its definition and back. A footnote written in place, `^[text]`, is
  numbered with them and shown in the editor, the reading view, the PDF, the LaTeX, the site and the Word export (EDIT-167). A footnote inside a footnote is written into the outer one, in parentheses, in the Word, LaTeX and Typst exports, which have none (EDIT-318), a definition that nothing uses is named in the warnings of the exports that leave it out (EDIT-319), and the footnotes of an embedded note keep their own labels (EDIT-320). `<u>text</u>` underlines,
  `<sub>…</sub>` lowers and `<sup>…</sup>` raises, and `<br>` in a table cell starts a new line.
  All of it shows in the Markdown preview, the reading view, the outline, table cells and the PDF
  export (a reference links to its definition) and is what pandoc writes for a Word document.

  ![Colours and the toolbar](userguide/z_media/screenshots/editor-colours.webp)

- **Math.** `$E = mc^2$` is set in the text, and `$$…$$` on lines of its own (or a ```` ```math ```` block) is
  set centred in display style: fractions, roots, scripts, sums and integrals with limits, matrices,
  cases, delimiters that grow and the usual symbols, typeset by Shale itself (pure Rust, no TeX needed)
  with the bundled font STIX Two Math. It shows in the reading view, the editor's Markdown preview (the
  cursor line shows its TeX), table cells, the outline and the PDF export, where it is drawn as sharp
  vector outlines; a formula Shale cannot typeset stays as code, and says why when you point at it.
  A formula can also be a **formula SVG**, a vector picture file in the vault (`z_media/…/261125_Note formula 1.svg`)
  that holds its TeX in a `<shale:math>` element: the glyph outlines are paths, so it needs no font, it has a light
  ink in a dark colour scheme, and the same TeX gives the same bytes. `![[…svg]]` of one is never drawn as the picture in
  Shale: the reading view, the editor's preview, table cells and the outline typeset its TeX like `$…$` (in a line of
  text on the baseline, alone on its line centred as display math); a file changed on disk is shown again. The exports use
  the TeX; the search over everything (NAV-075) finds a formula SVG by its TeX (`\alpha`, `x^2`) and lists the notes that embed it; the PDF draws vector glyphs, the LaTeX export writes `\(…\)` and `\[…\]`, the Word export hands pandoc the
  math (Word math you can edit), and the site copies the SVG as an image sized by its descent. With a figure label (`![[… formula 1.svg|Caption]]{#fig:x}`) the formula is a numbered figure with its caption in every export and in the list of figures (#877).
  A formula SVG follows a rename or move of its note (a folder too): the file is renamed after the new note name (the
  date and number kept where free), the links to it are rewritten as for any rename, and the note named inside it is
  the new one; a file renamed by hand keeps its name, and with "update links" off only the stored note follows.
  The **formula builder** (EDIT-147 to EDIT-149; the Formula… button of the thesis bar) is a dialog with a TeX field,
  a large live preview and the reason when a formula cannot be typeset, an inline/display toggle, **palettes** in tabs
  (Relations, Operators, Arrows, Greek, Other) built from the parser's own tables so that every tile is a symbol Shale
  can render, and **structure buttons** (fraction, roots, scripts, sum, integral, limit, brackets, matrices, cases,
  accents, `\text`, `\mathbb`, `\mathbf`, `\mathcal`) that insert a snippet with `□` placeholders: the first is
  selected, Tab and Shift+Tab walk through them, and the parser refuses `□`, so a half-filled formula is no formula
  anywhere. It opens on the `$…$` at the cursor, on the embed of a formula SVG, or empty with the selection as TeX.
  **Insert as LaTeX** (always allowed, with a warning when Shale cannot render it) writes `$…$` or `$$…$$` on lines of
  its own; **Insert as SVG** (only for a formula Shale can render) writes the file and its `![[…svg]]` embed, or, on a
  formula SVG, rewrites that file in place so every link keeps working. One insert is one undo step; a failed write
  changes nothing. On a formula SVG the builder shows **"N uses in M notes"** (or "Not used yet", EDIT-152); the line
  opens the board's peek over the dialog on the first use, with the embed marked, and **Previous** and **Next** go
  through all uses ("Use 2 of 5"), wrapping.
  A **right click on a formula** (EDIT-151; `$…$`, `$$…$$` or a formula SVG, in the editor's preview, the reading view,
  table cells (also a cell being edited in the grid) and the outline panel) opens a menu: **Copy as text** (the TeX with its delimiters), **Copy as image** (a PNG at 4x the 16 px size,
  black ink, a white background in a dark theme and a transparent one in a light theme; greyed out with the reason for a
  formula that does not typeset) and **Edit formula…** (the builder on it).

  ![The formula builder](userguide/z_media/screenshots/formula-builder.webp)

  ![Math in the reading view](userguide/z_media/screenshots/math-reading.webp)
  ![Math in the Markdown preview](userguide/z_media/screenshots/math-editor.webp)

- Lists continue when you press Enter (also numbered lists and to-dos `- [ ]` / `1. [ ]`).
  Tab and Shift+Tab indent list items or change heading levels, and Alt+↑/↓ move lines.
- Web links (`[text](https://…)`) open in your browser.
- **Open in file browser** (#746) in the right-click menu of the file list (a folder, a note, a drawing or another
  file, and the empty space for the vault) shows the item in the system's file manager: a folder is opened, a file
  is selected in its folder (Finder, Explorer, and on Linux any file manager with the `FileManager1` D-Bus service,
  otherwise its folder is opened). Only items inside the vault; a failure is a message.
- **Symbolic links** (VAULT-007, VAULT-008, #925): a link in the vault (on Windows also a junction) is shown in the file list with a link icon, the badge "link" and a note "not followed" with its target (hover or right-click); Shale never follows it, opens it or writes through it.
- Drag a note, drawing or file from the file list onto the text of an open note to put its link in where you let go (`[[Note]]`, an embed `![[…]]` for a picture, drawing, PDF, sound or video, a link for another file; several items one per line; a folder inserts nothing and says so; one undo step; the target is outlined, a label says what happens, Esc cancels), or onto a mail being written to attach it (a note as "Attach note"; a note dropped on the body's text is a link in it). The file's right-click menu has **Insert link into the open note** and **Attach to the mail being written**, and the key **L** in the file list inserts the link (EDIT-210 to EDIT-217, MAIL-246 to MAIL-249, #998).
- Drag notes, drawings, files and folders in the file list to move them into another folder.
  Links that point to them by path are updated.

![Moving a note into a folder](userguide/z_media/screenshots/tree-drag.webp)

- **Shared files ask first** (VAULT-063 to VAULT-066, #999): saving a drawing that more than one note links to lists those notes and asks "Change it for all these notes" or "Make a copy for this note" (a new file next to this note's files, only this note's link follows); Cancel keeps the file as it was. Moving a file that other notes link to to the trash names them first. A batch edit asks per file, with "The same for the rest of this batch".

- Back and forward with the mouse side buttons, the header buttons or Alt+←/→ (macOS: Cmd+[ / Cmd+]), also from a drawing opened out of a note, and across a switch to another tab that a link made (an already open target, or a pinned tab's new tab). You can sort the file list by name,
  date modified or date created.

![Suggestions while typing](userguide/z_media/screenshots/link-suggestions.webp)

- Type `[[` to get matching notes; ↑/↓ or Ctrl+J/Ctrl+K move through the list, Enter, Tab or a
  click picks an entry, and the last entry creates a new note. Esc closes the list. The suggestions are collected on the search worker, not on the UI thread: "Loading…" shows until the first set is in, and the previous set stays while a changed vault is read again (QUERY-030, #636).
- Type `#` and a letter (or a word in the `tags:` property at the top of a note) to get the vault's
  tags that match, best match first: `#prj` finds `projects/shale`, nested tags included; ↑/↓ or
  Ctrl+J/Ctrl+K choose, Enter, Tab or a click picks, Esc closes. Nothing opens in code, in a link, in
  a URL or on a heading (EDIT-120).
- In the properties at the top of any note the same list completes the property names (the vault's, most used first, then the
  book and export ones and the fields of the LaTeX kind the note names) and their values: the notes and folders not yet in
  `order:`, the `set/kind` pairs for `latex-template:`, the vault's `.bib` files for `bibliography:`, the choices of a template
  field, the known words of `citation-style`, `language`, `float-numbering` and `thesis-part`, and the values other notes have
  (EDIT-310 to EDIT-314, #1295).
- At the start of a quote line, `[!` lists the callout types (the built-in ones with their aliases, the
  carousel and the vault's own), filtered as you type; Enter or Tab writes the type and the `]`
  (EDIT-169). A `!` at the start of a line (after blanks only) opens a menu of insert actions: image
  carousel, callout, embed a file; never for the `!` at the end of a sentence (EDIT-170). The toolbar
  has an image carousel button (`note.carousel`, Alt+Shift+M, none on macOS) and a callout menu of the 13 types (`note.callout`, no default key; EDIT-200), both in its Insert menu.

- A **right click** on the text of a note opens Cut, Copy, Paste, Select all, **Link to ▸**, **Insert ▸** and **Format ▸** (the
  toolbar's and the thesis bar's commands and the templates), done at the clicked place in one undo step, with
  entries that fit the place on top (table rows and columns, list items, quote lines, carousel pictures, headings,
  captions, Copy code); what would break the place is off with its reason. An entry under the pointer or reached with
  the arrow keys is **previewed** in the note, marked as such and only painted (EDIT-321 to EDIT-327, #1579, #1213).

  The same menu has **Turn selection into note** (the selected text becomes a new note, a link takes its place, one
  undo step; EDIT-450 to EDIT-455) and **Change type to ▸** (Note, Person, Meeting, Journal, Task list / board; only
  `type:` and missing empty properties are written; EDIT-460 to EDIT-463). Both are also palette commands.

  ![The right-click menu of the editor with Insert open](userguide/z_media/screenshots/editor-menu.webp)

  Its lists and the toolbar's are the same, with the same keys and icons (EDIT-332, #1598).

  ![The callout list of the right-click menu, each type with its icon](userguide/z_media/screenshots/editor-menu-callouts.webp)

  ![The heading list of the right-click menu](userguide/z_media/screenshots/editor-menu-headings.webp)

  ![A heading level previewed before it is chosen](userguide/z_media/screenshots/editor-menu-preview.webp)

  ![The Insert menu of the toolbar with its list of the 13 callout types](userguide/z_media/screenshots/editor-callout-menu.webp)
- **The media folder is a vault setting** (VAULT-053, VAULT-054, CFG-091, #924): where Shale saves the files it makes for a note
  (a pasted picture, a picked, dropped or imported file, mail attachments, formula pictures, the files of saved chats, the
  pictures of clips) and whether it has year and month folders. Settings → Vault → Media folder has the folder (a path inside
  the vault: no `..`, nothing hidden such as `.shale`, no name Windows forbids; the default is `z_media`) and a check box for
  `<folder>/<year>/<month>/`; it is stored as `media` in `.shale/settings.json`. A change moves nothing and every link to the old
  files keeps working. A vault from Obsidian is offered the `attachmentFolderPath` of its `.obsidian/app.json` (a plain vault
  folder only, taken without year and month folders; Obsidian's `/`, `./` and `./sub` have no counterpart and are not offered).
- Type `[!` (outside a quote) to pick a file: `/` starts at the vault, `~/` at your home folder, and Tab completes
  like a shell; ↑/↓ or Ctrl+J/Ctrl+K choose, Enter or a click picks. A file from outside the vault is
  copied to the media folder (`z_media/<year>/<month>/` unless the vault chose another one, below), or (a picture, PDF, sound or video) linked where it is, or
  asked about, as Settings → Import → Files from outside the vault says; the last line of the picker
  shows what a pick does and **Alt+Shift+L** (definable, KEY-002) changes it for this pick (MEDIA-019).
- **Pasting files and pictures** (MEDIA-033): Ctrl+V (Cmd+V), the menu's Paste or `p` in vim mode copy the files
  or the picture on the clipboard into the media folder and put the link at the cursor, one link per line, without
  asking (a picture as `Pasted image.png`; with **Link where they are** pictures, PDFs, audio and video are linked
  instead). The same paste attaches to a mail, links in a chat box and adds pictures to a social post. Folders,
  links and network paths are refused with a message, and a big copy runs in the background. Pasted **text** that
  is the path or `file://` address of existing files asks first (EDIT-019): copy into the vault (C), link where it is
  (L), paste as text (T), Esc for nothing. Other text pastes as usual.

- **Sound players.** `![[song.mp3]]` shows a small player instead of a link, in the editor, the
  markdown preview and the reading view (mp3, ogg, oga, flac, m4a, aac and wav play, also the A-law and µ-law WAV files of phone systems
  and answering machines such as FRITZ!Box call recordings; what Shale cannot decode itself, opus and
  ADPCM WAV among it, plays through ffmpeg when that is installed, and otherwise the player says what
  the file holds instead of calling it damaged). It shows the cover from the file's tags (or a tile
  with the file name), a round play/pause button over it (in the reading view Space too, once a click gave the player
  the keyboard; in the editor a click on the player leaves the keyboard and the cursor with the text), a progress bar (click to jump, drag to choose and seek on release) with the time,
  and a mute button and volume slider. Only one file plays at a time; it keeps playing while
  you scroll or switch between the editor, the preview and the reading view, and stops when
  the note's tab is closed or another vault is opened. Nothing ever starts by itself. In Settings →
  Appearance: how opaque the play button is (60 % by default). The volume is one setting for
  all players.

![A sound player in a note](userguide/z_media/screenshots/sound-player.webp)

- **Video players.** `![[clip.mp4]]` (mp4, m4v, mov, webm, mkv, avi, ogv) shows the same player with the
  first frame as its picture; the picture is wider (16:9) and the controls sit below it. While it
  plays the picture shows the video, and the sound goes through the same output as sound files.
  A click on the progress bar restarts the video at that place; a click before the length is
  known waits for it and then jumps. Videos are decoded by the
  **ffmpeg on your computer** (`ffmpeg` and `ffprobe`; `apt install ffmpeg`, `brew install ffmpeg`,
  `winget install ffmpeg`). Without it the video shows a tile with a play mark, a click opens the
  file in your system's video player, and Settings → Appearance says that ffmpeg is missing and
  where to get it.

- **Media outside the vault** (ADR-0030). A picture, PDF, sound or video can stay where it is. A
  **library link** `![[@Videos/2024/a.mp4]]` names a file in the library folder `Videos`, which each
  computer maps to a local folder in its own settings (`media_libraries` in the settings file); a vault
  file at that path wins, and the rest of the path may not leave the folder. A **file link**
  `![](<file:///home/ada/Videos/a.mp4>)` (also `%20`, and `file:///C:/…`) is Obsidian's form. Both show
  like media of the vault, in the editor, the preview, the reading view, the link preview and the PDF
  export. A missing file, or a library that is not set up here, says so in place of the embed. A click
  opens the file with your system's program and never makes a note; such links are not red, not in the
  graph and not offered by "Fix link". Only these four kinds of file are opened this way, and nothing
  outside the vault is ever written. Outside files are not synced or kept in the file history
  (MEDIA-023): Settings → Add-ons → Sync says how many files the vault links from outside, and the caption of such
  a file says "Outside the vault: not synced" on hover. A published site copies such a file only when
  **Settings → Add-ons → Publishing → Include files from outside the vault** is ticked (off by default).
  **Settings → Import → Files from outside the vault** says what a pick with `[!` or an import
  does with a picture, PDF, sound or video that is not in the vault (pasted files are copied without a question, except
  with Link where they are, MEDIA-033; a pasted path always asks): **Ask** (the start value), **Copy
  into the vault** or **Link where they are** (MEDIA-019); the library folders of this computer (a name
  and a folder each) are set on the same page. A linked file under a library folder is written
  `![[@Videos/2024/a.mp4]]`, any other `![](<file:///…>)` (MEDIA-020). Nothing is linked because it lies
  in a library folder: every entry point follows the setting. An outside embed that is there has **Copy
  into the vault** (the right end of its caption in the editor and the preview, a button or a line in the
  reading view), and the note's ⋯ menu has **Copy outside media into the vault** for all of its links: the
  files go to `z_media/` in the background and the links are rewritten (width and alias kept, one undo step,
  MEDIA-021); a drawing's ⋯ menu has the same for the outside pictures of its `## Embedded Files`, whose
  entries are pointed at the copies (the drawing keeps its format, MEDIA-031). **Settings → Vault → Check names for Windows and macOS…** also lists the vault's outside
  links by note (a file that is not found, a library not set up on this computer or whose folder is not
  there, file links that work on this computer only; MEDIA-022), and **Data usage** counts the outside
  files the vault links and their size (USE-026), both in background jobs. The window never waits for
  the disk of a shown picture or media file: whether a file is there, its date and its decoding are looked
  up in the background and asked again every few seconds, and an embed says "Loading …" until the answer
  is there, so a NAS or USB disk that does not answer freezes nothing (MEDIA-024). The placeholder of a picture has its size from the file's header, so the text below does not jump when it arrives (MEDIA-029), and the decoded pictures are kept up to 256 MiB, the ones shown longest ago going first (MEDIA-030). The Import tab of Settings is
  shown under "Importing e-mails, events and files".

![Reading view](userguide/z_media/screenshots/reading.webp)

- Ctrl+E switches between editing and the reading view.

![The note menu](userguide/z_media/screenshots/more-menu.webp)

- A large drawing exports to PDF in several pages at a chosen scale (A0 to A5, optional 10 mm overlap); the
  dialog says beforehand how many pages come out. The sheets are cut between shapes and groups, empty ones are left
  out and each says its place.
- Export notes and drawings to PDF (paper size, margins, fonts and more in a dialog; tables become
  real grids with the header repeated across pages, or raw text lines with "Export plain text";
  embedded pictures, drawings, PDFs, the first frame of a video and the cover of a sound are
  drawn as thumbnails with their link as the caption below, as big in proportion to the text as in
  the editor: a picture made smaller keeps its share of the width, a sound or video is drawn as its
  player card; a picture inside a line of text is drawn in the line, as high as the text; highlights and font colours are printed as written, as are footnotes (a reference links to
  its definition), underline, sub and superscript, `<br>` in table cells and math (vector outlines); a **Contents** page after the title lists the
  `#`–`###` headings with their numbers and the pages they start on, each a link, with a checkbox to leave it
  out, and the PDF has bookmarks for its `#`–`######` headings; the title is printed once: when the note's first
  heading is a `#` that says the same as the title, the separate title is left out, PDF-008; a note's
  properties set how it is printed, see below), insert a
  new drawing, rename the note (links in other notes are updated: wikilinks, embeds of notes and files, Markdown links and links in properties, also when a file or folder is moved or renamed from the title line; one history step), or move it to the trash. The
  trash keeps the original folder (`.trash/<date>/<path>`) and nothing in it is replaced;
  right-click the empty space of the file list and choose "Restore last deleted" to put
  the last item you trashed back, or **Trash…** (VAULT-056 to VAULT-060, CFG-092, #927, #937) for the Trash tab (also an icon of the sidebar):
  everything in the trash of the vault, newest first, with **Restore**, which puts an item back at its original path
  (never over a file that is there, and the links that named it find it again). A folder you trash is one row with
  **Restore folder** (a small manifest in the day's folder remembers where it came from); **Empty trash now…** counts what is in the trash,
  asks, and removes it for good. Days of the trash older than 30 days are
  emptied for good, once a day and when the vault opens; Settings → Vault → Trash changes the number of days or turns it off.

  ![The Trash tab](userguide/z_media/screenshots/trash-view.webp)

  ![The PDF export dialog](userguide/z_media/screenshots/pdf-export-dialog.webp)
  ![The font fields of the export dialog, with a font of the vault and one that is missing](userguide/z_media/screenshots/pdf-export-fonts.webp)

- **Print properties of a note** (#339): the front matter of a note can say how its PDF is printed; all
  keys are optional and a bad value is ignored. The export dialog opens with the note's paper, margins,
  text size, title, contents and fonts filled in (and they can be changed there); the spacing, the
  alignment, the heading colour, weight and sizes are read from the note at export time. Word imports write them.
  - `print-paper`: `A3`, `A4`, `A5`, `Letter`, `Legal` or `<W>x<H>mm` (a width larger than the height is landscape)
  - `print-margins`: four numbers in mm, `top right bottom left`
  - `print-font`: `serif` (Liberation Serif, Times-compatible), `sans` (Ubuntu Light) or `mono` (Hack)
  - `print-font-sans`, `print-font-mono`, and `print-font` with a family name or a vault path to a font file: the built-in PDF sets the text, the headings (`print-font-sans`, else the text font) and the code in them, with the family's real bold and italic faces (a face it lacks is imitated, with a warning), embeds only the characters it uses and respects the font's licence; a missing font is a warning, never a failed export; a folder's book has one font, its top note's. The export dialog has three font fields (text, headings, code) that start with the note's values (a folder's: its top note's), offer the families the scan found in a list that takes any typed name, and say which font each value resolves to (or why it cannot be used); what they say is used for that export instead of the note's properties. Settings → Vault has the same three fields as the vault's default (`print_font*`) with the status of each value and a button *Look up fonts again*; the scan of the fonts is a background job. The LaTeX export uses them too (below)
  - `print-font-size`: the body text in points
  - `print-line-spacing`: a factor, 1.0 being the font's own single line height
  - `print-paragraph-spacing`: the space after a body paragraph in points
  - `print-align`: `left` or `justify`
  - `print-heading-color`: `#RRGGBB`
  - `print-heading-weight`: `normal` or `bold` (the default), the weight of headings
  - `print-heading-sizes`: six sizes in pt for the heading levels 1 to 6, such as `"16 13 12 11 11 11"` (4 to 72
    each; anything else is ignored); they replace the usual proportions
  - `print-title`: `true` or `false`, the note's name as a title
  - `print-toc`: `true` or `false`, the contents page
  - `print-toc-page-break` (#578, PDF-031): `true` (the default) or `false`; with `true` the text after the contents starts a new page
    (the dialogs of the PDF, LaTeX, Word and folder-book exports have the box "Page break after the table of contents")
  - `print-break-before`: a heading level 1 to 6; every heading up to that level starts a new page
    (`1`: every `#`; the dialog has a box "Start each # heading on a new page" for it)
  - **Paper look** (#367): a note with any of these keys is printed plainly: list marks and quotes in the text
    colour (a quote indented, without a bar), inline code and code blocks in the mono font without the app's
    colours (a code block on light grey), tables with thin black lines and a bold header without fill. A
    note without any of the keys prints as before.

- **Page breaks** (#359): a line `<div style="page-break-after: always;"></div>` (the form Obsidian writes;
  `page-break-before: always`, `break-after: page` and `break-before: page` work too) is a page break:
  the built-in PDF export and the LaTeX export (`\newpage`) start a new page there, without an empty
  page when the page is empty already or the break is the last thing of the note. The editor's Markdown
  preview and the reading view draw it as a thin dashed rule labelled "Page break" (the line with the
  cursor shows the HTML). The toolbar button "Page break" (Alt+J) inserts the line.

- **Centred, right-aligned and justified paragraphs** (#340): a paragraph or heading between a line
  `<div align="center">` and a line `</div>` (also `align="right"` and `align="justify"`; the form Obsidian
  shows too) is aligned that way. The reading view, the built-in PDF export and the LaTeX export
  (`center` and `flushright`) lay it out so, and the outline still lists a heading in one; the editor shows
  the two lines dimmed. Three toolbar buttons (left, centre, right) put the paragraphs under the cursor or
  the selection into a wrapper, change it or take it off. The Word import writes the wrappers for the
  paragraphs and headings whose alignment differs from the body's.

- **A folder as one PDF, a book** (BOOK, #306): **Export to PDF…** in the menu of a folder in the file list,
  or of the vault (right-click the empty space under the tree), writes the notes of the folder and its
  subfolders as one PDF: a title page (the folder note's `title`, `subtitle`, `author`, `date`, and a `logo:` picture above the title, BOOK-019), one
  contents page (parts, chapters and the first level of headings, with numbers, a dotted leader and the
  page, each a link), every note on a new page (a box), numbered headings that continue the chapter's number,
  a small grey running header with the chapter's title, links between the chapters that go to the page
  (or the heading), and nested bookmarks. The convention needs no renaming: chapters are the notes (not
  `export: false`), a folder note (`index.md`, `README.md`, the note named like the folder, or
  `folder-note: true`) introduces a folder, the reading order is its `order:` list, else the order of its
  links, then the rest by name with numbers by value. The dialog has a folded **Reading order** to check the
  tree, which can be reordered by drag and drop or Alt+Up/Down and saved as the folder note's `order:` (BOOK-037, BOOK-038), and
  warns about a note with book properties that is not its folder's note (a PDF of the whole folder would not read them) or a missing `.bib` file (BOOK-034, BOOK-035); the export is a background job with Cancel.
  `shale export pdf <folder> -o <file.pdf>` does it without a window, and `scripts/userguide-pdf.sh` makes the PDF of this
  user guide (BOOK-001 to BOOK-012, BOOK-019), which every release has as `shale-userguide-<version>.pdf`. A subfolder whose folder
  note has `bibliography:`, `thesis-part:` or `latex-template:` is a book of its own: the enclosing book leaves it out unless the dialog's box
  prints it as a part with its own bibliography, front matter and appendix, in the built-in PDF and in the LaTeX export, its labels and keys its own, and the editor and the reading view number its notes as that export does when the folder note says `print-include-books: true`, which the dialog's box writes (BOOK-026); a book with no bibliography named uses the only `.bib` file
  of its folder (BOOK-027). **Export to PDF…** of such a folder note exports its book (the dialog says "the book … with N chapters", shows the reading order, and has a box **Only this note**, BOOK-030), and a chapter exported alone through a template takes the template and the title page fields of its book note, marked "from the book" (BOOK-031).
- **A board as one PDF** (BOARD-030, #604): **Export PDF…** in the board view (and **Export to PDF** of a board note)
  opens the dialog of a book. The PDF has the board on landscape pages (lanes as columns; more lanes than fit go on
  the next pages left to right, more cards than fit continue on the next page; a card shows its title and chips, a
  drawing card its vector drawing), then the notes of the cards in portrait through the book export, lane by lane, a
  card of several lanes once, with a contents page (the board first), bookmarks and a link from each card to its note.
  The dialog also offers the **LaTeX template** engine (BOARD-031, #605): the same order through the book templates,
  the board on real landscape pages with the template's header and footer in place (three lanes side by side, more go on further pages, "(continued)"), the
  lanes as parts and the cards as chapters.
- **A folder through a LaTeX template** (#309): the folder's export dialog has the engine choice of a note's.
  With **LaTeX template** and a kind of the article or book family (publication, report, exercise, thesis,
  PhD; slides, letters and posters are greyed) the book is one LaTeX document: in a thesis the subfolders are
  `\part`s and the notes `\chapter`s, in an article kind they start at `\section`; folder notes' text goes
  under their part, the top folder note's before the first chapter and its properties fill the fields; links
  between the chapters jump to their chapter or heading (`\hyperlink`); embeds of the same name in different folders stay
  apart. LaTeX makes the numbers, the contents and the bookmarks (BOOK-013 to BOOK-017).

- **Settings → Add-ons → LaTeX** finds the TeX for the LaTeX export of notes (LuaLaTeX and biber, the one on the
  computer when its kernel is from 2022-06-01 or newer, else a TeX Live that Shale installs itself):
  the page says which TeX is used or why none can be, tests it with a small document, and installs,
  updates and removes the managed TeX Live. It shows the sizes (about 100 MB to download, 330 MB on
  disk) before anything is downloaded, shows the progress, and can be cancelled; the compile that
  the export will use runs LuaLaTeX and biber in a temporary folder with a timeout and turns the log
  into readable errors (TEX-001 to TEX-004); a document with citations or references is compiled in passes (LuaLaTeX, biber, LuaLaTeX again, at most 4 LuaLaTeX runs), a missing citation key is a warning, and a TeX without biber gives the PDF without a bibliography and says so (TEX-043). After an install or update the font list of TeX is built once, a font that cannot be loaded is repaired by installing the font packages again from another mirror, and the result names the mirror (#362).

  ![The LaTeX page of Settings with the question before the install](userguide/z_media/screenshots/settings-latex.webp)

- **Fonts of the LaTeX export** (#658): `print-font`, `print-font-sans` and `print-font-mono` of a note (and `font`, `font_sans`, `font_mono` in a set's `settings.toml`, and the vault's `print_font*` settings) override the template's text, sans and code fonts with fontspec. A value is a family name (a font of the vault's `fonts/` folder, an installed font, or a TeX Live font) or a vault path to a font file, which is copied into the compile with its bold and italic faces. A font that may not be embedded (its OS/2 `fsType`) is not used; a font TeX cannot find is a warning and the template's font stays (one more compile run). A book has one font, the top folder note's; the emoji font is not touched.
- **Template sets** (Settings → Add-ons → LaTeX) are the templates a LaTeX export is made with, kept in your vault
  (`templates/tex/<set>/`: the class files, one small manifest per document kind, your settings and the
  logo), so they are synced and backed up with your notes and a TeX Live update cannot change a document.
  The **template catalogue** (#703, TEX-080 to TEX-083) lists one-click sets, each an entry of data that comes with the LaTeX add-on (its package carries the sets and Shale reads them only while the add-on is installed and switched on, EXT-272; without it the list is empty) (the
  pinned commit of the upstream repository and its checksum when it has one, what to copy, the TeX Live packages it
  needs, the document kinds and the wrapper Shale adds, the licence): **Import TU Darmstadt (tuda-ci)**
  downloads the tested tuda-ci (checked by its checksum) and builds the
  11 document kinds (publication, report, exercise sheet, thesis, doctoral thesis, slides, letter,
  poster, scientific poster, leaflet, announcement); the Hochschule Hannover (thesis and slides, with the
  faculty chosen by name), the FH Hagenberg, DHBW Mannheim, kaobook, the Universität Stuttgart (cover and
  dissertation), TU Dortmund, TU Dresden and the MIT thesis are entries of the same kind, and the upstream
  files (licences, logos) are fetched when you import, never shipped with Shale. A set's **Install its TeX
  packages** installs the TeX Live packages its templates need into Shale's own TeX Live. The newest version from CTAN, a GitHub repository, a
  zip, a `.tar.gz` or a folder can be imported too (a set Shale has no kinds for is imported without
  kinds, which are then added by hand). **Import thesis templates (KOMA-Script)** is Shale's own set for a
  thesis at any university (no download, no logo): **Thesis (book)** (`scrbook`) and **Thesis (report)**
  (`scrreprt`) with a title page (title, subtitle, author, supervisor, institution, date), roman front
  matter, chapters from page 1, a lettered appendix, the lists in the contents, XCharter and Roboto, and
  the caption places of the set's `settings.toml` (TEX-051). Importing runs as a job with progress and Cancel and never leaves
  half a set; **Update set** keeps your settings and logo and moves the old files to the vault's trash;
  **Test page** compiles a small document of the set and opens the PDF; **Remove set…** moves it to the
  trash. The university's logo may not be redistributed: **Choose logo…** copies yours into the set, and
  until then exports use a flat grey rectangle where the logo goes (the export dialog says so and where to choose the logo, TEX-092) and the set says "logo missing: exports are not CI-conformant"
  (TEX-005 to TEX-007, TEX-024 to TEX-027). A **department logo** (**Choose department logo…**, **Remove
  department logo**) is an optional second slot: documents show it below the TU logo, right-aligned and
  as high, where the class has room for it (not on exercise sheets and announcements), and the export
  dialog has a **Department logo** box for it (TEX-035).

  ![Template sets in Settings → Add-ons → LaTeX](userguide/z_media/screenshots/settings-latex-sets.webp)

  ![The export dialog with the Thesis (KOMA-Script) set and its title page fields](userguide/z_media/screenshots/export-dialog-thesis-set.webp)

- **Guided setup of the LaTeX export** (Settings → Add-ons → LaTeX → **Set up LaTeX export…**, and by itself the first
  time you choose **LaTeX template** in the export dialog of a vault where something is missing; the dialog's
  hints for a missing TeX, template set or logo have a **Set up…** button too) is for people who are not firm in
  TeX but want to use their university's templates. Five steps with a step indicator, Back, Next and Cancel,
  and a green tick on what is done already: **TeX** (found, or installed after you agree: about 100 MB to
  download and 330 MB on disk, with progress and Cancel; the built-in export needs nothing of this),
  **Templates** (every entry of the catalogue, TU Darmstadt first and recommended, a thesis set of KOMA-Script that Shale ships, the newest tuda-ci from CTAN, a file, a folder or GitHub, or a set
  you have; the details step asks for the accent in the set's words, such as the faculty of the Hochschule Hannover), **Logo** (the university's logo may not be shipped: the step says where members get it; give it
  by **dropping the file onto the window** or by its path, or choose Later and exports carry a placeholder; an
  optional second field takes your department's logo),
  **Your details** (the accent colour as swatches `0a` to `11d`, the language, your department and name, kept in
  the set's `settings.toml`) and a **Test page** that is made with your choices and opened, or, if it fails,
  explained in words with **Save the .tex**. While the setup or Settings → Add-ons → LaTeX is open, files dropped on the
  window belong to it (a logo, a `.zip`, a `.tar.gz` or a folder of templates) and are not imported into the
  vault as notes (TEX-017, TEX-028).

  ![Step 1: TeX](userguide/z_media/screenshots/setup-tex.webp)

  ![Step 2: the templates](userguide/z_media/screenshots/setup-templates.webp)

  ![Step 3: the logo](userguide/z_media/screenshots/setup-logo.webp)

  ![Step 4: your details](userguide/z_media/screenshots/setup-details.webp)

  ![Step 5: the test page, when it worked](userguide/z_media/screenshots/setup-test-done.webp)

  ![Step 5: the test page, when it did not work](userguide/z_media/screenshots/setup-test-failed.webp)

- **Export through Typst, by the Typst add-on** (#705, #1026, TYP-003, TYP-004, EXT-221 to EXT-229): the third engine of the PDF dialog (for a note and for a folder as a book). The writer, the templates, the pictures, the fonts and the packages of a template of the Typst Universe list are Shale's; the compile is the **Typst** add-on's (`crates/shale-addon-typst`, helper `shale-source-typst`), a program of its own in a sandbox that reads only the one input folder of the export, has no network and is ended at 60 seconds or on Cancel; the PDF is checked (size, `%PDF`, page count) before it is taken. The add-on is not installed by default: without it (or switched off) the dialog shows a note with a button that opens the add-on's page and keeps Export off for Typst, and `shale export pdf --engine typst` prints a hint, exits 1 and writes nothing. Windows and macOS run the add-on in the program until their sandboxes are verified (#1046). Shale on Linux has no Typst crate (`tests/typst_feature.rs`).

- **Export through a LaTeX template**: the PDF dialog of a note has an engine choice, **Built-in** (the
  default) or **LaTeX template**. With the template you pick a set of the vault and a kind (publication,
  report, exercise sheet, thesis, doctoral thesis, slides, letter, poster, scientific poster, leaflet,
  announcement), fill the kind's fields (taken from the note's properties, `author:`, `subtitle:`,
  `recipient:` and so on), switch the table of contents, and Export compiles the note with LuaLaTeX in
  the background (a spinner, Cancel). Headings become sections, chapters, slides or poster boxes by how
  they are nested; emphasis, code in colours, lists, tasks, tables with their column sizes, quotes,
  links, colours, pictures, drawings (as vector graphics), PDF pages and the player cards of sounds and videos (#623, as in the built-in export) are written, quotes with their bar, tags in violet and emoji in a bundled emoji font, with every special
  character kept as text; code sits on a light box, a picture inside a line is as high as the line, and a
  link to a heading of the note jumps there in the PDF (links to other notes are link-coloured text). A failure shows the file and line of the error or the package that is missing,
  and **Save the .tex** writes the document and its pictures into a folder for debugging with your own
  TeX. The dialog remembers the last engine, set and kind per vault, and a note can name its template
  with `latex-template: tuda/thesis`; a template the vault does not have, or a kind a folder's book cannot use, is said in the dialog (TEX-008 to
  TEX-016, TEX-018, TEX-019, TEX-030 to TEX-033, TEX-041, TEX-042). The thesis and doctoral kinds of tuda require the reviewers and the department, which their class needs (TEX-114).

  ![The export dialog with the LaTeX template engine](userguide/z_media/screenshots/pdf-export-dialog-latex.webp)

- **Which kinds fit the note, and new documents from a template** (TEX-064, TEX-070 to TEX-074, #707): in the kind list of the
  export dialog every kind has a mark: ★ the note was made for this kind (its `latex-template: <set>/<kind>`), ✓ the note has what the kind
  needs (the required fields have a value, a placeholder such as `<Title>` does not count (TEX-090) and the export dialog names the fields that still hold one (TEX-091), and the headings suit the kind: a book needs a `#` chapter besides a first
  `#` that only repeats the title, slides need `##` frames), ○ the note was made for another kind (its name on hover; the kind can still be
  used), ⚠ something is missing (the hover names it) or the note has more words than a kind of one page holds (a poster, a scientific poster, an announcement or a leaflet: the dialog says so, and an export that still comes out with too many pages, or that TeX stops with "Dimension too large", or that draws text below the page, says the note is too long, TEX-093, TEX-094, TEX-107). The dialog opens on the kind the note was made for. The file list's menus have
  the **LaTeX** group of **New note from template ▸** (below the list, or on a folder; it was **New document from a template…**, TPL-010): a dialog lists the kinds
  of every template set, with a dropdown for each field of the kind that lists its values (a type of thesis, a month), and **Create** makes a
  note in the folder with `latex-template: <set>/<kind>`, every field of the kind in the properties (its label in angle brackets to
  fill in, the first value of a list, your name for the author) and the headings the kind expects (chapters for a book, `##` frames for slides).
  A set may ship its own `starters/<kind>.md`, which is used as it is, together with the other files of `starters/` (a `refs.bib`, kept
  when the folder has one already).

  ![The dialog that makes a new document from a template](userguide/z_media/screenshots/latex-new-document.webp)

- The tuda kinds with sections have a number column in the contents that grows with the numbers (no "13.12" over its title, TEX-095), and the doctoral
  thesis of an English set has an English cover (TEX-096).
- Every dialog is a window you can move by its title bar and resize from any edge or corner.

## Diagrams (Mermaid)

![A flowchart in the reading view](userguide/z_media/screenshots/diagram-flowchart.webp)

- A fenced block whose language is `mermaid` is a **diagram** in the reading view and, away from the cursor, in the editor's Markdown preview (MERM-001, MERM-007, ADR-0057, #738): a flowchart
  (`flowchart` and `graph`, all five directions, node shapes, edge kinds and labels, subgraphs, `classDef`, `style` and
  `linkStyle`), a state, pie, sequence, class or ER diagram. The renderer is a Rust crate (`mermaid-rs-renderer`, MIT) that is
  always built in: no Node.js, no browser, no network. The text stays the note's text; nothing is written when a diagram is
  drawn, and **Show code** under a diagram opens it. In the editor the cursor in the block shows its code (a click on the diagram
  puts it there); a diagram in a list item, a callout or a quote is drawn too (MERM-008).

![A diagram in the editor's Markdown preview](userguide/z_media/screenshots/diagram-editor.webp)

- It is painted by Shale with the editor's own drawing code (sharp at any zoom, in the theme's colours, light or dark, drawn
  again when the theme changes), from a renderer-neutral list of shapes and text that the exports will read too. A block's
  `%%{init: {theme: ..., themeVariables: ...}}%%` is applied by Shale (the library ignores it); the slices of a pie chart have a
  palette of Shale's own.
- The layout runs in a **confined helper process** of Shale's own executable that is **killed after 2 seconds**: a diagram
  of more than 200 nodes or 120 edges (flowchart, state, class, ER), 60 participants or 1000 messages (sequence) or 200 slices (pie)
  is not tried. A syntax error, an empty diagram, a timeout and what the renderer cannot do yet (the sequence messages `-x`,
  `--x`, `-)` and `--)`, the invisible link `~~~`, the class annotation `<<...>>`) leave the **code block**, with one line under
  it that says why. `->` is drawn like `->>` and an `actor` like a participant, which is not detected.
- Text is measured with the system fonts; the crate's font cache is a folder of Shale's own (`<cache folder>/shale/mermaid`, on Windows `<temp folder>/shale/mermaid` so that the helper is confined there too), a row
  in Data usage ("Mermaid fonts"), not a hidden `~/.cache/mmdr`. Every other diagram type is code for now.
- **Exports** (MERM-010 to MERM-015): the built-in PDF draws a diagram as vector paths and text in the light colours, scaled to
  the text width and the page; the site export writes it as an SVG file below `media/diagrams/` (a name from a hash of the
  diagram) shown as an image with the code as its alt text; the LaTeX export writes a one-page PDF of it next to the `.tex` and
  includes it, the Typst export an SVG file as an `image`, and the Word export a PNG picture (2 pixels for each unit, drawn by
  `resvg`), each as wide as the text allows; a book or a folder does the same per note. A diagram that cannot be drawn stays the
  code block with a line under it, and the export's warnings name the note and say why.

![A state diagram](userguide/z_media/screenshots/diagram-state.webp)

![A pie chart](userguide/z_media/screenshots/diagram-pie.webp)

![A sequence diagram](userguide/z_media/screenshots/diagram-sequence.webp)

![A class diagram](userguide/z_media/screenshots/diagram-class.webp)

![An ER diagram](userguide/z_media/screenshots/diagram-er.webp)

- **A shape library of a maker says so** (#1758): below its name the shape panel has a folded line **About these shapes** with the library's notice (trademarks, source of the data, independence from the maker), the source of the set and the maker's address, which opens only on a click; the tooltip of a shape names its source.
- **A drawing names the makers of its shapes** (#1775; exports and publishing have the line unless *Notices of manufacturers* or `--no-notices` turns it off): while it holds a shape of a maker, a line below the canvas names each maker with the written-out address, then once whose the trademarks are. The name and address are kept in the drawing, so they are shown without the library too. A shape placed with an older Shale gets them from its library (installed, also switched off, or in the vault) on the canvas and in every export; where the library is not there, a sentence of its own says that the maker is not known. An address opens only on a click or Enter; **About these shapes** shows the full notices. Exports of the drawing (PDF, a note or board that shows it, LaTeX, website) have the same line as text below it, addresses as links; the switch **Notices of manufacturers** is on every time (`export site --no-notices` on the command line). Typst and Word exports draw no drawings.
- **draw.io files are read by the draw.io add-on** (#1436, DIO-064, DIO-090 to DIO-097, ADR-0083): the add-on (`crates/shale-addon-drawio`, helper `shale-source-drawio`, not installed by default) claims `.drawio`, `.dio`, `.drawio.xml` (an export of draw.io's web editor), `.drawio.svg` and `.drawio.png`. It reads the file in a sandbox with no network and no access to the vault, turns each page into a drawing Shale paints (shapes, edges with their routes and arrow heads, labels, containers and swimlanes, pictures that are part of the file) and gives the texts and links of every page to the search. What it cannot draw (the shape libraries of draw.io, stencils) is shown as a box with its label and counted in a note of the page; a picture at a web address is never fetched. The add-on never writes, moves or removes a file; its pictures and display lists are made as new files in a folder of Shale's own. Windows runs the add-on in the program until the sandboxes are verified (#1046). A draw.io file opens in a **diagram tab** (#1438): the page is painted from the drawing the add-on made, with the page list, the layers and the pictures of the file, reloading it opens the file again. **A `.drawio`, `.dio` or `.drawio.xml` file can be changed there** (#1354, EXT-353 to EXT-367): move, resize, text, style, plain shapes, connectors, delete, undo and save, written by Shale through its one safe vault write after checking what the add-on returned; a change made meanwhile is kept and yours becomes a conflict copy. `.drawio.svg` and `.drawio.png` stay view only, and links in diagrams are not rewritten on a rename. **A new diagram** (#1640, EXT-513 to EXT-516) is made with **New draw.io diagram** (file list, folder menu, ribbon, command palette) or **Insert new draw.io diagram here** (a note's menu) while the add-on is on: the add-on makes an empty page, Shale writes it as a new file and opens it. The notes the add-on has about a page are sent with the page, but the tab does not show them yet (#1439). **Bringing one over** (#1641, EXT-518, EXT-519): importing or dropping a file a diagram format claims copies it into the media folder as it is and opens it; a plain `.xml` that holds a diagram stays text and offers **Open as diagram**, which opens a copy named `.drawio`.

## Tabs

- Drag a tab left or right to reorder it; a marker shows where it will land. A click without
  moving still just selects the tab, and the ✕ or a middle click closes it.
- Right-click a tab (or press the menu key on it; the actions **Pin or unpin tab** and **Move tab left / right** do it for the open tab) and choose **Pin tab** (or **Unpin tab**): pinned tabs move to the far left,
  show a small pin and keep their order. Drag reorders pinned tabs among themselves and the
  others among themselves, never across the border. A pinned tab can still be closed. A pinned tab is
  never replaced: opening a note any way (an import, a link, a search result, the quick switcher, the
  file tree, back and forward) opens it in a new tab instead. A pinned Chat tab shows another room itself
  (its list, the Chat pane of the sidebar, a notification, a search hit) and stays pinned.
- The order of all open tabs (notes, drawings and Feeds tabs) and which of them are pinned come
  back at the next start.

![A pinned tab and its context menu](userguide/z_media/screenshots/tab-pinned-menu.webp)

## Panes side by side

- The middle area splits into any number of **panes** side by side, each with its own tab bar,
  tabs, open tab and back / forward history. **Ctrl+\** (or **Open in split right** in the
  right-click menu of a tab) opens the tab in a new pane to the right of the focused one.
- One pane has the focus: click into it (tab bar or content) or press **F6 / Shift+F6**.
  Its tab bar has an accent line. Opening notes and links, the quick switcher, new notes, closing
  and switching tabs, back / forward and the reading view all work on the focused pane; renaming,
  moving or deleting a file updates its tabs in every pane.
- Drag the border between two panes to resize them (neither gets narrower than 240 points).
  Closing the last tab of a pane (or **Ctrl+Shift+W**) removes the pane; the last pane stays.
- The panes, their tabs, the open tab of each, the focused pane and the widths come back at the
  next start, and each note with its cursor or selection, its scroll position and its reading view. Mail,
  Calendar, Tasks, Graph and Settings-file tabs come back too: the mail view on its folder and open message,
  the calendar on its mode and day, Tasks with its filter, the graph with its switches (an empty tab is
  not kept); the
  state is written every few seconds when something changed, and at exit. All the keys can be changed in Settings, Keybindings.

## Fonts and text sizes

- **Interface size** 80 to 200 % (Settings → Fonts, Ctrl and +/−, Ctrl and the mouse wheel; over a drawing,
  graph or picture the wheel zooms that instead) makes the whole window larger or smaller and is kept on this computer.
- Settings → Fonts sets the font and size of six areas: dialogs and menus, the raw markdown text of
  the editor, the rendered text (markdown preview and reading view), mail, calendar and feeds.
  The raw and the rendered text of the editor can have different fonts and sizes.
- "Use the same font and size everywhere" (on by default) shows one row that applies to all areas;
  switched off, every area has a row of its own, starting from what it had.
- A font is chosen from a list of the fonts installed on the computer: a button opens a list with a
  search field (type to narrow it, ↑ ↓ and Enter to pick, Esc to close); "Default" is Shale's own
  font. Every row shows a sample text in its font and size, so all chosen fonts can be compared at
  once; while the list is open, the sample shows the font under the mouse or the arrow keys
  without picking it. Characters a chosen font lacks (emoji) are drawn with Shale's own fonts. Bold and italic text
  is drawn in the font's own bold, italic and bold-italic faces where it has them. A font that is no
  longer installed is replaced by Shale's own, with a message, and used again when it comes back.
- Changes show at once, also when you edit `[fonts]` in the settings file. The old "Text size"
  setting became the size of the editor.

![The Fonts tab of Settings, one row per area](userguide/z_media/screenshots/settings-fonts.webp)

## Interface languages

- Settings → Appearance → Language sets the language of the window: **System** (the language of the computer; English
  when Shale has none for it), **English**, **Deutsch**, and every extra language file you added. A change shows at once.
  The setting is `language` in the settings file.
- English is the source of truth and German is first-class. Both are part of the program; the command palette's
  own words (hint, group names, questions) are translated first, the command names and the other areas follow one by one. A text that a language lacks shows in English.
- A language is one file, `i18n/<tag>.ftl` in the Fluent format. To add one, copy `i18n/en.ftl`, translate it, give it a
  `language-name` and put it into the `i18n` folder next to the settings file; it is a plain text file that Shale reads
  with limits (at most 256 KiB, 5000 messages), so a broken or hostile file cannot do harm and is listed in Settings
  with the reason. Texts with counts use the plural rules of the language (1 match, 2 matches).

## Themes

- Settings → Appearance → Theme sets the colours of the whole window. Nine themes come with Shale: the dark
  **Shale** (the default, as the app always looked), **Dracula**, **Nord**, **Catppuccin Mocha** and
  **Gruvbox Dark**, and the light **Catppuccin Latte**, **Solarized Light**, **GitHub Light** and
  **Gruvbox Light**. A change shows at once, also when you edit `[theme]` in the settings file.
- "Follow the system's light or dark mode" swaps the one list for two, a light theme and a dark theme,
  and Shale uses the one that matches the system (the dark one when the mode is not known). The
  settings are `[theme]` `name`, `follow_system`, `light` and `dark`.
- A theme is a terminal colour scheme in the Alacritty TOML format, read as it is: put a `.toml` file
  of the alacritty-theme collection (or your own) into the themes folder next to the settings file
  ("Open themes folder"; "Reload themes") and it is listed by its file name. A file named like a
  built-in theme replaces it. A file that cannot be read is skipped and the reason is listed.
  Shale makes its greys, accent, links, code and status colours from the terminal colours and
  keeps them readable (a contrast of 3 to 1, text 4.5 to 1); an optional `[shale]` table in the
  file sets any colour of the window exactly (CFG-062 to CFG-065).
- Colours set in a note (`<mark>`, `<span>`) are kept as written, the drawing canvas keeps its own
  switch and the PDF export prints with Shale's colours. The bundled themes' authors and licences
  are in `assets/themes/LICENSES.md`.

![The Appearance tab of Settings with the theme list open](userguide/z_media/screenshots/settings-appearance.webp)

![The window in the light theme Catppuccin Latte](userguide/z_media/screenshots/theme-latte.webp)

## Keymap: every shortcut on the keyboard

The **Keymap** tab (the keyboard icon in the ribbon, after Feeds, or Ctrl+Shift+Y, macOS: Cmd+Shift+Y) draws the keyboard
with the actions on each key, for a system (Linux, Windows or macOS, the running one first) and a layer: no
modifier, Shift, Ctrl (Cmd), Alt (Option), Ctrl+Shift, Alt+Shift, Ctrl+Alt and every other combination (click the
modifier keys of the drawing, or hold them: holding Ctrl, Alt, Shift or Cmd shows that layer while you hold). An ANSI
or an ISO keyboard can be chosen. Each key shows up to two chips coloured by the kind of action (moving around, notes
and app, formatting and folding, ribbon and sidebars, mail, text editing, vim, drawing; the legend switches a kind
off and shows how many actions of it are on this layer), `+n` for more, `»` for the first key of a sequence such as
`Space f f`; a key with one action gives its name two lines, a name that does not fit ends in `…`; a key you changed has an outline, a fixed key of the program (text editing, vim normal mode, the drawing
tools, the zoom) a paler chip, and a key the system keeps for itself (Cmd+H on a Mac, Alt+Tab, the Super key) is hatched in
red and says what takes it. The keys are the live ones: a change you make in Settings is on the keyboard at once.
A click on a key lists everything on it, on this layer and on every other, with scope and binding, and **Change** goes
to the row of the action in Settings → Keybindings and starts recording its new keys. The same keyboard is in
Settings → Keybindings behind the **Keyboard** switch (the **List** switch is the list of the actions).

![The Keymap tab: the Ctrl layer on Linux](userguide/z_media/screenshots/keymap-linux-ctrl.webp)

The labels of the keys follow the **keyboard layout**: a row **Layout** chooses US QWERTY, UK, German QWERTZ, French
AZERTY, Spanish, Italian, Nordic or US International (a global setting, `keyboard_layout`, written only when it differs
from the layout of your system, which Shale reads on Linux (also KDE and GNOME), Windows and macOS, follows while you switch it on Windows, macOS and GNOME, and otherwise takes from your language). Every shortcut sits on the key
that types its letter or sign: on a German keyboard Ctrl+Z is on the key labelled Z, which is the key of Y on a US one. A default on a key the layout types only with AltGr (a bracket, the backslash) has another default key on that layout, as Windows cannot press Ctrl with AltGr; a key you set is never changed. With the system set to macOS the German, French and UK keyboards show the signs where a Mac types them (Option, Option+Shift).
A key the layout types with Shift, AltGr or a dead key has a mark in its corner and a line in its panel that says how to
reach it, or that Windows cannot type it (AltGr is Ctrl+Alt there, so `Ctrl+[` on a German keyboard is not typeable).

![The Keymap tab with a German keyboard: the Ctrl layer](userguide/z_media/screenshots/keymap-layout-de-iso.webp)

Every layer of every system as a picture is in [KEYMAP.md](KEYMAP.md); the same keyboard as a web page, with your own
`[keybindings]` pasted into it, is at <https://rabalyn.github.io/shale/> (and a file of every release, `shale-keymap-<version>.html`).

## Command palette

- **Ctrl+Shift+P** (Cmd+Shift+P on macOS) opens a box with a text field and a list of commands in the middle of the window
  (#1157, PAL-001). Type a few letters of a name or of its group and the list keeps the commands that fit, best first
  (PAL-003); with an empty field the ones you used last come first, up to ten, then the rest by group. The list holds every
  **Global action** of the keymap with the key it has now (a key you changed shows, an action with no key shows none, PAL-002)
  and the commands that features add (a command can be limited to where it makes sense: a note is open, the editor has the
  keyboard, text is selected, a folder is known, PAL-005). While the editor has the keyboard it opens the Insert, Link and
  thesis menus and the thesis buttons by name, also with the toolbar hidden (KEY-090).
- **Keys** in the box (PAL-009): ↓ ↑ or Ctrl+J / Ctrl+K move by a line, Ctrl+Shift+J / Ctrl+Shift+K by a group, **Enter** runs the
  command and closes the box, **Esc** closes it, Ctrl+Shift+P again closes it too. They are the list-window actions of the
  Keybindings tab (`list.next`, `list.prev`, `list.next_group`, `list.prev_group`, `list.open`, `list.close`). The box is a
  modal dialog: no other shortcut works while it is open (KEY-038), and the keyboard goes back to where it was.
- **Steps** (PAL-010 to PAL-015): a command that needs an answer asks it in the same box instead of a dialog of its own: a line
  of **text** (the default selected), a **choice** from a fuzzy list, or a **folder** of the vault (the root first, hidden folders
  and the add-ons folder left out). Everything works by keyboard; **Esc cancels the whole flow** and nothing is written until
  the last answer. The recent commands are kept on this computer, not in the vault (PAL-003).
- **New note** (Ctrl+N, #1156, PAL-020 to PAL-023): asks in the same box first the **name** (empty is "Untitled", numbered when it
  is taken; the name is made portable as always and a `/` is not a path), then the **folder**. The folder starts at the folder of
  the open note, else the folder selected in the file list, else the vault root, so Ctrl+N, Enter, Enter makes "Untitled" next to
  the open note. The note opens with the cursor in it; Esc at either step makes nothing. While the box is open no other key works
  and Ctrl+N again does nothing. One function, `note_create::create`, makes every note (Ctrl+N, the file list's New note, red
  links, templates, boards, drawings) and runs the after-create hooks of folder rules (PAL-024 to PAL-028).
- The focus timer's key moved to **Ctrl+Alt+P**, because Ctrl+Shift+P is the palette's (KEY-074).

## Selecting and copying text

- Text can be selected by dragging in the views that show it: the reading view (across its blocks, tables and code),
  tickets and forge items, chat messages, mail, feeds, lists, panels and dialogs. A double click selects a word, a
  triple click a line. A plain click does what it did before (it opens, follows, folds or ticks); only a drag selects.
- Ctrl+C (macOS: Cmd+C) copies the selection. It never takes the key from a text field or the editor that has the
  keyboard.
- The right-click menu has **Copy** and **Select all**. Select all takes the whole note, the one chat message, the open
  item with its comments, the open mail message, post or event, or what a list or panel shows; rows and cards also have **Copy line**. A menu that a thing
  already had keeps its entries and gets these in a group below them.
- The text is copied as it is shown: table cells are separated by tabs, a formula is its source. Drawings and graphs
  have no text to select, and hidden passwords and keys stay hidden. Nothing that was marked is left
  out of the copy because it was scrolled out of sight.

## Find and replace in a note

![The find bar over a note: every match shaded, the current one stronger, "3 of 12" in the bar](userguide/z_media/screenshots/find-bar.webp)

- Ctrl+F (macOS: Cmd+F) opens a find bar between the toolbar and the text of the note, in the editor and in the reading view. A selection of one
  line becomes the text to find. Every match is shaded behind the text, the current one stronger with an outline, and the bar counts them
  ("3 of 12", "No matches", or the error of an invalid pattern). Enter or F3 (macOS: Cmd+G) goes to the next match, Shift+Enter or Shift+F3
  (Cmd+Shift+G) to the previous one, with wrapping; Esc closes the bar and leaves the cursor on the match. Each pane has a bar of its own.
- Buttons next to the field: **Match case** (`Aa`), **Whole word** (`ab`), **Regular expression** (`.*`, the syntax of the Rust `regex` crate)
  and **In selection** (`[ ]`: only inside the selected lines, kept on the same words while you edit). The first three are shared by all notes
  until Shale closes.
- Ctrl+H (macOS: Cmd+Opt+F) while the text box has the keyboard adds a **Replace** row. **Replace** (Enter in the field) replaces the current match
  and selects the next one, **Replace all** (Ctrl+Enter) replaces every match in one undo step. With the regular expression on, the replacement takes `$1`,
  `${name}`, `$&`, `$$`, `\n` and `\t`; otherwise it is literal. Elsewhere, and in the reading view, Ctrl+H does nothing (the keyboard moves with Ctrl+0 to Ctrl+9, unless you give "keyboard one place to the left" that key).
- In the reading view the bar searches what you see (the text of a link, not its target; no `**` or `[[ ]]`), so its count can differ from the editor's.
- Vim-style editing keeps `/`, `n` and `N`, which run on the same match engine.

## Keyboard only: sidebar, file list and vim-style editing

![The Keybindings tab of the settings](userguide/z_media/screenshots/keybindings.webp)

- Ctrl+0 puts the keyboard in the left sidebar (the file list), Ctrl+1 to Ctrl+9 in the Nth pane in screen order; F6 / Shift+F6
  cycle through the panes. In vim normal mode (and in every main view) Space w h / Space w l move it one place to the
  left / right (through the panes and the sidebar), Space w j / Space w k to the next / previous pane. Ctrl+Shift+E opens
  the file list with the open note selected: j / k go from file to file, Shift+J / Shift+K from
  folder to folder, l goes into a folder (it opens it, or steps into it when it is open) and h out of it (it closes it, or goes to
  its parent), Space opens or closes a folder, Enter opens a file, Shift+I inserts a link to the file into the open note.
  The two actions "keyboard one place to the left / right" are still definable and have no default key.
- The Keybindings tab has a filter field (Ctrl+F or `/` focuses it): it keeps the actions whose name or
  keys fit what you type, such as `ctrl+h` or `F6`, hides the groups with no match and says "No
  action matches" when nothing does. Change, Add, Clear and Reset work on the rows shown; Reset all still
  resets every action.

  ![The Keybindings tab filtered by ctrl+h](userguide/z_media/screenshots/keybindings-filter.webp)
- Every shortcut of this section can be changed in Settings → Keybindings; a key that another
  action already uses asks “Overwrite it?” (Yes takes it from that action and leaves it without a key, No
  changes nothing; Enter answers No), and a binding can be a sequence of keys. While you record, a note
  under the keys says which action they would clash with.
- Ctrl+PageUp / Ctrl+PageDown (macOS: Cmd+Opt+← / Cmd+Opt+→) switch to the previous / next tab of the focused pane, also from the file list and from
  mail, calendar and Feeds; after the last tab comes the first.
- In the search results j / k go from hit to hit and Shift+J / Shift+K from file to file (in the mail and posts groups from group to group; Ctrl+J / Ctrl+K do it too). While the search box still has the keyboard, Ctrl+J / Ctrl+K choose the next / previous hit one by one, as in the pickers, and Enter opens it (NAV-076).
- **Markdown preview** (Settings → Editor, or the eye icon in the top right of the editor;
  off by default): every line is drawn rendered, with headings at their size, bold, italic,
  strike and code without their markers, links as just their text, and only the line the cursor
  is in (and, with "Raw lines around the cursor", that many lines before and after, or all the
  lines of a selection) shows the raw markdown. The note stays editable; links still open with a
  click and task boxes still tick (a task away from the cursor is drawn with a painted checkbox in place of its
  `- [ ]`, and a list item with a dot, filled and hollow by level, in place of its `-`, `*` or `+`, EDIT-016). A **table** away from the cursor is drawn as a real grid (also
  in the reading view): borders, a bold header row, aligned columns, formatted cell text, long
  text wrapping in its own column. Click a cell to edit it right in the grid (Tab, Enter and
  their Shift versions move between cells, so do the arrow keys at the edge of a cell's text;
  Esc leaves; one undo step), or turn that off in
  Settings ("Edit table cells in the grid") or per table (a button at the grid) to edit the raw
  rows instead. Drag the borders to resize columns and rows, the edges to resize the whole table;
  a double click on a border makes all columns (rows) the same size. Hover the grid for buttons
  that add a row or column and delete the hovered row or column. Toolbar formatting of a
  selection across cells formats each cell on its own; while a cell is edited in the grid the
  toolbar formats the cell's text (the line buttons are greyed out) and the change is part of
  the cell's undo step. **Shift+arrow keys** select a rectangular block of cells (Shift+Right then
  Shift+Up gives 2 by 2; the arrows select text first and go on to cells at the edge of the text):
  the selected cells are highlighted, the toolbar's inline buttons format all of them, Delete and
  Backspace clear them (one undo step each editing), typing goes into the block's top left cell,
  and a plain arrow key or Esc ends the block.

  ![The Markdown preview](userguide/z_media/screenshots/editor-preview.webp)

  ![A table as a grid, with its buttons](userguide/z_media/screenshots/table-grid.webp)

  ![A table cell edited in the grid](userguide/z_media/screenshots/table-cell-edit.webp)

  ![A block of 2 by 2 cells selected with Shift+arrow keys](userguide/z_media/screenshots/table-cell-block.webp)

  ![A table in the reading view](userguide/z_media/screenshots/table-reading.webp)

- **Vim-style editing** (Settings → Vim, off by default): notes open in normal mode. h j k l, w b,
  W B, 0 $, Home End (and Ctrl+Home, Ctrl+End), gg G move; `:12` jumps to line 12; `/text` searches and n / N go on; i a I A o O
  start typing, Esc stops; x deletes a character; `dd` deletes the line (onto the clipboard,
  `p` puts it back below); a number before a motion or command repeats it (`3j`, `5w`, `2dd`,
  `3x`, `2p`, `d2w`, `2d3w`), and the status bar shows the keys typed so far; `d`, `c` and `y`
  take any motion (`dw`, `c$`, `y2j`, `dG`; `cw` changes the word only, `cc` the line, `D` and
  `C` to the line end, `Y` the line) or a text object (`ciw`, `daw`, `ci"`, `di(`, `da[`, `ci{`;
  also quotes `'` and backtick, `<>`, and in visual mode `viw`); one operator is one undo step;
  **Ctrl+O** and **Ctrl+I** go back and forward in the jump list that `gg`, `G`, `:12`, `/`, `n`
  and `N` fill (100 places per editor; Ctrl+O is the quick switcher again outside normal mode);
  v and V select with the same motions, d cuts, c cuts and types, and y copies to the
  clipboard, p pastes; `gt` follows the link under the cursor like a click (a note link or a web
  address); **Shift+K** (definable, for example as Space P) previews the link under the cursor in a floating frame like neovim's hover: a note as the reading view draws it (from the heading of the link), "Note does not exist yet" for a missing one, a picture, or for a web link the page's title, description and the start of its text, loaded in the background (https only, 30 s, 1.5 MB, kept per address while Shale runs). Moving the cursor, typing or Esc close it; Shift+K again moves the keyboard into it (j / k, ↓ / ↑, Ctrl+D / Ctrl+U, PageDown / PageUp scroll, Enter opens the link like `gt`, Ctrl+Enter opens it in a new pane on the right, Esc gives the keyboard back to the editor with the cursor where it was). The frame is 640 x 480 points at first; its four edges and corners are dragged to resize it, and the size is a setting (`link_preview_width`, `link_preview_height`, Settings → Editor, with Reset size) that every preview uses (EDIT-037). **Preview the link at the cursor** (a command without a default key) opens the same preview with or without the vim-style keys. A web link to a page of the server of an add-on that declares a link source shows that add-on's card in the preview (on hover, Shift+K or the command; kept in memory only, #1584). `u` undoes and Ctrl+R redoes, up to 200 steps per note (an insert session
  from i to Esc is one step; the history is shared by all tabs of the note and kept in the vault
  for 30 days by default (a setting of the undo histories cache, see Data usage), so `u` works
  after a restart too). The status bar shows NORMAL, INSERT, VISUAL or V-LINE.
- In normal mode (and in a calendar, Feeds, … tab) **Space Tab** goes back to the note or sub-app
  this tab showed just before, and again to come back, like vim's alternate file. Space is the
  leader key of its own list in the Keybindings tab; **Space f f** (and Space f g) work in every main view, not only in normal mode: the editor in normal mode, the reading view, mail, calendar, Feeds, tasks, graph; not while a text field has the keyboard, under a dialog or in a drawing (scope "Main views" of the Keybindings tab; in the mail view the mark of a message is **x**, Space is the leader); **Space f f** opens a window to find a file by its
  name (it never creates a note, unlike Ctrl+P); **Space f g** searches the text of notes, mail
  and posts (and the chat messages the window has loaded) in one list grouped by source (`*` and `?` are wildcards); the vim keys themselves cannot be rebound.
- **Choose the sources of the search** (the sidebar search, Ctrl+Shift+F, and `Space f g`): a prefix at the start of
  the query limits it (`f:` notes, `m:` mail, `s:` posts, `c:` chat, also combined: `fm:`), and a button per source with its
  count (**Notes 12 · Mail 20+ · Posts 4 · Chat 3**, a switched-off source is counted, in grey) lists only that source on a
  click (again: back), or goes in and out of the default selection on Shift+click. Tab / Shift+Tab step through the
  sources. The default selection is saved; the letters are in Settings → Search.
- **Query language** (#597, user guide: *Search syntax*): the search over everything reads what you type as one language:
  `AND`, `OR`, `NOT` (upper case only; `-x` is NOT), parentheses, two terms side by side are AND. Terms are text (a run of
  plain words is one phrase), `#tag`, `status:doing` (any front-matter property), `path:Folder/`, `due:<+7d` / `due:overdue` /
  `due:2026-12-01`, `links:[[Note]]`, `blocked` and `blocking` (from `blocked-by: [[A]], [[B]]`), `orphan` (no link in or out) and `no-backlinks` (nothing links to it; a link to itself, a red link, an outside link and a link to an image or other non-note file do not count, drawings count like notes). Fields select notes and
  text finds the lines inside them. A query that is not valid (an open parenthesis, `due:soon`, `priority:urgent`, too long)
  is underlined with its reason, nothing runs and the last list stays. Mail and posts take only text and their own fields
  (`from:`, …): for the others the search says "Mail: `status:` not supported" under the source buttons. A search has a
  work budget: when it is used up the list is partial and says "Stopped early, narrow the query".
- **Search syntax** (user guide: *Search syntax*): the sources read the same text differently. **Notes** look for a run of
  plain words as one piece of text inside a line, ignoring case, with `*` (any characters) and `?` (one character) as wildcards.
  **Mail and posts** (full-text index) need all the words in any order, ignoring case and accents; every word matches the start of a word
  (`meet` finds "meeting", #491), `"phrases"` stay exact, a wildcard only cuts the word (`mee?ing` is `mee*`) and a word that starts with one is dropped; `AND`, `OR`, `NOT`
  and `-` are operators of the query language and mail and posts take only words side by side. Fields limit a word in mail (`from:` `to:` `cc:` `subject:` `body:`) and posts (`from:` `text:`
  `body:` `in:` `context:` `link:` `date:`) and are plain text in notes. The mail view's own search reads the text
  the same way as mail here (#490).
  ![The search window of Space f g: notes with the found text marked, mail and posts under them, and the count buttons](userguide/z_media/screenshots/picker-search.webp)
  ![The search in the sidebar with the same groups](userguide/z_media/screenshots/sidebar-search.webp)
- **The filter form** (QUERY-021…QUERY-027, #599): a **⚙** button next to the search box of the sidebar and of the picker opens a form that builds the query: **All of** / **Any of**
  and rows (tag is, property is, due, is blocked, is blocking, is an orphan, has no backlinks, in folder, links to, text contains), each with a **not** switch, added with **+ Add filter**. It writes the box's
  text and the list follows at once; what you type in the box fills the form. **Advanced** shows the text with the live count of matches; a query that is more than one
  level of AND or OR is "too complex for the form", is left as it is and Advanced stays on. The last Advanced choice is remembered (`search.advanced`). The same
  widget has sort rows (field, asc or desc, drag to reorder, `dependencies` without a direction) for the lanes of a board. Keyboard: Ctrl+Shift+G opens it, Tab walks it, Esc closes an open list or menu first, then the picker. The tag, in-folder, property name and property value fields suggest the tags, folders, names and values of the vault (QUERY-029, #631, #676): all alphabetically when empty, narrowing as you type, ↓/↑, Enter, Tab or a click take one, Esc closes the list.
  ![The picker with the filter form open: All of / Any of, a tag row and a property row](userguide/z_media/screenshots/picker-form.webp)
  ![The sidebar search with the same form](userguide/z_media/screenshots/sidebar-form.webp)
- **Hits of notes are shown rendered** (#483): a found line is drawn with the editor's own inline rendering (bold, italic,
  strikethrough, highlight, code, links and wiki links by their shown text, tags in their colour, a task with a painted checkbox,
  a list item with a painted dot, a heading without its `#`), in the picker and the sidebar, and the **found text is marked** in
  raw and rendered lines (also a wildcard match, over its whole length). Mail and post hits stay plain text with the words
  of the query marked (where a word of the text starts with them). Settings → Search → "Hits of notes" (`search.hit_display`): follow the editor (default: rendered with
  the Markdown preview on or the note in view in the reading view, raw otherwise), raw, or rendered. Each hit's rendering
  is made once and kept, a hit shows at most 120 characters.
  ![Settings → Search: the sources, the look of the hits of notes and the prefix letters](userguide/z_media/screenshots/settings-search.webp)

## Drawings

![A drawing with the style panel](userguide/z_media/screenshots/drawing.webp)

- Hand-drawn style sketches, saved as standard `.excalidraw` files.
- Going through a drawing by keyboard: once the board has the keyboard, arrow keys and Tab move a ring over the shapes and along
  the cables, Enter selects and goes into a device or group, Space adds to the selection, Esc goes back a level, the menu key opens
  the menu there, Shift+arrows, +, - and F move, zoom and fit the view, and a line names the keys that work now (#1804).
- Styling by keyboard: Style… in the menu of a selection puts the keyboard into the style panel; Tab walks it, Esc goes back to the
  drawing with the selection kept (#1804).
- Moving and resizing by keyboard: the arrows move what is selected by 1 (Shift: 10), Ctrl or Cmd with an arrow resizes it from
  its top left corner; cables follow, and a held key is one undo step (#1804).
- Connecting by keyboard: `C` (Connect…, also in the menu) lists the ports of a device and then where the cable can go, fitting
  and free ports first, with search; on a cable it moves one end (#1804).
- New shapes by keyboard: choose a shape, arrow, line or text tool and press Enter; it goes on free room beside the selection
  (#1804). Freehand drawing needs the pointer.
- Copy, cut and paste within a drawing, between drawings, and from and to Excalidraw, with labels,
  groups and pictures; a cut deletes only after the clipboard has the content.
- A right-click menu on the drawing (also the menu key and Shift+F10): cut, copy, paste, duplicate, delete, group,
  ungroup, select one of a group, to front or back, style, edit text, the two ends of a line or arrow,
  select all, fit to view, coloured cables, undo and redo, each with its key. A click on a selected group goes one
  level into it, but never into a device of the shape library (a double-click does).
- A device of the shape library is a box with a picture of its kind, and a mark and tint that say whether it is a
  source, in between, a sink or support.
- A device of the shape library cannot be taken apart: Ungroup keeps its group, and a single part of it is not moved,
  resized, deleted, copied or reordered by itself; its text and look can be changed.
- Drawings of the Obsidian Excalidraw plugin (`.excalidraw.md`, compressed or not) open in the
  drawing editor too, and are saved in the plugin's own format, so Obsidian keeps reading them.
  Links like `[[Drawing.excalidraw]]` and embeds `![[Drawing.excalidraw]]` find them.
- Links inside drawings: type `[[` in a label or text for note suggestions, `[[p ` for people
  and `[!` for the file picker, just like in notes. A shape or text with a link gets a small ↗
  mark; click it (or pick **Open link** in the right-click menu) to open the note, Shift+click on the mark for a new tab.
- Links in drawings and canvases count like links in notes: the linked note lists the drawing
  under Backlinks, and the graph shows the connection. Renaming or moving a note updates the
  links in drawings and in canvases too (a canvas file node's path and the `[[links]]` in its text
  cards and in the labels of its groups and arrows; nothing else in the canvas file changes, EDIT-190). The
  pictures of an Obsidian Excalidraw drawing (`.excalidraw.md`) are links too: renaming or moving one takes the
  drawing's entry along, and the picture's backlinks list the drawing.
- Pictures in drawings show up: pictures of Obsidian Excalidraw drawings (from the vault) and of
  excalidraw.com files (stored in the file), also in drawings embedded in notes and in PDF
  export.
- Tools on keys 1–0: hand, select, rectangle, diamond, ellipse, arrow, line, pen, text, eraser.
- The style panel sets stroke and fill colours, fill style, stroke width, outline pattern,
  sloppiness, corners, label font, size, colour, background and alignment, opacity, and the
  order of shapes.
- Double-click a shape, line or arrow to label it (Enter does the same for the selected one); the label of a line or arrow rides along in the middle of it when it moves. Lines and arrows snap to shapes and follow them when shapes move or are resized, also arrows made in Excalidraw or the Obsidian plugin. On a device from a shape set, an end takes the nearest port.
  Hold Shift to keep lines at 45° steps.
- **Straight cables** (#1790): hold Shift while you drag a shape, and it goes where its cable runs at a multiple of 45°. The
  shape holds there until you pull clearly away, and a second cable can lock at the same time. *Straighten connection* (menu,
  command palette, a key of your own) does the same by the least move, and slides on a short way to straighten a second cable.
- **Curves and bends** (#1756): a line or arrow with round edges is drawn as a curve. A selected line or arrow shows its points;
  drag one, or pull a new one out of a piece, with the mouse or with the keys. *Remove bends* makes the selected cables straight.
- What is selected stands out along its own edge: a shape along its outline, a line or scribble
  along its whole length, text and pictures around their frame; a group or device gets one frame
  around the whole. A selected line or arrow lies above everything while it is selected, and the
  ports it ends at are marked; a selected device shows its cables too, weaker. The file keeps its
  order.
- *Cables in one hue per kind of wiring* (the arrow beside *Coloured cables*, the menu or the
  command palette): a shade of the kind's hue for each cable, read from the ports at its ends, with a
  legend of the hues in use; the last choice is kept as a setting. Not every pair of hues can be told
  apart by everybody, so the legend and the shades help. Settings → Drawings sets how a drawing
  opens and the colour of each kind (nine named colours or your own as `#rrggbb`), with samples of
  the shades and a hint when two kinds look alike; open drawings follow at once.
- *Coloured cables* (a button at the lower left, or the command of the same name) shows every
  cable, a line or arrow with an end on a port, in a colour of its own; cables at neighbouring
  ports and cables that cross or run close differ. The file is not changed, a colour you set
  yourself stays, and a PDF export has the colours while the switch is on.
- Zoomed far out, a device from the shape library shows its picture and its name large in place of
  the port texts; the file, clicks and exports stay as they are. *Signal way tints* (in the
  right-click menu, the command palette and the settings) takes the tints of the devices away in the
  view; their marks stay.
- Select several shapes (Ctrl+click or Shift+click, Cmd on macOS, or a frame around them) and the whole selection gets one resize
  box: drag a corner to scale every shape, line, arrow, scribble and free text in it from the
  opposite corner (past it, the selection turns over); one undo takes it back. A single line or
  arrow keeps its end handles. A device from the shape library and a picture keep their proportions
  (Shift resizes them freely; other shapes keep theirs with Shift). No text of a device is stretched:
  its ports stay round on their edges, and it stops where its smallest text would be under 4 points.
- "Auto arrange" untangles a diagram; "Spread out" and "Pull together" change the spacing.
- **Device shapes** (#1646): the draw.io add-on, not installed by default, brings libraries of devices with their ports: Extron, and
  general shapes for IT, audio, lighting and building automation. Libraries of your own lie in `.shale/shapes` of the vault.
- **Shape panel and picker** (#1722, SHAPE-018 to SHAPE-022): a panel at the right of the board lists the shapes of the shape
  libraries as a tree (library, family, shape) with picture, name, description, ports and article number, with search and filters,
  the shapes on the board, recent ones and favourites. A click or a drag puts a shape into the drawing; the key `I` opens the
  search at the pointer. What is folded, starred or switched off is kept on this device. On the
  board a run of alike ports has one heading and only numbers at its ports (SHAPE-102).
- **Update shapes** (#1778, SHAPE-017, SHAPE-114 to SHAPE-119): devices that are already in a drawing take over the newer state of
  their shape, only when you ask. A list says per device what changes, ports that are gone first; texts, elements and cables that
  you made stay, ports keep their places, and the whole update is one undo step. It is used by keys alone. In the right-click menu
  and the command palette.

### Obsidian canvases

![A canvas shown read-only](userguide/z_media/screenshots/canvas.webp)

- Obsidian Canvas files (`.canvas`) open in the drawing view: cards with their colours, groups,
  file and web cards (click them to follow), and the arrows between cards with their labels. A file
  card shows the note's title and first lines (or the section it names), a picture card the picture,
  and the cards are drawn in the order of the file (EDIT-184).
- Opening one asks whether to convert it. **Convert** makes an editable drawing
  `Name.excalidraw.md` next to it (Obsidian opens it with the Excalidraw plugin); **Open
  read-only** just shows it. Converting does not change the canvas file (a rename that fixes its links does, EDIT-190). Opening the canvas again
  offers the drawing made before.
- Tick "Always convert canvases when opening them" (also in Settings → Drawings) to skip the
  question.

![The question when a canvas is opened](userguide/z_media/screenshots/canvas-convert.webp)

### Diagrams of an add-on

- An add-on can declare a file format of diagrams (`[[file_formats]]` in its manifest, ADR-0083, EXT-340 to EXT-387). Its files open
  in a tab of their own (view only, unless the add-on and the kind of file allow changes; draw.io's `.drawio`, `.dio` and `.drawio.xml` do, see its entry above): the pages (tabs or a menu), zoom (buttons, **+**, **-**, **0**,
  wheel, pinch), **Shift+arrows** to move the view, **Page up**/**Page down**, a layers menu for this tab, the add-on's notes (about the file, and apart those about the page shown), "Open in <program>" when the format
  names one, and Reload; the file is read again by itself when it changes on disk, keeping the page, the view and the layers.
- Hover shows the tooltip and the link of a shape, a click follows the link: a page of the diagram, a web or mail address (the
  rules of a link in a note) or a note of the vault; never a path outside the vault. Pictures are decoded off the window's thread.
- Looking at a file never writes it, and a view-only tab never writes, renames or deletes it. Without the add-on a file shows a note with "Enable <add-on>" (or the
  reason it cannot open) and "Open with the system's program"; `Name.format.png` and `.svg` stay pictures. The texts are in
  English and German. This needs an add-on that provides a format; Shale itself reads none.
- **Embeds and exports** (EXT-388, EXT-389, EXT-470, EXT-391 to EXT-395): `![[x.drawio]]` shows the first page of a diagram file and `![[x.drawio#Page name]]`
  the first page of that name (an unknown name is said in words), in the editor and the reading view, with the size of every
  embed (`|300`, `|300x200`); a click opens the tab at that page, and so does a link `[[x.drawio#Page name]]`. Pages are read once
  for a file at a version of the add-on (kept in memory only, never in the vault) off the window's thread, and only for an embed
  that is shown (a bounded number are held at once). The built-in PDF, the LaTeX export and the site show the page too (as a picture, a PNG next to the `.tex`,
  an SVG file); a diagram that cannot be had is a sentence in the report of the export, never a hole and never a failed export.
  Without the add-on a file is what it was (an unknown file, or the picture for `Name.x.png`).
- **The links and texts of these diagrams count** (#1439, EXT-363, EXT-471 to EXT-476): in the background the add-on is asked for the
  texts and links of every page, so a `[[note]]` in a diagram (or a link field naming a note or file of the vault) is a backlink of
  that note, an edge of the graph (a missing target a red node) and a line of the Outgoing panel of the open diagram, and the search
  finds a diagram by a text, with the name of its page; a click on such a result or backlink opens the diagram **at that page**. What the add-on answers is kept in Shale's cache folder by the digest of the
  file and the add-on's version, so a start of Shale with nothing changed asks no add-on, a rename or move costs no new run, and an
  add-on that is switched off takes its diagrams out of every list. Reading only: **links inside a diagram are not rewritten** when
  a note is renamed or moved; the message names the diagrams that still point to the old name (and "and N more").

## To-do list across all notes

![Tasks](userguide/z_media/screenshots/tasks.webp)

- Every `- [ ] task` from every note in one list. Ticking a task off saves it in its note.
- Filter by text or `#tag`, show done tasks, or only tasks with a due date
  (`📅 2026-12-01` or `due:2026-12-01`).

## Focus timer

![The focus timer](userguide/z_media/screenshots/focus-timer.webp)

- **A pomodoro-style timer** in the right sidebar (#799, FOCUS-007): pick a preset, press **Start**, and the phases run one
  after the other (25 min work, 5 min break, endless; also *50/10* and *10 min with a break of 30 s*). The widget shows
  the phase, the time left, the round and the next phase, with Pause / Resume, Skip and Reset; while it runs the status bar
  has "Focus 24:10 · Write", and a click on it shows the widget (FOCUS-008). **Ctrl+Alt+P** starts, pauses or goes on (no default key
  on Windows, where Ctrl+Alt plus a character is AltGr: use the command palette or set a key), **Ctrl+Shift+S** skips (FOCUS-014). The timer keeps its time over a restart, on this computer, outside the vault
  (FOCUS-006).
- **At the end of a phase** one notification says what ended and what comes next (the notification center, NOTIF-111,
  FOCUS-016; a click shows the widget), a sound plays (Shale's chime, an audio file of yours, or none: FOCUS-009, FOCUS-013), and a
  phase with the overlay on **dims the whole window** with the phase, the time left, an optional picture of yours and
  **Skip break** (Esc too; FOCUS-010). The overlay only covers the window: autosave runs and typing is not lost
  (FOCUS-011).

  ![The break overlay](userguide/z_media/screenshots/focus-break.webp)

- **Settings → Focus timer** (FOCUS-012): the sound and its volume, and the presets: any number of named phases (down to
  seconds), each work or break, with its own sound (none, the chime, or a file chosen with the one file picker), the
  overlay on or off and a picture for it; a number of rounds or endless.

  ![Settings, Focus timer](userguide/z_media/screenshots/settings-focus-timer.webp)

## Templates

- **Note templates** (TPL-001 to TPL-012, #1150, ADR-0068): a Markdown note in `templates/notes/` of the vault is a template; the
  `template:` block of its properties (`name`, `kind`, `folder`, `filename`; `key` and `capture` are for the capture of a later
  version) is taken out, and the rest is filled in. Placeholders: `{{title}}`, `{{date}}`, `{{date:YYYY-MM-DD}}` (`YYYY` `YY` `MM`
  `DD` `HH` `mm` `ss`), `{{time}}`, `{{cursor}}`, `{{selection}}`, `{{clipboard}}`, `{{link}}`, `{{prompt:Label}}`, `{{prompt:Label|a|b}}` (a
  choice) and `{{prompt:2}}` (an earlier answer again). There are no scripts (TPL-060): each value is written for the place it lands
  (a safe one-line value in the properties, no way out of a link, a heading or the folder, `/`, `\` and `..` out of a file name) and
  is never read for placeholders again. A file over 256 KB, not UTF-8 or with a NUL is not offered and named in the template problems of Settings → Templates.
- **Capture** (TPL-030 to TPL-038, #1151): a template of `kind: capture` with a `key` is one key of the **Capture** menu (the action `capture.open`, Ctrl+Shift+N); its `capture:` block (`target: new-note`, `heading` with `file`, `heading` as a path and `position`, or `journal` with `file` and `date-heading`) says where the text goes, and a note or heading that is missing is made. A small window shows only the new text; Done writes it (one undo step in an open note, atomically in a closed one) and goes back to where you were, Cancel and Esc write nothing. `shale capture <key> [text]` starts it in the running Shale; `shale capture --list` lists the keys for the shell completions. The window follows its note when Shale renames or moves it (TPL-098); a note that was there and is gone gets no second note, the window says so and keeps the text.
- **New note from template ▸** in the file list's menus (below the list: the top of the vault or the template's own folder; on a
  folder: that folder), grouped as **Vault** (with its folders as sub-menus), **LaTeX** (the starters of TEX-071) and one group for each
  source of shipped templates; the questions are asked one after the other (the name of the note first, when the template uses
  `{{title}}`; Esc makes nothing), the note is named by the file name pattern (a number on a clash, never replaced; a template's own `filename` is the whole name, without the date prefix of new notes, TPL-090, so the weekly note and its capture meet in one note) and opens with the
  cursor at `{{cursor}}`. **Insert template ▸** in a note's ⋯ menu puts a template at the cursor in place of the selection, as one undo step.
- **Shipped templates** (TPL-020 to TPL-025): ✎ makes **your copy** in `templates/notes/<group>/` (with `template-origin` and
  `template-base`) and opens it; the copy replaces the original in the menu; ↺ and **Restore original template** put it in the trash;
  **A newer original of this template exists** shows the changes and lets you keep the copy or take the new original; a copy stays your
  own template when its source is gone.
- **Folder rules** (TPL-040 to TPL-044, TPL-046, #1152): **Settings → Templates** gives a folder a template; a note made in it with Ctrl+N or
  New note starts from it after the template's questions (Esc makes nothing), the nearest folder's rule wins and covers the folders inside, a
  template you chose or a capture keeps its own, and an import, sync or add-on never gets one. A rule whose template is gone does nothing
- **An add-on may bring note templates** (`[[templates]]` in its manifest, #1148, EXT-127, EXT-153, TPL-065): they appear as a group of **New note from template** while the add-on is on, and are edited as your own copy with **Restore original** like any shipped template. A template may need one of the add-on's publishing targets (`needs_sink`): it is offered only while that target is switched on for the vault in Settings → Add-ons → Publishing; while it is off the menu shows **<group> templates: set up <add-on>…** (it opens that page; its **×** hides it on this computer), and the template's page options (`front_keys`) are left out of a new note. A note made from an add-on's template never has `publish` or the target's property; the text is untrusted (256 KB a file, 64 a package).
  and says "template not found". The page also lists the template problems and the hints you dismissed for good.

- **A question for people** (TPL-089, TPL-067 to TPL-069, PAL-041, #1203): `{{people:Label}}` asks "Who?" with a fuzzy list of the person
  notes of every address book (or a typed name), again and again until Enter on an empty field; a person picked once is not offered again,
  and the answer is one line per person, the template line's prefix (`- `) repeated, each a link to the person note.
- **Contact groups** (PPL-039 to PPL-046, #1314, #1183): a note in an address book with `type: group` or a `members` list of links to person notes
  is a group, not a person. A person's card lists their groups as links (PPL-040). **Insert group…** (command palette) and the question for
  people of a template (groups are listed marked "(group)") ask whether to insert the link or all its people, which is a **group block**
  `> [!group] [[Team A]]` with a `> - [[Person]]` line for each member (PPL-041, PPL-042), with tick boxes if you choose them or the template line has one (PPL-080). Two groups of one name are listed with their address books. When the members of a group change, or a member's
  note really changes (not a `created`, `modified`, `updated` or `synced` stamp), the blocks in the notes that link to the group are marked:
  `~~[[Anna]]~~ (removed 2026-12-14)`, a green `(added …)` line at the end, a yellow `(changed …)` line, the word in the app's language, only the
  latest state per person (PPL-043 to PPL-045). Open notes change in their buffer as one undo step, closed ones are written in a background
  job, only notes the vault's backlinks name (PPL-046). A switch, Close and "back to the start screen" wait for the updates that run or wait, as
  they wait for a sync (SYNC-129: a block line that two computers marked differently is settled by day and meaning, anything else is a
  conflict copy); what could not be done is named in a message, or at the end of the program written to the recovery folder (PPL-057, #1431).
- **Text typed in an open dialog is kept** (DATA-033, #1509): the capture window (also one opened from the answers of a template's questions or a text handed in), a question asked in the command palette (once something is answered or typed), the event dialog, the formula builder, a rename, a new folder, the details of a Paperless upload and the "Lift headings?" question refuse a switch, Close and "back to the start screen" while they hold what you typed (a message names the dialog; a vault that has loaded waits for the dialog), and the end of the program, a close or a logout, writes the text to the recovery folder as `open-dialog.txt`. What is typed in account dialogs (calendars, mail, feeds, add-on sign-in, "Turn on sync") and the import dialog is never written. No other dialog replaces such a dialog (DATA-036, #1519): dropped files, a paste that asks, a click on Settings and F1 are refused with a message that names the open dialog.
- **A close that would lose text is held** (DATA-037, #1533): when a text can be saved neither to its file nor to the recovery folder (a full disk), closing the window is cancelled and a dialog lists every such text with its reason. **Try again**, **Save a copy elsewhere…** (a new folder in a folder you choose, never into one that is there), **Close without them** (asked twice, naming what is lost) or **Cancel**. The window can always be closed. A text that was put into the recovery folder or a copy is not written a second time at the end. Texts come before the chat's question about held messages. A logout asks nothing; the macOS app menu's Quit cannot be held.
- **Meeting notes from calendar events** (TPL-081 to TPL-088, PAL-042, PAL-043, CAL-043 to CAL-047, #1215): `{{event:title}}`,
  `{{event:start:HH:mm}}`, `{{event:attendees}}`, `{{event:description}}` and their kin ask once for an event of today (on now or next
  first; Tab opens a planner by day, week or month, and a search finds events a year back and ahead), read from the calendars as Shale has
  them. The note keeps `event:` and a snapshot of what it wrote, so **Update from event** later asks only about what really changed, key by
  key and person by person (new people: Add or Skip; people no longer invited: strike through, remove or keep), and never touches a line
  you wrote. Replies are the exception: after a calendar loads, the reply words on the attendee lines and the group block lines of the note
  follow an event with a later `LAST-MODIFIED` by themselves, lines you edited stay (TPL-097; it needs a server or program that moves that time
  when only a reply changes, which Radicale does not do by itself). An event counts as declined only when every address of yours declined (Settings → Add-ons → CalDAV → **Your other addresses**).
- **Event details and links to events** (TPL-108 to TPL-110, CAL-055 to CAL-057, #1725, #1726): `{{event:details}}` writes a line for
  each thing an event has, above all the **Join** link, and **Update from event** keeps the lines current. `shale://event/…` links
  (the **When** line, **Copy link** on the event card) show the event in the calendar of the sidebar; exports, mail and chat keep
  their words only.
- **Insert template merges the front matter** (TPL-076 to TPL-080, #1211): a key the note already has with another value is asked about
  (Keep, Overwrite, and Add for lists), keys of add-ons and publishing marks are never touched, Esc writes nothing, and the whole insert is
  one undo step.
- **Completion while writing a template** (EDIT-295 to EDIT-298, #1207): in a note below `templates/notes/`, `{{` lists the placeholders,
  `{{date:` the format letters with today's date as an example, `{{prompt:` the earlier questions by number, and the `template:` and
  `capture:` blocks complete their keys and values; a `{{word}}` that is no placeholder is underlined.
- **Drop-ins** (TPL-099 to TPL-103, #1617): a template of `kind: insert` (every one in a folder `Drop-in`) goes into the open note at the
  cursor or in place of the selection, as one undo step, with its headings following the level of the place; nothing is written when the note
  is closed, changed or in conflict after the questions. **Insert template** lists the drop-ins first and the new-note templates in a sub-menu.
  A drop-in with a key is in the capture menu (**Ctrl+Shift+N**, group "Into the open note", greyed with no note open for editing), and
  `shale capture <key>` puts it into the open note.
- **Example templates** (TPL-070 to TPL-075, TPL-087, #1206, #1617): **Create vault with examples** on the start screen makes a new vault with
  24 templates in three folders: eight for new notes (Person, Meeting, Daily, Weekly, Project, Follow-up, Book or article, Trip), twelve
  drop-ins and four captures, their note folders and folder rules; **Settings → Templates → Add the example templates** adds what is missing
  to a vault you have, never overwriting (a vault with the older `Examples/` keeps those). Placeholders for them: `{{week:start}}`,
  `{{week:end}}` and the date letters `GGGG` and `WW`; a selection or clipboard of several lines stays inside a quote.

  ![New note from template with the group New notes](userguide/z_media/screenshots/new-note-examples.webp)

## Kanban boards

![Boards](userguide/z_media/screenshots/boards.webp)

- A **board is a note** with `type: board` in its front matter, so it stays searchable, linkable and readable in other
  apps. Its lanes are `##` headings; under a heading `query:` (the query language of the search: `AND`, `OR`, `NOT`,
  `#tag`, `status:doing`, `due:`, `path:`), `sort:` (`priority desc, due asc`), `drop:` (`status: doing`) and
  `done: true` and `cards: shared` (a lane that shows every match and takes no card from the other lanes, #726) lines, and `- [[Note]]` lines that pin cards in that order (a file name with `#`, `^`, `|` or brackets is pinned as a link with its path, and a pin that finds no note is named in its lane, #637). `cards: every-lane` shows a card in every lane
  it matches (else it is in the first), `card-shows: due, status, priority, tags` chooses the chips of the cards. Lines
  the board does not know stay as they are, and a hand edit of the file changes the view.
- **Space b** (`main.boards`, definable) opens the boards, a main-area tab with a strip of every board of the vault and
  **+ New board**, which writes a note with one starter lane. Lanes are added, renamed, moved and deleted in the view
  (**⋯** menu of the lane), which rewrites the file; a double click on a lane's heading opens its settings: the filter and
  sort form of the search, the `drop:` property, "Cards here are done" and "Shared".
- A lane fills itself from its query on the background search worker, so the window keeps drawing; when a note changes
  only the lanes it can change ask again. A lane whose query is wrong shows the reason in its heading and stays empty.
- A **card** is a note (or a drawing, with its picture) with chips: the due date (red when past), the status, the
  priority and the tags. Cards sort by `created`, `modified`, `due`, `priority` and `title`; a note without a value comes
  last either way. A pinned card is only in the lane that pins it.
- **Drag a card onto a lane** (the card follows the pointer, the lane and the place are marked, Esc cancels, a drop outside the lanes does nothing): the lane's `drop:` property, or the one its simple query says (`status:doing`), is written into the card's front matter (`modified:` stays, a checked save, an undo step in an open note). A lane without a drop property pins the card at the place it was dropped (`- [[Note]]`); the order of the `[[links]]` is the manual order, and a card is unpinned in the lane it came from.
- **From the file list** (BOARD-035 to BOARD-037): a note or drawing dragged from the file list onto a lane is dropped as a card is (the property, or a pin); a folder onto a lane pins its notes and drawings (also below, in path order, skipping the cards already on the board; nothing is written into them); a folder onto the empty board or **+ Add lane** makes a lane `query: path:Folder/`. The lane and the place are marked, a text says what the drop does, Esc cancels, and a drag over the file list still moves the file.
- **Keys and long boards** (BOARD-033, BOARD-034): with a card selected, **Alt+Shift+→ / Alt+Shift+←** (`board.card_next_lane`, `board.card_prev_lane`, definable) move it to the next / previous lane like a drop below that lane's pinned cards; the card stays selected and in view. A card dragged near the top or bottom edge of a lane scrolls the lane, near the left or right edge of the board scrolls the board, faster the closer it is.
- **Dependencies**: `blocked-by: [[A]], [[B]]` in a card's note (and `due:`, `start:`). A card is **blocked** (a red chip) while a blocker exists and is not done: `status: done`, or a card in a lane marked `done: true` (the query words `blocked` and `blocking` use the status only). Selecting a card draws **arrows** to its blockers and to the cards that wait for it (a blocker that is not on the board is named on the card). `sort: dependencies` is a topological order with **step numbers** (`step 1`, `step 2`, `step 3a`, `step 3b` for parallel cards; ties by earlier due day, higher priority, title); a **cycle** is marked "circular" and listed last. The ▾ menu next to **+ Add lane** has the preset **My dependency chain** (`query: blocked OR blocking`, `sort: dependencies`). **Blockers from the board** (BOARD-040 to BOARD-046, #677): the peek has **Blocked by** and **Blocks** lines with a ✕ each and **+ Add blocker** / **+ Add blocked card** fields whose list of notes (board cards first) the search worker finds; the selected card has a link handle to drag onto another card (hint "A blocks B", Esc cancels), and a right click on a card has **Add blocker…**, **Add blocked card…** and **Remove blocker ▸**. The waiting note's `blocked-by:` is changed in place (other blockers and lines stay, `modified:` stays, one undo step, the last blocker removes the line); no self-block, no duplicate, a cycle is allowed with a hint; names `[[ ]]` cannot hold are written as a markdown link, which `blocked-by:` reads.
- A click selects a card and opens its **peek**, an editor of the note in a window the size of the link preview
  (drag the title, resize the edges; Esc, ×, or a click outside it closes it, #639) with a **Priority** control that changes the front matter only. Ctrl+Click
  or Enter opens the note in a tab; the arrow keys move the selection.

![The peek of a card](userguide/z_media/screenshots/board-peek.webp)

![The settings of a lane](userguide/z_media/screenshots/board-lane-settings.webp)

The settings stay open until closed (✕, Esc or the ⋯ button; a click outside keeps them, #632), and the tag field shows its suggestions:

![A lane's tag field with the list of the tags of the vault](userguide/z_media/screenshots/board-lane-complete.webp)

![A selected card with arrows and a lane in dependency order](userguide/z_media/screenshots/board-dependencies.webp)

![The peek of a card with its Blocked by and Blocks lines and the field that finds a blocker](userguide/z_media/screenshots/board-blockers.webp)

## Notes and drawings without links

![Unlinked notes](userguide/z_media/screenshots/unlinked.webp)

- The **Unlinked notes** tab (the ribbon icon of two circles with a broken line, after Keymap) lists the notes and drawings that no link connects (NAV-072, #725). A switch shows one group at a time: **Orphans** (no link in or out) and **No backlinks** (nothing links to the file; it may link out). It uses the rule of the search words `orphan` and `no-backlinks` (QUERY-031): a link to itself, a red link and a link to an image, a PDF or another file do not count, a link from a drawing does. Notes and drawings below the vault's **source folders** (the folders that outside sources fill: saved chats, Zammad tickets and contacts, the web clipper's folder and the saved posts; the person's own address book and the Import dialog's folder are not) and the notes imported from a mail or an event (the property `imported`, IMP-076; older notes without it stay) are left out of both groups and of the search words, as are the notes and drawings below the vault's template folders (`templates/notes`, `templates/tex`; #1357; without a count), and a line says how many files the list leaves out (NAV-076, #891).
- A third entry, **To approve**, lists the values that wait for your answer (a property two computers set differently, new data of a source, marked group lines), with answers one by one or several at once and undo (NAV-083 to NAV-085, PPL-060 to PPL-069, #1499).
- The sort button orders by **date changed** (the default, newest first, or oldest first) or by **name** (NAV-073). *Date changed* is the `modified:` property of the note (the day its body was last changed, VAULT-046), else the file's time; a drawing uses the file's time.
- A click on a name opens the note or the drawing; with none, the view says so. The list is made once per state of the vault and only the rows in view are drawn. The tab comes back after a restart with its switch and sort (NAV-074).

![The To approve list](userguide/z_media/screenshots/to-approve.webp)

## Linked notes and the graph

![Graph](userguide/z_media/screenshots/graph.webp)

![The graph as year rings](userguide/z_media/screenshots/graph-rings.webp)

![The filter of the graph](userguide/z_media/screenshots/graph-rings-filter.webp)

- The right sidebar shows backlinks, unlinked mentions, outgoing links, the outline (headings with their formatting and numbers, as in the editor) and a local
  graph of the open note.
- **Graph views** (#1140, LINK-070 to LINK-047): several graph tabs, each with its own name, layout, filter and follow pin (the side panel's graph is a view too); **Sync** with pull and push of the filter and layout between open views; views saved in the vault as `.shale/graphs/<id>.json`, autosaved after 2 seconds, saved at once with Ctrl+S, with the last 20 versions listed and restorable in **Open** → **History**, and forgotten from the **Open** menu; the old vault settings `graph_layout`, `graph_filter`, `graph_follow` move into the first view. The four numbers of the filter stay vault-wide.
- **Search in the graph** (#1343, LINK-077 to LINK-084, NAV-082): every graph view has a search field in the line above the graph (`/` or Ctrl+F jumps to it) that takes the query language of the search and shows only the notes that match, with a ring round each hit. The term, its kind and its **Depth** are part of the view's look (saved with the view and its versions, a step of Back and Forward, not copied by Pull and Push). The hits are the roots of the depth walk (depth 0: only the hits; a multi-source walk through the notes the filters let through, and through tags with all tags on), unlinked hits stay, the 500-node limit keeps the hits first, and the line above the graph says “No notes match”, “n hits hidden by the filters” or “showing n of m hits”. The search runs on the shared search worker in a queue of the view's own, after the 150 ms debounce of the search; the graph is built once for an answer that changed the hits, and the nodes that stay keep their places. Hovering a hit shows its first three matching lines with the heading above each, a click opens the note at the first match. A row of kind buttons (Notes, and one for each add-on that declared note types) and the add-on's prefix letter search only that add-on's notes; Mail, Posts and Chat are not offered. The sidebar search has a **Graph** button (“Show in graph”) that hands its text, prefix and soloed tab to the graph view in front, the first that is open, or a new one; greyed for Mail, Posts and Chat.
- **Back and Forward for the graph's filter** (LINK-054, LINK-055, #1139): every graph view keeps its last 50 changes of the filter (a year, a month, a note type, the undated notes, the focused month, Show all, a note left out or brought back) in memory; the buttons **←** and **→** at the start of the line above the graph (tooltips “Back: Year 2023 off”, grey when there is nothing) and two entries in the right-click menu of every graph undo and redo them, one step at a time; a new change drops the undone steps; zoom, pan, layout and switches are no steps; a note left out is a step of the view it was done in and Back toggles only that note; a pull or a restored version starts a new history. Over a graph, Alt+← / Alt+→ and the mouse's back and forward buttons do the same and do not go back through the notes.
- **Filter from the graph's right-click menu, and a type filter** (LINK-048 to LINK-050, #1138, #1132): the right-click menu of every graph (on a note and on the empty area) has **Filter** → **Time** (**Years**, **Months**) and **Type**, every entry a check box with its number of notes; a click switches it and the menu stays open; an entry that no note of this graph has is greyed out but still a switch. The filter panel has the same switches for the note types (one for each type of the vault, the types of add-ons that are on included, notes of other types under **Other**; missing notes keep **Show missing notes**), with **All** and **None**; a type that is off takes its notes out before the 500 notes limit (the newest in the rings, the most linked in the force layout), is kept per graph view as the types that are off, counts in “Filter (N off)” and is copied by Pull and Push. The side panel's popup button is **More filters** now.
- **The graph shows at most the 500 most linked notes and comes to rest** (LINK-029, PERF-013, PERF-014, #1105): a vault graph or a local graph with more than 500 notes draws the 500 with the most links (missing notes and drawings count like notes; the open note of the local graph always stays, its neighbours come before farther notes; a tie is broken by the note's key). The line above the graph says how many are hidden and has **Show all N** / **Show only the 500 most linked** (kept in the Graph tab, `show_all`, not a setting); the side panel has a small "+N hidden". The movement is a run of at most 400 steps that cools down (150 gently after a change, 120 after a drag) and then stops, with no repaint at rest and an ending zoom to fit; typing or saving a note neither rebuilds nor moves the graph (`Vault::index_epoch` stays), and a changed link or note keeps the places of the notes that stay and moves them only gently.
- **Leave notes out of the graph** (LINK-030, #1114): a right-click on a node of the vault graph or the local graph offers **Open** and **Leave out of the graph** (missing notes and drawings too; not the open note of a local graph). A note left out and its links are gone from both graphs before the depth is walked, the unlinked notes are dropped and the 500-note limit counts, so the local graph of a ticket no longer reaches every other ticket through a person they all link to. The line above the graph (which wraps in a narrow pane) has **N left out** with **Bring back** per note and **Show all again**; the side panel's graph has the list in the menu of its empty area. Kept per vault in `.shale/settings.json` (`graph_left_out`, so it follows the vault to other computers); a rename or move of the note or its folder in Shale carries the entry along; a change restarts the movement gently, in full when a quarter of the links went away.
- **Year rings: a second layout of the graph** (LINK-031 to LINK-033, #1066): the menu **Layout** in the line above the graph (in the side panel's graph: its right-click menu) switches to rings: each calendar year is a ring of twelve month parts, January at the top and clockwise, the newest year innermost, a note at the day of its `created:` date (else its `YYMMDD_` name prefix; never the file time); notes without a date lie beside the middle, the open note of the local graph in the middle, years without notes only widen the gap; many notes of one month lie side by side without overlap; the places are fixed (nothing moves or is drawn at rest, a drag pans); the choice is the vault's `graph_layout` setting.
- **A filter for the graph** (LINK-034 to LINK-036, #1066): the button **Filter** above the graph (the side panel's graph: its right-click menu) is a panel that stays open: a switch for each year (with its number of notes) and month and for the notes without a date, **All**/**None**, the notes with the most links (10, adjustable) each with a tick box that leaves the note out of the graph (LINK-030) or brings it back (it stays in the list when left out), and, for the year rings, the limit on the links of a busy note (more than 20: only the newest 10; both numbers adjustable; the line above the graph counts the hidden links; the open note of the local graph shows all). A year off closes its ring, a month off stays empty in its place; the filter comes before the 500 notes limit; a click on a year on a ring switches it off. The choices are the vault's `graph_filter` setting.
- **Weeks and days on the year rings, and a click on a month** (LINK-038, LINK-039, #1136): zoomed in far enough (by the width of a month on the screen, so the side panel follows by itself) a month of a ring shows its calendar weeks (“W7”, ISO 8601 with weeks from Monday; with the calendar's `week_starts_monday` off the weeks start on Sunday and week 1 holds 1 January; a week across two months is cut at the border) and, further in, its days; lines and numbers fade in. A click on a month of a ring, also an empty one, filters to that month of that year (`graph_filter.focus`; button “Filter: March 2025”, “filter: March 2025” in the side panel) and zooms to it; Esc, **Show all months** in the filter panel or a click outside the rings shows all again. When the weeks or days show, the notes of a week or day spread across its slice in a small grid instead of piling up along the ring (LINK-057, #1136): the places are worked out when the zoom crosses a level (none, weeks, days) or the graph changes, never in a frame inside a level, and the notes move there in one smooth move, then rest.
- **Labels of the year rings: start dates, a sticky time label, clicks that zoom in, a − for zooming out** (LINK-073 to LINK-076, #1251): a week label shows the date it starts (“W50 · 7 Dec”, “KW 50 · 7. Dez.”; the first day of the week by the calendar setting, each part of a week cut at a month border its own date, where the week is wide enough); a time label at the top edge (“2025 · December · W50”) says where the view is while the ring's own labels are off the screen (worked out when the view moves, never by an idle frame); a click on a year, a month name, a week or a day zooms to it in one smooth move, then rest (a month keeps its month focus, a week or a day changes no filter; a click on a year no longer hides it, the Filter does that); a **−** in front of a label says its click zooms out.
- **Year rings by the created or the modified date** (LINK-056, #1131): the menu **Rings by: Created / Modified** next to **Layout** (the side panel's graph: its right-click menu) puts the notes on the day they were made or last changed (`note_props::modified_day`: `modified:`, an import's `updated:`, else the file time); the filter's years and months and the month focus follow it. A view's own setting (`rings_by` in its file under `.shale/graphs/`), copied by Pull and Push. A save that only stamps `modified:` makes no graph again for Created, and one graph after the typing settled for Modified.
- **The graph tab follows the open note** (LINK-040, LINK-041, #1137): a pin button in the line above the graph (off by default, the vault's `graph_follow` setting, accessible name “Follow the open note”) makes the graph move to the note you open in any pane and centre it, lit as the open note is (in the year rings its ring and month), without changing the filter or the zoom: one smooth move, then rest (a hand pan or zoom ends it, a note the graph does not show moves nothing). Off keeps the view as it is. **Show all** (in the place of Fit) fits everything again and clears the month focus of #1136; the side panel's graph is unchanged.
- **Colours of the graph: Off, Type, Age, and three dots** (LINK-051 to LINK-053, LINK-067, #1132, #1066): a menu **Colours** in every graph view (the side panel's graph: its right-click menu) fills the notes with the colour of their note type (a legend of the types in view, the colour in front of each type switch of the filter) or by their age from the selected note (a blue and orange scale from "more than a year before" over the same day to "more than a year after", grey for no date, a legend and a tooltip such as "3 weeks before today"); the mode is part of the view and saved in its file, not copied by Pull and Push. Every `type:` value of the vault is a type of its own with a stable colour (200 values at most). The three dots (⋯) open **Graph settings…**, and the four numbers left the filter popup for Settings → Graph.
- **Tags in the graph: tag nodes and tag forces** (LINK-058, LINK-059, LINK-068, LINK-069, #1135): the switch **Tags** of the filter (off by default, part of the view's filter) adds one node `#tag` for each tag, a rounded square in the stable colour of the tag, joined to its notes by thin, faint lines (one for each note, never between two notes); a graph with an open note can show all tags, those of the open note, or those of it and its linked notes, and while all show, a tag is one step of the local graph's depth. Tags are no notes for the 500 limit. The button **Tag forces** (force-directed layout only) chooses tags, each with a strength 1 to 10, whose notes are pulled towards the centre of that tag's notes: one centre for each tag and step, no lines, with or without the tag nodes, the layout still comes to rest and a change restarts it once; saved with the view and copied by Pull and Push. In the year rings only the tag nodes show, in columns beside the rings, and the button is hidden.
- **Note types and their colours for the graph** (LINK-060 to LINK-066, EXT-157, EXT-158, #1132): a registry of note types (note, drawing, board, person, mail, event, clipping, chat, missing note, other) tells what a note is by its file, the graph or its `type:` property; an add-on can declare types in its manifest (`[[note_types]]`, data only: a name, the `type:` value in the add-on's own namespace and a slot of the colour scheme; bad or taking-over entries are skipped and named). Every colour scheme, light and dark, has ten type colours that read against its background and, for the first eight, are told apart with colour blindness. The new **Graph** tab of Settings gives every type a colour picker with **Reset** (kept on this computer, also for an add-on that is off), and holds the graph's own numbers (the link limit and the length of the list of the most linked). The graph fills its notes with these colours under **Colours: Type** (LINK-051).
- **The outline shows where you are** (LINK-028, #1089): the entry of the section in view is highlighted, in the editor and in the reading view, while you scroll
  (the last heading at or above the top of the visible text; nothing while the text above the first heading is there). It is drawn in the theme's selection colour with a bar at its left edge, and a screen
  reader gets its selected state. A long outline scrolls by itself to keep that entry in view, but not while you scroll the outline. After a click on an entry that entry is the
  highlighted one, also for a short last section that cannot scroll to the top, until you scroll the note. With panes side by side it follows the pane the outline shows.
- **Numbered headings** (LINK-014, CFG-042): the headings of a note show a number before their text, `#` 1, `##` 1.1, `##` 1.2, `#` 2; the note's title is the title line above
  the text (below), not a heading, so a `#` is numbered like the others. The numbers are only drawn (muted), never written into the file: in the editor, the Markdown preview, the reading view, the outline, the link preview and
  the PDF. Settings → Editor → "Number headings" (on by default) switches it for every note; a note's front matter
  `numbered-headings: true` or `false` (also `yes` / `no`) overrides it for that note.
  A note that is a chapter of a thesis book shows the book's numbers (`2.1`, an appendix `A`) in all of these places, as the export prints them (BOOK-025, #749).
- **Properties as a summary and a card** (EDIT-060 to EDIT-064, CFG-050 to CFG-053): the reading view draws the front matter as a card by the type of the note instead of raw
  lines: an e-mail as a mail header (sender, date, to / cc, subject, tag chips), an event with its time, place, attendees and a repeats badge, a Word import as one page chip
  (`A4 · 2.5 cm margins · 11 pt`), any other note as key and value rows. Ids, `print-*` settings and the keys Shale writes for itself (`event-data`, `event-stamp`, …) are left out, a ▸ toggle shows every property, and people with a contact
  note are links. `properties::summary` gives the one line for a folded view (`email · Anna Müller · 2026-11-12 · #work #mail`). Settings → Appearance → "Properties in the editor"
  / "Properties in the reading view": folded, card or raw (defaults: folded in the editor, card in the reading view). In the editor a note's front matter starts folded, to its summary line or, with the setting card, to the typed card of the reading view (a click on it opens the lines), unless the setting is raw (EDIT-081, EDIT-084). The date of an e-mail card and the start of an event card are links: a click shows that day in the calendar (EDIT-108). **Links in values** (#1063, EDIT-218): a value that is a `[[wiki link]]` (one or a list), a Markdown link to a note or an `http(s)` address is drawn as a link in the card's rows, subject and place and in the folded line; a click opens the note (Ctrl or middle click: a new tab; a missing note is red as in the body) or the address through the same opener as a link of the body.
  **Typed properties** (#742, ADR-0051, EDIT-178 to EDIT-180): a property has a type, declared for its name in Obsidian's `.obsidian/types.json` or inferred from its value (checkbox, number, date, date and time, list, text). The **Edit** button of the reading view's card turns each row into its widget (a box, a number field, a text field, list chips with a ✕ and an add field, an ISO date field with the calendar's month picker and a time field; EDIT-181); a change writes only the lines of that property (`properties::write`), as one undo step, and sets `modified:`. Each row has a type button (your choice is kept in the vault's `.shale/settings.json` as `property_types`, never in Obsidian's `types.json`, which wins for a name it types; EDIT-183), a ⋯ menu with Delete property, and the card ends with **Add property**, whose name field completes from the property names of the vault's notes (EDIT-182). The folded card of the editor (Properties in the editor: Card) has the same Edit button and widgets (EDIT-187).
- **A type change converts the value where that is safe** (#809, EDIT-182): choosing a type for a property row also writes the value as that type when nothing is lost (`3` a number, `yes`/`true` a checkbox, one value a list of one item, an ISO date a date; anything else stays as written and the row says why), in one undo step.
- **Created, modified and priority** (VAULT-045 to VAULT-047, VAULT-067 to VAULT-070, #600, #1131): every Markdown note Shale saves gets `created:` (the first save, never
  changed) and `modified:` (the last save that changed the body; a change of the properties alone does not move it) in its front matter,
  as ISO 8601 times with the time zone. The first save of a note without `created:` takes its best known date (an import's `date:`, the
  `YYMMDD_` name prefix, the month folder of an add-on note) before the time of the save, one reader serves the file list, the boards and the
  graph (an import's `date:` and a ticket's `updated:` count where `created:` and `modified:` are missing), and a note Shale makes gets
  both dates when it is made. A blank note, drawings and other files are left as they are. `priority:` takes `highest`, `high`,
  `medium`, `low` or `lowest` (another value is ignored) and shows in the folded properties line. The file list's Created and Modified
  sorts read these properties, then the `YYMMDD_` prefix and the file time. Edits outside Shale are noticed at the next save from Shale.
- **Title line and date prefix** (VAULT-025, CFG-043): above line 1 a note shows its title line, its file name without `.md` and without a
  leading date prefix `YYMMDD_` (`261117_Plan.md` shows `Plan`); editing it renames the file and keeps the prefix. Tabs and the PDF title show the name without the prefix; the file
  list and links keep the full name, so the list sorts by date. A note with a `title:` property shows it instead (title line and tab), and editing the title line changes the property, not the file name (VAULT-052); the `[[` suggestions and the quick switcher also find a note by that title and by the title line, and write `[[note|Title]]`; a bare `[[Title]]` does not resolve by title, and labels are not rewritten when a title changes. Settings → Editor → "Date prefix for new notes" (on by default) names a note made by Shale
  (new note, red link, quick switcher, new drawing) `YYMMDD_<name>.md` with today's date; a red link `[[Plan]]` that makes `261117_Plan.md` is rewritten in the note to
  `[[261117_Plan|Plan]]` so it still reaches it. Imports and daily notes keep their names.
- **Portable names** (VAULT-026, VAULT-027, VAULT-028): every file and folder name Shale makes works on Linux, macOS and Windows. A name you type for a new note, folder or drawing, or
  a rename (also from the title line), never fails for its characters: `< > : " / \ | ? *` and control characters become `-`, a trailing dot is dropped, a Windows device name like `CON`
  gets `_`, and the name is cut to 200 bytes; the toast says so ("Saved as `a-b.md`: `:` is not allowed on Windows"). A red link `[[Plan: v2]]` is rewritten to the name its note got.
  Names Shale makes itself (imports, the people notes, the media folder) stay within 127 bytes. Existing files are never renamed by this. **Settings → Vault → Check names for Windows
  and macOS…** lists, from a background job, the files and folders of the vault that would break there (forbidden characters, trailing dot or space, device names, names over 200
  bytes, paths over 240 characters, names that differ only in letter case or in Unicode normal form) with the portable name for each; **Rename** does one, **Rename all…** all of them after a question,
  through the usual rename, so links are rewritten, and a name that is taken gets ` 2`, ` 3`. `.git`, `.shale` and `.trash` are skipped.
- **Renaming, moving, the trash and restore off the window's thread** (VAULT-072, VAULT-076): the window saves what is unsaved, then names the move at the top while the files are moved and the links updated. Open notes and text files can be written in meanwhile and their tabs switched; everything else waits. Text unsaved for longer than the autosave limit is also put into the recovery folder (DATA-042). Only the wait for a running sync can be cancelled.
- **An interrupted rename or move is finished** (VAULT-075): before anything moves, Shale notes in its data folder which files move and which links change (no note text); if that note
  cannot be written, nothing moves. After a crash or a power cut the next start finishes the links and names the notes; nothing is deleted. While source folders are being moved, closing
  waits and then closes by itself ("Close now" beside it), and a vault switch waits, with Cancel (VAULT-074).
- **Lift headings on paste** (EDIT-038): pasting text whose headings are all `##` or deeper opens "The pasted text has no # heading. Lift its headings?" with **Lift** and **Paste as it
  is** (Esc pastes as it is); text without headings or with a `#` is pasted at once.
- **Heading levels bar** (EDIT-115 to EDIT-117, rabalyn/shale#457): a note whose headings skip levels (`##` first, or a `#`
  followed by a `###`) gets a thin bar above the text, in the editor and the reading view: "Headings: no level 1 heading",
  "Headings: level 2 is skipped" (up to the deepest level found; code, math blocks and front matter hold no headings). When
  the highest heading is deeper than `#`, **Move all up by X** moves every heading up by the same X in one undo step (`u` in
  Vim-style editing too); a gap that is left stays named. The **×** hides the bar for that note until Shale quits.

![The heading levels bar](userguide/z_media/screenshots/editor-heading-bar.webp)
- **Embedded notes** (LINK-019, #737): `![[Note]]`, `![[Note#Heading]]` and `![[Note#^id]]` on their own line show the note, the section or the block rendered in a frame in the reading view, with a link to the source; cycles and more than 3 levels are a placeholder, a missing target too. The built-in PDF (also of a book), the LaTeX, the Word and the site export write the text of an embedded note out where the embed stands (#766). The site writes out only the notes it publishes (#1503, SITE-106): an embed of a note that is not published is one phrase, “Embedded note not available”, with no name, and so is a query block's list, which names only published notes; the names are said in the publish summary's warnings only.
- **Block IDs and block links** (LINK-009, #736): `^id` at the end of a block (or alone on a line after a table or quote) is dimmed in the editor, hidden in the reading view and dropped from every export; `[[Note#^id]]` and `[[#^id]]` scroll to the block; `[[Note#^` completes the IDs of that note and offers the blocks without one: picking it writes a new `^id` there (one undo step, the normal save). A `[[Note#^id]]` link goes to its block in the LaTeX export, the PDF of a book and the site (#756).
- **Heading links scroll** (LINK-015): `[[Note#Heading]]`, `[[#Heading]]` and `[text](Note.md#Heading)` open the note with the heading at the top of the view, in the mode the tab is
  in: the cursor on the heading line in the editor, the reading view scrolled to it in the reading view. The heading is found ignoring case, spaces and inline markup
  (`## **Plan** v2` matches `#Plan v2`); a missing one opens the note at its top and says so. The outline's entries do the same.
  While typing `[[Note#` or `[[#`, the suggestions list that note's headings (indented by level, with their numbers, filtered by what follows the `#`) and insert the plain text of the one you pick (LINK-016).
- **The `[[` and `![[` list offers every file** (EDIT-001, EDIT-201, #1001): after `![[` every file of the vault, after `[[` notes and drawings first and the other files after them, matched fuzzily on the file name (`post`, `Post` and `pqr` find `261202_Post-quantum readiness - status report.pdf`), without needing a `.` in the query. An entry shows its kind (`PDF`, `Picture`, `Video`, `Audio`, `Drawing`, `Base`, the extension for others) and its folder when two listed files share a name; a pick writes the shortest link that finds it.
- The vault graph shows every note. Red dots are missing notes and green ones are drawings.

## The ribbon and the sidebars

- **App icon**: three slate plates stacked on a dark square. The window shows it in the title
  bar, taskbar or Dock; the Linux download's `install.sh` puts the desktop file and icons in place for the app menu
  and the Wayland taskbar (see the README).
- The icons of the ribbon (the narrow bar on the left) can be dragged into any order. A line
  between two icons shows where the icon lands; Esc, or letting go anywhere else, cancels. The
  sidebar toggles at the top and bottom and the settings button stay where they are.
- The right sidebar is a stack of **views**. Each view has its own menubar of panel icons
  (Backlinks, Outgoing links, Outline, Graph, Calendar, History, Thread, Focus timer) and shows the panel of the selected
  icon, so several panels can be open at once.
- Drag a panel icon over the content of the right sidebar: the area lights up ("Drop to open
  this icon in a new view") and dropping makes a new view below it. Drag icons from one
  menubar to another, from a view to the ribbon (it then is a shortcut that shows the panel
  below the views) and back. Icons that are no panels, no views of the left sidebar and not Mail (Feeds, Calendar, Graph, …) cannot go to the right
  sidebar: the pointer shows "not allowed" and nothing changes. Taking the last icon out of a
  view removes the view. Esc cancels a drag.
- **Files, Search and Tags on either side** (LAY-020 to LAY-027): drag the icon of Files, Search or Tags from the
  ribbon to a right menubar or the right sidebar's content, or from a right menubar back to the ribbon. On release
  Shale asks **Move or copy?** (Move takes it from the side it came from; Copy shows it on both sides; Cancel or Esc
  changes nothing). Right-click the icon for **Move to / Copy to the right (left) sidebar** instead of dragging. A copy
  shows the same state: one file tree, one search. If the left sidebar's view has moved, it shows the next one (or says
  none is left); Ctrl+Shift+F shows Search where it is. The places are kept in the settings (`sidebars`).
- **Mail in the right sidebar** (LAY-028 to LAY-032, rabalyn/shale#610, ADR-0038): Mail is placed like Files, Search and Tags
  (drag and **Move or copy?**, or right-click **Move to / Copy to the right sidebar**). The pane is a compact companion
  of the Mail tab: the accounts, the folders with their unread counts, and the message list with the unread state. A click
  on a message opens it in the Mail tab (the tab is opened when there is none). The pane keeps its own account, folder,
  selection and scroll, so the sidebar can show the Inbox while the tab shows another folder; the mail data and the syncs
  are shared. A copy keeps the Mail icon in the ribbon, which still opens the tab; the left sidebar never shows Mail.
- **Calendar in the right sidebar** (LAY-029, LAY-033, LAY-036, rabalyn/shale#610, ADR-0038): Calendar is placed the same
  way (drag and **Move or copy?**, or right-click **Move to / Copy to the right sidebar**), apart from the Calendar panel.
  The pane is a compact companion of the Calendar tab: a small month (‹ › and Today, today marked, a dot under the days
  with events) and under it the agenda of 14 days from the chosen day, all-day events first, each with its time and title.
  A click on a day moves the agenda there; a click on an event opens it in the Calendar tab (opened when there is none) with
  its details. The pane has its own month and chosen day, separate from the tab; the events and the sync are shared. It says
  when there is no calendar, when nothing is coming up and while the calendars load.
- **Feeds in the right sidebar** (LAY-034, LAY-035, LAY-037, rabalyn/shale#610, ADR-0038): Feeds is placed the same way. The
  pane is a compact companion of the Feeds tab: the accounts, a feed picker (the home timeline first) and the posts as small
  rows (author, age, who boosted it, the first two lines of text, the number of pictures; a content warning stays closed).
  A click on a post opens its conversation in a Feeds tab (the active one, else one of that feed, else a new tab). The pane has
  its own account, feed and scroll, separate from the tab; the accounts, the posts and the fetches are shared. It asks for
  the first load of what it shows like the tab does (so it fills without a Feeds tab), loads no older pages and checks for
  no new posts (only feeds open in a tab are checked). It says when there is no account, while the feeds or the feed load
  and when a load failed or there is nothing yet. Reading, reacting, writing and saving stay in the tab.
- Drag the border between two views up or down to change their heights (they start equal; a
  view never gets lower than a small minimum).
- A middle click on the **Mail**, **Feeds** or **Calendar** icon opens that view in a new tab.
- **An icon for an add-on that is in use** (EXT-417, ZAM-127, #1091): an add-on with a view of its own (Zammad) that is
  switched on, has an account and is used by the open vault has an icon in the ribbon, with the name and one of Shale's icons
  from its manifest. A click shows the view, a middle click opens a new tab; it is moved, removed and restored like the others,
  and keeps its place while it is away. No add-on is started for it.
- Right-click an icon (in the ribbon or in a view's menubar) for a menu: **Remove from the
  ribbon** / **Remove from this view**, **Restore …** for every icon removed earlier, and
  **Reset layout** (the default icons, order, heights and sidebar widths). The last icon of the ribbon cannot
  be removed. Panel shortcuts in the ribbon have their own glyphs, not those of the Graph and
  Calendar buttons.
- The layout (icons, heights, removed icons) and the widths of the left and the right sidebar (drag their borders) are kept in the settings.
- **F1** (or Settings → Help → **Open user guide**) opens the user guide, itself a Shale vault:
  The guide is built into the program, which unpacks it once per version into its data folder (a
  copy you edited is not overwritten) and opens it at "Start here". This works in every build on
  every system; the release also has it as `shale-userguide-<version>.zip` and, to print or read
  anywhere, as one PDF, `shale-userguide-<version>.pdf`. The start screen has the same as a button,
  **Open user guide**, and the sample vault ("Create vault with sample notes", the box of Create…) is this
  guide, unpacked into the folder (DEV-020, VAULT-021). A copy you changed, added to or deleted from is found
  by the SHA-256 of each file against the built-in table; F1 then asks **Open my copy** (default) or **Restore
  the original**, which moves your copy aside as `userguide-<version>.edited-<date>` and unpacks the original
  (DEV-050). Settings → Help also has **Restore user guide…** and **Open user guide in…**, which unpacks the guide
  into an empty folder you choose and opens it there as a known vault (DEV-051, #687).
  **Recent actions for bug reports** (DEV-155 to DEV-158, #1266): the switch Settings → Help → Troubleshooting → *Keep recent actions for bug reports*
  (off by default) keeps the last 300 actions of the last two minutes, as event log lines without note text, typed text or note names, in
  memory only (never on disk, never sent); they are forgotten when the vault closes or changes and when the switch goes off.
  **Copy recent actions** shows them in a window to copy into a bug report; the feedback dialog of #1096 will attach them.
  **`shale --dev`** (DEV-150 to DEV-154, #1265): the normal window that also writes the event log (every kind, no note text, typed text or
  note names; `--dev=content` adds them for that run) to a private file `<cache>/shale/dev-logs/<UTC date-time>.jsonl`, which stops at 50 MB
  (last line `{"kind":"truncated"}`); the ten newest logs are kept. The `flow.*` spans (DEV-026) go into it by name and phase. A bar says
  "Dev logging on" while it runs; at exit a `coverage` line and a short text on stderr count the blind spots (kinds never logged, input
  frames and clicks with no visible result).
  **Online** (#831, BUILD-050 to BUILD-053, SITE-088): every release also has the guide as a website,
  `shale-userguide-site-<version>.tar.gz` (the program's own site export of the guide with its publishing settings,
  built by Hugo with Pagefind search), and GitHub Pages serves every version that is not archived at
  <https://rabalyn.github.io/shale/guide/<version>/> (`/guide/` and `/guide/latest/` lead to the newest, the keymap page
  stays at <https://rabalyn.github.io/shale/> and links to the guide, which links back). The pages have a version
  switcher in the top bar that reads `/guide/versions.json` when the page is viewed (the same note in another version,
  else its start page). At 80 % of the 1 GB Pages limit an issue names the oldest versions to archive in
  `docs/userguide-versions.toml`; above the limit the deployment stops; nothing is removed by itself. A landing checks
  that the guide builds as a website (`scripts/userguide-site.sh --check`, DEV-062).
  **Preview of `main`** (#1085, BUILD-057, SITE-098): the Pages workflow also builds the guide of `main` in a read-only
  job of its own and publishes it at <https://rabalyn.github.io/shale/guide/dev/>, listed last in the version switcher
  as unreleased. Its pages say they are the unreleased development version and ask search engines not to index them.
  `/guide/latest/` stays the newest release; while no release has a guide, `/guide/` leads to the preview. A failed
  preview build does not stop the deployment of the keymap and the release guides, and a rerun of a failed deployment
  works (the Pages artifact is named after the attempt).

![The right sidebar split into two views: Backlinks above, Calendar below](userguide/z_media/screenshots/sidebar-split.webp)

## Calendar

![Month view](userguide/z_media/screenshots/calendar-month.webp)

- A calendar in the right sidebar (small month) and as a big tab, with Month, Week and Day views
  in three sizes.
- Local calendars (`.ics` files, for testing; with sample events) and **CalDAV** calendars
  (for example Nextcloud). Each CalDAV calendar has its own automatic sync interval (15 minutes
  by default). **CalDAV is an add-on** (#1023, EXT-197 to EXT-199): the program `shale-source-caldav` ships next to Shale and is on by
  default; it reaches the server only through Shale and never sees the password, which is kept once in a login of Settings → Add-ons
  (Logins) that CardDAV can use later too. CalDAV calendars of an earlier version move to it by themselves at the first start. A
  calendar whose add-on is off or not installed stays in the list and in the sidebar's Calendar pane, dimmed, with a note and a
  button that opens the add-on's page.

![Week view and event details](userguide/z_media/screenshots/calendar-week.webp)

- Click an event to see its details: when, how it repeats, where, organizer, attendees,
  categories, reminders and notes. **Edit** and **Delete** work for local and CalDAV calendars. Delete asks first ("Delete
  “Title”?"), and a copy of the event is kept in `calendar-trash` in the data folder. A CalDAV
  save or delete that cannot be sure the server still has what Shale read is refused.
- **Attendees in the event dialog** (CAL-048 to CAL-052, #1306): New event and Edit event have an **Attendees** row of chips (a ✕ removes one). Typing suggests the people of
  every address book by name and e-mail, as when you address a mail, and contact groups, which add all their people, told apart by their contact and not their name (CAL-060); **Enter or Tab** takes the highlighted one, and a name or address no book has becomes a
  **new** person (`Name <address>`, a bare address and a plain name all work). **Save** writes each attendee that has an address to the event (`ATTENDEE` with name,
  address and "no answer"), for local and CalDAV calendars, makes a person note for each new person in your own address book and tells you how many; with no own
  address book the event is saved and no notes are made, which the toast says. `{{event:attendees}}` then links all of them in a meeting note.
- **Move and resize by dragging** (CAL-036 to CAL-042, #928, #941): drag an event to another time or day (week and day views;
  times snap to 15 minutes and the length stays) or to another day (month views), and drag the strip at the bottom edge of a
  block to change its length (at least 15 minutes; all-day events go by whole days and have no edge). A plain drag that ends
  in the calendar moves; a drag that ends on a note, a folder or the editor imports (see below), so no modifier key is
  needed. Esc cancels. A repeating event asks **Only this date** (its own copy, RECURRENCE-ID) or **All repeats** (the series
  moves with its skipped and changed dates). It is written like an edit (a CalDAV event with its version tag and the check
  against the server, nothing read is lost); an event of a read-only calendar stays and says why. **Ctrl+Z** over the
  calendar and the **↶** button of the header undo the last moves (20).
  A timed event over several days has an edge at the top of its first block as well as at the bottom of its last one, and
  each edge goes to the day and time under the pointer (CAL-042, #941). In the Calendar pane of the sidebar an event of the
  agenda is dragged onto a day of its month to move it, with the same question, messages and **Ctrl+Z** (CAL-041); the
  calendar keeps an undo of its own, apart from the editor's.
- A repeating event asks what you mean: **Edit this date** or **Edit all repeats**, **Delete this
  date** or **Delete all repeats**. A date you change becomes its own entry next to the series; a
  date you delete is left out of the series.
- Moving an event's start in the event dialog (typed or picked) moves its end along, so the
  event keeps its length; changing the end never moves the start.
- The event dialog sets how an event **repeats** (daily, weekly on the days you pick, monthly,
  yearly; every N; ending never, on a date or after N times), the dates it **skips**,
  **reminders** (minutes, hours or days before), its status, whether it shows as busy or free,
  categories and the time zone its times are stored in. A reminder rings in Shale as a
  notification at its time (see Notifications), also while the Calendar view is closed. Every date can be typed or
  picked from a small month.
- **Nothing is lost when you save.** Shale writes back every line of an event that it read and
  you did not change: reminders and repeat rules made in other programs, who accepted an
  invitation, time zones, and fields Shale has never heard of. A repeating event keeps its
  clock time over summer time in every program.

![New event](userguide/z_media/screenshots/event-dialog.webp)

- Double-click a day or time to create an event. It starts at the next full or half hour and is
  30 minutes long.
- "Save to" chooses any calendar. When a calendar refuses the save (for example because you have
  no write permission), the error is shown in the dialog and you can pick another calendar.
  Moving an event writes it to the new calendar first and removes it from the old one only after
  that worked, so nothing is lost.

![Calendar settings](userguide/z_media/screenshots/calendar-settings.webp)

- Settings → Calendar: add local calendars or the calendars of a CalDAV account ("Add a CalDAV account" opens the form of a new
  account in Settings → Add-ons and keeps what you changed here; "Find calendars" asks the account's server through the add-on),
  choose colours, show or hide calendars, and set the sync interval per calendar. The **Account** button of a CalDAV calendar opens the
  page of its account, where the address, user name and password are changed once for all of its calendars.

In a narrow sidebar the header wraps: the month name on its own line, the buttons below it, never over it (LAY-019).

![Calendar in the sidebar](userguide/z_media/screenshots/calendar-sidebar.webp)

## Mail

![The mail view](userguide/z_media/screenshots/mail-view.webp)

- The **Mail** button in the ribbon (or Ctrl+Shift+M) opens a three-pane view: accounts and
  folders with their unread counts, the list of messages (newest first) and the message itself
  as plain text. Shale reads your mail over IMAP and keeps a local copy next to the other
  program data (`~/.local/share/shale/mail`), so it works offline and search is instant.
- **Syncing only reads; what you do yourself is sent.** Fetching mail never changes anything on
  the server (it does not even mark mail as read). Only your own actions are written back: mark
  read or unread, flag, move to another folder, delete (to Trash) and, inside Trash, delete
  forever. Passwords are checked over a TLS connection with the system's certificate store; there
  is no unencrypted option. The connection prefers the post-quantum hybrid key exchange
  X25519MLKEM768 and falls back to X25519 for servers that lack it.
- **No HTML, no tracking.** The message text comes from the plain text part, or from the HTML
  turned into text. Nothing is rendered, no pictures are fetched, no scripts run. An attachment
  is opened from a private temporary copy through your default program (documents, pictures,
  sound and video at once, any other type after a question that defaults to No, never a program or
  script, whatever its name or first bytes say; marked as from the internet on Windows and macOS), or saved into the vault's media folder. A sound (every format of the media list, also a
  `.wav` sent as a plain file) gets the player of the notes under its line in the reading pane,
  playing from a private temporary copy and never by itself; sounds you attach go out with their
  `audio/*` type.
- **The local copy is not encrypted** (like Thunderbird's). Use full-disk encryption.

![A mail with a sound attached: the player in the reading pane](userguide/z_media/screenshots/mail-audio.webp)

![Mail accounts](userguide/z_media/screenshots/mail-accounts.webp)

- **Accounts…** adds an account: server, port (993 with TLS, 143 with STARTTLS), user name and
  password. The password goes into the system keyring (the Keychain on macOS, the Credential Manager on Windows). Without a keyring Shale says so and asks
  again each time it starts, keeping it in memory only; it is never written to the settings
  file. **Test connection** checks the login and lists the folders. If you change the server or
  the user name of an account, it is another mailbox: it starts with an empty local copy, you
  enter the password (or sign in) again, and the mail copied from the old one stays on disk.
- **OAuth2 sign-in** (Google, Microsoft, or your own provider): choose "OAuth2 (in the browser)",
  the provider and your own **client ID** (Shale ships none; see below), press **Sign in in the
  browser**, and sign in on the provider's page. Shale shows who signed in, keeps only a refresh
  token in the system keyring and renews the short-lived access token by itself. If the sign-in
  expires or is revoked, the mail view and the settings say so and **Sign in again** fixes it.
  The sign-in is a background task with Cancel (JOB-032): Cancel or closing the account settings stops waiting for the browser and keeps nothing; a second sign-in of the account does not start meanwhile.
  Without a keyring the sign-in lasts until Shale quits. If a renewed sign-in can't be saved in the keyring, Shale says so once.
  - *Google:* in the Google Cloud console create a project, set up the OAuth consent screen
    (External, status Testing) and add your Gmail address as a test user, create an **OAuth client
    ID of type "Desktop app"**, and enter its client ID and client secret in Shale. The scope
    `https://mail.google.com/` is "restricted": an unverified app is limited to 100 test users, and
    in Testing status Google ends the sign-in after 7 days (sign in again).
  - *Microsoft:* in the Entra admin center register an app ("Accounts in any organizational
    directory and personal Microsoft accounts"), add the platform "Mobile and desktop
    applications" with the redirect address `http://localhost`, switch on "Allow public client
    flows", add the delegated permission `IMAP.AccessAsUser.All`, and enter the Application
    (client) ID in Shale (no secret). A work account may need IMAP switched on by its admin.
  - *Custom:* any OIDC provider with an authorization-code + PKCE flow; type its authorization and
    token addresses and the scope. `http://` is accepted only for `localhost`.
- The first sync fetches the mail of the last three years, newest first, several folders at once,
  and can be stopped and resumed. **Sync** and the status bar show the progress; new mail is also
  fetched every 10 minutes (changeable, 0 = off) while Shale runs. A mail deleted on the server
  stays here, dimmed, with a note; **Delete local copy…** (the button in the open mail and in the
  bar of the marked mails, the row menu, or Shift+D) removes Shale's own copy of such mails, after
  you confirm, several at once. Mail that is still on the server never gets it. The server and the
  notes you imported from the mail are not touched, and the file goes to the local `.trash`.
- **Changes in another mail program show up within seconds.** While the mail view is open, the
  folder you have open and each account's Inbox are watched over a read-only connection with IMAP
  IDLE: a flag removed, mail read, new or deleted mail in Thunderbird or on your phone appears here
  without pressing Sync (a server without IDLE is asked once a minute). Leaving the mail view
  closes the connections; a wrong password is not tried over and over.
- Choose which folders are synced with the tick boxes. **Trash, Junk and Gmail's "All Mail" are
  not synced automatically**: when you open one, its list is loaded from the server, and a
  message is downloaded when you press **Load this message**. The same button appears for a
  message over the size limit (200 MB).
- **Search** (the field above the list, or `/`): words, `"phrases"`, `from:`, `to:`, `cc:`, `subject:`
  and `body:`; ignores case and accents; every word matches the start of a word (`meet` finds
  "meeting") and `*` / `?` work as in Space f g. Choose all folders or only the open one.
- **Import to vault** (button, or `i`) hands the mail to the same Import dialog as a dragged
  `.eml` file: attachments, people and tags work the same, a mail that was imported before is
  recognised, and nothing is written until you press Import. Mark several mails (x or
  Ctrl+click) to import them together.
  Text of others (mails, posts, chat messages) is written inert: `[[…]]`, `![[…]]` and `file:` addresses
  do not link or embed anything, imported notes carry `source: email` / `source: social`, and a Markdown
  attachment is saved as `name.md.txt`, not as a note (SEC-041, SEC-042). The same holds for events,
  saved posts (handles, ids and addresses on one line) and Word files (only their own pictures stay
  embeds, at most 256 MB and 2000 extracted files); a program called like a document is saved as
  `name.pdf.bin`, and a link preview reaches the public internet only (SEC-057, SEC-058).
  Imports are read within a budget: a PDF or Word file over 256 MiB, an iCalendar file or canvas over 32 MiB, or a drawing with more
  than 100 000 elements is refused with a message ("too large to open"), and a chat file longer than its message says is not saved (SEC-059).
- **Keyboard first.** One of the three panes has the keyboard and is framed in the accent
  colour; h / l move it out of / into the pane, between
  folders, list and message (the actions "keyboard one place to the left / right" have no default key and go on from the folders into the left sidebar; Ctrl+0 puts it there). The three panes keep
  a least width (170, 220 and 280 points): in a window too narrow for them the panes scroll
  sideways and the pane that has the keyboard is scrolled into view. j / k act in that pane
  only: folder, message or scroll. `/` goes to the search field (↓ or Enter there go into the
  results), Esc steps back. Everything has a key (see the Keyboard section), also syncing, the
  attachments, loading a message that is not here and switching the search scope, and all of them
  can be changed in Settings → Keybindings (Mail view). Keys do not act while you type. The row
  menu shows the key of each entry, and the tooltip of a button names its key (the buttons of an outbox mail show it on the button too); all follow what you
  set in Keybindings.
- **Read, flag, move, delete** (also with the buttons above the message, a right click on a row,
  and the buttons that appear when mails are marked). The keys work on the marked mails, else on
  the open one, else on the one under the cursor, and need no Ctrl or Shift:
  `u` marks read or unread, `s` or `f` sets or clears the flag, `d` or Delete moves to Trash (in
  Trash it asks whether to delete forever; Enter does not confirm, only the red button does), `m`
  opens the folder picker (type to find a folder, ↑ ↓, Enter; Esc leaves). Unread mail is bold,
  flagged mail has a flag, and anything the server has not confirmed yet says "saving…",
  "moving…" or "deleting…" and shows in the bar as "N changes are waiting for the server".
- **Safe by design.** A change shows at once and is sent in the background. Without a network it
  waits (also across a restart) and goes out when the server answers; if the server refuses, the
  change is undone in the list and you are told why. "Delete" is always a move to the Trash
  folder. "Delete forever" removes only the mails you chose (never the ones another program
  marked as deleted). A mail that another program moved or deleted meanwhile is left alone and
  dimmed. Shale never deletes a file of its own local copy: files of mail that moved or were deleted go to
  `.trash/<date>/` inside the mail folder. A server without `MOVE` is handled by a verified copy
  first; a server without `UIDPLUS` cannot delete forever, and for it deleting without `MOVE` is
  refused rather than risked.
- **Mark as read when opened** (Accounts…): on by default, after 2 seconds (0 = at once). Mail
  you close before then stays unread. Off: opening never changes the "read" mark.

### Writing and sending (phase 3)

- **Compose** with `c` (or the Compose button), **Reply** `r`, **Reply all** `Shift+R`, **Forward**
  `Shift+F` (also buttons under the message, which also answer to Alt+R, Alt+A, Alt+F and, for the others, Alt+I, Alt+C, Alt+U, Alt+G, Alt+M, Alt+D (not on macOS, where you can bind them); hold Alt to see each key on a badge at its button; `f` is still the flag key). Mail is plain text. To, Cc
  and Bcc complete from the addresses in your people notes and in the mail you already have (↑ ↓ move the mark,
  Enter, Tab or a click take it, Esc closes the list and keeps the text); the subject, the text and the attachments are below. Attach a file by its path,
  a file of the vault (also from the media folder) or a **note** (its markdown, as a `.md`
  attachment). A `.md` file from disk (**Choose files…** or a typed path) that holds comments or versions of your own asks first
  what to attach: the note without them or the whole note, with the parts shown and one click to decide; the mail cannot be sent
  until it is decided (MAIL-253, #1491).

  ![The question before a note from disk with a comment and a version of your own is attached](userguide/z_media/screenshots/mail-attach-private.webp)

  An answer quotes the mail with "On <date>, <name> wrote:" and `> `, sets
  `In-Reply-To` and `References` (the whole chain), and a forward brings the attachments along.
  Your signature goes below. **Ctrl+Enter** sends, **Esc** closes.
- **Set up sending** in the account settings, "Sending (SMTP)": server, TLS (465) or STARTTLS (587),
  your name and address, signature. The sign-in is the one of the account (the same password, or the
  same OAuth2 sign-in; Google and Microsoft fill in the server, Microsoft's permission list gets
  `SMTP.Send`). There is no unencrypted option, and with STARTTLS nothing, not even the password, goes
  before the encryption. "Test connection" also signs in to the SMTP server (it never sends a mail).
  The wait before sending ("Undo send", 10 seconds, 0 = at once) is set there too.
- **Never lost, never twice.** What you write is saved as a draft 1.5 s after your last change, at the latest 5 s after the first change that is not saved (also while you type without a pause, #1458, MAIL-130), and when
  you close the window (`~/.local/share/shale/mail/drafts/`, as a `.eml` any program can read, plus
  the fields and attachments); after a crash the drafts are in **Drafts**. Closing with changes asks
  "Keep draft?"; a discarded draft goes to `.trash/`, nothing is deleted. **Send** puts the mail into the
  **Outbox** (a file you can read), and for a few seconds a bar offers **Undo send**, which brings it back
  into the editor. Then it is sent, once. If the server refuses (a wrong address, no network) it stays in
  the Outbox with the server's words and you press **Retry**, **Edit** or **Discard**: nothing is retried by
  itself. If the connection ends *after* the whole mail was handed over and before the server answered,
  nobody can know whether it went out: the mail shows as "may have been sent", Shale never sends it
  again by itself, and you look in Sent and choose **Send again** or **Discard**. The same if Shale was
  closed in the middle of sending.

  ![An outbox mail that was not sent](userguide/z_media/screenshots/outbox-failed.webp)
  ![An outbox mail that may have been sent](userguide/z_media/screenshots/outbox-unsure.webp)

- **Drafts and mails that cannot be read** (#1516): a line above the Drafts and Outbox lists, in the warning colour, says
  how many cannot be read, where their files (or the folder that cannot be read) are, and for the Outbox that
  the mail may have been sent already (look in Sent first). It is there also when the list is otherwise empty, the
  counts beside Drafts and Outbox include them, and it goes at the next refresh when the files are readable or gone. Nothing in it
  deletes, moves, repairs or sends. An account that is not in the settings with only such entries is shown under
  "Not in the settings", and removing an account counts them in its question.

- **An account that is not in the settings** (edited out, damaged, rolled back, synced) keeps its drafts and
  outbox on disk. They are shown below the accounts as **Not in the settings: …** with the same Drafts and
  Outbox. A queued mail of that account is never sent by itself, whatever the time away: it is marked as not
  sent with the reason, also when the account comes back, and only **Retry** sends it. Retry and Send again
  are off while the account is missing (an account added again in the settings is a new one; to send now, **Edit** the
  mail and pick another account in From); open, edit, copy and discard work. A new account never takes the
  id of an old one that still has drafts or an outbox. Removing an account that has drafts or unsent mails asks first and
  counts them; they stay and nothing is sent from them.

- **Questions before sending**: with no subject, with no text, and when the text says "attached" /
  "attachment" / "angehängt" / "anbei" / "Anhang" but nothing is attached. Bcc recipients get the mail
  but are never written into it; no read receipt is requested; the `User-Agent` header is off unless
  you switch it on (privacy).
- **The Sent copy**: after a send, the exact message appears in your Sent folder at once and is saved
  to the server in the background (an account that keeps sent mail itself, like Gmail, is switched off
  from that). If that save fails the mail is still sent, never sent again, and the copy is retried.

### Signed and encrypted mail (phase 4)

Shale uses the **GnuPG on your computer**: `gpg` for OpenPGP (PGP/MIME) and `gpgsm` for S/MIME, with
your own keys, smartcards and the usual passphrase dialog (`gpg-agent` / pinentry). Shale never sees a
key or a passphrase, never looks a key up on the network by itself, and tells you in words if `gpg` or
`gpgsm` is missing.

- **Reading.** A strip above the mail says what GnuPG found, in its own colours, never from anything in
  the mail: a valid signature (who, which key, how far you trust it), a **bad** one (the mail was changed
  or forged), a signer whose key you do not have, an expired or revoked key, a mail that is signed only in
  part, a signature by somebody other than the sender, and inline OpenPGP (signed text in the body), which
  is marked as weaker. Checking a signature needs no setting and stores nothing. An S/MIME signature is checked in a throw-away
  copy of your GnuPG home (your public certificates and trust list, an agent that never asks, no network), so
  opening a mail never asks you to trust an authority, never imports what the mail brings and never fetches a
  revocation list; only certificates whose chain leads to a root you trust are offered for encrypting. A body text that says
  "Good signature from…" is just text and shows no strip. `gpg`, `gpgsm` and `gpgconf` run in a sandbox: only your GnuPG home, its socket folder and a private temporary folder are writable, there is no network, and your agent (with its passphrase dialog) is started outside it.
- **Encrypted mail** needs one decision first. In **Accounts…, Encryption** a red banner says
  **"ENCRYPTED MAILS WILL ALWAYS BE STORED DECRYPTED LOCALLY"**: a decrypted mail is kept next to the encrypted
  original (`<number>.decrypted.eml`) and its text goes into the search index, unencrypted, in the mail folder
  (protected by the folder's permissions and your full-disk encryption). It is switched on only when you type
  `I agree to decrypted local storage` exactly. Until then an encrypted mail shows "Encrypted — enable
  encryption in the settings", and nothing is decrypted or stored. Withdrawing the consent stops decrypting; it
  deletes nothing (the copies you have stay, are shown and searched). Mails are decrypted when you open them,
  in the background; a passphrase or PIN dialog may open, and Cancel stops it.
- **Safe by construction** (EFAIL): only a mail that is encrypted as a whole is decrypted; a mail that mixes an
  encrypted part with other parts or text is not decrypted and says so; decrypted text is shown as its own
  message and never joined with anything else of the mail; there is no HTML and no link is followed or
  made clickable. Signed-and-encrypted mail works in both orders and when OpenPGP does both at once.
- **Hybrid keys and a hint for small RSA keys** (#1038). Keys of GnuPG 2.5 with an ML-KEM encryption subkey (`gpg --quick-gen-key … pqc`) are listed, found, used to encrypt and to decrypt like other keys. In Accounts…, a secret key that is RSA below 3072 bits has a short hint under it (nothing is blocked). The user guide says which key to choose and what a hybrid key protects.
- **Answers to encrypted mail.** Reply, Reply all and Forward of a decrypted mail start with Encrypt on;
  sending such an answer unencrypted asks first.
- **Writing.** Set the key of an account in Accounts…, the account, *Signing and encrypting* (the lists come
  from `gpg --list-secret-keys` and `gpgsm --list-secret-keys`), plus "sign new mail by default" and the
  preferred standard. In a new mail: **Sign**, **Encrypt** and (with both kinds of key) the standard. For
  every address in To, Cc and Bcc the window shows whether a key was found in your local keyring (with its
  trust) or not. Encrypting needs a key for **every** recipient, Cc and Bcc included, and always also
  encrypts for you, so the copy in Sent stays readable. OpenPGP Bcc recipients are hidden recipients; S/MIME
  lists every certificate, so with a Bcc it asks first. Signing and encrypting run in the background (the
  passphrase dialog is GnuPG's), the window stays as it is and Cancel stops it; if anything fails nothing
  goes to the Outbox and nothing you typed is lost. What is signed is exactly what is sent (quoted-printable or
  base64 for anything a mail server might rewrite). The **subject and the addresses of an encrypted mail
  are not encrypted** (protected headers are not supported).
- **Your keys and Thunderbird.** Thunderbird keeps OpenPGP keys in its own store. Export your secret key in
  Thunderbird (Account settings, End-to-End Encryption, "Backup secret key to file") and run
  `gpg --import backup.asc`; the keys of others the same way, or by hand with `gpg --locate-keys name@example.org`
  (also WKD). S/MIME: Thunderbird's certificate manager, Backup, then `gpgsm --import backup.p12` and the
  issuer's fingerprint in `~/.gnupg/trustlist.txt`. The Encryption settings say all this too.
- **Keeping the key unlocked.** Without a `gpg-agent.conf`, GnuPG forgets a passphrase after 10 minutes
  without use and after 2 hours at the latest. Accounts…, Encryption, "Keeping the key unlocked" shows the
  agent's times in words (read with `gpgconf --list-options gpg-agent`, in the background) and warns when
  `no-allow-external-cache` blocks the keyring. The choice "Ask for the passphrase again after" (8 hours, 1 day,
  1 week) and "Change with gpgconf…" show exactly what would be written (`gpg-agent.conf`, the two lines, the
  marked block gpgconf makes, nothing else) and write only after "Write with gpgconf" (then the agent is
  reloaded); Cancel writes nothing. The same lines and the reload command are shown for doing it by hand, with a
  Copy button, plus the keyring tip of the platform ("Save in password manager" on Linux, "Save in Keychain" on
  macOS; Gpg4win has none). Shale still never handles a passphrase.

## Importing e-mails, events and files (for project tracking)

![Import dialog](userguide/z_media/screenshots/import-dialog.webp)

- **Add files…** opens the file picker (PICK-001, IMP-075): several files at once, with the kinds of the import as filters; the typed path stays.

- Drag e-mails from Thunderbird, events from a calendar (Shale's own or another program), `.eml`
  or `.ics` files, or any other files (plans, PDFs…) onto the window. The ribbon's Import button
  opens the same dialog.
- Pictures, PDFs, audio and video files are not made into notes: each is its own item (Image, PDF,
  Audio, Video) and is saved as a file in the media folder (`z_media/YYYY/MM/YYMMDD_name`; the files of a mail, event or post go to `addons/<source>/data/` instead), or, when it
  comes from outside the vault, linked where it is: each such file has a **Copy into the vault / Link
  where it is** choice (and one for all of them), starting as the setting says (MEDIA-019). Dropped
  on a note, the note gets a link line for each.

  ![The Import dialog with the choice for files from outside the vault](userguide/z_media/screenshots/import-outside.webp) An image dragged out of a web browser (Wayland) is
  saved the same way, from the picture the browser hands over or downloaded from its address.
- A dropped or picked `.md` / `.markdown` file becomes a note (its text unchanged, listed as
  "Markdown note"), not an attachment (IMP-033). When it has headings but no `#`, a box "Lift headings
  (## → #, ### → ##, …)" is ticked: all headings move up so that the highest becomes `#`; code and front
  matter stay as they are (IMP-034).
- **A DokuWiki** is imported once, by the importer of the DokuWiki add-on, from its own page (Settings → Add-ons → DokuWiki: Read from, Into a new folder, Import, Cancel, the run and a link to the report; the link **DokuWiki import…** in the Import dialog's row "More ways to import" and at the end of Settings → Import opens it, EXT-243, EXT-244) or with `shale import dokuwiki <tar or folder> --folder <new folder>`: namespaces become folders, start pages folder notes, DokuWiki syntax Markdown, media go to the vault's media folder, the plugins note, wrap, tag, folded, mermaid and include are mapped, and a report note lists what stayed as text or has no clean Markdown form. The source is hostile input (bounded, no links or device files; an archive is unpacked by Shale's own checked reader) and nothing is written when anything fails (IMP-088 to IMP-098, CLI-039, EXT-143).
- **An add-on may bring importers** (`[[importers]]` in its manifest): Shale picks the folder or archive with you, checks it, runs the helper in its sandbox (read-only input, no network, no vault) and writes what it proposes as a new folder of notes and files, all at once or not at all; the text is inert, with a few HTML tags kept, and choosing the new folder is the permission for that one run. `shale import <importer> <source> --folder <new folder>` runs any importer by its key or its own word (EXT-143 to EXT-148). The form of an importer is drawn by Shale on the page of its add-on (EXT-243), found by the settings search.
- **An add-on may declare an engine** (`[[engines]]` in its manifest, #1026, EXT-220 to EXT-222): a compile service that turns a prepared folder into one PDF. An entry has an `id`, a `name`, `output = "pdf"`, `accepts = "typst"` and `limits` (`wall_seconds` at most 600, `max_pages` at most 5000, `max_bytes` at most 1 GiB); an unknown output or input, a limit above its ceiling, a missing field or an id twice makes the add-on's package refuse to install, with a message that names the field. Shale lists the engines of the installed add-ons and which of them are switched on, hands one a read-only input folder (`main.typ`, the pictures as links, the packages, the fonts) and takes back one PDF it has checked; the **Typst add-on** is the first (EXT-221 to EXT-229, see **Export through Typst** below). The page of an add-on with an engine asks `engine/check` and shows its version and fonts, or that it is disabled and why.
- **An add-on may ask for a link to its own page** (`[[links]]` in its manifest, #1240, EXT-238 to EXT-240): a `place` (a fixed list of the host: `settings.import`, `dialog.import`, `dialog.new-note`, `view.chat`, `settings.addons`), a plain `label` of at most 60 characters with an optional per-language `labels` table, and an optional `section` of the add-on's page. A link only opens that page, nothing runs. An entry that is not valid (an unknown place, an empty text, a section the page does not have, too many: 16 per add-on, 4 per place) is left out alone and listed on the add-on's page under **Links not shown**; the add-on still loads, and an older Shale ignores the table. The signed index may carry the same entries for an add-on that is not installed yet. **The places draw them** (EXT-239 to EXT-242, #1240): `settings.import` at the end of Settings → Import and `dialog.import` in the row "More ways to import" of the Import dialog; `dialog.new-note` below the templates in "New note from template"; `view.chat` in the chat view when it has no account or no room chosen; `settings.addons` in the add-on's row. Each link is a text button with the add-on's name as its tooltip; those of all add-ons in a place are in the order of the add-ons' names, eight at most and then the line "and N more…" to Settings → Add-ons; one of an add-on that is off or only in the index is dimmed and opens its page with the note to switch it on or install it. An importer whose add-on has a link in the Import dialog has no button there.
- **Word files** (`.docx`) become notes through **pandoc** when you turn that on in Settings →
  Import and pandoc is installed (`sudo pacman -S pandoc-cli` / `sudo apt install pandoc`, `brew
  install pandoc`, `winget install JohnMacFarlane.Pandoc`); Shale finds it in `PATH` and the usual
  places, or you give its path (IMP-035, IMP-036). Headings, bold, italic, underline, strike-through,
  sub- and superscript, links, lists, tables (also with merged cells), quotes, footnotes, math,
  highlights and pictures with their captions come through (IMP-037). Everything one file brings
  goes into one folder, `z_media/YYYY/MM/import_docx_<name>/`: the pictures in `media/` and, when
  "Keep the original .docx" is ticked, the original, which the note names in its properties
  (IMP-038). Word's look comes along: text colours (direct, from character, paragraph and table styles, and theme colours with tint and shade) and highlight colours (yellow too) become `<span>` and `<mark>`
  colours (IMP-041), page breaks (manual, "page break before", section breaks; IMP-044), a Title and Subtitle become a heading and an italic line (IMP-042), and the
  note's properties hold the page setup (`print-paper`, `print-margins`), the body font, size,
  line and paragraph spacing, alignment, the colour, weight and sizes of the headings and, unless Heading 1 is numbered in Word, `numbered-headings: false` (`print-*`, IMP-040, IMP-045), which
  the PDF export uses (rabalyn/shale#338). Centred, right-aligned and justified paragraphs become `<div align>`
  wrappers (rabalyn/shale#340). A Word table of contents is left out (the export makes its own, IMP-043). A file pandoc cannot read leaves nothing behind and the toast says why. Off, or
  without pandoc, a `.docx` is an attachment as before; the dialog says when pandoc is missing.

  ![The Import tab of Settings](userguide/z_media/screenshots/settings-import.webp)
- **Clip target of the web clipper** (CLIP-057, CLIP-058, CLIP-062, CLIP-063, rabalyn/shale#614): **Settings → Web clipper** (a page of its own below Add-ons, EXT-237, rabalyn/shale#1093; it was in Settings → Import)
  picks the vault (from the known vaults; one that was forgotten stays chosen and is shown as "missing" until another is picked) and the folder in it
  (relative to the addons folder of that vault, default `Clips`, checked by the addons path rules; empty means the default, never the top of the addons folder) where web pages saved with the browser extension become notes: `<addons>/<clip folder>/<year>/<month>/` for the note and `<clip folder>/data/<year>/<month>/<note name> files/` for its pictures (ADDON-017, ADDON-018). The choice is global and
  device-local (`[clipper]` in `config.toml`), never written into a vault, and counted by `clipper.rev`, which every change raises by one. The browser
  extension can ask for a change through the native host (`set_target`); Shale is the only writer of the settings, so it applies the request when it
  sees the file, only when the extension saw the current revision and named a known vault and a good folder, and otherwise drops it with a message.
- **The web clipper's page** (EXT-237, rabalyn/shale#1093): Settings → Web clipper is made by Shale, not by an add-on (the Add-ons page does not list it); it says how to get the browser extension and that the extension's own options (article or whole page, pictures) are in the browser, and holds the clip target and the browsers below. The settings search finds them there; the settings file did not change.
- **Browsers for the web clipper** (CLIP-013 to CLIP-015, rabalyn/shale#617): **Settings → Web clipper → Browsers for the web clipper** lists Firefox, Chrome,
  Chromium, Brave, Edge and Vivaldi with a box each. Ticking one writes the native-messaging manifest `app.shale.clipper.json` where that browser reads it (on
  Windows in Shale's data folder and named by a registry value below `HKEY_CURRENT_USER`), naming this program by absolute path and the extension by its fixed ID;
  unticking removes only what Shale wrote. A manifest left by a moved or updated Shale shows "installed, but out of date" with an **Update** button, and a file of another program in the
  place is left alone. Next to a Flatpak browser the setting says it cannot work (its sandbox); Firefox as a Snap needs
  `widget.use-xdg-desktop-portal.native-messaging` turned on, and other Snap browsers are not promised.
- **Saved web pages and the Import dialog** (CLIP-009, CLIP-071, CLIP-073, rabalyn/shale#792): a page saved with **Save to Shale with Import dialog**, or with
  **Save to vault** while the vault's setting **Show the Import dialog** is on (Settings → Web clipper, on until answered), opens the Import dialog with the
  note, its proposed folder (the clip target), tags and file name, all editable; the page stays in the spool until Import is pressed, and
  Cancel (or Esc) discards it with the notice "Clip discarded – clip it again in the browser to bring it back". Several pages are asked one after the other. The first
  page for a vault that has no answer yet asks once whether to show the dialog or save without it, and the answer is kept in that vault's own settings. The dialog
  writes into the open vault, so a page for another vault waits in the spool, and a notice with an **Open vault** button switches to that vault and then shows the dialog; several pages are asked in the order they arrived.
- **The web clipper's browser extension** (CLIP-016 to CLIP-031, CLIP-033, CLIP-041, CLIP-042, rabalyn/shale#616): the extension in `extension/` (Manifest V3, one
  `manifest.json` for Firefox and Chromium-based browsers; permissions `activeTab`, `scripting`, `contextMenus` and `nativeMessaging`, all sites only as an optional permission) has
  four entries in its toolbar popup and in the page's context menu: **Save page to vault**, **Save selection to vault**, **Save page to Shale with Import dialog** and
  **Save selection to Shale with Import dialog**. A click injects one script into that tab, which walks what the page shows now and writes only a fixed list of elements
  (headings, paragraphs, links, pictures, lists, tables, code, quotes, emphasis, a video as its title, link and poster) and attributes (`href`, `src`, `alt`, `title`); hidden text,
  scripts, styles, frames, canvas and everything typed into a form field or editable area is never taken, by construction. The pictures that the page lets the extension read
  (same origin, CORS, `data:`, `blob:`) travel with the clip; with the optional all-sites permission the extension also fetches the other pictures that the page showed. The result
  is shown in the popup and on the toolbar button (saved, or why not: Shale's browser integration missing, the host's refusal, a full spool). The IDs the native host checks are fixed now
  (the Chromium one follows from the `key` of the manifest). Its tests run in a real Chromium and in a real Firefox (geckodriver, CLIP-076) in a podman image (`tests/ext-env/`); the settings page and the first run are described next.
- **The web clipper's settings page and first run** (CLIP-050 to CLIP-055, CLIP-059 to CLIP-062, CLIP-064, CLIP-065, rabalyn/shale#618): when the extension is installed it opens its
  settings page in a tab (also reachable from the toolbar popup and from the browser's add-on manager). The page explains what is read, what is sent and where it goes, shows both image
  modes with an example of each, lists what affects the result and the known limits, and says **Shale connected**, or "Not connected yet" with how to install the integration.
  The clip target (vault and folder) is Shale's: the extension keeps only a copy of what Shale last said in its own browser store (every reply of the native host, a clip's too, replaces
  it) and shows it in the popup together with whether **Save to vault** opens the Import dialog. The page can ask Shale for another vault and folder (`set_target`); it then shows "requested,
  Shale applies it when it runs", and the next check shows the real value. The image mode (**readable images only**, or **all images**, which asks the browser for the all-sites permission from
  that click and stays on readable when it is refused) stays in the browser and is never sent to Shale; every save checks the permission again and falls back to readable images when it was taken back.
  The user guide's note "Web clipper" (CLIP-069, CLIP-070) explains installing it, the entries, the clip target, what a clip contains and leaves out and the known limits.
  ![The web clipper settings of Shale](userguide/z_media/screenshots/clipper-settings.webp)
  ![A saved web page as a note](userguide/z_media/screenshots/web-clip-note.webp)
- **The web clipper takes the article, folds and boxes, and keeps small pictures small** (CLIP-078 to CLIP-085, rabalyn/shale#858): a page save takes the **Article** by default (the
  main content, found by Mozilla's Readability 0.6.0, Apache-2.0, vendored unchanged in `extension/vendor/` with its SHA-256 checked by the lint, run on a copy of the page and used only
  to say which elements of the live page to keep, so the same allowlist walk reads them) or the **Whole page**, chosen in the popup or on the settings page; a page without an article is saved
  whole and the result says so, a selection is unchanged. A note whose body starts with the page's title as a heading has it once. A `<details>` and an accordion whose button names a hidden
  panel (`aria-expanded`, `aria-controls`) become collapsible callouts `> [!note]- Title` with their content, also when closed; an `<aside>`, a `role="note"` box or a box with an icon and a bold
  title becomes `> [!note] Title` or `> [!warning] Title`. The extension sends the size each picture is drawn at; a picture drawn at most 64 by 32 pixels is written `![[…|18x18]]`
  (EDIT-165), so a spell icon in a line of text stays small. A row of short items that the page draws side by side (a stat priority with arrows between the items, breadcrumbs) is one line
  `Hit Chance › Expertise › Intellect` (CLIP-086, CLIP-087). See the user guide's note "Web clipper".
  ![The notes that one page makes as Article (left) and Whole page (right)](userguide/z_media/screenshots/web-clip-modes.webp)
- **The web clipper extension in the release** (BUILD-048, BUILD-049, rabalyn/shale#620): every release carries `shale-web-clipper-<version>-chromium.zip` and `shale-web-clipper-<version>-firefox.zip`
  (the second without the Chromium-only `key`), made by `scripts/extension-pack.sh` from `extension/` with the same bytes on every run, with checksums and the build attestation like the other files.
  The stores sign what they publish (accounts and uploads are the owner's); a signed Chromium file for download outside the store is made only on the owner's computer from a private key
  given as a path in `SHALE_EXTENSION_KEY`, and the key is never in the repository or in CI. A release stops when the extension changed and its manifest version was not raised.
- **Paste as Markdown** (CLIP-056, rabalyn/shale#619): the action `note.paste_markdown` (default key Ctrl+Alt+V on Linux, Cmd+Option+V on macOS, none on Windows where Ctrl+Alt+letter is AltGr: bind one in Settings → Keybindings) pastes the web page that is on the
  clipboard (a selection copied in a browser has `text/html`) as Markdown at the cursor: the same allowlist and converter as a saved web page keep headings, lists,
  tables, links, code and emphasis and drop scripts, styles and everything else; nothing is fetched, a `data:` picture becomes a file of the media folder
  (the clip rules of CLIP-040 to CLIP-048) and any other picture stays a link. With no web page on the clipboard, nothing is pasted and a message says so.
- **Export to Word** (DOCX-001 to DOCX-010, rabalyn/shale#487): a note's ⋯ menu and its context menu in the file list have **Export to Word…**,
  the reverse of the Word import, by the same `pandoc` (the Word import setting need not be on). The dialog saves to `<vault>/exports/<name>.docx`
  and has the boxes **Use the original Word file as the template** (for a note imported with its original kept, its `source:` property),
  **Table of contents**, **Page break after the table of contents** (on; DOCX-013) and **Open the file afterwards**; the export is a background job that Cancel stops, and nothing is written when it
  fails. Shale cleans the note's text (front matter off, embeds, Markdown pictures `![](x.png)` and `<img>` tags by their vault path, DOCX-026, DOCX-027: the width of a tag is kept, a web tag is a link, the text below a lone tag stays; the words of HTML blocks (`<p align="center">`, `<div>`, `<table>`, lists …) are in the file, DOCX-028; a picture that will not be in the file is a warning in the toast), pandoc reads it with commonmark and a Lua filter of
  Shale's (highlights, text and background colours, underline, sub- and superscript, strike-through, line breaks, links to notes as their words,
  pictures as wide as in the editor with their captions as alternative text, page breaks, alignment wrappers, the import's title block as Word's
  Title and Subtitle), with a reference document that is a copy of the original (pandoc's own styles merged into its styles) or pandoc's default
  with the note's `print-*` properties laid into its styles (font, size, spacing, justified, heading colour, weight and sizes, headings that
  start a page), and Shale finishes the file (alignment, colour styles, the page and margins of the note in the last section, unused pictures
  out, compressed). Docx → note → docx keeps what the import kept: the words of the fixtures come back (all of them, 95 % of `text.docx`);
  merged cells, figure and table numbers, tab stops, line spacing of single paragraphs, small caps and all but the last section's page are lost
  at import. `scripts/roundtrip-docx.sh <file.docx>` prints the share of the words of any Word file that comes back.
  **The thesis syntax** (DOCX-014 to DOCX-017, ADR-0041, rabalyn/shale#650): the `bibliography:` file and the style (one of the five
  of `citation-style:`, written as CSL from the same archive the built-in PDF formats with, or a `.csl` file of the vault) go to
  pandoc's `--citeproc`, so citations come out as the style writes them with the list of references at the end under its heading
  in the language of the note, or at `<!-- shale: bibliography -->`; Shale writes the numbers itself with the model of the other
  exports (labelled figures, tables and equations with captions in Word's *Image Caption* and *Table Caption* styles above or below,
  an equation's number at its end, a labelled heading's number before its title, references as "Abbildung 3" / "Figure 3"), so
  no pandoc-crossref is needed; a key or label that does not resolve is a warning in the toast and stays as written; the export needs pandoc 3.0 or newer, and an older
  one stops it with a clear message (DOCX-017).
  `scripts/validate-docx.sh <file.docx>…` checks a Word file against Microsoft's WordprocessingML schema (the export tests do it for every file they
  write) and `scripts/docx-corpus.sh` runs the round trip, the schema check and a page count on 50 real-world Word files (developer tools). A Word
  file whose XML is nested more than 256 levels is refused at import with a message instead of crashing the program. Every pandoc run of
  the import and the export is stopped after 120 seconds and when it needs more than 2 GB of memory (`GHCRTS=-M2g`), with a message and nothing written. pandoc, ffmpeg and ffprobe (the video and sound player) and the screen recorder's ffmpeg also run **confined** where the system can (Linux with Landlock, macOS `sandbox-exec`; Settings → Help says whether it does): they read only the system's folders, their own install folder and the file they are given (the export: the vault), write only in a temporary folder (the recorder: the folder of its clip) and open no network connection, so a crafted Word or video file cannot make them read another file of yours (SEC-060).

- Choose the folder (one per project, for example) and tags. Small pictures from signatures are
  left out by default, and each attachment can be ticked on or off. The signature files of a signed
  mail (`smime.p7s`, `signature.asc`) and the pictures of a signature block (logos, social icons,
  `image001.png`) start unticked and say why; the box **Skip signatures** (Import dialog, start value
  in Settings → Import) lets them start ticked (IMP-059, IMP-060, IMP-061, CFG-074).
- The text of an imported mail is read as **segments**: the sender's own text and each mail it quotes
  (`>` runs, "On … wrote:", "Am … schrieb …:", `-----Original Message-----`, Outlook's From / Sent / To /
  Subject block, `blockquote` and `gmail_quote` of HTML mails), and each segment has its own signature
  (`-- ` at any quote depth, the HTML markers of Thunderbird, Gmail, Outlook and Apple Mail, a closing
  greeting with a short block of contact lines, a disclaimer). **Skip signatures** also removes the own
  signature and the signatures inside the quoted mails and keeps the quoted text; **Leave out quoted
  mails** (off at first, Settings → Import sets the start value) drops the quoted mails. What is not
  clearly a signature stays (IMP-063 to IMP-066, CFG-076). The editor folds a signature inside a quote
  too (EDIT-083).
- **A follow-up mail continues its thread** (ADR-0032, #575). A mail note has `in-reply-to`, `references`
  and `thread-id` besides `message-id` (IMP-067). The Import dialog looks in the vault for notes of the same
  thread by the reply headers only (never the subject, sender or text) and offers "Continues [[note]]" with a
  tick box and, with several matches, a choice (IMP-068); the folder of the import follows the matched
  note unless a folder was dropped on or typed (IMP-069). Ticked, the new note gets `previous` / `next`
  links in date order and the last note of the thread its `next`: one line of one other note (IMP-070). An
  older mail asks "Keep the thread in date order?" with **Update** or **Leave the chain**; one mail never
  rewrites more than two other notes, open notes are saved first (IMP-071). The new note and the neighbour
  lines are one history snapshot (IMP-072); a rename keeps the chain because `previous` and `next` are
  links, and old notes with only a `message-id` still match as the parent (IMP-073).
  A whole thread dropped at once is chained in date order together with the notes of the vault (IMP-074): an item
  that continues another item shows "Continues: <title> (in this import)", the question for older mails is asked
  once per thread, and notes of the vault change only their `previous` / `next` line.
- **A saved post continues its conversation the same way** (ADR-0032, #575). A post note has `in-reply-to`
  and `thread-id` (the root of the conversation as the network gives it, else the post replied to, else the
  post's own id) besides `post-id` and `network` (SOC-070). The Import dialog offers "Continues [[note]]" for
  saved posts of the same network that it replies to, that reply to it or that share its `thread-id`; a saved
  self-thread matches by every id in its `thread-ids` (SOC-071). `previous` / `next`, the question for an older
  post and the one history snapshot are those of mails (SOC-072).
- **Thread view** (NAV-070, KEY-050): a panel of the right sidebar lists the notes with the same
  `thread-id` as the open note, oldest first, with date, sender and title and the current one marked; a
  click opens the note (a pinned tab is not replaced). Ctrl+Shift+PageUp / Ctrl+Shift+PageDown step to
  the previous / next mail or post of the thread, the command palette (Ctrl+Shift+P) opens the view and gives it the keyboard (the action `global.thread_overview` has no default key).
- Drop onto a folder in the file list to import into that folder, or onto a note to also add
  links to the new notes there.
- After an import of two or more items a window, **Import summary**, says what was made: the new
  notes, each with its name, a line about it (an e-mail: the sender and the date; an event: the start
  and the place; any other note: its first line) and an **Open** button, the files saved in the media
  folder, and the errors. **Open all in tabs** opens every new note in a tab of its own; Close leaves
  them closed. One item is opened right away as before (IMP-056, IMP-057).

  ![The summary after an import](userguide/z_media/screenshots/import-summary.webp)
- Messages that were already imported are recognised and left out unless you tick them again.
- On Wayland, Shale reads what Thunderbird hands over. When that is only a link to the message,
  Shale finds the message in Thunderbird's local copy (for IMAP accounts this needs "Keep
  messages for this account on this computer").

- A calendar event becomes a note without dragging: the **Import** button of its details popup (left click) and the **Import** entry of its right-click menu open the same Import dialog as a drop, for a repeating event with the clicked date (CAL-034).

![Dragging an event onto a folder](userguide/z_media/screenshots/drag-event.webp)

![An imported e-mail](userguide/z_media/screenshots/imported-note.webp)

- Each e-mail becomes a note named "date subject", in `addons/Mail/<YYYY>/<MM>/` by the mail's own date (an event by its start; the dialog's folder box is an optional subfolder of `addons/Mail`, IMP-006), its attachments and the kept original in `addons/Mail/data/<YYYY>/<MM>/<note name> files/`, not in `z_media/` (IMP-003, IMP-004, ADDON-009 to ADDON-011, ADDON-013; the checks of ADDON-006 run on each use). The sender, recipients, date, the people (as
  links to their contact notes), a link to the original message and the tags are its properties; the
  text starts with the subject as a heading, then the attachments and the message. The header is
  written once, as properties (IMP-050, IMP-051). An event is the same: start, end, place, calendar,
  repeat rule, organizer, attendees, status and link are properties, the text is its title and notes.
  The tag list counts the tags too. For programs that do not show properties, the box **Header list
  in the note body** (Import dialog; its start value is in Settings → Import) also writes the old list
  of From / To / Date / When / Where … below the title (IMP-052); a saved post gets Author / Posted /
  Source … (IMP-058).
- The text of an imported e-mail is tidied: runs of three or more blank lines become one, trailing
  spaces go, and a long tracking URL (more than 80 characters, with a query string) becomes a short
  link `[host](url)` (IMP-053). A picture among the attachments is an embed 200 points wide
  (`![[file.jpg|200]]`), other attachments stay links (IMP-054). The signature starts at a line that
  is exactly `-- ` and quoted replies are runs of `>` lines (IMP-055).

## Feeds: read Mastodon and Bluesky, save posts to the vault

![The feed view](userguide/z_media/screenshots/social-feed.webp)

- The ribbon's speech-bubble button opens **Feeds** in a **new tab** every time (pick the account
  and feed there, so a new feed can join the tabs you have). **Accounts…** adds a Mastodon account (type
  the server, open the sign-in page in the browser, paste the code it shows; or paste an access
  token) or a Bluesky account (handle and an **app password** from Settings → Privacy and
  security → App passwords, never your main password). Secrets go to the system keyring. **Edit** next to an account signs in
  to it again (new app password or code) and replaces its secret; the account keeps its feeds and posts.
- Pick the account and the feed (Mastodon: Home, Notifications, Your posts and your lists; Bluesky:
  Following, Notifications, Your posts and your saved feeds). Posts show the avatar, name, time, "boosted by", pictures (video and GIF
  previews have a play mark), quoted posts and link cards. A content warning stays closed until
  you click Show. The next page loads when you reach the end of the list.
- **Several feeds at once**: every Feeds tab has its own feed, scroll position and back/forward
  history. Next to each feed in the picker, **New tab** (or Shift+click / middle-click on the
  entry) opens it in another tab; the same feed may be open twice. The tab is called
  "Mastodon · Home" and gets "(12)" when 12 new posts wait. Open Feeds tabs come back at the next
  start.
- **New posts wait, they do not jump in**: every 5 minutes (change it in **Accounts…**, 0 =
  never) each feed that is open in a tab, also in the background, looks for newer posts. They
  appear as a button "12 new posts — show" in a row above the list (or press `.`); the row is
  always there ("Up to date · checked 2 min ago" when nothing waits), so the list never moves
  and nothing is covered, and it does not change until you click. Then the new posts go above and the post you were reading stays
  exactly where it is, so you can scroll up slowly. **Check now** looks right away (a spinner shows inside the button while it runs);
  **⋯ → Reload from the top** replaces the list. If more than 200 posts came in on Bluesky,
  **Load more in between** fills the gap.
- **Notifications are a feed** (Mastodon and Bluesky, in the picker of every account): one compact row
  per notification (what happened, who did it, how long ago, a dot while it is unread; "Ada, Bo and 3
  others favourited your post" when likes or boosts of one post come together, also when a page or a check cut the group) above the post it
  is about as a normal card with all its buttons (reply, like, boost, quote, Show thread, Save to
  vault …). A follow shows the account and **Open in browser**. Mentions, replies, quotes, favourites
  / likes, boosts / reposts, follows and follow requests, polls, edits and posts you asked to be told about are
  shown. The feed is checked like the others; new ones wait behind "N new notifications — show", the
  tab title counts the unread ones, and when you have the list on screen Shale tells the server that
  you read them (Mastodon's marker, Bluesky's "seen"), so other apps agree. Their posts are in the search index.
  **Your posts** is the feed of your own posts, replies and boosts, with the same buttons; a post you
  write from Shale waits there too.

![The Notifications feed](userguide/z_media/screenshots/social-notifications.webp)

- **Search the posts you loaded**: every post a feed brings in is kept in a search index
  (`~/.local/share/shale/social-posts.db`, the same for every vault: text, author, date, links
  and the thread around it). The sidebar search (Ctrl+Shift+F) lists the posts that match under
  the notes and mail (as `Space f g` does); click one to open a new Feeds tab scrolled to it, also when the feed no longer has
  it. `from:ada`, `text:`, `in:` (quote, link card, the post answered, who boosted), `link:` and
  `date:2026-11` limit a word to one part. At most 10 000 posts per account and one year are
  kept; removing an account removes its posts. Posts you save to the vault (the thread and the
  replies below it) are searchable too, a reply knows the post it answers even when that arrives
  later, and a hit whose post is gone from both index and feed is fetched from the server.
  **Settings → Add-ons → Feeds → Post search index** shows how many posts are indexed, **Rebuild**s it
  from the posts your open feeds hold, or **Clear…**s it (after a question). (Mouse only for now.)
- **The conversation of a post** opens in the same tab with a click on its reply count or **Show
  thread** (Shift+click or middle click: a new tab): what it replies to above, the post highlighted,
  and the replies below as a tree, moved in for each level (up to 6). It is fetched in the
  background (spinner, an error with **Retry**) and drawn with the cards of the feed: pictures and
  the viewer, links, content warnings, Save to vault, Open in browser and Copy link. **← Back** (or
  the tab's Back) returns to the feed at the same place; another post's reply count opens that
  conversation as the next step. Replies the server leaves out are noted, with Open in browser.

![The conversation of a post](userguide/z_media/screenshots/social-thread.webp)

- **Pictures and videos open big in a viewer** over the tab (click one): fitted to the window, its description
  (alt text) below, **◀ ▶** or Left / Right to step through the post's pictures and videos, mouse wheel or
  `+` `-` to zoom, **100%** / **Fit** (`0`), drag or Shift+arrows to pan, Esc or **Close** to leave. The full size file
  comes through the background picture cache (spinner while it loads, a message when it fails);
  pictures behind a content warning stay closed until Show. **A video or GIF plays in the viewer** (SOC-076): the file
  is fetched into the same cache (https only, no login, at most 64 MB; a Bluesky video as its real file from the
  author's server), then plays in the media player's card with play / pause (also **Space**), seek and volume;
  a GIF plays muted and again and again. Stepping away or closing stops it. Without ffmpeg the viewer shows the
  video's preview picture and says so, and **Open in browser** stays.
- **Save to vault** copies the post, and the whole thread when it is a thread by one author,
  into the Import dialog: choose an optional subfolder of `addons/Social` (the note goes below it by the post's date), tags and which pictures to
  bring along (SOC-012). **Open in browser** and **Copy link** are next to it.

![Saving two posts](userguide/z_media/screenshots/social-import.webp)

- Tick **Include replies from others (N)** to add a "Replies" section with other people's
  answers, nested like a conversation (off by default; Shale remembers your choice). Their
  pictures are linked, not downloaded.
- The note has the author, the date and the link back to the post (**Source**) as properties,
  and the text (a thread: every post in order, numbered); the box **Header list in the note
  body** also writes them as a list below the title (IMP-058). The pictures are saved in `addons/Social/data/<YYYY>/<MM>/<note name> files/`, with their descriptions. A post
  that was saved before, also as part of a thread, is marked "Imported before".
- **Like, boost, reply, quote, post**: every post has **Reply**, **Boost** / **Repost**,
  **Favourite** / **Like** and **Quote** buttons (also in the conversation view), and the toolbar
  has **New post**. Boost and Favourite / Like toggle (a second press takes it back), show whether
  you did it (a filled button), and change the counts only when the server said yes; a spinner
  inside the button shows while it runs and nothing moves. A quoted post inside a card has the same
  buttons in a small row (Reply, Boost, Favourite, Quote, Show thread, Save, Open, Copy link) that act on the quoted post
  itself (#588). A like or boost is also written into the post search index, so a post opened from the search shows
  the state you left it in. The compose box has the text with a
  live counter (Mastodon: the server's limit, 500 by default, addresses count 23; Bluesky: 300
  characters), on Mastodon a content warning and who may see the post (a reply starts with the
  author's @mention and is no more public than the post it answers), up to **4 pictures with a
  description each** (**Choose pictures…** opens the system's file dialog, or drop picture files
  on the box, or paste a picture or a picture or video file with Ctrl+V (stored in the vault when one is open), or type
  the path of a file or of one in the vault;
  JPEG, PNG, GIF, WebP; Bluesky takes 1 MB, so bigger pictures are scaled down) or **one video** (MP4, QuickTime, WebM, MPEG; up to
  what the server allows and 100 MB; on Bluesky it goes through the video service, with its size sent along and a video over 10 minutes refused when ffmpeg is installed), a **language** for the post (starts with the
  setting Post language), on Mastodon a **poll** (options, duration, several choices, hidden totals; not together with
  pictures or a video) and **Schedule…** to let the server send the post later (a date picked in a month grid or typed, an hour and a minute, local time, at least 5 minutes ahead;
  **Scheduled posts…** lists them and cancels one), and **Send** (Ctrl+Enter), which
  always asks **"Post this?"** with your handle, who may see it and the time of a scheduled post before anything is posted.
  Mastodon **polls on cards** show their options with bars and percentages (after you voted, when the poll is closed and on your
  own posts) or a Vote button with a spinner (#589).
  Boosts and favourites do not ask. A **quote** uses the network's own quote (Bluesky; Mastodon
  4.5 and later); for an older Mastodon server the post's web address is put into the text and
  the box says so. Bluesky links, mentions and hashtags become clickable. When it is sent the box
  closes and the post waits behind the "new posts" button (the view does not move); a failed send
  keeps your text. A post you are writing is **kept on this computer** (not in a vault, readable by you only), also at a
  crash or a normal end: the next start offers **Continue writing** or **Discard** in a notice (nothing opens by itself; a post
  that was being sent is marked "may be out already"; for a reply or quote only a reference to the post is kept, never its text; it is never sent for you and never more public than it was) (#1459). When the account of the post drops out of the settings, or the tab of the box is closed, the post is offered at once in the same notice (**Continue writing** for the same account, **Copy the text**, **Discard**); nothing is sent or dropped (#1511, #1525). When the post cannot be kept (the file in its folder cannot be read or set aside), the box says in a red line that it is not saved while you write, with the path of that file (#1529).
  **Mastodon accounts need the permission to write**: new sign-ins ask for it;
  an account you signed in to before with read-only access keeps reading, and the first like,
  boost, reply or post says "Sign in again to allow writing" and opens that account's **Edit**
  sign-in.

![The compose box](userguide/z_media/screenshots/social-compose.webp)

![A poll on a card](userguide/z_media/screenshots/social-poll.webp)

- Try it without an account: `shale --screenshot out.png --view social` shows made-up posts.

## Chat: Matrix rooms

Matrix chat in one feature: sign in (any homeserver with a browser login, OAuth or older single sign-on), verify the
device and unlock the old encrypted history with the recovery key, read spaces, rooms, threads, pictures and files,
save messages and archive rooms into the vault, and search them, and write: messages, replies, thread replies, reactions, edits and deletions of your own messages, with guards against sending by accident. It is the Matrix add-on
(a helper program that Shale starts and talks to through the protocol, installed and switched on in Settings → Add-ons; there is no cargo feature, EXT-180; on Linux and macOS it runs in the sandbox behind the connection broker (macOS since #1046), on Windows in process; while it is off, its page Settings → Add-ons → Matrix says so with the button that switches it on, EXT-233, EXT-186; accounts and stores of earlier versions are moved over at the start, EXT-174; a redirect to another server asks first, with "This is the new address of my server"). The guide has a walk-through for
a made-up university, Northfield University (`matrix.northfield.example`, login through `login.northfield.example`): *Matrix at Northfield University*.

![The rooms of a Matrix account](userguide/z_media/screenshots/chat-rooms.webp)

![A room with a thread beside it](userguide/z_media/screenshots/chat-thread.webp)

![The input box with a draft and its preview](userguide/z_media/screenshots/chat-compose.webp)

![The emoji picker of the input box](userguide/z_media/screenshots/chat-emoji.webp)

![The `[[` list of the input box: the notes editor's list of notes and files](userguide/z_media/screenshots/chat-link-list.webp)

![The question about a file that a link in the box names: the room, that it is encrypted, who receives it, the file and its size, and what the personal-data check found](userguide/z_media/screenshots/chat-confirm.webp)
![The box while one of your own messages is edited](userguide/z_media/screenshots/chat-edit.webp)

![The question before one of your own messages is deleted](userguide/z_media/screenshots/chat-delete.webp)

![The box answering a message of someone else: the strip names the message](userguide/z_media/screenshots/chat-reply.webp)

![A thread's panel with a box of its own](userguide/z_media/screenshots/chat-thread-box.webp)

![The hover bar of a message: six quick emoji and the picker, over the reaction chips](userguide/z_media/screenshots/chat-react.webp)

![The menu of a message: save it, a file or a thread into the vault, or select a range](userguide/z_media/screenshots/chat-archive.webp)

![A day of an automatically archived room: the messages in order, each sender's group under a small heading, with the days before and after linked](userguide/z_media/screenshots/chat-archive-note.webp)

![Settings → Add-ons → Matrix: the accounts and a sign-in waiting for the browser](userguide/z_media/screenshots/chat-settings.webp)

![Settings → Add-ons → Matrix: the attachments of the automatic archive and their size limit](userguide/z_media/screenshots/chat-archive-settings.webp)

- **What is private in a message** (CHAT-570, CHAT-505, #1480): comments (`%%…%%` and `<!-- … -->`, over lines too, also one that looks
  like a marker of Shale's own) and your own versions (OWN-020) never leave: they are read by the scan of the notes' comments and
  taken out of `body` and of the HTML, and a link inside a comment is no file. Code keeps its signs. When Shale cannot tell what is
  private (a `%%` or `<!--` with no clear partner, a marker of your own version with no partner), **nothing is sent**: Send is off,
  the send key does nothing, no file dialog opens, the text stays in the box, and a line under the buttons says why with the
  line number. After a clean take-out a quiet line says how many private parts stay. A note sent **as a file** goes as its bytes on
  disk, so its comments and own versions go along; the file's dialog says how many (never their text), as a warning that does not block
  **Send file**, and a note attached to a mail says the same in a line of the compose window, for every way a note gets in
  (CHAT-525, MAIL-127, #1482).
- **Deleted messages are purged** (CHAT-443…CHAT-450, ADR-0047): a message deleted in Matrix is removed from its
  note, its saved file, the undo steps, the trash copies and the clipboard at once; from the file history and the
  unpushed git history of this device in a background batch (at most hourly, or **Purge now**); and, only when
  **Also purge deleted chat messages from the synced history** is on (typed sentence) and the person says yes to
  each run, from the synced git history by a rewrite and a force-push with a lease, which other devices follow.
  Chat notes and their files wait **24 hours** (a setting) before the file history or a sync commits them, so
  most deletions never reach a history. The search goes through every version of the history by the message's
  block id, also under an earlier name of the note, and changes a version only when it is the same chat note;
  what holds the id and is not cleaned (unreadable versions, copies made by hand, notes of another room) is
  counted and kept in a report in the settings until it is dismissed (CHAT-571). Once per vault and device a
  background search looks once more through the whole history for messages that were deleted earlier (their block ids
  come from the notes on the disk, never from a marker; a message whose entry is still in the check line was typed and
  is left out), changes nothing, and asks one question with the numbers and the list of notes and times (never a text)
  before a yes cleans exactly that set; for the synced history its own question comes after it (CHAT-576). The settings and the guide list
  what cannot be reached. A note, copy or folder that the clean-up of the files could not clean or look through (a UTF-16 note
  that holds the message, an unreadable note, a folder that cannot be listed) is named in the same report and left as it is, and
  a note in a single-byte encoding is cleaned in it (CHAT-578). While a drive inside the vault is away, the saved file, the deletion and the clean-up of the history wait for it (CHAT-586).
- **Settings → Add-ons → Matrix** signs in to Matrix accounts: type a user ID or a server, **Sign in** opens the
  browser (the password is typed there, never in Shale), the steps are shown, with the address as a link when the
  browser did not open, and **Cancel** (CHAT-151). The older single sign-on is under **Advanced**. Accounts come back
  at the next start; **Sign out** ends the device on the server, **Forget locally** removes it here only, and a
  session the server ended offers **Sign in again** (which keeps the messages that were not sent yet). **Sign out**, **Forget locally** and **Remove** ask **Delete unsent messages?** first when messages, typed text or files of the account would be deleted (CHAT-575). **Add demo account** adds a made-up account with made-up
  rooms (no server is asked). The first account puts the speech-bubble **Chat** icon in the ribbon (it can be moved to
  the right sidebar like Mail and Feeds) (CHAT-104).
- The real account's rooms, spaces (with their rooms), direct messages and timelines come from the Matrix server
  by sync, read-only: no message, reaction, read receipt or typing notice is sent (CHAT-100, CHAT-150).
- **Notification settings** (CHAT-170 to CHAT-173): each room's setting from the account's push rules (all
  messages, mentions and keywords only, muted) is read and kept current, and changed from Shale (below). The unread count of a
  room, of a group (space, direct messages, other rooms) and of the account follows it: mentions-only counts
  the mentions, a muted room has no count and a crossed-out speaker, a mention is shown as `@1`. One decision,
  `chat::notify::should_notify`, says whether a new message notifies (mode, mention, own message, room open and
  focused); a new message of an open room that notifies is announced by the notification center (CHAT-176: the
  room and the sender, never the text; a click opens the room scrolled to the message; Settings →
  Notifications → Chat messages).
- **Unread and Favourites groups** (CHAT-541 to CHAT-545, #1043): the room list (the Chat tab and the sidebar's Chat pane)
  starts with **Unread** (rooms and direct messages that are not muted and whose badge counts something) and **Favourites**
  (those with Matrix's `m.favourite` tag, not in Unread), above the spaces, direct messages and other rooms. A room is shown
  once; the group headings carry the badges of the rooms they show, so the account's count is unchanged; the search filters
  both groups. **Add to favourites** / **Remove from favourites** in the room's **⋯** menu and the list's context menu (not for
  a space) write the tag (`Room::set_is_favourite`, `crates/shale-addon-matrix/src/chat_send.rs`, reached only through `ChatCommand::SetFavourite`,
  CHAT-501); the entry says "Saving…" until the room list reports the tag, and a failure says why. A tag set in another
  client reaches the list by the sync.
- **Change a room's notification mode** (CHAT-530, CHAT-174, #800): the **⋯** menu of a room's header and the room
  list's context menu have **Notifications** with *All messages*, *Mentions and keywords only* and *Mute*, the current
  one ticked. A pick writes the account's push rule for that room (the one write of the chat so far:
  `crates/shale-addon-matrix/src/chat_send.rs`, reached only through `ChatCommand::SetNotifyMode`, CHAT-501) and the room says "Saving…"
  until the settings subscription reports the mode; a failure says why and changes nothing. No keyword or global rule
  is touched.
- The **Chat** view is laid out like a chat app: the rooms of every account on the left (spaces with their
  rooms, then direct messages, then the other rooms, with unread counts, and the Unread and Favourites groups above them; a resizable panel that scrolls), the
  chosen room on the right with its name, topic and "Encrypted", the connection ("Up to date", "Sync problem: …")
  and what the device still needs ("This device is not verified"). A click on a room shows it in the same tab;
  Shift or middle click opens a tab of its own. A **filter** field above the list narrows the rooms by name
  (upper and lower case and accents do not matter; a space with a matching room stays; Escape clears it; `/`
  focuses it). The sidebar pane has the same list and filter and opens the room in the chat view
  (CHAT-109, CHAT-110, CHAT-160, CHAT-162).
- **Dates** (CHAT-163): the room list shows each room's last activity after its name (the time today, the weekday
  within six days, else the date); a message's time is the clock for today and the day and clock for older
  messages ("11 Nov, 14:05"), with the full date and time on hover; the dividers are in rooms and threads.
- A **timeline** has a divider per day, and per message the sender, time and text (links open in the
  browser), **replies** with the quoted message, "(edited)", "Message deleted", reactions with their
  counts (who reacted on hover), emotes, notices, short lines for joins and room changes, and
  "Unable to decrypt" with the reason. Scrolling to the top loads older messages (CHAT-102, CHAT-106).
- **Messages that cannot be vouched for are marked** (CHAT-539): in an encrypted room a message from an unverified sender or device,
  from an unknown or mismatching device, or sent unencrypted has a badge by its time ("⚠ unverified", "⚠ not trusted",
  "⚠ not encrypted") with the reason on hover, and a saved chat gets a `> [!caution]` line under it.
- **Verify this device** (CHAT-300 to CHAT-311): under each account in Settings → Add-ons → Matrix and in a banner above a room: the
  state of the device and of the key backup, the account's devices, **Use another device** (the seven pictures of a SAS
  comparison with their names; a request of another device pops up to accept or decline) and **Enter recovery key or
  passphrase** (a masked field; the key is used once and never stored; a wrong one is told in words). The keys of old
  messages come down from the backup with their progress and the open rooms decrypt by themselves; a message that
  cannot be read says why (sent before this device was added, key held back, no backup, sent before you joined) with a
  button where something helps. Nothing is created or reset on the server (no cross-signing, secret storage or backup),
  and no QR code is offered.

  ![A device that is not verified: the comparison of seven pictures](userguide/z_media/screenshots/chat-verify.webp)

  ![The recovery key in a masked field](userguide/z_media/screenshots/chat-recovery.webp)

  ![A request of another device pops up](userguide/z_media/screenshots/chat-incoming.webp)
- A message that starts a **thread** says how many replies it has; a click opens the thread beside
  the room, **Close** shuts it (CHAT-108).
- **Pictures** appear in the message when they have arrived. **Files** show name and size and are
  fetched only after **Download** (a file of 25 MB or more is marked "Large file"); then **Save to…**
  copies it where you choose. Decrypted files stay in memory (a bounded cache) and reach a disk only when you save one. Nothing is sent
  to the server: the chat is read-only (CHAT-100, CHAT-107). Formatted messages keep bold, italic, code and code blocks (SOC-080).
- **Saving chats into the vault** (CHAT-400 … CHAT-416): the right-click menu of a message has **Save to vault**,
  **Save thread to vault**, **Save … to vault** (a file, into `z_media/`) and **Select from here** / **Select up to here**
  (or Shift-click), and a bar above the timeline saves the selected range; **Save to vault** on a selected message
  saves the whole selection (and says "Save only this message" on one outside it, CHAT-161). Messages become notes (`type: chat-messages`,
  `chat-thread`) with the network, account, room, event ids and senders in the front matter, replies quoted and linked,
  reactions summarized, edits as their latest text; a message is written once, saving it again or an overlapping range
  adds only what is new. A save never stops the window: it waits for the sync or a file with a line above the timeline (Cancel), and leaving the vault or closing Shale waits for it (a save that fails is told and nothing is closed; only when Shale ends is the text put into the recovery folder, CHAT-580, CHAT-581). A room's **⋯** menu has **Archive this room automatically**: one note per room and day, in the order sent (CHAT-432 … CHAT-434),
  `addons/Chat/<account>/<room>/YYYY/MM/<room> YYYY-MM-DD.md` (the chat folder is below the addons folder, ADDON-014; its files go to `addons/Chat/data/YYYY/MM/<note name> files/`) with the days before and after linked, a message put at its place in time as it arrives, edits and deletions changing it in place.
  Such a room also saves the **attachments** of its messages into `z_media/` in the background (a setting, on by default,
  with a largest file of 250 MB; waiting and failed files are shown with a Retry; a larger file is saved by hand, CHAT-420 … CHAT-424).
  Nothing is written before you type the same consent as for decrypted mail (once per account, Settings → Add-ons → Matrix, where it
  is withdrawn and the folder is set). The notes are found by the normal search (`type:chat-messages`, `network:matrix`), and
  A right click on a room in the room list (the Chat tab and the sidebar pane) opens its archive menu (CHAT-461, #845): Archive this room automatically, Save attachments (On / Off / As the account: the room's own say overrules the setting of the account for that room), Search this room's history, Open the room's archive folder (when it has one) and Archive settings….
  **Search this room's history** in the ⋯ menu (Ctrl+F) searches the room's loaded messages and its saved notes (CHAT-435; `in:` and `room-id:` find one room's notes, CHAT-436), the loaded ones in memory only, and so do the sidebar search and the picker
  (a fourth source Chat: prefix `c:`, fields `from:` and `in:`; a click opens the room, #775); the notes are private for a published site.
- **Sending (#847, #800; specified in CHAT-501 to CHAT-538; built so far: the input box, the Markdown converter, the preview and the send key (part 2a-1), and the guards on real accounts (part 2a-2: the undo window with Undo and Send now, the message as the SDK's local echo with Sending…, Waiting for the connection…, Not sent with Retry and Discard, the warning in an unencrypted room, the hint for a device that is not verified, Element X's strategy for who gets the keys with the opt-in "exclude insecure devices" and the choice of Withdraw verification or Pin the new identity, read receipts and typing notices as settings that are off, and the chat archive that stays read-only toward the server); part 2b: the formatting bar and the emoji picker; part 2e: **Edit** and **Delete…** in the menu of your own messages: an edit goes back into the box with "Editing your message" and **Save** and passes the undo window, a deletion asks first, names the room and the limits, and the vault's copies are purged when the server's deletion comes back with the sync; part 2d: files as attachments (a `[[link]]` or an embed `![[file]]` to a file of the vault, one dialog per file, the personal-data check of a note, the upload as a task with progress and Cancel); part 2f: **Reply**, **Reply in thread** and **React…** in the menu of every message you can read, a box in the thread's panel, a hover bar with six quick emoji beside the picker, and reaction chips you click to take your own back)**: an input box under a room's timeline
  with a Markdown preview that shows what other clients will show (the HTML subset of the Matrix spec; callouts, `[[links]]`,
  embeds and math are not passed on as if they rendered), emoji (picker and `:shortcode:`), a formatting bar that inserts
  Markdown, `[[` completion with the notes editor's list of notes and files (only what a chip would accept; a thread's box lists notes as plain links, CHAT-540, #874), and vault files as attachments through `[[links]]` (only the linked file, a confirmation per attachment naming the
  room, its encryption, the file and its size, and the personal-data check of #835, which also looks for the names and street addresses of your own contacts, #1498). Guards: Enter or Ctrl+Enter to send, a few
  seconds to undo, a warning in unencrypted rooms, read receipts and typing notices off unless you turn them on, Element X's behaviour for who gets the
  keys of your messages (with its opt-in "exclude insecure devices"), and the chat archive stays read-only toward the server.
  A message that waits for the connection goes out when it is back, also after a restart and in rooms you do not open (CHAT-584); one
  that is more than a day old, or of unknown age, holds its room until you choose **Send** or **Delete…** (CHAT-583, #1548).
  You can edit and delete your own messages, thread replies too (CHAT-533, CHAT-534, #871; a deletion is purged from the vault as in CHAT-443 to CHAT-450 when the
  server's deletion comes back; an edit or a deletion that the send queue gives up on later says "Edit not saved:" or "Not deleted:" at the
  message with the reason, Retry and Discard, and Discard of an edit puts the typed text back in the box, #863); you can reply (CHAT-535: a strip "Replying to Ben: …" above the box, the quote in the timeline, the person you answer is mentioned), reply in a thread
  (CHAT-536: the thread's panel has a box of its own with its own drafts, and a message with no thread gets one by its first reply) and react (CHAT-537: hover a
  message for six quick emoji and the full picker, or **React…** in its menu; a click on a chip toggles your own reaction, with no undo window and no question).
  The vault's notes follow all of it as they follow other people's messages (CHAT-538). A room's notification mode
  (all messages, mentions only, mute) can be changed from the room's menu.
- **A message that could not leave** (CHAT-565, SEC-102, #1477): a sent message that the client did not confirm before Shale ended is kept in a plain, owner-only file in the data folder: not encrypted, readable by whoever can read your files or backups and comes back into its box at the next start with a notice that names the room, marked "may have been sent" when it was handed over; it is never sent by itself. Only sent messages are kept; Discard keeps nothing; the person's own sign-out, forget or removal deletes them after a question that counts them; the file goes when no message is left. When the chat program stops before it confirmed a send, Shale asks the account for up to 60 seconds whether it stored it (#1545, EXT-414): stored goes on silently, unknown takes the "may have been sent" path, and a store confirmed only after the text came back is said, so it is not sent twice.
- **Messages that wait for their account** (CHAT-575, #1495): when an account drops out of the settings (edited, damaged, rolled back or synced file) its held and unconfirmed messages are kept in that file at once, with the Matrix user ID and the room's name, shown by a line "N messages wait for an account that is not in the settings." and a window with Copy and Delete…, and go back to their boxes (never sent by themselves) when the account is back under its own id or the same Matrix user signs in again. Typed text stays in memory only.
- **Files as attachments** (CHAT-524 to CHAT-529, #847): a `[[link]]` or an embed `![[…]]` in the box that names **exactly one file of the vault**
  becomes a chip under the box (name, kind, size, a cross to take it out); a link that names none, several or a folder is shown
  in red with the reason and goes as plain text. Pressing Send asks about **every** file in a dialog of its own, one after the
  other: the room, whether it is encrypted ("NOT encrypted: the server and its administrators can read it" in the warning
  colour), how many people receive it, the file and its size, and what the personal-data check of the publishing guard found in a
  note or in a file name (also the names and addresses of your contacts; a list of contacts that is too long to be checked is said, #1498, and so is a contact note of an address book that cannot be read, which is named, #1544); **Cancel has the focus**, nothing is remembered, and Cancel leaves the text and the chips as they were. A note with a
  finding, a note of the chat archive and a note of guarded data (address books, tickets) must be opened from the dialog first
  ("Send anyway (I checked)"); a note that cannot be checked is not sent. The file is read through the vault's checked path (no
  `..`, no absolute path, no symbolic link out, nothing hidden such as `.shale/`), goes as `m.file` or `m.image` with its name
  only, **after** the text, and again only if it is the file that was confirmed. The upload is a task in the indicator ("Sending
  ‹name›…" with its progress, Cancel), the timeline says "Uploading ‹name› 40 %", and a file larger than the server takes, or than
  25 MB whatever the server states, is refused naming the file and the limit.
- Open tabs come back with the others after a restart (CHAT-111). Try it without an account:
  `shale --screenshot out.png --view chat` (also `chat-rooms`, `chat-thread`).

## Forges: issues, pull requests, commits and CI of your forge accounts

The views of the **forge add-on** (the helper `shale-source-forge`, epic #1327, ADR-0081): read the issues, pull requests, commits and Actions runs of GitHub, Gitea, Forgejo and GitLab accounts without leaving Shale. This part is the window's side (#1332); the add-on reads GitHub, Gitea, Forgejo, Codeberg and GitLab accounts (#1331, #1333, #1334), and writing back (#1335) is described below. The add-on is not installed by default: without it the Forges tab says so, with a button to the add-on's page (FRG-026).

- **Commit branches** (#1561): select a repository branch in the Commits view to browse its paginated history.
- **Big answers** (#1567, FRG-280): a commit that changes many files or a long list opens. The add-on takes an answer of up to 8 MiB; above that the window says the answer is too big for Shale to show (not that the forge did not answer) and offers **Open in browser** where the address is known. The number of files of a GitHub commit is right above 300 too.
- **The end of a failed job's log** (#1501, FRG-234, EXT-418, EXT-416): in a run, a failed job has a button that asks for the last 200 lines of its log, once for each click. The lines are plain text (terminal escape sequences, control and direction-changing characters removed; no links) and are held in memory only, never written anywhere. GitHub, GitLab, Gitea and Forgejo 17; Forgejo 15 has no such address. GitHub's storage server gets no token.
- **The Forges view** (a ribbon icon of a forking line, there while the add-on is in use in the vault; FRG-296 to FRG-302): one tab with a tree on the left and the list and the open item beside it. The tree has your **favourites** first and then each account with its owners or groups and repositories, each with **Issues**, **Pull requests**, **Actions** and **Commits**; an account is read when you open it, a page at a time (**More repositories…**), and one that cannot be read says why with **Retry**. A **star** on a repository (or the S key) makes it a favourite. A field on top filters the tree by name, **Search issues…** under it searches all your forges, and the folds are kept per vault. Open items are counted and failed CI marked for favourites (FRG-132, FRG-233).
- **The list tab** (FRG-133, FRG-134, FRG-137): filter chips **Open / Closed / All**, **Mine**, **Assigned**, **Review requested** (pull requests; GitLab has no such filter, the chip has no effect there) and **Label**. The **Label** menu matches **Any of these** checked labels by default. Choose **All of these** to require every checked label. The filter box fuzzy-filters the page at once, and Enter asks the server for the text. A row shows the state as an icon **and** a word, `#N`, the title, label chips, the author, how long ago, the comment count and, for runs, a CI chip with its state in words (pull requests and commits: #1337). `j` and `k` move, Enter opens the detail, `n` and `p` turn the page, `/` goes to the filter box; the footer says "30 of 412", "updated 12 seconds ago" (and "stale, refreshing" when the answer was older than its time to live) and has the refresh button. The commits list shows the short SHA and the subject; the Actions list the workflow, the branch and what started the run.
- **The detail pane** (a split on the right, or in the place of the list on a narrow window; FRG-135, FRG-136): drag the divider to set the width. Long body text, including list items, quotes, code and paths, wraps within the pane. It shows the title, the state, labels, assignees, the milestone, a CI row (FRG-135, FRG-236: a chip per check with its words, each opening its run; the checks of a pull request, by the commit its branch is at, and of a commit are asked when the detail is shown, the row says so while they come and says "the state is not known" with **Try again** when they cannot be read, and a run lists its jobs, the latest attempt of each), the body drawn with Shale's own Markdown and the comment timeline, loaded in pages (**More comments**). **Open in browser**, **Copy link** and **Copy as Markdown link** work; **Follow** makes one note of the item in the vault after a click and **Open the note** opens it later (#1336, FRG-203, FRG-211); a followed note is brought up to date after a run of the index and when a vault opens, quietly and never making a note that is not there; when another vault is opened before the forge has answered a click, no note is made in it (EXT-324). **Writing** (#1335, FRG-180 to FRG-192) is off for every account until **May write** is on: then the detail has a comment box, Close or Reopen, Labels and reactions, and the list footer has New issue and New pull request. A text is previewed (account, host, target, exactly what is sent) and only the Send of the preview sends; close, reopen, labels and a reaction ask one line or one click (the labels line names what is added and taken away, is made from the newest labels, and never cuts a list); text that looks like a token needs a second click (FRG-016). An answer that is not known (broken connection, a 5xx, the helper ended) turns Send off and offers "Check on the forge"; nothing is sent twice by itself. Unsent texts are kept in one file of Shale's own data folder, owner only, not encrypted, never in a vault, and saved before a write is sent (FRG-187).
- **The index** (#1336, FRG-200, FRG-201, FRG-208 to FRG-210): for the repositories in an account's list the add-on keeps open and recent issues and pull requests, the repository, the last 100 commits and the CI state of HEAD in the host's index, offline, brought up to date every 5 minutes by default (`poll_minutes`, 0 to 1440), one request at a time behind what you open and never past the quota; the cursors are the index's token, so a lost index is read in full again. Without a list nothing is indexed.
- **Text from a forge is untrusted** (FRG-012, FRG-013, FRG-014): titles, names and labels lose their control and direction-changing characters, so a hostile title cannot reorder its row; a body is made inert like every text of others (`[[…]]`, `![[…]]` and `file:` addresses stay text), raw HTML is shown as text, a link opens only through the address check of the opener and says its real host while the pointer is on it, `@user` and `#12` stay text, and a picture alone on a line follows the setting for pictures from the web (a box to click while it is off, FRG-014). **Palette commands** (FRG-138): "Forge: open issue…" (a favourite repository, then the number), "Forge: open repo…" and "Forge: refresh", listed once there is an account.
- **Several words in a forge list** (#1628, FRG-310): GitHub and GitLab read them themselves; Gitea, which only searches one phrase, is asked for the longest word and the others are compared with title, text, labels, repository, number and author. Forgejo is sent all words with the longest last; a server that only counts the last one (index `db`) is recognised by one probe and its other hits are dropped the same way (FRG-311).
- **CI state and Actions** (#1337, FRG-230 to FRG-233, FRG-235, FRG-236): the rows of pull requests and commits show a chip with the state of their CI as an icon and a word (a row whose state is not loaded yet has no chip, and its hover text says it is not loaded, never that there is no CI). The state comes from the newest page of runs of the repository (the same request the sidebar makes) by the commit of each run, several runs of one commit put together (failed over running over pending over passed); rows still without a state that are on screen are asked for their checks one at a time, at most 30 for each list and refresh, and a repository that answers three times without any check (and has no run) is not asked for the rest of the list. A state that ended stays until you press **Refresh** or the add-on finds that it changed. **Actions** lists the runs of a repository with the workflow, the branch, what started it, the state and how long it took (not while it is going on); the filter box of that list asks for one branch with Enter, and the detail of a run lists its jobs with a chip and a link each. What is going on is polled: while a run, a list of runs, the checks of the open detail or a drawn row is running or pending, it is asked again 10 seconds after its last answer, once at a time, and never when it is not drawn (a minimized window), when it ended, or after three failures in a row (then **Try again**).
- The views never wait for the add-on: what a request has not answered yet shows "Loading…", a stopped add-on shows "not running" and what was loaded, and what the add-on refreshes in the background (`forge/changed`) is asked for again by the views that show it. `shale --view forge` (also `forge-hostile`, `forge-pulls`, `forge-commits`) shows the views with made-up accounts.
- **Search, `[[g ` and chips for the items of your forges** (FRG-202, FRG-204 to FRG-207, FRG-212 to FRG-217, #1336, #1490): `g:` in the search over everything finds the issues, pull requests, commits and repositories of your favourite repositories offline, by title, number (`1062`, `#1062`, `shale#1062`), label, author and repository, with Shale's own matcher, and a pick opens the item in the forge window (never a generic list); the server search fills in below the local hits after a pause in typing, one request at a time, and only for `g:` (what you look for in a plain search never goes to a forge). `[[g ` lists the same items from the index only (no request; favourite repositories, what you viewed lately, open before closed) and a pick writes one plain Markdown link `[shale#1062](https://…)` (or `[shale#1062 Title](…)`, the setting “Label of links”) in place of what you typed, the title and the address made so that they cannot end the link or begin another construct. In the reading view a forge address of a favourite repository is a chip with the state as glyph and words and the title (`● shale#1062 Add-on search, open`; the words of your own link keep their place with the glyph before them), a hover card names title, state, labels, last change and CI, a click opens the item in the forge window and Ctrl+click (Cmd on a Mac) the browser; in the rendered lines of the editor (not the raw ones under the cursor and the selection, and not with the preview off) the same chip is drawn in room the layout leaves for it, so a bare address reads `● shale#1062 Add-on search, open` and the words of your own link have the glyph before them (FRG-217, #1490); the card and the click work there (Shift+click for the browser) and the text under the chip is the address as written. The text of a note is never changed by a chip. Addresses are compared normalised; one that is not in the index, of another server, in code, a picture, or with the add-on off is the plain link it was.

## NetBox: links to the objects of your network

The **NetBox add-on** (the helper `shale-source-netbox`, #1585, ADR-0085) searches and describes the objects of your NetBox servers. It only reads.

- **`[[n ` search** (NBX-004 to NBX-006): devices, virtual machines, IP addresses, prefixes, VLANs, sites, locations (rooms, NBX-012) and, when chosen, racks, circuits, clusters and tenants; the best first, names that begin with the text before the rest, and **every hit reachable by scrolling**, one page at a time (NBX-011, EXT-461 to EXT-463); a VLAN row begins with its ID. A pick is a plain Markdown link to the object's page. The letter is a default (setting `link_prefix`).
- **Several words** (NBX-017, NBX-018, EXT-520): the objects that match all of them, each word in another field or in the name of the site (`A1 224`), `"two words"` as one; a page asks NetBox at most 24 times.
- **Custom fields** (NBX-019, NBX-020): up to five named per account are searched too (text, URL, choice, object, whole number), and the row says which field it was; NetBox 4.7 tried.
- **Card** (NBX-007): the fields of the object that have a value, its custom fields, its status and tags; no comments.
- **Accounts** (NBX-002, NBX-003, NBX-009): several servers, also below a path; a token without write permission is enough, both kinds of token; **Check the account** names the version and what may be viewed. The token is in the system keyring, and the add-on never sees it.

## Immich: pictures of your photo library

The **Immich add-on** (the helper `shale-source-immich`, #1586, ADR-0085) finds the pictures of your Immich servers, links to them, downloads them and describes them. It only reads.

- **`[[i ` search** (IMM-003, IMM-004, IMM-006): by file name, by description and, when the account has it on and the server has smart search, by what is in the picture; a row shows the day taken and the city; every hit is reachable by scrolling, one page at a time (IMM-013, EXT-461). A link is a plain Markdown link to the picture's page. The letter is a default (setting `link_prefix`).
- **Several words** (IMM-014, IMM-015, EXT-520): the pictures that match all of them, each word in the file name, description, day, city, country or kind, `"two words"` as one; a page asks Immich at most 7 times, and the smart search's hits come last.
- **Small pictures** (IMM-012, EXT-457 to EXT-459): the rows and the card of a picture or a video have the small copy that Immich makes, asked for once the list stands still, kept in memory only; without `asset.view` there are words only.
- **Download** (IMM-005, IMM-008, IMM-009): a row of a picture can be saved into the vault instead, in the chosen size and with or without its location (`picture_size`, `picture_location`, EXT-449 to EXT-452); a video is only linked. The palette has **Insert Picture from Immich (download into the vault)**, and both **Insert** menus have **Picture from Immich**.
- **Card** (IMM-007): file name, date, place, camera, lens, exposure, size, albums, people, tags and description. Coordinates are never shown.
- **Accounts** (IMM-002, IMM-010): several servers, also below a path; an API key with `asset.read`, `asset.view` and, for originals, `asset.download`; **Check the account** names the version and what the key may do. The key is in the system keyring, and the add-on never sees it.

## Shared lists

An add-on with shared lists (today **KitchenOwl**, the helper `shale-source-kitchenowl`, ADR-0091) shows the lists of your accounts, such as the shopping lists of your household. Where the add-on can write (KitchenOwl can), entries are ticked off, put back, added and given another amount; no note or file of the vault is written.

![Shared lists: the lists, the entries by section and the details](userguide/z_media/screenshots/shared-lists.webp)

![Shared lists in the right sidebar beside a note](userguide/z_media/screenshots/shared-lists-side.webp)

- **Where** (EXT-570): an icon in the ribbon for each such add-on that is on and has an account (the vault does not have to record the add-on), a tab, and a panel of the right sidebar that shows one list and works beside a note. The command palette opens both.
- **The view**: accounts, groups and lists on the left; the entries by section with amount and who added them; the details of the chosen entry; what was bought recently in a section of its own; a filter by name; the web page of a list opens in the browser.
- **By keyboard** (EXT-571): arrows (`j` / `k` too with Vim-style editing), Enter, `/` for the filter, Tab between the panes, Esc back, F5 refresh. The keys are listed in Settings -> Keybindings, can be changed there and are shown beside the buttons. **Show the shared lists** (`global.shared_lists`) has no default key.
- **Changing** (EXT-598 to EXT-603): Space ticks off or puts back and goes to the next open entry, E changes the amount in the row, A adds (`2 l milk` or `milk, 2 l`), Ctrl+Z takes back, W opens what waits. A change is kept on this computer first and sent when the server can be reached; an entry says in words that it waits. When somebody else changed the same thing, both values are shown below the entry for you to decide. Removing an account with waiting changes names them first.
- **When the server is asked** (EXT-566): only while a list is on the screen, every 30 s unless the add-on says otherwise, and on Refresh. Nothing at the start of Shale. The last state is kept on this computer only and shown without a connection.
- **KitchenOwl** (KOW-012 to KOW-023): the address, a name and a long-lived token that you make in KitchenOwl; **Check the account** names the version, whose token it is and the households. The token is in the system keyring, and the add-on never sees it.

## Paperless-ngx: the server of a vault

![Settings → Add-ons → Paperless](userguide/z_media/screenshots/settings-paperless.webp)

- **Settings → Add-ons → Paperless** (DMS-003, DMS-025 to DMS-029): one Paperless-ngx 3.x server per vault: its address (`https`; `http` for this computer only; no user name or password in it; a `/api` suffix and a trailing slash are removed), other addresses of the same server, the prefix of the `[[` completion (one to three letters or digits, `d` by default, never one another completion uses), and what a picked document does by default (a link, or a download). They are saved in the vault's settings and travel with it; the token is typed into a password field and kept in the system keyring of this computer only (without a keyring: for this run, with a notice), never in a file of the vault. **Test connection** asks the server with the typed address and token, without saving them, and says that it speaks API version 10, who the token belongs to and how many documents it may read; the errors are in words (refused token, not reachable, a Paperless before 3.x). **Remove the server** forgets the settings and the token; the token goes only after the settings are saved, stays while another vault uses the same server (or cannot be looked at), and the person is told (DMS-064). 
- **Insert a link from …** (EXT-444, #1584): the command palette has one command for Paperless (when the vault has a server), for the forges and for every add-on that is a link source (NetBox, Immich), opening their list with its own search field at the cursor; the selection becomes the label, and the pick is one step of undo.
- **Link sources of add-ons** (EXT-431, EXT-435, EXT-436, EXT-448, #1584): an add-on that declares `[link_source]` has a letter of its own after `[[`. Its server is asked 300 ms after the last key, from 2 characters on, at most one request per account at a time; the list shows up to 8 finds, the accounts in turn, and up to 3 notes whose names begin with the typed text below them. A pick writes an ordinary web link; a find outside the account's server is dropped; answers stay in memory for 60 s.
- **The card beside the list** (EXT-466 to EXT-469, #1625): while the list of a link source is open, the card of the highlighted find stands beside it (right of it, else left, else nowhere), never over the list or the line being written, and takes no focus or click. It is asked for after the highlight rested 300 ms, one request at a time, from the same cache as the card of a link. Moving the pointer over a row highlights it.
- **Download from a link source** (EXT-441, EXT-447, EXT-449 to EXT-452, #1584): a picture found in the list of a link source can be saved into the media folder instead of linked (Download button, or Alt+Shift+L), in the size (original, 1024, 2048, 4096) and with or without the location chosen (Alt+Shift+S, Alt+Shift+G). The web link stands in the note until the file has arrived, one undo returns to it, the first download of an add-on per vault asks, the file is told by its content, never written over another and reused when the vault has it.
- **`[[d ` completion** (DMS-031 to DMS-038, DMS-065, DMS-066, #969, #1615): after `[[`, the prefix and a blank (`[[d rechnung`) Shale searches the titles and then the full text of the Paperless server (DMS-070, `*` as a wildcard and Paperless' search syntax), 250 ms after the last key and from two characters on, on a background worker. Several words are found in any order and words in quotes together; a word that is the name of a correspondent, document type or tag also finds by it, with the other words in the title (DMS-067, DMS-068, #1628). The documents found are listed under a "Paperless" header with their created date, correspondent and document type, eight in sight; every hit of the server is reached by scrolling or the arrow keys, 20 loaded at a time near the end, and the last line says how it stands; Enter or Tab (or a click) writes the plain Markdown link `[Title](https://paperless.example/documents/12/details)`, Esc closes the list. The last 32 queries are kept for a minute, so going back by one letter asks nothing; a late answer to an older query is dropped. An error is one muted line ("Paperless: token refused", "unreachable"), never a dialog. The plain `[[` completion and a vault without a server never send a request. Downloads, uploads and the recognition of the links come in the next steps of the epic (#870).
- **A picked document** (DMS-039 to DMS-047, DMS-063): the link or the download is chosen by the vault's default, a note's front matter key `paperless: link|download` and Alt+Shift+L (definable); a download keeps the Paperless link as its placeholder, fetches only the archived PDF (checked from its bytes, at most 100 MB, named from the title), asks once per vault whether Paperless files may be saved, writes it into the media folder, replaces the placeholder by the file's link with the Paperless link beside it, and records the origin in `.shale/paperless.json` (on git sync's ignore list and in its personal-data check); the same unchanged document is linked, not saved twice. The uploads come in the next steps of the epic (#870).
- **Paperless links in notes** (DMS-057 to DMS-062, #972): a plain Markdown link `[Title](<base>/documents/<id>/details)` is recognised by the vault's base address and aliases (also without `/details`; scheme and host without regard to case; nothing else, so no request ever goes to another address). It opens in the system browser; a right click in the editor or the reading view offers Open, Download (the link is the placeholder of the download of a pick, with the consent of the first save; an alias link downloads from the base address) and Copy address; resting the pointer on it shows a preview (title, date, correspondent, type, tags) from one read of the document on a background task, kept for the session, and an unreachable server shows the link's own text and no error. **Settings → Add-ons → Paperless → Rewrite Paperless links…** (with aliases) shows the links of this note or of the vault that use an alias and, after a confirmation, turns them into links on the base address, skipping code and notes that changed meanwhile, each write an undoable note change. The reading view, the site export and the PDF exports treat these as ordinary external links.

- **Upload to Paperless** (DMS-048 to DMS-056, DMS-024, DMS-030, #971): the context menu of a file of the vault (with a server in the vault, for a type Paperless takes: PDF, pictures, text, Office files) and the ⋯ menu of a note (the link under the cursor, or the selected name) offer "Upload to Paperless" (the file's name as the title, the server's defaults) and "… with details…" (title, date, correspondent, document type, tags and, when the token may list users, the owner, filled from the server's whole lists, however long). The first upload in a vault asks once for consent (the one answer of the download, DMS-054); the SHA-256 of the file is asked of the server first and a document that is there already is shown with a link, to upload anyway or cancel (DMS-050); a private copy is sent and its task polled in a background job with Cancel (DMS-055, DMS-056); an Office file the server refuses is explained with Tika and Gotenberg (DMS-051). The local file is kept, the Paperless link is added next to the local link and the origin is recorded in `.shale/paperless.json` (DMS-052); a toast gives the address of the document (DMS-053). A link to a file outside the vault is refused.

## Zammad: tickets of your helpdesk as notes

Zammad is an **add-on** (`crates/shale-addon-zammad`, Settings → Add-ons → Zammad, #1020): it runs as the helper `shale-source-zammad` next to the `shale` program in the sandbox of EXT-031 without any network of its own (it reaches Zammad only through the host's `http/request`, which adds the token), on Windows inside the program until its sandbox is verified (#1046); macOS runs the helper in its Seatbelt sandbox like Linux. An install of the built-in Zammad moves over by itself at the first start (accounts, tokens, data files, retention settings; the notes stay where they are, EXT-108), and the first note it writes into a vault asks you once (Allow or Not now, EXT-020).

![Settings, Add-ons, Zammad](userguide/z_media/screenshots/settings-zammad.webp)

- **An account** (Settings → Add-ons → Zammad, ZAM-001, ZAM-002, EXT-104): a name, the address of the Zammad server (`https`, or `http` on this computer), the token (a personal access token with `ticket.agent`; it is kept in the system keyring like the other accounts' secrets and never in a log or on a command line), the folder of the notes below the addons folder of the vault (default `Zammad-Tickets`, so `addons/Zammad-Tickets`; the notes are in `<year>/<month>/` of the ticket's creation, the attachments in `data/<year>/<month>/<number> <title> files/`, a note you move there stays where you put it, ZAM-045, ZAM-050, ZAM-053), the queries and the sync settings. **Check the account** (a button of the form, with a spinner while it asks; like **Add an example** and **Preview** it makes a call of its own from the form as it stands, with the token typed or the stored one of an unchanged address, so it works for a new account too, EXT-390) says who the token is, whether it may read tickets (a token without `ticket.agent` is not refused by Zammad, so the right is found by asking for another user) and whether the search has an index. Saving makes the computer the one that syncs the vault.
- **Only configured queries are synced** (ZAM-013 to ZAM-017): named queries in the syntax of Zammad's search box, with examples to start from (tag, group, state, title, own tickets, a time range, a text in articles), a **Preview** button on each query row (the count and the first five titles, asked in the background as the sync would ask, ZAM-015, #1094) and a pause switch. **An age limit** (ZAM-124, #1094): *Only tickets updated in the last (days)* (0: none) counts from a ticket's last update, back from the time of each run, and is part of the search text, so the question before a first sync and the preview count what is fetched; the narrower of it and the global fetch window wins, and it never changes a note that exists. A query whose text changed, or a widened limit, runs completely once (ZAM-125). A ticket that several queries find is one note that names them all.
- **The sync** (ZAM-030 to ZAM-040): the first run of a query fetches everything in order of the ticket ids with progress and Cancel, resumes after a stop and asks first above 2000 tickets; later runs ask `(<query>) AND updated_at:[<last good start minus a day> TO *]` (the range form is the one that works; the day is fixed, there is no "look back days" setting any more), fetch only the tickets whose `updated_at` differs from the note's `zammad-updated-at`, and never record a run that had a failed page or ticket. One task per account in the busy registry, by hand, at start and every hour by default (off, at start, 1, 3, 6, 24 hours). It **never deletes**: nothing of a vanished ticket, a removed query or a removed account leaves the vault, except through the optional retention of the next point.
- **Retention and the fetch window** (ZAM-046 to ZAM-049, USE-029, USE-030, #878): a cache row of the add-on ("Zammad: …", reported by the add-on while it runs, EXT-058) in Settings → Data → How long caches are kept and in Data usage, like the other caches; its settings are the table `caches.addons."zammad/tickets"`. *Keep tickets for N months* (off by default; asks first, with the number of notes it would touch) moves an older ticket's note and files to the vault's trash (its id is retired on this computer) or anonymizes it (names, addresses and phone numbers become `Person-xxxxxx`, the files go to the trash, the sync leaves the note alone); a file that another note still links to is never trashed: it moves to `addons/shared/data/<year>/<month>/<hash>.<ext>` with every link to it rewritten (ZAM-119, ZAM-120, ADDON-032 to ADDON-034, ADDON-037, #999); *fetch tickets updated within* limits what the sync fetches. The contact notes of the Zammad address book come with it: a contact that no younger ticket names goes to the trash too (ZAM-048, #1017). The scheduled cleanup runs it, "Clean up now" runs it at once. Data usage also lists the sync state (a cache) and the retired ids. The account page links to these settings.
- **Every external source shows the same five things** (USE-031, DEV-094): Saved, Caches, retention settings, the scheduled cleanup and its data-collection window; a table in code and its audit in the spec keep mail, calendar, social, Matrix, Zammad, web pictures, Typst templates and the clipper honest. A vault with saved social posts shows **Saved social posts** (USE-033) and **Web clips** (USE-034, the clipper keeps no cache, CLIP-089) among its lines. The fixed windows are shown with the retention settings (USE-032): mail's first sync (3 years, MAIL-032) and the range of a CalDAV calendar (4 months back to 13 months ahead, CAL-002; it keeps no cache on disk, CAL-035).
- **One computer syncs** (ZAM-044): the vault names it (`addons.zammad.sync-device` in its settings, "Sync on this computer"); the others show "Synced on …, last at …" and never contact the server.
- **A note per ticket** (ZAM-050 to ZAM-057): `<YYYY>/<MM>/<number> <title>.md` (the month the ticket was created; the title part is frozen at creation), the properties of the ticket (state, priority, group, owner, customer, people, organisation, tags as `zammad/<tag>`, dates, the queries, `zammad-id`, `zammad-url`, `zammad-updated-at`, a fingerprint), the title, and each article as a heading with a `zammad-article` block and its text as Markdown in a callout of its kind (from the customer, to the customer, internal, system, ZAM-134; nested quotes kept, the signature as the line `-- `; articles written earlier stay as they are). Attachments go to `data/<YYYY>/<MM>/<number> files/` (25 MB cap, a larger one is linked back to Zammad; a tiny signature logo that repeats is left out; a file counts as already there only while it holds the bytes Shale wrote for that attachment, else it is downloaded and compared and a different file gets the next free name, EXT-415); a picture pasted into a mail stands in the text where its `<img>` was (ZAM-058); custom ticket attributes named in the account are written as `zammad-<name>`. The same ticket gives the same bytes, a new article is appended and the others are not touched.
- **The tickets view is a tree** (EXT-121, EXT-122, ZAM-123, #1067): a family whose manifest declares a `view` (the Zammad tickets do) is shown as account, group (a value `A::B` is `B` below `A`; none: "No group", last), year, month and ticket, newest first, instead of the flat list of EXT-119. A ticket row has its title, its state and its age since the date key (Zammad: the creation): "today", "3 d", "5 mo", "2 y" in whole units, none for a date in the future; the state type is told by a mark (a dot for open, a ring for pending, a tick for closed) and by a quieter text, not by colour alone. Every branch counts `open/total` (hover: "4 open of 31"; only the type `open` is open; a family without a state type shows the total). The accounts start open and the groups closed, an opened group shows its newest year and that year's newest month; the person's open or closed choice per branch is kept per vault in `.shale/state.json` (the default moves, so a choice is kept as made; choices of absent branches stay until the bounded list needs room). Only the rows in view are drawn; the model is made from the vault's note index, once per changed note. Up, Down, Left, Right, Home, End and Enter work while the tree has the focus and no text field does; a click or Enter on a ticket shows it in the **reading pane** beside the tree (below), Ctrl+click and middle click open its note in a new tab; the Filter box filters by title and opens the tree along its matches.
- **Filters of the tickets tree** (EXT-124, ZAM-123, #1067): a Filter button and chips above the tree, no query language; different filters are AND, several values of one filter OR; each chip is removed alone, Clear all removes them all. Time (this year, younger or older than N days, months or years with the tree's own age rules, a range with both days), state, group (it includes the groups below; No group is a value; right click on a group: Only this group) and the filters a family declares: choice, person (one value for the same name in customer, owner and people), tag (the prefix not shown) and department, which is read from the contact note that the customer links to. The lists of values are sorted, have counts and a search field and draw only the rows in view; the items and the lists are made again only when the notes, the chips or the day change. With chips alone the folds work and are saved, branches without a match are left out and the counts are those of what is left; the words box keeps its behaviour. The open ticket stays in the reading pane. The chips are kept per vault in `.shale/state.json` (`tree_filters`).
- **The reading pane of a ticket** (EXT-123, #1067): beside the tree, read-only: the title, the header (the keys the family's `view` names, in that order, under readable labels; a person is a link; times in the computer's time zone; the state with the mark of the tree), the articles in the order of the note drawn by the reading view (so a remote picture, a link or an embed obeys the rules and settings of the reading view; the fence and keys of the block are not shown; a section that cannot be read is plain text with a line that says why) and your own part. Nothing in it writes to the note (a task box does nothing). The thread is read once per changed note and only the part near the visible one is laid out, so hundreds of articles scroll smoothly; a new ticket starts at the top, a sync keeps the place, a vanished note closes the pane. "Open ticket as note" opens the note in a tab; Up and Down move the selection only (as in the mail view). The width of the tree is dragged and kept (`addon_tree_width`); below 568 points the view shows the tree or the pane with a Back button.
- **Open in the source** (EXT-125, ZAM-126, #1108): a note layout may name the owned key that holds the web address of its item (`source_url_key`; Zammad: `zammad-url`). The host draws, from that property and writing nothing into any note (so notes imported earlier have it at once): the link **Open in Zammad** in a row between the title and the text of a ticket note, in the editing and the reading view and with the properties folded or not (a row above the text box, so cursor, line numbers, scrolling and selection are untouched); the button of the same name beside Open ticket as note in the reading pane; and the same entry, with Open ticket as note, in the right-click menu of a ticket in the tree. The command `note.open_source` (scope Note view, no default key) does it for the open note and says so for another. One helper (`addon_ui::source_link::address`) decides what is an address for all four places: only `http://` and `https://` with a host, at most 2000 bytes, no control, blank or invisible character, no user name before the host; the opening goes through `opener::open_url` again like any web link. The note is read once per changed note (cached by the vault index's `Arc` and the add-ons that are on). A note of no family, a switched-off add-on or a value that is no address shows nothing.
- **The links panels follow the ticket in the pane** (EXT-126, #1115): Backlinks, Outgoing links, Outline and the local graph read `ShaleApp::panel_path()`, the open note or else the note the reading pane of the active add-on view shows (`current_path()` stays none, so history, properties, rename and trash never act on it); a click opens the note and Back returns to the view with the same ticket; Fix link is not offered for it.
- **Your text survives** (ZAM-038, ZAM-039): other properties, your own tags and everything from `## My notes` on are kept byte for byte; an edit of what the sync owns is kept as a conflict copy `<name> (my edit <date time>).md` when the ticket changes.
- **The Zammad contacts** (ZAM-056, ZAM-060 to ZAM-062, ZAM-067, #1017): the people the tickets name (customer, owner, the authors Zammad knows) get one note each, `type: person`, `source: zammad`, in the address book `addons/Zammad-Kontakte/<YYYY>/<MM>/` (added to the vault's address books by the first sync; dated by the user's creation in Zammad; a note you move there stays where you put it), with name, e-mail, phone, mobile, department, organisation, role, VIP and active; the ticket notes' `customer`, `owner` and `people` are `[[links]]` to them, a person Zammad does not know stays text. A change in Zammad (also a deactivation, `zammad-active: false`) changes the note at the next sync, the system user and robots get none, other properties and the text below the front matter are kept byte for byte, and your own address book is never written. **Matching with your own contacts** (ZAM-063 to ZAM-066, #1017): after each sync, and when a note of your own address book changes, each Zammad contact is matched with an own contact by the organisation's user ID (an attribute of the Zammad user, named in the account, and a property of your notes, the ID property of your own address book in Settings → Vault → Address books), then by any e-mail address, then by the unique full name; what is not unique on both sides is a possible match you Confirm or Reject, and a link you made or a rejection is never changed by a run. The result is `own-contact` and `own-contact-match` on the Zammad note (your own notes are never written); an own contact shows "Also in Zammad: …" with the ticket count and a Zammad contact "Own contact: …" and how it was matched, in the reading view, the card, the peek and the `[[p` picker.
- **Removing an account** (ZAM-010) clears its token and its sync state and keeps every note and attachment it made. Data usage lists the tickets of the vault (ZAM-085).

## People (contact notes)

![People list](userguide/z_media/screenshots/people-picker.webp)

- **The addons folder** (ADR-0058, ADDON-001 to ADDON-026 and ADDON-039, #890): everything a source syncs, imports or caches into a vault (mail and event imports, saved posts, saved chats, web clips, Zammad tickets and contacts) is to live below one folder of the vault, `addons/` by default, a per-vault setting in Settings → Vault → **Addons folder** (ADDON-008) that must be a folder below the vault and is checked, on the resolved path, when it is saved and each time it is used (a `..`, a full path, a drive or UNC prefix, a name a platform cannot hold, a link or junction that leads out, the vault root, `.shale/` and `.git/` are refused, ADDON-003 to ADDON-007). Each source has `<source>/<YYYY>/<MM>/` for its notes and `<source>/data/<YYYY>/<MM>/` for its files, by the item's own date in local time (ADDON-009, ADDON-010); the person's own address book and `z_media/` are not addons (ADDON-015). The one list of the source folders (`source_folders::source_folders`, ADDON-019, NAV-076) names each source's folder below the addons folder and, until the existing vaults are moved, the folder the setting names today. The Zammad tickets, the mail and event import and the saved posts already use it (ADDON-009 to ADDON-011, ZAM-045, ZAM-050, ZAM-053, IMP-003, IMP-004, IMP-006, SOC-012), and so do the guards (ADDON-019, ADDON-025): the ignore rules name one rule for the addons folder, the push check, publishing and the personal-data check treat everything below it as private, a note dragged out of it stays private by its type and Shale says so, and the data usage lists each addon by its folder. The one-time **move of existing vaults** (ADDON-020 to ADDON-024, ADDON-027 to ADDON-030, `addons/migrate.rs`) runs at every start as a background job with progress and Cancel (JOB-001), **after a question the first time on this computer** (ADDON-041, #1389: the folder, what moves where and how many notes get links rewritten; Move is the yes, saved in the device settings as `addons_move_yes`, Not now changes nothing; until the answer the sources and add-ons write nothing): the notes of the chat archive, the mail, event and post imports and the web clipper that lie outside the addons folder (found by type, wherever they lie: the chat archive and clip folders are global settings that are converted once at the first start to their last name and never name an old vault folder, ADDON-039; Zammad is not part of it) go to `<source>/<year>/<month>/` and their files from `z_media/` to the source's `data/` folder (a file another note embeds is copied), every link in the vault is rewritten by the engine of rename (VAULT-013, VAULT-016), nothing is overwritten, a file that cannot be moved stays and is tried again at the next start or with Settings → Vault → **Move now**, an interrupted move resumes before any sync (a journal in the device-local state) and the syncs wait while it runs (each move is written to the journal before it is made, ADDON-043), a note whose links could not be rewritten is an open link, listed in Settings → Vault and tried again at every start without holding up the sources or the sync (ADDON-042, #1401), one history snapshot holds the move, and `addons_moved` in the vault's settings tells a second device that the files are moved and a Shale older than that layout to update. Changing the addons folder asks and moves the whole folder with its links (ADDON-008). **A file that a private note links counts as private** (ADDON-036, ADR-0063, #999): the push check holds a picture or PDF in `z_media/` or `addons/shared/` that a ticket, mail or other private note links, and publishing leaves it out (the public note shows the link as text with a warning) unless the private note is published too, because the link index decides, not the folder. The push to a sink (the XWiki's) asks the same rule, with the notes that sink really sends (ADDON-044, #1515): such a file is not sent and not shown by any page, the result names it once for each note, and a file sent earlier stays on the XWiki and is reported there, never deleted (EXT-200, XWIKI-191; a sink that sends the whole vault keeps every file). The Git LFS media patterns have no folder, so they cover `addons/shared/` too (SYNC-101), and publishing copies every vault file a note links, also outside the note's folder (SITE-097).
- Contact notes live in the **address books** of the vault: a named list of folders (Settings → Vault → Address books: add, rename, remove). The first book of your own is the people folder (default `Adressbuch`), where new contacts are made; an old vault with only a people folder shows it as one book "People". A click on a red link (or `gt`) asks where to make the note: **Use <person>** first when a person of any book has that name (also "Last, First"), then **New person in <book>**, **New note in <usual folder>** and **New note in another folder…** (the books come first on an attendee line); a note made in a book has no date prefix and has `created:`, and a note moved into a book becomes a person note (LINK-042, LINK-043, PPL-022 to PPL-027, #1204).
- **A link to a missing person makes the person** (LINK-042 to LINK-044, PPL-022 to PPL-027, #1204, #1236): a click on a link to a missing
  note asks where to make it: **Use <existing person>** first when a person note of any address book matches the name or address, then
  a new person in an address book (no date prefix), a new note in the usual folder or another folder. On an attendee line (under an `Attendees` heading or in the `attendees` property, also in a callout
  or a table cell) the address books come first, elsewhere the usual folder. A note made in an address book has no date prefix, a note moved into one becomes a
  person note, and the book's person template is used when its folder rule names one.
- Type `[[p ` and a name to pick a person from any of the books. The link that is written is a normal
  `[[Name]]` link, so other markdown tools understand it too. "New contact" makes a contact note
  from a template (e-mail, phone, organization, notes).
- When importing, the sender, recipients, organizer and attendees are found and matched to
  contact notes (by e-mail address anywhere in the note, else by name; "Müller, Hans" = "Hans
  Müller"). An unquoted display name such as `Müller, Hans <h@example.org>` stays together in an
  attendee or recipient list (PPL-058, #1558). Known contacts and new senders are ticked; for ticked people without a note one is
  made. The imported note gets a `people` property with links, so each contact note's backlinks show
  every mail and meeting with that person. Automatic senders like "noreply" are left out.
- **Person colours** (PPL-004 to PPL-012, ADR-0070, #1184, #1182): a person note (in an address book or with `type: person`) can have a colour
  of its own (the property `colour`, or `color`: one of the 12 palette names or `#rrggbb`), set in the **colour row** of the contact card
  (12 swatches, Automatic, a field, and the colour as it resolves with where it comes from). The 12 people linked from the most notes
  of the last 90 days get an automatic colour, sticky and kept in the cache `.shale/person-colours.json` (never in a note), counted again in
  the background at most every 10 minutes. Every colour is lifted per theme until it reads (4.5:1 as text, 3:1 as a surface) and the 12 stay
  apart in every theme. Settings → Vault → Person colours: own, group and automatic (default), own and group only, or none (`person_colours`).
  The resolver (`people/colour/`) finds a colour by path, e-mail, Matrix id or name for the other places that show a person.
  Person values of the properties card (from, to, cc, organizer, attendees, customer, owner, people), the sender of a mail list row and
  the From/To/Cc lines of an open mail (matched by address), and the names and avatars of the live chat timeline (by Matrix id, else by
  name) take it, each with a dot before the name (PPL-014, PPL-015, PPL-016 live part, #1186).
  **The graph** (PPL-018, #1187): a person node of the vault graph and the local graph, in the force layout and in the year rings, is filled with
  the person's colour (split when it has two); the open note and the node pointed at keep their accent as a ring around that fill.
  Exports colour links to people (PPL-019, PPL-020, #1188): the built-in PDF, the site (class `shale-person`, colours as CSS custom properties for light and
  dark, underline in the colour), TeX, Typst and Word (character style `Shale colour RRGGBB`) write the colour Shale computed; a link
  turned into plain text gets none. The command-line exports read the colours from the vault's setting and its kept automatic choice.

![Person colour swatches in the contact card](userguide/z_media/screenshots/people-colours.webp)

![Import with people and tags](userguide/z_media/screenshots/people-import.webp)

## Tags found automatically (no server, no AI)

- **Links to people are coloured** (PPL-013, #1185, #1182): a link to a person note (by name, alias or path) is drawn in the person's colour in the editor and the reading view (link text in the colour, a paler underline; split in the reading view for a group colour and a personal one); a missing link keeps its colour, `person_colours: off` colours nothing, and nothing is added to the note.
- Tags of the vault that are written in the imported text are set right away
  (`#lecture-hall-b` for "Lecture Hall B", the last part of nested tags too).
- Shale also learns, from the notes in the vault, which words are typical for each tag (words in
  most notes with the tag and rarely elsewhere) and suggests those tags when an import contains
  several of these words. It is plain counting: the same notes always give the same suggestions.
  It is learned again in the background now and then and kept in `.shale/tag-words.json` in the
  vault (once the vault has a `.shale/` folder of its own; a folder that is only opened gets none).

## Settings that travel with the vault

- **Settings** (Ctrl+, or the ribbon button) has a tab per domain in a list on the left: Vault, Editor,
  Appearance, Fonts, Calendar, Data, Help and Keybindings, with the pages of the add-ons and of the built-in services below Add-ons. It opens on the short Vault
  page, and later on the tab you used last.
- **A search over all settings** sits at the top of Settings (Ctrl+F, or `/`, focuses it). It finds a
  setting by its name, its description (the one in the settings file) or its tab, and a key action
  by its name or its keys (`ctrl+h`, `F6`). ↓ / ↑ and Enter, or a click, go to the result: the tab
  is shown, the page scrolls to the setting and a box pulses around it for a moment (it stands
  still where animations are off). Every setting of the dialog is in one table (`settings/registry.rs`)
  that tests keep complete.

  ![Settings with the search for "cursor" and its results, each with its tab](userguide/z_media/screenshots/settings-find.webp)

  ![The Vault tab of Settings](userguide/z_media/screenshots/settings-vault.webp)

  ![The Editor tab of Settings](userguide/z_media/screenshots/settings-editor.webp)
- The settings of the program itself are one text file, `~/.config/shale/config.toml`, with a
  description above every setting. "Open settings file" (top right of Settings) opens it in a tab (no note, no
  vault file); saving applies the values at once, a change from another editor is picked up within a
  second, and text with an error is not saved (quitting puts it in the recovery folder instead of losing it). An old `config.json` is moved over at the first start.

  ![The settings file in a tab of its own](userguide/z_media/screenshots/settings-file.webp)
- Each vault keeps its own settings in `.shale/settings.json` (people folder, bibliography, git sync) and its
  session in `.shale/state.json` (open notes, recent tags), so a vault
  behaves the same on every computer. What the sync's privacy check would hold back (a contact's open note, its encoding, a tag or
  filter with a name, the remembered import folder) is kept in `.shale/state-private.json` instead, which stays on this computer. The undo histories of the notes (`u` in vim-style editing)
  are kept for 30 days (a setting) in `.shale/undo/`, one file per note; that folder stays on the computer
  and is not committed by git sync. In a vault in a cloud-synced or network folder, `state.json` and the undo
  histories are kept outside the vault, in Shale's data folder, so two computers do not overwrite each other's
  tabs, and leftover `.shale-tmp-*` files and `state.sync-conflict-*` copies are removed. Settings of the program itself (appearance, calendars,
  known vaults) stay in `~/.config/shale/config.toml`.
- **The bibliography of a thesis** (EDIT-122 to EDIT-128, CFG-079, #645, #646; the first parts of thesis writing,
  ADR-0039, #642). A note names its literature in the property `bibliography:` (a path in the vault, a file name or
  `[[refs.bib]]`; a list names several), and **Settings → Vault → Bibliography file** is the default for notes without
  the property; a thesis that is a folder of notes (a book) takes the properties of its folder's note, for every chapter.
  The file is a BibLaTeX or BibTeX `.bib` file as Zotero (Better BibTeX), JabRef or Citavi export it. Shale reads it
  in the background into an index of the keys (author, year, title, type), skips and counts an entry that cannot be
  read, rebuilds the index when the file changes, and says in Settings what the file holds and which keys the open
  note cites that the file lacks. Citations are written as in Pandoc (`[@key, p. 12]`, `[see @a; @b]`, `[-@key]`,
  `@key`), figures, tables, equations and sections carry labels (`{#fig:results}`) and are referred to as
  `@fig:results`; one scanner reads all of it and rules out e-mail addresses, mentions, code, math and links.
  **In the editor**, after `[@`, `; @` or `@` a list offers the keys with authors, year and title (the tag list of
  EDIT-120, with the same keys), and after `@fig:`, `@tbl:`, `@eq:` and `@sec:` the labels with number and caption;
  the pointer on a key shows its entry and on a reference its number and caption (Ctrl+click keeps it open); an unknown
  key, a reference to a label that does not exist and a label used twice are red like a broken link, and so is text
  that looks like a label and is none (`{#fig: a caption}`: a space in the id, or a place where no label is read),
  its peek giving the reason and, after an embed, the line to write instead (EDIT-192) with a button that writes it, one undo step (right click, EDIT-199); every export warns of it.
  **In the reading
  view** a citation is drawn as the chosen style writes it (`citation-style:` `numeric`, `authoryear`, `alphabetic`,
  `ieee` or `apa`, formatted with the CSL engine `hayagriva`), a reference as its word and number in the language of the
  note (`language:` `de` or `en`: "Abbildung 3", "Figure 3"), figures, tables and equations with their number and caption
  (above or below as `figure-caption:` and `table-caption:` say; continuous or per chapter as `float-numbering:` says,
  the chapters of a book counted in reading order, appendix chapters lettered), and the list of references at the end or
  at `<!-- shale: bibliography -->`. **The LaTeX export** writes all of it (TEX-044 to TEX-048, #647): citations as
  `biblatex` commands (`\autocite`, `\textcite`) with biber and the style of the dialog, the note or the template
  set, the `.bib` file in the work folder, the list of references at the end or at the marker; labelled figures and
  tables as floats with `\caption` and `\label` (tables above and figures below unless `table-caption:`,
  `figure-caption:` or the set's `table_caption` and `figure_caption` say otherwise), labelled equations as numbered
  `equation`s, references as `\cref` in the language of the note, per chapter or continuous numbering, and lists of
  figures and tables (boxes of the dialog or markers), and the abbreviations and the glossary of ADR-0039 §8
  (TEX-050, #652): the blocks ```` ```abbreviations ```` and ```` ```glossary ```` become `\newabbreviation` and
  `\newglossaryentry` of `glossaries-extra`, `@abbr:ml` is `\gls` (the long form with the short in brackets at the
  first use), `[-@abbr:ml]` the short form, and the lists are printed at `<!-- shale: list-of-abbreviations -->` and
  `<!-- shale: list-of-glossary -->` or behind the contents when the boxes **List of abbreviations** and **Glossary**
  of the dialog are on.
  **The built-in PDF and the site** write the same without TeX (PDF-032, SITE-077): formatted citations, numbered figures, tables and equations with captions above or below, references as links, the bibliography and, at `<!-- shale: list-of-figures -->` and `<!-- shale: list-of-tables -->`, the lists of figures and tables; a key or label that does not resolve is a warning of the export. **The same blocks, uses and lists of abbreviations and the glossary** are in the built-in PDF, the reading view, the site and the Word export, and in a book one list holds the abbreviations of all chapters (PDF-041, #652). **A thesis of several notes** (a folder whose top note has `bibliography:`, `float-numbering:` or `citation-style:`) is one document in the built-in PDF of the folder and in its LaTeX export (BOOK-020, BOOK-021, #649): figures, tables and equations are numbered per chapter (`3.1`; `2.1.1` in the built-in PDF for the chapter `2.1`) or continuously as the top note's `float-numbering:` says, a reference such as `@fig:x` finds a label in any chapter, the one bibliography of the top note lists every cited key once, after the last chapter or at `<!-- shale: bibliography -->`, and a label used twice, a reference or key that does not resolve and a chapter's own `bibliography:` are warnings that name the notes. **Front matter and appendix** (TEX-049, PDF-033, #651): a note of the book with `thesis-part: abstract`, `declaration` or `preface` (or a heading with `{.abstract}`, `{.declaration}`, `{.preface}`) comes before chapter 1 with an unnumbered title, roman page numbers (i, ii, …; chapter 1 is page 1, also in the page labels of the built-in PDF; `\frontmatter` and `\mainmatter` in LaTeX, the abstract environment in an article class), and a note with `thesis-part: appendix` (or a heading with `{.appendix}`) after the last chapter as a chapter lettered A, B, … (`A.1` for its figures, "Anhang A" in references); Shale writes no wording of its own. The Word export is the next phase.

  ![Completion of a citation key in the editor](userguide/z_media/screenshots/thesis-editor.webp)
  ![A thesis note in the reading view](userguide/z_media/screenshots/thesis-reading.webp)

  **A sample thesis in the user guide** (DEV-059, #654): the guide vault has a small, complete thesis, the folder `Thesis sample`
  (an abstract, a declaration, a preface, three chapters and an appendix, a `.bib` file, a figure, tables, equations, citations,
  references, abbreviations and a glossary, with the lists), whose text says how each feature is written, and a note **Writing a
  thesis** that walks through the features, the thesis bar, the exports (built-in PDF, LaTeX with the KOMA-Script or the TU
  Darmstadt set, Word, the site) and their limits. The sample exports as a book without a warning in the built-in PDF and
  compiles with both LaTeX sets. **Create vault with sample notes** unpacks it with the rest of the guide.

  ![The sample thesis in the reading view](userguide/z_media/screenshots/thesis-sample-reading.webp)
  ![The sample thesis in the editor with the thesis bar](userguide/z_media/screenshots/thesis-sample-bar.webp)

- The files carry a format version and are upgraded on load. A settings file that can't be read
  is kept as `….broken-<date>` and you are told; a file from a newer Shale is used but not
  changed.
- On the first start after the upgrade, the people folder, open notes, import folder and recent
  tags move from the old global settings into the vault you open.

## Programs run confined

Every external program Shale starts is started in one place (`program::confined` or `program::unconfined`). A program that reads
other people's data runs in a sandbox the kernel keeps: it reads only the folders its policy names, writes only in its work folder,
may use the network only where the policy says (all of it, a few TCP ports, or none), is kept to a CPU, file-size and memory budget
and can get an emptied environment (Linux: Landlock, a network namespace and a seccomp filter that refuses unix sockets, which Landlock cannot stop; a program that may use some socket (gpg, git remotes, anything with a network) sees only the sockets its policy names, because `/run`, `/tmp` and your home are replaced by an empty folder for it, with only its own folders put back, where user namespaces are on; macOS: `sandbox-exec`; SEC-060, SEC-037). A program
with no policy names why in the code (the opener, the updater, the person's own SSH tools, a system setting), and a test fails
for a start that has neither (SEC-062 lists every caller and what stays open). Settings → Help shows "External programs: confined / partly confined / not
confined (why)" and the first start in a session that could not be confined shows a notice naming the program (SEC-061). On
Windows, for a program whose write folders are all temporary folders, Shale starts itself again as a trampoline that starts the program in an AppContainer of its own (SEC-B14): the program reads only the files its policy names (its install folder, the input file, its work folder) and has no network unless the policy allows it (the `internetClient` capability, or `privateNetworkClientServer` alone for a CalDAV server on your local network; a server on this computer keeps the low integrity level, because a container cannot reach the loopback without an administrator setting that Shale does not make); the permissions the container's SID gets on those paths are taken off again after the run (and after a crash, on the next start). A program that cannot run in a container (the screen recorder, one that reads a whole folder of yours such as the vault or the TeX tree, one that talks to an agent, a script) runs at the low integrity level instead, which refuses writes outside the policy's folders but does not confine reading files or the network; where the container cannot be made, every program does (a job object ends the program with the trampoline and keeps the CPU and memory budget; ADR-0055).

git on a vault runs confined too (SEC-060), local steps and remote steps alike. A repository comes from outside, so a filter, an
alias, a pager or a diff program in its settings runs in git's sandbox: a local step reads the system, git's own folders and your git
settings and writes only the vault (with its history folder), a private temporary folder and `/dev/null`, with no network; a step
that talks to a remote over ssh also reads `~/.ssh` and may add to `known_hosts` (a step over https gets nothing of it), and a step that talks to a remote connects to the remote's port (and 443 and 80 for LFS), or to
any port when a proxy or a per-host ssh setting could send it elsewhere. Your environment (`GIT_SSH_COMMAND`, `SSH_AUTH_SOCK`,
proxies) reaches git unchanged, and so do the credential helpers of your `PATH`. Of `/etc` git and curl read only the entries they use, never the folder (SEC-101): the loader's and the clock's files, the certificate stores for https, `gitconfig` and `gitattributes`, the system `ssh_config`, the known hosts and the account files for ssh, and for a Git LFS transfer alone also the files of the name lookup; a link inside a certificate folder to a certificate file elsewhere is followed, `SSL_CERT_FILE` and the certificate settings of your own git configuration (not the repository's; read only by steps that use https) name more, and a certificate failure on a system with no known certificate folder says where Shale looked.

`curl` (the update check, downloads, CalDAV, link previews, the TeX Live and CTAN mirrors) runs in the sandbox with no home
and no `.curlrc`, writes only the folder of its output file, connects only to the port of its address (and of a proxy), and has an
emptied environment; the unpacking of the TeX Live installer, the installer itself, `tlmgr` and the TeX probes (`kpsewhich`,
`luaotfload-tool`, docstrip) run confined too: they write the tree they install into and a private temporary folder, and the
installer and `tlmgr` have no network of their own: they download with `curl` through the connection broker, from the one
mirror only (SEC-060, SEC-106; on Windows they connect to the mirror themselves).

## Data usage and caches

![The Data usage dialog](userguide/z_media/screenshots/data-usage.webp)

![The Data usage dialog scrolled to the cache rows: the row of the Zammad add-on with its retention, as it is listed while the add-on runs, and the sync state](userguide/z_media/screenshots/data-usage-caches.webp)

![Settings, Data: how long caches are kept, with the retention and the fetch window of the Zammad tickets (listed while the add-on runs) and the fixed windows of mail and CalDAV](userguide/z_media/screenshots/settings-data.webp)

- Settings → Data and caches → **Data usage…** (or Ctrl+Shift+D) shows what Shale keeps on disk.
  **Saved**: the vault by kind (notes, drawings, pictures, PDFs, other attachments, `.shale/`,
  `.trash/`, `.git/`), its 10 largest files and folders (a click opens the file or shows the
  folder), and your data outside the vault: mail per account, drafts, outbox, mail trash, local
  calendars, calendar trash, recovered notes and the file history of a vault that has no `.git` (with `.git` it is
  counted in the vault's `.git/`), and, when notes link media from outside the vault, **Outside media linked by this
  vault**: the files that are there, each once, with their size, and how many are not found or not set up (USE-026).
  With the Matrix add-on installed, each Matrix account has **Matrix store of @you:server** (its encrypted store: room
  state, the cache of events, the keys and the cache of media), and a vault with saved chats shows **Chat archive:
  notes and the files they link** (the `type: chat-…` notes and the `z_media/` files they link, part of the vault's
  lines, CHAT-424, CHAT-427). Nothing in this part can be deleted here.
- With the Matrix add-on, each account has a **Matrix media cache** row among the caches (size, **Clear**): Clear empties
  the Matrix client's cache of pictures and files only, never the keys, the rooms or the sign-in (CHAT-426, CHAT-427).
- With the Matrix add-on, each Matrix account also has a **Matrix message cache** row (**Clear message cache**: the
  stored messages load from the server again; keys, notes and sign-in stay, CHAT-456, CHAT-457), and Settings → Data →
  "How long caches are kept" has a block **Matrix @you:server** per account (CHAT-451…CHAT-460): the limits of the media
  cache, **Forget the messages of rooms not opened for N days** (off by default), and **Archive history back to** (the
  current month, N months, or everything) for the rooms that are archived automatically.
- **Caches** are what Shale can build or fetch again: social pictures, the social post index,
  the mail index, its daily backups, damaged copies of the mail index, the learned tag words, the
  undo histories of the notes of the open vault and the keyboard debug log. Each row shows its size, entries, oldest entry and last cleanup, and
  has a **Clear** button. The mail index is **rebuilt** from the message files instead (it asks
  first; not while mail syncs or a change waits for the server; it is a background task with Cancel, JOB-016), and damaged copies are only
  deleted after you confirm; Clear on the undo histories asks first too (every `u` history of the
  vault goes, damaged copies included) and empties the histories of the open notes.
- How long each cache is kept is a setting (on its row, and in Settings under "How long caches
  are kept"): social pictures 30 days and 500 MB, social posts 365 days and 10 000 per account,
  the newest 3 mail index backups, damaged copies forever, undo histories 30 days, the debug log 10 MB. Every value can
  also be "forever" / "no limit".
- **The mark of a run** (`<data folder>/shale/run-mark.json`, a few bytes: the version, when the run started and when the computer started) is written by the window of the one Shale that runs and removed when it ends in good order, at a logout or a shutdown, and for the restart after an update. A mark that is still there at the next start, of the same run of the computer and with no crash report of that run, gives the notice "Shale did not end properly last time" (no reason is known; the system may have ended it), which stays until it is closed. Nothing is said after a restart of the computer.
- **Crash reports** (`<data folder>/shale/crashes`) are the reports that Shale writes when the window stops because of an error in the program (see the guide note "Notes and links", "When Shale crashes"). The row lists their size and clears them after asking; the writer keeps the 10 newest, so there is no retention setting. They are readable by you only and are never sent.
- **Jobs in the background that fail** (#1451): a job that fails because of an error in Shale (the search, a command for a chat account, a chat file, the mail index, fetching mail, reading a font, the keyboard layout, a network request of an add-on) does not end Shale. It ends with an error, one report per place in the source and run is written beside the crash reports (`job-<time>-<n>.txt`, first line "Shale job report", kept apart: the 10 newest of each kind), and the window shows one notice for the kind of job, with how often and where the report is; a job whose feature shows its own error gets only the report. A search that failed says so in the lists and never "Nothing found"; every command of the chat accounts ends with a result or an error.
- A cleanup runs in the background a minute after the start (when the last one is more than a
  day ago) and then daily, and 2 seconds after you change a setting. It never touches your notes,
  files or mail.

## Command line

- **`shale <group> <verb>`** (#662, ADR-0050, CLI-001 to CLI-009) runs an action without a window: `export pdf <note|folder> -o <file>`,
  `export site <out>`, `publish site`, `vault check`, `update check`, `sync now`, `sync drop-folder` and `sync status`; `shale help [<command>]` shows them,
  all read from one table. `shale <folder>` and the window's own options (`--screenshot`, `--size`) are as before.
  While a folder of the vault that is a drive or share of its own is away, nothing is written below it either, until it is back or
  `sync drop-folder` says it is meant to go (DATA-064); a drive that no sync and no save kept by the file history has seen yet is not known.
  `--overlay keys` shows the keys pressed (the last five chips: chords and named keys, and what you type as one chip per run of typing that grows, the last 24 characters; the vim mode and the command as it builds) at the bottom right of the window, for recordings and screen sharing; pasted text is not shown, nothing while a password is typed (KEY-082 to KEY-086).
  The old `shale --export-pdf` and `shale export-site` still work for two releases and say what replaced them on stderr.
- **More commands** (CLI-025, CLI-027, CLI-031 to CLI-033, CLI-036): `import files <files…> --folder <f> [--tag <t>]`,
  `vault check --fix`, `update install`, `mail fetch [<account>]`, `export docx <note> -o <file>` and
  `completions <bash|zsh|fish|powershell>`; `--web-images` on the three exports includes images from the web (off by default); `export pdf --engine builtin|latex|typst [--template …]` (CLI-037); `typst-template install <entry>` installs a Typst Universe template as the PDF dialog's Install button does (CLI-038).
  `shale status` says what the running Shale is doing.
- **Streams and codes**: the result is on stdout; progress, warnings and errors on stderr (`-q` silences progress and warnings);
  `--json` prints one document (`{"result": {…}}` or `{"error": {…}}`). Exit codes: 0 done, 1 failed, 2 usage, 3 partly done
  (`vault check` with findings), 4 needs a sign-in, 5 no running Shale, 6 busy, 7 refused (`update check` with
  `SHALE_UPDATES=off`), 130 interrupted.
- **Which vault**: `--vault <folder>`, else the vault that holds the path of the command (a folder with a `.shale` or
  `.obsidian` folder), else the one holding the current folder; a command that changes a vault never takes the vault opened last.
- **Windows**: `shale.com` next to `shale.exe` makes `cmd.exe` wait for it and pass its exit code on.
- **A window that cannot open** (BUILD-079, BUILD-080, #1441): Shale says why on stderr (with the system's own words) and on the desktop (a notification of urgency critical on Linux, else `zenity`, `kdialog` or `xmessage`; a message box on Windows; `osascript` on macOS), names what is missing and what to try (no display, missing Wayland, X11 or keyboard libraries with package names, no usable graphics driver with `WGPU_BACKEND=gl` or `vulkan`, any other error, or a window that had to close), and ends with exit code 1. No desktop message in a run of `--screenshot`, `--record` or `--keys`.
- **A running Shale** (CLI-011, CLI-013, CLI-015, CLI-016; `--instance start` opens the window when none runs, #754; the setting **Start Shale when I log in**, CFG-090): the window listens on a socket only the same user can use (a Unix
  socket in `$XDG_RUNTIME_DIR/shale`, a named pipe on Windows; the TCP port of the second-start hand-over is gone). A second
  start, the web clipper's native host and the command line talk to it in JSON-RPC lines. `--instance require` needs a
  running Shale (exit 5 otherwise) and sends every command to it, `never` ignores it, `auto` sends `mail fetch`,
  `publish site` and `update install` to it, and `sync now` and `import files` when it has that vault open. A vault has a
  lock in the data folder: the window holds it while the vault is open, a command that changes it from another process takes
  it alone (exit 6, or `--wait`), and a window that opens a vault in the middle of such a sync waits for it.
- **Commands in the window** (CLI-010, CLI-012, CLI-018, CLI-035; `shale status`, CLI-026): a command that goes to the window
  saves unsaved typing first and runs as a task of the window (in the list of background work, with Cancel), in the window's
  settings, git, vault and mail store and under its own locks; `sync now` is the window's own sync. It prints what it would
  without a window, and Ctrl-C stops it there, too. `vault check --fix` is refused (exit 7): **Settings → Vault → Rename all**.
  `shale status` shows the running Shale's version, vault and tasks.
- **AI tools** (CLI-028 to CLI-030; the setting **Let AI tools use Shale (MCP)** in Settings → Vault, off by default):
  `shale mcp` serves the commands as MCP tools over standard input and output (no network port). A tool that changes things is
  confirmed in the Shale window each time (Allow or Deny), and refused when no window runs; the status bar shows "AI tool connected".

## Notifications

- **One place that says what happened** (#798, ADR-0046): every part of the app that has something to tell posts to one
  bus. A notification names where it happened (the source, the account, the note, folder or feed, the sender) and a title
  at most, never what a message says (NOTIF-011 to NOTIF-014). The first source is **Tasks due**: when a vault is opened
  and when the day changes, the open tasks due today or earlier make one notification, or one "3 tasks due today, 1
  overdue" for several (NOTIF-071 to NOTIF-075). The **Focus timer** posts the end of each phase (NOTIF-111). **Calendar reminders** is the second: every occurrence with a reminder notifies at its start
  minus the reminder, with the event's summary and the calendar's name, also with the Calendar view closed; one that came
  due while Shale was closed rings when it opens, if it is less than 10 minutes late; a click opens that occurrence
  (NOTIF-081 to NOTIF-086, NOTIF-045). **Feeds** is the third: each Mastodon or Bluesky account's Notifications feed is checked in the background every "Look for new posts" minutes, also with no Feeds tab open, and each new notification (a mention, a reply, a boost, a follow, …) makes one notification with the person's name and what they did, never the post's text; new posts waiting in a feed that is open in a tab make one "3 new posts" notification for that feed. A click opens the post, or the feed's tab (NOTIF-101 to NOTIF-104, NOTIF-044). On by default, at most one notification an hour per feed. **New mail** is the fourth: an unread message that a sync or the watch of a folder stores in a chosen folder (each account's Inbox, or the folders ticked **Notify** in the account's folder list) is notified with its folder, account, sender and subject (no subject for an encrypted mail, never the body), also without the Mail tab; mail that was already there when Shale started or when an account was first synced is not announced; several mails in the quiet time (15 minutes) become one "5 new mails in INBOX (Work)" that opens the folder (NOTIF-043, NOTIF-091 to NOTIF-097).
- **The bell** in the status bar counts the unread notifications; a click opens the list of the recent ones (newest
  first, unread in bold; a click on one opens its item and reads it; **Mark all read**, **Clear**). The list is kept on
  this computer only, for all vaults, 200 entries or 30 days, and is not part of a vault (NOTIF-021 to NOTIF-028).
  A **banner** in the bottom right corner shows a new notification for the time messages stay; a click opens the item, the × dismisses
  the banner only (NOTIF-031 to NOTIF-034). While the list of the bell is open no banner or message is drawn over it (NOTIF-186).
- **Messages**: the short messages in the bottom right corner stay for 8 seconds ("How long messages stay": 2 to 60
  seconds, or until you close them), the pointer holds them and × closes them. One that names a note, file or setting
  can be clicked, "Moved to trash" offers Restore, and the bell's window lists them all until Shale closes, never on
  disk (NOTIF-173 to NOTIF-182).

  ![The list of notifications](userguide/z_media/screenshots/notifications.webp)
  ![A banner](userguide/z_media/screenshots/notification-banner.webp)
  ![The banner of a calendar reminder](userguide/z_media/screenshots/notification-calendar.webp)
  ![The banner of five new mails](userguide/z_media/screenshots/notification-mail.webp)
  ![Do not disturb: the bell with its mark and the box in the list](userguide/z_media/screenshots/notification-dnd.webp)
  ![Settings, Notifications](userguide/z_media/screenshots/settings-notifications.webp)

- **Not too many**: a source can be switched off in **Settings → Notifications** and given a quiet time ("at most every N
  minutes"); what arrives in the quiet time is held and becomes one notification per place. An item that was notified
  before is not notified again, and one for a place that is open in the active tab of the focused window is dropped
  (NOTIF-003 to NOTIF-009, NOTIF-061 to NOTIF-065).
- **Keys** (definable): Ctrl+Shift+X opens the next unread notification (it cycles; opening the newest one is a command with no default key),
  Ctrl+Shift+R dismisses all. An item opens in the open tab of its view when there is one, else in a new tab
  (NOTIF-041, NOTIF-042, NOTIF-051 to NOTIF-054).
- **Sounds and do not disturb** (#807): each source but the focus timer can play the chime or an audio file when its
  notification is shown (once per notification, a bundle once, never more than one in 3 seconds; only calendar reminders
  chime by default). **Do not disturb**, a box in the bell's list, Ctrl+Shift+A (definable) or a daily time window that may
  cross midnight (22:00 to 07:00), lists notifications without a banner or sound and puts a mark on the bell; calendar
  reminders can break through. The bell's list opens right above the bell, is made larger or smaller by dragging its
  top edge, free side or corner (or Shift with the arrows) and keeps that size on this computer; Ctrl+Shift+H opens it
  with the keyboard in it (NOTIF-026). Settings → Notifications has the sound rows and the do-not-disturb section
  (NOTIF-121 to NOTIF-125, NOTIF-131 to NOTIF-137, NOTIF-141, NOTIF-142).
- **System notifications** (#806): a notification also shows in your system's notification service (freedesktop D-Bus
  on Linux, a toast on Windows; macOS follows) while Shale's window does not have the focus; Settings →
  Notifications → System notifications chooses Off, "When Shale is in the background" (default) or Always. It shows the
  source, the place, the sender and the title only, is silent (Shale's own sound is the one), is held by do not disturb,
  and a click brings Shale forward and opens the item like the banner. Without a service Shale logs it once and keeps the
  banner. The Windows part is compile-checked only so far, and macOS has none yet (#811)
  (NOTIF-151 to NOTIF-160).

## Add-ons

![Settings, Add-ons: the add-ons that ship with Shale, off until switched on](userguide/z_media/screenshots/settings-addons.webp)

- **One page for each add-on and each built-in service below Settings → Add-ons** (#1093, #1587, EXT-230 to EXT-237, EXT-453, EXT-454): an add-on has no second page at the top; **Matrix**, **LaTeX** and the CalDAV "other addresses" are on the add-ons' pages, and **Feeds**, **Mail**, **Paperless**, **Publishing** and **Sync**, still built into Shale, have pages there too. The tab list has, directly below **Add-ons** and indented like Vim, one page for every
  add-on that is installed or ships with Shale (also one that is switched off), in the order of the names shown. The page has the add-on's status (version, state, the
  banner with **Retry**, a link back to the switch), its settings, its accounts and the sections of its sinks (XWiki's push is there; Settings → Add-ons → Publishing keeps a link to it).
  An add-on that is **off** is dimmed in the list, and its page says so with a button to switch it on and shows its settings as they are stored, read-only. The Add-ons page
  only lists the add-ons (name, version, where from, what it may do, the switch, Start and Stop) with a link **Open the page of …**. The settings search finds a setting on its
  page and finds the page by the add-on's name; nothing in the settings file changed its key.
- **Settings → Add-ons** (#992, #1028, ADR-0056, EXT-086 to EXT-088, EXT-002, EXT-039): the window now runs the add-on host. The page lists the add-ons that
  ship with Shale (the helpers `shale-source-<id>` next to the program; none is built yet), each with its version, where it comes from, what it may do (its
  capabilities), what it may write into the open vault, a switch and its state, with **Start**, **Stop**, and a banner with **Retry** for one that keeps
  stopping (EXT-002). An add-on is off until switched on (`enabled_addons`), starts only when something asks for it, runs in the OS sandbox or is refused
  with the reason, and is stopped when it is switched off or idle. The vault records the add-ons it uses (`requires` in `.shale/settings.json`) and says
  "needs add-on X" with an **Enable** button where one is missing or off; an add-on's own settings (the `settings_schema` of its manifest: a switch, a number in a range, a text, a choice) are drawn on the add-on's own page with their descriptions, saved as `[addons.<id>]` and found by the settings search (#990, EXT-089); nothing installs or switches on without a click. User-facing text says
  "add-on" (the web clipper stays the "browser extension"). Not built yet: installing from the signed list (the rest of #1028), asking for the write
  grant (EXT-033) and the deep link `shale://source/<id>/…`.
  An add-on may write several kinds of notes (**families**, #1053, EXT-111 to EXT-117): each has its own folder, which Settings → Add-ons names under "Folders of …" and lets you rename (`addons.<id>.folders.<family>`), the host writes a link to a note of another kind only when exactly one note matches (else the name as text), makes every text an add-on proposes inert, and takes the links to an add-on's notes out of a note it anonymizes.
- **What a running add-on reports reaches the app** (#1027, EXT-091, EXT-014, EXT-015, EXT-016, EXT-021): every frame the window wires the add-ons that are on.
  The things an add-on brought in are kept in a copy on this computer (its index file, written from its `changes`) and are a source of the search over
  everything (a group with the add-on's name and the prefix letter its manifest names, if any), found offline and while the add-on is stopped; its
  notifications are posted to the bus from a source of their own with the policy of `notifications.extensions` and a click target of the add-on
  (an urgent one is not held for the quiet time); its long tasks are in the busy list with Cancel (`tasks/cancel`); the caches it reports are rows
  of the data usage, named after the add-on, with a Clear that asks it. The registries of the search sources, notification sources, data usage caches
  and key actions grow and shrink while the app runs; switching an add-on off takes its entries out, keeps what was stored for them and gives each
  its place back when it is switched on again.
- **Accounts and syncing of add-ons** (#1020, EXT-094, EXT-104, EXT-105): Settings → Add-ons has, for an add-on whose manifest describes accounts, the list of its
  accounts and an account form drawn from the manifest's `account_schema` (the host's fields name, address, folder, sync at start and every N hours, then
  texts, numbers, boxes, secrets and lists of entries as a small table), saved as `[[addons.<id>.accounts]]` (kept as it is for an add-on that is not
  installed). A token or password goes into the keyring (`shale-addon/<id>/<account>/<field>`), never into the file or to the add-on: the host builds the
  account's grant and credentials from the manifest's `credential` and adds the login to the add-on's `http/request`. The host schedules the syncs: at
  start, every N hours and by Sync now, only on the one computer that syncs the vault, one run of an add-on at a time (the syncs and cleanups of its other accounts wait in a line and say so, EXT-412), with Cancel, a question before a big first
  sync, and the last result on the account. Removing an account clears its secrets, tells the add-on and keeps its notes. The add-on's own sign-in steps are drawn
  (see below, #1027); the retention and the move of the Zammad accounts are built (#1020).
- **Shale draws what an add-on describes** (#1027, EXT-090, EXT-017, EXT-012, EXT-013, EXT-059, ADR-0056 decision 2): an add-on never draws or gets a webview; Shale
  does, with its own widgets, keymap and theme. For each family an add-on has items of (each family shares one list and detail with its own title and lines, own layouts are #1049; messages, events, contacts, conversations, posts, tickets, documents, or
  any other, which gets the generic list and detail) Settings → Add-ons has an **Open** button for a main view: a list of the items from the copy Shale keeps (newest
  first, with a filter) next to the detail of the one that is open, and a click on a search hit or on a notification of the add-on opens that item there. A
  panel the add-on describes (text, lists, buttons, fields) is drawn in the right sidebar (**Show panel**), and a press or a choice goes to the add-on. The
  actions of the add-on's manifest are buttons on the items they fit; each opens a form drawn from its schema that refuses a value that does not fit, a destructive
  one asks first, an undoable one offers **Undo**, and an add-on that composes has a **New** button. Signing in is a dialog (**Sign in** on an account of an add-on
  that signs in through the browser): a form with the password masked and kept in the system keyring (the add-on is told only that it is stored), the browser
  page opened and waited for, a code, a QR code (shown as its text for now, #1050) or emoji to confirm, done or failed. Switching an add-on off removes all of it and keeps
  a saved tab of its view.

## Updates

- **Settings → Updates** (#421, ADR-0023): Shale looks on GitHub for a newer release a short while after it starts and
  every 24 hours (**Check for updates now** does not wait), and, as you choose, only tells you (**Notify**), downloads
  and checks it (**Download**) or installs it (**Install**). **Off**, and `SHALE_UPDATES=off` in the environment, mean no
  request at all and no notice. Until you choose, the first update found asks. The notice has What's new (the release
  notes), Skip this version (that version only) and Later; a downloaded update offers Install now or At next start, an
  installed one **Restart now**, which saves everything like quitting and starts the new version; if the old Shale has not ended after 20 seconds, a window says so and offers Try again (UPD-001 to UPD-010,
  UPD-019, UPD-020).
- The download is checked against the release's `.sha256` file and nothing is installed when it does not match. That
  shows the file arrived whole, not who made it. For that the owner signs the release files with a key whose public
  half is built into Shale (an SSH signature, `<file>.sig`); Shale installs a file only when its signature is valid, and
  a release that has none yet (older ones, or the hours before it is signed) is only announced with a link to its page
  (UPD-022 to UPD-025).
- What an update does depends on how this copy was installed (UPD-011 to UPD-018): the Linux folder or an `install.sh`
  install, the macOS app and the Windows folder update themselves and keep the previous program as `shale.old` until the
  new one has run (on Windows `shale.exe.old` goes at the next start); a package-managed install (AUR `shale-bin`,
  `/usr/bin`) and a development build are never touched and only get a notice; a folder that cannot be written gets
  the command to run. The macOS and Windows installs are tested through their plans on Linux only (see the spec).
  For now releases have no macOS or Windows files (ADR-0095): Shale there only announces a new version.
  Settings shows the version, how this copy was installed and why it cannot update itself where that is so.
- **Release notes after an update** (#1095, UPD-031 to UPD-039, CFG-093): the first start of a new version opens a
  read-only **Release notes** tab with the notes of that version and of every version skipped on the way, newest
  first, drawn by the reading view (issue numbers link to the public issue page). The notes are the `CHANGELOG.md` of the
  build, packed into the program and unpacked only when shown, so they work offline; a pre-release also shows what is
  not released yet. Nothing opens on a fresh install, a downgrade or the same version. **Settings → Updates → Open
  release notes** opens an overview of every version with the day it ran on this computer or **skipped**, also with
  updates Off and with no vault open (then on the start screen). The versions that ran are kept in
  `installed-versions.json` in the data folder, not in a vault; **Open the release notes after an update** (`updates.release_notes`) turns the automatic opening off.

  ![The Updates tab of Settings](userguide/z_media/screenshots/settings-updates.webp)

## A vault as a website (Hugo)

- **HTML in a note, and tags that are never closed** (#1462, SITE-103, SITE-104): a link or a picture inside an HTML block (`<p align="center"><img src="x.png"></p>`, `<picture>` over three lines, `<div>[[Note]]</div>`, also in a quote or a list item) is written as HTML at the address of the site, by the theme's shortcode `shale-html` that shares its partials with the render hooks of links and pictures (so the check of the address, the base path of a site below a path, the sizes, the players and the formulas are written once); an `<img>` keeps its alt text, title, size and, when harmless, class, alignment and a simple style, and `onerror` and the other attributes stay out; a link in a tag, a script, a style or a textarea is its text alone, never the target; no `\$` shows in an HTML block. An opener that a browser would never see closed (`<!--`, `<?`, `<script>`, `<style>`, `<textarea>`, `<pre>`, `<title>`, `<iframe>`, `<noscript>`, `<template>`, `<select>`, `<svg>`, `<video>`, `<details>`, `<dialog>`, `<plaintext>`, a tag with no `>`...) is written as text, so the words below it stay on the page, and the summary names the note, the tag and the line (never a word of the note). **Addresses in raw HTML** (#1497, SITE-107): an address in a tag (`<a href="Note.md">`, `<source srcset>`, `poster`, `data`, `action`, a refresh and the like, in any spelling a browser reads: references, `%20`, `\`, capitals, quotes of any kind, over several lines, in a quote or an item) is looked up like a Markdown link: a note or file that is published is the address of the site (also below a path), a web, mail or phone address and a place on the page stay as typed, and anything else (not published, missing, ambiguous, a path of this computer, `file:`, `javascript:`) is taken out of the tag, with the tag and its words staying and a line in the summary that names the note, the tag and the line, never the address; the same for a `style` that loads a file, a `srcdoc`, an attribute that is only such a path, a link reference definition and a link in angle brackets.
- **Push to an XWiki** (the XWiki add-on, a sink of the add-on API: `shale publish xwiki`, `shale export xwiki`, `shale push xwiki/push`; #1146): the chosen notes go to a stock XWiki through its REST API in XWiki 2.1 syntax, one or several **home folders** of the vault, each a row with its own target (a path of names, typed or pasted as the page address from the browser; two homes or two targets may not be equal or nested, #1198), their folders as nested pages, pictures and files as attachments, an **embedded video** (`mp4`, `m4v`, `webm`, `ogv`, `mov`) as a player on the page by one fixed `{{html}}` macro with a root-relative download path, and the text of the embed (`![[clip.mp4|A clip]]`) as its caption (sounds and linked videos stay links; XWIKI-146, XWIKI-147, #1195; written without a build, the env run is still to come). The login is HTTP Basic over HTTPS (the password in the keyring), or for a wiki behind a company sign-in page (SSO) the **cookies of your browser session** pasted into Shale, kept in the keyring only and sent with the XWiki form token; the check says who is signed in, and a session that has ended stops the run before any write with "sign in again in the browser and paste the new cookie" (XWIKI-047 to XWIKI-052, OPEN-023). A page that was changed in the XWiki since the last push is refused and reported, never overwritten, unless its title, text and syntax are exactly what Shale would send and its files are as sent (then its version is taken over and nothing is sent, XWIKI-166); pages are written in the form XWiki's own editor keeps, so opening and closing the editor with nothing typed makes no version (XWIKI-165, XWIKI-170); a page with pictures or files is published **as one version**: the files are uploaded as the XWiki's editor does and one save makes the text and the files a single version, checked afterwards against what the server really holds, and a page that a colleague changed at the same moment is reported, never overwritten (XWIKI-172 to XWIKI-178); a page marked hidden in the XWiki, whose listing of files is empty, is not sent its files again, and one whose only change is the hiding is taken over untouched, because the page and its files are read in one answer (XWIKI-171); an empty callout shows its type as its title and an empty gallery is left out (XWIKI-167); pages of deleted notes are only reported (XWIKI-001 to XWIKI-052, ADR-0062). **Settings → Add-ons → Publishing → Push to an XWiki** is drawn from the add-on's manifest: the switch, the address (a pasted page address also sets the wiki and the target), wiki, the list of home folders with their targets, the login choice (user name and password, or the browser session cookie, each with a field that writes only to the keyring), the rules with the count of the chosen notes, "Check the connection", "Dry run" and "Push to the XWiki" as background tasks with Cancel, and the result with the refused pages; the settings search finds the section and its fields. The add-on is switched on from the start; the push is off until the vault's switch is on. The host parses each note with Shale's own Markdown dialect and hands the add-on a document tree, so the add-on carries no Markdown parser; it never deletes a page and writes only below its one target. **A footnote that nothing uses is not sent, and a footnote mark inside a footnote may not show on the page; the push names the footnote and its line in its warnings, never its words, for every sink** (ADDON-045, #1496). **A file that a private note links, and that note is not sent to the XWiki, is not sent** with a note that shows it, and an attachment sent earlier is kept and reported, never deleted (ADDON-044, XWIKI-191, #1515). A note that still **writes the name** of such a file by hand (in a front-matter property the sink reads, in raw HTML, or in a note that goes out whole because its tree is not valid) is told in the result, one line for each note, file and place, and is not changed (ADDON-046, #1524). An add-on that is older than Shale and does not know the list of held files is not asked to push while one is held, and the result says to update it (EXT-200). **Page layouts from front matter** (`xwiki-layout:` simple, article, encyclopedia, minutes or techdoc, the shapes of the office's templates) with the callouts `[!lead]`, `[!infobox]` and `[!summary]` placed in them, a table of contents (`toc`, `toc-start`), a list of child pages and of attachments, the grid table style, `[!gallery]`, figures with captions and the list of attachments (plain XWiki text, no macro, so they work on every XWiki; only the child list is the `children` macro of the default flavor), sub- and superscript, definition lists, line breaks, and `![[note]]` as an include; the layouts are fixed in Shale and never take markup from a note (XWIKI-073 to XWIKI-093, ADR-0068, #1153). **Mermaid diagrams** are drawn during the run as PNG pictures (light colours, white ground, made in memory, nothing written to the vault) and attached as `mermaid-<n>.png`, so an unchanged diagram is not sent again; one that cannot be drawn stays a code block with a line in the report; `shale export xwiki` writes the pictures beside the pages (XWIKI-069 to XWIKI-072, MERM-025, #1113).
  **Note bar of a sink** (XWIKI-103 to XWIKI-109, #1174, #1175): a note that goes to a sink (the XWiki add-on's, for one) shows a small bar with the add-on's name, its push state letter, **Check the connection** and, once the note was sent, **Open page** (the address the add-on put into its status); the same actions are in the note's ⋯ menu and are definable keys without a default (`note.sink_check`, `note.sink_open`, `note.sink_cookie`). **Update cookie** (for the browser-session login) takes one paste of the browser's session cookie (for the XWiki a bare JSESSIONID value, `JSESSIONID=…` or a whole cookie line), stores it in the keyring only and checks the connection at once. "Publish this note" waits for the sink protocol to take a choice of entries (XWIKI-104).
  **The window before publishing** (XWIKI-179 to XWIKI-189, #1414, #1179; built, tests not yet run): "Publish this note" and "Push to the XWiki" ask the add-on for a read-only **review** (`sink/review`, EXT-328 to EXT-331) and open a window only when something needs a decision: the notes the note links to that are not up to date (tick to publish along, with the changes shown), the notes that are not marked (tick to mark them `xwiki: true` through the normal edit path and publish them, or confirm that the link is published as plain text, once per note and target, kept on this device), and the pages the push refuses, which can be overwritten on purpose and only as they were shown (the guarded save of the version and date that were seen, files included; the old version stays in the page's history). Nothing is ticked by default, Cancel writes nothing, a page or note that changed meanwhile is shown again, the command line only warns, and a review is never asked of an add-on that does not give one. A note the push does not send (a comment that never closes, a marker of a version without its partner, a note over the size limit) is listed under "Not sent" with the reason (XWIKI-192): it has no tick, it does not go, and a link to it is plain text; the add-on is told about such notes, so the page it had stays as it was and is not called gone (EXT-204, #1470).
  **The office's five templates** (TPL-050 to TPL-054, #1154): the XWiki add-on ships Enzyklopädie, Besprechungsprotokoll, Artikel, Einfache Seite and Technische Dokumentation as note templates (group **XWiki** in **New note from template**, each with its `xwiki-layout`), offered while the push is on for the vault; with it off the menu shows "XWiki templates: set up XWiki…".
  ![The page of the XWiki add-on, Push to an XWiki](userguide/z_media/screenshots/settings-xwiki.webp)
  **Push states in the file list** (XWIKI-094 to XWIKI-100, #1155): the notes of the XWiki home folder show where they stand, in the manner of git colours, as a tinted row from the theme and a letter, so the colour is not the only sign: **N** (green) only here and never sent, **M** (yellow) changed since the last push, **!** (red) changed in the wiki by somebody else, so it is not sent, **D** (red) a ghost row for a note that is gone while its page stays in the wiki, and a dimmed note that the publishing rules do not choose; a note that was sent and is unchanged shows nothing, and a folder takes the strongest state of its notes. N, M and the dimming come from the notes and the rules with no network and follow every save; **!** and **D** are as fresh as the last dry run or push, whose time the list shows ("Status of the XWiki as of 14:32"). The states are read from a small status file per vault (`.shale/xwiki-status.json`, written at the end of every push and dry run) in a source-neutral shape, so an add-on can feed it too. **Hover text and the state in the open note** (XWIKI-138, XWIKI-139, #1181): hovering a marked row of a note or folder gives one line of what the colour and letter mean (with "as of 14:32" for **!** and **D**), and the front matter of the open note is drawn on the same tint in the editor and in the reading view, following every save from the same marks as the file list.
  ![The file list of the XWiki home folder with the push states](userguide/z_media/screenshots/xwiki-states.webp)
  ![The same list in a light theme](userguide/z_media/screenshots/xwiki-states-light.webp)
- **`shale export site <out>`** (#630, SITE-011 to SITE-016; before #662 `shale export-site <vault> <out>`, CLI-005) writes the notes a vault chooses to publish as a
  complete [Hugo](https://gohugo.io) site tree (content, data files, config and the Shale theme) and exits without a
  window; `--dry-run` lists every note and media file it would write and writes nothing. The tree is made next to
  `<out>` and moved in when it is whole, only the files an earlier export wrote (`.shale-export.json`) are replaced or
  removed, the vault is never changed, and the last line says how many notes, media files and links were written and
  how many links became plain text. `hugo` and then `pagefind --site public` turn the tree into the site.
- **Publish from the app** (#630, SITE-051, SITE-058, SITE-062 to SITE-076): **Settings → Add-ons → Publishing** has the vault's switch
  (off by default), the rules (all notes, folders, tags, what is never published, the private types), the count of the
  chosen notes with a button that lists them (the list of `--dry-run`), the address and branch of the publish repository and
  **Publish**, a background task with its step, Cancel and a summary that lists every warning; the page says from which
  computer and when the target was published last. A publish writes the site into a repository of its own below Shale's data
  folder and pushes **one snapshot with no parent** (a note you stop publishing is gone from the branch and its history),
  with audio and video in Git LFS (not sent again when the server has them). It signs in as git sync does (a token through
  the keyring, one for each server and user, or an SSH key; the problems are told in the same words), refuses an address with
  a password or the one the vault syncs with, and asks before it replaces a branch that another vault published to
  (`--take-over` on the command line) or an earlier site by one without notes (`--without-notes`, SITE-109). `shale publish site` does the same without a window. A recipe in the
  user guide (a Forgejo Actions workflow, a post-receive hook) builds and serves the site on your own server; access control
  is the web server's.

  ![Settings → Add-ons → Publishing](userguide/z_media/screenshots/settings-publishing.webp)
- **Personal-data check before publishing** (#835, SITE-090 to SITE-095, SITE-099 to SITE-102, ZAM-083): before a publish pushes anything, the notes the rules choose and
  the vault files the site copies are scanned on this computer, offline, for e-mail addresses, phone numbers, IBANs and card numbers, postal
  addresses, the front matter of contact notes and notes and attachments that come from imported mail, events, posts, chats, tickets and the
  people folder. A dialog lists the findings per note and offers **Open the note**, **Exclude this note** or **Exclude the folder**, and
  **Publish anyway (I checked)**, which is remembered per finding until the note changes. `shale publish site` stops and prints the list unless
  `--personal-data-checked` is given (exit code 7); `--dry-run` only lists the findings. It also looks for the names and addresses of the vault's own contacts (SITE-100), says when a note of an address book cannot be read, so the names and addresses in it were not looked for (#1544), reads text attachments and looks at every file name, says that it does not look into pictures or PDFs and does not find everything, runs in the background with progress and Cancel and skips unchanged clean notes (SITE-099, SITE-101, SITE-102). The scan is one function (`personal_data::scan_files_with`) that git sync reuses (SYNC-102) and that the check of a file before it is sent in a chat uses with the same list of contacts (CHAT-526, #1498).

  ![The check before publishing](userguide/z_media/screenshots/publish-personal-data.webp)
- **Opt-in and private by default** (SITE-001 to SITE-010, SITE-051 to SITE-057): a vault publishes no note (only a generated hello-world page, with nothing of the vault, to show that publishing works) until
  `publish.enabled` is on in its `.shale/settings.json`. The rules choose notes by folder, by tag (a nested tag
  matches its parent) or all notes; an exclude rule wins; a private note (mail, events, posts, chats, people, tickets) is chosen by no rule, "all notes", a folder and a tag alike (SITE-056, ZAM-080), unless
  its type is ticked, and the Publishing page counts the ones it holds back (SITE-058, ZAM-081); a note's own `publish: true` or `false` wins over every rule. Nothing of a note that is not
  chosen is written, not its text, name, tags, links or backlinks; a link to one is its text. Hidden files,
  conflict copies, sync debris and mail originals are never written, and a picture or file is written only when a
  chosen note embeds or links it.
- **The pages** (SITE-017 to SITE-044): wiki and Markdown links become links between the pages, a heading link lands on
  the anchor Hugo makes; the title is the title line, tags are Hugo tags and the properties of the note are page
  parameters. Highlights, colours, `<sub>`/`<sup>`/`<u>` and aligned blocks stay, math is typeset when the site is
  built (no script in the browser), tables, footnotes, task lists and code blocks show as in the editor, and a
  picture keeps its width and alt text. Audio, video and PDFs show a player (with a link to the file inside); a drawing (`.excalidraw`, `.excalidraw.md`, `.canvas`) that a note embeds is drawn to an SVG picture, its links to published notes working; a file outside the vault is
  copied when it resolves on this computer, else a placeholder names it. Folders become sections (a folder note is
  the section's text), every page has a backlinks panel, and the index page lists the sections and the latest notes.
  Notes of type `email`, `event`, `post` and `person` show a header with their fields (as written in the note, nothing
  else); any other type is the plain page. A published board note (SITE-045) shows its lanes and cards as they were at
  export time, read-only and scrolling sideways, with the board's chips; a card of a note that is not published is left
  out without a trace, and the lanes' queries and pins are not written. The site has a graph page (`/graph.html`, SITE-040) of the published notes and
  their links, laid out in the browser by a small script of the theme; nothing is loaded from another site, and a site map page
  (`/sitemap.html`, SITE-080) that lists the published notes as a tree by folder without a script. The optional
  **Address of the site** (SITE-081, SITE-082) gives the site a `sitemap.xml` of the published pages (no dates, no tag
  pages) and a `robots.txt`, and makes a site served below a path such as `https://host/wiki/` link below it.
- **Search and theme** (SITE-046 to SITE-048): the Shale theme is part of the tree, so the server needs only `hugo` and
  `pagefind`; the pages carry a search box for Pagefind that indexes the notes and nothing else (a test runs Pagefind on a
  built site and looks for a published and an unpublished word). Hugo 0.158 or newer.

## Git sync

- **List of private notes** (SYNC-215 to SYNC-226, #1444, ADR-0084): for notes that git ignores (address books, private types), an encrypted list in the repository says which computer changed one and on which day; the history panel and the command **Differing private notes** show where another computer has a newer or different version. No note is changed or sent. The key is made once and typed into each computer.

  ![Settings → Add-ons → Sync: the list of private notes, switched on](userguide/z_media/screenshots/settings-trail.webp)
  ![Settings → Add-ons → Sync: the list of private notes, switched on, light theme](userguide/z_media/screenshots/settings-trail-light.webp)
  ![Switching the list on: a new key, or the code of the first device](userguide/z_media/screenshots/trail-key.webp)
  ![Switching the list on: a new key, or the code of the first device, light theme](userguide/z_media/screenshots/trail-key-light.webp)
  ![The code to type into the other devices (a made-up sample)](userguide/z_media/screenshots/trail-code.webp)
  ![The code to type into the other devices (a made-up sample), light theme](userguide/z_media/screenshots/trail-code-light.webp)
  ![Asking before a new key is made](userguide/z_media/screenshots/trail-new-key.webp)
  ![Stopping on this device](userguide/z_media/screenshots/trail-stop.webp)

- Needs `git`; without it Shale can install one (see the next point). **Turn on sync** (Settings → Add-ons → Sync) is a short wizard that
  asks how you want to keep your notes safe: **History on this device only** (the file history, outside the vault, no server and
  no account), **My folder is already synced by another app** (Nextcloud, Dropbox, OneDrive, iCloud or a network drive: the files
  travel through that app, the history stays on each computer and no `.git` folder is put in the folder) or **Sync with a server**.
  The first step shows the install of git when there is none, and warns when it finds that the vault is in a network folder or in
  a folder another app syncs (a guess from the file system and from marker files such as `.dropbox` and `.stfolder`; it never
  decides anything).

  ![Turn on sync: the three ways to keep notes safe](userguide/z_media/screenshots/wizard-choose.webp)

  ![The same page for a vault in a Dropbox folder: a warning that names the folder](userguide/z_media/screenshots/wizard-warning.webp)

- **Sync with a server.** Pick GitHub, GitLab, Codeberg or another server (or paste a repository address), then sign in with a
  **personal access token** (the wizard links to the provider's page where you make one) or an **SSH key** (Shale uses one of
  `~/.ssh` or makes an ed25519 key and shows the public key with a **Copy** button and a link to the provider's "add a key"
  page). The token is kept in the system keyring (the Secret Service, the Keychain or the Credential Manager), never in a file, in
  `.git/config`, in the address or on a command line; git gets it from Shale's own helper (`GIT_ASKPASS`, the Shale program started
  without a window, which only the Shale that started that git run answers, SEC-054). Where the provider has an API (Forgejo, Gitea, GitHub) the wizard lists your repositories and creates a private
  one; elsewhere it links to the provider's website and takes the address. Before the first sync it says what will happen
  (an empty repository gets your notes, a repository with notes comes down, both with notes are merged and nothing is deleted),
  and the **test sync** is one real sync with the result in plain words (it worked, wrong user name or token, no network, no
  repository at that address, SSH key not accepted, certificate not trusted). A key of your own with a passphrase works through
  your ssh-agent (Shale never asks for or keeps a passphrase, and the agent's own confirmation questions stay visible). A new SSH
  server is asked about first: before anything connects the wizard shows the server's fingerprints and remembers the server in
  `~/.ssh/known_hosts` only after you confirmed them; no ssh of the wizard trusts a new host by itself, and a changed key is
  refused. Without a keyring there is no token sign-in (SSH key only). A sign-in that fails says why in plain words with a short fix
  (wizard, Settings → Add-ons → Sync and the toast): a key with a passphrase that no agent holds, no agent running, a password where the
  server wants a token, a login page of a proxy in front of the server, a changed host key; most have a **How to fix this** link
  into the user guide note "Git sync sign-in problems". The three sign-ins (SSH key without a passphrase, SSH key with a
  passphrase in an agent, HTTPS token) are tested against a real Forgejo server (`tests/forgejo-env/`).

  ![Choosing the server](userguide/z_media/screenshots/wizard-server.webp)

  ![Signing in with a token or an SSH key](userguide/z_media/screenshots/wizard-sign-in.webp)

- **The address field.** Settings → Add-ons → Sync keeps the old way under **Advanced**: enter the URL of a git repository
  (`https://…`, `ssh://…`, `git@host:notes.git` or a folder path, which may have spaces in its name, like `…/Dropbox/My notes.git` or `C:\Users\Ada\OneDrive - Company\notes.git`) and press Connect (an address with a password in it, and plain `http://` or `git://` except on this computer, are refused: use the wizard's token or an SSH key), or run
  `git init` in the vault folder yourself. Shale then syncs on its own: when the vault opens,
  every few minutes (default 5, changeable) and on "Sync now".
- **What is not synced (`.gitignore`).** Settings → Add-ons → Sync has an editor of the vault's `.gitignore`: Shale's rules for personal
  data (the address-book folders, `Zammad-Kontakte/`, `Zammad-Tickets/` and the chat archive, with their attachments) in a block
  of their own that is **on from the start** when sync is turned on and has a tick box each, your own rules with **Add** and
  **Remove**, a list of the vault's folders to add one, **Show files** (the files a rule matches, asked of `git check-ignore`
  itself, so the list is what git does), and **Edit .gitignore as text…**. Shale changes only its own block and the lines you
  add. **A file that may hold personal data is not sent until you check it:** a file in those folders, or a note of the type
  `email`, `event`, `post` or `person`, is not committed, stays on this computer and is listed with the reason, while
  everything else is pushed (the push stops only when such a file is in a commit already; a move into a held place does not
  remove the old file from the server). For a server of your own, **This server is mine: sync private notes too** turns the
  check off for that address on this device. A message, the bell and a sign at the open note say what stays. **Exclude them** adds a rule,
  **Push anyway (I checked)** lets it through and is remembered per file until the file changes (`.shale/push-checked.json`). While a contact note in an address book cannot be read (or the list of contacts is too long), the sync cannot tell whether another file holds that person's name or address, so it holds the files nothing else holds, with the note named; the sync's own files (`.shale/…`, `.gitignore`, `.gitattributes`) are not held for that (SYNC-102, #1544); make the note readable (convert it to UTF-8), or check the files.
  Files that git tracks already but a rule ignores now are listed; **Stop tracking these files…** (`git rm --cached`) says that
  they stay in the remote's history, and afterwards says what git reports: when git still tracks some of them, how many and the first name (SYNC-144). On GitHub, GitLab, Codeberg and other services with public repositories a stronger warning
  says that Shale cannot tell from the address whether the repository is public.

  ![Settings → Add-ons → Sync: what is not synced](userguide/z_media/screenshots/settings-ignore.webp)

- **A repository inside a synced folder.** A vault with a `.git` folder inside a folder another app syncs or on a network share
  gets a warning in Settings → Add-ons → Sync; when it has no server, **Move the repository out** copies it to the history place on this
  computer, checks the copy and only then removes `.git` from the vault. With a server nothing is offered.
- **Install git with one button.** Settings → Add-ons → Sync shows whether a git and a git-lfs are found (through `PATH`), whether Shale's
  own git is installed, and which git is in use. Where a git is missing, **Download and install git** offers it with the
  download size, the size on disk and the folder `<data folder>/shale/git`; nothing is downloaded before you press the
  button. **Windows:** MinGit (the official portable Git for Windows, no administrator rights) and git-lfs, each file checked
  against the SHA-256 pinned in Shale. **macOS:** git comes with Apple's command line tools, and the button opens Apple's
  installer; git-lfs is downloaded. **Linux:** the page shows the install command of your distribution (apt, dnf, pacman, zypper
  or apk) with a copy button; git-lfs is downloaded when git is there and git-lfs is not. The install is built in `git.partial`
  and renamed when it works; Cancel or a failure leaves nothing. **Remove…** deletes that folder only. A choice
  (**Automatic**: the git of this computer first, else Shale's; **The git of this computer**; **The git that Shale installs**)
  says which one runs. Updates are opt-in: the setting `git.updates` (Off by default) lets Shale look for a newer release 30
  seconds after the start and weekly, and tell you or install it; `SHALE_UPDATES=off` switches that off. See ADR-0027.

  ![Settings → Add-ons → Sync with git found, git-lfs missing and the offer to install it](userguide/z_media/screenshots/settings-sync.webp)

- A sync commits every change (the `.shale/` files too, so settings and open notes follow you;
  only what belongs to one computer stays there: the undo histories in `.shale/undo/`, what the
  personal-data check remembers, the media index and the choice of the automatic person colours),
  fetches, merges and pushes. Commit messages read `Sync from <computer>: 3 file(s)`, with an
  optional prefix and suffix from the settings. Without a remote, Shale only keeps a local
  history.
- Nothing is ever lost: when a note was changed on two computers, the remote version stays and
  yours is kept next to it as `Note (conflict 2026-11-14 1530).md`; a note deleted on one side
  and changed on the other is kept. Shale never force-pushes, never writes conflict markers into
  notes, and pauses if git is in the middle of something you started (a merge, a rebase).
- Edits you type while a sync runs are never overwritten: if the sync brought a new version of
  that note, your text is saved as a conflict copy next to it.
- Conflict copies are recognised (NET-015): Shale's own `Note (conflict …).md` and the copies of Syncthing, Dropbox,
  Nextcloud, ownCloud and Seafile. A copy has a "conflict" badge in the file tree and a banner above the note with
  Compare (changes, or the Markdown side by side), "Keep this one" (its text goes into the original; the old text is kept in the trash) and "Keep the
  other"; the copy goes to the trash. The original shows the same banner and a badge. While the original exists, the copy is left out of search, links, the graph,
  tasks and tags. OneDrive, iCloud and Google Drive copies (`Note 2.md`) cannot be told from a note by name.
- Passwords and passphrases are git's and ssh's business (credential helper, ssh-agent); Shale never asks for one.
- Every commit ends with the lines `Shale-Reason:` (`sync`, `merge`, or why a version was kept, see File history) and
  `Shale-Device:` (the name of the computer), after the optional suffix. The sync pushes the version commits of File
  history as they are: no squash, no rewrite.
- **A folder with its own `.git`** (SYNC-076). When one is opened or added as a vault, Shale asks whether to use git sync
  with it and syncs nothing before the answer; the question shows the remote and the settings and hooks of the
  repository that start programs (SEC-029). **Use git sync** trusts the repository and keeps `sync.enabled` on, **Don't
  sync** turns it off in the vault's `.shale/settings.json` and runs no git in that `.git`; Esc asks again the next
  time. A `.git` Shale made itself, the user guide and the demo vault do not ask. The answer is remembered in Shale's
  data folder for that very `.git`, never inside the vault. Shale runs no hook, file system monitor or signing program
  of any repository. Publishing asks once before it sends to an address of the vault's settings (SEC-030).
- **Two notes whose names this computer takes as one** (SYNC-142, SYNC-143, #1415). `Note.md` and `note.md`, or one name written with
  an accented letter in two ways, are two notes in the repository and on Linux, but one file on Windows and macOS. Git is told, on every
  call, what the disk of the vault does with such names (`core.ignorecase`), whatever the repository's own setting says. A sync that
  would bring the second name to a disk that takes it as the first stops before anything is changed, names both notes and says what to
  do (rename one of them on a device that can hold both, so that the names differ in more than case or accent form, then sync again);
  the other notes are committed first and nothing is pushed. When a repository already holds such a pair, the names are left out of every
  commit (sync, file history, move of the source folders, Git LFS conversion), so the one file is never committed under both names and no
  deletion is pushed that nobody made; once the other device has renamed one of them, the next sync takes the rename in, keeps the text of
  the one file as a conflict copy first when it differs from what the repository holds, and writes the note back.
- **Media in Git LFS.** Audio, video, PDF and picture files are large, so they do not belong in the git history
  (#930: PDFs and pictures (pdf, png, jpg, jpeg, webp, gif, bmp) go to LFS too, small ones as well; SVG stays plain git;
  pictures and PDFs already committed as plain files stay so until they change, SYNC-096, SYNC-097; the block of a vault
  set up by an older Shale is brought up to date by its next sync, SYNC-098); a picture or PDF that is not downloaded yet is left out of the exports with a warning and refused by mail, chat and import, SYNC-099).
  With `git-lfs` installed, a repository Shale creates (Connect on a folder that is no repository
  yet) stores media with Git LFS from the start, and for an existing repository Settings → Add-ons → Sync
  has the button **Store pictures, PDFs and media with Git LFS**. The settings show whether git-lfs is installed
  (and where to get it if not) and whether the repository uses it. Shale sets LFS up in this
  repository only (never your global git configuration), routes mp3, ogg, oga, opus, flac, m4a,
  aac, wav, mp4, m4v, mov, webm, mkv, avi and ogv (any case) to it with a block in `.gitattributes` (your
  own lines there stay), and converts media already in the repository in one commit; the old
  versions stay in the history (`git lfs migrate` removes them, by hand). Every sync uploads the
  files to the remote's LFS store before it pushes. Other computers get small pointer files and
  download a file when it is needed: a sound or picture that is still a pointer shows "Not
  downloaded (12 MB) — Download" (pressing play downloads first, then plays; a spinner shows while
  it runs and a failure is said in words). Settings → Add-ons → Sync has "Download Git LFS files after every
  sync" (vault setting `sync.lfs_download`: `on_demand`, the default, or `always`). A conflict copy of a media file is stored in LFS too. On a
  computer without git-lfs, a vault that stores media with LFS is not synced (nothing is
  committed) and the settings say why.

## File history

- The versions of files that the personal-data check holds back are kept on this computer only, in a second
  history in the data folder that is never uploaded; the history panel shows them with all others (SYNC-245
  to SYNC-249). A version committed before the file was held is not rewritten: the push stops for it.
- Shale keeps earlier versions of notes and drawings, with or without a git server, and a note can go back to
  one. A version is a git commit ("snapshot"): made when a note or drawing is saved (at most one per note
  every 10 minutes while typing, then `history.coalesce_minutes`), when it has had no change for a minute
  (`history.idle_seconds`), when its last tab closes, and when the window closes (waiting at most 3 seconds). Only saved text is committed, never an
  open buffer; a save that changes nothing makes no commit. Snapshots run in the background, one at a
  time and never while the sync runs; a busy repository is asked again later and typing is never blocked.
- **Where.** A vault with `.git` keeps them in its repository (also with sync off) and the sync pushes
  them unchanged. A vault without `.git` keeps a repository **outside the vault**, with git's separate
  git directory `<data folder>/shale/history/<vault id>` and the vault as work tree; no `.git` file or
  folder is ever written into the vault. The vault id is the file `.shale/history-id` (128 random
  bits, synced with the vault); a moved or renamed vault keeps its history, a copy of a vault gets a
  new id. A new local history starts with one snapshot of every note and drawing.
- **Connecting a server moves a local history into `.git`** (SYNC-072…SYNC-075, #485). The wizard's server
  path and Advanced → Connect, for a vault without `.git` whose history is in the data folder, copy it to
  `<vault>/.git.moving` in a background job under the tree lock (no snapshot, thinning, read or sync beside
  it), check the refs, `HEAD` and `git fsck`, rename it to `.git` (`core.bare=false`, no `core.worktree`,
  `git status` must work) and only then remove the old folder; a failure leaves the vault without `.git`
  and the history where it was. The first sync pushes the snapshots as they are to an empty server, or merges
  them (unrelated histories allowed) with a server that has notes. The wizard says in words that the versions
  moved. The history is then the vault's own and is never thinned (SYNC-069).
- **What.** Notes and drawings (`.md`, `.excalidraw`, `.excalidraw.md`, `.canvas`), not media. Never
  Shale's temporary files, the temporary and housekeeping names of cloud clients and network shares
  (`.syncthing.*.tmp`, `.stfolder`, `.stversions`, `.stignore`, `.~lock.*#`, `~$*`, `*.tmp`, `*.part`,
  `.nfs*`, `.fuse_hidden*`, `*.icloud`, `desktop.ini`, `.DS_Store`, `Thumbs.db`), or the device-local files
  of `.shale/` (`state.json`, `undo/`). In a vault repository a snapshot commits only its own paths and
  leaves other staged changes alone. A staged version that Shale's `git add` would replace (different from `HEAD` and from the
  file) is first kept as a commit under `refs/shale/staged/<time>`, which is never pushed (SYNC-153).
- **Messages.** A short subject and the lines `Shale-Reason:` (`save`, `idle`, `close`, `initial`,
  `sync`, `restore`, `merge`, `rename`, `delete`), `Shale-Device:`, one `Shale-Path:` per path and
  `Shale-Restored:` for a restore; a commit without them (made by another tool) is read as a subject only.
- **The history panel.** The history of the note of the focused pane is a slim column (236 points) in the empty
  right margin of the note, between the text and the right sidebar, when exactly one note is open, **Readable line length**
  is on and the note area is at least 1040 points wide; the text keeps its width. With several panes side by side, a drawing or a
  narrow window the same list is the **History** panel of the right sidebar (a clock icon, last in the default order;
  it is a panel like the outline: it can be moved, hidden and shown). The **×** of the column hides it
  (`history.show_panel`, remembered), **Show it here** in the sidebar panel or the ⋯ menu entry **History of this note**
  shows it again. The list is read in the background and again after a new version or a sync. When it can't be read, the
  panel says why, with a button **Try again**; it does not try again by itself.
  ![The history in the margin of a note](userguide/z_media/screenshots/history-margin.webp)
  ![The history as a panel of the right sidebar](userguide/z_media/screenshots/history-sidebar.webp)
- **The list.** Grouped by day (Today, Yesterday, `12 Nov`), each version with "5 min ago" or its time, where it came from
  in words (edited here, edited on a laptop, synced from a laptop, restored version of …, merged after a conflict,
  renamed from …, deleted, first version kept, changed outside Shale), and a bar of five +/− ticks with the counts as text
  (`+12 −3`); the hover says "12 lines added, 3 removed". A binary version says "changed". The right-click menu has
  **Restore this version** and **Copy text**. With history off the panel says why and has **Open Settings → Add-ons → Sync**.
- **The comparison.** A click on a version opens **Changes since 11:05**, the note as it is now against that version:
  paragraphs, headings (by size), list items, table rows and quotes with inserted words highlighted and underlined and deleted
  words struck through (theme colours, never colour alone), a gutter mark **+** added, **−** removed, **~** changed on every
  changed block, and unchanged runs folded into "… 34 unchanged paragraphs" (a click opens them). The slider moves the older end
  over all versions, the **to** list picks the newer end, **Next change** and **Previous change** jump (the current one has a frame).
  **Restore this version** (undoable, the text you had is kept first), **Copy text** and **Read-only** are the actions of
  SYNC-038 and SYNC-039. Drawings show before and after thumbnails, a binary version "changed" with two placeholders.
  ![Changes since 06:00 as track changes](userguide/z_media/screenshots/history-changes.webp)
- **Source side by side.** The switch **Source, side by side** shows the Markdown, old left and new right, with line numbers,
  tinted changed lines, marks between the sides and the changed words underlined or struck through; **Copy as patch** copies
  unified diff text. Only here are versions named by a short hash (a tooltip has the full one).
  ![The source side by side](userguide/z_media/screenshots/history-source.webp)
- **Go back.** **Restore** snapshots the text you have, then puts the old text in the note as one new change (one
  undo step in an open note; an atomic save otherwise) and snapshots that with the version it came from;
  history is never reset or rewritten. Settings → Add-ons → Sync and the panel have **Restore a deleted note…**: notes deleted or moved
  to the trash, newest first, written back at their path or at `Name (restored).md` (a file name that is not valid text on Linux keeps its bytes, SYNC-144). A rename or move and moving to the trash
  make their own snapshots, so the history stays connected.
- **Settings** (Settings → Add-ons → Sync, **File history**): on by default for every vault (`history.enabled`),
  `history.coalesce_minutes` (10), `history.idle_seconds` (60) and `history.show_panel` (the margin column). Without a usable git, history is off and
  the page says why. Data usage lists the size of a local history.
- **Thinning** (#479, SYNC-067…SYNC-071): a history on this computer is thinned once a day (60 s after a vault opens, then every 24 h, in a background job beside no snapshot): all versions of the last 24 h, the newest of each hour up to 30 days, the newest of each day before that (UTC); restore, delete and rename snapshots, the commit before a deletion, the newest and the first stay. The rewrite builds a new history with `git commit-tree`, moves `main` with a compare-and-swap `update-ref`, then expires the reflog and runs `git gc --prune=now`. A vault's own `.git` is never rewritten. Settings → Add-ons → Sync says which rule applies; there is no setting. See ADR-0028.

## Busy states: spinner, what is happening, Cancel

Whatever runs longer than a moment says what it does, cannot be started twice and shows in one place (JOB-003 to JOB-030, #397, #385, #524, #525, #526).

- **A spinner and what happens.** A running action shows a spinner and a short phrase that names it
  ("Syncing with git…", "Checking file names and links…", "Exporting “Handbook” to PDF…"). Where the work can stop, **Cancel**
  stands next to it; a sync is not stopped half way, so it has none.
- **A spinner that costs little** (#1674, PERF-082): a ring of 8 dots that moves on 4 times a second, after 10 seconds once a second. It appears
  only when the work takes longer than a second, and stands still while the window is in the background, minimized or hidden.
- **No double trigger.** The buttons that start the action (Sync now, Store pictures, PDFs and media with Git LFS, Move existing pictures and PDFs to Git LFS, Check names, Export) are off
  while it runs, and say why when you point at them; a key or the timer cannot start it a second time either.
- **The indicator.** While anything runs in the background, a small indicator sits in the top right of the editor pane (below
  the tabs and the header, and over a note below its toolbars; with panes side by side, of the rightmost one): a spinner and the text of the task, or "2 tasks running".
  Point at it, or click it to keep it open (a second click closes it): it lists every task with how long it has run and **Cancel**
  where the work can stop. It disappears when nothing runs. The search in all notes (sidebar and picker) is listed as "Searching…" only
  when a query takes longer than two seconds (JOB-038, #622); Cancel stops it and the last list stays.
  ![The indicator with two tasks listed](userguide/z_media/screenshots/busy-indicator.webp)
- **Known vaults** (VAULT-029, VAULT-031, VAULT-040, CFG-075, #582): the global `config.toml` keeps a list of the vaults Shale has opened, each with a name (by default the folder's name, local to the computer) and its canonical path, so a folder is never listed twice and the list has no length cap. It replaces the recent list and is converted from it at the first start. A vault is added when it has loaded (also one from `--vault` or a second start, never one that failed to load). The start screen lists the names; the window title shows the name of the open vault, with the parent folder after it when two known vaults have the same name.
- **Vault dropdown** (VAULT-030, VAULT-032 to VAULT-034, VAULT-038, VAULT-039, #583): the vault switcher, a framed dropdown button always at the bottom of the left sidebar (vault icon, name and ▾; an icon of the ribbon while the sidebar is hidden, #693), opens a list of the known vaults, the open one marked, then **Open…** and **Create…**. A click or Enter opens a vault; arrows, Enter and Esc work. A right-click on a vault offers **Rename** (an empty name is refused). Open… and Create… choose the folder with the file picker (PICK-001: the dialog of the system first, else Shale's own picker, ADR-0043); Create takes an empty folder (hidden files do not count; a new path is made), can start with sample notes, and offers to open a folder with content instead. A vault whose folder is missing is greyed out in the list and on the start screen with **Locate…** (pick the new folder, the name stays) and **Forget**, and Shale never makes that folder again by itself. A folder inside a known vault, or around one, is allowed and warned about once. A right-click on a vault also offers **Close** (VAULT-035, VAULT-044, #584): the vault is forgotten (its notes stay) and a question asks whether to remove `.shale/` and `.trash/` too (both off by default; there is no system trash, they are deleted for good; notes and `.git` are never touched). **Close current vault** is the last line of the list and the quick switcher has a "Switch vault" command that shows the list. Closing or switching saves all buffers, waits for a running sync without freezing the window (30 s at most, with Cancel), drops everything of the old vault (VAULT-036, VAULT-037) and keeps mail, calendar and the global settings.

  ![The vault switcher and its dropdown](userguide/z_media/screenshots/vault-switcher.webp)
- **Start screen** (VAULT-006, VAULT-022, CFG-083, #686): the setting **Reopen the last vault at start** (Settings → Vault, `reopen_last_vault`, on by default) decides whether Shale opens the vault opened last or always starts on the start screen. The box has **Open folder**, **Create vault with sample notes** (the sample vault is the user guide, DEV-020), **Create empty vault** and **Open user guide** (the same as F1, #687). Below it, the start screen lists the known vaults, the one opened last first, each as a link with its name and its folder; one click opens it. A vault whose folder is missing is greyed out with "folder not found" and **Forget**; when it is the vault opened last, a line says "The vault opened last, ‹path›, was not found".

  ![The start screen with the known vaults](userguide/z_media/screenshots/start-screen.webp)
- **File picker** (PICK-001 to PICK-011, #690, #688, ADR-0043): every place that needs a path asks one picker: Open…, Create… and Locate… for a vault, the library folders, the template sets and logos of the LaTeX export, the attachments of a mail, the place of a PDF, book or Word export (**Browse…**), the start screen (**Choose…**) and the Import dialog (**Add files…**, several files at once, the kinds of the import as filters). It opens the dialog of the system first (the xdg-desktop-portal on Linux, the native one on Windows and macOS; the window keeps drawing), and Shale's own picker where there is none or when **Settings → Vault → Use the system's file dialog** is off. Shale's own picker has a path field, shortcuts (home, Desktop, Documents, Downloads, Pictures, Videos, Music, your vaults, your library folders, the drives or mounted volumes), folders and files, several files, kinds of file and a **New folder** field that makes a folder inside the shown one and uses it (a name Windows would not take is refused with the reason; a name that exists offers **Use that folder**).
- **Vault folder picker** (PICK-012 to PICK-015, #1199): a text field that holds a folder of the vault (a folder field in a row of an add-on's or a push's settings, EXT-152, and the folder lists of the publishing rules) has a **Choose…** button. It opens a small picker of the vault's folders only (never above the vault's root; hidden folders and links are left out), starting at the typed folder, with the path above the list, a filter field that has the keyboard (typing narrows the folders), ↑ ↓ Home End PageUp PageDown, Enter or → to go in, Backspace or ← to go up, Ctrl+Enter to choose, Esc to cancel, and the mouse (click, double-click, the parts of the path). **Whole vault** chooses the whole vault where that is allowed; **System dialog…** (only with the system's dialog on) opens the dialog of the system, and a folder outside the vault is refused with the reason.

  ![Shale's own file picker](userguide/z_media/screenshots/file-picker.webp)
- **Opening a vault** (NET-019, #513): a vault is read on a background thread. While it loads, the start screen shows a spinner, "Opening ‹folder›…" and **Cancel** (a vault on a slow network share or an online-only folder no longer freezes the window); the main window appears when the vault has arrived. This covers the last vault at start, `--vault`, a folder a second start hands over, the user guide and Open or Create in the start dialog.
- **Git and installs** (#526, JOB-024 to JOB-030): the LFS downloads, the snapshots and reads of the file history (listed in the indicator only
  after two seconds), the "Turn on sync" wizard and its moves of `.git`, the install, update and removal of Shale's own git and of the TeX Live,
  the import of a template set, the test compiles and the check, download and install of an update are tasks with their own text. An
  install, an update, the check for a newer git, an import and the check or download of an update can be cancelled (what was downloaded is
  removed); the rest cannot be stopped half way.
- **The bibliography** (JOB-039, #645): reading a `.bib` file is a task per file ("Reading the bibliography “refs.bib”…", listed after
  two seconds); it cannot be started twice and is read again when the file changes.
- **Moved so far:** the git sync and the Git LFS setup, the check of the vault's names (Cancel stops it) the PDF export of a
  folder, of a note and of a drawing (Cancel stops it before the next picture and writes no half file, JOB-017), the export through LaTeX (JOB-018), the export to Word with its new spinner (JOB-019) and the conversion of Word files of the Import dialog (JOB-020); closing such a dialog stops its work (JOB-010). Also the check of the mail index (JOB-015: it starts with the window when a mail account is set up, so the mail view finds the index ready, and the view shows "Checking the mail index…" with a spinner when it is opened earlier). The rebuild of the mail index is a task too, with Cancel between two folders (JOB-016), and so is the sync of each mail account, with its own Cancel between two batches (JOB-021). Sending mail is a task per account too (JOB-031): "Sending mail from ‹account›…" with Cancel, which stops before the next mail is taken from the Outbox and never tears down a mail that is on its way. So is the browser sign-in of a mail account (JOB-032): "Signing in ‹account› in the browser…" with Cancel; closing the account dialog stops it. The load of each CalDAV calendar is a task of its own, "Syncing the calendar “Work”…" (JOB-033; the timer's load is listed after 2 seconds), and so is finding the calendars of an account (JOB-034); both have Cancel at the next request. In the feeds the first page, the next page, the check for new posts and "Load more in between" are tasks per feed with Cancel (JOB-035), saving a post is one too (JOB-036), and so is the sign-in of a feed account, which keeps no token when it is stopped (JOB-037). The other long actions follow; the list of all of them, with what each shows today, is
  [docs/spec/busy-states.md](spec/busy-states.md).

## Keyboard

Ctrl is Cmd on macOS. No default key is one that the system reserves (the app menu's Cmd+H, Cmd+Tab, AltGr on Windows, the workspace keys of the Linux desktops), so macOS has other keys for some actions, named in the rows below; a key you set yourself is never refused for that reason. The keys below are the defaults of the shortcuts that can be changed in **Settings → Keybindings** (Change replaces the keys of an action, Add gives it one more, Clear leaves it without a key)
(everywhere, file list, search results, mail view, note view, the editor (text box has the keyboard), vim normal mode, the chat's input box (text box has the keyboard); a key that another action uses asks whether to overwrite it: Yes takes it from that action, No changes nothing; the exceptions are Ctrl+6, which is the alternate view in vim normal mode and the sixth pane everywhere else, Ctrl+B and Ctrl+F, which are the page keys in vim normal mode and the sidebar and the find bar everywhere else, and Ctrl+H if you give it to "keyboard one place to the left" (it stays Find and replace in the editor); the Keybindings tab says so under both rows).
Text editing keys and vim keys are fixed.
The user guide's [glossary](userguide/Glossary.md) lists every feature from A to Z with its keys and the Keybindings section they are in.

| Keys | Action |
|---|---|
| Ctrl+N | New note: asks the name, then the folder, in the command palette box (the folder starts at the open note's folder) |
| Ctrl+P / Ctrl+O | Quick switcher (find or create a note) |
| Ctrl+Shift+O | Go to a heading of the open note: a list window of its headings, found by typing a few letters; Enter jumps to the heading and closes the window, Esc closes it (nothing happens with no note open) |
| Ctrl+Shift+T | Reopen the last closed tab of the focused pane, at its place and with its view (up to 20 closed tabs are kept in memory, none after a restart; nothing to reopen: nothing happens) |
| Ctrl+E | Edit / reading view |
| Ctrl++ / Ctrl+= / Ctrl+Shift++, Ctrl+− | Interface size: the whole window larger or smaller (also Ctrl and the mouse wheel; kept after a restart). Definable (Everywhere) |
| Ctrl+, | Settings |
| Ctrl+Shift+N | The capture menu: one key inserts a drop-in template or captures |
| Ctrl+Shift+H | Notifications: open the list of the bell with the keyboard in it, or close it (definable) |
| Ctrl+Shift+X / Ctrl+Shift+R / Ctrl+Shift+A | Notifications: the next unread one (cycles) / dismiss all / do not disturb on or off (definable; see Notifications) |
| Ctrl+Shift+D | Data usage: what Shale keeps on disk, and its caches |
| Ctrl+Shift+Y | Keymap: the keyboard drawn with every shortcut, by system and layer of modifiers (a main-area tab, also the keyboard icon of the ribbon; the same keyboard is in Settings → Keybindings → Keyboard). Change on a key goes to its row. Definable (macOS: Cmd+Shift+Y) |
| Ctrl+Shift+PageUp / Ctrl+Shift+PageDown | Previous / next message of the thread of the note (the mails with the same thread-id, by date; nothing happens at the ends, without a thread or in a dialog) |
| (no key) | Thread overview (`global.thread_overview`, definable in Settings → Keybindings; the command palette lists it): opens the Thread view in the right sidebar and gives it the keyboard (↑ ↓ move, Enter jumps, Esc returns to the note) |
| (no key) | Preview the link at the cursor (`global.preview_link`, definable in Settings → Keybindings; the command palette lists it): the preview of Shift+K, with or without the vim-style keys, for a note, a web page or the card of an add-on |
| Ctrl+Shift+P | Command palette: a box with a list of commands, found by typing a few letters of the name or of its group (every Global action with its key, and the commands features add); ↓ ↑ or Ctrl+J / Ctrl+K a line, Ctrl+Shift+J / Ctrl+Shift+K a group, Enter runs, Esc closes; the ones you used last come first. A command that needs an answer asks it in the same box (Esc cancels it). Definable (Everywhere) |
| Ctrl+Alt+P / Ctrl+Shift+S | Focus timer: start the chosen preset, pause or go on / skip the phase that is on (Esc skips a break while the overlay is up) Ctrl+Alt+P has no default key on Windows (Ctrl+Alt plus a character is AltGr there): start the timer from the command palette or give it a key in Settings → Keybindings. |
| F1 | Open the user guide (built into Shale, unpacked into its data folder and opened as a vault) |
| Ctrl+S | Save now (notes also save automatically) |
| Ctrl+W | Close tab |
| Ctrl+Shift+F | Search notes, mail and posts |
| Ctrl+0, Ctrl+1, Ctrl+2, Ctrl+3, Ctrl+4, Ctrl+5, Ctrl+6, Ctrl+7, Ctrl+8, Ctrl+9 | The keyboard into the left sidebar (Ctrl+0, the file list) or into the Nth pane in screen order (a number without a pane does nothing); F6 / Shift+F6 cycle through the panes. In vim normal mode (and in every main view) Space w h / Space w l move it one place left / right through the panes and the sidebar, Space w j / Space w k focus the next / previous pane. The two actions "Keyboard one place to the left / right" are still definable and have no default key (Ctrl+H is Find and replace in the editor, Ctrl+L is free) |
| Ctrl+PageUp / Ctrl+PageDown | Previous / next tab of the focused pane in the order of the tab bar (from the last tab on to the first), wherever the keyboard is (macOS: Cmd+Opt+← / Cmd+Opt+→; Ctrl+Tab is the alternate view, below) |
| Ctrl+\ | Split right: open this tab in a new pane to the right (panes sit side by side, each with its own tabs) |
| F6 / Shift+F6 | Focus the next / previous pane |
| Ctrl+Shift+W | Close the pane with all its tabs (macOS: Cmd+Shift+W) |
| Ctrl+Shift+E | File list with the keyboard in it: j / k (or ↓ / ↑) next / previous file, Shift+J / Shift+K next / previous folder, l (or →) into the folder (opens it, or steps into it when it is open) and h (or ←) out of it (closes it, or goes to its parent), Space opens or closes a folder, Enter opens, Shift+I inserts a link to the file into the open note, Esc back |
| ↓ or Enter in the search box | Browse the results (notes, mail and posts): j / k (or ↓ / ↑) next / previous hit, Shift+J / Shift+K first hit of the next / previous file or group, Enter opens the hit, Esc back to the box |
| Ctrl+J / Ctrl+K in the search box | Choose the next / previous hit one by one, as in the pickers, while the box keeps the keyboard (typing goes on); Enter opens the chosen hit. Inside the list Shift+J / Shift+K go from file to file (Ctrl+J / Ctrl+K do it too) |
| Tab / Shift+Tab | In the search over everything (the sidebar search, in its box and while you browse the results, and the picker of Space f g): list only the next / previous source (Notes, Mail, Posts), then the default sources again. Not while the query starts with a prefix (`f:`, `m:`, `s:`). Both can be changed in Settings → Keybindings ("Search results", "List windows") |
| Ctrl+Shift+G | In the search over everything (the sidebar search box and the picker of Space f g): show or hide the filter form (the ⚙ button) and put the keyboard in it. Can be changed in Settings → Keybindings ("Search results", "List windows") |
| Ctrl+Shift+M | Mail view (its keys are listed below) |
| Alt+← / Alt+→ | Back / forward (macOS: Cmd+[ / Cmd+], because Option+← / → move by word in text) |
| Alt+← / Alt+→ over a graph | With the pointer over the graph, the same keys and the mouse's back and forward buttons undo and redo the last change of the graph's filter instead of going back through the notes (LINK-055) |
| Alt+B, Alt+I, Alt+S, Alt+H, Alt+C, Alt+Y, Alt+F, Alt+Shift+Y, Alt+Shift+F, Alt+E, Alt+U, Alt+O, Alt+T, Alt+Q, Alt+K, Alt+R, Alt+J, Alt+A, Alt+L, Alt+W, Alt+M, Alt+Shift+M, Alt+X | The buttons of the formatting toolbar of a note, each doing what a click on it does (the keyboard stays in the text and nothing is typed): Bold, Italic, Strikethrough, Highlight, Inline code, Highlight colour and Font colour (apply the current colour: the main part of the split button; Alt+Shift+Y and Alt+Shift+F open the palette, the ▾ part, where the digits 1 to 8 pick a swatch and 0 picks none, shown as ⇧Y and ⇧F while Alt is held), Heading level (opens its menu), Bullet list, Numbered list, Task, Quote, Code block, Horizontal rule, Table, Link to a note, Web link, Embed, Image carousel, Clear formatting. A key whose button is not there (reading view) or is greyed out (in a table cell) does nothing |
| Alt+Shift+I | Insert menu (note view): the list of the toolbar's **Insert** button with the keyboard in it, also while the toolbar is hidden. Arrows or Ctrl+J / Ctrl+K move, Enter inserts, → opens the callouts and templates, ← goes back, typing narrows, Esc closes and leaves the note as it was |
| Alt+Shift+K (no default key on macOS) | Link menu (note view, `note.link_menu`): the list of the toolbar's **Link** button with the keyboard in it, used like the Insert list |
| Alt+Shift+T, Alt+Shift+P, Alt+Shift+C (no default keys on macOS) | The **Insert**, **Part** and **Captions** menus of the thesis bar (`note.thesis_insert`, `note.thesis_part`, `note.thesis_captions`) as a list with the keyboard in it, used like the Insert list; while the bar is not shown the list opens at the cursor. Part opens only where a part can be set, none of them in a table cell |
| Alt+Shift+B, Alt+Shift+R, Alt+Shift+N, Alt+Shift+E (no default keys on macOS) | The other buttons of the thesis bar while it is shown: Insert citation (`note.cite`), Insert reference (`note.reference`), Label (`note.label`) and Formula… (`note.formula`, opens the formula builder) |
| (no key) | Show or hide the thesis bar for this tab: `note.thesis_bar`, a definable action of the scope Note view with no default key |
| Alt+Shift+L | Switch link and download for this pick (`note.link_download`, definable in Settings → Keybindings): in the list of Paperless documents and in the `[!` file picker of a note, a pick does the other one of the two |
| Alt+Shift+S | Next size of the picture that is downloaded (`note.link_size`, definable in Settings → Keybindings): for this pick in the list of a link source |
| Alt+Shift+G | Keep or remove the location of the picture that is downloaded (`note.link_location`, definable in Settings → Keybindings): for this pick in the list of a link source |
| Ctrl+Shift+[ / Ctrl+Shift+] | Fold / unfold the block at the cursor (a heading section, quote, list item or list; again on a folded line folds the block around it); the cursor then goes to the block's first line. A keyboard sends the curly brackets for them, so Ctrl+Shift+{ and Ctrl+Shift+} are the same keys; where the brackets need AltGr (German, French, Spanish, Italian, Nordic layouts) the defaults are Ctrl+F8 and Ctrl+F11. In vim normal mode: `z c` folds, `z o` unfolds |
| Ctrl+K Ctrl+0 / Ctrl+K Ctrl+J | Fold all / unfold all blocks of the note (also in the reading view); a sequence of two chords, as in VS Code. In vim normal mode: `z Shift+M` folds all, `z Shift+R` unfolds all |
| Ctrl+Shift+C | Copy the code of the code block at the cursor (no fences, no newline at the end) |
| Ctrl+Alt+V (macOS: Cmd+Opt+V; Windows: no key, bind one in Settings → Keybindings) | Paste as Markdown: the web page on the clipboard goes in at the cursor as Markdown (Ctrl+Shift+V stays a plain paste) |
| Ctrl+F, F3 / Shift+F3 | Find in the open note: opens the find bar between the toolbar and the text (macOS: Cmd+F, and Cmd+G / Cmd+Shift+G because F3 is Mission Control); Enter or F3 goes to the next match, Shift+Enter or Shift+F3 to the previous one, Esc closes the bar and leaves the cursor on the match |
| Ctrl+H (macOS: Cmd+Opt+F) | Find and replace in the open note, only while the text box has the keyboard (the scope Editor): opens the find bar with a second row, the field Replace and the buttons Replace and Replace all. **Replace** (or Enter in the field) replaces the current match and goes to the next one; **Replace all** (Ctrl+Enter) replaces every match in one undo step, inside the selected lines when In selection (the `[ ]` button) is on. With Regular expression on, `$1`, `${name}`, `$&`, `$$`, `\n` and `\t` work in the replacement. Elsewhere (file list, reading view, a note that cannot be changed) Ctrl+H keeps putting the keyboard one place to the left |
| Ctrl+B, Ctrl+I, Ctrl+E, Ctrl+K | The formatting bar of the chat's input box, only while that box has the keyboard (the scope Chat input box): Bold `**x**`, Italic `*x*`, Code `` `x` `` and Link `[text](https://)`; they write Markdown only, and Ctrl+E is the code button there and not the reading view |
| Alt+V, Alt+P, Alt+D, Alt+N | The buttons of the view header and tab bar of a note: edit / reading view, Markdown preview, the ⋯ menu (opens it), New tab |
| Alt+1, Alt+2, Alt+3, Alt+4, Alt+5, Alt+6, Alt+7, Alt+8, Alt+9, Alt+0 | The ribbon items by position: the first ten icons of the ribbon, as shown (also after you reordered or removed some) |
| Page Down / Page Up | The editor: the cursor goes one page (the visible height less a line) down / up in the same column and the view scrolls with it; Shift extends the selection. A folded section is passed over and stays folded. In vim normal mode also Ctrl+F / Ctrl+B (whole page) and Ctrl+D / Ctrl+U (half a page), definable keymap actions that on Ctrl+B and Ctrl+F take the place of the sidebar and find keys there |
| Ctrl+B or Alt+, / Alt+. | Show or hide the left sidebar (macOS: Cmd+B only) / the right sidebar |
| Hold Alt | A small badge with its key appears at the corner of each button that has an Alt key, in every view: these, the buttons of the open mail, and Back and Forward above a note (`←`, `→`). It follows a key you changed. On macOS, where Option+letter types characters, these actions, and the Alt keys of the open mail, have no key until you give them one in Settings → Keybindings (scope Note view, Mail view and Everywhere) |
| Ctrl+Tab (macOS: Cmd+Opt+6) | Alternate view, in every view (also mail and drawings, where Space is taken): swap with the view this tab showed just before; again: back. In vim normal mode Ctrl+6 does the same (vim's Ctrl+^); it is the key of pane 6 everywhere else |
| Space Tab | Vim-style editing, normal mode (not in the mail view, where Ctrl+Tab does it): back to the view this tab showed just before (note, calendar, Feeds, …); again: forward to this one |
| Space … | A started key sequence (e.g. `Space f`) shows in the status bar and is dropped after 1.5 s without a key |
| Space f f | In every main view (editor in normal mode, reading view, mail, calendar, Feeds, tasks, graph; not while a text field has the keyboard or a dialog is open; scope "Main views" in Settings → Keybindings): find a file by name (↓ / ↑ or Ctrl+J / Ctrl+K select, Enter opens it in this tab, Esc closes) |
| Space f g | In every main view (as Space f f): search the text of notes, mail and posts (`*` and `?` are wildcards; `f:` `m:` `s:` at the start look in notes, mail or posts only; results grouped with counts; ↓ / ↑ or Ctrl+J / Ctrl+K select, Enter opens the hit where it belongs, Esc closes) |
| Space Space | Check or uncheck the task: in the editor (vim normal mode) the task on the cursor's line; in the reading view and the task list the task row under the pointer; a line without a task changes nothing and says so. Not in insert mode or a text field. Definable (Settings → Keybindings, Main views) |
| Space b | In every main view (as Space f f): show the boards, the Kanban view of Boards (a main-area tab with a strip of every note that has `type: board`). Definable (Settings → Keybindings, Main views) |
| Shift+L / Shift+H (also Alt+Shift+→ / Alt+Shift+←) | In the board view, with a card selected: move the card to the next / previous lane, like a drop below the pinned cards of that lane; the card stays selected. Definable (Settings → Keybindings, Boards: `board.card_next_lane`, `board.card_prev_lane`) |
| ↑ / ↓, Home / End, PageUp / PageDown | In the shared lists (the tab or the panel of an add-on such as KitchenOwl has the keyboard): move (`j` / `k` too with Vim-style editing), first / last, a page. ← / → fold and unfold, Ctrl+↑ / Ctrl+↓ previous / next section, Enter open, / filter, Tab / Shift+Tab next / previous pane, Esc back, F5 refresh, o the web page, Shift+A the account, l choose a list, Space tick off or put back, E the amount, A add, Ctrl+Z take back, W waiting changes. Definable (Settings → Keybindings, Shared lists: `shared_lists.*`). *Show the shared lists* (`global.shared_lists`) has no default key |
| ↓ or Ctrl+J, ↑ or Ctrl+K, Enter, Esc | In a picker window (Space f f, Space f g), the quick switcher (Ctrl+P) and the font list: next line, previous line, open, close. The hint between the search field and the list shows the keys as they are bound now; all four can be changed in Settings → Keybindings ("List windows") |
| Alt+Enter | Follow the link under the cursor, as a click on it does, while the text of an editable note has the keyboard (the scope Editor). Definable (**Follow the link under the cursor**) |
| Shift+K | Vim-style editing, normal mode: preview the link under the cursor (a note as in the reading view, a web page's title and text; press it again to move the keyboard into the preview: j / k or ↓ / ↑ scroll, Enter opens the link like `gt`, Ctrl+Enter opens it in a new pane on the right, Shift+arrows resize the preview, Alt+arrows move it, Esc closes). Definable, e.g. as Space P |
| Alt+↑ / Alt+↓ | Move the current line |
| Tab / Shift+Tab | Indent lists or change heading levels |
| Shift+arrows | In a table cell edited in the grid: select a block of cells (formatting buttons and Delete / Backspace work on all of them; typing ends it) |

While a dialog (Settings, an import, a confirmation, a wizard, …) is open, these shortcuts and the editor's keys do nothing; Esc closes the dialog and its own keys (Enter, Tab, typing, the key capture of the Keybindings tab) work. Shortcuts of the system are not affected.

### Mail view keys

In the mail view (Ctrl+Shift+M) one of the three panes (folders, message list, message) has the
keyboard; it has an accent-coloured frame. **h / l** move it out of / into the pane, one pane left / right (the folders, the list, the open message; the keys
"keyboard one place to the left / right", which have no default key now, go on from the folder pane into the left sidebar, and Ctrl+0 puts it there). Letters work
only while no text field has the keyboard. Every key can be changed in Settings → Keybindings
(scope Mail view); Enter and Esc are fixed.

| Keys | Action |
|---|---|
| j / ↓, k / ↑ | Next / previous: folder in the folder pane, message in the list, scroll in the message pane |
| Enter | Folder pane: go to the list; list: open the message (Drafts: open the draft; Outbox: show the mail) |
| Shift+J / Shift+K (also Ctrl+J / Ctrl+K) | Next / previous folder, from any pane |
| h / l | Out of / into the pane: the keyboard one pane to the left / right (folders, list, open message) |
| x | Mark the message for a selection (list); Space is the leader of Space f f / Space f g in the mail view too |
| / | Search mail (Esc leaves the field, ↓ or Enter go into the results) |
| t | Search all folders or only this one |
| i | Import to vault |
| u | Mark read or unread |
| s or f | Set or clear the flag |
| d or Delete | Delete (Trash: asks first); in Drafts and Outbox discard the draft or the record |
| Shift+D | Delete the local copy of a mail that was deleted on the server (the dimmed ones; asks first; the server and imported notes are not touched) |
| m | Move to a folder |
| c | Write a new mail |
| r, Shift+R, Shift+F | Reply, reply all, forward |
| Alt+I, Alt+C, Alt+R, Alt+A, Alt+F, Alt+U, Alt+G, Alt+M, Alt+D | The buttons of the open mail: Import to vault, Close, Reply, Reply all, Forward, Mark read / unread, Flag, Move…, Delete (each button shows its key on a small badge while Alt is held; not on macOS, where Option+letter types characters: bind them in Settings → Keybindings) |
| Ctrl+R | Sync, or cancel the sync |
| a | Account settings |
| Shift+L | Load the open message (or the list of a folder that is not synced) from the server |
| ] | Select the next attachment (marked with ▸) |
| o, Shift+O | Open the selected attachment, save it to the vault |
| z | Take back a mail waiting in the outbox |
| e | Edit: open the draft, or take a mail of the outbox that was not sent back into the editor |
| Shift+S | Retry a mail of the outbox that was not sent (or send it again when it may have been sent) |
| Menu, Shift+F10 | Open the menu of the focused or selected row (↓ / ↑, in mail also j / k; Enter, Esc) |
| Shift+U | Show or hide the sent mails that are only on this computer (j / k, Enter = Upload again, d = Dismiss, Esc) |
| Esc | Step back: close the message, clear the search, clear the marks, dismiss a message |
