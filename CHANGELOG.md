# Changelog

All notable changes to Shale are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/) (before 1.0, new features raise the middle number and
fixes the last one).

The release page of each version on GitHub shows the AI notice (`.github/ai-notice.md`) and then
its section from this file.

## [Unreleased]

## [0.9.0] - 2026-12-08

### Added

- **Clip target for the web clipper**: Settings → Import → Web clipper picks the vault and the folder where saved web pages will become notes (the vault from the known vaults, default folder `webclipper`). The choice is kept in `[clipper]` of the settings file on this computer only, a vault you close stays chosen and shows as "missing", and a request from the browser extension to change it is applied by Shale when its revision is the current one and dropped with a message otherwise (CLIP-057, CLIP-058, CLIP-062, CLIP-063, #614).
- **Saved web pages become notes**: while Shale runs, the pages that the web clipper's native host stored are turned into notes in the clip target (a task "Importing saved web pages…" in the busy indicator; the native host tells the running Shale when it stored a clip, and the spool is looked at every few seconds besides). A clip for the open vault shows in the file list and the index at once and is one history snapshot; a clip for another known vault is only written there. A video on the page becomes its poster picture, a link with its title and its duration (CLIP-009, CLIP-012, CLIP-049, CLIP-066 to CLIP-068, #615).
- **The web clipper's browser extension** (`extension/`, Manifest V3 for Firefox and Chromium-based browsers): a click on the toolbar button or on the context menu reads the page you are looking at, or your selection, through a script injected for that one click, and sends it to Shale. Only a fixed list of elements and attributes is taken, text of form fields and editable content never is, hidden text is left out, and images are read when the page lets the extension read them (all images, with the optional all-sites permission). The extension's fixed IDs are now set, so the browser manifests that Shale installs name it (CLIP-016 to CLIP-031, CLIP-033, CLIP-041, CLIP-042, #616).
- **Browsers for the web clipper**: Settings → Import lists Firefox, Chrome, Chromium, Brave, Edge and Vivaldi; ticking one installs the manifest that lets the Shale extension in that browser reach Shale, unticking removes it, and a manifest of a moved Shale shows as out of date with an Update button. Flatpak browsers are marked as unable to work, Firefox as a Snap says how to turn on the portal (CLIP-013 to CLIP-015, #617).
- **The web clipper extension's settings page and first run.** A new installation opens the extension's settings page in a tab; it explains what the extension reads, sends and where it goes, shows both image modes with an example, lists the known limits, and says whether Shale answers ("Shale connected", or how to install the integration). The clip vault and folder stay Shale's: the page shows what Shale last said, can ask Shale for another target (Shale applies it when it runs), and the popup shows where a save goes. **All images** asks the browser for the all-sites permission from your click; the choice stays in the browser, and a save that finds the permission taken back uses readable images only (CLIP-050 to CLIP-055, CLIP-059 to CLIP-062, CLIP-064, CLIP-065, #618).
- **Paste as Markdown**: the new action `note.paste_markdown`, on **Ctrl+Alt+V** (Cmd+Option+V on macOS; none on Windows, where Ctrl+Alt+letter is AltGr; rebindable in Settings → Keybindings), pastes the web page on the clipboard as Markdown at the cursor (headings, lists, tables, links, code and emphasis kept, scripts and styles dropped, `data:` pictures saved to the media folder, other pictures left as links); nothing is fetched (CLIP-056, #619).
- **The web clipper extension is packed for the stores and carried by every release.** `scripts/extension-pack.sh` makes `shale-web-clipper-<version>-chromium.zip` (for the Chrome Web Store) and `shale-web-clipper-<version>-firefox.zip` (for addons.mozilla.org) from `extension/`, byte for byte the same on every run, and each release lists both with their checksums and build attestation. A signed Chromium file (CRX) can be made on the owner's computer with a private key given from outside (`SHALE_EXTENSION_KEY`), which is never part of the repository or of CI. `scripts/make-release.sh` now stops when the extension changed since the last release and its manifest version was not raised, because a store takes an upload only under a higher version (BUILD-048, BUILD-049, #620).
- **A user guide note for the web clipper.** "Web clipper" explains what the browser extension does, how to install it and the integration in Settings → Import, the four entries and the Firefox/Chrome menu difference, where clips go, what a clip contains and leaves out, the two image modes, what affects the result, the known limits (other sites' frames, canvas, closed shadow roots, Flatpak and Snap browsers, a keypad whose digits are plain text) and Paste as Markdown, with a picture of the settings and of a saved page. It is linked from Start here, Import, Background work, the Glossary and the Settings reference (CLIP-069, CLIP-070, #621).
- **A thesis has front matter and an appendix, in the built-in PDF and in the LaTeX export**: a note of the book folder with `thesis-part: abstract`, `declaration` or `preface` comes before chapter 1 with an unnumbered title, a note with `thesis-part: appendix` after the last chapter as a chapter lettered A, B, … (figures `A.1`, "Anhang A" in references). The pages before chapter 1 are numbered i, ii, iii, … and chapter 1 is page 1 (the PDF's page labels say so too; LaTeX writes `\frontmatter`, `\mainmatter` and `\appendix`, and the abstract of an article class is its `abstract` environment). A heading can say it itself: `# Abstract {.abstract}`, `# Declaration {.declaration}`, `# Appendix {.appendix}`. Shale writes no wording of its own: a declaration is the note's title and text. The Word export keeps its plain structure (#651).
- **A thesis has a list of abbreviations and a glossary**: two fenced blocks, ```` ```abbreviations ```` (`ml: ML | Machine Learning`) and ```` ```glossary ```` (`entropy: Entropy | A measure of disorder`), anywhere in a note or a book define them. `@abbr:ml` writes the long form with the short one in brackets at its first use ("Machine Learning (ML)") and the short form after that, `[-@abbr:ml]` is always the short form, `@gls:entropy` is the term's name. A line `<!-- shale: list-of-abbreviations -->` or `<!-- shale: list-of-glossary -->` prints the list where it stands, under the heading of the note's language; in a book all chapters share one list. The LaTeX export writes them with `glossaries-extra` (without an extra program) and has the boxes **List of abbreviations** and **Glossary** in its dialog; the built-in PDF, the reading view, the site and the Word export write the same without it, and the editor draws an unknown key red. The managed TeX Live installs `glossaries-extra` with the next TeX update (#652).
- **A thesis template set for everyone, "Thesis (KOMA-Script)"**: besides the TU Darmstadt templates, Shale ships its own set for a thesis at any university. **Settings → LaTeX → Template sets → Import thesis templates (KOMA-Script)** (and a choice on the templates step of the guided setup) puts it into `templates/tex/thesis/` of your vault without a download. It has two kinds, **Thesis (book)** (`scrbook`) and **Thesis (report)** (`scrreprt`), with a title page (title, subtitle, author, supervisor, institution, date), the abstract, declaration and preface as roman-numbered front matter, chapters from page 1, a lettered appendix, the lists of figures, tables and abbreviations in the contents, and the biblatex, `cleveref` and glossary set-up of the thesis export in English or German. Its `settings.toml` sets the fonts XCharter and Roboto, the citation style and the caption places (tables above, figures below; change `table_caption` and `figure_caption` for an institute that wants all captions on one side). **Update set** writes Shale's files again and keeps your settings (#653).
- **A sample thesis and a note on writing a thesis in the user guide**: the guide (press F1, or **Create vault with sample notes**) has a folder `Thesis sample`, a small complete thesis made of notes: an abstract, a declaration and a preface as front matter, three chapters and an appendix, a `.bib` file with four entries, a figure with a caption and label, tables, equations, citations in all their forms, references to figures, tables, equations and sections, abbreviations and a glossary with their lists. Its text explains how each feature is written. The new guide note **Writing a thesis** walks through them with a short example each, the thesis bar, which export to choose (the built-in PDF, LaTeX with the KOMA-Script set or the TU Darmstadt set, Word, the site) and the limits. The sample exports without a warning and compiles with both LaTeX sets (#654).
- **A command line** (CLI-001 to CLI-009, ADR-0050, #662): `shale <group> <verb>` runs `export pdf <note|folder> -o <file>` (a note is a PDF of its own now), `export site <out>`, `publish site`, `vault check`, `update check` and `sync status` without a window. `shale help [<command>]` lists them. The result is on stdout, progress and errors on stderr, `-q` silences progress and warnings, `--json` prints one document, and the exit code says how it went: 0 done, 1 failed, 2 usage, 3 partly done, 4 needs a sign-in, 5 no running Shale, 6 busy, 7 refused. The vault is `--vault <folder>`, the one that holds the path named, or the one the command is run in; a command never takes the vault opened last.
- **Windows: `shale.com`** next to `shale.exe` makes `cmd.exe` wait for the program and pass its exit code on, so `shale export pdf …` in a console has the right `%ERRORLEVEL%` (CLI-009).
- **`shale sync now`** syncs the vault with git from the command line (CLI-034). A vault has a lock now (CLI-013): the window holds it while the vault is open and `sync now` takes it alone, so it ends with exit 6 while the window has the vault open (`--wait` waits), and a window that opens a vault during such a sync waits for it. `--instance require` needs a running Shale (exit 5 when none runs or it is another version), `--instance never` ignores it, and the default `auto` takes the vault the window has open when no other rule names one (CLI-011, CLI-004).

- **More commands** (CLI-025, CLI-027, CLI-031 to CLI-033, CLI-036, #662): `import files <files…> --folder <f> [--tag <t>]`, `vault check --fix`, `update install`, `mail fetch [<account>]`, `export docx <note> -o <file>` and `completions <bash|zsh|fish|powershell>` (a script made from the same table as the help). `export pdf`, `export site` and `export docx` take `--web-images`, the exports' box "Include images from the web", off by default. `mail fetch` and `update install` take `instance.lock` (exit 6 while a window runs, or `--wait`); `import files` and `vault check --fix` take the vault lock.

- **A running Shale does the commands** (CLI-010, CLI-012, CLI-018, CLI-035, #662): `--instance require` sends every command to the window, and `auto` sends `mail fetch`, `publish site` and `update install`, and `sync now` and `import files` when the window has that vault open. The window saves unsaved typing first and runs the command as a task of its own (in the list of background work, with Cancel; Ctrl-C of the command stops it), with its own settings, git, vault, mail store and locks, so it is never "busy" because of itself. `shale sync now` is the window's own sync. The text, progress and exit code are those of a run without a window. `vault check --fix` is refused by the window (exit 7: Settings → Vault → Rename all).
- **`shale status`** (CLI-026) says what the running Shale is doing: its version, its vault and its busy tasks, or that none runs.
- **`shale mcp`** (CLI-028 to CLI-030, ADR-0050): the commands as MCP tools for an AI tool, over standard input and output (no network port). Off until **Let AI tools use Shale (MCP)** in Settings → Vault is on. A tool that only reads runs at once; a tool that changes things (the exports, publish, import, sync, update install) is confirmed in the Shale window each time and refused when no window runs. The status bar shows "AI tool connected".
- **Query blocks**: a fenced block `shale-query` in a note shows the notes a query finds, as a list or a table, and follows the vault as it changes. Its lines are those of a board lane: `query:`, `sort:`, `show: list` or `table`, `columns:` (default `due, status, priority`) and `limit:` (1 to 200), or `board:` and `lane:` to show what a lane of a board shows; a body with none of these lines is one plain query. The result is only drawn, never written into the note, in the reading view, in the editor's Markdown preview and in a peek. The pointer resting on an entry (the hover delay of the link preview) or a click peeks the note and a double click opens it; in vim-style normal mode the block stays drawn, `j` and `k` move along the entries, Shift+K peeks, Enter opens and `i`, `a` or `o` edit the query. The PDF, Word, LaTeX and site exports write the notes the block finds at that moment as a list or a table (#664).
- **Find in a note** (Ctrl+F, macOS Cmd+F): a find bar between the toolbar and the text of the open note. All matches are shaded behind the text and the current one stands out, the bar counts them ("3 of 12"), and Enter, Shift+Enter, F3 and Shift+F3 (macOS Cmd+G, Cmd+Shift+G) walk through them with wrapping. Match case, whole word and regular expression are buttons next to the field; a match inside a fold opens it; Esc closes the bar and leaves the cursor on the match. Each pane has its own bar (#678).
- **Replace in a note** (Ctrl+H while the text box has the keyboard, macOS Cmd+Option+F): the find bar gets a second row with the field Replace and the buttons **Replace** (Enter in the field: this match, then on to the next) and **Replace all** (Ctrl+Enter: every match, in **one undo step**). A new button **In selection** keeps the search, the count and Replace all inside the selected lines. With the regular expression on, the replacement takes `$1`, `${name}`, `$&`, `$$`, `\n` and `\t`; otherwise it is literal text (#678).
- **A scope Editor in the keymap**: Ctrl+H is *Find and replace* while the text box has the keyboard and still puts the keyboard one place to the left everywhere else (file list, reading view, a note that cannot be edited). It is the one deliberate shadowing; the Keybindings tab shows it under both rows, and every other key clash is still reported (#678).

- **Find in the reading view** (Ctrl+F, F3, Shift+F3): the same bar searches what you see in the reading view, not the Markdown source: the text of a link but not its target, no `**` or `[[ ]]`. The matches are shaded in paragraphs, headings, lists, quotes, code and table cells, the count is "3 of 12" over the whole note, and the current match is scrolled to. Text and options carry over when you switch between editing and reading (#678).
- **The user guide has a note "Find and replace in a note"** with a picture of the bar, and README and `docs/FEATURES.md` describe find and replace (#678).
- **Reopen the last vault at start** is a setting (Settings → Vault, on by default). Off, Shale always starts on the start screen (#686).
- **Open user guide** is a button on the start screen, next to Open folder and the create buttons; it does what F1 does (#687).
- **Restore the user guide**: when you changed, added or deleted a file of your copy of the guide, F1 asks whether to **open my copy** (the default) or **restore the original**. Restoring never deletes: your copy is moved aside next to it as `userguide-<version>.edited-<date>` and the original is unpacked. Settings → Help has **Restore user guide…** for the same (#687).
- **Open user guide in…** (Settings → Help) unpacks the guide into an empty folder you choose and opens it there as one of your vaults (#687).
- **A catalogue of one-click LaTeX template sets** (#703): TU Darmstadt, Hochschule Hannover (thesis and slides, the faculty chosen by name), FH Hagenberg, DHBW Mannheim, kaobook, Universität Stuttgart (cover and dissertation), TU Dortmund, TU Dresden and the MIT thesis are entries of one data format (pinned commit, files to copy, TeX Live packages, document kinds, licence). The guided setup and Settings → LaTeX offer every entry like TU Darmstadt; the upstream files are fetched when you import and never shipped. **Install its TeX packages** on a set installs the packages its templates need into Shale's own TeX Live.
- **Typst as a PDF engine, built in**: the PDF export dialog of a note has a third engine, **Typst**, next to Built-in and LaTeX template. It makes the PDF inside Shale in a fraction of a second, with no TeX Live, from three templates (Thesis, Article, Slides). Citations, figures, tables, equations, lists, footnotes and callouts are carried over; abbreviations, the glossary, the built-in export's paper and fonts are not (the dialog says so). The release is about 40 MB larger for it (ADR-0053, TYP-001 to TYP-004, #705).
- **Kind fields with choices** (#706, #707): a field of a document kind can list the values its template accepts (`choices = [...]`); a default that is not one of them is refused when the kind is read.
- **New document from a template** (#707, TEX-071 to TEX-074): the menus of the file list have "New document from a template…". A dialog lists the kinds of every template set and makes a note with the fields of the kind in its properties (a dropdown for fields that list their values), `latex-template: <set>/<kind>` and the headings the kind expects; a set can ship its own `starters/<kind>.md` with the files next to it (a `refs.bib`).
- **The export dialog marks the kinds that fit the note** (#707, TEX-064): ★ made for this kind, ✓ fits, ○ made for another kind, ⚠ something is missing (the hover says what). The dialog opens on the kind the note was made for.
- **The built-in PDF book prints the lists of figures and tables** at the markers `<!-- shale: list-of-figures -->` and `<!-- shale: list-of-tables -->` of any note of the folder, with the floats of all chapters, each with its number (`Figure 2.1`, `Table A.1`) and its page; the heading is an entry of the contents and the bookmarks. The guide's note no longer lists this as a limit (#708).
- The thesis bar (#715, #656): a second row of buttons under the formatting toolbar with Insert citation (a picker of the keys of the bibliography), Insert reference (a picker of the labels), Label, the menus Insert (markers and the abbreviation and glossary blocks), Part and Captions, and Formula…, which opens the formula builder on the formula at the cursor or the table cell being edited. It is off by default and shown by the setting "Show thesis toolbar", by `bibliography:`, `thesis-part:`, `float-numbering:` or `latex-template:` in a note, or for one tab with the ⋯ menu entry "Thesis tools". Each button is an action with no default key.
- The formula builder (#716, #656): the **Formula…** button of the thesis bar now opens a real builder. A TeX field with a large live preview (the editor's own typesetting, and the reason when a formula cannot be typeset), an inline/display toggle, palettes in tabs (relations, operators, arrows, Greek, other) whose tiles are drawn by the engine and that list only what Shale can render, and structure buttons (fraction, roots, scripts, sum, integral, limit, brackets, matrices, cases, accents, `\text`, `\mathbb`, `\mathbf`, `\mathcal`) that leave `□` placeholders: the first is selected, Tab and Shift+Tab walk through them. It opens on the formula at the cursor, on the embed of a formula SVG, or empty with the selection as TeX. **Insert as LaTeX** writes `$…$` or `$$…$$` and is always allowed (with a warning when Shale cannot render the formula); **Insert as SVG**, offered only for a formula Shale can render, writes the picture file and its embed, or rewrites the file in place when opened on one. One insert is one undo step; a failed write changes nothing. The guide has a note "Formulas and the formula builder".
- Formula SVGs: a formula written as a vector picture file that holds its TeX (`z_media/YYYY/MM/YYMMDD_<note> formula <N>.svg`, glyph outlines as paths, a light ink in dark mode, the same TeX gives the same bytes). `![[…svg]]` of one is shown in Shale as the math of its TeX, never as the picture: in the editor's preview, the reading view, table cells and the outline, in a line on the baseline and alone on its line centred. The PDF draws it as vector glyphs, the LaTeX export writes `\(…\)` and `\[…\]`, the Word export hands pandoc the math (Word math), and the published site copies the picture and sets it on the baseline (#717).
- A right-click menu on a formula (#718, #656): on a `$…$`, a `$$…$$` and the embed of a formula SVG, in the editor's preview, the reading view and table cells, **Copy as text** puts the TeX with its delimiters on the clipboard, **Copy as image** a PNG of the formula at four times the 16 px size (black ink; a white background in a dark theme, transparent in a light one; greyed out with the reason for a formula that cannot be typeset) and **Edit formula…** opens the formula builder on it (from the reading view the note goes to its editor first). A right click elsewhere in the text opens nothing new.
- The formula builder says where a formula SVG is used (#719, #656): opened on one (from its embed or from a search hit), it shows "3 uses in 2 notes" (every embed counts) or "Not used yet". The line opens the board's peek over the dialog on the first use, scrolled to the embed with the embed selected; **Previous** and **Next** go through all uses in the order of the notes and of their text, wrapping, and the frame says "Use 2 of 5". Esc closes the peek and leaves the builder as it was. The guide note "Formulas and the formula builder" has a section "Used in".
- The search over everything (the sidebar search and the picker) finds the TeX inside formula SVGs: `\alpha` or `x^2` lists the file under Notes with its TeX (the found text marked) and under it the notes that embed it, each at the line of the embed; a formula file that no note embeds is listed too. The count buttons count these rows. The search reads the TeX from the vault's index, made by the scan (a file is read once per change, also when another program writes, moves or removes it), and an SVG that is no formula SVG is not searched inside (#720).
- **Callouts, groundwork** (#730): Shale reads the syntax of Obsidian's callouts (`> [!info]- Title` with 13 types and their aliases, a fold mark and nesting), derives a colour for each type from every theme (checked for contrast) and has its own icon for each. Nothing draws them yet: the reading view, the editor and the exports follow in the next steps of #730, until then a callout still shows as a quote.
- **Your own callout types** (phase 7 of #730): a vault can define callout types of its own in **Settings → Vault → Callout types**: a name, a colour, the shape of a built-in type and aliases, stored as `callout_types` in the vault's `.shale/settings.json`. The reading view and the editor draw `> [!idea]` like a built-in type (bar, tint, icon, title; no title shows the name with a capital) and fold it by its mark. The colour is moved in every theme until it reads, so any colour works. A built-in word always wins (a name that is one is refused, an alias that is one is dropped), and a row with a bad colour, an unknown shape or a repeated name is skipped with the reason under it. The exports follow with their callouts.
- **Callouts in the editor** (phase 3 of #730): the lines of a callout have the bar and the tint of its type, the title is bold in the colour of the type with the type's icon, and the `[!type]` marker hides while the cursor is outside the title line (put the cursor there and it shows as written). A callout with a fold mark (`-` or `+`) has a chevron at the start of its title line: a click flips the mark in the note, one character as one undo step like typing, and hides or shows the body. A folded body is one dimmed `…` line under the title; a click on it opens the callout. The arrow keys jump over a folded body, so nothing can be typed into it; a selection across it takes its hidden lines along, and copy and cut include them; Select all leaves it folded. Find and vim-lite's `:` + a line number open a folded callout that holds the match or the line, which writes `+`, and so does a jump of the cursor into it (an outline or footnote link). A callout with no mark has no chevron and never hides lines.
- **Callouts in the built-in PDF, the site and Word** (phase 4 of #730): a callout is a box with a bar and a tint in the colour of its type, its title in bold (the PDF and the site with the icon) and its body laid out as any text, with callouts inside callouts. The PDF and Word use one light print palette that is the same in every theme; a folded callout is printed open. On the site a callout is the HTML of Obsidian Publish (`callout`, `data-callout`, `callout-title`, `callout-content`), one with a fold mark a `<details>`, and the default stylesheet colours every type in a light and a dark scheme.
- **The guide's note on callouts** (phase 6 of #730): a new note, **Callouts**, in the user guide, which is itself a demo: the syntax (`> [!type] Title`, the fold marks `-` and `+`, nesting, a title-only callout), all 13 types with their aliases as live callouts, the default titles in the language of the note, folding in the reading view and the editor (and that folding changes the file by one character, unlike Obsidian), read-only notes (they fold in the view only) and what the exports do, with two pictures (the reading view and the editor). It is linked from Start here, Editor, Reading view and the Glossary.
- **Callouts in the LaTeX export** (phase 5 of #730): a callout is a box (`tcolorbox`) in the colours of its type, one light print palette in every theme, with the type's icon drawn as a TikZ path and the title in bold, its body as any text, a nested callout as a box in the box; a folded callout is printed open. Every set gets the 13 box styles in its preamble.
- **Callouts in the reading view** (phase 2 of #730): a quote that starts with `> [!note]` (Obsidian's syntax, 13 types and their aliases) is drawn as one box with a bar and tint in the colour of its type, the type's icon and the bold title (without one, the name of the type in the language of the note), and its body as note text, also with callouts inside callouts. `> [!tip]- Title` starts folded and `+` starts open: a click on the title (or Enter and Space with the focus on it) folds or unfolds it, and the chevron at the right shows the state. **Folding changes the file**: Shale writes the other mark (`-` or `+`) into the note, one character, as one undo step, saved like any edit. A callout with no mark cannot fold. A note that cannot be written (it could not be read, or it has an open conflict copy) still folds in the view and says that the mark was not saved. A task in a callout can be checked in the reading view.
- The right-click menu on a formula (Copy as text, Copy as image, Edit formula…) now also opens on a formula in a table cell that is being edited in the grid (found by the character under the pointer; Edit formula… writes into the cell) and on a formula drawn in a heading of the outline panel (Edit formula… opens the builder on it in its heading line; a left click still jumps to the heading) (#731).
- **Comments `%%…%%` are hidden** (#735): as in Obsidian, `%%inline%%` and a `%%` block over several lines are not shown in the reading view, are dimmed in the editor and are **left out of every export**: the built-in PDF, LaTeX, Word, the Hugo site and a book (all chapters), so a private remark can no longer be published by mistake. Code (a span or a fence) and a `%%` that is not closed stay as text, a link in a comment is no link, and every line keeps its number. All exports read the note through one shared pass first.
- **Block IDs and block links** (#736, as in Obsidian): `^id` at the end of a paragraph or list item, or on a line of its own after a table or quote, names a block. `[[Note#^id]]` and `[[#^id]]` open the note at that block, link completion after `#^` lists the IDs of the note, the marker is dimmed in the editor, hidden in the reading view and left out of every export, and a rename keeps it in the links.
- **Embedded notes in the reading view** (#737, as in Obsidian): `![[Note]]`, `![[Note#Heading]]` and `![[Note#^id]]` alone on a line show the whole note, a section or a block, rendered, in a frame with a link to the source. A note that embeds itself, nesting beyond three levels and a missing target show a short message. Exports do not expand embedded notes yet.
- **Aliases**: `aliases:` (a list or one value; `alias:` too) in a note's properties gives it other names, as in Obsidian. `[[Alias]]` finds the note (a note with that name wins over an alias; two notes with one alias are tied like two notes of one name, and the tooltip says so), the `[[` suggestions list `Alias → Note` and write `[[Note|Alias]]`, and the unlinked mentions find aliases in plain text. A rename keeps such links working (#739).
- **HTML comments** (#740): `<!-- … -->` is hidden in the reading view, dimmed in the editor and left out of every export, like `%%` comments. Shale's own markers (`<!-- shale: … -->`) are not touched.
- **`<details>` blocks**: `<details><summary>Title</summary> … </details>` is a collapsible block in the reading view (a chevron and the bold title; `open` starts it open). The editor preview hides its tags, and every export prints it open with the title as a bold line (EDIT-188, #740).
- **Backslash escapes** (#740): `\*`, `\#`, `1\.` and every other backslash before punctuation show the character, not the backslash, in the reading view, the PDF and the editor preview.
- **`<img>` and `<iframe>`** (#740): `<img src="pic.png" alt="…" width="300">` shows the picture of the vault like an embed; `<iframe src="https://…">` is a link to its address.
- **`<kbd>`** (#740): `<kbd>Ctrl</kbd>` is drawn as a key, in code style, in the editor preview, the reading view and the PDF.
- **Images from the web** (#741): an image written `![alt](https://…)` alone on a line shows in the editor preview and the reading view. By default a box says where it comes from and a click loads that one image; **Settings → Editor → Load images from the web** loads them all. The pictures go in the picture cache of Data usage, fetched with the system curl. The exports keep the link.
- **Typed properties, phase 1** (#742): the card of the reading view shows a checkbox property (`done: true`) as a box, ticked or not. Shale reads the types of Obsidian's `.obsidian/types.json`, and a value that does not fit its type stays text. A property written by Shale (`priority`, `created`, `modified`, a board's keys) now keeps the spelling of its key and a comment after its value, and takes its whole block of lines.
- **Typed properties, phase 2** (#742): the card of the reading view has an **Edit** button. It turns each row into its widget (a box for a checkbox, a field for a number or a text, chips with a ✕ and an add field for a list), and a change is written into the note: only the lines of that property change, as one undo step, saved like typing, and `modified:` is set like for any edit of the note. A note that cannot be written says that the property was not saved.
- **Typed properties, phase 3** (#742): in the edited card a date has an ISO field and a month picker (the calendar's, with your week start), and a date and time has a time field as well. What is written is always `2026-11-12` or `2026-11-12T14:30`; a day that does not exist is not written, and a date written another way stays text and is left alone.
- **Typed properties** (#742, phase 4, closes the issue): the edited properties card has a type button on each row (the six types of Obsidian; your choice is kept in the vault's `.shale/settings.json` as `property_types`, and Obsidian's `.obsidian/types.json` is read but never written, and wins for a name it types), a **⋯** menu with **Delete property**, and **Add property** at its end with a name field that completes from the property names your notes use. The folded card of the editor (Settings → Appearance → Properties in the editor: Card) has the same **Edit** button and widgets, and a change there edits the note as one undo step. A card edit sets `modified:` like any edit of the note.
- **Small Obsidian syntax gaps** (#743): a task may hold a custom mark (`- [?]`, `- [!]`, `- [-]`, also `/` and `>`): it is an open task, and a tick writes `x`. A footnote continues on lines indented by 2 spaces (it needed 4). `[[Note#A#B]]` finds the heading B inside the section A. `![[pic.png|300x200]]` draws exactly that size. `![[doc.pdf#page=3&height=400]]` shows page 3, at most 400 points high, in the editor, the reading view and the PDF export. Inline footnotes `^[text]`, `obsidian://` links and the MathJax-only commands stay open in #743.
- **A query block can show a lane of a board** (#744, phase 0): `board:` and `lane:` lines take the query and the sort of a lane, as #664 built them; the spec row QUERY-050 is checked off.
- **More terms in the query language** (#744): `[property]` (the note has it), `[property:null]` (it has it with no value), comparisons (`n:>5`, `due`-style dates, text order), `line:(a b)`, `block:(a b)`, `section:(a b)`, `task:x`, `task-todo:x`, `task-done:x`, regular expressions `/…/` (also after `path:`, `file:` and in `[prop:/…/]`) and `match-case:` / `ignore-case:`. They work in the search, the picker, boards and query blocks.
- **Obsidian's `query` blocks are drawn**: a fenced block `query` holds an Obsidian search; Shale translates it, lists the notes it finds in the frame of a query block and says what it searched for. The matching lines under each note are not drawn yet.
- **Matching lines under each note in `query` blocks** (#744): like Obsidian, a `query` block lists the lines that match under each note; the arrow in front of the title folds them away. The PDF export lists them too.
- **Obsidian bases, read-only** (#744, QUERY-044 to QUERY-046): a `.base` file opens in a tab as a table of its views, with a switcher for the views; `![[x.base]]`, `![[x.base#View]]` and a fenced `base` block draw a view in a note (reading view, editor preview, and the PDF, Word, LaTeX and site exports as a table). Filters, display names, columns, sort and limit are read; a filter that cannot be said as a search (a date against `today()`, a function) makes that view say which filter it is, and formulas, cards and groups follow. Shale never writes a `.base` file.
- **Bases: cards, formulas, groups and summaries** (#744, QUERY-047, QUERY-048): a `cards` view draws a card per note with its title, the properties of the view and a cover image (a picture of the vault, or from the web as "Load images from the web" says: off, a box to click). Formulas and every filter that a search cannot say are run by a small evaluator of Obsidian's expression language (text, number, date, list, file and link functions, `date + "1M"`), so those views are drawn now; an unknown function or a failing formula is a muted "error" cell with the reason on hover. `groupBy` and `groupOrder` draw group headings, and `summaries` (`Sum`, `Average`, `Earliest`, … and the custom ones of the base) a Summary row. A `list` or `map` view still says it is not supported.
- **Canvases show more, bases follow renames** (#744, EDIT-184, EDIT-185): a file card of an Obsidian canvas shows the note's title and its first lines (or the section it names), a picture card shows the picture, and cards are drawn in the order of the file. Renaming or moving a `.base` file rewrites the `![[x.base]]` embeds and links in your notes, and the base lists them among its backlinks. A canvas is still never written: a rename names the canvases that keep the old name.
- **Open in file browser** in the right-click menu of the file list: shows a folder, note, drawing or other file (or the vault, from the empty space) in the system's file manager, with the file selected where the system allows it (Finder, Explorer, and Linux file managers with the `FileManager1` service; otherwise the folder opens). A failure shows a message with the reason (#746).
- **A book inside a book is left out of the bigger one**: a subfolder whose folder note has `bibliography:`, `thesis-part:` or `latex-template:` is a book of its own. Exporting the folder around it (the user guide, a handbook) leaves it out, greyed in the dialog's reading order, so the thesis sample is no longer in the guide's PDF. The box **Include the books of their own as parts** prints it as a part with its own front matter, appendix and bibliography. `export: false` on a folder note keeps its meaning (#748).
- **The only `.bib` file of a folder is the bibliography** when nothing names one; the export dialog says which file it picked (#748).
- **A link to a note previews on hover**: rest the pointer on a link to a note, in a note or on the mark of a link in a drawing, and the preview of Shift+K opens after one second (Settings → Editor → "Preview a link on hover"; 0 turns it off). It closes when the pointer leaves, on Esc or on a click elsewhere; a click inside it keeps it open (EDIT-168, CFG-086, #753).
- **Start Shale when I log in** (Settings → Vault, off by default; CFG-090, #754): turns on an entry the system reads at login (an XDG autostart file on Linux, a LaunchAgent on macOS, the `Run` key on Windows), so Shale is running for the command line and the web clipper. The checkbox shows what the system has. Not available in Flatpak yet.
- **`--instance start`** (CLI-011, #754): the command opens the window when none runs, waits for it and goes on. The default `auto` still never starts a window, so cron and ssh never open a GUI. On Windows the window breaks away from the console's job, so it stays when the console is closed.
- **Block IDs from link completion, and block links in the exports** (#756): after `[[Note#^` the list also offers the paragraphs and list items without an ID; picking one writes a new `^id` at the end of that block (in the note you are editing as one undo step with the link, in another note through the normal save) and completes the link. A `[[Note#^id]]` link now goes to its block in the LaTeX export, the PDF of a book and the site (an anchor in the page).
- **Groundwork of the Matrix client** (#758, epic #764): a cargo feature `matrix` (on in the release builds, off in a dev build) with `matrix-sdk`, its encryption and SQLite stores, and the one background thread where all async code of Shale runs, with channels to the window like the background jobs. `shale matrix-versions <server>` asks a Matrix server which protocol versions it speaks. The Chat view itself follows.
- **Settings → Matrix: sign in, sign out, forget locally** (#759, CHAT-151). Type a user ID (`@you:example.org`) or a server and press **Sign in**: the browser opens for the login, Settings shows how far it is (with the address as a link when the browser did not open) and **Cancel**; problems are written out. Under **Advanced**: the older single sign-on, and the demo account. Accounts come back at the next start; **Sign out** (ends the device on the server), **Forget locally**, and **Sign in again** for a session the server ended. A build without the `matrix` feature still offers only the demo account.

- **Matrix sign-in, session and sign-out (the backend; the Settings button follows)** (#759, epic #764, ADR-0045). In a build with the `matrix` feature, Shale can sign in to a Matrix account with the browser: OAuth 2.0 through the server's account service (Matrix Authentication Service), which Shale registers with once and remembers, or the older single sign-on of the homeserver when it has no account service. A password is never typed into Shale. The session is kept in the system keyring (the tokens and the passphrase of the encrypted local store) and in an encrypted store in Shale's data folder, comes back at the next start without the browser, renews its tokens itself, and "Sign out" ends the device on the server and removes everything here ("Forget locally" removes it here only, for a server that is gone). Several accounts can be signed in. `shale matrix-signin`, `shale matrix-signout` and `shale matrix-whoami` do the same from the command line, handy for trying a server by hand. Nothing is written to a server except what signing in and out needs (phase 1 of the client is read-only).
- **Verify this device, the recovery key and clear "unable to decrypt" messages** (#760): in **Settings → Matrix** and above a room, Shale says whether the device is verified and whether the key backup is on. **Use another device** compares seven pictures with another device of the account (a request from another device pops up to accept); **Enter recovery key or passphrase** unlocks the key backup with a masked field (the key is used once, never stored) and the older messages turn into text by themselves. Messages that cannot be read say why, with a button where something helps. The room list shows the beginning of each room's last message. Nothing is created or reset on the server.
- **Chat: read Matrix rooms (first part, read-only)**: a **Chat** view with a tab per room, a sidebar pane with accounts, spaces, direct messages and rooms (with unread counts), and a timeline with day dividers, replies, edits, deleted messages, reactions, emotes, notices, "unable to decrypt" with the reason, and threads that open beside the room. Pictures and files are fetched from the source on demand, kept in memory only (a bounded cache, nothing decrypted is written to disk) and shown lazily; a file is saved where you choose with **Save to…**. **Settings → Matrix** lists the accounts and can add a made-up demo account that talks to no server. The Chat icon joins the ribbon with the first account (#761).
- **Chat: the real Matrix source, read-only (in a build with the `matrix` feature)**: the rooms of a signed-in account come from the server by sync (the sliding sync of the Matrix SDK): spaces with their rooms, direct messages, unread counts, encrypted rooms; opening a room or a thread shows its timeline with replies, edits, deleted messages, reactions, pictures and files, older messages load as you scroll back, and a picture or file is fetched and decrypted by the SDK. A message that cannot be read says why (sent before this device was added, the sender's device is not verified, …). Nothing you did is sent: no messages, reactions, read receipts or typing notices (what the sync itself sends is what end-to-end encryption needs: device keys and key requests) (CHAT-150, #761).
- **Matrix chats can be saved into the vault, and a room can be archived automatically** (#762): in a room, right-click a message for **Save to vault**, **Save thread to vault** and **Save … to vault** (a file), or select a range (**Select from here** / **Select up to here**, or Shift-click) and use **Save to vault** in the bar. Messages become notes (`type: chat-messages`, `chat-thread`) with the network, account, room, event ids and senders in the front matter, files in `z_media/`, replies quoted and linked, reactions summarized, edits as their latest text, deleted and unreadable messages as a plain placeholder. A message is written once: saving it again, or a range that overlaps, adds only what is new. The room's **⋯** menu has **Archive this room automatically**: one note per room and month (`Chat/<account>/<room>/YYYY-MM.md`), appended as messages arrive, with edits, deletions and reactions changing the message where it is. Nothing is written before you type the same consent that mail asks for (once per account, Settings → Matrix, where it can be withdrawn); the folder is set there too. Saved messages are found by the normal search (`type:chat-messages`, `network:matrix`, …), and **Search messages** in a room's menu searches what the window has loaded, in memory only.
- **A guide page for the Matrix client, "Matrix at Northfield University" (a made-up university)** (#763): the first run step by step (sign in through the browser, verify the device, the recovery key, reading the past history, archiving a room, signing out, and never to reset keys in Element), plus a short section on other Matrix servers (OAuth and older single sign-on servers, read-only). The README and the feature list describe the Matrix client in one place and name the cargo feature `matrix` for building from source.
- **Books of their own inside a book, three loose ends** (#773): in the built-in PDF a label or a citation key of an included book links to that book's own place, also when another book has the same one. The LaTeX export has the same box **Include the books of their own as parts**: the nested book is a part with its own bibliography (a biblatex `refsection` with its own `.bib` files), its own labels, its front matter without a number and its appendix lettered inside the part. The property `print-include-books: true` on the enclosing book's folder note starts the box on, and the editor and the reading view then show the notes of such a part with the numbers that export prints (`2.1`, `A`).
- **Aliases, follow-ups**: a link written with an alias (`[[Roadmap]]`) shows the alias as its text in the site, the PDF and the Word file, not the note's title (`[[Note|Text]]` keeps its text). `aliases: a, b` written as one plain line is two aliases, as in Obsidian (#774).
- The chat messages a window has loaded are a fourth source of the sidebar search and the picker (Ctrl+Shift+F, Space f g), next to Notes, Mail and Posts: a **Chat** group with its count button, the prefix `c:` (a new letter in Settings → Search, `search.prefix_chat`), `chat` among the default sources, and the fields `from:` (the sender) and `in:` (the room). A hit opens the room. The messages are searched in memory only, nothing of the chat is indexed on disk (#775).
- **Inline footnotes** (#777): a footnote written in place as `^[text]`, as in Obsidian, needs no definition. It is numbered together with the `[^1]` footnotes in the order they appear, and shows in the editor preview (the text raised and small), in the reading view (its number, with the text as a tooltip), and in the PDF, LaTeX, site and Word export as a real footnote.
- **More math** (#779): the environments `align`, `align*`, `gather`, `equation`, `split` and `multline` are drawn like `aligned`, `\nonumber` and `\notag` are accepted, and `\tag{1}` puts a label at the end of the formula. The LaTeX export writes them in a form that works inside a formula.
- **A math report for developers** (#779): in a build with the `bench` feature, `shale --math-report <vault>` lists the TeX commands of a vault's formulas that the math does not draw yet, most used first.
- **The site shows the height of an embed and the page of a PDF**: `![[pic.png|300x200]]` and a video with a width and a height are shown exactly that size, and `![[paper.pdf#page=3]]` opens at page 3 (`#height=400` sets its height) on the published site, as in the editor and the PDF export (#780).
- **Custom task marks keep their mark**: ticking `- [?] ask` writes `- [?] ask ✅ 2026-11-26` (the stamp of the Tasks plugin) and unticking takes the stamp away; before, a tick wrote `x` and the mark was lost. A task is done with `x` or with the stamp. In the task list `[-]` is a cancelled task (listed and counted with the done ones) and `[/]` is a task in progress (open, with a ◐); other marks are open (#780).
- **A chat search hit opens the room scrolled to the message**: a hit of the picker, the sidebar search or a room's own "Search messages" shows the message and marks it for a moment; a message further back is loaded first (at most 20 pages, else a notice says it is not loaded), and a reply in a thread opens the thread (#782).
- **An image carousel button, the callout types after `[!`, and a `!` menu**: the toolbar has a button that inserts a carousel callout with an empty embed. In a quote, `[!` lists the callout types (the built-in ones with their aliases, the carousel and your own types) instead of the file picker. A `!` at the start of a line opens a small menu of insert actions (carousel, callout, embed); it never opens for the `!` at the end of a sentence (EDIT-169, EDIT-170, #785).
- **A setting for the longest properties card**: Settings → Appearance → *Longest properties card (lines)* (3 to 40, 8 by default) sets how high the card of a note's properties can be. A taller card is clipped in the editor, where its marker shows all of it, and scrolls in the reading view, so a long list of attendees or tags stays readable (CFG-088, EDIT-084, #789).
- **Import dialog for saved web pages**: a page saved with "Save to Shale with Import dialog", or with "Save to vault" while the vault's **Show the Import dialog** setting is on, opens the Import dialog to change the folder, the tags and the file name; Cancel discards the page with a notice. The first page for a vault asks once which default you want, and Settings → Import shows the choice of the open clip vault (CLIP-009, CLIP-071, CLIP-073, #792).
- **Images from the web in the exports**: the PDF and LaTeX export dialogs, the Word export dialog and Settings → Publishing have a box **Include images from the web** (off by default, independent of the editor setting). Ticked, the export downloads the images of the note and puts them in; one that cannot be had stays a link with its alt text and is named in the warnings (EDIT-186, #793).
- **A link to a note previews on hover in the reading view too**: rest the pointer on a link to a note in the reading view (in a paragraph, a list, a quote or a table cell) and the preview opens after the delay of Settings → Editor → "Preview a link on hover", as in the editor; it closes when the pointer leaves, on Esc or on a click elsewhere, and a click inside it keeps it open (EDIT-168, #794).
- **An SSH port field in the sync wizard**: the SSH sign-in step has a port, prefilled with 22 or with the port of a typed `ssh://` address. A Forgejo or Gitea server given by its web address (`http://host:3000`) can now use SSH on another port; the host question, the scan and the remote use it (SYNC-085, #795).
- **A Matrix room that is archived automatically now saves its attachments too** (#796): pictures and files go into `z_media/` in the background and are linked in their message's note, in place, once per file (a restart or re-sync never fetches one twice). Settings → Matrix → Saving chats into the vault has **Also save attachments of automatically archived rooms** (on by default; the consent of the account still gates everything) and **Largest file saved by itself** (250 MB by default); a larger file, or one of unknown size, stays "not saved" and can still be saved by hand. At most two files are on their way at once, so the window and the sync never wait; the room's header and Settings → Matrix show how many files wait and which failed, with **Retry**.
- **Chat respects each room's notification settings** (Matrix): Shale reads the mode of every room from your account (all messages, mentions and keywords only, muted; it never changes it) and keeps it current. A muted room has no unread count and a crossed-out speaker, a mentions-only room counts only the messages that name you, a message that names you shows as `@1` in the warning colour, and the counts of spaces, direct messages, other rooms and the account follow the same rules. A new message of an open room is announced by the notification center (the bell, the banner, the system notification), unless the room is muted or set to mentions only and the message does not name you; it shows the room and the sender, never the message, and a click opens the room scrolled to the message. The setting is Settings → Notifications → Chat messages (#797, #805).
- **A notification center**: the bell at the right of the status bar counts what happened, a banner in the bottom right corner shows a new notification for 8 seconds, and a click on the bell lists the recent ones (newest first, unread in bold; **Mark all read**, **Clear**). A click on a banner or an entry opens its item in the open tab of that view, else in a new tab. Ctrl+Shift+N opens the newest unread notification, Ctrl+Shift+X the next one, Ctrl+Shift+R dismisses all. The list is kept on this computer only, never in a vault, and a notification names where something happened, never what a message says. **Settings -> Notifications** switches each source on or off and sets its quiet time ("at most every N minutes", items held in it become one notification per place). The first source is **tasks due**: when a vault is opened and when the day changes, the open tasks due today or earlier are notified once a day. The second is **calendar reminders**: every occurrence with a reminder notifies at its start minus the reminder (the event's title and the calendar's name), also with the Calendar view closed and also for one that came due less than 10 minutes before Shale started; a click opens that occurrence. (#798, ADR-0046).
- **Feed notifications**: the third source. With **Settings -> Notifications -> Feeds** on (the default, at most once an hour), each Mastodon or Bluesky account's Notifications feed is checked in the background every "Look for new posts" minutes, also without a Feeds tab, and each new mention, reply, boost, like or follow is one notification with the person's name and what they did, never the post's text; what the feed held when Shale first looked is not announced. New posts waiting in a feed that is open in a tab make one "3 new posts" notification of that feed. A click opens the post (or the feed's tab for several posts and for a follow) (#798, NOTIF-101 to NOTIF-104, NOTIF-044).
- **Mail notifications**: the fourth source. An unread message that a sync or the watch of a folder stores in a chosen folder (the Inbox of each account, or the folders ticked **Notify** in the account dialog) is notified with its folder, account, sender and subject (no subject for an encrypted mail, never the body), also without the Mail tab; mail that was there at the start is not announced, and several mails in the 15 minute quiet time become one notification that opens the folder (#798).
- **A focus timer** (pomodoro and other cycles of work and breaks) in the right sidebar: pick a preset (25/5, 50/10, 10 minutes with a break of 30 seconds, or your own), press Start (Ctrl+Shift+P; Ctrl+Shift+S skips a phase), and the phases run one after the other. While it runs the status bar shows "Focus 24:10 · Write"; the timer keeps its time over a restart. At the end of a phase a sound plays (a chime of Shale's, an audio file of yours, or none), and a phase can dim the window with a break overlay that shows the time left, a picture of yours and a Skip break button (Esc too) while autosave and your typing carry on. Settings → Focus timer edits the presets: any number of phases of any length down to seconds, with the sound, overlay and picture of each, chosen with the file picker (#799).

- **The focus timer tells you when a phase ends**: the end of a phase is a notification of the notification center (source "Focus timer", on by default, switched off in Settings → Notifications): "Focus ended — next: Break", or "‹preset› done" when a preset with a number of rounds is through. A click shows the timer; a skip makes no notification (#799).
- **Chat is a source of the notification center** (Matrix): a new message of an open room that its notification setting lets through appears in the bell, the banner and the system notification with the room and the sender only, never the message. Several messages of one room within the quiet time become one notification, and a click opens the room, scrolled to the message. Settings → Notifications → Chat messages has the on/off box, the quiet time (5 minutes at first) and the sound (#805).
- **System notifications**: a notification now also shows as a desktop notification of your system (freedesktop on Linux, a toast on Windows; macOS follows) while Shale's window is in the background; a click on it brings Shale forward and opens the item like a click on the banner. It shows only the source, the place, the sender and the title, never message text, makes no sound of its own, and do not disturb holds it too. Choose "Off", "When Shale is in the background" or "Always" in **Settings -> Notifications -> System notifications**. Without a notification service Shale says so once in its log and keeps the in-app banner. The Windows part is not yet tried on a real system and macOS has none yet (#806, #811, NOTIF-151 to NOTIF-160).
- **Notification sounds and do not disturb**: each notification source except the focus timer (which keeps its own phase sounds) can play the chime or an audio file of yours when its notification is shown, with its own volume (**Settings -> Notifications -> Sounds**; only calendar reminders chime by default, never more than one sound in 3 seconds). **Do not disturb** lists notifications in the bell without a banner and without a sound, and puts a small mark on the bell: switch it on in the bell's list or with Ctrl+Shift+A, or set a daily time window (for example 22:00 to 07:00, which may cross midnight) in Settings; calendar reminders can break through (#807, NOTIF-121 to NOTIF-142).
- **`shale export pdf --engine builtin|latex|typst`** (CLI-037, #814): the engine choice of the PDF export dialog on the command line, with `--template` for the template (`set/kind` of the vault's LaTeX template sets, or `thesis`, `pub`, `beamer` of Typst). Typst takes a note only; a folder with it is a usage error, and a build without Typst says so (exit 1). The completion scripts offer the engines.
- **Typst export: abbreviations, the glossary and callout colours**: `@abbr:key` and `@gls:key` are written out (the long form with the short one in brackets at the first use), the markers `list-of-abbreviations` and `list-of-glossary` print the lists, and a callout has the print colours of its type, as in the LaTeX export (TYP-006, TYP-007, #815).
- **Typst export: more formulas**: matrices, `cases`, `align`, `aligned`, `gather` and `split` environments and `\tag` are translated to Typst math instead of being left as a warning (TYP-001, #815).
- **Typst export: your fonts, and a smaller program**: the Typst export follows the fonts of the export dialog, the note and the vault (`print-font`, `print-font-sans`, `print-font-mono`) like the built-in export, with real bold and italic faces. Typst no longer carries its own 17 fonts: the program is about 8 MB smaller (136.5 to 130.1 MB in the release build together with other changes) (TYP-008, ADR-0040, #815).
- **A Typst Universe template: the HsH thesis**: the Typst template list offers **HsH thesis (Typst)** (the package modern-hsh-thesis of Typst Universe). It is downloaded, with the three packages it imports, only when you press **Install**; every archive is checked against its pinned checksum, a package with a plugin is refused, and what was downloaded is listed as **Typst templates** in Data usage (TYP-009 to TYP-012, USE-028, #815, #703).
- **Typst book export: fonts and glossary**: a folder exported as a book through Typst now uses the export fonts (the folder note's, as in the other engines) and prints one list of abbreviations and one glossary for all its notes (TYP-007, TYP-008, #815).
- **Typst for a folder as a book** (TYP-005, #815): the export dialog of a folder offers **Typst** with the templates Thesis and Article, and `shale export pdf <folder> --engine typst` makes the same book. The chapters come in the reading order with the folder note's text first, a subfolder is a part, front matter has roman page numbers and an appendix letters, embedded notes are written out, images from the web follow the box, labels work across the chapters, and a book of its own is a part with labels of its own. All books share one bibliography at the end (Typst has one), and a link to another note prints its text.
- **Pictures from the web in a Typst export**: with the box **Include images from the web**, a picture that was fetched is printed in the Typst PDF of a note too (it stayed a link before).
- **Search one Matrix room's history** (#819): a room's **⋯** menu has **Search this room's history** (**Ctrl+F** while a room is shown). It searches the room's loaded messages and the notes the archive made of it (found by their `room-id`), newest first, and a click opens the room at the message or the note on the message. In the search of everything `in:<room>` now also limits **notes** to the chat notes of a room whose name has the text (or whose `room-id` it is), next to `room:` and `room-id:` as for any front matter field.
- **Data usage shows the Matrix data** (builds with Matrix support): each account's encrypted local store as a line outside the vault (**Matrix store of @you:server**), the notes the chat archive wrote together with the `z_media/` files they link as **Chat archive: notes and the files they link** (also counted in the vault's lines), and a **Matrix media cache** row per account under the caches with a **Clear** button that empties the Matrix client's cache of pictures and files only: the keys, the rooms, the messages and the sign-in stay (#820).
- **Copy link to message** in the right-click menu of a Matrix message (#825): it copies `[[Development 2026-11-27#^m-…]]`, the name of the note that holds the message and its block id, to paste into a note. A message that is not saved yet offers **Save to vault and copy link** (the consent of the account still comes first). The link opens the day's note; it will jump to the message once block links are supported.
- The Matrix chat archive stays in sync (#827): edits and deletions of any archived message reach its note whatever its age and whether or not the room is open, messages that could not be decrypted get their text when the keys arrive (recovery key, key backup), and edits made while Shale was closed are found at the start. Rewrites go through the normal save, so the file history keeps earlier versions.
- **A deleted Matrix message is removed everywhere Shale keeps it** ("sometimes passwords are shared"): its note says *Message deleted*, its saved picture or file in `z_media/` is deleted, the undo steps of the note are dropped, the copies in `.trash/` and the clipboard lose the text, and the older versions in the file history and in git commits that never left the computer are rewritten without it (a batch at most once an hour, or **Purge now**). Chat notes and the files they link wait **24 hours** (Settings → Matrix → Deleted messages, 0 = off) before the file history or a git sync commits them, so most deletions never reach any history. The git history that other devices and the server already have is purged only if you turn on **Also purge deleted chat messages from the synced history** by typing a sentence, and then only after you say yes to each run: it is rewritten and pushed with a force push that waits for the server to be unchanged; an interrupted rewrite is rolled back by the next sync; other Shale devices rewrite their copy in their next sync and keep what they had not synced. What no purge can reach (the server's own copies, clones, offline devices, Syncthing and Nextcloud versions, backups, published sites, other chat clients, the Matrix server) is listed in the settings and the guide (#828, ADR-0047).
- **Word round trip: lettered and roman lists and restarted numbering stay** (#508, IMP-077, DOCX-024): the Word import writes a list that Word numbers `a. b. c.`, `A.`, `i.` or `I.` as a numbered list with a comment line `<!-- list: lower-alpha -->` above it (a comment: hidden in the reading view, dimmed in the editor), and the Word export turns the line back into Word's letters or roman numerals; a list that starts at another number or restarts after another list keeps its start.
- **Four more languages and a date for a LaTeX template set** (#733, TEX-109): the `language` of a set's `settings.toml` (and the details step of the guided setup) can be French, Spanish, Italian or Dutch besides German and English (babel `french`, `spanish`, `italian`, `dutch`), and a new `date` setting fills a template's `date` field when the note gives none. The details step already asked for an accent colour only for a set whose templates use one (the KOMA-Script thesis set has none); a test now pins that.
- **Mermaid diagrams, part 1: the reading view** (#738, MERM-001 to MERM-009 and MERM-017 to MERM-024, ADR-0057): a fenced `mermaid` block is drawn as a flowchart (with subgraphs, `classDef`, `style` and `linkStyle`), state, pie, sequence, class or ER diagram instead of the code, in the colours of the theme, light or dark, with **Show code** under it. The renderer is the Rust crate `mermaid-rs-renderer`, always built in; the layout runs in a confined helper process of Shale's own executable that is killed after 2 seconds, and a diagram over a limit (200 nodes and 120 edges, 60 participants and 1000 messages, 200 slices), a syntax error, a timeout and what the crate cannot draw yet (`-x`, `--x`, `-)`, `--)`, `~~~`, `<<...>>`) stay the code block with one line that says why. A block's `%%{init}%%` is applied. The exports still show the code; they follow in the next part.
- **Mermaid fonts** is a row in Data usage (USE-035): the font files that the renderer measured text with, in a folder of Shale's own (not `~/.cache/mmdr`), made again when needed.
- **Mermaid diagrams, part 1b: the editor preview and nested diagrams** (#738, MERM-001, MERM-007, MERM-008): with the Markdown preview on, the editor draws a `mermaid` block as its diagram while the cursor is outside it, as it draws a table as a grid; the cursor in the block (a click on the diagram puts it there) shows the code, and so do a diagram that is not ready, one that cannot be drawn (with the reason in the row of the opening fence) and a block that is not closed yet. A diagram in a list item, a callout or a quote is drawn in the reading view and in the editor (a table cell cannot hold a fenced block).
- **Mermaid on Windows** (MERM-021, SEC-064, USE-035): the layout helper's font cache is `<temp folder>/shale/mermaid` on Windows, so the helper is confined there like on Linux and macOS instead of running unconfined; the system may clean it, then the fonts are measured again. Data usage lists and clears it there. Linux and macOS keep `<cache folder>/shale/mermaid`.
- **Mermaid diagrams, part 2: the PDF and the site** (#738, MERM-010 and MERM-014): the built-in PDF export prints a diagram as vector paths and text of the PDF's font (not a picture), in the light colours, as big as on screen and made smaller to fit the text width and the page; the site export writes each diagram as an SVG file below `media/diagrams/` (a stable name from a hash of the diagram) and shows it as an image with the code as its alt text, without JavaScript. Both use the same confined helper and limits as the screen; a diagram that cannot be drawn stays the code block and the export's warnings say why.
- **Mermaid diagrams, part 3: LaTeX, Typst and Word** (#738, MERM-011, MERM-012, MERM-013 and MERM-015): the LaTeX export writes a diagram as a one-page PDF next to the `.tex` and an `\includegraphics` of it, the Typst export as an SVG file and an `image`, and the Word export as a PNG picture (2 pixels for each diagram unit, drawn by `resvg`), each as wide as the diagram is on screen and no wider than the text; books and folders do the same for each note. A diagram that cannot be drawn stays the code block with the line "Not drawn as a diagram: why." and a warning that names the note.
- **More of the math that Obsidian notes use** (#779, EDIT-197, EDIT-198): the alphabets `\mathfrak`, `\mathsf`, `\mathtt`, `\mathscr`, `\boldsymbol`/`\bm` and the text styles `\textbf`, `\textit`; `\displaystyle` and the other style switches; `\over`, `\atop`, `\choose`; sized delimiters `\big`…`\Bigg` and `\middle`; `\overbrace`, `\underbrace`, `\widehat`, `\widetilde`, `\overrightarrow`, `\xrightarrow` and kin, `\overset`, `\underset`, `\stackrel`, `\substack`; `\not` and the negated relations; `\pmod`, `\bmod`; the environments `array`, `Bmatrix`, `Vmatrix`, `smallmatrix`, `gathered`; `\hspace`, `\kern`, `\phantom`, `\boxed`, `\color` (read, not drawn) and some 190 more symbols. The list, its sources and what is still refused (`\cancel`, `\mathop`, mhchem, user macros) is in `docs/math-support.md`.
- **Change a chat room's notification setting from Shale**: the **⋯** menu of a room (and a right click on it in the room list) has **Notifications** with All messages, Mentions and keywords only and Mute, the current one ticked. The room says "Saving…" until the server has taken the change and the badge and the speaker follow it; a failure says why and changes nothing. Only that room's rule in your account is written (CHAT-530, CHAT-174, #800).
- **`shale typst-template install <entry>`** installs a template of the Typst Universe list the way the PDF dialog's Install button does (pinned versions and checksums, safe unpacking, no plugins), and the message of an export whose template is missing names it (CLI-038, #822).
- **The user guide is online, every version of it** (#831): <https://rabalyn.github.io/shale/guide/> opens the newest guide, and each page has a version menu in the top bar that leads to the same note in another version (or its start page). Every release also has the guide as a website to unpack, `shale-userguide-site-<version>.tar.gz`, with its checksum and attestation. The keymap page stays at <https://rabalyn.github.io/shale/> and links to the guide, which links back. The site is deployed by one workflow from the release files; when it reaches 80 % of the size limit of GitHub Pages an issue names the oldest versions the owner may archive, and a deployment above the limit is stopped (BUILD-046, BUILD-050 to BUILD-053, SITE-088, DEV-018, DEV-062).
- **A site export can have a version switcher** in its theme: off for every export you make, on only when Hugo is given the parameter `versionindex` (SITE-088).
- **Quote levels** (#834, ZAM-020 to ZAM-023): nested quotes (`> >`, `>>`) are drawn with one bar per level, each level in its own colour of the theme (checked to read in every light and dark theme) and width, in the reading view and in the editor's Markdown preview. Each quote level folds with everything inside it, and a note of the type `zammad-ticket` opens with the levels from the second up folded.
- **Several address books**: Settings → Vault → Address books is now a named list (a name and a folder each; add, rename and remove). The `[[p` picker, the people found when importing e-mails and events, and the addresses offered when writing a mail use the contact notes of every book; new contact notes are made in the first one. A vault that has only the old people folder shows it as one book, and its settings file is not changed until you edit the list (PPL-001, ZAM-060, #834).

- **Every address book is covered by git sync's default ignore rules and the push check**: a second book (for example Zammad contacts) is kept out of the history like the people folder, and a file in it holds the push until checked (SYNC-089, SYNC-092, #836, #834).
- **Zammad tickets as notes** (#834, ZAM-001 to ZAM-012, ZAM-030 to ZAM-040, ZAM-044, ZAM-045, ZAM-050 to ZAM-055, ZAM-057, ZAM-085): Settings → Zammad adds a Zammad account (the address, a personal access token that goes to the system keyring, queries in the syntax of Zammad's search box with examples and a preview, how often to sync) and checks it: who the token is, whether it may read tickets (`ticket.agent`) and whether the search has an index. The tickets that the queries find become notes in `Zammad-Tickets/` (`<number> <title>.md`), one section per article with its text as Markdown, its attachments in a folder next to the notes, Zammad's tags as `zammad/<tag>`. The first sync shows its progress, can be cancelled, resumes and asks before it fetches more than 2000 tickets; later ones fetch only what changed, at start and every hour by default, on the one computer the vault names. Nothing is ever deleted, your own text below `## My notes` stays, and an edit of what the sync writes is kept as a copy when the ticket changes. Shale only reads from Zammad.
- **Data usage lists the Zammad tickets of the vault** (notes and their attachment folders) (ZAM-085).
- **A personal-data check before publishing**: the notes a publish would push (and the files they bring along) are scanned on this computer, offline, for e-mail addresses, phone numbers, IBANs and card numbers, postal addresses, contact front matter and notes and attachments of imported mail, events, posts, chats and tickets. A dialog lists the findings per note: open the note, exclude the note or its folder, or publish anyway (I checked), remembered per finding until the note changes. `shale publish site` refuses and lists the findings unless `--personal-data-checked` is given. The setting `publish.exclude_notes` keeps single notes out of publishing (SITE-090 to SITE-095, ZAM-083, #835).
- **What is not synced**: Settings → Sync has an editor of the vault's `.gitignore` with Shale's rules for personal data (the address book, the Zammad folders and the saved chats, with their attachments) in a block of their own that is on from the start when sync is turned on, your own rules, a folder list, **Show files** (the files a rule matches, asked of `git check-ignore` itself) and an editor for the file as text. Shale changes only its own block and the lines you add (SYNC-088, SYNC-089, SYNC-090, SYNC-091, ZAM-011, #836).
- **A push with personal data waits for your check**: a file in those folders, or a note of the type `email`, `event`, `post` or `person`, is not committed or pushed until you choose **Exclude them** or **Push anyway (I checked)**, which is remembered for that version of the file. Files that git tracks although a rule ignores them are listed, with **Stop tracking these files…** (`git rm --cached`) and the note that what was pushed stays in the remote's history; a remote on GitHub, GitLab, Codeberg and the like gets a stronger warning (SYNC-092, SYNC-093, SYNC-094, SYNC-095, ZAM-082, #836).
- **Web clipper: the clip format and the connection to the browser**: Shale checks each clip, keeps it in a spool folder until it is saved, and answers the browser extension through `shale --native-host` (CLIP-001 to CLIP-011, #612, #613).
- **Matrix history settings, per account** (Settings → Data, behind the `matrix` feature): the limits of the media cache (total size, largest file, days unused; today's values are the defaults, "no limit" is possible) apply to the running client at once; **Forget the messages of rooms not opened for N days** (off by default) drops the cached messages of idle rooms once a day and frees the space, and a forgotten room loads from the server again when opened; **Clear message cache** empties all cached messages; **Archive history back to** lets the automatic archive of a room fetch older history (N months back, or everything) into the daily notes, as a task with progress that can be canceled and resumes after a restart. Your keys, your notes in the vault and the open rooms are never touched by forgetting or clearing (#839).
- **A right-click menu for the rooms of the Chat room list**, in the Chat tab and in the sidebar's Chat pane: Archive this room automatically, Save attachments (On, Off or As the account), Search this room's history, Open the room's archive folder and Archive settings… (CHAT-461, CHAT-414, #845). A room's own choice for saving attachments overrules the setting of the account for that room and is kept with the room's automatic archive; a settings file from before means As the account for every room (CHAT-420).
- **Matrix sending, part 1 of 2 (#847)**: the chat has an input box under a room's timeline, with a Preview toggle and the key that sends (Ctrl+Enter, Cmd+Enter on macOS, by default; Enter if you choose it in **Settings → Matrix → Sending**, never while an input method is composing). What you type is Markdown and becomes the plain text and the HTML subset of the Matrix spec (bold, italic, code, quotes, lists, links with a safe scheme, pipe tables as tables; raw HTML is sent as text); Shale-only syntax (callouts, `[[links]]`, embeds, comments) is rewritten first so no path or note content is sent. Messages in the timeline now also show headings, quotes, numbered and nested lists and tables. **Nothing is sent to a server yet**: only the demo account's box works, and a real account's box is off ("Sending is not enabled in this build") until the guards of part 2 (undo window, encryption warning, device trust) are built. The new Sending settings (send key, undo seconds, read receipts, typing notices, insecure devices, preview) are in the settings file and the dialog; the ones for part 2 take effect with it.
- **Matrix sending, part 2 of 2 (#847): you can write in the rooms of a signed-in account.** The box under a room's timeline now works for real accounts, with the guards that keep a message from going out by accident or to the wrong people. After the send key or **Send** a message **waits 5 seconds on your computer** ("Sending in 4 s… Undo, Send now"; **Settings → Matrix → Sending → Undo window**, 0 to 30): Undo gives the text back and nothing has left; closing the window with messages waiting asks "N messages are waiting to be sent: Send now, Discard, Cancel". A message that goes shows at once as yours with "Sending…", becomes a normal message when the server has it, says "Waiting for the connection…" when it is offline (and goes out by itself, also after a restart), and when it fails says "Not sent:" with the reason in words and offers **Retry** and **Discard**. A room that is **not encrypted** says so above the box in the warning colour ("The server and its administrators can read what you send.") and marks **Send** with an open lock; a device that is not verified may send and says that others see a warning. **Who gets the key of an encrypted message follows Element X** (this changes what Shale did while it only read): by default a send fails when a person you verified has a new unsigned device or a new identity, Shale says whose it is and offers **Withdraw verification…** or **Pin the new identity…** (each asks first), then Retry; the opt-in **Exclude insecure devices when sending** (off) sends keys only to devices their owner signed and shows messages of devices that are not cross-signed as unreadable. **Read receipts** and **typing notices** are settings that are **off**: with them on, only the room that is open in the focused window, scrolled to its end for 2 seconds, is marked read, and typing sends at most one notice every 4 seconds. The chat archive, the search and the notification center stay read-only toward the server, and a message you sent is saved to a chat note only when the server's own copy comes back with the sync (an undone or discarded one is in no note). Not built yet: emoji, the formatting bar, files as attachments, edit, delete, replies and reactions.
- **Matrix sending, part 2b (#847)**: the chat's input box has a **formatting bar** (Bold, Italic, Code, Code block, Quote, List, Link) that writes Markdown into the text and nothing else, with the keys Ctrl+B, Ctrl+I, Ctrl+E (code) and Ctrl+K (link; Cmd on macOS) while the box has the keyboard, listed in **Settings → Keybindings** under *Chat input box*. An **emoji picker** (a button under the box) groups the emoji as Unicode does, finds them by name or shortcode ignoring case and accents, offers skin tones on a right click or long press, and puts the most recently used first (kept only while Shale runs). Typing `:` and two letters completes a **`:shortcode:`** from a list of up to eight (Tab or Enter take one, and Enter then does not send); a finished `:smile:` becomes the emoji, and the message carries the emoji, not the shortcode. The emoji come from the `emojis` crate (Unicode's list and the GitHub gemoji shortcodes). Still nothing is sent to a server.
- **Files as attachments in the Matrix chat** (part 2d of sending): a `[[link]]` in the input box that names exactly one file of the vault becomes a chip under the box and is sent as its own message after the text (`m.file`, or `m.image`, `m.video`, `m.audio` by its type; encrypted in an encrypted room). Only the linked file leaves, never what it links, and only through the vault's checked path (no `..`, no absolute path, no symbolic link out, nothing hidden). **Every file asks first** in a dialog of its own, one after the other, with Cancel focused: the room, whether it is encrypted, how many people receive it, the file and its size. A note goes through the personal-data check of publishing (#835) first; findings, notes of the chat archive and guarded data need "Open the note, then Send anyway (I checked)", and a note that cannot be checked is not sent. The upload is a task in the indicator with its progress and Cancel, the timeline shows "Uploading name 40 %", a file larger than the server takes, or than 25 MB whatever the server states, is refused naming the file and the limit, and a file that changed after the confirmation asks again (CHAT-524 to CHAT-529, #847).
- A room's notification mode that is being saved and an account's client that is built again after "Exclude insecure devices" changed are tasks in the busy indicator (CHAT-529).
- **Matrix sending, part 2e (#847)**: you can **edit** and **delete** your own messages in the chat. Right-click a message of yours: **Edit** (for a text message that the server has) puts it back into the input box under "Editing your message" with **Cancel**, and **Send** becomes **Save**; saving converts the text like a new message, waits in the undo window ("Saving in 5 s…"), and sends the edit, which other clients show as "(edited)". An unchanged text sends nothing, and an edit is not a deletion: earlier versions stay visible to others. **Delete…** asks first ("Delete this message for everyone in ‹room›?"), names what Shale removes from the vault and what no deletion can reach, takes an optional reason and has **Cancel** in focus; there is no undo window. The message says "Deleting…" until the server's deletion arrives, and Shale purges its own copies (the chat notes, saved files, undo steps, the history of the vault) **when that deletion comes back with the sync**, so a deletion the server refuses purges nothing. Other people's messages are not edited or deleted from Shale.
- **Matrix sending, part 2f (#847)**: you can **reply**, **reply in a thread** and **react** in the chat. Right-click any message you can read: **Reply** puts a strip "Replying to Ben: …" above the box (a **✕** drops it), and the reply goes through the same Markdown rules, key and undo window as any message; other clients show it with a quote and the person you answer is mentioned. **Reply in thread** opens the thread's panel for that message, which now has a **box of its own** (its own draft per thread; a message with no thread gets one with its first reply; the box is off, with the reason, when the thread's first message was deleted); its messages show in the panel and as the count and the latest reply under the root in the room. **Reactions**: move the pointer over a message for a bar with six quick emoji (👍 ❤️ 😂 😮 😢 🎉) and a button for the full emoji picker, or choose **React…** in its menu; a click on a reaction chip adds your reaction or takes it back (the chip is highlighted when it is yours). Reactions have no undo window and no question, because a click on the chip undoes them. The vault's chat notes follow all of it with the sync like anyone else's messages (the quote line of a reply, the mark of a thread reply, the reaction counts, and an edit or an own reaction changing the block where it is). Editing an own message in a thread's panel is not offered yet (#871).
- **The web clipper saves the article of a page by default.** The extension runs Mozilla's Readability (vendored, Apache-2.0, on a copy of the page) to find the main content, and leaves out the header menu, breadcrumbs, banners, author box, link cards and the footer; **Whole page** stays a choice in the popup and on the settings page, a selection is unchanged, and a page without an article is saved whole and the result says so. A note does not repeat the title when the article starts with the same heading (CLIP-078 to CLIP-081, #858).
- **The web clipper keeps folded content and info boxes.** A `<details>`, and an accordion that a button controls (`aria-expanded`, `aria-controls`), becomes a collapsible callout `> [!note]- Title` with its text inside, also when it is closed in the page; an `<aside>`, a `role="note"` box or a box with an icon and a bold title becomes `> [!note] Title` or `> [!warning] Title` without the icon picture (CLIP-084, CLIP-085, #858).
- **Small pictures keep their size.** The extension sends the size each picture is drawn at, and a picture drawn at most 64 by 32 pixels (a spell icon in a line of text) is written `![[…|18x18]]` instead of a full-size embed (CLIP-082, CLIP-083, #858).
- **Small icons stay in the line** (#858, EDIT-191): a picture with a small size in its link and text around it, `![[icon.png|18]]`, `![[icon.png|alt|18]]` or `![[icon.png|18x18]]` (up to one and a half lines high), is drawn inside the line at that size in the reading view and in the editor, so the text around it flows as one line. A picture alone on its line or with a larger size is a block as before.
- **The web clipper joins a row of short items into one line.** A stat priority that the page draws side by side (`Hit Chance › Expertise › Intellect`, with arrow icons between the items) and breadcrumbs (`Home / WoW Forever / Shaman Guide`) are one line in the note instead of one paragraph each, with the page's own separator or ` › `. Only short items (at most 40 characters, 80 in breadcrumbs) of a row of the page are joined; lists, tables, columns and paragraphs of prose stay as they are (CLIP-086, CLIP-087, #858).
- **Import a DokuWiki**: `shale import dokuwiki <tar or folder> --folder <new folder>` turns the data of a DokuWiki (pages, media, meta and conf, as a tar or a folder) into a folder of notes: namespaces become folders, start pages folder notes, DokuWiki syntax Markdown, pictures and files go to the vault's media folder, and the plugins note, wrap, tag, folded, mermaid and include are mapped. Markup that cannot be converted stays as it was written and is listed in the note "DokuWiki import report". The source is checked as hostile input (no path out of the folder, no links or device files, size and count limits), and nothing is written when anything fails (IMP-088 to IMP-098, CLI-039, #866).
- **A test stack for the XWiki export**: `tests/xwiki-env/xwiki-env.sh up` starts a stock XWiki 18.4 (the version of the office's XWiki) (no extension) with PostgreSQL in podman on `127.0.0.1:18190`, with made-up pages and a local test user, for the tests of the XWiki export (DEV-100, #867). Developer tooling only; about 2 GB of memory.
- **Push your notes to an XWiki**: `shale publish xwiki` sends the notes your XWiki rules choose to a stock XWiki (no extension on the server), through its REST API in XWiki 2.1 syntax: one space per vault, folders as nested pages, pictures and files attached, callouts as the info, success, warning and error boxes. Login is HTTP Basic over HTTPS, the password is in the keyring. A page that somebody changed in the XWiki since your last push is **refused and listed, never overwritten**; pages of notes you deleted are only listed; unchanged pages are not sent again. `shale export xwiki <folder>` writes the pages as files for a look, and `--dry-run` asks the server and changes nothing (XWIKI-001 to XWIKI-043, CLI-040, CLI-041, #869). **Settings → Publishing → Push to an XWiki** does the same from the window: the fields, a password that goes into the keyring only, the rules with the count of the chosen notes, "Check the connection" and "Push to the XWiki" as background tasks with Cancel, and the result with every refused page (XWIKI-044 to XWIKI-046). **A wiki behind a company sign-in page (SSO)** has no password for Basic, so there the login is the **session cookie of your browser**: sign in in the browser, paste the cookies (`JSESSIONID` and the remember-me cookies) under **Login → Browser session cookie** or with `shale publish xwiki --cookie-stdin`. They go into the keyring only, are sent with XWiki's form token on every write, and the check says who is signed in. When the session has ended, a check or a push stops before any write with "The XWiki session has expired: sign in again in the browser and paste the new cookie" (XWIKI-047 to XWIKI-052, OPEN-023, ADR-0062).
- **Edit your own thread reply in the thread's panel**: the menu of your own message in the panel has **Edit**; the reply opens in the panel's box, and an edit that cannot be handed over goes back to that box, not the room's (CHAT-533, CHAT-536, #871).
- **Complete `[[` links in the chat box**: typing `[[` in the input box of a Matrix room opens the notes editor's list of notes and files; choosing an entry writes the link and, for a file of the vault, the attachment chip appears. The list leaves out what the chip would refuse (a name two files share, a file that is gone or leads out of the vault through a link, hidden folders), nothing completes in code or in a link address, and the keys are those of the emoji list (Up, Down, Tab or Enter, Esc). The box of a thread, a reply or an edit lists notes only, as plain links (CHAT-540, #874).
- **Zammad is part of the data and cache settings** (#878, ZAM-046 to ZAM-049, USE-029 to USE-031, DEV-094): the retention of the tickets (off by default, asks first, deletes to the vault trash or anonymizes), the fetch window and the retired ids are settings of the global caches, in Settings -> Data -> How long caches are kept and on a row of Data usage, run by the scheduled cleanup; Data usage also lists the Zammad sync state and the retired tickets. Every external source must show the same five things (Saved, Caches, retention, scheduled cleanup, data-collection window); a table in code and an audit in the spec check it.
- **`scripts/land.sh --coverage-report`** runs the tests once more instrumented and lists the lines a change added or changed in `src/` that no test ran (`scripts/diff-coverage.sh`). It is a report only and never fails a landing or a check. Developer tooling only (DEV-098, #882).
- **A `--keys` script can be a test** (DEV-080 to DEV-083, #883): the new steps `expect:@label`, `absent:@label`, `expect-file:path~text`, `absent-file:path` and `timeout:N` check the window and the vault; `waitfor:` now fails after the timeout (20 seconds by default) instead of waiting for ever. The first failed check saves `<output>-failed.png`, prints the drawn texts and what was expected and seen, and ends the run with exit code 4. `--result <file.json>` writes a report of every step (index, step, ok, ms) for a test runner.
- **A runner for the UI tests** (developer tooling, DEV-088 to DEV-093, #885): `scripts/ui-tests.sh` runs the scenarios of `tests/ui/<area>.conf` one after another, each in the fence of `tests/ui-env/` with a fresh copy of its vault, a fixed clock and a time limit, starts and stops the test stacks they need, and writes `junit.xml`, `report.md` and a static `report.html` (failed step, expected and seen, the picture of the failure, the log, and a table of the spec rows with and without a scenario) to `target/ui-report/`. Pick by area, name or spec ID, `--list`, `--coverage`, `--repeat N`. `tests/ui/README.md` explains how to write a scenario.
- **The addons folder** (setting, checks and layout; the foundation of #890, ADR-0058): Settings → Vault → **Addons folder** names the folder of the vault, `addons` by default, below which every source that Shale syncs, imports or caches into the vault will keep its notes (`<source>/<year>/<month>/`) and files (`<source>/data/<year>/<month>/`). The folder is checked when it is saved and each time it is used, on the resolved path: a `..`, a full path, a drive or network prefix, a name Windows or macOS cannot hold, a link or junction that leads out, the vault folder itself, `.shale` and `.git` are refused with the reason, and the old value stays. The list of the source folders of a vault (the Unlinked notes view and the search words `orphan` and `no-backlinks` leave them out) now names each source's folder below the addons folder as well as the folders in use today (ADDON-001 to ADDON-010, ADDON-013, ADDON-015, ADDON-016, ADDON-019, ADDON-026, #890).
- **The chat archive is an addon** (ADDON-014, CHAT-412, #890): **Folder for saved chats** is now below the addons folder (`Chat` is `addons/Chat`), and a saved or archived chat day goes to `<account>/<room>/<year>/<month>/<day>.md` below it. The pictures and files saved with a chat go to `data/<year>/<month>/<note name> files/` of the chat folder, not to `z_media/`, which stays for your own files. A folder that leaves the addons folder is refused, with the setting named, each time it is used.

- **Imported mails, events and saved posts go below the addons folder** (IMP-003, IMP-004, IMP-006, SOC-012, ADDON-009 to ADDON-013, #890): a mail or event becomes a note at `addons/Mail/<year>/<month>/<date subject>.md` and a saved post one at `addons/Social/<year>/<month>/…`, by the date of the mail, the start of the event or the date of the post. Their attachments, the kept original `.eml` / `.ics` and the pictures of a post are saved in the source's own `data/<year>/<month>/<note name> files/` folder, not in `z_media/` any more (which stays for your own files). The Import dialog's folder box for these is an optional subfolder of the source folder (shown before the box), starts in the one used last, and the year and month folders always follow it; for your own notes and files it is a vault folder as before. The paths are checked each time they are used and a refusal names the setting and writes nothing; on Windows a path over 260 characters shortens only the title part of the name.

- **Zammad tickets in the addons folder** (#890, ZAM-045, ZAM-050, ZAM-053): the notes of a Zammad account go to `addons/Zammad-Tickets/<year>/<month>/<number> <title>.md` (the account's folder is now relative to the addons folder and checked on every sync; one that leaves it stops the sync and names the setting), and the attachments of a ticket to `data/<year>/<month>/<number> <title> files/`, named like the note. A note you move inside the folder is updated where it is. On Windows only the title part of a name is shortened when the path would pass 260 characters. The Zammad address book `Zammad-Kontakte` is specified the same way (ZAM-060, ZAM-061); its notes arrive with the contacts.

- **The guards follow the addons folder** (#890): the default `.gitignore` rules name one rule for the addons folder instead of one per source folder (the old per-folder rules stay for a vault not moved yet), the push check, publishing and the personal-data check treat everything below the addons folder as private, a note you drag out of the addons folder stays private by its type (and Shale tells you), and Data usage lists each addon by its folder with its `data/` files (ADDON-019, ADDON-025, ZAM-011, ZAM-080 to ZAM-085, SITE-056, SYNC-089, SYNC-092).

- **Web clipper in the addons folder** (ADR-0058 §4, #890): a clip's note goes to `<clip folder>/<year>/<month>/` of the day it was clipped (the `YYYY-MM-DD <page title>` name stays) and its pictures to `<clip folder>/data/<year>/<month>/<note name> files/` instead of `z_media/`. The **clip folder** (Settings → Import → Web clipper) is now relative to the vault's addons folder and is `Clips` by default; every path is checked again when a clip is written, and a clip whose folder fails the check stays in the spool and names the setting. Existing clips and a clip folder set before are moved by the one-time move, not by this change (CLIP-012, CLIP-046, CLIP-057, ADDON-017, ADDON-018).

- **The one-time move of existing vaults** (ADR-0058 §5, #890): when a vault is opened, Shale moves the notes of the chat archive, the mail, event and post imports and the web clipper that lie outside the addons folder into it, as a background job with progress and Cancel: each note to its dated folder `<source>/<year>/<month>/`, its pictures and attachments from `z_media/` to the source's `data/` folder (a picture another note embeds as well is copied), every link in the vault rewritten as a rename does, nothing overwritten. A folder you chose outside the addons folder (`Archiv/Chat`, `webclipper`) becomes `addons/<its last name>` and its setting follows. What cannot be moved stays, is named, and is tried again at the next start or with **Settings → Vault → Move now**; an interrupted move resumes before any sync, the syncs wait while it runs, and the history gets one entry "Move source folders into addons/". The vault keeps a marker (`addons_moved`), so a second computer finds the files moved and a Shale older than the vault's layout says "update Shale". Changing the addons folder now asks, then moves the whole folder with its links (ADDON-008, ADDON-020 to ADDON-024, ADDON-027 to ADDON-030).
- **Link to a note by its title** (#892, VAULT-052): the `[[` suggestions and the quick switcher also find a note by its title line (the name without a `YYMMDD_` prefix) and by its `title:` property, next to the aliases. An entry `Title → note` writes the portable `[[note|Title]]`; a bare `[[Title]]` still does not resolve by title, so the links work in Obsidian and Zettlr too. A label is your text and is not rewritten when a title changes.
- **The title line shows and edits a `title:` property.** A note with `title:` shows it in the title line and its tab, and editing the title line changes the property (one undo step) and leaves the file name alone; a note without `title:` is renamed as before.
- **The keymap shows your keyboard layout** (#896): a row **Layout** in the Keymap tab, in Settings → Keybindings → Keyboard and on the keymap web page offers US QWERTY, UK, German QWERTZ, French AZERTY, Spanish, Italian, Nordic and US International. Each shortcut is drawn on the key that types its letter or sign (Ctrl+Z is on the key labelled Z of a German keyboard), and a key that needs Shift, AltGr or a dead key has a mark and a line in its panel; a shortcut that Windows cannot type (Ctrl or Alt with an AltGr sign) says so. The layout is the global setting `keyboard_layout`, saved only when it differs from the default, which Shale reads from the system on Linux and otherwise takes from your language (KEY-064, KEY-065, KEY-066, KEY-067).
- **The keymap starts with the keyboard layout of Windows, macOS, KDE and GNOME** (#899): where it could only be read from the Linux files, Shale now reads the first keyboard layout of the user on Windows, the current input source on macOS and the layout list of KDE or GNOME, and falls back to your language as before (KEY-068).
- **Mail: the first-sync window is shown** (#903, USE-032, MAIL-032): Settings -> Data -> How long caches are kept ends with the data-collection window of mail (the last 3 years of a folder, newest first, fixed), and the row of the mail index in Data usage says it too.
- **Calendar (CalDAV): the cache and the window are stated** (#904, CAL-035, USE-032): a CalDAV calendar keeps no cache on disk (the events are in memory), and the range it fetches (120 days back to 400 days ahead, fixed) is shown in Settings -> Data -> How long caches are kept.
- **Saved social posts have a line in Data usage** (#905, USE-033, SOC-081): "Saved social posts" counts the notes made by Save to vault from posts and the files they link, like the chat archive and the Zammad tickets.
- **Web clips have a line in Data usage** (#906, USE-034, CLIP-089): "Web clips" counts the notes the clipper made and the files they link; the spec now says that the clipper keeps no cache.
- **Screenshots of Settings -> Data and of the cache rows of Data usage** (#907, DEV-007): new recipes `settings-data` and `data-usage-caches` (the Zammad tickets with a retention that waits for its yes, the sync state, the fixed windows of mail and CalDAV), made-up Zammad tickets in the demo of Data usage, and the pictures in the user guide (Data usage and caches, Settings reference) and in FEATURES.md.
- **The media folder is a vault setting** (#924): Settings → Vault → Media folder chooses where Shale saves the files it makes for a note (a pasted picture, a picked, dropped or imported file, mail attachments, formula pictures, the files of saved chats, the pictures of clips) and whether that folder has year and month folders. The default stays `z_media/<year>/<month>/`. The folder must be a path inside the vault (no `..`, nothing hidden, no name that Windows forbids), and the setting is stored in the vault's `.shale/settings.json`, so it travels with the vault. A change moves nothing and breaks no link: the files already there stay, and only new files go to the new place. In a vault from Obsidian, the page offers its attachment folder (from `.obsidian/app.json`) with one click; Obsidian's "vault root" and "same folder as the note" choices are not offered.
- **A Trash view** (VAULT-056, VAULT-057, #927): right-click the empty space of the file list and choose **Trash…** to see everything in the vault's trash, newest first, and **Restore** an item to its original path. A restore never replaces a file that is there; the links of other notes that named the item find it again.
- **The trash is emptied after 30 days** (VAULT-058, CFG-092, #927): a day of `.trash/` that is 30 days old or older is removed for good, once a day and when the vault opens. Settings → Vault → **Trash** changes the number of days or turns the emptying off (`trash_empty_days` in the vault's settings).
- **Move and resize calendar events by dragging**: in the week and day views drag an event to another time or day (times snap to 15 minutes, the length stays), in the month views to another day, and drag the strip at the bottom edge of a block to change its length (at least 15 minutes). A drop on a repeating event asks **Only this date** or **All repeats**. The change is written like an edit (a CalDAV event is sent with its version tag and refused when it changed on the server meanwhile), an event of a read-only calendar says why it stays where it is, Esc cancels a drag, and **Ctrl+Z** over the calendar or the **↶** button in its header undoes the last moves. Dragging an event out of the calendar onto a note, a folder or the editor still imports it (CAL-036 to CAL-040, #928, OPEN-010).
- **One-click fix for a malformed label**: right-click (or Ctrl+click) the red `{#fig: a caption}` and the peek has **Move the caption into the link**. It writes `![[plot.svg|a caption]]{#fig:a-caption}` as one undo step (EDIT-199, EDIT-192, #932).
- **The keymap follows the keyboard layout you switch to** (#934): on Windows and macOS Shale asks the system which layout is active and on GNOME reads the input source you used last, so the keys of the keymap and the default shortcuts that depend on the layout (Split right, the attachment keys) change when you switch. KDE, Sway, Hyprland and other Linux desktops keep the layout of their settings (KEY-071).
- **Move existing pictures and PDFs to Git LFS** (#936, SYNC-100, ADR-0059): once a vault stores files with Git LFS, Settings → Sync has a button that counts the pictures and PDFs still committed as plain files, asks with the count and the size, and moves them into LFS in one commit. It runs in the background, rewrites no history (the old versions stay as they were) and the next sync uploads the files.
- **Settings → Vault says whether the vault is watched or checked by clock, and why** (#938, NET-022): a line tells whether the system reports changes at once or the folder is checked every 3 seconds, with the reason (a network share, a watcher that could not start, a watcher that failed). When Linux has run out of inotify watches, it names `fs.inotify.max_user_watches` and the command to raise it.
- **Drag events in the sidebar's Calendar pane, and resize events over several days**: an event of the pane's agenda is dragged onto a day of its small month to move it there, with the same question for a repeating event, the same messages and **Ctrl+Z** as in the calendar views (the calendar keeps an undo of its own). A timed event over several days has an edge at the top of its first block as well as at the bottom of its last one in the week and day views, and each edge goes to the day and time under the pointer (CAL-041, CAL-042, #941).
- **A Callout button in the formatting toolbar** (#942, EDIT-200): after the quote button, a menu of the 13 callout types with their icons and colours. A pick writes `> [!type] ` as a block of its own with the cursor after it, for the title; selected lines become the callout's body, each prefixed with `> `. One undo step; off in a table cell. The new action `note.callout` ("Note: Callout button", no default key) opens the menu.
- **The UI test image draws Chinese and Japanese text** (#944): it holds one small CJK font (WenQuanYi Micro Hei), so a note name like `Odd unicode ü日本語 ☃` is no longer drawn as boxes in the pictures, and the scenario `vault-hostile-names-open` checks the label (developer tooling, DEV-086).
- **UI test scripts can hold a `|` and check that a file lacks a text** (developer tooling): in a `--keys` script `\|` is a literal `|` inside a step (so `text:[[a\|b]]` types an alias link and `expect-file:T.md~\| a \| b \|` checks a table row) and `\\` a backslash. The new check `absent-file:path~text` passes when the file exists and does not hold the text (DEV-081, #948).
- **UI tests can test a kept settings file and a second process** (developer tooling, #954, DEV-101 to DEV-104): a scenario of `tests/ui/*.conf` with `config = <file>` starts with that file as the `config.toml` of its fresh profile and keeps the settings file for the run, so a bad TOML text, an edit from another program and the keybindings of the file can be checked in a window (`expect-config:`, `absent-config:`, `write-config:`). With `env = SHALE_SCRIPT_INSTANCE=1` the window is the running Shale of its profile and the step `spawn-mcp:` starts `shale mcp` inside the fence, so the question of CLI-029 can be answered with `click:@Allow` or `click:@Deny`. Both only act in a `--keys` script run that asks for them; a normal run, and every documentation screenshot, is unchanged.
- **UI scenarios for the OAuth2 token of a mail account** (#956, DEV-112 .. DEV-115, MAIL-083, MAIL-084): developer tooling for the UI tests of `tests/ui/mail.conf`. The browser sign-in cannot run in the test fence, so a scenario with `mail-oauth = <account id> <user>` gets a refresh token of the test stack seeded into the account (`mail-env.sh oauth-token` signs the user in with `curl`, `mail-oauth-revoked = yes` kills the token with `mail-env.sh revoke` first), and the fence forwards `localhost:18080` to the stack's pretend OAuth2 provider. Three scenarios check the token refresh and sync, a revoked token ("sign-in expired: open the account settings and sign in again") and a seed for another account. **The seed is for debug builds only**: a release binary never reads it, and a test checks that; run the scenarios with `scripts/ui-tests.sh --shale target/debug/shale`. Nothing changes for people using Shale.
- **UI tests can change a test server while the window runs** (developer tooling, #961, DEV-105 to DEV-107): a scenario of `tests/ui/*.conf` prepares a command with `server = <name> <stack> <verb> …` and the step `server:<name>` asks the test runner to run it and waits for its answer, so a conflict (an event changed on the server and in Shale, CAL-004) can be tested in a real window. The runner answers only the commands the scenario prepared, from a short table of commands of the stack scripts (now `caldav-env.sh change-event <calendar> <title> <new title>`), through a folder of its own that is mounted into the fence; the window never runs a command, and the step fails in any run that is not the runner's, so a person's window is unchanged. Two new scenarios in `tests/ui/caldav.conf` cover the edit and the delete of an event that was changed on the server.
- **Developer tooling: the UI tests can test git sync** (DEV-108, DEV-109, DEV-110, #962): the image of the UI tests has git, git-lfs, curl, openssh and a pretend keyring; a scenario can have a bare repository as a file remote (`remote =`) or run without git (`env = SHALE_UI_NO_GIT=1`); the Forgejo test stack is seeded with the repository `shale/ui-sync`; 14 new scenarios in `tests/ui/sync.conf` cover the wizard (file remote, token, SSH), push, pull, conflict copies, the "Sync now" line and the messages for a missing repository or server.
- **Developer tooling: the UI tests can follow an export past its dialog** (DEV-116 to DEV-120, #965): a script can check the text of a PDF (`expect-pdf:`, `absent-pdf:`, which read the deflated pages of the built-in export); the image of the UI tests has the real pandoc, so a Word file is made; a site is published to a file remote and its files are read from the publish repository inside the vault; the LaTeX engine compiles with the pretend TeX of the screenshots; and `SHALE_UI_SLOW_JOBS` slows the jobs of a script run down, so a scenario can look at a running export and cancel it.
- **Settings → Paperless: the Paperless-ngx server of a vault** (#968, ADR-0061, DMS-003, DMS-025 to DMS-029): the address (and other addresses of the same server), the API token (kept in the system keyring of this computer, never in the vault), the prefix of the `[[` completion (`d` by default) and whether a picked document becomes a link or a download. **Test connection** says that the server speaks API version 10, who the token belongs to and how many documents it may read. The server is a setting of the vault and travels with it. The client behind it (search, download, upload with a duplicate check) is tested against a real Paperless-ngx 3.x (#967); the completion, links, downloads and uploads follow.
- **`[[d ` finds Paperless-ngx documents while you type** (#969, ADR-0061, DMS-031 to DMS-038): after `[[`, the Paperless prefix (`d` by default) and a space, a title search runs in the background 250 ms after the last key and from two characters on. Up to eight documents are listed under a "Paperless" header with their date, correspondent and type; Enter, Tab or a click writes a plain link `[Title](https://paperless.example/documents/12/details)`. The last queries are kept for a minute, a late answer to an older query is dropped, and an error is one muted line ("Paperless: token refused") instead of a dialog. The plain `[[` completion and a vault without a Paperless server never send a request.
- **Paperless: download a picked document into the vault** (#970, ADR-0061, DMS-039 to DMS-047, DMS-063): the archived PDF (checked from its bytes, at most 100 MB, named from the title) is saved in the media folder; the link in the note becomes the file's link with the Paperless link beside it; where it came from is recorded in `.shale/paperless.json`, which git sync leaves out by default and holds back from a push until checked. The first save in a vault asks for consent. The `[[d` completion that picks documents comes with #969.
- **Paperless: upload a file of the vault** (#971, ADR-0061, DMS-048 to DMS-056): right-click a PDF, picture, text or Office file in the file tree, or put the cursor on a link to it and use the note's ⋯ menu, and choose **Upload to Paperless** (the file's name is the title) or **with details…** (title, date, correspondent, document type, tags, owner). The server is asked by checksum first and a document that is there already is shown, to upload anyway or cancel. The upload runs in the background with Cancel; the file stays in the vault, the link to the new Paperless document is added next to the local link, and a message gives its address. The first upload in a vault asks for consent, with the one answer the download uses.
- **Paperless: links to documents in notes** (#972, ADR-0061, DMS-057 to DMS-062): a plain Markdown link to a document of the vault's Paperless server (its address or one of the other addresses of Settings → Paperless, with or without `/details`) opens in the system browser, shows a preview of the document (title, date, correspondent, type, tags) when the pointer rests on it, and has a right-click menu with Open, Download (the download of a picked document, with the link as its placeholder) and Copy address, in the editor and the reading view. Other addresses are ordinary links and are never asked anything. After a server move, **Settings → Paperless → Rewrite Paperless links…** shows and then turns the links of an old address (kept as an alias) into links on the new one, in this note or the whole vault, leaving code and other servers' links alone.
- **Settings of an add-on** (#990): an add-on's manifest can declare settings (a switch, a whole number in a range, a text, one word of a list). Settings → Add-ons draws them below the list with their descriptions, saves a change into the `[addons.<id>]` table of `config.toml` (a number outside its range is moved into it), and the settings search finds a field by its name or description. A list of settings Shale cannot show is refused with the reason, and what is written for the add-on in the file stays as it is (EXT-048, EXT-089).
- **The Shale Source Protocol crate** (#991, ADR-0056, EXT-003 to EXT-011): `crates/shale-source-protocol` holds what Shale and its extensions will speak: JSON-RPC lines of at most 1 MiB, the `ssp/hello` handshake (highest common major, features both sides list), the data model (manifest, account, collection, item with its family payload, changes, sign-in steps, actions, notifications, task progress, cache usage, blob handles), an in-process transport and a fake host and fake source for tests. Nothing in Shale uses it yet, so you will not see a change.
- **The host runtime of the extension API** (#992, ADR-0056, EXT-001, EXT-002, EXT-005, EXT-007, EXT-022): `src/extension/` starts an extension as a helper process `shale-source-<id>` (or as a source inside the binary), shakes hands with `ssp/hello`, checks every message the extension sends (one that fails is dropped and counted, never acted on), and supervises it: it starts only when first needed, a heartbeat finds a hung one, a dead one is restarted with a growing wait and ends in a crash-loop status after too many failures, and an idle one is stopped. The helper starts with a cleaned environment and `<data>/shale/addons/<id>/` as its working folder; experimental `x-` features work only in a development build. No sandbox and no screen for it yet, and no extension ships yet, so you will not see a change.

- **Shale runs add-ons** (#992, ADR-0056, EXT-001, EXT-002, EXT-007, EXT-086): the add-on host is part of the app. An add-on is a helper program that ships next to Shale; it is off until you switch it on in **Settings → Add-ons**, starts only when something needs it (or when you press **Start**), runs shut in the OS sandbox or is refused with the reason where the system cannot do that, and stops when it is switched off or idle. An add-on that keeps stopping is switched off after a few tries, with a notice and a banner with **Retry**. No add-on ships yet; the first one (Zammad) follows.
- **A vault records the add-ons it uses** (EXT-029, EXT-088): `requires` in `.shale/settings.json` lists them when one is first started for the vault, so a second computer offers them. Opening a vault that needs an add-on that is switched off or missing says so once, and Settings → Add-ons shows "needs add-on X" with an **Enable** button; nothing is installed or switched on without a click, and the vault's notes stay plain Markdown.
- **Extension helpers run in the OS sandbox** (#993, ADR-0056 decision 12, EXT-031): the helper process of an extension is started through the same confinement as Shale's other programs: on Linux Landlock (it reads and writes only its own folder `<data>/shale/addons/<id>/`, reads the system and its own install folder, and has the network only when its manifest asks for it) and a seccomp filter that now also refuses `ptrace`, `process_vm_readv`/`process_vm_writev` and `pidfd_getfd` for every confined program. A system that cannot confine the helper does not start the extension, it reports why. No extension ships yet, so you will not see a change.
- **macOS says why Shale wants the local network**: the app bundle's `Info.plist` now has `NSLocalNetworkUsageDescription`, so the prompt of macOS 15 and newer for a server of your local network (calendar, ticket or chat server) says why. When a connection to a local address fails, the message names both causes: the server may be off, or macOS has not allowed Shale in Settings → Privacy & Security → Local Network (SEC-068, #996).
- **Drag a file from the file list into a note or a mail** (#998): dropping a note, drawing, picture, PDF or other file on the text of the note you are editing puts its link in where you let go, as the `[[` completion would write it (a picture, drawing, PDF, sound or video as an embed `![[…]]`), and nothing is copied or moved; one Ctrl+Z takes it out. Dropping it on a mail you are writing attaches it (a note as "Attach note"); a note dropped on the body's text becomes a link there. A folder inserts or attaches nothing and says so. The target is outlined while you drag, a label at the pointer says what will happen, and Esc cancels. Without the mouse: the file's right-click menu has **Insert link into the open note** and **Attach to the mail being written**, and **L** in the file list (definable, `files.insert_link`) inserts the link (EDIT-210 to EDIT-217, MAIL-246 to MAIL-249).
- **A file that several notes link to asks before it is changed or deleted**: saving an edit of a drawing that more than one note links to lists those notes and asks "Change it for all these notes" or "Make a copy for this note" (a new file next to this note's files, only this note's link follows); Cancel changes nothing. Moving such a file to the trash names the notes that link it first. Nothing is written before the answer, and no answer is pre-selected. Edits by other programs cannot be asked about (VAULT-063 to VAULT-066, #999, ADR-0063).
- **The same file is stored once**: Shale keeps an index of the SHA-256 of the media files in the vault (a cache, built in the background as the task "Reading the media of the vault…" and listed in Data usage as "Media index"). A mail attachment, a file of the Import dialog, a web clip's picture or a Zammad attachment whose bytes the vault already holds in `z_media/` or the addons folder is no longer saved again: the note links the existing file with the file's own name as the text of the link, for example `[[z_media/2026/11/report.pdf|Bericht Q4.pdf]]`. Files below 4 KiB are never shared, an entry is checked on the disk before it is used, and existing files are not touched (IMP-099 to IMP-107, ADDON-031, ADDON-035, CLIP-090 to CLIP-092, ZAM-121, #999).
- **Text and source code files are shown by Shale** (#1002): a `.txt`, `.log`, `.csv`, `.json`, `.yaml`, `.toml`, `.rs`, `.py`, `.js` … file opens in a read-only tab with line numbers and the colours of its language (the same grammars as code blocks), and `[[tool.rs]]` opens that tab. `![[tool.rs]]` embeds the file as a numbered code block in the reading view and the editor, `![[tool.rs#L10-L40]]` (also `#L10-40`, `#L10`) only those lines, and `[[tool.rs#L120]]` scrolls to a line. The PDF, Word and site exports draw an embed as a code block of the file's language. A file counts as text when it is valid UTF-8 (or UTF-16 with a mark) with no NUL byte in its first 8 KiB; a file over 2 MiB shows its start and says so; what it holds is shown as plain characters, never as markup. An embed has an **Open** button for the system's program; an embedded `.html` shows its source. Editing text files is not part of this change (OPEN-025).
- **Enter continues a carousel, as it continues a list** (#1003, EDIT-206, EDIT-207): at the end of a slide line (`> ![[a.png|Caption]]`) Enter writes the next slide `> ![[` and the list of files opens; after the `> [!carousel]` title it starts the first slide; on an empty slide line it ends the carousel and the cursor goes below it. One undo step. In vim-style editing `o` on those lines does the same.
- **Every embed is a slide** (#1003, EDIT-208, EDIT-209, PDF-047): a carousel slide can be a PDF page (`![[doc.pdf#page=3]]`), a video or sound with its player, a drawing, a note, a text or code file or any file an embed can show alone, drawn the way it is drawn on its own; the PDF, Word, LaTeX and site exports print each slide as that embed. While a video or sound has the keyboard, ← and → are the player's and the carousel leaves them alone.
- **Zammad contacts** (#1017, #834): the people the Zammad tickets name (customer, owner, the authors Zammad knows) get one note each in an address book of their own, `addons/Zammad-Kontakte/<year>/<month>/` (added to the vault's address books by the first sync), with name, e-mail, phone, mobile, department, organisation, role, VIP and active; the ticket notes' `customer`, `owner` and `people` are links to these notes. A change in Zammad (also a deactivation) changes the note at the next sync, the system user and robots get none, your own address book is never written, and what you add to a contact note is kept (ZAM-056, ZAM-060 to ZAM-062, ZAM-067).
- **Contacts follow the retention** (#1017): when old Zammad tickets are deleted or anonymized, the contact note of a person that no younger ticket names goes to the trash too, so the anonymization does not leave the person's name, address and phone in the contacts book; the sync reads changed contacts with one search per run instead of one request per contact (ZAM-046, ZAM-048, ZAM-062).
- **Zammad contacts are matched with your own contacts** (#1017, #834): after each sync, and when a note of your own address book changes, a Zammad contact is linked to the own contact with the same organisation user ID (the Zammad user attribute in the account, and the **ID property** of your own address book in Settings → Vault → Address books; the matching is Shale's own service that runs after each run of the add-on and when you change an own note, on the computer that syncs), else with the same e-mail address, else with the same full name when it is unique on both sides; what is not unique is a possible match with Confirm and Reject. The link is written on the Zammad note as `own-contact` and `own-contact-match` (a link you made or a rejection is never changed by a sync, your own notes are never written), and an own contact says "Also in Zammad" with the number of tickets, a Zammad contact "Own contact" and how it was matched, in the reading view, the properties card, the peek and the `[[p` picker (ZAM-063 to ZAM-066).
- **The Zammad add-on writes the contact notes of the people the tickets name, and the tickets link to them by user id** (#1017, #1020, #1053, ZAM-048, ZAM-056, ZAM-061, ZAM-062, EXT-111 to EXT-113): `crates/shale-addon-zammad` declares the family `contact` (an address book of kind `zammad`, folder `Zammad-Kontakte`, no fingerprint, `emails` merged with the new address first) and proposes one note per Zammad user before the tickets that name the person (owner, customer and the authors of the articles, found by `created_by_id`); `customer`, `owner` and `people` are references to those notes by `zammad-account` and `zammad-user-id`, so two people with one name each get their own link, and a stranger, a robot, the system user and a user the token may not read stay text. At the end of a run one search for the users changed since the last pass reaches the notes of Zammad changes that move no ticket (a server that refuses it gets every known contact read one by one, at most once a day), and the retention trashes the contact notes that no ticket from the horizon on names, with either action. The account has a new field, "User ID attribute" (`user_id_field`), whose value the note carries as `org-user-id`. The app runs the add-on (#1020).
- **Accounts and syncing for add-ons** (#1020, EXT-094, EXT-104, EXT-105): Settings → Add-ons has an account form for every add-on whose manifest describes accounts, drawn from its schema (texts, numbers, boxes, secrets, and lists of entries as a small table). Tokens and passwords go into the system keyring and never into `config.toml` or to the add-on, which gets requests to its server with the login added by Shale; without a keyring Shale says so. Accounts sync when Shale starts, every N hours and by "Sync now", only on the one computer that syncs the vault, one run per account at a time, with Cancel, and a big first sync asks first. Removing an account clears its secrets and keeps its notes. Add-on accounts are kept as they are in the settings file for an add-on that is not installed.
- **The Zammad add-on as a crate** (#1020, EXT-106, EXT-109): `crates/shale-addon-zammad` (library, helper `shale-source-zammad` and `manifest.toml`) holds what `src/zammad/` does that is the add-on's own, written against protocol 1.1: every Zammad request goes out as `http/request` to the host (which adds the token, so the add-on never sees it), the sync with its cursors in the add-on's own data folder, the owned parts of a ticket note as a layout proposal (unconverted HTML bodies, files as lazy requests, the month of creation in the computer's zone), the decision half of the retention (`vault/list`, `vault/retire`, pseudonyms and replacement pairs) and the pretend Zammad server and a fake host for its tests. It has no path into the vault. The app does not use it yet: the host side, the switch of the app and the removal of `src/zammad/` follow.
- **The host side of the Zammad add-on, run in process in the tests** (#1020, EXT-095 to EXT-105, EXT-109): a started add-on is now served what its manifest asks for: the notes it proposes are written below each account's own folder, it lists and retires its own notes (trash, or anonymize with the replacement pairs applied to the whole note), keeps small values in the vault's state, and fetches files through a bounded spool. Each sync carries the opaque vault id, the computer's time zone as a POSIX rule, the account's settings without any secret and the age limit of the fetch; the account shows the counts of its last run, with the conflict copies the host made, as the Zammad sync always did. A note too big for one message is appended to part by part, and an empty list of queries is written as `[]` as before. The computer that syncs a vault is now kept in the vault's own state (the old file is read once). The Zammad sync of the app still runs as before; the add-on takes over in the next step.
- **Big answers for add-ons** (#1020, EXT-110): when an add-on's request to its server gets an answer of more than 512 KiB, the add-on no longer gets an error. If both sides list the protocol feature `http-read`, Shale keeps the answer in the add-on's spool folder and the add-on reads only its own answer in chunks of at most 512 KiB (`http/read`), up to 64 MiB; the answer is dropped when it was read to the end, when the add-on stops and after ten minutes. No vault file can be read this way. The Zammad add-on uses it for tickets with a very long list of articles and checks the size and checksum of what it read.
- **The host's generic layout notes for add-ons, not yet in use** (#1020, EXT-095 to EXT-103): an add-on that declares a note layout sends only the parts it owns, and the host renders the note, merges an update into the person's note byte for byte as the Zammad sync does today (the person's keys, text and `## My notes` stay; an owned section is replaced by its id; an edit of an owned part is kept as a "(my edit …)" copy), finds the note again by its identity keys wherever the person moved it, fetches the files of a new or changed section only, writes them with the media dedup, and answers `vault/list`, `vault/retire` (trash, with a file that other notes link to moved to `addons/shared/`, or replace with replacement pairs applied to the person's text too) and `vault/state`. The HTML of a mail section is converted by a document converter in the core (nested quotes, escapes, pictures at their place). A request with `to_blob` puts the body in a bounded spool of the add-on. The Zammad sync still runs as before; it switches to the add-on in a later step.
- **Protocol 1.1 of the add-on API, wire part** (#1020, EXT-094 to EXT-099, EXT-101 to EXT-105): `shale-source-protocol` gains, each announced by a `hello` feature (`credential-stored`, `vault-layout`, `http-blob`, `vault-retire`, `vault-state`, `account-schema`, `sync-confirm`), the manifest's credential, note layout and account schema (with a list-of-records and a secret field kind), the layout proposal of `vault/propose`, `http/request` to a blob, `usage/prune`, `vault/list`, `vault/retire`, `vault/state`, the sync params (vault id, time zone as a POSIX TZ rule, confirmation) and their checks. The POSIX TZ rule parser moved from the core into the crate. Nothing in the app uses it yet: the host side and the Zammad add-on follow.
- **The ID property for matching Zammad contacts is set on your own address book** (#1017, #1053, EXT-115): Settings → Vault → Address books has an *ID property* for each own book, the property of your contact notes that holds your organisation's user ID; the account only names the Zammad attribute. The contacts are written by the Zammad add-on and matched with your own address book by Shale after each run and when you change an own note.
- The release downloads, the macOS app, the installer script and the AUR package carry the helper and its manifest next to the program (`scripts/ship-helpers.sh`).
- **The host's services for the extension API** (#1027, ADR-0056, EXT-012 to EXT-017, EXT-020, EXT-021, EXT-055 to EXT-059): `src/extension/services/` holds what Shale does for an extension beyond running it, one small module each: a hook through which the host answers an extension's requests, a search and list index per extension written from its `changes`, `vault/propose` that queues a note and writes it through the import pipeline below the extension's folder of the addons folder once the person has allowed it, the sign-in step machine with the browser listener, notifications built from the index (an extension sends no text), long tasks in the busy list with Cancel, the caches an extension reports for the data usage, the crash-loop banner's words, the models of the family views, panels, actions and compose forms with the host's confirmation and undo, and the mechanism for adapting a previous protocol major. The protocol crate gains the `vault/propose` and panel types. Nothing starts an extension yet and nothing is drawn, so you will not see a change.
- **What a running add-on reports reaches the app** (#1027, EXT-091, EXT-014, EXT-015, EXT-016, EXT-021): the window now wires every add-on that is switched on. The things an add-on brought in are kept in a copy on this computer and are found by the search over everything, in a group with the add-on's name, offline and while the add-on is stopped; its notifications go to the notification bus from a source of their own (policy in `notifications.extensions`, an urgent one is not held for the quiet time); its long tasks are in the list of running tasks with Cancel; the caches it reports are rows of Data usage, named after the add-on, with a Clear that asks the add-on. Switching an add-on off takes its entries out of these lists and keeps what was stored for them. The registries of search sources, notification sources, caches and key actions can now grow and shrink while the app runs. A manifest may name one letter, `search_prefix`, for the search. No add-on reports anything yet, so you will not see a change.
- **Shale draws what an add-on describes** (#1027, EXT-090, EXT-017, EXT-012, EXT-013, EXT-059): add-ons never draw or get a webview, Shale does. Settings → Add-ons has an **Open** button for each kind of item an add-on has (tickets, messages, events, documents, or a plain list for a kind Shale does not know): the list from the copy Shale keeps, with a filter, next to the detail of the item you open; a click on a search result or a notification of the add-on opens the item there. An add-on's panel is drawn in the right sidebar (**Show panel**). The actions of an add-on are buttons on the items they fit, with a form drawn from the add-on's schema that refuses a value that does not fit, a question before a destructive one, **Undo** after an undoable one and a **New** button for an add-on that writes. **Sign in** next to an account opens the add-on's sign-in steps as a dialog (a form with the password hidden and kept in the keyring, the browser page, a code, emoji to confirm; a QR code is shown as its text for now). Switching an add-on off removes all of it and keeps a saved tab of its view. No add-on ships that uses this yet, so you will not see a change.
- **The host side of add-on packages** (#1028 part 1, ADR-0056 decisions 8, 9, 11 and 13, EXT-026 to EXT-030, EXT-032, EXT-036, EXT-037, EXT-081 to EXT-083): `src/extension/package/` reads a `shale-addon-<id>-<ver>-<os>-<arch>.tar.gz` as hostile input (size, SHA-256, the SSH signature of the owner's key in the namespace `shale-addon/<id>/<ver>/<target>`, a safe unpacking with no path outside the folder, no link and no device, the manifest against the file name and the target, the helper), keeps each add-on version in a program folder of its own apart from its data folder, installs atomically (a failed or refused install leaves the old version), reads the signed, expiring `addons.json` whose version only goes up, asks again when an update widens the capabilities, refuses a package built for another Shale version or a protocol this Shale does not speak, and puts the installer behind a trait with a bundled variant for macOS and Flatpak; on every system a helper `shale-source-<id>` that ships next to the `shale` binary counts as installed at Shale's version and wins over a download. Nothing draws or downloads it yet: Settings → Add-ons is part 2, and the app starts no extension before the first real one.
- **Settings → Add-ons** (#1028 part 2, EXT-087, EXT-039, EXT-027): a new tab lists the add-ons that come with this version of Shale with their version, where they come from, what they may do and what they may write into the open vault (with **Revoke**), a switch for each, their state, and **Start** and **Stop**. It says that add-ons ship with Shale for now: installing from the signed list is not built yet, so no Install button works yet. The settings search finds the tab. User-facing text says "add-on" everywhere; the web clipper stays the "browser extension".
- **A UI scenario that keeps its settings file also runs auto-sync and the start-up question** (developer tooling, #1033, DEV-122): a window of the UI tests with `config =` (DEV-101) now asks "Use git sync?" for a vault with its own `.git` and syncs on its timer, as a normal window does; a script run without a kept file, a test window and a screenshot run still never sync. The scenarios are in `tests/ui/sync.conf`.
- **User guide: connection security and keys**: a new note says which of Shale's connections are post-quantum safe, and what key to choose for git sync, mail and Matrix: a hybrid where both sides support it, pure post-quantum only where clearly supported, otherwise RSA of 3072 bits or more or Ed25519 (#1036).
- **Unread and Favourites on top of the chat list** (#1043): the room list of the Chat tab and of the sidebar's Chat pane starts with **Unread** (rooms and direct messages that are not muted and have something to count) and **Favourites** (rooms you marked); a room is shown once, the account's count is unchanged, and the filter narrows both groups. **Add to favourites** / **Remove from favourites** in a room's **⋯** menu and its right-click menu set Matrix's `m.favourite` tag, so Element and your other clients follow (CHAT-541 to CHAT-545).
- **An add-on may write several kinds of notes, link them, and the host makes what it writes inert, not yet in use by the Zammad add-on** (#1053, #1020, EXT-111 to EXT-114, EXT-116, EXT-117): a manifest declares more note layouts (`[[note_layouts]]`), each a family with its own folder (below the addons folder, or below the account's folder), identity keys and merge rules (no fingerprint, no owned sections, a list whose new entries come first); `vault/propose`, `vault/list` and `vault/retire` name the family; the host turns a reference to a note of a family into a `[[path|name]]` link when exactly one note matches at the time it writes the note, and into the name as text otherwise; a family may be an address book (a kind the host knows, `zammad`) and never owns the keys of the matching of the contacts. The folder of a family can be renamed in Settings → Add-ons ("Folders of …", `addons.<id>.folders.<family>`). A retired or anonymized note loses its links to the add-on's other notes before the names are replaced.
- **Preview of the user guide of `main` on the website**: <https://rabalyn.github.io/shale/guide/dev/> shows the guide as it is on `main`, marked as the unreleased development version and not indexed by search engines; it is the last entry of the version menu. Releases stay as they are (`latest` is the newest release); while no release has a guide online, `/guide/` leads to the preview. A failed preview build does not stop the deployment of the keymap and the release guides (BUILD-057, SITE-098, #1085).
- **The outline shows where you are** (LINK-028, #1089): the entry of the section in view is highlighted in the Outline panel, in the editor and in the reading view, and follows while you scroll. A long outline scrolls by itself to keep it in view, but not while you scroll the outline yourself; after a click on an entry that entry stays highlighted until you scroll the note.
- **Release notes after an update** (UPD-031 to UPD-039, CFG-093, #1095): the first start of a new version opens a read-only **Release notes** tab with the notes of that version and of every version you skipped on the way, newest first, shown by the reading view of a note (issue numbers such as `#123` link to the project's issue page). The notes are the changelog of the build, packed into the program (about 100 KB) and unpacked only when they are shown, so they work offline. Nothing opens on a fresh install, when you go back to an older version or when the same version starts again. **Settings → Updates → Open release notes** opens an overview of every version with the day it first ran on this computer, or **skipped**, also with updates set to Off and with no vault open (then on the start screen). The versions that ran are kept in `installed-versions.json` in Shale's data folder, not in a vault. **Open the release notes after an update** (`updates.release_notes`, on by default) turns the automatic opening off.
- **A fuzz harness for the file parsers**: `cargo test --release -- --ignored dev_fuzz_` runs the readers of bases, calendars, pictures, mail, XML, bibliographies, Markdown front matter and links, and TeX formulas on mutated copies of the repository's own files (`SHALE_FUZZ_SECS` sets the seconds per target, DEV-121).

### Changed

- **The window asks the disk less often**: a drawing in the reading view or on a board is checked for changes every 2 seconds instead of every frame, and the place of ffmpeg is searched every 5 seconds instead of every frame while the settings are open (MEDIA-024, #516).
- **A new SSH server asks first**: Turn on sync shows the server's fingerprints before it connects and remembers the server only after you confirmed them. The test sync no longer trusts a new server by itself (`accept-new`); a changed key is refused with a clear message, and an ssh-agent's own confirmation questions stay visible. Without a keyring the sign-in stays SSH only (SYNC-085, SYNC-086, SYNC-087, #563).
- **The web clipper has its Firefox add-on ID**: the Firefox extension ID is now `web-clipper@shale.rabalyn.de` (it was a placeholder ending in `.invalid`); the native host and the manifests Shale installs for Firefox name it. The Chromium ID is unchanged (CLIP-002, CLIP-013, #616).
- **The LaTeX export says which step it is at**: while it compiles, the indicator and the export dialog show "LuaLaTeX run 2 of up to 4" or "biber" next to the export's name, so a long compile with a bibliography no longer looks stuck (#660).
- **A second start, the web clipper's host and the command line talk to the running Shale over a socket that only you can use** (CLI-015, CLI-016, DATA-015): a Unix socket in `$XDG_RUNTIME_DIR/shale` (or the data folder), a named pipe on Windows. The TCP port on the loopback interface and its file `instance.port` with the secret are gone; the system tells who is at the other end.
- **`shale --export-pdf <folder> <file.pdf>` and `shale export-site …` are now `shale export pdf <folder> -o <file.pdf>`, `shale export site <out> --vault <vault>` and `shale publish site --vault <vault>`**. The old forms still work for two releases and say what replaced them on stderr; from 0.11.0 they exit 2 and name the new form. A command line that does not fit is exit 2 now (it was 1 for `export-site`) (CLI-005, CLI-008).
- **Smaller program: the five citation styles and two locales are files of Shale** (#668): the CSL styles of the built-in exports (`numeric`, `authoryear`, `alphabetic`, `ieee`, `apa`) and the locales `de-DE` and `en-US` come as XML files (about 0.3 MB) instead of the 6 MB archive of the formatting library; the citations and lists of references look the same. Their licence notice is `assets/csl/LICENSES.md`.
- For developers: a test makes its temporary folder with `test_dir::TestDir::new(tag)` (unique per call, removed afterwards) instead of a name made from the process ID, which collided when `cargo test --release` ran tests as threads of one process; a check (`tests/temp_dir_names.rs`, DEV-052) refuses new process-ID names (#671).
- The search of vim-style editing (`/`, `n`, `N`) now runs on a match engine of its own that find and replace will share (#678); it behaves as before.
- **The start screen lists your vaults**: below the box for opening or creating a vault, each known vault is a link with its name and its folder, the one opened last first. A vault whose folder is missing is greyed out with "folder not found" and **Forget**, and when it was the vault opened last, the screen says so instead of leaving you without a hint (#686).
- **The sample vault is the user guide**: "Create vault with sample notes" and the "Start with sample notes" box of Create… unpack the built-in user guide into the folder, instead of the old sample notes (#687).
- The button **Import TU Darmstadt templates** is **Import TU Darmstadt (tuda-ci)** in the new **Template catalogue** list; what it imports is unchanged. The details step of the setup asks for the accent in the set's words (the faculty for the Hochschule Hannover) and skips it for sets that have no accent.
- A note that is a title over `##` frames (slides) no longer fits a book kind: a book needs a `#` chapter besides the first `#` that repeats the title (TEX-070).
- A formula that contains the placeholder character `□` is no formula Shale can typeset (it is shown as its TeX, with the reason), in the editor, the builder and the exports alike.
- The structure buttons of the formula builder (#716) now show a sample (`ℝ`, an x with a hat, a script L, …) instead of boxes in every place, so the alphabets (`\mathbb`, `\mathbf`, `\mathcal`) and the accents (hat, bar, vector, dot, tilde, overline) can be told apart. A click still inserts the shape with its placeholders.
- A formula SVG follows a rename or move of the note it was made in: its file is renamed to the new note's name (`YYMMDD_<new name> formula <N>.svg`, the date and number kept where that name is free) with every link to it rewritten, and its `source=` names the new path. A move with the same name changes only `source=`; a folder rename does it for every note inside. A formula SVG whose name you changed yourself keeps its name, a plain SVG or a formula of another note is never touched, with "update links" off only `source=` changes, and a formula that cannot follow is reported while the note's rename stands (#721).
- The pictures of the user guide and of `docs/FEATURES.md` are made in a copy of the user guide instead of a made-up sample vault, and the tests use the guide as their demo vault (#728).
- **`file:` means the file name** (#744): `file:meeting` finds notes whose file name contains "meeting", as in Obsidian, in the search, the picker, boards and query blocks. It used to look for the front matter property `file`; write `[file:x]` for the property. A board lane that used `file:` says so in its header until its query is saved again.
- **`task-done:` and `task-todo:` follow the task marks** (#744, TASK-007): a task is done with the mark `x`, with a custom mark and the `✅ date` stamp, or cancelled (`[-]`); a task in progress (`[/]`) and every other custom mark is open.
- **Renaming a note fixes its links in canvases** (#744, EDIT-190, DRAW-017): when you rename or move a note (with "update links" on), the file cards and the `[[links]]` in the text cards of your `.canvas` files that point at it follow, as in Obsidian. Only those names change; the rest of the canvas file stays byte for byte, and a canvas is still read-only otherwise. The message counts the canvas among the files with new links; it no longer lists canvases that "keep the old name".
- **Test runs no longer leave `shale-*` folders in the temp folder**: the tests that did now remove their folders, and `scripts/land.sh` runs the tests with a temp folder of its own and fails the landing when anything is left in it (DEV-055, #751). Nothing changes for the app itself.
- **The file history is condensed in more steps**: a history kept on this computer keeps every version of the last day, one per hour for a month, one per day for six months, one per week for two years and one per month after that (before, one per day for ever). Restores, deletes and renames still stay (SYNC-067, #752).
- **One crypto library: `aws-lc-rs` replaces `ring`** (#758, ADR-0045). The TLS of the mail connections and the OAuth sign-in, the SHA-256 and SHA-512 digests and the check of update signatures now use `aws-lc-rs`, so a Shale build holds one implementation of its cryptography instead of two once the Matrix client joins. Nothing changes in what is accepted or refused; the update signature check keeps every test.
- **Posts keep bold, italic, code and code blocks**: the formatting of a Mastodon post (and of a formatted Matrix message) is shown and kept as Markdown in saved notes instead of being dropped (SOC-080, #761).
- **Embedded notes in the exports** (#766): `![[Note]]`, `![[Note#Heading]]` and `![[Note#^id]]` on a line of their own are now written out as the text of that note, section or block in the built-in PDF (also in a book), the LaTeX, the Word and the site export, as the reading view draws them: down to three levels, a note that embeds itself or a missing note, heading or block is a line of words. The embedded text counts for numbering of figures, tables and equations. A note slide in an image carousel of the reading view shows the note's name as a link instead of its first 12 lines.
- **The box "Include the books of their own as parts" is remembered** (#781, #773): changing it in the export dialog writes `print-include-books: true` into the book's top folder note (and removes the line when the box is off again), saved with the checked save and leaving the rest of the note as it was. The numbers in the editor and the reading view follow at once, because the book of a note now notices a changed folder note above it (`bibliography:` as well). A folder note that cannot be saved is left alone and a message says why.
- **The catalogue test ground checks ß in the whole PDF** of every export, and the sample note has ß words in its last heading and its bibliography (developer tooling, #784).
- **The `!` menu also opens after a list marker or quote marks**: `- !`, `1. !`, `- [ ] !`, `> !` and `> > !` open the menu of insert actions; after other text (`see !`) or after a letter, digit or punctuation (`Done!`) it still does not (EDIT-170, #785).
- **The Matrix chat view works like a chat app** (#787): the room list is on the left and scrolls, the chosen room is on the right, and a click on a room shows it in the same tab (Shift or middle click still opens a tab of its own). A **Filter rooms** field above the list (and in the sidebar's Chat pane) narrows it by name, ignoring case and accents. **Save to vault** on a message of a selection saves the whole selection.
- The Matrix SDK's encrypted cache of pictures and files is now limited when an account's client is built: 1 GiB in all, no file above 64 MiB, nothing unused for 30 days, cleaned daily. The files of the automatic archive bypass it.
- **Books print images from the web too**: the box **Include images from the web** of the PDF and LaTeX export dialogs now works for a folder exported as a book, and `shale export pdf <folder> --web-images` includes them as well (it used to say that a book keeps the links). A download that fails is a link with its alt text and one warning (EDIT-186, CLI-036, #804).
- **A type chosen for a property converts its value where that is safe**: in the edited card, `3` becomes a number, `yes` or `true` a checkbox, a single value a list of one item and an ISO date a date, in one undo step; any other value stays as written and the row says why (EDIT-182, #809).
- `export pdf --engine typst` no longer refuses a folder; `--template beamer` (Slides) with a folder is a usage error (CLI-037).
- **The automatic archive of a Matrix room writes one note per room and day, as a readable chat transcript** (#818): `Chat/<account>/<room>/2026-11/<room> 2026-11-27.md` (the room's name is in the note's name, so a link or its completion by name finds the right room; two rooms of one name are told apart by a short code). The messages are always in the order they were sent, also when an older page or a late message arrives, and read like a chat: each new sender starts a small heading with the time and the name (`#### 09:12 · Ben Weber`, which a link `[[Development 2026-11-27#09:12 · Ben Weber]]` jumps to), a message of the same sender within five minutes follows under it with only its time, the id of each message (`^m-…`) is at the end of its last line, replies quoted with `↩ Sender`, messages of a thread marked, `(edited)` at the end of the text, pictures embedded, files linked, reactions on one line. A day links the days of the room before and after it at the top and the bottom (`← [[Development 2026-11-26]] · [[Development 2026-11-28]] →`), and a day that appears between two others updates both. Notes saved by hand have the same layout. Notes of the layout with bold header lines are read and written again in the new one. Monthly notes of the first version stay as they are and still count as archived (no message is written twice).
- **The mail crypto tests run on macOS and Windows**: GitHub's check of `main` installs GnuPG (Homebrew's `gnupg`, Gpg4win's native one) before the tests, so the OpenPGP and S/MIME tests no longer skip there. Nothing changes in the app (BUILD-018, BUILD-039, #73).
- **The editor lays out a long note block by block** (#399, ADR-0035 step 1, EDIT-193): a typed key lays out the one block of the note it is in and finds the others again, instead of hashing and cutting the whole note for egui. On a note of 20 000 lines a key takes about 2 ms less (15 to 16 ms against 16 to 18 ms) and allocates 11 % less; what the editor shows and does is the same (cursor, selection, IME, folds, search and spelling marks). The windowed editor (steps 2 and 3) follows in later changes.
- **More of the dataflow diagrams are recorded from real runs** (`docs/dataflow/`): a sync with a conflict and a merge, setting Git LFS up, `git lfs pull` of everything, the export of a folder to a file, the cache sizes of the data-usage dialog, the state a vault saves when it is left, the numbered name of a second rescued copy, and a kept and a damaged update download. A driving test that needs `git-lfs` or `curl` now fails on the landing machine and in CI when the program is missing (`SHALE_REQUIRE_TOOLS=1`), instead of skipping. Developer tooling only (DEV-026, DEV-029, DEV-031, DEV-032, #419).
- **A screenshot of the mail player** (#593): the demo mail has a message with a sound attached, and the user guide's mail note shows the reading pane with its player (MAIL-240). The mail pictures show one more mail in the list.
- **Renaming or moving a note also fixes its `[[links]]` in the labels of canvas groups and arrows**, not only those in file and text cards; every other byte of the canvas stays (EDIT-190, #821).
- **One test run at a time on the machine**: `scripts/land.sh` holds a machine-wide test lock (`scripts/test-lock.sh`, `~/.cache/build-slot/test.lock`, `SHALE_TEST_LOCK`) around the runs of its tests, not around their compile, so a landing never runs its tests next to another test run; the holder is written to `<lock>.who`, and `history.tsv` records for every step whether the lock and how many build slots were busy when it started. Developer tooling only (FORGE-031, #829).
- **A landing records where the test time goes**: the tests are compiled and run as two steps (`nextest build`, `nextest run` in `history.tsv`), the JUnit report with every test's time is kept as the latest one, and `scripts/test-times.sh` prints the slowest tests, the time per area and the tests over 30 seconds. Developer tooling only (FORGE-032, #830).
- **The test stacks' `up` no longer waits for ever** when a container cannot start: it gives up after 180 seconds (`SHALE_ENV_UP_TIMEOUT`), prints the container's state, `podman start` output and log, and hints at `podman stop -a` for netavark/nftables errors; `land.sh` then reports the stack as down. Developer tooling only (DEV-095, #833).
- **A signature in an article of a Zammad ticket** becomes the line `-- `, which the editor folds like a mail's signature (ZAM-052).
- **The ignore rules of git sync cover the folders of the Zammad accounts**, not only `Zammad-Tickets/` (ZAM-011).
- **A private note is published only by `publish: true` or a ticked type**: e-mails, events, posts, chats, contacts and the notes of the people folder (and Zammad tickets) are no longer chosen by a folder rule or a tag rule, only by their own `publish: true` or when their type is ticked in Settings → Publishing. The page counts the private notes the rules hold back (SITE-056, SITE-058, ZAM-080, ZAM-081, #834).
- **The Matrix chat is part of every build** (the cargo feature `matrix` is on by default), so `cargo build` from source has it too; `--no-default-features --features typst` still builds without it, and the landing and CI checks keep that build compiling (CHAT-001, CHAT-008, ADR-0045, #843).
- **A check that reports every failure at once** (#859, FORGE-024; for people who work on Shale): `scripts/land.sh` now runs all its checks even after one failed and ends a failed run with every failed step, test and podman suite and the log file of each (`--fail-fast` keeps the old stop at the first failure; a landing still pushes `main` only when everything passed). `scripts/land.sh --check-only <branch>` is that check without landing, for a batch branch: it merges like a landing but never pushes. It writes the failed tests to `<git dir>/land/failed-tests.txt`, and `scripts/land.sh --rerun-failed <branch>` runs only those tests and only the podman suites that failed.
- **Batch mode is the rule for every orchestrator** (#859, FORGE-022; for people who work on Shale): the `lead` skill now has one local `dev/<name>` branch per orchestrator, lanes branching from it and merged back after review, `origin/main` merged into it whenever it moves, the batch checked as a whole with `scripts/land.sh --check-only dev/<name>` and **one** `scripts/land.sh dev/<name>` after the owner's go; with several orchestrators the owner may name a main orchestrator that merges the others' green tips and does the one landing.
- **PDF and LaTeX exports keep the size of a small picture in a line** (#861, PDF-030, TEX-031, EDIT-191): `an icon ![[icon.png|18]] here` (also `|alt|18` and `|18x18`, up to one and a half lines high) is drawn at that size, in proportion to the text, as the reading view and the editor draw it, and no longer at 0.9 of the line. A picture with no size or a larger one stays at 0.9 of the line.
- **`![alt|18](icon.png)` is read as a size** (#861, EDIT-052, EDIT-191): Obsidian's Markdown form takes the size from its label after a bar (also `|18x18`) in the editor, the reading view, carousels and the PDF, LaTeX and site exports; the size is no part of the caption. A label that is a number alone stays the alt text. On a heading line a small icon is measured against the heading's line, not the body text's.
- **Internal: the curl-based HTTP client moved out of the CalDAV code** into its own module (`src/http_curl.rs`), so the XWiki export can use it. Nothing changes for a person: CalDAV, the git forges, Zammad, social accounts, OAuth2 sign-in, link previews and the site publisher make the same requests under the same security rules (SEC-001, SEC-002, SEC-051) (#868).
- **The user guide shows what the two modes of the web clipper make** (#873): the note "Web clipper" has a picture of the notes that one page makes as **Article** and as **Whole page**, side by side (the article without the menu, breadcrumbs and banner; the whole page with them; the info box as a callout, the fold, the small picture and the row of short items). The picture is made by `docs/screenshots/regen.sh web-clip-modes` from a fixture vault whose notes came from the real extension and importer.
- **Zammad ticket notes are in month folders, like the imports** (#875, ZAM-045, ZAM-050, ZAM-053, ZAM-085): a ticket's note is `Zammad-Tickets/<year>/<month>/<number> <title>.md` and its files are in `Zammad-Tickets/data/<year>/<month>/<number> files/`. The month is the one the ticket was created in Zammad, never the day of the sync, so a ticket stays where it is. A note is still found by its `zammad-id` wherever below the folder it is. Nothing is moved by the sync.
- **A picture that was pasted into a Zammad mail stands in the text where it was pasted** (#875, ZAM-058): the article shows `![[…]]` at that place instead of after the text, and the file is not listed below it again. A repeated signature logo is still left out with its picture, and a picture over the size limit becomes the link back to Zammad at that place.
- **A landing fails when a change adds an evasion pattern** (`.ok();`, `cfg!(test)`, `#[allow(`, `#[coverage(off)]`, a bare `#[ignore]`) to a `.rs` file without a `// pattern-ok: <reason>` comment or a `pattern-ok: <rule> <path> <reason>` line in a commit message; `let _ =` and `_ =>` are only listed for review. Developer tooling only (DEV-060, #881).
- **A UI test run can reach only our test servers** (developer tooling, DEV-084 to DEV-087, #884): `tests/ui-env/ui-env.sh` runs the program in a pinned container on an internal podman network (no route out) with the test stacks attached by name and a fresh profile on every run, and checks that the fence holds. `docs/screenshots/regen.sh` now runs every picture with a fresh HOME and XDG folders, so the pictures no longer depend on the settings and accounts of whoever runs it.
- **When the UI tests run** (developer tooling, DEV-097, ADR-0060, #887): `scripts/ui-tests.sh` runs on demand only; `scripts/land.sh` and the Forgejo CI do not run it (they run the suite `ui_env`, the tests of the fence and the runner). `tests/ui/README.md` explains how to run it, read its report and add a scenario.
- **The Unlinked notes view and the search words `orphan` and `no-backlinks` leave out the notes of outside sources** (#891): the folders that a sync or an import fills (saved chats, Zammad tickets and contacts, the web clipper's folder, the folder of the last import, saved posts) are named by one function from your settings, and what is below them is not listed, so your own unlinked notes no longer get lost among thousands of mails and tickets. The view says in one line how many notes it left out. Your own address book is not one of these folders (NAV-072, NAV-076, QUERY-031).
- **Ctrl+J / Ctrl+K choose hits from the sidebar search box** (#893): while the search box (Ctrl+Shift+F) has the keyboard, they select the next / previous hit one by one, as in the pickers, you can go on typing, and Enter opens the chosen hit. ↓ still moves into the list, where Ctrl+J / Ctrl+K stay block keys (NAV-076, NAV-007, NAV-008).
- **Shortcuts on AltGr keys have another default on keyboards that need AltGr for them** (#900): Split right (`Ctrl+\`) is `Ctrl+F6` on German, French, Spanish and Nordic keyboards, Next attachment of the mail view (`]`) is `N` on those and on Italian ones, and on a Mac Back and Forward (`Ctrl+[`, `Ctrl+]`) are `Ctrl+Alt+Z` and `Ctrl+Alt+X` there. Windows cannot press Ctrl or Alt with an AltGr sign, and elsewhere AltGr is an awkward reach for a shortcut. A key you set yourself is never changed; the keymap view and the keymap web page show the default of the layout you chose (KEY-069).
- **The keymap draws the Mac layouts of German, French and UK** (#901): on a Mac (or with the system set to macOS) the German, French and UK keyboards show the signs where a Mac types them, for example `[` on Option+5 of a German Mac and on Option+Shift+( of a French one, with the mark and the line in the key's panel that say so. The keymap web page does the same for macOS. The other layouts use the PC table on a Mac as before (KEY-070).
- **The dev dashboard shows the build slots, the memory and the disk**: `scripts/dev-metrics.sh` also exports who holds each build slot and who waits in which position (and for the land lock), wait and run times from `timing.log`, zram's real RAM use next to the swap stored, the watchdog's stops, and the size of every worktree and build cache (measured by a niced background job at most every 30 minutes); `tools/grafana/shale-landing.json` has the rows "Build slots and queue", "Memory" and "Disk". The "Disk" row also shows the build drive's used and free space and per-drive throughput, IOPS, write latency and discards (variable `Drives`, default the root SSD nvme0n1 and the build SSD sdc), and "Disk busy" follows that variable. Developer tooling only (FORGE-016, #902).
- **The web clipper extension is version 0.2.0** (it was 0.1.0 in the test builds, before the Firefox fix and the other clipper changes). From now on its version goes up whenever `extension/` changes after a release: a release stops otherwise (CLIP-088, BUILD-049, #912).
- **`tests/nfs-env/nfs-env.sh up` has the time limit of the other test stacks** (`SHALE_ENV_UP_TIMEOUT`, 180 seconds) and checks `sudo -n` first: when sudo would ask for a password it stops at once and says `sudo -v` first, instead of hanging on an invisible prompt. Developer tooling only (DEV-095, #915).
- **Symbolic links in a vault are shown in the file list, no longer skipped silently** (VAULT-008, #925): each link (on Windows also a junction) is a row with a link icon, the badge "link" and the note "not followed" with the target it points to. Shale still never follows a link and never writes through one.
- **The vault is watched by the system instead of being rescanned every 3 seconds** (inotify, FSEvents, ReadDirectoryChangesW). A change made by another program shows up as soon as the system reports it; a slow poll every 30 seconds stays behind it. On a network share, when the watcher cannot start, or after it fails, the 3 second poll remains. An overflow of the system's event queue makes a full scan at once. Conflict copies work as before (VAULT-005, DATA-002, NET-020, NET-021, #926).
- **The spec is checked against the test names**: a test function named for a spec row that does not exist, and an `untested` row without a reason, now fail the test run, each failure named (DEV-096, #929).
- **PDFs and pictures go to Git LFS too**: with git sync, `pdf`, `png`, `jpg`, `jpeg`, `webp`, `gif` and `bmp` files are stored in Git LFS like sounds and videos (small ones as well; SVG stays plain git). Vaults that already use LFS get the new lines with their next sync; pictures and PDFs already committed as plain files stay as they are until they change, and the published-site repository keeps media only. A PDF that is still a pointer file says "Not downloaded — Download" in the reading view (SYNC-096, SYNC-097, SYNC-098, #930).
- **The LFS button and setting say what they cover** (#936): "Store media with Git LFS" is now "Store pictures, PDFs and media with Git LFS" and "Download media files after every sync" is "Download Git LFS files after every sync".
- **The Trash is a tab, folders restore whole, and the trash can be emptied at once** (#937, VAULT-056, VAULT-059, VAULT-060): the Trash opens as a tab with an icon in the sidebar (like Unlinked notes) instead of a dialog; the entry "Trash…" in the file list's menu opens it. A folder you trash is kept whole with a small note of where it came from and is one row with **Restore folder**; its files can be opened and restored one by one. **Empty trash now…** counts what is in the trash, asks, and removes it for good. Items show their size. Folders trashed by an older Shale are still listed by their files.
- **A key typed into a long note no longer parses the whole note again** (#953, #399, ADR-0035 step 2, EDIT-194): when a key lands in a line of plain prose, the index of the note (its links, tasks and tags), the links the editor draws and the fold blocks only move what lies after the line, instead of being found again in all 20 000 lines, and the editor looks for its folds once per key and not three times. Typing a `[`, a `#`, a fence, a comment mark, a line break in a list or a heading, or anything in the front matter parses as before, so what is shown is the same.
- **The numbers of the headings, the images from the web and the formatted blocks of a long note are kept between keys** (#953, #399, ADR-0035 step 2, EDIT-195): a key typed into plain prose moves the places of the heading numbers and of the web links after it instead of finding them again in the whole note, the width of a heading number is measured once, and a block of the note that did not change is found by its text where it lies and no longer copied. What is shown is the same.
- **Ctrl+Z in a note undoes typing through the note's history** (#953, #399, ADR-0035 step 2, EDIT-196, owner decision): without vim mode, Ctrl+Z, Ctrl+Y and Ctrl+Shift+Z walk the same history as the program's own changes and vim mode's `u`, instead of the text box's own copies of the whole note. Typing, pasting and deleting that rest for a second are one step, as before; the steps of typing are now kept in the note's history like the others, so they survive a restart for the retention time (30 days).
- **A Paperless-ngx test stack**: `tests/paperless-env/paperless-env.sh up` starts Paperless-ngx 3.5 with Valkey and SQLite in podman on `127.0.0.1:18100` and seeds 14 fictional documents (accents, quotes, markup-like and very long titles, several types, correspondents and tags, one duplicate); `up office` adds Tika and Gotenberg. The suite `dms::env_tests` runs in `scripts/land.sh` when its files change. Developer tooling only (DMS-006 to DMS-009, #966).
- **Shale's own save no longer starts a scan of the vault folder** (#977, NET-023): with the system's file watching, the event for a note Shale has just written is recognised by its file stamp (the one the index holds, compared as the scan compares it) and dropped. A change by another program, a deletion, a rename, a new file, a folder or an event with many files is still scanned. The times of the saved note and of its folder in the file list are updated at the save.
- **Internal: the generic services moved out of the mail and social code into the core.** The OAuth loopback listener and PKCE, SHA-256 and the other digests, base64 and form encoding, random ids, today's date as a name, HTML to Markdown, the picture cache and the public media download each have their own module now, and the keyring layer no longer knows calendars. Nothing changes for a person: the same sign-ins, caches and downloads run under the same rules. This is the first step of moving sources out of the program (EXT-040, #984).
- **The clock and the time zones are a core module** (#985, EXT-041): `calendar::time` (now, today, the frozen test clock, civil dates, the computer's zone and named zones from TZif data) moved to `time.rs`, with the POSIX TZ rule parser beside it, so other code and later add-ons use the clock without the calendar. No behaviour changes.
- **Internal: an extension will never be given a password or a token.** The program now has a connection service of its own: it checks which servers an account may reach, adds the account's login to an HTTP request itself (and refuses a request that tries to set one), and can open a mail connection, sign in and hand over only the finished stream. The social accounts' API requests already go through it; nothing changes for a person (EXT-018, EXT-042, #986).
- **The sources of the search and of the notifications are registries** (#987, ADR-0056, EXT-043, EXT-044): notes, mail, posts and chat (search) and tasks, calendar, feeds, mail, chat and the focus timer (notifications) are registered under keys `shale/<name>` instead of being listed in `enum`s and `match`es, so a later extension adds a source without editing the core. Nothing changes for you: the prefix letters, the default selection and every notification setting read from your settings file as before.
- **The caches of the data usage and the saved tabs of sources work through the extension registry** (#988, ADR-0056, EXT-045, EXT-046): each cache is an entry under a key `shale/<name>` that says where its data lives and how to measure and clear it, so the caches of an extension can be listed the same way later. A tab of a view that this Shale cannot show (an extension that is not installed) is no longer dropped when Shale saves your tabs: it is kept and comes back when the extension does. Nothing else changes: the Data usage dialog looks and works as before and your saved files load unchanged.
- **The sidebar items of Calendar, Mail, Feeds and Chat are registry entries** (#989, ADR-0056, EXT-047): each source adds its icon, its main view and its right-sidebar pane by registering an entry under a key `shale/<name>`, instead of a variant in the core `enum Item` that every new source had to edit. Nothing changes for you: the ribbon and the right menubars look and order as before, and your saved sidebar layout loads unchanged.
- **The main views, dialogs and panels of Calendar, Mail, Feeds and Chat are registry entries** (#989, ADR-0056, EXT-047, EXT-065 to EXT-067): each source adds its tab view, its open actions (a day, an event, a mail, a post, a room), its dialogs (the account settings, the event dialog), its panel in the right sidebar and the key scope of its view by registering an entry under a key `shale/<name>`, instead of variants in the core `enum`s that every new source had to edit. Nothing changes for you: the tabs, dialogs and panels look and work as before, and your saved tabs, sidebar layout and keybindings load unchanged.
- **The key actions of Mail and Chat are registry entries** (#989, ADR-0056, EXT-067, EXT-080): the actions of the mail view (`mail.*`) and of the chat's input box (`chat.*`) are registered under core keys (`shale/mail_reply`, `shale/chat_bold`, ...) instead of being variants of the core's action list, so a source that is not built in can register its own key actions, with its label, default keys and scope. The names in the keymap file, every default and every conflict rule are unchanged, and the keybindings list and the keyboard view show the same actions. A binding stored for the action of an extension that is not installed is kept and written back unchanged.
- **Extension settings and secrets have a place of their own** (#990, ADR-0056, EXT-048, EXT-049, EXT-063): the settings of an extension will be a table `[addons.<id>]` of the settings file, described like every other setting, and an extension that is not installed keeps its table when Shale saves the file. The passwords and tokens of mail, chat, feed and calendar accounts move on first use to one keyring layer, `shale-addon/<id>/<account>/<name>`, which only Shale itself reads; the entries you have keep working and are moved when they are read. The notification policy of an extension's source is a keyed entry of `notifications.extensions`. Nothing else changes for you.
- **A new top-level module that is in no feature set of the lines-of-code report is found at once** (#997, DEV-063): `sh .forgejo/scripts/check-loc-featuresets.sh` names the module and `tools/loc-report/featuresets.toml` without compiling, and `scripts/land.sh` runs it, so the failure no longer shows only in the late batch check (DEV-044). Developer tooling only.
- **A cleanup never trashes a file that another note still links to** (ZAM-119, ZAM-120, ADDON-032 to ADDON-034, ADDON-037, ADR-0063, #999): the Zammad retention checks the link index before it trashes a ticket's file. A file that a mail, a person's page or another ticket also links to moves to `addons/shared/data/<year>/<month>/<hash>.<ext>` (copied, checked by size and SHA-256, every link in every note rewritten with the engine of rename, display text kept and the old file name added to a link that had none, the original removed last, so a crash loses nothing). *Delete* trashes the note and the files only it linked; *Anonymize* removes the ticket's own links and the file names and keeps a shared attachment in the vault. `shared` is a reserved name below the addons folder (no source folder may be called so), and Data usage lists `addons/shared/` as Shale's own.
- **A file that a private note links counts as private** (#999, ADR-0063): the push check holds a picture or PDF that a ticket, mail or other private note links, wherever it lies (`z_media/`, `addons/shared/`), and publishing does not copy it with a public note that shares it, unless the private note is published too (ADDON-036). The Git LFS media patterns cover `addons/shared/` like all other folders (SYNC-101), and publishing copies the files a note links also when they lie outside the note's folder (SITE-097).
- A `.txt` or code file no longer opens in the system's program from the file list; it opens in a tab, with a button **Open in default program** (a file that is not text after all still goes to the program).
- **An embedded `.html` file shows its highlighted source and an Open button, and is never rendered** (#1003, LINK-027): alone or as a slide it shows its highlighted source and an Open button (with #1002's text files).
- In the editor a carousel slide that has no preview there (a note, a web page) is a strip with its name, so the buttons stay.
- **The addons move is fast in large vaults** (#1014, ADDON-038): it scans the vault once and rewrites every link in one pass at the end, not once per note and file. Each file still moves with its line in the journal, so an interrupted move resumes as before.
- **The chat archive folder and the clip folder are converted once, for all vaults** (#1015, ADDON-039): at the first start of this Shale, an older value such as `Archive/Chat` becomes its last name (`Chat`, below the addons folder) and is never read as a folder of a vault again. A vault that is not moved yet finds its old chats and clips by their type, so a folder of its own named `Chat` is no longer taken for a source folder (no ignore rule, still in the Unlinked notes). The move of a vault no longer changes these settings; loose files of a customised old chat or clip folder that no note links stay where they are.
- **Extensions on Windows and macOS (not yet checked on either)**: on Windows an extension's helper can now start in the AppContainer. Its own data folder `<data>/shale/addons/<id>/` keeps a permission for the container (read, write, delete, for good, checked and repaired at each start) instead of a label that every low-integrity program would share; no other folder is allowed this. On macOS the helper's profile no longer reads `/Volumes` (your other drives). Both are written and tested as decisions and profile text only, so extensions stay switched off on these systems until they are run on a real Windows and a real Mac (EXT-031, EXT-068, EXT-069, #1019).
- **The contract of the Zammad add-on and the host, completed** (#1020, EXT-096, EXT-101, EXT-102, EXT-104, EXT-105): protocol 1.1 now carries the account's record (the host's name, address and folder and the schema values, never a secret) and the age limit of the fetch with `sync`, `invoke` and `usage/prune`; `usage/prune` names the account and the vault; an account's removal is the `account_removed` action; a sync result carries the counts of the run and the rights the token lacked; a custom attribute can be a truth value (kept as the bare `true` or `false`). The Zammad add-on keeps what it needs to anonymize a ticket (the names, addresses and phone numbers of its people) in its own data folder, so the retention no longer asks Zammad, names its files `<article>-<attachment>-<name>` as before, sends a note that is too big for one message in parts, and tells the host the hash of its manifest. Nothing in the app uses it yet.
- **Zammad is an add-on now** (#1020, EXT-106 to EXT-108): the tickets of your helpdesk are synced by the add-on `shale-source-zammad`, which ships next to the Shale program (inside the app on macOS) with its manifest, and you switch it on in Settings → Add-ons → Zammad. On Linux it runs in the sandbox of every add-on with no network of its own (it reaches Zammad only through Shale, which adds your token); on Windows and macOS it runs inside the program for now (#1046). The tab Settings → Zammad is gone: the accounts, their queries and their folder are on the add-on's page, drawn from its manifest.
- **An install of the built-in Zammad moves over by itself, once**: at the first start your accounts become accounts of the add-on (the account name stays its id, so the notes and their folder stay as they are), each token moves in the keyring to `shale-addon/zammad/<account>/token` (the old entry goes only after the new one reads back), the files Shale remembered of the syncs and the retired tickets move to the add-on's folder, the settings of the vault (the computer that syncs, the salt of the pseudonyms) move to the add-on's keys, the retention settings become the table `caches.addons."zammad/tickets"`, and the add-on is switched on and may write into the vault, since you allowed the sync before. A part that cannot move (a keyring that refuses the new entry) keeps its old data and is tried again at the next start.
- **The first note an add-on writes into a vault asks you** (EXT-020, EXT-033): a window names the add-on and the folders it would write into, with Allow and Not now; Allow is kept with the vault and **Revoke** in Settings → Add-ons takes it back.
- **The cleanup of the data usage asks the add-on** (USE-029, EXT-102): the retention of the Zammad tickets (keep for N months, move to the trash or anonymize, the yes it waits for, the fetch window) is the table of the add-on's cache, and the scheduled cleanup, a change of the setting and "Clean up now" send the add-on one `usage/prune` for each account; the notes are retired by Shale. The row "Zammad sync state" and the line of the retired tickets are gone; the add-on counts its own files in its row.
- **Two add-ons whose note layouts collide are not started** (EXT-095): an identity, hash or frozen key that is another's, or lies inside another's prefix, is refused with the reason.
- **Registries keep what they cannot read, and grow without a limit** (#1029, ADR-0056, EXT-050 to EXT-052): a notification of a source that is not installed (the list of recent notifications) and the clean-up record of a cache that is not installed no longer make the whole file unreadable; they stay in the file as they were and come back when the extension does. The search over everything has no fixed number of sources any more, a click on a notification of an extension opens that extension's view, and a saved tab of a view that is not installed stays with its pane when other panes open or close (it moves to the neighbouring pane with its pane, not to the last one). Nothing changes for you as long as every extension is installed.
- **Extension API: more of the host-opened connections** (EXT-060, EXT-061, EXT-062, #1030): the host can open SMTP and plain TLS streams for an extension (signed in with the account's own login, which the extension never sees), hands a stream's bytes to the helper process over the protocol channel itself (`net/data` with acknowledgements, no port or socket for the sandbox to allow), and answers the `net/connect` and `http/request` requests of an extension. The Zammad client now sends its requests through the host's connection service. No visible change yet: the first extension that uses it comes later.
- **CalDAV and the mail code now connect through the host's connection service** (EXT-084, EXT-085, #1030): the CalDAV client sends its requests (discovery, reading, saving, deleting) through `connect::http` with the account's login added there, and the mail sync, the live watch and the mail sender open their IMAP and SMTP connections through `connect::stream` for the account's own server, so the built-in sources and an extension share one path. No visible change: the same messages, redirect rules and sign-in retries as before.
- **A refused password is reported as such when the server cuts the connection** (EXT-084, #1030): a CalDAV server that answers a wrong password with a 401 and closes before it has read the request, which curl reports as a broken connection, now gives "the server refused the user name or password" again.
- **Add-ons are kept apart on Windows and macOS**: on Windows each add-on helper runs in an AppContainer profile of its own (`Shale.Addon.<id>`), so it cannot reach another add-on's data folder (EXT-078, #1031). On macOS the profile of an add-on helper allows only a short list of system services and lets it connect out, never listen (EXT-079). Neither was run on a real Windows or Mac yet, so add-ons still do not start there (EXT-031).
- **The guide's Matrix walk-through uses a made-up university**: the page is now "Matrix at Northfield University" (server `matrix.northfield.example`) instead of naming a real organisation; the README, the feature list and the guide's links follow (CHAT-014, #1032).
- **An add-on's permission to write names the folders**: the question "Let <add-on> write notes into this vault?" now lists every folder the add-on will write into (each account folder and each kind-of-note folder, with your renames, for example `addons/Zammad-Tickets` and `addons/Zammad-Kontakte`), Allow stores exactly those, and Settings → Add-ons shows them. A note for a folder that is not on the list (a kind of note an update adds, a folder you renamed, a new account with its own folder) is held and Shale asks again, naming only the new folders, while the notes for the allowed folders are written. A permission with no folder now covers nothing instead of the whole vault. Shale also refuses a note folder that lies inside, or holds, a folder another add-on or a part of Shale writes into (EXT-120, #1060).
- **The Zammad account form says what it does** (#1094): *Look back days* is gone (the overlap of a sync is one day; an old value in your settings is ignored and kept). In its place *Only tickets updated in the last (days)* limits an account to recent tickets, counted from the ticket's last update and back from each sync (0: no limit; the shorter of it and the fetch window in Settings → Data counts, and a note that exists is never changed by it). The limit is part of the search, so the question before a first sync and the preview count what is fetched. Each query row has a **Preview** button (the count and the first titles, or Zammad's own error, asked in the background). A query whose search text you change, or a limit you widen, fetches its tickets completely once; a narrower limit fetches nothing again.
- **No rule IDs in texts you read** (#1094): help texts, messages, dialogs and the comments of the settings file no longer end in the number of a spec row that nobody but the developers can look up; a test keeps it so.
- **Git hardening**: Shale runs no hook, file system monitor or signing program of a repository: every git call it makes sets `core.fsmonitor`, `core.hooksPath`, `commit.gpgsign` and `core.untrackedCache` itself. Whether a folder's own `.git` is used is now kept in Shale's data folder for that very `.git`, not inside it, so **a vault whose repository was accepted before is asked once again** ("Use git sync?"). The question shows the address of `origin` and lists the settings and hooks that start programs. Until it is answered, and after "Don't sync", no git runs in that `.git` and the versions of the notes are kept outside the vault; Settings → Sync has "Review and use it…" to decide again (SEC-029, SYNC-076).
- **Publishing asks once for an address**: the publish address comes with the vault's settings, so Shale asks on this computer before it first publishes to an address, and `shale publish site` stops until it is repeated with `--confirm-target`. Typing the address in Settings → Publishing counts as the answer (SEC-030).
- Every external program is now started in one place that either confines it with a policy (files, network and ports, a CPU, file-size and memory budget, a clean environment; Landlock and a network namespace on Linux, `sandbox-exec` on macOS) or names why it runs unconfined. A test keeps the list of programs that still run unconfined from growing (SEC-060).
- Settings → Help shows whether the programs Shale starts are confined on this system, and the first program of a session that could not be confined raises a notice that names it (SEC-061). Windows programs are confined for writes only (see the Windows entry).
- **Windows: programs run at a low integrity level.** The programs Shale starts on outside data (those with a confinement policy) now start through Shale itself, which lowers its own token to the low integrity level, drops its privileges and ends the program when Shale's helper ends. A confined program can no longer write outside the work folders of its policy. Only programs whose write folders are all temporary folders are confined this way (the low label that lets a program write there stays on the folder); a program that writes in another folder, such as the vault, the TeX tree or the GnuPG folder, still runs unconfined, and the notice says why. Reading files and the network are not confined on Windows yet; Settings → Help says "partly confined". The `/dev/null` device that the policies list for Linux and macOS is not a write folder on Windows and no longer keeps every program unconfined: low integrity now applies to every program whose write folders all lie in the temporary folder (SEC-060, SEC-061, ADR-0055).
- `curl` runs in the sandbox for every download and request of Shale (the update check, downloads, CalDAV and Matrix uploads, link previews, the TeX Live and CTAN mirrors): it reads the system and the certificates but nothing of your home, so no `.curlrc` or `file://` address can reach your files; it writes only the folder of its output file, connects only to the port of its address (and to your proxy's), and gets an emptied environment that keeps the proxy and certificate variables (SEC-060).
- The install and update of the managed TeX Live run confined: unpacking the installer's archive writes only the installer's folder, `install-tl` and `tlmgr` write only the TeX Live folder and a private temporary folder and connect only to the mirror, and the TeX probes (`kpsewhich`, `luaotfload-tool`, the check of a TeX, docstrip) write only the folder they work in (SEC-060).
- **Git sync checks links out as plain files**: every git call of Shale sets `core.symlinks=false`, so a symbolic link that arrives from another computer (a `z_media` that points out of the vault) becomes a plain file holding its target instead of a link. Saving a note or another vault file now fails when the file itself is a link, as it already did for a link in a folder of its path, and the other writes of Shale into a vault (rewritten links, a conflict copy, formula SVGs, the tag list, the history id) never follow a link (SEC-056).
- **OpenPGP signatures of mail are checked in a throw-away GnuPG home**: Shale exports your public keys and their trust from your GnuPG home once per check, imports them into a temporary home and verifies the message there, so a crafted message can no longer make `gpg` write into your own home (trust database, key imports, random seed). The verdicts and trust levels are unchanged (SEC-063). With a big keyring this is fast: the filled home is kept (and copied for each check) until your keys change, it follows the `trust-model` and `trusted-key` lines of your `gpg.conf` (nothing else of that file; a `gpg.conf` over 64 KiB, unreadable or not text is ignored), and it leaves no agent or socket behind (SEC-063).
- **On Windows, programs Shale runs on outside data now run in an AppContainer where they can** (the Word import, the video and sound player, `curl` for downloads): they read only the files they are given (their install folder, the file they work on, their work folder) and have no network unless their job needs one, instead of only being kept from writing elsewhere. Shale gives the container access to those paths for the time of a run and takes it off again afterwards, also after a crash (at the next start). A program that cannot run in a container (the screen recorder, the LaTeX compile, the Word export, which reads your vault, gpg) keeps the low integrity level, and where Windows refuses to make the container Settings → Help says "AppContainer is not available" and why (SEC-060, SEC-061, ADR-0055). A CalDAV or CardDAV server on your local network (a private address) is reached with the container's local-network permission instead of the internet one, chosen by the address the request really goes to; a server on this computer (127.0.0.1) keeps the low integrity level, because a container cannot reach the loopback without a setting for the whole computer that needs administrator rights. Linux and macOS are unchanged. When the profile folder of the person is unknown (a service account without a home), no AppContainer is used and the program runs at the low integrity level ("AppContainer not available: the profile folder is unknown"), because no folder could be told from the person's (SEC-060).
- A Windows program whose only write place was `/dev/null` is no longer counted as writing outside the temporary folders, so the programs with a temporary work folder are now confined at all (before, none was).
- On Windows the container's permissions are narrower and kinder to your files. A program's own folder gets a read permission as a whole only when it looks like that program's install (a Scoop, WinGet or `AppData\Local\Programs` folder, or a folder named like the program); a `pandoc.exe` or `ffmpeg.exe` that sits in `AppData`, Documents, Desktop or Downloads, or in a folder of more than 20 000 files, runs at the low integrity level instead, and the notice names why. The container's permission touches your own file for the length of a run: a read entry on the input file for the profile `Shale.Confined`, taken off afterwards (or at the next start of Shale after a crash). A file whose permissions you cannot change (a read-only share, another owner's file, a network drive) no longer fails the run: the program runs at the low integrity level ("cannot give the container access to ..."). A CalDAV server behind a proxy is reached by the capability of the proxy's address, not the server's; a proxy on this computer keeps the low integrity level, and a server name with several addresses is pinned to the first one (SEC-060, SEC-062, ADR-0055).
- A folder counts as a program's own install only when its name is the program's or continues with a separator or a version (`ffmpeg-7.1`, `pandoc_3`, `curl8`), so a short name such as `tar` or `git` no longer matches `target` or `github-backup` (SEC-060).
- **Calendar files and board notice written link-safe**: the local calendar files and the note behind the board's `file:` notice are no longer written through a symbolic link, so a link planted in a synced or imported vault cannot make Shale write outside it (SEC-056). A calendar file inside the open vault is checked from the vault root, so a linked folder of the vault is refused too.

### Removed

- The built-in Zammad (`src/zammad/` as part of the program, its settings tab, its keyring functions and its fields in `config.toml`); `caches.zammad_*` and `zammad_accounts` are read once for the move and then dropped from the file. Its code (`src/zammad/`) is deleted from the source too: the notes it wrote are kept as golden files that the tests of the add-on compare byte for byte (EXT-097, EXT-109).

### Fixed

- **On Windows and macOS a file picked as `…\Videos\a.mp4` is a library link even when the library folder was set as `…\videos`**: the letter case of the folder's parts no longer matters there (MEDIA-020, #517).
- **The vault check for other systems also lists names that differ only in Unicode normal form** (a name copied from a Mac next to the same name typed elsewhere), as it does for names that differ only in letter case; the second one gets a number when renamed (VAULT-028, NET-014, #518).
- **Opening a folder as a vault no longer writes `.shale/tag-words.json` into it**: the learned tag words stay in memory until the vault has a `.shale/` folder of its own, and are saved then (VAULT-033, TAG-003, #595).
- **Citations and references in table cells of the reading view** (#667): a citation, a reference or a hidden label in a table cell is drawn as in a paragraph, in the style and the words of the note.
- **A flaky test of the restart after an update** (UPD-019) no longer reads the restarted program's output before it is written; no change for the app itself (#694).
- **The ✕ in the title bar of a dialog shows the pointing hand**, like every other button; before, the mouse cursor stayed an arrow over it. Dialogs now draw their own title bar (a dialog is moved by dragging its title bar or any part that no widget takes) (#696).
- **`[@key](url)` is a link, not a citation**: a link whose text starts with `@` was read as a citation (the editor marked it, and the exports formatted it). The scanner now follows ADR-0039 rule 5 in every export: TeX, built-in PDF, site and Word (#701).
- **My dependency chain** lane (#726): it was empty on a board with exclusive lanes, because the other lanes had taken its cards. A lane can now be **shared** (`cards: shared`, a checkbox in its settings): it shows every card it matches, whatever the board's card mode, and neither takes cards from the other lanes nor loses them, wherever it sits. The preset is shared; old boards load unchanged.
- Copy as image on a formula keeps its clipboard connection for the life of the program, so the picture is not lost on X11 and Wayland when nothing else keeps it (#732). A new `scripts/clipboard-test.sh` tests the real clipboard on a private X server.
- **A `#tag` or a task inside a `%%…%%` comment no longer counts** (#747): the tag list, the tag pane, the tasks panel and the editor's tag colour skip what a comment holds, as Obsidian does (a link in a comment was already skipped, #735).
- **A chapter of a book shows the numbers the export prints**: in the editor and the reading view, a heading of the second chapter is `2.1` (not `1.1`), a chapter of a part, an appendix chapter and the chapter's title line count as in the PDF and the LaTeX export. A note outside a book is numbered from 1 as before (#749).
- **A TeX, pandoc or import program that a job started is killed with everything it started when the job is left abnormally**, not only on cancel and timeout; the tests' fake engines no longer outlive their tests (DEV-056, #755).
- **The LaTeX book export leaves out comments** (`%%…%%`) and block ID markers, as the other exports do.
- **A placeholder in a LaTeX starter note counts as missing**: a field that still holds `<Title>` or another placeholder of a new document from a template is no longer a value for the fit check (the kind is marked with a warning sign) and the export dialog names the fields that still hold one; exporting stays possible. The placeholder of the reviewers of a thesis is `<Reviewers>`, so it is no longer split into two reviewers (#767).
- **The HsH thesis template exports without a Fachgebiet**: a note without `group` failed with "There's no line here to end"; the empty line of the title page now holds an empty box. An empty Matrikelnummer no longer leaves a ", " after the name on the title page and in the declaration, and the label of an empty supervisor or start date goes with its value. Faculty and degree programme are required fields now (the title page says "im Studiengang" and prints the faculty). The template test ground exports every kind once more with only the required fields set (#768).
- **The catalogue templates no longer show empty fields as errors or fixed defaults**: an optional field left empty prints no template error text, no lone label and no dangling comma, and no date is tied to a year (#769).
  - Hagenberg: degree programme and place of study are required (the template printed "not specified!" in red); the submission date is today unless given, the month of the affidavit is spelled out (the date language packages `datetime2-english` and `datetime2-german` are installed with the set), and the affidavit is no longer "Chapter 1".
  - MIT: department, degree and supervisor with title are required; no "Accepted by:" line without an acceptor; the degree month and year follow the date when they are not given.
  - DHBW Mannheim: the subtitle follows the title instead of becoming "Thema B"; "Thema B" is a field of its own.
  - TU Dortmund, TU Dresden, Stuttgart (cover and dissertation): links have no frames in the contents and the text.
  - Stuttgart cover: "Beginn am", "Beendet am", examiner and advisor are left out together with their value when empty.
  - Stuttgart dissertation: the fields its title page cannot do without are required.
  - kaobook: "Contents" is no longer listed in the table of contents.
- **A note too long for a poster, a scientific poster, an announcement or a leaflet is said**: the export dialog marks the kind with a warning sign and says how many words the note has and how many the kind holds; a PDF with more pages than the kind has, and TeX's "Dimension too large", say that the note is too long instead of cutting the note off silently or leaving a TeX error (#770).
- **The poster of the TU Darmstadt templates no longer runs its text into the logo box**: the university logo is in the head of the title, and the department logo makes room below it (#770).
- **TU Darmstadt documents**: the number column of the contents grows with its numbers, so 13.12 no longer runs into its title; the doctoral thesis of an English set has an English cover; the warning about a missing logo says that the grey rectangle is the placeholder for it and where to choose the logo (#771).
- **A dead CTAN mirror no longer fails "Install its TeX packages" (and the TeX Live install and update) at the first press**: when the mirror that the default download address picked cannot be connected to, Shale asks again for another mirror, three times in all, and the message then says that trying again may help. A download address of your own (a local mirror) is tried once (#772).
- **Hochschule Hannover thesis: ß prints as ß**: a title, heading or text with ß (such as "Größe") came out as "GröSSe". The template is written for pdfLaTeX and Shale compiles with LuaLaTeX; the HsH thesis set now uses the same Latin Modern fonts in a form LuaLaTeX reads correctly. The small word mark on the HsH slides' title slide is the template's own design (its example looks the same) and stays (#776).
- **A scientific poster with too much text now says so after the export**: with the current TeX Live the compile no longer fails with "Dimension too large", it makes one page whose last boxes are drawn below the page edge, and nothing said that the note is too long. The export now looks at the PDF, and when a one-page kind (poster, scientific poster, announcement, leaflet) draws text outside its pages it warns that the note is too long for the kind (#783).
- **Esc closes one layer at a time**: a picture or video shown fullscreen over a card's peek, a pinned peek or a link preview now closes first on Esc, and the next Esc closes the peek or preview (before, the peek took the key and the fullscreen view stayed). The same order holds for the dialogs (KEY-062, #786).
- **The properties card comes back and has a marker for its height**: the card of a note's properties in the editor has no fold marker any more that turned it into raw YAML for good. A card taller than a few lines is clipped, and its marker (shown in both states) switches between the clipped and the full card; the raw lines open by editing in the card and fold back to the card when the cursor leaves (EDIT-084, #788).
- **Citations in table cells with an escaped pipe** (#790): a table cell that has `\|` (or an escaped backtick) in it now gets its citations, references and hidden labels in the reading view like any other cell, and shows the pipe as one.
- **An SSH address with a port keeps it**: the sync wizard dropped the port of `ssh://git@host:2222/owner/repo.git`, so the host question named only the host and the remote talked to port 22. The port is kept in the remote and shown in the question (SYNC-085, #791).
- **A click in a link preview made the editor lose the keyboard**: the release of the click took the focus away from the editor, which closed a preview that was meant to stay open (EDIT-168, #794).
- **Word export of `align` and `\tag`** (#801): the environments `align`, `gather`, `equation` and `split` come out as equation arrays in Word, and the label of `\tag{1}` is kept as `(1)`.
- **Test runs no longer fill the temp folder**: the first test folder of a test process removes the folders of finished test processes (`shale-<tag>-<pid>-<n>`, older than 10 minutes; a folder kept by a failed test stays for a day), so `cargo nextest` no longer leaves tens of thousands of folders behind (#802).
- **Verifying this device with another device no longer stalls** when the other device (Element X on a phone) accepts the request and waits: Shale now starts the comparison of the seven pictures itself once the request is ready (and when it accepted a request, after a moment if the other side starts nothing), follows the verification until it ends, and tells a device that cannot compare pictures in words (#803).
- **Tests that failed once under heavy load**: the history list test, the TeX install progress test and the waits of the TeX UI tests wait for their condition instead of a fixed time or number of frames, and a test run's home folder in the temp folder is told to be in use by a lock its process holds, so a cleanup (`scripts/clean-test-homes.sh`, which `scripts/land.sh` uses) never removes the folder of a running test, in any PID namespace (DEV-047, DEV-058, #808).
- **The keymap page shows the Windows defaults**: where Windows has no default of its own for an action (Paste as Markdown, whose Ctrl+Alt+V is AltGr there), the page's Windows system and its list say so instead of showing the Linux key (KEY-060, #812).
- **The command line and the window share their flows**: `shale update install` with Shale running is the window's own update, so the window shows the new version and **Restart now**; `shale publish site` and the **Publish** button of Settings cannot run together; and the window's sync waits while `import files` or `vault check` from the command line changes the vault (CLI-033, CLI-035, #813).
- **Installing a Typst Universe template works with the real archives**: the archives of packages.typst.org start with a folder entry named `./`, which the archive reader refused ("the archive has an entry named "." (no name)"), so every install failed. A folder entry that is only `.` or `./` is now skipped; `..`, absolute names, links and the size limits are refused as before (TYP-010, TEX-006, #815).
- **A fence of four backticks can hold fences of three**: a code block now closes at a fence of the same character that is at least as long as its opening one and has nothing after it, in the editor, the reading view, the PDF, LaTeX, Typst, Word and site exports, query and base blocks, and the glossary (EDIT-189, #816).
- **Matrix chat shows dates**: a message's time shows its day when it is not from today ("11 Nov, 14:05", with the year for another year), the full date and time ("Thu, 12 Nov 2026, 14:05") come up when you hover over it, and the room list shows each room's last activity after its name (the time today, the weekday within six days, else the date). The day dividers of a room and of a thread are now tested against the real Matrix client too (#817).
- A test of the themes folder no longer lands in the list of files a parallel test's pretend system player was asked to open (#838); no change for users.
- Nine tests that failed when all tests run as threads of one process (the release check) no longer share the web-image folder, the callout types or a just-released lock file with each other. A lock file (the vault lock, the lock of the running Shale, the publish lock) is now unlocked at once when it is let go, also while another thread is starting a program at that moment (#841); no change for users otherwise.
- **Word import: the page-break level of the headings round-trips** (#498, IMP-044): `print-break-before` is the deepest level of the run of headings from Heading 1 that all start a page (Heading 1 and 2 give `2`, so the PDF starts both on a page) and is left out when Heading 1 does not; a Heading 2 alone gets page-break markers instead.
- **Word export: an original in ISO 29500 Strict works as the template** (#505, DOCX-007): its namespaces and relationship types are converted to Transitional first, so the file is no longer a mix of both and pandoc's styles are no longer added twice.
- **Word import: pictures keep their size and alternative text** (#506, IMP-037): an imported picture is `![[…|alt text|width]]`, the width being the share of the text of the Word page that it had there, so the Word export gives it that share back instead of its pixel size; the alternative text is no longer lost.
- **Template import takes plain templates and their images** (#704, TEX-110, TEX-111): a folder, zip or repository with `.tex` files but no `.cls` or `.sty` is imported as a template set, and the pictures its `\includegraphics` names (logos and others, also below a `\graphicspath`) are copied with it, so a title page no longer fails on a missing logo. The **Test page** of a set with no article or book kind uses its first kind, and says where to add a kind when it has none; **Update set** of a set whose source file or folder is gone says that instead of failing.
- **The outline and the link preview show the book's heading numbers too**: a heading of a chapter has one number in the editor, the reading view, the outline, the link preview and the PDF and LaTeX export (`2.1`, in a part `2.1`, an appendix `A`). A note outside a book is numbered from 1 as before (BOOK-025, #749).
- **A finished add-on sync no longer looks as if it went on**: the "Syncing … (0 of 0)" entry of the busy list stayed for two minutes after the run had ended, and Cancel on it did not reach the Zammad add-on (the host named the task `sync:<account>`, the add-on reported `sync-<account>`). The host now ends the task when the run is answered, and both sides use the same key (EXT-058, EXT-105).

- A request of an add-on that the host answers only after 10 s or more is written to the log with its method, so the next sync that seems to hang names the call it waited for (EXT-055).
- **A Typst book: a link `[[Note]]` to another note of the book is a link to its chapter** (it printed its text before), and `shale export pdf <folder>` reads `print-include-books` of the folder note, so a book of its own is printed as a part as in the dialog (TYP-013, BOOK-029, #823).
- **F1 opens the user guide under a dialog too**: with Settings or another dialog open, F1 closes the dialog the way Esc does and opens the guide; it still does nothing while the Keybindings page records a key (KEY-038, #832).
- The empty "skip" and "until" date pickers of a repeating event open on the month the event starts in, not on today's (#909).
- **A pinned Chat tab stays on the chat**: picking another room (in the tab's own room list, in the Chat pane of the sidebar, from a notification, a search hit or a message link) shows it inside the pinned tab instead of opening a new tab; Shift or middle click still opens a tab of its own, and notes opened from the Chat tab still open beside it (CHAT-109, NAV-062, #844).
- **A LaTeX compile that stops with no error line is run once more** (#848, TEX-004): now and then under a heavy load LuaLaTeX ended with an exit code and nothing in its log (seen in the TuDa set compiles of the test suite). The export now runs it once more and says so in a warning; when the second run ends the same way, the error names the exit code, a guess at the cause and the last lines of the log and of the output, instead of only "stopped without saying why".
- **The web clipper saves pages in Firefox again** when they hold a picture it can read (news sites such as golem.de, and GitHub's front page, had shown "The page gave nothing to save."): Firefox gives an extension the page's own `ArrayBuffer`, and the capture stopped with "Permission denied to access property constructor". Pictures are now read as text, a part of the page that the browser does not let the extension read is left out and the note says content was left out, and when a page cannot be read at all the extension says why ("The page could not be read: ..."). The extension's tests now also run in a real Firefox (CLIP-023, CLIP-031, CLIP-076, CLIP-077, #856).
- **A clipped page has fewer stray backslashes**: `8%`, `0.017%`, `NEW!` and `WoW: Forever!` are no longer written as `8\%`, `0\.017\%`, `NEW\!`; a backslash is written only where the text would otherwise become Markdown or wiki-link syntax (CLIP-038, #857). A `<br>` in a paragraph is one line break (the line ends in two spaces) instead of a trailing `\` and a blank line.
- **A linked card with a picture that stays a link is a valid link**: `<a><img><span>Title</span></a>` is written `[Title](url)` and no longer `[[Title](img.jpg) Title](url)` (CLIP-047, #857).
- **Clear on the Matrix media cache could free nothing** (#860): the SDK sometimes ran a cleanup of its own at the start of an account's client, and the Clear that came at the same time did nothing. The client now does its first cleanup itself before the SDK can start one (CHAT-423, CHAT-426).
- **A queued edit or deletion that the server refuses is shown at the message (#863)**: an edit or a deletion of your own message is handed to Shale's send queue, which can give up on it later (no right to write, a refusal, a wedged request). Before, the message showed nothing. Now it says "Edit not saved:" or "Not deleted:" with the reason in words, and **Retry** and **Discard** as a new message that failed has them; "Saving your edit…", "Deleting…" and "Waiting for the connection…" show while the queue is at it. Discard of an edit shows the earlier text again and puts the text you typed back in the box, so it is not lost; Discard of a deletion keeps the message. After a restart the stored queue brings the same line back (CHAT-533, CHAT-534).
- **Text that looks like a label but is none is marked and warned of** (#876): `![[formula 1.svg]]{#fig: A caption}` (a caption where the id belongs, or a label at a place where none is read) is drawn red in the editor, its peek says why and gives the line to write instead (`![[formula 1.svg|A caption]]{#fig:a-caption}`), and the built-in PDF, the TeX, Typst and Word exports and the site name it in their warnings instead of printing it silently (EDIT-192).
- **A labelled formula SVG is a figure in the built-in PDF and the LaTeX export** (#877): `![[formula.svg|Caption]]{#fig:x}` is drawn as the formula with "Figure N: Caption" above or below it, so the list of figures has its page and link and `@fig:x` finds it (PDF-032, PDF-042, TEX-045, TEX-066). Without a label it stays plain display math. The Word, Typst and site exports already made it a figure.
- **A long entry of the list of figures or tables wraps** instead of ending in "…": the text goes on under itself after "Figure 2: ", the dot leader and the page number on the last line, as in LaTeX (PDF-032, BOOK-024).
- **A space around the `|` of an embed no longer matters** (#877): `![[plot.png | Caption]]` has the caption "Caption" in the Typst export, and the Word export finds the file and the formula SVG of such an embed (DOCX-019).
- **The landing check runs every env suite when the CI files change**: `env-tests.sh suites` and the default of `run` come from one list, which now also holds the browser extension and UI test suites (`extension_env`, `ui_env`), and a test checks that every suite `run` knows is in it (DEV-011, #880).
- **The tag CI keeps its six suites**: `ci.yml` names them explicitly, so the new `extension_env` entry of the all-suites list is run by the landing check only (DEV-011, #880, #855).
- **The title line follows an undo or a redo** of a `title:` edit instead of keeping the old text until the tab is switched; a field you are typing in is left alone (VAULT-052, #895).
- **Two landing checks no longer disturb each other on the Matrix test stack**: the `matrix_env` suite takes a machine-wide lock (`~/.cache/shale-test/matrix-env.lock`), so a second run waits and says who holds it, instead of failing with rate limits or cancelled verifications (DEV-011, CHAT-240, #897).
- The event dialog's picker for a date to skip or the last day of a repeat opens on the month of the event's start while its field is empty, not on the current month.
- The TeX test of unnumbered headings no longer counts the letter D, which the title page date contains in December.
- **Your own notes in the folder you imported into no longer vanish from the Unlinked notes view and from `orphan` / `no-backlinks`** (#913, IMP-076, NAV-076): the Import dialog's folder, which starts as the current folder, was counted as a source folder. Now the notes the Import makes of a mail or an event get the property `imported` (the day of the import), and only they are left out (older mail notes without it stay in the list until imported again); notes made of dropped files and text stay in the list.
- **Without a home folder the Zammad sync state is no longer written to the shared temp folder**: where the system names no home, the sync now reports an error like the other device-local folders instead of keeping its state in `/tmp/shale/zammad`, where another user could have made the path first (SEC-048, #917).
- **A send stopped by a verified person's unsigned device offers that person, not yourself**: the failure now carries every other person it names, and Withdraw verification and Pin the new identity are offered for them, never for the sender (CHAT-516, #919).
- **Every checkout builds and uses its own Matrix seeding tool, and every Matrix run takes the one machine-wide lock**: `env-tests.sh` builds `tools/matrix-seed` into the checkout's own target dir (`<target>/matrix-seed`, `env-tests.sh seed-target` prints it) instead of one directory shared by all sessions, so another session's build can no longer replace the binary in the middle of a run; the `matrix_env` tests look there too. `env-tests.sh matrix-exec <command>` runs the seeding tool's sub-commands and a single Matrix test under the same lock as the `matrix_env` suite; the holder (pid, time, folder) is in `<lock>.who`. The lock is held for seeding and the Matrix tests only, never for a build, and it is free again after a failure or an interrupt (#921).
- **GNOME's layout is read from its settings database properly** (#934): the file is parsed as the GVariant database it is, so the list of layouts is no longer mixed up with the list of most recently used ones, and a damaged file is ignored (KEY-072).
- **A picture or PDF that is not downloaded from Git LFS is no longer used as if it were the file** (#935, SYNC-099): the editor's PDF embed says "Not downloaded — Download" like a picture; the PDF, LaTeX, Word and site exports leave the file out and say so in their warnings (the Typst export stops and names the file); attaching it to a mail, sending it in a chat and copying it in with Import are refused with the same sentence.
- **A new folder named like a full path is refused**: typing `/tmp/escape`, `\\server\share` or `C:\x` as the name of a new folder says "The name must be inside the vault, not a full path." and makes nothing, like a name with `a:b`; before, the leading `/` was dropped and `tmp/escape` was made inside the folder (VAULT-018, #943).
- **`--keys` `key:ctrl+…` is a real Ctrl press** (#946, DEV-099): the script's `ctrl` gives what the Ctrl key gives on the platform (ctrl and command on Linux and Windows, ctrl alone on macOS), so Ctrl+J / Ctrl+K in link completion can be driven by a script; `cmd+` is the Command key.
- **"＋ Create “name”" in the `[[` list makes the note**: picking the last entry of the list used to write only a red link. It now makes the note at once, named as a click on a red link names it (the date prefix of a new note, a portable name), and the link points at it; the note is not opened, so you go on typing (EDIT-001, LINK-005, #947).
- **NAV-055 Tab in the picker and the sidebar search** (#950): checked against a script key press, Tab works; with no mail store and no chat account the first Tab solos Notes (the list stays), the second Posts. The spec says so and a test drives the Tab as the `--keys` script gives it.
- **The graph says "No linked notes yet" whenever there are no links**: it used to say so only when no note was drawn, so a vault of unlinked notes showed its nodes and no word; with "Show unlinked notes" on, the text now stands next to them (LINK-017, #951).
- **The mail "Sync problem" line is visible at the default window width** (#957, MAIL-058): the state of the syncs is a line of its own under the mail toolbar instead of the end of the toolbar, where the search field pushed it out of sight with the right sidebar open.
- **A STARTTLS mail account on a TLS-only port says so at once** (#958, MAIL-026): pointed at port 993 or 465 with STARTTLS, Shale used to show "Connecting…" until the timeout; after three seconds of silence it now checks and reports "the server speaks TLS at once on this port: choose SSL/TLS".
- **The UI test runner resets a stack at the end** (developer tooling, DEV-090, #960): a stack that the last scenario changed (`reset = yes`) is reset to its seeded data when the run ends, also after Ctrl+C, so the next run and the podman suites do not start from it.
- **The LaTeX setup opens on the TeX step when TeX is missing** (#964, TEX-017): choosing *LaTeX template* in the export dialog of a vault with no TeX and no template set opened the guided setup on Templates, because the dialog was still looking for a TeX and took "nothing known yet" for a usable one; it now waits for the answer and opens at step 1.
- **A failed LuaLaTeX compile leaves its log after a landing** (#976): `scripts/land.sh` keeps the logs of failed `tex_env` compiles in a folder of their own per run under `<git dir>/land/tex-failed-logs/` (the newest 10 runs) and names it in the failure summary, so the next landing no longer overwrites the evidence of a rare failure (FORGE-035).
- **"＋ Create “name”" in a drawing's text rewrites the link**: the `[[` list's last entry made the note but the link in the drawing's text stayed red when the date prefix of new notes was on. The link now points at the made note's name, as in a note, and the rewrite is part of the edit's undo step (DRAW-014, EDIT-001, LINK-005, #983).
- **The text boxes of a table in an add-on's account form are wide enough to read** (#990, #1020, EXT-104): the query name and search of the Zammad account (and the boxes of any add-on's list of records) share the width of the window instead of being a few letters wide. The Data usage pictures show the row of the Zammad add-on and its retention again.
- **`![[` and `[[` list every file**: typing `![[post` now finds `261202_Post-quantum readiness - status report.pdf` (and any picture, video, audio, drawing, base or other file of the vault) without a `.` in the query, matched like notes (`post`, `Post`, `pqr`). After `[[` notes still come first. Each entry shows its kind, and its folder when two files share a name (EDIT-001, EDIT-201, #1001).
- **Back returns across a tab switch** (#1006): when a link (or any open) switches to a tab where the target, for example a drawing, is already open, or a pinned tab sends it to a new tab, Back (mouse button, Alt+←, the header button) returns to the tab you came from and Forward goes there again; steps in the reached tab come first, and clicking a tab yourself is not a step (NAV-078).
- **An arrow's label is bound to the arrow**: a double-click on an arrow (or Enter with it selected) now types a label that stays in the middle of the arrow when a shape, an end or the arrow moves, is saved as Excalidraw bound text (arrow labels from excalidraw.com stay on their arrows instead of being dropped), goes with the arrow when it is deleted or duplicated, and edge labels of a converted canvas are bound to their arrows too (DRAW-021, #1007).
- **A line's label is bound to the line**: a double-click on a plain line (or Enter with it selected) now types a label that stays in the middle of the line when a shape it is attached to, an end or the line itself moves, as arrow labels do; it is saved as Excalidraw bound text and goes with the line when it is deleted, erased or duplicated. A closed line is labelled in the middle of its box (DRAW-021, #1040).
- **Duplicating a selection with a bound label**: duplicating a line, arrow or shape together with its label (Ctrl+A, then Ctrl+D) gave the original a second label. A label is now copied only with its container (DRAW-021, #1041).
- **A text an add-on proposes can no longer link or embed a note, a file or `@Library/…` of the vault** (SEC-041, SEC-042, EXT-116): the host neutralises the title, the author in a section heading, the name of a file that was not downloaded and a plain-text or Markdown body (`[[`, `![[`, `file:` addresses and raw HTML stay text), and a key name that could break the front matter is refused.
- **A request an add-on sends that the host refuses is answered with an error** (EXT-005, EXT-055): the add-on used to wait for ever for an answer to a request for a method it may not use.
- **A CalDAV request whose connection broke before any answer is tried once more** (#1054, EXT-084): under heavy load of the computer or the server, a request now and then ended with "the connection broke while the answer was coming in". A read and a delete are now sent a second time, after a short wait, when the connection was dropped before an answer. A saved event is not sent blindly again: Shale reads it back first, and counts it as saved when the server has it, sends it once more when the server does not, and tells the lost connection (never a change on the server) when somebody else changed it meanwhile.
- **Allowing an add-on to write no longer freezes the window**: the notes of an add-on (the tickets and contacts of Zammad) are written by a background writer, so after **Allow** a held backlog of hundreds of notes is written while you keep working. Shale no longer scans the whole vault for every new note, the folders of the notes are read once for a whole sync, and the vault is looked at once when the notes are written. The busy list shows how far the writer is ("Writing the notes of Zammad: 40 of 134"). Closing the vault stops the writer after the note it is writing; the notes that are not written yet go on when you open the same vault again (EXT-118, #1058).
- **The Zammad Tickets view lists the tickets again**: the view of an add-on that writes notes (Zammad) said "No tickets yet." while the notes were in the vault. It now lists the notes of the add-on's folders for every account, newest first, with the title and the account and folder as the second line; **Filter** narrows by title and a click opens the note in a tab of its own. The list comes from the notes Shale already holds, so it is complete after a sync and after a restart (EXT-119, #1059).
- **A file embedded with `![[…]]` in a chat message is attached** (CHAT-505, CHAT-524, #1061): picking a PDF from the `[[` list after `![[` sent only its name as text. An embed of exactly one file of the vault is now a chip like a `[[link]]` (same checks and confirmation), and the whole `![[…]]` leaves the text. An embed that names no such file, and any embed in a box that takes no file, stays its plain name; the embedded content is still never put into the message text.
- **Task boxes in the editor's Markdown preview show the pointing hand**: the pointer over a painted checkbox was the text I-beam, though a click there ticks the task. It is now the pointing hand, as over links; the text beside the box keeps the I-beam. The reading view's boxes already did (EDIT-007, LAY-038, #1065).
- **The Depth slider of the local graph redraws the graph at once** (#1068): the new depth took effect only after another note was opened. The nodes that stay keep their places.
- **The SMB storage check no longer fails on rclone's directory cache** (#1070): `smb_fuse_env_storage_checks` gives the folder listing up to 5 s to drop the temporary name of the last save's rename, instead of failing when rclone's 1 s listing cache still shows it (NET-018).
- **The search box fits its sidebar**: the search box of the sidebar no longer makes the sidebar grow in steps up to its widest at a larger UI font (NAV-079, #1071). If the sidebar was saved at its widest, "Reset layout" or dragging its border sets it back.
- **The cursor in Outbox and Drafts stays put** (MAIL-067, #1073): when a send ended while the cursor stood in the Outbox, the window read the Inbox behind it again and moved the cursor to a row of the Inbox.
- **Files of one chat message keep their order** (CHAT-528, #1080): the files linked in one message are now sent one after the other in the order of their links; before, a smaller file could overtake an earlier one and arrive first.
- **A rerun of a failed Pages deployment works**: the Pages artifact is named after the attempt, so the second attempt no longer finds two artifacts named `github-pages` (BUILD-046, #1085).
- **The tag CI builds before it starts the test servers** (#1087): the `env-tests` job now finishes every cargo build (the test binary, the Matrix seeding tool, the Zammad helper) before any server stack starts, because `rustc` was killed on the arm64 runner while it built next to the running stacks. `scripts/land.sh` keeps the faster order (`SHALE_ENV_TESTS_BUILD_FIRST`, DEV-035).
- **A request that curl stops reading is told in curl's own words**: when curl ended before it had read a whole request (an older curl, such as 7.88 of Debian 12, refuses a request body of more than about 100 KB), the person saw "Broken pipe (os error 32)" and a refusal of the login could be lost. The words of curl's own result are now the answer ("curl could not read the request it was given …"), and a request that was not fully sent is never reported as done (EXT-084, #1088).
- **A Paperless consent given at the same moment as another is kept**: two answers written together could overwrite each other, so one vault asked again (DMS-054, #1088).
- **Typing is fast with the Backlinks panel open**: typing in, or saving, a note no longer searches every other note again for its backlinks and unlinked mentions; they are made again only when something else changes (PERF-012, #1104).
- A committed `.lfsconfig` that names another server than `origin`, or an `http` address, no longer moves the upload and download of media files; an address with an access token as its user name is refused and shown as `***` (SEC-031).
- Git gets a saved sign-in token only from the Shale that started that git run: the helper git asks no longer reads the keyring itself, it asks the running Shale over a private channel with a one-run key, so another program that starts it gets nothing (SEC-054, SEC-055).
- **Opening mail attachments is stricter**: documents, pictures, sound and video open at once, any other type asks first ("Open this attachment?", the default is No), and programs, scripts, shortcuts and disk images never open, also when their name or first bytes say otherwise or hide the type behind invisible characters. Copies of attachments carry the system's "from the internet" mark on Windows and macOS (SEC-034, SEC-035).
- **File links to other computers or device paths are not looked up**: `file:////host/share/…`, `\\host\share`, `\\?\` and `/net/…` links show "points to another computer" instead of touching the network; the feed loads pictures only from its own cache, and saved post media get a picture, sound or video extension only. Web addresses with blanks or a user name in front of the host and `mailto:` addresses that attach a file are refused (SEC-036).
- **Text from other people is inert in notes**: saved posts, archived chat messages and imported mails no longer write live `[[…]]` links, `![[…]]` embeds or `file:` addresses into notes; notes made from a post or a mail carry a `source:` property; names and decoded mail headers lose line breaks and invisible or direction-changing characters; contact notes quote the address; Markdown attachments are saved as files (`name.md.txt`), not as notes; Thunderbird message links read only the profile's mail folders (SEC-041, SEC-042).
- Shale no longer writes through a symbolic link or junction inside a vault: new notes, media, the trash, the vault's settings, the LFS attributes and conflict copies stop with an error instead of leaving the vault (SEC-047).
- Saved chats and undo histories are readable only by you, copies of files no longer carry special or group/other write permissions, a missing home folder no longer sends Shale's data to the shared temp folder, and site exports work in a new, uniquely named folder (SEC-048, SEC-049).
- Programs are no longer looked up in empty or relative `PATH` entries, and `secret-tool` receives its attributes after `--` (SEC-049).
- A program that talks to a daemon of yours (gpg to its agent, git to ssh-agent and Shale's password channel, anything that uses the network to look up names) can no longer connect to the other unix sockets of your desktop: the session bus (and with it `systemd --user`), the system bus, Docker and Podman, X11, tmux or an editor's server. It runs in a mount namespace in which `/run`, `/tmp` and your home are empty except for the folders its job needs and the one socket it may use. Where your system does not allow user namespaces, Settings → Help says "partly confined (…; unix sockets of the desktop are reachable: user namespaces are off)" and the first such start shows a notice (SEC-060, SEC-061).
- A git remote in a folder of your computer that has a work tree now gives git only its `.git` folder, not the files of the work tree (SEC-060).
- A credential helper that needs the desktop's keyring over D-Bus (libsecret) no longer reaches it from a git step that talks to a remote; Shale's own token and `store` keep working (SEC-060).
- Saving a picture or file into `z_media` no longer loops forever when the next free name is a link that points nowhere; the free-name searches see a link as taken, and give up with an error after 10 000 names (SEC-056).
- **A confined program could resolve server names again in the app on Linux**: the app is not dumpable, which kept a confined program from writing the user maps of its namespace, so it ran as an unmapped user, lost the resolver's files and failed with "the server's name could not be found" (for example the Zammad sync). The maps are written now, and a namespace whose maps cannot be written is not used (SEC-060).
- A picture pasted from the clipboard is checked before Shale makes anything of it: a bitmap with more than 64 million pixels, one whose size overflows, or one whose data does not match its size is refused with "Could not paste the picture: …" instead of being copied and encoded (DEV-061).
- Word import and export: pandoc's data folders are found for cabal and stack installs too (read only), and a test shows that pandoc never uses the person's own user data folder (templates, filters) under the confinement.
- On Windows, a program that runs in the AppContainer with a cleaned environment (`curl` for downloads, `ffmpeg` and `ffprobe`, the helpers of add-ons) now starts: Windows refuses to start any program in a container whose environment has no `LOCALAPPDATA`, so Shale sets it to the system's folder for the start (SEC-060, SEC-B14).
- **ssh works under the hiding of the desktop for every included system file**: a confined push or fetch over ssh no longer fails with "Bad owner or permissions" on a file that `/etc/ssh/ssh_config` includes outside `ssh_config.d` (SEC-060).
- **The copy of an included ssh file needs every folder above it to be safe**: a file counts as the system's only when it and every folder up to `/` is root's and not writable by group or others, as OpenSSH checks it (SEC-060).
- On Windows, the signature of a signed S/MIME mail is read and checked (it said "The S/MIME signature could not be read"), and a GnuPG program that Windows could not start under load is started once more (SEC-043, SEC-060).
- On Windows, GnuPG's version and folders are asked for at the low integrity level, because Windows refuses to start GnuPG inside the sandbox's container. At that level GnuPG writes only where programs of low integrity may, but it can read your files and use the network. Signing and decrypting with your own keys run without a sandbox on Windows, because GnuPG writes into its own folder (SEC-060).
- On Windows, the file of the passphrase times (`gpg-agent.conf`) is named with the separators of Windows in the mail settings (MAIL-236).
- **On a Mac, a program that is not installed is reported as not found** (SEC-060): a missing pandoc, ffmpeg, mermaid helper or recorder is started plainly, so the start itself says "not found" and not `sandbox-exec` ("execvp() of … failed"). Only a program that is certainly not there is started this way; any doubt keeps it in the sandbox. pandoc's questions (`--version`, its default reference document) run in the root folder, which the sandbox lets every program read, so pandoc does not complain about a working folder it cannot read.
- **On a Mac, Shale finds git again and GnuPG answers when mail is read** (SEC-060): the question "which version is installed" no longer runs with the person's own configuration files or from the folder Shale was started in (the sandbox does not let it read them, so Shale said git was not installed); a folder or socket path that a program did not name no longer makes the whole sandbox profile invalid; and the temporary GnuPG folders for reading mail are short enough for the agent's socket.
- On Windows, `ffmpeg` and `ffprobe` installed through Scoop or Chocolatey (small shim programs that start the real one from another folder) work again for video and sound: a shim runs at the low integrity level, and a program found through a link (winget) is started as the file the link points to (SEC-060, SEC-B14).
- On Windows, a download from a mirror on this computer (`localhost`, `127.0.0.1`) works in the sandbox again (SEC-060).
- **A new TeX document in a folder below a file** (Windows): when the folder of a starter's extra file (such as `refs.bib`) cannot be made because a path part is a file, Shale now says "Could not create refs.bib" instead of taking Windows' "already exists" answer for a file that is kept (TEX-074).

### Security

- **Windows: a release build protects the memory of its secrets**: other programs of the same user can no longer open Shale's process to read its memory (the process gets a restrictive access list; the task manager still lists and ends it), and a Windows Error Reporting crash report leaves out the heap (SEC-023, SEC-019, SEC-020, #511).
- **Two dependency updates**: `curve25519-dalek` 5.0.0 to 5.1.0 (RUSTSEC-2026-0620, wrong results of the AVX-512 backend, which Shale does not build with) and `sha2` 0.11.2 to 0.11.3 (the 0.11.2 release was yanked). Only these two crates changed in `Cargo.lock` (#879, #910).
- **TLS connections prefer the post-quantum key exchange**: mail (IMAP, SMTP, OAuth2) and Matrix connections offer the hybrid X25519MLKEM768 first, so recorded traffic stays safe from a future quantum computer; servers without it still connect with X25519 (MAIL-250, #1035).
- **Hardened the purge of deleted chat messages**: the paths of a redaction are validated (notes of the vault, files below `z_media/` and `.trash/`, no links followed), a rewrite marker from a remote is taken in only when its history really lost what it names, and deleting a message removes only the file Shale saved for it and never one that other notes, boards or links name (SEC-032, SEC-033).
- **LaTeX compiles run confined**: the programs of a LaTeX export work on a private copy of the font cache and temporary folder, biber is not given a bibliography from the web or from outside the template folders, and on Linux (Landlock) the programs read only TeX's and the system's folders, write only in their work folder and open no network connection (UDP is cut off by a network namespace of their own where the system allows it), on macOS the programs run under `sandbox-exec` with the same limits, and where no sandbox is possible (Windows, an old kernel) the export says so in a warning (SEC-037).
- **Word export and import**: the Word import runs pandoc with its sandbox; the Word export reads only pictures of the vault (and the web images it downloaded itself) and writes anything else as its alt text (SEC-038).
- **Published sites**: every page has a content security policy, links and pictures with an address other than web, mail, phone or site are written as their text, web pages and pictures with script are not copied, more Hugo front matter names are moved aside, and files from outside the vault are published only when **Settings → Publishing → Include files from outside the vault** is ticked (SEC-039, SEC-040).
- **TeX Live install**: the repository must be `https://` (an `http://` address of this computer is still accepted), and the server recipe in the user guide checks the Hugo and Pagefind downloads against their SHA-256 sums (SEC-040).
- **Reading S/MIME mail is checked in a private copy of the GnuPG home**: opening a signed mail no longer asks about trusting a certificate authority, no longer imports the mail's certificates into the keyring and no longer fetches revocation lists from addresses named in a certificate; only certificates with a validated chain to a trusted root are offered for encrypting (SEC-043).
- **OpenPGP status lines are read from a private status file**, and names of signers are shown on one plain line; a signature on only part of a mail no longer says "trusted" (SEC-043).
- **An answer to an encrypted mail starts encrypted**, and sending it unencrypted asks first (MAIL-244).
- **Address completion learns only the people you wrote to**, not every sender (MAIL-245).
- **Mail store and IMAP checks**: a fetch keeps only the messages that were asked for, and a folder whose directory name is already used by another folder (case, device names) is refused instead of written into (SEC-044).
- **S/MIME reading works with keyboxd**: signed mails verify as trusted and certificates are offered for encrypting also when GnuPG keeps them in keyboxd (`use-keyboxd`); a signature that was checked without a revocation list says so in the signature strip (SEC-053).
- **Files and answers from outside are decoded within limits**: Excalidraw drawing files, `.bib` files (their `@string` expansions and brace nesting), PDF pages and streams, pictures (at most 64 megapixels, textures at most 4096 px a side), chat files and web addresses with ranges are read, drawn or refused within a size and time budget instead of using all the memory (SEC-045, DEV-061).
- **Scanners of text from outside do bounded work**: the links of a long line, the HTML of a mail, an IMAP answer, the highlighting of code blocks and repeat rules with a very large interval; a PDF page that never finishes drawing stops after 20 seconds; the media player reports a crash of a decoder instead of showing a spinner for ever (SEC-046).
- **Release and CI pipeline hardening** (FORGE-025 to FORGE-030): the dependency audit report runs in its own job with an issues-only token, the Forgejo jobs no longer share writable cache folders and use pinned images and tool versions, the GitHub release jobs restore no cache and keep no credentials in their checkouts, the benchmark job only reads and a separate job attaches its files, `scripts/sign-release.sh` checks that the build belongs to the tagged commit, `scripts/aur-update.sh` takes its checksum from the signed download, `vendor/` has a checksum list that is checked on every landing, and two old release scripts were removed.
- **Updater hardening**: a release version and download address are validated as plain names, the downloaded file is verified and unpacked from one read and checked again before it is installed, downloads are kept in a private folder of the data folder, an update replaces only the files Shale put in place, older releases are not installed, and the manual install command no longer runs a user-writable file as root (UPD-026 to UPD-030).
- **Chat, network and notification hardening** (SEC-050 to SEC-052, SEC-028): a message of an encrypted room from an unverified sender or device, or sent unencrypted, now shows a badge and gets a marker in the saved chat; the host of a `did:web` account and the addresses of pictures and files of posts and notes are reached only on the public internet; redirects are checked before they are followed and the login goes only to the server it was meant for (CalDAV discovery asks only the entered server); a Matrix homeserver must be https; the body of a desktop notification is shown as text; every ffmpeg and ffprobe run reads only the file itself, as the container it really is.
- **Imported events, posts and Word files are inert, files are typed by their bytes, previews stay on the internet** (SEC-057, SEC-058): the title, place, organizer, attendees, description and ids of an imported event, the handles, ids and addresses of a saved post and the text of a Word file can no longer link or embed a note or a file of the vault or of this computer (`[[…]]`, `![[…]]`, `file:`), and names are one line; a Word file embeds only the pictures it brought itself and may unpack at most 256 MB in 2000 files; the preview of a link reaches only servers of the public internet (not this computer or its network); a program called like a document or a picture is saved as `name.pdf.bin` and the import says so; a `.eml` or `.ics` file over 64 MB is not read.
- **Imports are read within a budget**: a PDF or Word file over 256 MiB, an iCalendar file over 32 MiB and a canvas over 32 MiB are refused from their size before they are read; calendars, canvases and drawings with more than 100 000 events, cards or elements are refused; a chat file that is longer than its message says is not saved; a search of a Thunderbird folder is bounded in the size of the mailbox, the number of messages and the size of the folder index; the logo of a book and the pictures made smaller for a post are decoded with the same picture limits as everything else (SEC-059).
- **pandoc, ffmpeg and ffprobe run confined**: the Word import and export, the video and sound player and the screen recorder start their programs through the sandbox (Landlock on Linux, `sandbox-exec` on macOS). pandoc reads only the system's folders, its own install folder, the file it is given (the export: the vault) and writes only in its temporary folder; ffmpeg and ffprobe read only the one file they are given and write nothing; none of them has a network connection or the rest of Shale's environment. A crafted Word or video file that gets past the other checks (a picture the filter let through, a playlist naming other files) still cannot read a file outside that (SEC-060, SEC-038).
- git sync runs confined: git, and anything a repository's own settings make it start (a filter, an alias, a pager, a diff program), run in the sandbox of the system (Landlock on Linux, `sandbox-exec` on macOS). A local step (commit, merge, history, restore, purge) reads the system, git's own folders and your git settings and writes only the vault, its history folder and a private temporary folder, with no network. A step that talks to a remote (fetch, push, Git LFS, the publish of a site) may also read `~/.ssh` and connect to the remote's port (and 443 and 80), or to any port when a proxy or a per-host ssh setting is in use. A repository you were handed can no longer read your other files through a git setting. Windows is not confined yet (SEC-060).
- The check of a freshly installed git and git-lfs runs confined too.
- **GnuPG runs confined**: `gpg`, `gpgsm` and `gpgconf` (signed and encrypted mail) start through the sandbox. A run reads only the system, GnuPG's own folders and what it is given, and writes only in the GnuPG home it works on, the socket folder of that home's agent and a private temporary folder; it has no network connection. Reading an S/MIME mail happens in a throw-away home that does not name your own at all, so nothing in a message can make GnuPG read or write your keys. Your `gpg-agent` (and `dirmngr`, `keyboxd`) is started outside the sandbox, as before, so the passphrase dialog keeps working (SEC-060, SEC-043, SEC-053).
- A program Shale starts on outside data (pandoc, ffmpeg, the TeX programs) can no longer make a unix socket on Linux: a seccomp filter refuses `socket(AF_UNIX)` and `io_uring_setup`. Landlock does not stop a connection to a socket with a path, so a crafted file that took over such a program could reach the session's D-Bus and have it start a program with no sandbox. A policy opts in only for a program that talks to a daemon of the person (SEC-060).
- **Every program Shale starts on outside data runs confined or says why not** (SEC-062): the lanes above together mean no start of an external program is left without a sandbox policy or a named reason, and every importer has size budgets and inert output. Still open: on Windows only writes are confined (and only for programs that write to temporary folders), the macOS sandbox profiles are not yet run on a real macOS, and programs that need your own home or keys (the file opener, the updater, `ssh-keygen`, `ssh-add`, `secret-tool`) run as you.
- **A chat file is limited while it downloads**: Shale no longer lets the SDK read the whole body of a Matrix picture, file, thumbnail or avatar into memory before checking its size. The answer is read in pieces; a length over the limit is refused at once, and the download stops as soon as more bytes than the limit have come, even when the server sent no length or a wrong one. An encrypted file is decrypted only after it passed the limit, and the automatic archive reads no more than the size its message claims. A fetch also ends when the server stalls or is far too slow, and an expired access token is refreshed once before the file is asked for again (SEC-059). This is the limit for loading and showing a chat file (32 MB); it is separate from the 25 MB limit for sending an attachment. A file that the SDK gives from its cache is checked against the limit of the current request too, so a file saved earlier under a larger limit is not shown past a smaller one; the access token is not sent on to another host when the server redirects; and when the token cannot be renewed the chat says that the sign-in has expired and to sign in again. Only a sign-in that really cannot be renewed (no refresh token, or the server rejecting it) says to sign in again; a network failure or a server error during the renewal says what happened instead.
- **No file write inside a vault follows a link out of it**: the saved `.gitignore` of git sync, the purge marker, undo histories, Zammad notes and attachments, the add-on move list, TeX template sets and their import, the DokuWiki import and exports now check every folder of their path for symbolic links and junctions before writing, and stop with an error that names the file. A `.gitignore` that is a link is neither read nor written. Writing a file that is a link is now an explicit choice, kept for Shale's own files outside a vault (SEC-047, SEC-079).
- **Folder names from synced settings are checked**: an address-book folder must be a relative, portable folder name without shell characters and without `.git` or `.shale`. Restoring from the trash never goes into a `.git` or `.shale` folder, and the chat purge of the trash and the TeX template archives check the paths they touch the same way (SEC-080).
- **A trusted git repository is trusted only while its program-starting settings stay the same**: Shale remembers a fingerprint of the settings that make git start programs or contact other servers (the repository's config, the files it includes and, for a linked worktree, the shared config). When one changes, git is not started in the vault and Shale asks again whether to use git sync. Vaults you trusted with an earlier version are asked about once more. Settings Shale writes itself, such as the SSH key chosen in the sync wizard, do not trigger the question (SEC-029, SEC-084).
- **Git runs with fewer ways to start other programs**: every git call now ignores the repository's own credential helpers (your own configured helpers keep working), fixes the SSH command and the allowed protocols, and uses no pager or editor. A repository that names a remote program, a filter, merge or diff driver other than Git LFS's, or a `.gitattributes` driver other than LFS's, is refused with a message (SEC-083, SEC-085).
- **`PATH` for git and TeX**: empty and relative entries are removed from the `PATH` that git and TeX runs get (SEC-083).
- **Typst export hardening**: the PDF made through Typst turns the text of a note, including its formulas, into plain text and math only, and prints only links to web, mail, phone and in-document addresses (other addresses show the link text with a warning). It puts only the vault's own pictures into the compile (not through links, not from outside the vault, at most 64 MiB each) and the web pictures it fetched itself, without PDF and SVG files from outside the vault. The compile gives up after 60 seconds or when the export is cancelled (SEC-086, SEC-087, SEC-088, SEC-089).
- **Opening files from the vault asks for every type that is not a document, picture, sound or video.** A file that is not on the short list of safe types (for example an archive, a web page or an older Office file) asks "Open this file?" before it opens in the system's program, with Cancel as the default; the answer is not remembered. More program and macro types (Python archives, Office macro and add-in files, Access files, OneNote packages, installers, macOS and Linux desktop packages) are refused outright (SEC-090).
- **Files saved from a server are marked as downloaded.** Files that Shale writes into the vault from a chat, a ticket, a mail, a post or a Paperless document carry the download mark on Windows and macOS (with the server address on Windows), and a type that does not open at once gets `.download` added to its name (SEC-091).
- **`mailto:` links keep only the recipient, `cc`, `bcc`, `subject` and `body`.** Other parameters are dropped before the mail program is started (SEC-092).
- **A published site copies only files that cannot run**: pictures, sounds, videos, PDFs and plain documents (text, Markdown, CSV, OpenDocument, Word, Excel and PowerPoint files) are copied, also from outside the vault; scripts, web pages, XML and XSL files and WebAssembly modules are shown as their text with a warning. An SVG is now parsed and checked as a whole (scripts, embedded pages, event attributes, links and styles that load from outside, files that are not UTF-8), formula SVGs included. Pages allow no `<object>`: an embedded PDF is a download link and a drawing is an image, so links inside a drawing do not work on the page (SITE-096, SEC-039, SEC-093).
- **The Word export carries only styling from the template and keeps only safe links**: the original Word file used as the template contributes its styles, numbering, fonts, theme, settings and page, headers and footers, but no text, remote template, external link, object, macro or fetching field; the finished file loses the same, and a link to anything but a web, mail or phone address or a place in the file is its text. The export dialog shows the template's file name (DOCX-007, DOCX-023, SEC-094, SEC-095).
- **The server recipe names Pagefind 1.1.1 or newer** for the search of a published site (SEC-096).
- **Text from other people stays inert in a note**: raw HTML tags in imported mails, chat messages, social posts, calendar entries and Zammad tickets (plain-text articles, the ticket title and the sender name in an article heading) are written as plain text, so they no longer reach notes, exports or a published site. A `<` in normal text, a web address in angle brackets and mail addresses look the same as before (SEC-041).
- **Files from outside are read within budgets**: a `.base` file with YAML aliases is refused before it is parsed; an event of a calendar keeps at most 10 000 `RDATE` and 10 000 `EXDATE` values and the week view checks them in linear time; pictures are decoded only as PNG, JPEG, WebP, GIF or BMP; the answer of a web request is read through a cap and the transfer is stopped past it; a drop from another program on Wayland reads at most 16 kinds and 64 MiB; the picture of a diagram reads no file; the confining start accepts its policy only from a sealed file (SEC-059, SEC-060, QUERY-044).

### Internal

- A release page that would be longer than GitHub allows has a short list of the changes and a link to the full changelog (BUILD-013, #837).
- GitHub's code scanning has a workflow of its own that leaves out tests and vendored code, and a release looks at its open alerts (BUILD-058, FORGE-036, #1102).
- Decisions written down: the defaults of the file history (ADR-0028, #562), ADRs 0001 to 0012 and 0046 and the open points (#923).
- Tests that depended on the date, on a busy computer or on the order of background work are steady: #824, #826, #854, #865, #872, #898, #908, #911, #918, #973, #1064, #1069, #1072, #1074, #1075, #1081, #1082, #1084.
- Tests and their servers: #849 (zip in the CI jobs), #889 (no test switches in the app's code), #894, #920, #975 (Matrix test server and its seeding tool), #922 (the check of the test names in the specs), #1086 (the script tests on the CI computer).
- **Faster landings** (FORGE-034, FORGE-035, BUILD-035, #1047): `scripts/land.sh` skips the checks when the same merged tree passed `--check-only` less than 12 hours ago (`--recheck` runs them anyway), runs the real-server suites in the background beside the other checks when memory allows (`LAND_OVERLAP=no` turns it off), and runs the benchmark tests only when the harness or a line naming `bench` in `Cargo.toml`, `src/main.rs` or `scripts/land.sh` changed.
- **A rerun after a failed landing counts** (FORGE-034, #1079): a landing that runs its checks writes `last-check.tsv` like `--check-only` does, so when `scripts/land.sh --rerun-failed` passes after a failed landing, the next landing of that tree skips the checks.
- **A failed release test is run again** (FORGE-034, #1083): when the `cargo test --release` step of a landing fails, `scripts/land.sh` records the failed tests (with their test binary) in `failed-tests.txt`, and `--rerun-failed` runs just those with `cargo test --release -- --exact`; when they pass, the next landing of that tree skips the checks, so one flaky release test no longer costs a whole new landing.

## [0.8.2] - 2026-11-26

### Added

- **One file and folder picker for the whole of Shale**: Open… and Create… for a vault (also on the start screen, with its new **Choose…** button), the library folders, the import of a template set and the logos of the LaTeX export, the attachments of a mail and the place of a PDF, book or Word export (**Browse…**) now choose with the dialog of your system (the xdg-desktop-portal on Linux, the native dialog of Windows and macOS), which has its own shortcuts, search and New folder button. Create… still asks "Start with sample notes", in a small step after the system's dialog. Where there is no system dialog, or when you turn **Use the system's file dialog** off (Settings → Vault), Shale's own picker opens: a path field, shortcuts to your home folder, Desktop, Documents, Downloads, Pictures, Videos and Music, your vaults, your library folders and your drives, folders and files, several files at once, kinds of file, and a **New folder** field that makes a folder inside the shown one and uses it (a name Windows would not accept is refused with the reason; a name that exists offers to use that folder). The **Import** dialog has an **Add files…** button for several files at once, with the kinds of the import as filters; the typed path stays (#690, #688).
- The search has two new words, `orphan` (a note or drawing with no link in or out) and `no-backlinks` (nothing links to it; it may link out). A link to itself, a red link and a link to an image, a PDF or other media do not count. They work in the sidebar, the full search, the quick switcher and board lanes, combine with `AND`, `OR` and `NOT`, and have the rows **is an orphan** and **has no backlinks** in the filter form (#724).
- **Unlinked notes** view (#725): a new tab (the ribbon icon of two circles with a broken line, after Keymap) that lists the notes and drawings no link connects. A switch shows one group at a time, **Orphans** (no link in or out) or **No backlinks** (nothing links to the file; it may link out), by the same rule as the search words `orphan` and `no-backlinks`. Sort it by **date changed** (the default, newest first; the `modified:` property of the note, else the file's time) or by **name**; a click opens the note or the drawing. The tab comes back after a restart with its switch and sort.

### Changed

- The feeds list draws faster and with fewer allocations: a post far from the view no longer makes its key a second time and a third time to find its stored height, and the search in all notes reads a note once, not twice, when the query is one word, and no longer asks the clock for the date unless the query has a `due:` term (Refs #699).
- **Engineering** (#702): the test of the button cursors and hover looks of the Sync settings page (LAY-038) runs on Windows too, not only on Linux and macOS.
- For developers: a binding rule for portable code and tests (DEV-049, `CLAUDE.md`): paths built with `Path`, expected values built the way the code builds them, no `/tmp`, no Unix-only assumptions, downloaded tools picked by system and CPU, and `scripts/cross-check.sh` before a commit (#722).

## [0.8.1] - 2026-11-25

### Added

- **A thesis written as a folder of notes is one document, in the built-in PDF and in the LaTeX export**: figures, tables and equations are numbered in reading order per chapter (`3.1`) or continuously as the top note's `float-numbering:` says; a reference such as `@fig:results` finds its label in any chapter and links to it; the one bibliography of the top note (a chapter's own `bibliography:` is ignored with a warning) lists every cited key once, after the last chapter or at `<!-- shale: bibliography -->`, in the contents and the bookmarks; a label used in two notes, a reference no note answers and a key the bibliography lacks are warnings that name the notes (#649).
- A binary size report: every check tag and release makes `docs/size-report.md` with what occupies the Linux release binary by crate group (a pie chart, the biggest crates, the sections) and a history chart per version (`scripts/size-report.sh`, called by `make-tag.sh` and `make-release.sh`; #697).
- The user guide has a **Glossary**: every feature from A to Z with one line, its guide note, its default keys (macOS where they differ) and its section in Settings → Keybindings. A test fails when a key action is missing from it (#709).
- **Keymap view** (#710): the keyboard drawn with the actions on each key, coloured by the kind of action, for Linux, Windows or macOS (yours first) and a layer of modifiers (none, Shift, Ctrl or Cmd, Alt or Option, Ctrl+Shift, Alt+Shift, Ctrl+Alt, any combination; holding the modifiers peeks at their layer). It shows your own keys, the fixed keys of the program (text editing, vim, drawing, zoom), sequences such as `Space f f` on their first key, and hatches the keys the system keeps for itself. Click a key to see every action on it on every layer, and **Change** to go to the row of the action in **Settings → Keybindings** and record its new keys. The view is the **Keymap** tab (the new keyboard icon in the ribbon, after Feeds, or the new definable action **Keymap**, Ctrl+Shift+Y, Cmd+Shift+Y on macOS) and the **Keyboard** switch next to the list in Settings → Keybindings. The screenshot option `--view keymap:<system>:<layer>` makes pictures of it.
- **Image carousel** (#711): a quote that starts with `> [!carousel] Title` and whose other lines are each one picture (`> ![[layer1.png|Caption]]` or `> ![alt](layer1.png)`) shows its pictures one at a time in the reading view, with the caption, the buttons *Previous image* and *Next image*, a dot per picture and "2 / 6". ← and → go through the pictures while the pointer is over it, and go round at the ends. The note stays plain Markdown (other editors show a quote with all the pictures); the PDF, LaTeX, Word and site exports show every picture in order with its caption. The user guide's *Reading view* note has an example.
- The keymap as a web page: the keyboard with every shortcut for Linux, Windows and macOS, by layer of modifiers, with the keys you hold shown meanwhile, the list of all shortcuts to filter, and your own `[keybindings]` pasted in. It is online at https://rabalyn.github.io/shale/, every release carries it as `shale-keymap-<version>.html` (works offline), and its data is made from the program's own key tables, so it cannot drift (#712).
- `docs/KEYMAP.md` shows the keyboard of every system and layer as pictures for GitHub and Forgejo, and the user guide's *Keyboard shortcuts* note shows them as one carousel per system (#712).
- **Image carousel in the editor** (#713): a `> [!carousel]` quote (#711) is a carousel in the editor too, where it draws embeds: one picture at a time with its caption, the buttons *Previous image* and *Next image*, "2 / 6" and a dot per picture below it, and the lines of the other pictures hidden. With the cursor in the quote its lines are shown as written for editing; ← and → go through the pictures under the pointer while the text does not have the keyboard.

### Changed

- **The vault switcher is always visible**: it is a framed dropdown button at the bottom of the left sidebar, whichever pane is open (Files, Tags, Search), with the vault icon, the name and a ▾, a hover look and the pointing hand. A long name is shortened with … (the tooltip has the full name and the folder). While the left sidebar is hidden, the switcher is an icon at the bottom of the ribbon that opens the same dropdown (#693).

### Fixed

- The Windows build is tested again: a test of the Word export of a thesis wrote paths with `/` where Windows uses `\` (#684).
- A note without code is no longer laid out again in the editor when a code block of another note or window is coloured in the background (#714).

## [0.8.0] - 2026-11-25

### Added

- Drawings: a selection of several shapes now has a resize box around it. Dragging a corner scales every shape, line, arrow, scribble and free text in the selection from the opposite corner (#99).
- A drawing that embeds a picture from outside the vault can copy it in: **Copy outside media into the vault** in the ⋯ menu of the drawing copies the pictures into the media folder and points the drawing's `## Embedded Files` entries at the copies. The drawing keeps its format, and a picture that is missing or already in the vault is left alone (#512).
- Settings → Appearance → "Properties in the editor" = Card now draws the typed card (mail header, event, Word page chip, rows, tags) of the reading view in place of the folded properties line; a click on it opens the properties for editing (#556).
- Feeds: a click on a post's picture opens it big in a viewer over the tab, fitted to the window, with the picture's description. Left / Right (or the buttons) step through the post's pictures, the mouse wheel and `+` `-` zoom, `0` switches between 100% and Fit, Esc closes. A spinner shows while the picture loads and a message when it cannot be loaded (#559).
- Feeds: a click on a post's reply count (or the new **Show thread** button) opens its conversation in the same tab: what the post replies to above it, the post highlighted, and the replies below as a tree. It loads in the background with a spinner and a Retry on errors, the posts are drawn like in the feed (pictures with the viewer, content warnings, Save to vault), and Back returns to the feed at the same place. Shift+click or a middle click opens it in a new tab; the posts are added to the post search; on a pinned tab it opens in a new tab (#560).
- Feeds: you can write now. Every post has **Reply**, **Boost** / **Repost**, **Favourite** / **Like** and **Quote** buttons (in the feed and in a conversation), and the toolbar has **New post**. Boost and Favourite toggle, show whether you did it and change the counts when the server said yes (a spinner inside the button, nothing moves). The compose box counts against the limit of your network, offers a content warning and visibility on Mastodon, up to four pictures with alt text (Bluesky pictures over 1 MB are scaled down), real quotes (Bluesky; Mastodon 4.5 and later, otherwise the post's address is added to the text), makes Bluesky links, mentions and hashtags clickable, and always asks "Post this?" before sending (Ctrl+Enter sends). A sent post waits behind the "new posts" button, a reply joins the open conversation, and a failed send keeps your text (#561).
- Feeds: a click on the preview of a post's video or GIF now plays it in the viewer instead of opening the browser. The file is downloaded in the background into the picture cache (https only, no login sent, at most 64 MB; a Bluesky video as its real file), with a spinner and an error message. The media player's card gives play / pause (also Space), seek and volume; a GIF plays muted and looped. Left / Right step across pictures and videos, and stepping away or closing stops the playback. Without ffmpeg the viewer shows the preview picture and says so, and Open in browser stays (#564).
- Mail: "Delete local copy…" (button, row menu, key Shift+D) removes Shale's own copy of mails that were deleted on the server, after a confirmation, several at once. Mail that is still on the server cannot be removed this way; the server and imported notes are not touched, and the files go to the local `.trash` (#566).
- Calendar: an event can be imported as a note with an **Import** button in its details popup and an **Import** entry in its right-click menu, besides dragging it out of the calendar; both open the same Import dialog (#568).
- Ctrl+Tab and Ctrl+Shift+Tab switch to the next / previous tab of the focused pane, in the order of the tab bar, after the last comes the first; they are a second default key of the two actions and can be rebound in Settings → Keybindings (macOS keeps Cmd+Opt+← / Cmd+Opt+→, Cmd+Tab is the system's) (#571).
- Layout: Files, Search and Tags can be placed in the right sidebar as well, and back. Drag the icon from the ribbon to a right menubar or to the right sidebar's content (or the other way); on release Shale asks **Move or copy?**: move takes the view from the side it came from, copy shows it on both sides with the same state (one file tree, one search). Right-click the icon for **Move to / Copy to the right (left) sidebar** without dragging. The placement is kept in the settings and old layouts load as they were; when the left sidebar's view has moved it shows the next one, and Ctrl+Shift+F shows Search where it is (#573).
- The editor completes tags while you type: `#pr` (and a word in the `tags:` property of the front matter) lists the vault's tags that match, nested tags included, best match first; `#prj` finds `projects/shale`. Up/Down choose, Enter or Tab pick, Esc closes. Nothing opens in code, in a link, in a URL or on a heading (#574).
- Import: a follow-up mail continues its thread. The Import dialog finds notes of the same conversation by the reply headers of the mail (`In-Reply-To` and `References`, never the subject), offers "Continues [[note]]" with a tick box, puts the new note in the folder of that note, and links the notes with `previous` and `next` properties in date order (a `thread-id` ties them together; only the new note and at most two neighbours change, and only their `previous` / `next` lines). An older mail asks "Keep the thread in date order?" (Update or Leave the chain). The new note and the neighbour lines are one entry of the file history. 
- A new **Thread** view in the right sidebar lists the mails of the open note's thread, oldest first. Ctrl+Shift+PageUp and Ctrl+Shift+PageDown step to the previous and next mail of the thread, Ctrl+Shift+T opens the view and gives it the keyboard (#575).
- Saving a post or thread from the feeds continues its conversation, like a mail: the post note gets `in-reply-to` and `thread-id` (the root of the conversation, in the same network) and the Import dialog offers "Continues [[note]]" for a saved post it replies to or that it is a reply to, with `previous` / `next` links in time order and the same question for an older post. The Thread view lists and steps through the posts of a conversation (#575).
- A book's title page can show a picture: the folder note's `logo:` property (a vault path, a file name or `![[logo.png]]`) is drawn centred above the title, and a missing or unreadable picture is skipped with a warning. The PDF user guide shows Shale's logo this way (#577).
- A table of contents is now followed by a page break in all paged exports (built-in PDF, LaTeX, Word and folder books), so the text starts on a new page. The export dialogs have a box **Page break after the table of contents** (on by default), and a note can set it with `print-toc-page-break: false` (#578).
- A sound attached to a mail (mp3, ogg, oga, opus, m4a, aac, wav, flac) has a player in the reading pane, the same one as in notes; it plays from a private temporary copy and never by itself (#579).
- The vault label at the bottom left of the window now opens a list of the vaults Shale knows (#583). The open vault is marked; **Open…** and **Create…** add a folder (Create only takes an empty folder, hidden files such as `.DS_Store` do not count, and offers sample notes; a folder with content can be opened instead); a click on a vault opens it; arrows, Enter and Esc work. A right-click on a vault renames it (an empty name is refused). A vault whose folder is gone is greyed out in the list and on the start screen with **Locate…** and **Forget**, and Shale never makes that folder again on its own. A folder inside another known vault, or around one, is allowed and warned about once. Closing a vault from the list and the "Switch vault" command follow in #584.
- A vault can be closed (#584). Right-click a vault in the list at the bottom left and choose **Close**, or choose **Close current vault** at the end of the list: the vault is taken off the list and its notes stay where they are. A question asks whether to remove Shale's own folders too, `.shale/` (the vault's settings and state) and `.trash/` (the notes you deleted, with a warning that they are gone for good); both are off by default, and notes, attachments and a `.git` folder are never touched. Closing the open vault saves your edits, waits for a running sync, and shows the start screen with the list open. The quick switcher has a command "Switch vault" that shows the same list.
- A folder that has its own `.git` now asks, when you open it or add it as a vault, whether to use git sync with it: **Use git sync** keeps auto sync on, **Don't sync** turns it off for that vault. Nothing is synced before you answer; Esc asks again next time (#585).
- Feeds: the compose box has a **Choose pictures…** button that opens the system's file dialog (the desktop portal on Linux), takes picture files dropped on it (they are not imported into the vault) and pastes a picture from the clipboard with Ctrl+V; typing a path still works, also when no file dialog is available (#586).
- Feeds: the post quoted inside a card has buttons of its own (Reply, Boost / Repost, Favourite / Like, Quote, Show thread, Save to vault, Open in browser, Copy link) that act on the quoted post, in the feed and in a conversation. The state of a quoted Bluesky post (liked, reposted, counts) is read along with the page, and a Like or Repost on a post whose state is not known first reads it, so nothing is liked twice (#588).
- Feeds, compose box: Mastodon **polls** (2 up to the server's limit of options, a duration, several choices, hidden totals; not with pictures or a video), **scheduled posts** (**Schedule…** with a local date and time at least 5 minutes ahead; **Scheduled posts…** in the box and the feed's menu lists them and cancels one), a **language** for the post (new setting **Post language** in Settings → Feeds; Mastodon `language`, Bluesky `langs`) and **one video** per post (Mastodon through the media upload, Bluesky through its video service with a service token; at most 100 MB). Polls of Mastodon posts are shown on the cards with bars and percentages and can be voted in, with a spinner in the Vote button (#589).
- Feeds: **Notifications** is a feed in the picker of every Mastodon and Bluesky account. A row per notification (what happened, who did it, how long ago, a dot while unread; likes and boosts of one post come together as "Ada, Bo and 3 others …") above the post it is about, drawn as a normal card with all its buttons; a follow shows the account and Open in browser. It is checked like the other feeds, new ones wait behind "N new notifications", the tab title counts the unread ones, and showing the list tells the server that you read them (Mastodon's marker, Bluesky's "seen"). The posts are in the search index (#590).
- Feeds: **Your posts** is a feed of your own posts, replies and boosts; a post you send from Shale waits there too (#590).
- The search (the sidebar and `Space f g`) reads one query language: `AND`, `OR` and `NOT` in upper case, `-word`, parentheses, and the fields `#tag`, `status:doing` (any property of the front matter), `path:Folder/`, `due:<+7d`, `due:overdue`, `due:2026-12-01`, `links:[[Note]]`, `blocked` and `blocking`. Fields select notes and the text terms find the lines in them. Mail and posts take only words and their own fields, and the search says which source it skipped ("Mail: `status:` not supported") (#597).
- A query is checked before it runs: a syntax error (an open parenthesis, a dangling `AND`, `due:soon`, `priority:urgent`, a query over 500 characters, 32 terms, 8 levels or 8 `*` in a word) is underlined with its reason, nothing runs and the last list stays (#597).
- A search has a work budget. A pattern such as `*a*a*a*a*b` over a long line used to take time quadratic in the line; when the budget is used up the search ends with a partial list marked "Stopped early, narrow the query" (#597).
- The search has a **filter form**: a ⚙ button next to the search box of the sidebar and of the picker opens rows for tag, property, due date, blocked, blocking, folder, link and text (each with a "not" switch), joined by **All of** or **Any of**. The form writes the query into the box and the list follows; what you type in the box fills the form. **Advanced** shows the text with a live count of matches, and is remembered (`search.advanced`). A query that is more than one level of AND and OR is shown as text and left as it is. Ctrl+Shift+G opens the form with the keyboard. The same form has sort rows for the lanes of the boards that follow (#599).
- Every Markdown note Shale saves now has `created:` (the time of its first save, never changed) and `modified:` (the time of the last save that changed the text, not one that changed only the properties) in its front matter, as ISO 8601 times with the time zone. A note may have `priority:` with `highest`, `high`, `medium`, `low` or `lowest`; it shows in the folded properties line. The file list sorts by Created and Modified use these dates, with the `YYMMDD_` name prefix and the file time as fallbacks (#600).
- Kanban boards: a note with `type: board` is a board whose lanes (`##` headings with `query:`, `sort:`, `drop:`, `done:` lines and pinned `[[links]]`) fill themselves from a query on the background search worker. **Space b** (the definable action "Show the boards") opens the boards in a tab with a strip of every board of the vault and **+ New board**; lanes are added, renamed, moved and deleted in the view, which rewrites the file and keeps every line it does not know, and a double click on a lane's heading opens the filter and sort form of the lane. Cards show the due date, status, priority and tags (`card-shows:`), a drawing shows its picture; a click selects a card and opens a peek, a small editor of its note with a Priority control, Ctrl+Click or Enter opens the note in a tab. A lane with a wrong query shows the reason in its heading (#601, #596).
- Boards: drag a card onto a lane. The lane's `drop:` property, or the one its simple query says (`status:doing`), is written into the note's front matter without moving `modified:`; a lane without one pins the card where it was dropped, and the order of the `[[links]]` is the manual order. A drop on a lane marked `done: true` writes a property only when the lane has a `drop:` line or a simple query; on a manual done lane it pins the card, which then counts as done on this board. Esc cancels (#602, #638, #663).
- Boards: dependencies between cards. `blocked-by: [[A]]` in a note makes its card show a "blocked" chip until A is done (`status: done`, or a card in a lane marked `done: true`); selecting a card draws arrows to its blockers and to the cards that wait for it; `sort: dependencies` puts a lane in dependency order with step numbers (step 3a and 3b for cards that can run side by side) and marks a cycle as "circular"; `start:` is a chip of `card-shows:`; the menu next to "+ Add lane" has the preset "My dependency chain" (#603).
- A board exports as one PDF: **Export PDF…** in the board view (or **Export to PDF** of a board note) writes the board on landscape pages, the lanes as columns with their cards, then the notes of the cards through the book export with a contents page, bookmarks and links from the cards (#604).
- A board can be exported through a LaTeX template too: the export dialog of a board has the **LaTeX template** engine, which writes the board on landscape pages (real landscape pages, lanes as columns of cards that LaTeX fills page by page), then the notes of the cards as parts (lanes) and chapters (cards) of a thesis or report, with the contents (#605).
- Layout: Mail, Calendar and Feeds can be placed in the right sidebar, like Files, Search and Tags: drag the icon to a right menubar or to the right sidebar's content and answer **Move or copy?**, or right-click it for **Move to / Copy to the right sidebar**. Each pane is a compact companion of its tab, not the tab squeezed into a narrow column, and keeps its own state (account, folder, month, feed, scroll), separate from the tab, while the data and the background work are shared. Copy keeps the ribbon icon, which still opens the tab; old layouts load as they were (#610).
  - **Mail**: the accounts, the folders with their unread counts and the message list with the unread state. A click on a message opens it in the Mail tab (opening the tab when there is none).
  - **Calendar** (not to be confused with the older Calendar panel): a small month with ‹ › and Today, today marked and a dot under the days with events, and the agenda of the next 14 days from the chosen day, all-day events first, each with its time and title. A click on a day moves the agenda there; a click on an event opens it in the Calendar tab with its details.
  - **Feeds**: the accounts, a feed picker (the home timeline first) and the posts as small rows with the author, the age, the first two lines of text and the number of pictures. A click on a post opens its conversation in a Feeds tab (the active one, else one of that feed, else a new tab). The pane fetches the first page of the feed it shows, also with no Feeds tab open; older posts and the check for new posts stay in the tab. It says so when there is no account or no posts yet and while the feeds load.
- Space Space checks or unchecks the task on the cursor's line (editor in vim normal mode), or the task under the pointer in the reading view and the task list; a line without a task says so. It is the definable action "Check or uncheck the task" (#611).
- Boards: with a card selected, Alt+Shift+Right / Alt+Shift+Left (the definable actions "Boards: move the selected card to the next / previous lane", Main views) move it to the next or previous lane like a drop below that lane's pinned cards, and a card dragged near the top or bottom edge of a lane, or the left or right edge of the board, scrolls the lane or the board so a drop further away is possible (#627).
- For developers: `cargo run --example loc_report` writes a Markdown report of the project's lines of code: production code, test code, comments and blank lines per feature (top-level module of `src/`) and per featureset (`tools/loc-report/featuresets.toml`), with the test share, the integration tests and the shell scripts (DEV-044, #628). Every landing commits a fresh copy as `docs/loc-report.md` (DEV-045).
- A vault can be written as a Hugo website: `shale export-site <vault> <out>` (with `--dry-run` to list what it would write) writes the notes the vault's publishing rules choose as a complete Hugo site, with the Shale theme, backlinks, tags, typeset math and a search box for Pagefind. Publishing is off until `publish.enabled` is set in the vault's `.shale/settings.json`; nothing of a note that is not chosen, no hidden file, conflict copy or mail original is ever written, and the vault is never changed (#630).
- A vault can be published from Shale: **Settings → Publishing** has the vault's switch, the rules for the notes (with the count of the chosen notes and a list), the address and branch of a repository of your own and a **Publish** button that runs in the background with its progress and Cancel. A publish writes the site into a repository that Shale keeps in its own data folder and pushes **one snapshot with no parent**, so a note you stop publishing is gone from the branch and its history; audio and video go to Git LFS and are not sent again when the server has them. It signs in as git sync does (a token from the keyring or an SSH key) and says why a sign-in failed; it refuses an address with a password or the address the vault syncs with, and asks before it replaces a branch that another vault published to. The page shows from which computer and when the target was published last. `shale export-site --publish <vault> [--take-over]` does the same without a window. The user guide has a recipe for a Forgejo Actions workflow and a post-receive hook that build the site with Hugo and Pagefind on your server (#630).
- A vault with no chosen note (or with publishing off) now writes and publishes a site with one generated hello-world page, with the time of the export and nothing of the vault, so that you can see that publishing and your server's build work (#630).
- Phase 2 of the website export: an embedded sound, video or PDF shows a player in the page (with the width of a picture and a link to the file inside); an embedded drawing (`.excalidraw`, `.excalidraw.md`, `.canvas`) is drawn to an SVG picture with the links to published notes working and the other links left as text; the site has a graph page of the published notes (`/graph.html`, a small script of the theme, nothing loaded from another site); notes of type `email`, `event`, `post` and `person` show a header with their own properties, any other type the plain page (#630).
- Phase 3 of the website export: a published board note shows its lanes and cards as they were when you published, read-only, with the lanes scrolling sideways and the chips the board shows (due, status, priority, tags). A card of a note that is not published is left out without a trace (no title, no count), and the lanes' queries, pins and tags are not written; a lane that cannot be worked out shows a note and is a warning in the publish summary (#630).
- Phase 4 of the website export: a site map page (`/sitemap.html`) lists the published notes as a tree by folder and is linked from every page next to the graph. A new optional setting, **Address of the site** (Settings → Publishing, `publish.site_address`), gives the site a `sitemap.xml` of the published pages (no dates, no tag pages) and a `robots.txt`, and makes the links of a site that is served below a path such as `https://host/wiki/` work; the links inside a drawing's picture are now relative to it (#630).
- The filter form suggests what the vault knows: the field of "tag is" lists the tags, "property is" the names of the properties and, for the name chosen, the values seen with it. An empty field lists everything alphabetically, typing narrows the list (what starts with the letters first), and ↓/↑, Enter, Tab or a click take an entry; Esc closes only the list. It works in the lane settings, the picker and the sidebar search (#631).
- Git sync tells a failed sign-in in plain words with a short fix, and for most cases a link **How to fix this** into the user guide (the new note "Git sync sign-in problems"), in the wizard, under **Sync now** in Settings → Sync and in the toast: an SSH key with a passphrase that your ssh-agent does not hold ("locked"), no ssh-agent running, a password where the server wants a token (two-factor login), a login page of a proxy in front of the server, and a changed host key. A key of your own with a passphrase works through your ssh-agent; Shale never asks for or keeps a passphrase. The Forgejo test stack now has an SSH server, and SSH with and without a passphrase and the HTTPS token are tested against it (#635).
- The LaTeX export compiles in several passes: LuaLaTeX, then biber when the document has citations, then LuaLaTeX again until references and numbers are stable (at most 4 runs). A citation key missing from the bibliography is a warning, and a TeX without biber gives the PDF without a bibliography and says so (#644).
- Thesis writing, part 2 (#645, #642; the syntax and the engines are decided in ADR-0039, #643): a note can name its literature in the property `bibliography:` (a path in the vault, a file name or `[[refs.bib]]`; a list for several), and Settings → Vault has a **Bibliography file** for notes without the property. Shale reads the BibLaTeX or BibTeX file (as Zotero with Better BibTeX, JabRef or Citavi export it) in the background into an index of the keys with author, year, title and type, skips and counts an entry that cannot be read, reads the file again when it changes, and says in Settings what the file holds and which keys the open note cites that the file lacks. One scanner for citations (`[@key, p. 12]`, `@key`), labels (`{#fig:results}`) and references (`@fig:results`) is built and tested; nothing is drawn in the editor yet.
- Thesis writing, part 3 (#646, #642): citations, labels and references work in the editor and the reading view. After `[@`, `; @` or `@` the editor lists the keys of the bibliography with authors, year and title, and after `@fig:`, `@tbl:`, `@eq:` or `@sec:` the labels of the document with their number and caption; hovering a key shows its entry, hovering a reference its number and caption (Ctrl+click keeps it open); a key the bibliography lacks, a reference to a label that does not exist and a label used twice are drawn red like a broken link. The reading view writes a citation as the chosen style does (`citation-style:` numeric, authoryear, alphabetic, ieee or apa, formatted with the CSL engine `hayagriva`), a reference as its word and number in the language of the note (`language:` de or en: "Abbildung 3", "Figure 3"), numbers figures, tables and equations with their captions (above or below as `figure-caption:` and `table-caption:` say, continuous or per chapter as `float-numbering:` says, also across the chapters of a book) and draws the list of references at the end or at `<!-- shale: bibliography -->`. The release build is about 6 MB larger for the style and locale files that come with `hayagriva`.
- The export dialog of a note now has a **Fonts** row: when the note (`print-font`, `print-font-sans`, `print-font-mono`) or the vault's settings (`print_font`, `print_font_sans`, `print_font_mono` in `.shale/settings.json`) name a font, it says which one the export would use and where it was found (the vault's `fonts/` folder or an installed font), and warns when a font is missing or its licence does not allow embedding it. The fonts are looked up in the background (#658). The built-in PDF export and the LaTeX export use them.
- For developers: the lines-of-code report starts with a chart of the code and test code per `v*` tag, counted on each tag's tree (`git archive`, no checkout): `docs/loc-history.svg` (hovering a tag in the SVG shows its date and counts) with the numbers in a table in `docs/loc-report.md`, the counts kept per tag in `docs/loc-history.tsv`. `--no-history` leaves it out. Every landing commits the three files together (DEV-046, #669).
- A note, a drawing or a folder can be dragged from the file list onto a board. On a lane a note is dropped like a card (the lane's property is written, or the note is pinned), a folder pins its notes and drawings there, and a folder dropped on the empty board or on **+ Add lane** makes a lane with `query: path:Folder/`. The lane is marked and a text says what the drop does; Esc cancels (#674).
- The **built-in PDF export uses the fonts** of `print-font`, `print-font-sans` (headings, title, contents and page numbers, else the text font) and `print-font-mono` (code), or the vault's settings, with the family's **real bold and italic faces** instead of the imitation. A face a family lacks is imitated and the export says so once; a font that is missing, cannot be read or whose licence does not allow embedding it is a warning and the next choice is used, never a failed export. A font is embedded cut down to the characters the PDF uses (whole when its licence says so), and a font with PostScript outlines (`.otf`) is drawn as outlines. When a font may be an installed one, the export waits for the font lookup (at most 20 seconds). The warnings are shown after the export (#658).
- A **folder's PDF has one font**, the top note's: a chapter's own `print-font*` is ignored with a warning, and the title page, chapter titles, running headers and contents are set in the book's fonts (#658).
- Boards: blockers can be set and removed from the board view. The peek of a card lists **Blocked by** and **Blocks** with a ✕ on each, and has **+ Add blocker** and **+ Add blocked card** fields that find notes through the search worker (cards of the board first). The selected card has a link handle: drag it onto another card ("A blocks B" while dragging, Esc cancels), and a right click on a card has **Add blocker…**, **Add blocked card…** and **Remove blocker ▸**. The waiting note's `blocked-by:` is changed in place (other blockers and lines stay, `modified:` stays, one undo step, the last blocker takes the line with it); a card cannot block itself, a blocker is not added twice, and one that closes a cycle is allowed with a hint. `blocked-by:` also reads markdown links, so a note called "Mail #12" can be a blocker (#677).
- The **LaTeX export now uses the fonts you name**: `print-font`, `print-font-sans` and `print-font-mono` of a note, `font`, `font_sans` and `font_mono` in a template set's `settings.toml`, and the vault's `print_font*` settings override the template's text, sans and code fonts. A family of the vault's `fonts/` folder is copied into the export with its bold and italic faces, an installed font or a font of TeX Live is passed by name, and a font whose licence forbids embedding is not used. A font that TeX cannot find is a warning, not a failed export: the template's font is used and the document is compiled once more. A book uses one font, the top folder note's; the emoji keep their own font (#658).
- **Thesis writing in the LaTeX export**: citations (`[@key, p. 12]`, `@key`) become `biblatex` commands with biber and the list of references at the end or at `<!-- shale: bibliography -->`; figures and tables with a label (`![[plot.png|Results]]{#fig:results}`, `: The caption {#tbl:runs}`) become numbered floats with their caption (tables above and figures below by default, configurable with `table-caption:` and `figure-caption:` or the template set's `table_caption` and `figure_caption`); equations with a label get one number; references (`@fig:results`, `@sec:method`) are written as "Abbildung 3" or "Figure 3" in the language of the note; numbers count per chapter in a book and continuously in an article (`float-numbering:`). The export dialog has the boxes **List of figures**, **List of tables**, **Bibliography** and the choice of the **citation style**, and a template set's `settings.toml` can set `citation_style`. The packages `caption`, `cleveref`, `biblatex-apa` and `biblatex-ieee` join the managed TeX Live's list (#647).
- **Thesis writing in the built-in PDF and the site export** (no TeX needed): citations are written as the chosen `citation-style:` formats them and link to their entry, figures, tables and equations with a label (`{#fig:x}`, `{#tbl:x}`, `{#eq:x}`) get their number and caption ("Abbildung 3: …", tables above and figures below unless `table-caption:` and `figure-caption:` say otherwise, equation numbers at the right margin), references (`@fig:x`) become "Figure 3" as a link to the place, and the bibliography stands at the end or at `<!-- shale: bibliography -->`. `<!-- shale: list-of-figures -->` and `<!-- shale: list-of-tables -->` print the lists of figures and tables. A key or label that does not resolve is a warning of the export. A thesis of several notes in one PDF follows in a later phase (#648).
- **Citations and cross-references in the Word export.** A note with the thesis syntax (`bibliography:`, `[@key]`, `{#fig:x}`, `@fig:x`) now comes out right through **Export to Word…**: pandoc's `--citeproc` formats the citations with the note's `.bib` file and the same style the PDF uses (`citation-style:`, or a `.csl` file of the vault) and prints the list of references at the end or at `<!-- shale: bibliography -->`; labelled figures, tables and equations get their number and a caption in Word's caption styles (above or below as `figure-caption:` and `table-caption:` say), and the references are written as "Abbildung 3" or "Figure 3" by the note's `language:`. Keys and labels that do not resolve are named in the toast and stay as written. No extra program is needed: Shale numbers and resolves the references itself, so the numbers are the ones of the other exports (ADR-0041, Closes #650).
- **Font fields in the export dialog and in Settings** (#658): the export dialog of a note or a folder has a *Fonts* row with the text, headings and code fonts. They start with what the note (a folder's: its top note) says and can be changed for this export: pick a family from the list of the fonts found on the computer and in the vault's `fonts/` folder, or type a name or a vault path. The dialog says which font each part gets and why one cannot be used. Settings → Vault has the same fields for the whole vault (*Fonts of the exports*, with a status under each value) and a button *Look up fonts again* for a font installed while Shale runs. The font list is looked up in the background.

### Changed

- A long code block (20 lines or more) is now coloured on a background thread: it shows as plain code for a moment and gets its colours when they are ready, without a change of its size, so a note with long code blocks no longer stalls when you scroll to them or type in them. Exports are still coloured at once (#245).
- The user guide shows the Vault and Editor tabs of Settings and the settings file in a tab of their own (#255).
- The font picker of Settings → Fonts draws each entry in its own font. The fonts of the entries on screen load in the background once you stop scrolling (until then the name shows in Shale's font), at most 64 stay loaded, and a symbol font shows its name with a sample (#273).
- The file list is much faster in a big vault: with 5000 notes and every folder open a frame took about 30 ms and now takes under 1 ms. The list is worked out once instead of every frame and only the rows in view are drawn; the keys, drag and drop, the context menus and scrolling to the open note work as before (#398).
- A vault is now read in the background: at start and when you open or create one, the start screen shows a spinner and "Opening …" with a Cancel button, so a vault on a slow network share or an online-only cloud folder no longer freezes the window. The window with your notes appears when the vault has arrived (#513).
- A picture that is still loading now has its size from the first frame: its file's header is read in the background, so the placeholder in a note (and the room of a picture inside a line) is as big as the picture and the text below no longer jumps when it arrives. Decoded pictures are kept up to 256 MiB of memory; the ones shown longest ago are let go first and decoded again when needed (#515).
- The PDF export of a note or drawing now runs in the background like the others: a note with many pictures no longer freezes the window, and Cancel stops the export before the next picture without leaving a half-written file. The PDF export through LaTeX, the export to Word (now with a spinner) and the conversion of Word files in the Import dialog are listed in the busy indicator with their own Cancel. Closing such a dialog stops its work (#524).
- More long actions say what they do and show in the busy indicator at the top right of the editor: reading the vault folder for outside changes (only when it takes more than 2 seconds), learning the words of your tags (also only after 2 seconds, with Cancel), reading dropped files and mails for the Import dialog, copying outside media into the vault (with Cancel; the files copied so far keep their new links), opening an outside file with another program, the Clear and the daily cleanup of a cache in Data usage, counting what Shale keeps, and the look for pandoc and TeX in Settings. Their buttons are off while they run (#525).
- Busy states for git and installs: the LFS downloads, the snapshots and reads of the file history, the steps of "Turn on sync" (signing in, making a key, creating the repository, moving `.git`), the install, update and removal of Shale's own git and of the TeX Live, the import of template sets, the test compiles and the check, download and install of an update now say what they do, cannot be started twice and show in the indicator at the top right of the editor. Installs, updates, imports and the check or download of an update have **Cancel** (what was downloaded is removed); quick housekeeping such as a snapshot of the history shows in the indicator only when it takes longer than two seconds (#526).
- The load of every CalDAV calendar, finding the calendars of an account, the requests of a feed (first page, next page, check for new posts, "Load more in between"), saving a post and signing in to a feed account are now listed background tasks with **Cancel**: "Syncing the calendar “Work”…", "Loading “Home” of `@name`…", "Saving the post of `@name`…" and so on. Cancel takes effect at the next request and leaves everything as it was: a calendar keeps its events, a feed keeps its list (and offers Retry), a stopped save writes nothing and a stopped sign-in keeps no token. The timer's calendar load and check for new posts show in the indicator only when they take longer than two seconds. The plain "syncing…" text and the spinners beside these actions are replaced by the task's text; closing the calendar or the accounts dialog stops its work (#527).
- Import: "Skip signatures" now cuts the signature text, too: the sender's own and the signature of each mail quoted below it (`-- ` at any quote depth, the signature blocks of Thunderbird, Gmail, Outlook and Apple Mail, a closing greeting with a short contact block, a disclaimer), and keeps the quoted text; what is not clearly a signature stays. A new option "Leave out quoted mails" (Settings → Import sets its start value, off by default) drops the quoted mails of a thread. The editor folds a signature inside a quote as well (#543).
- Mastodon sign-in now asks for `read write` and keeps the permissions it was given. An account that signed in with read-only access keeps reading; the first like, boost, reply or post says "Sign in again to allow writing" and opens that account's Edit sign-in (#561).
- ffmpeg and ffprobe now read files only with `-protocol_whitelist file`, so a clip cannot make them open other files or addresses named inside it.
- The cache "Social pictures" of the Data usage dialog also holds the videos and GIFs of posts, cleared and pruned with the pictures.
- A pinned tab is never replaced any more: an import, a followed link, a search result, the quick switcher, a file from the tree, and back and forward now open the note in a new tab and leave the pinned tab as it is (#565).
- The inline style keys and buttons (bold, italic, strikethrough, highlight, code) toggle: pressed again just before the closing marker they leave the span (the cursor moves behind it) instead of inserting a new pair, also nested; on an empty pair the second press removes it (#570).
- Space f g (search notes, mail and posts) and Space f f (find a file) now work in every main view: the editor, the reading view, mail, calendar, Feeds, tasks and the graph, also without vim-style editing. They do nothing while you type in a text field, under a dialog or in a drawing. They are the new scope "Main views" in Settings → Keybindings. In the mail view Space is a leader too, so marking a message moved from Space to **x** (changeable); the other mail keys stay (#580).
- Shale now keeps a list of the vaults it knows in the settings file (`vaults`, each with a name and a path) instead of the list of the eight most recent ones: there is no limit, a folder is never listed twice (symbolic links and a trailing slash are resolved), and a vault from `--vault` or a second start is added once it has loaded. The old list is converted at the first start. The start screen lists the vaults by name, and the window title shows the name of the open vault (#582).
- Switching to another vault (and closing one) now waits for a running sync, and drops everything of the first vault: tabs and panes, search and its results, the task filter, the file list's open folders, backlinks and the thread overview, the file history, the sync's last result and the question about a repository, the rescan and the jobs of the old vault. Mail, the calendar and the global settings stay.
- Feeds: the options of a Mastodon poll are no longer added to the post's text as a list; they are drawn as a poll (#589).
- A word that is an operator or a field in the new language (`AND`, `OR`, `NOT`, a `-word`, `#tag`, `key:value`, `blocked`, `blocking`) is no longer plain text: put it in quotes (`"AND"`) to search for it. A run of plain words is still one phrase, so "salt and pepper" stays a text search, and a pattern of `*` and `?` alone is now a syntax error (#597).
- Searching (the `Space f g` picker and the sidebar search) now runs on a background thread, so typing never waits for a search of a large vault: the last list stays with a small spinner until the new one arrives, and a newer query gives up the older one (#598).
- Rebuilding the mail index (Settings, Data usage, Mail index, Rebuild) is now a listed background task, "Rebuilding the mail index…": the indicator shows it, the mail view shows it with a spinner, and **Cancel** stops it between two folders. The rebuild works folder by folder, so a stopped rebuild leaves every folder either built again or exactly as it was, never empty, and the index stays sound (#606).
- The sync of each mail account is now a listed background task, "Syncing ‹account›…": the indicator and the mail view show every account that is syncing with a spinner and its own **Cancel**. Cancel stops that account between two folders or two batches of messages, so no message file or index write is left half done; the view says the sync was stopped and the next sync goes on normally. Accounts sync side by side, and cancelling one leaves the others running (#607).
- Sending mail is now a listed background task per account, "Sending mail from ‹account›…": the indicator and the mail view show it with a spinner and **Cancel** while the account's mails go out, and a failure ends it with the server's words in the view and the Outbox. Cancel stops before the next mail is taken from the Outbox; a mail that is already on its way is finished, because once its data has gone to the server nothing can take it back, and the mails after it wait in the Outbox until you queue, retry or send one again (#608).
- The browser sign-in (OAuth2) of a mail account is now a listed background task, "Signing in ‹account› in the browser…": the indicator, the mail view and the account dialog show it with **Cancel**. Cancel, or closing the account dialog, stops waiting for the browser at once and frees the local address the browser answers to. A sign-in is kept whole or not at all, so a token that arrives just as you cancel is dropped, and a second sign-in of the same account does not start while one waits (#609).
- A search in all notes that takes longer than two seconds is listed in the background-work indicator as "Searching…", with Cancel: it stops the search and keeps the last list (#622).
- The LaTeX export now writes a sound or a video on a line of its own as its player card (the cover or the first frame, the play button, the name and the times, with the caption below) instead of a red "not in a PDF" line, drawn like the built-in export does; quotes get their violet bar, tags are violet on their light field, and emoji such as the 📅 of a due date are set in an emoji font that travels with the document instead of showing a missing-glyph box (#623).
- The suggestions of the filter form (tags, property names and values) are collected on a background thread instead of the window's: a very large vault no longer pauses when you first click into a field. The list shows "Loading…" until the first set is ready, and the previous suggestions stay while a changed vault is read again (#636).
- The peek of a board card closes with a click anywhere outside it (what you typed is saved); a click on another card opens that card's peek in one click. Dragging a card, the peek's own menus and the lane settings do not close it (#639).
- Publishing a vault is now locked: while one publish runs (from the Publish button, from `shale export-site --publish` or in another Shale), a second publish of the same vault stops at once with "Another publish of this vault is running" and changes nothing. A lock left by a crashed Shale never blocks (#661).
- A published board's lane without a card now says "No cards", as in the app (also when all its cards belong to notes that are not published). A tag that only appears in a lane's query (`query: #x`) no longer makes a tag rule for `#x` choose or exclude the board note: for the publishing rules a board has the tags of its page (front matter and its own words) (#630).
- The macOS and Windows checks on GitHub install the pinned Hugo and Pagefind, so the site export tests run there instead of skipping; `scripts/install-hugo.sh` and `scripts/install-pagefind.sh` pick the release of the system (#666).
- The self-test of the real-server test script (`scripts/test-env-tests.sh`) runs in about half the time, so it no longer comes near its time limit when the whole test suite runs at once (#672).
- The "in folder" row of the filter form now completes like the tag and property fields: it lists the folders of the vault (nested ones too, with a trailing `/`), narrows as you type and fills the field when you pick one (#676).
- The line *From the note* of the export dialog no longer names the note's font: the font fields show it.
- The release download is smaller: the Linux executable shrinks from about 109 MB to about 67 MB. The user guide was built into the program twice and is now in it once, the symbol table is left out of release builds, and the published builds are optimised across the whole program (Refs #698).

### Fixed

- The graph view's physics no longer allocates a new force list and a new quadtree on every step, which cuts the allocations of the layout and of a graph frame (#402).
- A quoted property value shows without its YAML escapes: the sender of an imported mail is `"Nils Mundhenke" <nils@example.org>` in the properties summary and card, not `\"Nils Mundhenke\"`; a comma inside quotes in a `[a, "b, c"]` list no longer splits the item (#557).
- In the right sidebar, the mouse wheel and the touchpad scroll each of the stacked views (and the panel of a ribbon shortcut) again; before, only the scrollbar worked (#558).
- Renaming or moving a note, file or folder keeps every link form working, now tested for wikilinks with alias or heading, embeds of pictures, PDFs and attachments, Markdown links and images with relative or URL-encoded paths, and links in properties; a note with unsaved edits keeps them while its links are updated, and a rename with all its rewritten notes is one history snapshot (#567).
- The calendar in the right sidebar no longer draws its buttons over the month name when the sidebar is narrow: the buttons wrap to a line below the name, and the Month/Week/Day and S/M/L buttons wrap too (#569).
- While Settings or another dialog is open, Shale's shortcuts and the editor's keys no longer reach the app behind it; Esc and the dialog's own keys still work (#572).
- A sound you attach to a mail goes out as `audio/wav`, `audio/ogg`, `audio/flac`, … and not as a plain file; before, only mp3 did (#579).
- A WAV file that VLC plays no longer shows "The file is damaged or not a sound file": the A-law and µ-law WAV files of phone systems and answering machines (FRITZ!Box call recordings, 16-byte format chunk) now play. Sounds Shale cannot decode itself (opus, ADPCM) play through ffmpeg when it is installed, and the player names what a file holds instead of calling it damaged (#581).
- Feeds: a like or boost is also written into the post search index, so a post opened from the search no longer shows an old liked / boosted state or old counts; a post opened from the search prefers the copy a feed holds (#588).
- A Markdown link or image with a title, `[x](Note.md "title")`, `[x](Note.md 'title')`, `[x](Note.md (title))` or `![x](pic.png "title")`, is now read as a link: it resolves, shows as a link in the editor and the reading view, counts in backlinks and the graph, and follows a rename or move of its target, which changes only the address and keeps the title (#591).
- When a rename could not update a note because that note's unsaved changes could not be saved first, the message now says so instead of "changed by another program meanwhile" (#591).
- Import: the mails or posts of one thread that are dropped at once now link to each other with `previous` and `next`, in date order together with the notes already in the vault, like importing them one by one. An item that continues another item of the same import shows "Continues: <title> (in this import)"; the question for older mails is asked once per thread (#594).
- In the settings of a board lane, "+ Add filter" and "+ Add sort" closed the popover without adding the row. The settings now stay open until closed with the ✕, Esc or the ⋯ button; a click outside no longer closes them (#632).
- A card whose file name has a `#` (an imported mail note "… #2583-3353-7982.md") stays in the lane you drop it on: `[[…#…]]` is a heading link, so the pin did not find the note and the card vanished from the board. Names that `[[ ]]` cannot hold are pinned as a markdown link with the note's path, and a pin that finds no note is named under the lane's heading instead of being skipped silently (#637).
- The LaTeX export of a board no longer fails with "package geometry is missing" on a TeX Live that Shale installed before the board export existed. Settings → LaTeX and the export dialog now say "The managed TeX Live misses: geometry" with an **Install** button (`tlmgr install` of exactly the missing packages, with progress and Cancel), a board waits for it before it can be exported, **Update** installs missing packages too, and a compile that fails for such a package points to the button (#640).
- A board exported through a LaTeX template now has real landscape pages: the pages of the board are landscape (not a portrait page with turned content), so the template's header (the tuda-ci bar) and the page number stay at the top and bottom of the page as on the other pages, and the notes after the board continue on portrait pages with the normal layout (#641). The `pdflscape` package is no longer used.
- The board's columns are now one table that LaTeX breaks at the real page end, so a landscape page holds as many cards as fit instead of a third of them, and the table's heads repeat with "(continued)" (#641).
- A publish could be refused as "Another publish of this vault is running" while Shale was starting another program; a taken publish lock is now asked for again for up to half a second before it counts as held (#659).
- The server recipe of the user guide ("Publishing to a server") is now run for real in tests, the hook with Hugo and Pagefind and the Forgejo Actions workflow in a runner on a Forgejo test server. That showed two flaws in it, both fixed in the guide: two builds that started within one second shared one folder name, so the second one was never served, and the hook left its working folder behind when a build failed (#665).
- The Advanced text box of a lane's settings no longer removes a typed space: the box keeps what you type, an invalid query stays as typed with its error shown, and the board note is written 500 ms after your last key, when you leave the box and when you close the settings (#675).
- CI: `scripts/install-hugo.sh` and `scripts/install-pagefind.sh` download the Hugo and Pagefind release of the machine's architecture (x86_64 or aarch64) instead of always the x86_64 one, so the `build` and `coverage` jobs run on the arm64 runner; another architecture stops with a message naming it (#683).
- CI: the tests that run in the Forgejo CI as root no longer depend on a read-only folder, parallel test runs no longer share calendar test folders, the sidebar search and publish lock tests wait for the search worker and the retry, and the test stack's Actions runner image builds with the CI's podman-compose 1.2.0 (its `runner.yaml` names the Containerfile), so the check tags run green (#659, #665).
- The server recipe of the user guide (the Forgejo Actions workflow that builds the published site) now also works on arm64 servers: it downloads the Hugo and Pagefind builds for the CPU of the runner instead of the x86_64 ones (#665).
- Uploading pictures, videos and calendar events failed on Windows with "the file cannot be sent (its name or type has special characters)": the check refused the backslash of every Windows path; backslashes are now allowed (and escaped for curl), while quotes, semicolons, commas and control characters stay refused (#684).
- On Windows, a font given as `/path/Font.ttf` in a note's `print-font` is refused as outside the vault, as on other systems, and the demo pictures of the social feed (absolute Windows paths) open in the viewer instead of being fetched as addresses (Refs #684).
- On Windows, the backlinks and the board of a published page are found again: the page's path is looked up with `/`, not with the backslashes Hugo uses there (Refs #684).
- The mail test stack starts again under rootless podman 6: Dovecot's login services no longer chroot, which the container refused (#592).
- Flaky tests of the user-visible features no longer fail under load or at a second boundary: the mail sync cancel, calendar import, saved-post search, mail sound player, media player, search filter form and sync settings tests now wait for the real event or pin the clock (#624, #625, #626, #629, #655, #670, #679, #680).
- The pointing hand over the radio buttons and the **Turn on sync** button of the Sync settings is now tested for every state of the page (#700).
- Running the tests no longer overwrites your real settings file (`~/.config/shale/config.toml`: the last vault and the list of known vaults), data, caches or secrets: in a test build every folder of the user is a folder of the test process, and a landing runs the tests with empty XDG folders and fails when something is written there (Closes #685).
  If your last vault was lost on 2026-11-25, open it again and add the other vaults again (or restore the settings file from a backup or file history).
- **Switching the theme now recolours the editor at once.** After a switch between a dark and a light theme the open note kept the old theme's text colours (nearly invisible on the new background) until the reading view was toggled; the editor kept its laid-out text and formatted blocks without knowing the palette. They are now built again when the theme changes (#689).
- **Selected rows, hovered buttons and every other text on a coloured background read in every theme.** In Catppuccin Mocha light the selected row of a dropdown was pink text on salmon. egui drew the text of a selected row in the accent, which nothing checked against the selection colour. Now the text of selected, hovered, pressed and open widgets is the accent or the text colour, whichever reads (WCAG 4.5), and every pair of colours the app draws (text on tinted backgrounds, links, tags, status colours, code colours, the highlight) gets the contrast it needs when the theme is made: a colour that is too faint is moved towards black or white, a tint that is too strong is made weaker. Your own theme files get the same. Solarized Light's comment colour and Shale's faint grey and comment colour are a little stronger (#691).
- Clickable labels (the tags of the Tags view, the backlinks, the names of search hits and the like) show the pointing hand and a hover look instead of the text cursor, and cannot be selected like text; buttons, selectable labels and checkboxes show the pointing hand too (#692).
- Search is faster again: a search no longer copies the list of all files of the vault for every query (since the search moved to a background worker, 0.8.0 pre-releases), it reuses one snapshot of the notes until a file or a note changes. A search of a 5000-note vault allocates about as little as in 0.7.6 (Closes #695).

### Security

- Updates are only installed when the download is signed. The owner signs every release file with an ed25519 key whose public half is built into Shale (an SSH signature, `<file>.sig`, checked with `ring`); the SHA-256 check stays. A release that has no signature yet (older releases, or the hours before it is signed) is only announced, with a link to its page; a download with a wrong signature is deleted, nothing is installed and a warning says why. `scripts/sign-release.sh` signs a published release (#422).

## [0.7.6] - 2026-11-23

### Fixed

- For developers: the test that only one vault scan runs at a time waits for the first scan to start before it counts, so it no longer fails on a slower computer (#554).

## [0.7.5] - 2026-11-23

### Fixed

- For developers: the tests that bind a Unix socket do so through a short path, so they pass where the temp folder has a long name (macOS) (#551); the thinning test uses a fixed date, so it passes at any hour (#552), and a paste test builds its expected Windows link the way Shale writes it (#545).

## [0.7.4] - 2026-11-22

### Added

- The Import dialog leaves out the noise of an e-mail's signature: the signature files of a signed mail (`smime.p7s`, `signature.asc`) and the pictures of signature blocks (logos, social icons, `image001.png`, pictures that are only used after the `-- ` line) start unticked and say why, and you can still tick them. The box **Skip signatures** (also in Settings → Import, on by default) turns this off; a real picture or file attached to the mail stays ticked (IMP-059, IMP-060, IMP-061, CFG-074, #440).
- Conflict copies of Syncthing, Dropbox, Nextcloud, ownCloud and Seafile (`Note.sync-conflict-….md`, `Note (… conflicted copy …).md`, `Note_conflict-….md`, `Note (SFConflict …).md`) and Shale's own `Note (conflict …).md` are recognised. They carry a "conflict" badge in the file list, and the note shows a banner "Another device changed this note at the same time" with Compare (the changes, or the Markdown side by side), "Keep this one" (its text goes into the original) and "Keep the other"; the copy goes to the trash, and the text it replaces goes there too, never deleted for good. The original note shows the same banner and a badge. While the original exists, the copy is left out of search, links, the graph, backlinks, tasks and tags. Copies of OneDrive, iCloud and Google Drive (`Note 2.md`) cannot be told from a real note by name and stay ordinary notes (NET-015, #475).
- For developers: the SMB storage checks run without root against the Samba test server through an rclone FUSE mount (not the kernel CIFS client); the kernel SMB and NFS mounts stay a manual run (#477).
- For developers: property tests (`proptest`) for the history diff (HIST-009…HIST-016): the edit script turns `a` into `b` and keeps as many elements as the longest common subsequence, the comparison, the side-by-side source and the word spans hold every line or word of both texts once and in order, folding hides only unchanged rows, change starts are the first rows of the runs, and the patch applied to the old text gives the new text (#532, #534).

### Changed

- `.avi` and `.ogv` videos now have the video player like the other video types (needs ffmpeg, as before), and one list of media extensions serves the import, the player and the Git LFS patterns: Shale's `.gitattributes` block now also sends avi and ogv files to LFS (MEDIA-001, MEDIA-009, SYNC-017, #206).
- File history: a history kept on this computer (no git server) is thinned once a day: every version of the last day, one per hour for a month, one per day before that; restored and deleted notes stay. A vault's own git repository is never rewritten (#479).
- Connecting a server to a vault whose history was kept on this computer now moves those versions into the vault's repository, so they go to the server with the first sync and stay in the history panel (#485).
- For developers: `scripts/land.sh` refuses a change to a property test of a spec rule unless the rule's row in `docs/spec/` changes too or a commit says `rule-unchanged: <ID> <why>` (DEV-043, #533).
- For developers: the spec says what gates a release on macOS and Windows: GitHub's main-check skips a release commit, so the release build's own macOS and Windows tests are the gate (#546).
- For developers: the `lead` skill starts implementing subagents in Claude with `isolation: "worktree"` instead of a hand-made worktree, which the desktop app refused for new files; the hand-made worktree stays for opencode (FORGE-022, #550).

### Fixed

- In a vault that Shale finds in a cloud-synced or network folder (Syncthing, Dropbox, Nextcloud, OneDrive, a share), the open tabs (`.shale/state.json`) and the undo histories (`.shale/undo/`) are kept outside the vault, in Shale's data folder under the vault's ID, so two computers no longer overwrite each other's tabs or leave `state.sync-conflict-….json` files behind. What an older version left in the vault is moved out on the first open. Shale also removes `.shale-tmp-*` files that a crash left (older than a day) and conflict copies of the state and undo files; notes and the settings are never touched (NET-016, #476).
- The vault rescan uses about 13 % less memory at its peak again (it copied every path for its worker since NET-013) (#521).
- The Word import and export stop pandoc when it needs more than 2 GB for a file and say so, instead of letting a broken document use up the computer's memory; the developer corpus run gives up on such a file too (#528).
- A folder path typed as `/~` (or `..~`) made a folder named `~`, which Shale then refused to read back as typed; it is now refused like `~/x` (#537).
- For developers: property tests (`proptest`) for rules that hold for all inputs, with a shared fixed-seed setup (DEV-042); the first ones check that typed vault paths never leave the vault (#532, #537).
- Emptying the first cell of a table row written without outer pipes (`a|b`) made the cell vanish, so the others moved left; emptying the last cell of such a row did the same. The cell is now written with its pipe (#535).
- A table column grid given no room and columns with no minimum width got a width of "not a number" instead of nothing; it is now zero (#535).
- For developers: property tests for the table text: a cell set reads back and the others stay, the comment line round-trips, cell ranges lie in the line, column widths keep their bounds, and the table finders never leave the note (#535, DEV-042).
- A calendar file with a time like `20261112T1é000Z` (a non-ASCII character among the digits of a time) or with a duration of an absurd size (`P99999999999999999W`) made Shale stop; such a time or duration is now ignored (#536).
- For developers: property tests for the iCalendar reader and writer: what is written is read back, every line is folded to 75 octets, the repeat rules of the event dialog are read back, occurrences lie in their window and no text makes the reader panic (#536).
- A note with a `$` just before a letter such as `é` or `ü` (as in `$é`) made Shale stop with an error when it looked for math in it; it does not any more (#538).
- A markdown link whose file name has a `#`, written `a%23b.md`, was read as the name `a` with the heading `b.md`, and renaming such a note wrote links that did not read back; the `%23` now stays part of the name (#538).
- For developers: property tests (`proptest`) check that the Markdown scanners (links, tasks, tags, footnotes, math, headings, wrappers) never panic and return ranges inside the text, and that replacing a link's target keeps the rest of the text (LINK-018, #538).
- Redoing the deletion of the last lines of a note could hand vim-lite a cursor position past the end of the text (it was clamped there, so nothing showed); undo and redo now return a position inside the text (#539).
- For developers: property tests for undo and redo (every checkpoint comes back in reverse, redo gives back the text before the undo, a new change drops the redo steps, the 200-step cap, the history read back from the vault) (#539).
- In a table, a lone backtick typed into a cell no longer pairs with a backtick in the next cell and merges the two cells; it is written as `\`` (#540).
- An unclosed `[x](` earlier on a line could take in a later link once that link's target was replaced (a rename); a markdown link's destination now follows CommonMark (balanced parentheses, `<…>` without `<`), and an unclosed opener is plain text (#541).
- For developers: the tests that compare a folder recorded by a fake program with one Shale built resolve links first, so they pass on macOS, where `/var` is a link to `/private/var` (#542).
- Windows: links to files outside the vault are written as `file:///C:/…` and paths are shown without the `\\?\` prefix and with one kind of separator; a written link is found again (#544).
- For developers: the Windows tests for outside-media links, paths shown in messages, the Word schema cache and a git folder remote with spaces now expect Windows paths, so they pass on Windows (#545).
- For developers: the history diff's property tests now also run with a tiny cell limit, so the fallback for a middle part that is too big to compare (`MAX_CELLS`) is checked for many inputs (#547).
- For developers: the test of the Word export job (DOCX-002) no longer fails now and then with "Text file busy": a cancelled fake pandoc can still run for a moment, so each fake pandoc in the test has a folder of its own instead of the file being written again (#549).

## [0.7.3] - 2026-11-22

### Changed

- The first code block of a language no longer stalls the window: the grammars of the common languages (TypeScript, JavaScript, Rust, Python, shell, JSON, TOML, YAML, C++, Go, HTML, CSS, Markdown) are compiled on a background thread right after start. The first TypeScript block took about 300 ms on the UI thread before (#245).
- The check of the mail index now starts with the window when a mail account is set up, as a background task "Checking the mail index…" in the busy indicator, so the mail view finds the index ready; opened earlier, the view shows that text with a spinner instead of "Opening the local mail copy…". The integrity check itself stays (#385).

### Fixed

- For developers: the media UI tests wait for the picture workers (MEDIA-024) to finish instead of a fixed number of frames, so they pass on slow and instrumented builds (#529).
- For developers: the file look-up test waits for the window's repaint after a worker answer instead of checking it at once, so it no longer fails now and then under load (#529).

## [0.7.2] - 2026-11-22

### Added

- Work that runs longer than a moment now shows what it does and cannot be started twice. A small indicator in the top right of the editor pane (in the row of the tabs) lists what runs in the background (a spinner and the text, or "2 tasks running"; point at it or click it for the list with how long each runs and **Cancel** where the work can stop). The git sync ("Syncing with git…"), the Git LFS setup, the check of file names in Settings → Vault (new: **Cancel** stops it) and the PDF export of a folder are the first on it; the buttons that would start them again are off while they run. The other long actions follow (#397).

### Changed

- The headless window tests share one wait for the background jobs after `ShaleApp::build` (DEV-041): `Headless::settle` frames until the tag learner, the rescan, the vault check and the other jobs are done, with a deadline and a message that names what still runs. The tests of the settings file, of dragging in the file list, of the sync wizard and of the file history use it, so a file such as `.shale/tag-words.json` no longer appears in the middle of a test on a loaded machine (#272). `media_022` waits for the new vault check job with the same wait instead of reading the answer of the first check as the answer of the second (#514).
- Test scripts that stand in for external programs (pretend gpg, pandoc, ffprobe, `secret-tool`, git hooks) are written by one helper (`test_exec::write_script`, DEV-040) that starts each script once before the test does, until it is no longer "Text file busy", so a test that forks at the same moment no longer fails the next test with `ExecutableFileBusy`; the wait of `media_022` for the vault check ends by the clock instead of after 300 frames (#514).

### Fixed

- On Windows, no console window flashes up any more when Shale starts `git`, `git-lfs`, `ffmpeg`, `ffprobe`, `gpg`, `curl`, `pandoc` or the TeX tools: every program is started with the creation flag `CREATE_NO_WINDOW`, set in one place (`program::command`), and a test checks that no other code starts a program (#205). Not yet seen on a Windows desktop.
- For developers: the release-script tests in Forgejo's build job get `jq` before they run, and stop with a clear message when it is missing (#522); `--allow-perf-regression` now also lets a release pass when the re-run confirms a regression (#520).

## [0.7.1] - 2026-11-22

### Added

- For developers: after a release is published, GitHub runs the `full` benchmark profile on Linux, macOS and Windows, keeps each result as a release asset and writes what is odd compared with the previous release of the same system into the job summary. It is statistics only and never fails or delays a release (#408).
- Settings has a search over all settings, at the top: it finds a setting by its name, its description or its tab, and a key action by its name or its keys (`ctrl+h`, `F6`). ↓ / ↑ and Enter, or a click, show the tab, scroll to the setting and pulse a box around it (steady where animations are off). Ctrl+F or `/` focuses the field. Every setting of the dialog is in one table that tests keep complete (#444).
- The Keybindings tab has a filter field (Ctrl+F or `/`): it keeps the actions whose name or keys fit, hides empty groups and says "No action matches"; Reset all still resets every action (#444).
- A note whose headings skip levels (`##` first, or a `#` followed by a `###`) now shows a thin bar above its text, in the editor and in the reading view, that names what is missing ("Headings: no level 1 heading", "level 2 is skipped"). When the highest heading is deeper than `#`, a button **Move all up by X** moves every heading up by the same X in one undo step. The **×** hides the bar for that note until Shale quits (#457).
- A note can be exported as a Word file (`.docx`): **⋯ → Export to Word…** in the note's menu, or in the context menu of a note in the file list. It is the reverse of the Word import and uses the same pandoc (the Word import setting does not have to be on). The dialog saves to `<vault>/exports/<name>.docx`, has the boxes "Use the original Word file as the template" (for a note imported from Word with its original kept: its styles, fonts, numbering, headers and footers come back), "Table of contents" and "Open the file afterwards", and runs in the background. Highlights, text and background colours, underline, sub- and superscript, strike-through, pictures at the size you see with their captions, page breaks, centred, right and justified paragraphs, the import's title block, lists, tables, footnotes and math come through; a note's `print-*` properties set the page, font, spacing and headings of the file. What the Word import lost (merged cells, figure numbers, tab stops, small caps) cannot come back (#487).
- For developers: `scripts/roundtrip-docx.sh <file.docx>` imports a Word file, exports the note again and prints the share of the words that came back (#487).
- For developers: `scripts/validate-docx.sh <file.docx>…` checks the parts of a Word file against Microsoft's WordprocessingML schema; the Word export tests check every file they write with it (the schemas are fetched into a cache outside the repository, `scripts/land.sh` fetches them before the tests, and the check is skipped without them). `scripts/docx-corpus.sh` runs the round trip, the schema check and a page count on 50 real-world Word files of pandoc, LibreOffice, Apache POI and the Open XML SDK and prints a table (#497).
- The fixture `styled.docx` of the import tests is now valid WordprocessingML (its Heading 1 had `w:pageBreakBefore` after `w:spacing`) (#497).
- A note can show pictures, PDFs, sounds and videos that stay outside the vault, without copying them into `z_media/` (#499, first of three parts). Two link forms: a **library link** `![[@Videos/2024/a.mp4]]`, where `Videos` is a folder each computer maps in its own settings (`media_libraries`), so the same note works on every device; and a **file link** `![](<file:///home/ada/Videos/a.mp4>)`, Obsidian's form (also `%20` and `file:///C:/…`). They show in the editor, the preview, the reading view, the link preview and the PDF export, with players for sound and video. A missing file or a library that is not set up on this computer says so in place of the embed; a click on such a link opens the file in your system's program and never makes a note. The setting that chooses between copying and linking, and the Settings page for library folders, follow in #500 and #501 (see ADR-0030).
- **Files from outside the vault: copy or link** (#500, second of three parts, ADR-0030). A new setting in **Settings → Import**, "Files from outside the vault", says what a pick with `[!`, a paste or an import does with a picture, PDF, sound or video that is not in the vault: **Ask** (the start value), **Copy into the vault** (as before) or **Link where they are**. The same page has the **library folders** of this computer: a name and a folder per line, with Add library and Remove, and the name checked as you type. A linked file under a library folder is written `![[@Videos/2024/a.mp4]]`, any other file `![](<file:///…>)` (a PDF as a plain link); both forms are read back by Shale and Obsidian. Nothing is linked because it lies in a library folder: every entry point follows the setting. The Import dialog has a **Copy into the vault / Link where it is** choice for each such file and one for all of them; the `[!` picker shows what a pick does in its last line, **Alt+Shift+L** changes it for this pick, and with Ask it asks after the pick (C, L, Esc or the buttons); pasting files with Ask opens a small question first. Other files are always copied. The user guide and the settings reference describe it.
- **Media outside the vault: copy into the vault, checks, data usage, sync note** (#501, last of three parts, ADR-0030). A picture, PDF, sound or video that a note links from outside the vault can be **copied into the vault** later: the caption of the embed in the editor and the preview has **Copy into the vault** at its right end, the reading view has a button beside **Open** (a line under a player), and the ⋯ menu of a note has **Copy outside media into the vault** for all of its links whose file is there. The files go to `z_media/` in the background and the links are rewritten (width, alias and form stay; in the editor one step for Ctrl+Z); files that are not there are named in the message and left. **Settings → Vault → Check names for Windows and macOS…** also lists the vault's links to outside media by note (a file not found, a library not set up on this computer or whose folder is not there, file links that work on this computer only), and **Data usage** shows how many outside files the vault links, each once, with their size and how many are missing; both look the files up in background jobs. Outside files are not synced or kept in the file history (checked by tests); **Settings → Sync** says how many media files the vault links from outside, and the caption of such a file, and the name in the reading view, say "Outside the vault: not synced" on hover. The user guide describes it.

### Changed

- The Forgejo CI jobs pass the job token of their checkouts, and the mirror job the GitHub token, through git's environment instead of `git -c http.extraHeader=…`, so no token shows in git's arguments in the process list (#149).
- A picture embedded inside a line of text (`an icon ![[icon.png]] here`) is now drawn in the line in the reading view and in the built-in PDF export, as the LaTeX export already did: 0.9 of the line high, set a little below the baseline like a letter, never wider than the line. Before, both showed its link text. A picture that is missing or cannot be read, and any other embed inside a line, still show their link text (#314).
- The CI job of the real-server tests retries the install of `podman-compose` three times and fails its step with the reason when it still cannot be installed, instead of failing later with "neither podman-compose nor docker compose" (#342).
- For developers: the flamegraphs of a release are no longer a folder in git but an attachment of the release, `shale-flamegraphs-<version>.tar.gz`, made by the Linux benchmark job of the release build for the scenarios that were flagged or are the slowest. The performance page `docs/perf/index.html` links to the attachment of its latest release instead of to `docs/perf/flamegraphs/` (#400).
- For developers: the performance check of a release (`scripts/bench-release.sh`) no longer stops the release for noise. A time regression that the stored comparison flags is measured again alone against the previous release, with 5 interleaved runs of each side, and stops the release only if it shows again; allocation and memory regressions, which are exact, stop it as before. The numbers of the re-run are kept in `docs/perf/compare/` and commented on the release issue, whatever they say (#408, #493).
- A check of the specs (DEV-039): every test that a spec row names must carry that row's ID in its name or in a `// spec: ID` comment above it, so a row cannot name a test that is about something else. The tests of today that do not yet are listed in `tests/spec_refs_allowlist.txt`, which can only shrink; the rows of `engineering.md` have none left. New tests check what BUILD-019 says (the real program ends a wrong command line with the message, the usage and exit code 2; `regen.sh` refuses an older binary) and the layout of DEV-008; DEV-008 no longer states a field count of `ShaleApp` that was out of date (#438).
- The search of the mail view (`/`) now reads your text like the mail part of Space f g and the sidebar search: every word matches the start of a word (`meet` finds "meeting"), and `*` and `?` work as wildcards; "phrases" stay exact. Its hint now also names `cc:` and `body:`, which already worked (#490).
- Developers only: `CLAUDE.md` now states how agent sessions of opencode and Claude desktop work side by side (the main checkout stays on `main`, one issue per branch and worktree, a claim comment on the issue, when a worktree may be removed), and a project skill `lead` (`.claude/skills/lead/SKILL.md`, read by both tools) orchestrates a batch of issues from one session (#496).

### Fixed

- A click on the progress bar of a video before its length is known (the total still shows `–:––`) is no longer ignored: the bar shows where you clicked and the video jumps there as soon as the length arrives (#258).
- On Windows, the `README.txt` that **Save the .tex** writes for a failed LaTeX export gave a Unix command (`TEXINPUTS="…" lualatex main.tex`), which neither cmd nor PowerShell runs. It now gives the commands of the system: `set "TEXINPUTS=…//;"` for cmd and `$env:TEXINPUTS="…//;"` for PowerShell on Windows (TeX separates search paths with `;` there), each followed by `lualatex main.tex` (#312).
- In the built-in PDF export a formula that fell at the start of a wrapped line was left out; it is now drawn (#314).
- In the LaTeX export of a folder, a top note whose `latex-template:` names a kind a book cannot use (`tuda/beamer`: slides, letters and posters take a single note) now gets the red line of a missing template, which says what is used instead; before, the dialog fell back to another kind without a word (#319).
- Windows: starting `shale.exe` from Explorer or a shortcut no longer opens a console window next to the app. Started from a terminal it still prints its usage and errors there; `cmd.exe` does not wait for it, so use `start /wait shale.exe …` when a script needs the exit code of `--export-pdf` (#328).
- A new note name that starts with a mix of dots and spaces (`. ..Name`) no longer keeps a leading dot, which made the note a hidden file that Shale then ignored; the leading dots and spaces are all removed, as the rule says (#437).
- A `#` line inside a `$$` math block is no longer taken for a heading by the outline, the heading links and the lift of headings (#457).
- The 3-second look for changes in the vault folder no longer freezes the window on network shares and cloud folders: the walk, the file checks and the reads happen in the background, and only the result is applied in the window. A scan that took long makes the next one wait ten times as long (never less than 3 seconds), and a result that is out of date (you saved the note meanwhile, or the vault changed) is dropped instead of overwriting newer text (#473).
- Links now find a note whether its name and the link are written with the same Unicode normal form or not: `[[Café]]` typed on Linux finds `Café.md` made on a Mac (accent as `e` + combining mark). Backlinks, the graph, `[[` completion, the quick switcher and rename with link update treat both spellings as one name; the file name on disk is never changed (#474).
- Sync: a folder as the remote whose path has a space (`…/Dropbox/My notes.git`, `C:\Users\Ada\OneDrive - Company\notes.git`) is accepted again instead of "A URL can't contain spaces or control characters", in Settings → Sync and in the Turn on sync wizard. An `https://`, `ssh://` or `git@host:path` address with a space, a control character, or a leading `-` is still refused (#494).
- A Word file (or a CalDAV answer) whose XML is nested thousands of levels deep no longer crashes Shale with a stack overflow: the Word import refuses it at once with "the XML is nested too deeply (more than 256 levels)", the Word export gives an error, and the calendar reports that the answer cannot be read (#503).
- The macOS download (dmg) is made with an explicit volume size, so the release build no longer fails with "No space left on device" when the app grows (#502).
- **Pictures and outside media no longer freeze the window on a slow drive** (#504). Whether a shown file is there, when it was changed and how a picture decodes were asked of the disk on the window's thread in every frame, so a NAS, a share or a USB disk that did not answer (a sleeping disk, an unreachable server) stopped the whole window. Now the disk is asked on a background thread, the answer is kept and asked again every few seconds without anyone waiting, pictures are decoded in the background (a few at a time), and an embed shows a quiet "Loading …" strip until its file is looked at (the editor, the reading view and the link preview). A file that appears, goes or changes is noticed within a few seconds. A click on an outside link, and a video that opens in the system's player, also hand the file to the program in the background.

### Security

- Windows: Shale's private files and folders (the settings file, the lock file, debug logs, the private temp folders and the folders of the mail store) now get an access list of their own that only the user and `SYSTEM` are on, instead of relying on the one they inherit from the user profile; a data folder outside the profile is covered too. A folder that already has files in it keeps its list (#74).
- The `url` library is updated to 2.5.9, which fixes a stack overflow on nested `blob:` addresses (RUSTSEC-2026-0592) (#495).

## [0.7.0] - 2026-11-22

### Added

- Git for sync can be installed with one button. Settings → Sync shows which git and git-lfs it found and which is used, offers **Download and install git** with the download size, the size on disk and the folder `<data folder>/shale/git` (nothing is downloaded before you press it), checks every file against a pinned SHA-256, builds the folder aside and renames it when it runs, and has Cancel, **Remove…**, a choice between the git of your computer and Shale's own (`git.choice`) and an opt-in check for newer versions that can also install them (`git.updates`, off by default). Windows gets MinGit and git-lfs, macOS opens Apple's installer for git and downloads git-lfs, Linux shows your distribution's install command and downloads git-lfs (#468).
- **Turn on sync**: Settings → Sync has a button **Turn on sync…** that asks how you want to keep your notes safe: *History on this device only*, *My folder is already synced by another app* (Nextcloud, Dropbox, OneDrive, iCloud, a network drive: the history stays on each computer and no `.git` folder goes into the folder), or *Sync with a server* (GitHub, GitLab, Codeberg, Forgejo, Gitea or any git address). Without git the first step offers the install. For a server you sign in with a personal access token (kept in the system keyring, never in a file, an address or a command line; git gets it through Shale's own askpass helper) or an SSH key (Shale can make one and shows the public key to copy), then create a private repository or pick one (Forgejo, Gitea and GitHub), read in plain words what the first sync will do, and run a test sync that reports "worked", a wrong token, no network, no repository and the like (#469). The address field and **Connect** are kept under **Advanced**.
- Shale now notices when a vault is in a network folder (NFS, SMB, WebDAV, a Windows network drive) or in a folder that Dropbox, Nextcloud, ownCloud, Syncthing, Google Drive, iCloud or OneDrive syncs, and says so in Settings → Sync and in the wizard (a warning only; the history of a vault without `.git` already stays outside the vault). A vault with a `.git` folder inside such a folder is warned about the risk, and when it has no server it is offered **Move the repository out**, which copies the repository to a private place on this computer, checks the copy, and only then removes `.git` from the vault (#469).
- A user guide note, "Vaults in cloud and network folders", says what is safe (saves, conflict copies, changes from other computers) and what to avoid (a git repository in a synced folder, a big vault on a slow share) for vaults on network drives and in Nextcloud, Dropbox, OneDrive, iCloud and Syncthing folders. The findings behind it are in `docs/storage-on-shares.md` (#470).
- Developers only: test stacks `tests/syncthing-env/` (two Syncthing devices, rootless), `tests/smb-env/` (Samba, mount needs root) and `tests/nfs-env/` (NFS, needs root, not run yet), with ignored tests that run Shale's save, scan and conflict code on them (`netshare_env_tests.rs`), and the spec section NET (#470).
- File history: Shale keeps earlier versions of your notes and drawings, with or without a git server. A version is saved when you save a note (at most one per note every 10 minutes while you type), when you stop typing for a minute, when you close the note and when the window closes. A vault that syncs with git keeps them in its own repository (the sync pushes them as they are); any other vault keeps them in `<data folder>/shale/history/<vault id>`, outside the vault, tied to it by a small file `.shale/history-id`. A note's ⋯ menu has **Versions of this note…** with **Restore** (as one new change you can undo; the text before it is kept first), **Copy text** and **Read-only**, and Settings → Sync has **Restore a deleted note…**. Settings → Sync switches the history off and sets the two times (`history.enabled`, `history.coalesce_minutes`, `history.idle_seconds`); Data usage shows the size of a vault's history (#471).
- Sync commits and version commits now end with the lines `Shale-Reason:` and `Shale-Device:` (#471).
- A file history panel and a comparison view that is not a git tool. The history of the open note is a slim column in the empty right margin of the note when the window is wide enough (one note, **Readable line length** on), else a **History** panel of the right sidebar (a clock icon, next to the outline and the calendar); the **×** of the column hides it and `history.show_panel` remembers that. The list is grouped by day (Today, Yesterday, dates) with relative times, where each version came from in plain words (edited here, synced from your laptop, restored version of 17 Nov 09:00, merged after a conflict, renamed from …), and a small bar of +/− ticks whose hover says "12 lines added, 3 removed". A click opens **Changes since 11:05**: the note with inserted words highlighted and underlined, deleted words struck through, a mark (+, −, ~) in the gutter of every changed block and the unchanged parts folded ("… 34 unchanged paragraphs"), a time slider and a "to" list to compare any two versions, **Next change** and **Previous change**, **Restore this version**, **Copy text** and **Read-only**. A switch shows the Markdown side by side with line numbers and word highlights, and **Copy as patch**. Drawings show before and after thumbnails. The ⋯ menu entry is now **History of this note** (#472).
- The search over notes, mail and posts (Ctrl+Shift+F and `Space f g`) can look in fewer sources. A prefix at the start of the query chooses them: `f:` notes, `m:` mail, `s:` posts, also combined (`fm:`), with or without a space after the colon. A button per source in the header shows its count ("Notes 12 · Mail 20+ · Posts 4", also for a source that is switched off, in grey): a click lists only that source (again: back), Shift+click switches it in or out of the default selection, and Tab / Shift+Tab step through the sources. The default selection is saved and is the same in the sidebar and the picker. Settings has a new Search section for the three letters (refused when they clash with each other or would spell a field such as `to:` or `in:`) and the default selection (#478).
- The user guide has a note "Search syntax" with everything you can type in a search: what notes, mail and posts each read (the whole text with `*` and `?` for notes; all words, `"phrases"`, fields and prefix wildcards for mail and posts), the source prefixes and buttons, the places to search and how the hits look (#484).

### Changed

- The key action "Search all notes" (Ctrl+Shift+F) is now called "Search notes, mail and posts" (#478).
- The key hint of the pickers (`Space f f`, `Space f g`) and of the Ctrl+O quick switcher is now at the top, between the search field and the list, and stays in view whatever the length of the list: the field and the hint stay put and only the list scrolls. The hint shows the keys as they are bound now, and the keys of these windows (next line ↓ / Ctrl+J, previous line ↑ / Ctrl+K, open Enter, close Esc) can be changed in Settings → Keybindings under the new scope "List windows" (also for the font list) (#481).
- The sidebar search (Ctrl+Shift+F) is now the same search as `Space f g`: it also lists mail (while the mail store is open) and the posts of your feeds, grouped under Notes, Mail and Posts with their counts, takes the wildcards `*` and `?` and the field prefixes of mail and posts, and waits for your typing to settle like the picker does. The keyboard reaches every group: j / k go from hit to hit, Ctrl+J / Ctrl+K to the first hit of the next / previous note or, in mail and posts, group, and Enter opens the hit where it belongs (the note at the found text, the mail in the mail view, the post in its feed). The search field now says "Search notes, mail and posts" (#482).
- The lines of notes that the search finds (Ctrl+Shift+F and `Space f g`) are now shown rendered like the editor draws them: bold, italic, links and wiki links by their shown text, tags, task boxes (`[ ]` / `[x]`), bullets and headings without their markup, with the found text marked (also for wildcards). Mail and post hits mark the words of your query. New setting **Settings → Search → Hits of notes** (`search.hit_display`): follow the editor (default: rendered while the Markdown preview is on or the open note is in the reading view, raw otherwise), raw, or rendered (#483).
- The user guide shows the search windows (`Space f g`, the sidebar search) and Settings → Search in pictures, and the pictures of the Settings tabs and of the keybindings show the new Search tab and key names (#481, #478, #483).
- In the search over everything (Ctrl+Shift+F and `Space f g`) every word of a mail or post query now matches the start of a word: `meet` finds "meeting", `from:ann` finds the sender "Anna". A "quoted phrase" stays exact, and the found words are marked in the hit. The mail view's own search is unchanged (#491).
- A task in the editor's Markdown preview and in a rendered search hit is now drawn with a real checkbox (ticked for a done task) instead of `- [ ]` / `[x]` as text. Clicking the box in the preview still ticks the task (#489).
- A list item in the editor's Markdown preview and in a rendered search hit is now drawn with a painted dot (filled on the first level, hollow on the next, alternating) instead of its `-`, `*` or `+`. Numbered items keep their numbers, tasks keep their box, and the line with the cursor stays raw (#492).

### Fixed

- For developers: the test suite now passes when run as root (as in the CI containers) and under parallel load in release builds. Flaky UI waits in the sync, managed-git and file-history tests were replaced by waiting for the background jobs to finish, two history tests no longer share a vault folder, and the move-out failure test no longer relies on an unreadable file (#469, #468, #471).
- For developers: the storage check NET-001 now tests the file lock from a second process with Shale's own test binary instead of `flock(1)`, which macOS does not have, so the test suite passes on macOS again (#470).
- For developers: the askpass helper's integration test, which fakes the Linux keyring (`secret-tool`), now runs only on Linux; on macOS and Windows the helper is covered by its unit tests, so the test suite passes on macOS again (#469).
- For developers: the mail test that checks a Bcc copy no longer fails now and then. It looked for "bcc" anywhere in Shale's own message headers, so it matched random hex in a message ID or boundary. It now looks for a `Bcc:` header line (#488).

## [0.6.10] - 2026-11-21

### Added

- GitHub issue forms for a bug report and a feature request, a `CONTRIBUTING.md` (how to report, how changes are made, how a pull request reaches `main`, labels, licence) and a `CODE_OF_CONDUCT.md` (#456).

### Changed

- Developers only: the podman test stacks (mail, CalDAV, TeX image) are used by one checkout at a time. Everything that starts or changes them, `scripts/land.sh`, the helper scripts and the ignored `cargo test` suites, takes one lock per user and machine and a second checkout waits for the first, so a suite no longer fails because another worktree restarted the stacks or added mail (#420, #417).
- Developers only: the icon-button hints of a `--keys` script run (BUILD-007) belong to the window that runs the script instead of one process-wide list, so a test that draws icon buttons can no longer feed or empty the hints of another test; `build_007_an_icon_button_is_found_by_its_tooltip_and_only_while_a_script_runs` no longer fails now and then in a parallel `cargo test` (#429).
- The notes of the user guide have proper headings: the headings of each note start at level 1 (`#`) instead of level 2, so the outline of a note and its table of contents begin at the top (#446).
- Landing a change (`scripts/land.sh`) runs only the real-server suites the change touches: CalDAV code starts only the CalDAV stack, mail code only the mail stack, and the TeX image is built only for TeX changes. Before, any one of them started both stacks, built the TeX image and ran all three suites. The tag CI still runs all of them (#447).
- The real-server suites of a landing (`env-tests.sh run`) run at the same time: the CalDAV and mail stacks and the TeX image build start together, then every suite runs with its own log (printed whole when the suite ends), so a landing that needs two or three suites takes about as long as the slowest one instead of the sum. A failing suite is named and the others still finish (#448).
- Landing a change (`scripts/land.sh`) runs the benchmark tests (`cargo test --features bench bench::`, about a minute) only when the change touches the benchmark harness or the build (`src/bench/`, `src/main.rs`, `scripts/bench*.sh`, `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `scripts/land.sh`), and always for a release landing. The clippy check of the benchmark feature still runs on every landing, so a change anywhere that breaks the harness' build is still caught (#449).
- Developers only: `scripts/land.sh` runs the tests of a landing with `cargo nextest run --locked --no-fail-fast` instead of `cargo test`, about 18 s faster (38 s instead of 57 s at 14 test threads); it passes the thread budget (`RUST_TEST_THREADS`, or the one in the cargo config's `[env]`) on as `--test-threads`. It needs cargo-nextest (`cargo install cargo-nextest --locked`) and stops at the start without it. The step is named `cargo nextest run` in the landing statistics (#451).
- Builds: GitHub now tests macOS and Windows for each check tag. A new workflow `main-check.yml` runs when Forgejo's green run pushes `main` to GitHub: it builds and tests macOS and Windows (and builds Linux), so a macOS- or Windows-only failure shows at the check tag and not at the release. It also saves the Rust cache on `main`, which the release build restores (both use the cache key `release-<OS>`), so release builds stop starting cold (#452, #453, ADR-0025).
- `scripts/make-release.sh` stops when GitHub's latest main-check run is red or still running, or when `gh` cannot tell; `--ignore-github-check` skips this and `--dry-run` reports it (#453).
- Forgejo's `mirror` job pushes a release tag to GitHub before `main`, so the main-check of a release commit leaves the tests to the release build (#452).
- The GitHub release workflow no longer repeats checks that already ran on the same commit: clippy and `cargo fmt --check` (run by `scripts/land.sh` and `scripts/cross-check.sh` on every landing) and the Linux tests (run by Forgejo before the tag reaches GitHub) are gone from it, so a release build is faster. macOS and Windows are still tested there (#454).
- Forgejo CI: a release tag no longer rebuilds the TeX image without the cache (only the weekly run does) (ADR-0026, #455).
- Developers only: tests for the mail index rebuild guard, calendar edit and delete from the window, the updater's recovery when an install step fails, account switching and attachments in the compose window, clearing caches from the Data usage window, and clicking, dragging and zooming in the graph view. The coverage baseline is now 94.66 % (#463).

### Fixed

- In the editor, a click on a media player (play and pause, the seek bar, the volume, mute, the card, and the round buttons over a video) no longer takes the keyboard from the text: the cursor and the selection stay active, Space types a space, and you keep typing where you stopped. In the reading view a click still gives the player the keyboard, so Space toggles it (#441).
- LaTeX export: the red `[missing: …]` placeholder of a picture or embed is in the paper red of missing links (RGB 192, 28, 40), as the built-in PDF export prints them, instead of the screen colour (#315).
- Editor: when the 100 % button or a drag on the edge of a picture or video writes a width into its link, the text cursor and the selection move with the text, like with any edit before them. Before, a letter typed right afterwards landed a few characters away from where the cursor was (#443).
- Settings → Keybindings: a chord with Ctrl, Alt or Shift (such as Ctrl+Alt+1) is recorded as that one chord. Before, the modifier keys pressed first were recorded as chords of their own, so Enter found a sequence that starts with a bare Ctrl, refused it, and the action kept its old key (#445).
- A sequence that waits for a chord with Ctrl, Alt, Shift or Super (such as Space Ctrl+F) is no longer cancelled by the modifier key itself, which a keyboard reports before the key (#445).
- A tag whose real-server tests, coverage or unused-dependency check failed no longer reaches GitHub: the mirror job now waits for every check job (build, unused-deps, coverage, env-tests), so a red run stops a release too (#461).
- The real-server suites of the tag CI (`env-tests.sh run`) no longer fail in a fresh container where the Rust toolchain is not installed yet: one `cargo test --locked --no-run` runs first and installs it, so the suites that go at the same time do not install it together (#462).
- The mail index's hand-back after a rebuild no longer closes a mail store that was not being rebuilt. Not reachable from the app today; a guard for later callers (#464).
- Developers only: the test suite on Windows no longer fails in the tests of the podman stack lock. The lock (`src/env_lock.rs`) is built for Unix only, because the stacks run on Linux only and a Windows file lock is mandatory, so the token in the locked file could not be read; on other systems the ignored env tests take no lock (#465).
- Developers only: two test fixes that blocked the first check tag of 0.6.10. The AUR package test (BUILD-026) failed for a pre-release `Cargo.toml` version such as `0.6.10-rc.1`; it now compares the version by semver, a release ranking above a pre-release of the same X.Y.Z. The TeX env test's PDF stream reader dropped a stream's last byte when it was `\r`, so a German beamer test failed on some dates; it now reads a stream by its direct `/Length` (#459, #460).
- Developers only: `scripts/make-release.sh` and `scripts/make-tag.sh` no longer stop with "the changelog needs an update first" when `[Unreleased]` has entries. The check cut its `git show CHANGELOG.md` pipe short, and with the changelog bigger than the pipe buffer `git show` died of SIGPIPE, which `pipefail` read as "no entries"; the check now reads the whole file. `scripts/bench-tests-wanted.sh` no longer ends a `git diff` pipe early either (#466).

### Tests

- Tests for `main-check.yml` (triggers, same commands as `build.yml`, shared cache key, release gate and the order of the mirror pushes) in `tests/release_downloads.rs`, and for the GitHub check of `make-release.sh` in `scripts/test-release.sh`.

## [0.6.9] - 2026-11-19

### Added

- **The tests the spec names are checked** (#435). A test in `tests/spec_refs.rs` reads the Test column of every
  `IS NOW` row and fails when a named test, file or script is gone, or when a row names none and does not start
  with `process`, `CI` or `untested`. Rows that pointed at renamed or moved tests were corrected. Nothing changes
  in the app itself.

### Fixed

- Test only: `scripts/install.sh`, the installer in the Linux download, no longer uses `install -D` (it makes the folders with `mkdir -p`), so its tests also run on macOS, whose BSD `install` has no `-D` (#439).

## [0.6.8] - 2026-11-19

### Added

- **Dataflow diagrams recorded from real runs** (#409). The steps of a flow are marked in the code, and a test records a
  real run and draws it as a sequence diagram, so a diagram can no longer drift from what the code does. The first
  one is the IMAP mail sync, in `docs/dataflow/mail-sync.md`. Nothing changes in the app itself.
- **An index of the dataflow diagrams** (#410). `docs/dataflow/README.md` lists every recorded dataflow diagram with its
  doc, its driving test and how its drift is checked, and a test keeps the index and the diagrams in step. Nothing
  changes in the app itself.
- **Dataflow diagrams of the flows that talk to real servers** (#411): mail OAuth sign-in and token renewal, sending,
  flagging, moving and deleting, the IDLE watch, OpenPGP and S/MIME; CalDAV discovery, loading, editing and moving;
  TeX export, book export and setup. Each is recorded from a real run of its container test (`docs/dataflow/`), so a
  diagram can no longer drift from what the code does. Nothing changes in the app itself. A diagram now shows the steps of other flows that its code calls (the
  book export shows the TeX compile, the IDLE watch the folder check), and a CalDAV conflict has its own diagram.
- **Dataflow diagrams of the flows that need no containers** (#412). Git sync (first sync, pull, incremental, LFS
  upload and on-demand download), Mastodon and Bluesky sign-in and timelines, and PDF and book export now have
  diagrams in `docs/dataflow/`, recorded from real test runs, so they cannot drift from the code. Nothing changes in
  the app itself.
- **Dataflow diagrams of the import flows** (#413). The Word import, the Thunderbird store lookup, an imported e-mail and
  a drop from another program each have a sequence diagram in `docs/dataflow/`, recorded from a real run of a test
  that runs on every `cargo test`. Nothing changes in the app itself.
- **Dataflow diagrams of the vault internals** (#414). Opening a vault, the vault check, the search across the
  vault, the recovery of text that could not be saved, the data-usage scan and cleanup, and the link preview
  fetch each have a diagram recorded from a real test run, in `docs/dataflow/`. Nothing changes in the app itself.
- **Dataflow diagrams of the auto-update** (#425). The check for a new release, the download with its checksum and the
  install into a portable folder or through `install.sh` are marked in the code, and tests record real runs against a
  pretend GitHub and draw them in `docs/dataflow/update.md`. Nothing changes in the app itself.
- The colour buttons of the formatting toolbar have keys for both parts: Alt+Y (highlight) and Alt+F (font colour) apply the button's current colour, like a click on its coloured part; the new Alt+Shift+Y and Alt+Shift+F open the palette, like the ▾. While Alt is held the badges show `Y` on the coloured part and `⇧Y` on the ▾. In an open palette the digit keys pick: 1 to 8 the swatches (each shows its digit), 0 "No highlight" / "Default colour" (#431).

### Changed

- Alt+Y and Alt+F (actions `note.highlight_colour` and `note.font_colour`) no longer open the palette but apply the current colour; the palettes have their own actions, `note.highlight_palette` and `note.font_palette` (#431).
- Shale is now licensed under the GNU GPL, version 3 or later (before: MIT; releases up to 0.6.7 stay MIT) (#434).

### Fixed

- Importing the newest templates from CTAN no longer gives up when the mirror CTAN picked is down: it tries two other mirrors (three in all), and the error names every mirror tried (#428).
- Test only: the clock-card media test is timed from the card's own start and its next wakeup, so it no longer fails on a loaded macOS runner (#430).
- A click on the copy button of a code box, on a fold marker or badge, or on a player button no longer moves the text cursor of the editor while the button is held, and when the keyboard goes back to a selection the end that moves stays where it was (#432).

## [0.6.7] - 2026-11-19

### Added

- **Updates from GitHub** (#421, ADR-0023): Shale can look for a new release (a short while after it starts and every 24 hours), check the download against the release's SHA-256 file and, as you choose in **Settings → Updates**, only tell you (**Notify**), download it (**Download**) or install it (**Install**); **Off** makes no request at all, and so does `SHALE_UPDATES=off` in the environment. Until you choose, the first update found asks. The notice has What's new, Skip this version and Later; after an install, **Restart now** saves everything and starts the new version, and the old program is kept as `shale.old` until the new one has run. A Linux folder or an `install.sh` install, a macOS app and a Windows folder update themselves; a package-managed install (AUR `shale-bin`, `/usr/bin`) and a development build are never touched and only get a notice, and a folder you cannot write gets the command to run. The checksum shows a download arrived whole, not who made it (#422).

### Changed

- The TeX Live install and the update check share one download helper (`curl` with a size limit, timeout and cancel).
- Forgejo CI: `v*` tags (release and check tags) take TeX Live for the TeX image and the install test from the homelab mirror named by the Actions repository variable `SHALE_TEX_MIRROR` (never committed), as the public CTAN mirror answered the runner with 403; the weekly run keeps the public default (#424, #371).

### Fixed

- `scripts/aur-update.sh` no longer uses GNU-only `sed -i`, so it and its tests run on macOS too (#423).

## [0.6.6] - 2026-11-19

### Fixed

- **Tests that failed on the Windows and macOS builds** (#415): the Finder `PATH` logic splits on `:` on every platform, and the tests for the GnuPG plan text and for Ctrl+Home / Ctrl+End in the front matter fold use the platform's own path separator and command key. No change to the app.

## [0.6.5] - 2026-11-19

### Added

- **Dates on property cards open the calendar** (#358). The date of an e-mail card and the time of an event card
  are links in the reading view: a click shows that day in the calendar of the sidebar (or the calendar tab when the
  panel is not in a sidebar view).

### Fixed

- **The bench-compare script test no longer runs the benchmarks in a shallow CI checkout** (#404). A shallow clone has
  no commit older than the harness to refuse, so the test skips that part there.
- **The GitHub release page lists every version since the last published one** (#406). Versions that were tagged on
  Forgejo but never reached GitHub (a red run is not mirrored) are no longer left out of the next release page: it
  shows the notes of each of them under its own version heading, and the release check checks the same text, so the
  GitHub build no longer fails for issues that an unpublished version already described.
- **A release no longer breaks its own landing** (#406). `make-release.sh` handed the last published release to
  everything it started, so the tests that `land.sh` runs failed on it; it now reaches only the release check, and
  the script tests ignore a value from the environment.

## [0.6.4] - 2026-11-19

### Added

- **Centred, right-aligned and justified paragraphs** (#340). A paragraph or heading between a line
  `<div align="center">` and a line `</div>` (also `align="right"` and `align="justify"`, the HTML that
  Obsidian shows too) is aligned that way in the reading view, the PDF export and the LaTeX export
  (`center` and `flushright`); the editor shows the two lines dimmed and the outline still lists a
  heading inside. Three new toolbar buttons (left, centre, right) put the paragraphs under the cursor
  or the selection into a wrapper, change it or take it off. The user guide's PDF note describes it.
- **Performance benchmarks** (#343). A build with the cargo feature `bench` (never a shipped build)
  runs `shale --bench <file.json>`: headless scenarios for opening and checking a vault, search, the
  link index, the graph, frames of the window, Word import, PDF export, mail, calendars, social
  feeds, git and git-LFS sync, and a worst case with everything loaded at once, each with time,
  allocations and peak memory, and flamegraphs through `scripts/bench.sh --flamegraph`.
  `scripts/bench-compare.sh` compares two commits (exit code 1 on a regression) from several
  interleaved runs of each, so a busy computer does not make false alarms: a time counts only
  beyond the spread of the runs, allocation counts and peak memory count on their own, and a scenario
  whose definition changed is marked `changed` instead of judged. It writes `compare.json` for an
  agent (with an agent playbook in `docs/perf/README.md`) and, with `--flamegraphs`, flamegraphs of
  both commits and their difference for what got slower. Every release stores its results in
  `docs/perf/results/`, compares them with the last release and stops on a regression
  (`--allow-perf-regression`, `--skip-bench`). `docs/perf/README.md` has the baseline and the weak
  spots it found (BUILD-028 to BUILD-038).
- **Folds are remembered across restarts** (#364). The folded blocks of a note come back the next time you
  start Shale, in the editor and in the reading view. They are kept per note in the vault's `.shale/state.json`,
  never in the note. A fold whose block you deleted is forgotten, a deleted note loses its entry, and a renamed
  or moved note keeps its folds.
- **Light and dark themes** (#401). Settings → Appearance has a **Theme** list: Shale (as before), Dracula,
  Nord, Catppuccin Mocha and Gruvbox Dark, and the light Catppuccin Latte, Solarized Light, GitHub
  Light and Gruvbox Light; a change applies at once. **Follow the system's light or dark mode** takes
  a light and a dark theme and switches with the system. Themes are Alacritty terminal colour
  files, read as they are: put any `.toml` of the alacritty-theme collection into the themes folder
  (Open themes folder, Reload themes) and it is listed by its file name; an optional `[shale]` table sets
  any colour exactly, and a broken file is skipped with its error listed (CFG-062 to CFG-065).

### Changed

- **Word import keeps the alignment of paragraphs** (#340). A paragraph or heading that is centred, flush
  right or justified in Word (directly or by its style) while the body text is not is written between
  `<div align="…">` lines; a left-aligned paragraph in a justified document gets `align="left"`.
  Notes imported earlier keep what they have until they are imported again.
- **A big vault is much faster** (#343). The benchmarks found the slow places and each one is fixed below. The
  timings come from the benchmark harness on large test vaults and are approximate; your computer will differ.
  The before and after of every area is in `docs/perf/README.md`.
- **Finding a file in the vault is a lookup** (#378). A file is found through a hash instead of a search, so
  a rescan of a large vault went from about 513 ms to 42 ms.
- **Backlinks, unlinked mentions, tasks and the sidebar search are kept** (#379). They are worked out once for
  a state of the vault and not again in every frame: an idle frame of a large vault went from about 60 ms to
  1.4 ms, and the backlinks view from 372 ms to 34 ms.
- **The task view draws only the rows in view** (#377). Rows far from the view are not laid out, so a
  task-view frame of a large vault went from about 727 ms (211 ms after the #379 change) to 2.9 ms.
- **The calendar remembers the occurrences it shows** (#380). The occurrences of a range are computed once
  until the events change; a calendar frame went from about 16 ms to 2 ms.
- **The social feed lays out only the posts near the view** (#381). Posts far from the view keep their space
  without being laid out; a feed frame went from about 46 ms to 0.9 ms.
- **The graph of a big vault moves faster** (#382). Above 300 notes the graph uses a quadtree for the
  repulsion and a time budget for its physics, and a graph frame went from about 373 ms to 30 ms. A graph of
  fewer than 300 notes is laid out as before.
- **A big vault opens faster** (#384). Its notes are parsed on several threads when it opens; opening went
  from about 140 ms to 74 ms.
- **The PDF export compresses its fonts once** (#386). The bundled fonts are compressed once per run
  and not once per document; exporting a long note went from about 113 ms to 98 ms. The compression
  level stays at 6, because levels 3 and 1 were measured and saved little time for larger files.
- **Every section heading in Settings and the dialogs has the same room above it** (#357). The mail accounts,
  LaTeX settings and setup, calendars, social accounts, data usage and import summary dialogs now set their
  sections apart by 24 points like the Settings pages, except the first heading at the top of a page, and the
  small hand-made gaps between related items are gone.
- **Saved posts write their header once, too** (#361). A note from a post or a thread has the
  author, date, link and the rest in its properties only, then goes straight to the text, as
  e-mails and events do. What the old list held and had no property gets one: `author-url`,
  `reposted-by` and `people`. The box **Header list in the note body** (Import dialog, Settings →
  Import) now also brings the Author / Posted / Source list back for posts. Notes saved before stay
  as they are.
- **Landing can take TeX Live from a local mirror** (#371, developers only). `scripts/land.sh` reads
  `SHALE_TEX_MIRROR` or the file `land/tex-mirror` in the git folder (never committed) and passes the
  mirror to the TeX Live install test and to the TeX test image; without a setting, and in CI, the public
  default is used.
- **Typing in a very large note is quicker** (#375). The editor formats the text of a note block by block
  (blocks of whole lines between blank lines, never cut inside a code fence, the front matter, a formula
  or a link) and keeps each block's format under its text, so a typed key formats the one block it is in
  and a cursor move to another line (Markdown preview) formats the two blocks it leaves and enters, instead
  of the whole note. On a note of 20 000 lines this took 25 ms of a key's 60 to 70 ms; the result is the
  same as before. Ordinary notes are not affected.
- **PDF paper look: tables like Word's** (#388, #389). In the plain paper look a table spans the full text width and has horizontal rules only (above, under the header, between rows, at the bottom), no vertical lines. The export dialog's "From the note" line now names the paper look and a note's heading weight and sizes.
- **The dev build keeps line tables only** (#390). The `dev` profile and its dependencies are built with
  `debug = "line-tables-only"` (BUILD-027): backtraces still show function names and `file:line`, and a
  worktree's `target/debug` becomes much smaller and links faster. A debugger no longer sees locals and
  types; `CARGO_PROFILE_DEV_DEBUG=true cargo build` brings them back for a debugging session.
- **The widths of the sidebars are kept** (#393). The widths the left and the right sidebar were dragged to come back after a restart (`left_sidebar_width`, `right_sidebar_width` in the settings). "Reset layout" in the ribbon's menu also resets them.
- **The colours of the window come from a palette** (#401). Every colour is read from the palette of the
  current theme instead of from constants (CFG-061); Shale's own palette has exactly the colours of
  before, so nothing looks different. The PDF export always prints with Shale's palette.

### Fixed

- **TeX Live install and update repair a font that cannot be loaded** (#362, #327). After an install or update Shale builds
  the font list of TeX once and compiles the test document; if a font cannot be loaded (the install once stopped at
  `lmroman10-regular`), it installs the font packages again from another mirror, rebuilds the list and tries once more.
  The message that ends an install or update names the mirror it came from, and a warning names it too. A compile that
  stops at such a font says in plain words that the fonts or the font list of the TeX look incomplete.
- **A mirror that hands out damaged packages is left for another one** (#362, #327). `tlmgr` skips packages whose checksums
  differ (a mirror in the middle of a sync) and still reports success; the install, the update, the font repair and the
  test image now notice that, try a fresh mirror (three runs at most) and otherwise say which packages and mirrors failed.
- **Mail, Calendar, Tasks, Graph and Settings-file tabs come back after a restart** (#387). They were
  dropped; now every tab returns in its pane and position, pinned as before. The mail tab comes back on
  its folder and open message (the first folder when they are gone), the calendar on its mode and day,
  Tasks with its filter and the graph with its switches. Nothing is asked when they come back.
- **The tag CI is green again on its Linux image** (#391). Three tests depended on the machine: one
  expected the local hour of an imported mail (the CI container runs in UTC), two expected GnuPG to
  refuse an unknown option in `gpg-agent.conf` (GnuPG 2.2 of the CI image accepts it). They no longer
  depend on the timezone or the GnuPG version. No change for users.
- **The media tests no longer fail now and then under load** (#392). The tests for a damaged video, a missing
  ffmpeg and the seek in the progress bar wait for their condition instead of a fixed pause. This changes
  tests only, not the app.

## [0.6.3] - 2026-11-19

### Added

- **A note says how its PDF is printed** (#339). The properties `print-paper` (`A4`, `A5`, `Letter`,
  `Legal` or `<W>x<H>mm`), `print-margins` (four numbers in mm), `print-font` (`serif`, `sans`,
  `mono`), `print-font-size`, `print-line-spacing`, `print-paragraph-spacing`, `print-align` (`left`
  or `justify`), `print-heading-color` (`#RRGGBB`), `print-title` and `print-toc` are read by the PDF
  export; each is optional and a bad value is ignored. The export dialog opens with the note's paper,
  margins, text size, title and contents filled in; the other keys are read from the note when you
  export. The serif font is the bundled Liberation Serif (Times-compatible). The user guide lists
  every key in the PDF note.
- **A department logo beside the university's** (#341). Departments and institutions (the HRZ, the
  faculties, …) have a logo of their own, and documents show it with the TU logo. Every template set has
  an optional second logo slot: **Choose department logo…** and **Remove department logo** in Settings →
  LaTeX → Template sets, a drop while that form is open, and a second field "Department logo" on the logo
  step of the guided setup (a dropped file is the university's logo while that is missing, else the
  department's, and a message says which). Documents show it **below** the TU logo, right-aligned and as
  high, as the TU's rule for a second logo says: publication, report, thesis, doctoral thesis, leaflet,
  poster, scientific poster, slides and letter. Exercise sheets and announcements have no room for it and
  do not show it. The export dialog has a **Department logo** box when the set has one (on by default,
  greyed out for those two kinds); the test page shows it too. A kind says where its class puts the logo
  with the new `department_logo` key of its manifest.
- **Properties as a card in the reading view** (#351). The front matter of a note is no longer a wall of
  YAML: an imported mail opens with a mail header (sender, date, to / cc, subject, tag chips), an event
  with its time, place, attendees and a repeats badge, a Word import with one chip for its page
  (`A4 · 2.5 cm margins · 11 pt`), any other note with key and value rows. Ids (`message-id`,
  `event-uid`, `source`) and the `print-*` settings are left out; a ▸ toggle shows every property. A
  person with a contact note is a link. New setting **Properties in the editor / in the reading view**
  (Settings → Appearance: folded, card or raw; folded in the editor and card in the reading view by
  default). In the editor a note opens with its properties folded to one summary line (`▸ Properties · email · Anna Müller · …`); the cursor moving into it opens the raw YAML and folds it again when it leaves, and the setting `Raw` leaves it open.
- **Option "Header list in the note body"** in the Import dialog and Settings → Import (off by default)
  brings the list back for programs that do not show properties (#352).
- **Mail notes fold their noise** (#353). An imported mail (`type: email`) opens with its quoted replies
  (`… 12 quoted lines`) and its signature folded; a line `-- ` up to the next heading or the end is a
  foldable signature in any note. Click a badge to read the text; the folds are never written into the note.
- **A summary after an import of two or more items** (#354). The window "Import summary" lists the new
  notes, each with its name, a line about it (an e-mail: sender and date; an event: time and place;
  other notes: their first line) and an **Open** button, the files that were saved in the media folder
  and anything that went wrong. **Open all in tabs** opens every new note in a tab of its own. One item
  is opened as before.
- **Fold quotes, lists and heading sections in the editor** (#355). A heading section, a quote, a list
  item and a whole list can be folded: the block shows its first line and a muted `… n lines` badge, the
  rest is hidden (no line numbers for it), with the Markdown preview on and off. A ▾ / ▸ marker left of
  the first line (shown on hover, always for a folded block) and the badge fold and unfold with the mouse;
  **Ctrl+Shift+K** folds, **Ctrl+Shift+J** unfolds, **Ctrl+Shift+O** / **Ctrl+Shift+I** fold or unfold all
  (Settings → Keybindings → Note view), and vim-style editing has `za` `zc` `zo` `zM` `zR`. The cursor never
  stays in hidden text (moving into a fold, a link or a search hit opens it). Folds are kept for the session,
  never written into the note.
- **Code blocks as boxes** (#356). With the Markdown preview on, a fenced code block is a rounded box on the
  code background with a thin border, the ``` lines hidden (they show again when the cursor is in the block)
  and a small badge at its top right with the language (`code` when there is none). The reading view draws
  the same box. A code block folds like a quote or a list (`… n lines`, the marker, **Ctrl+Shift+K**, vim's
  `za`), also with the preview off.
- **Page breaks in the PDF and TeX export** (#359). A line `<div style="page-break-after: always;"></div>`
  (the form Obsidian writes; `page-break-before: always`, `break-after: page` and `break-before: page`
  work too) starts a new page in the built-in PDF export and writes `\newpage` in the LaTeX export, with
  no empty page at the top of a page or at the end of the note. The editor's Markdown preview and the
  reading view show it as a dashed rule labelled "Page break"; the new toolbar button "Page break"
  (Alt+J) inserts the line.
- **`print-break-before`** (#359): a note property with a heading level from 1 to 6; every heading up to
  that level starts a new page in the PDF and in the LaTeX export of an article or book. The export
  dialog has a box "Start each # heading on a new page", filled from the property, with the level next to it.
- **Word import keeps page breaks** (#360). A manual page break, a paragraph with "page break before"
  and a section break that starts a new page become a line `<div style="page-break-after: always;"></div>`
  in the note, so the PDF export breaks the pages where Word did. When Heading 1 (or Heading 2 …) starts
  a page in Word, the note gets the property `print-break-before: <level>` instead of a line before each
  heading.
- **Keep the signing key unlocked** (#363). Accounts…, Encryption shows how long GnuPG keeps a passphrase
  (10 minutes after the last use and 2 hours at the latest, unless set otherwise) and, with "Ask for the
  passphrase again after" (8 hours, 1 day, 1 week) and "Change with gpgconf…", can make that longer through
  GnuPG's own `gpgconf --change-options gpg-agent`. It shows the file and the two lines first and writes only
  after "Write with gpgconf". The same lines and the reload command are shown for doing it by hand, with the
  keyring tip of your system ("Save in password manager" on Linux, "Save in Keychain" on macOS). Shale still
  never handles a passphrase.
- **Fold in the reading view** (#364). The reading view folds heading sections, quotes, list items and lists,
  code blocks and signatures like the editor, with the same folds: fold a block in one and it is folded in the
  other (while Shale runs; never written into the note). A ▾ / ▸ marker left of the first line (on hover, always
  for a folded block) and the `… n lines` badge under a folded block fold and unfold with a click; **Ctrl+Shift+O**
  and **Ctrl+Shift+I** fold and unfold all there. A footnote jump or a click on a heading in the outline opens a
  fold that hides its target; tables, formulas and embeds inside a fold are not drawn. The properties card keeps
  its own toggle. The timing of the block finder on a large note is measured by an ignored test
  (`large_note_timing`).
- **A copy button on code blocks** (#365). A code box has a small copy icon at its top right, left of the language
  badge, in the editor (Markdown preview on) and in the reading view: it shows while you point at the box (in
  the editor also while the cursor is in the block, and always on a folded block's row). A click copies the code
  inside the block, without the fences and without a newline at the end, so a pasted command does not run at
  once; the icon turns into a tick and "Copied" for a moment. It does not move the cursor or unfold the block.
  The key **Ctrl+Shift+C** (`note.copy_code`, Keybindings, Note view) copies the block at the cursor.
- **A plain paper look for the PDF of a note with `print-*` properties** (#367). A note with any of the
  `print-*` properties is exported like a document on paper: list bullets and numbers in the text
  colour, a quote indented without a bar, inline code in the mono font without a dark box, code blocks
  on light grey with dark text and no syntax colours, and tables with thin black lines and a bold
  header without a fill. New properties `print-heading-weight` (`normal` or `bold`) and
  `print-heading-sizes` (six sizes in pt for the heading levels, such as `"16 13 12 11 11 11"`). Notes
  without `print-*` properties print as before.
- **Landing and development metrics for Prometheus and Grafana** (#368). `scripts/land.sh` now records
  every landing (result, failing step, duration of each step, load) in the git folder, and
  `scripts/dev-metrics.sh` writes them, with the build processes, agents, GitHub issues, releases and
  the Forgejo run of each tag, as a text file for node_exporter's textfile collector. A systemd user
  timer and a setup guide are in `tools/dev-metrics/` and `docs/dev-metrics.md`.

### Changed

- **Word import drops the table of contents** (#346). A Word table of contents (its title and the run of
  entry lines such as `Einleitung 2`) is no longer imported as plain paragraphs, because the PDF and
  LaTeX exports make their own contents page and showed both. Notes imported earlier keep the lines
  until they are imported again.
- **Word import keeps more text colours** (#347). Colours that come from a character style, a paragraph
  style (also through the styles they are based on) or a table style become `<span style="color: …">`
  like direct colours, and theme colours (`accent1`, `text2`, …) with their tint and shade are resolved
  to their hex value, also for `print-heading-color`. The colour of the body text, of headings (Heading
  1 to 9, Title, Subtitle) and of links is not tagged.
- **The colour buttons of the toolbar are split buttons** (#350). A click on the highlight or font
  colour applies the colour it shows at once (neon yellow and red at start, then the last colour
  picked); the ▾ beside it opens the palette as before. Alt+Y and Alt+F still open the palette.
- **Imported e-mails and events write their header once** (#352). The sender, recipients, date, place,
  organizer and the rest are in the note's properties only; below them the note goes straight to the
  title, the attachments and the message (an event: the title and its notes), instead of repeating
  them as a list of `**From:**`, `**To:**`, `**Date:**` lines. What the list held and had no property
  gets one: `people`, `original` and an unreadable `date` for e-mails; `repeats`, `organizer`,
  `attendees`, `status`, `url`, `people` and `original` for events. Notes imported before stay as they are.
- **Imported mail text is tidied** (#353). What an HTML mail leaves behind is cleaned on import: three or
  more blank lines in a row become one, trailing spaces go, and a long tracking link (a very long address
  with a query string) becomes a short Markdown link showing the host, `[example.org](https://…)`. Short
  links and links that are Markdown already stay.
- **Pictures among a mail's attachments are small embeds** (`![[file.jpg|200]]`, 200 points wide) instead of
  full-size embeds; other attachments stay links.
- **The signature stays recognisable.** It starts at a line that is exactly `-- ` (a bare `--` is made
  into that, with a blank line before it), and a quoted reply stays a run of `>` lines, so the editor can
  fold both (#353).
- **More room between the lines in Settings and the dialogs** (#357). Wrapped text has 4 points more between its
  lines, a new setting, paragraph or step is set apart by 8 points (more than the gap inside one item), and a new
  section of Settings by 24 points. The spacing is on a 4-point raster and applies to Settings and every dialog; the
  sidebar, the editor and the main window keep their spacing.
- **Word import: closer to Word** (#366). Highlights are written in Word's real colour, yellow too
  (`<mark style="background: #FFFF00;">`), not as `==text==`, which prints a paler yellow. The note's
  properties now also hold `print-heading-weight` (`normal` or `bold`) and `print-heading-sizes` (the pt
  of Heading 1 to 6) from the heading styles, and `numbered-headings: false` unless Word numbers
  Heading 1, so headings are not numbered where Word does not number them.
- **Folding is cheap on very large notes** (#369). Finding the blocks of a 20 000-line note took 20 ms on every
  frame (mostly counting equal titles) and is now 1 ms, and is skipped while the text is unchanged;
  looking up many folded blocks is linear. The reading view of a note of 2 000 lines or more draws only what is near the
  visible part (about 8 ms per frame instead of 120 ms for 20 000 lines); jumps to footnotes and headings still work.
- A folded code block in the reading view is one row: the `… n lines` badge sits in its box next to the language
  badge instead of under an empty box.
- **Faster real-server checks before a landing** (#370). The LuaLaTeX suite (`tex_env`) of
  `scripts/land.sh` runs with four test threads instead of one (about 36 minutes before);
  `SHALE_ENV_TESTS_TEX_THREADS` sets the number. The CalDAV, mail, install and import suites stay at one thread.
- **The editor is fast on very large notes** (#372). A frame of a 20 000-line note took 180 to 260 ms and
  now takes a few milliseconds while nothing changes (the cursor blinking, the pointer moving): the laid-out note, the
  tables and footnotes, the counts of the status bar and the places of the fold markers, code boxes and heading
  numbers are kept until the text, the line the cursor is in (in the Markdown preview) or the view changes. Typing
  a key takes about 60 to 70 ms on such a note (before: 250 ms or more); ordinary notes are not affected.
- **The macOS download is a dmg** (#373). `shale-<version>-macos-arm64.dmg` opens to `Shale.app` and an
  `Applications` link to drag it onto, with a full-size icon (a 1024 pixel picture was added to the set) and a bundle that is signed ad hoc, so macOS offers
  "Open Anyway" (right-click, Open) instead of calling it damaged; it is still not notarised, and the
  Keychain may ask again after an update. An app started from Finder or the Dock now also finds the
  programs Homebrew installs (`git-lfs`, `ffmpeg`, `gpg`, `pandoc`): `/opt/homebrew/bin`,
  `/opt/homebrew/sbin` and `/usr/local/bin` are added to its search path.
- **The editor comes back as you left it** (#374). After a restart each note opens with its cursor or
  selection and scrolled where it was, in every pane, and a note in the reading view stays in it. The
  current colours of the toolbar's highlight and font colour buttons are remembered in the vault too.
  The session state is written every few seconds when something changed, and at exit.

### Fixed

- **Default keys that the system or the desktop takes for itself** (#345). No default key is one
  that macOS, Windows or the Linux desktops reserve (KEY-019). On Linux and Windows: previous / next
  tab are **Ctrl+PageUp / Ctrl+PageDown** (were Ctrl+Alt+H / L), next / previous pane **F6 /
  Shift+F6** (were Ctrl+Alt+→ / ←, which switch workspaces on most desktops) and close pane
  **Ctrl+Shift+W** (was Ctrl+Alt+W, which closes a pane on Hungarian and Czech keyboards where
  AltGr+W is `|`). On macOS the keys that move the keyboard one place left / right are **Cmd+Shift+H / Cmd+Shift+L**
  (Cmd+H hides the app), back / forward **Cmd+[ / Cmd+]** (Option+← / → move by word) and previous /
  next tab **Cmd+Opt+← / Cmd+Opt+→** (Cmd+Opt+H hides the other apps). The Alt keys of the open mail's
  buttons have no default on macOS, like those of the note buttons. A key you set yourself is not
  refused for being reserved, and a key you changed keeps working. The Back and Forward buttons show
  the key that is set.
- **A release or check tag can no longer lose its notes to a landing that comes meanwhile** (#348).
  `scripts/make-release.sh` and `scripts/make-tag.sh` hold the landing lock from before they read
  `origin/main` until the tag is pushed, so a branch landed by someone else waits and lands after
  the tag (FORGE-011, FORGE-013, FORGE-014). Before tagging they run the release check on the landed
  merge and, for a release, require `docs/changelog-pending/` to be empty there; if that fails nothing
  is tagged, the missing issue is named, and running the script again for the same version, after the
  entry landed, tags `origin/main`.

## [0.6.2] - 2026-11-18

### Added

- **Word import keeps the look** (#338). A Word file's page setup, body font family and size, line and
  paragraph spacing, alignment and the colour of Heading 1 are written into the note's properties
  (`print-paper`, `print-margins`, `print-font`, `print-font-size`, `print-line-spacing`,
  `print-paragraph-spacing`, `print-align`, `print-heading-color`, `print-title`, `print-toc`), so the
  PDF export looks like the Word document. Text colours and highlight colours (other than yellow)
  become `<span style="color: …">` and `<mark style="background: …">`. Centred and right-aligned
  paragraphs are not kept yet (#340).

### Changed

- **A Word import writes a properties block every time**, not only when the original is kept
  (`source` is still there only with the original). A Word file's Title and Subtitle now become a
  `#` heading and an italic line instead of being dropped.

## [0.6.1] - 2026-11-18

### Added

- **Install script for Linux** (#330). The Linux download now has `shale/install.sh`, which works on
  any distribution: `./install.sh` installs the program to `~/.local/bin` and the app menu entry and
  icons (all sizes) to `~/.local/share`, `--prefix /usr/local` installs for all users,
  `--uninstall` removes exactly what it installed. It runs again to upgrade, warns when the program's
  folder is not on `PATH` and names missing libraries with the package names for Arch, Debian and
  Fedora (BUILD-025). There is no AppImage (it needs FUSE 2 and has no menu entry) and no Flatpak
  (its sandbox would block vault folders and the programs Shale starts).
- **Arch Linux package** (#337). `packaging/aur/shale-bin/` has a PKGBUILD for the AUR package
  `shale-bin`, built from the Linux download of a release: the program, the app menu entry, the
  icons, the licence and the documentation are installed system-wide, and the optional programs
  (git, git-lfs, curl, ffmpeg, gnupg, pandoc) are named as optional dependencies. `scripts/aur-update.sh`
  moves it to a new release (version, checksum, `.SRCINFO`) (BUILD-026).

### Security

- **lettre updated to 0.11.24** (#331 to #336, RUSTSEC-2026-0560 to 0565): STARTTLS response
  injection (#331), missing dot-stuffing after a bare CR or LF (#332), a panic on a white-space EHLO
  line (#333), a quoted local part sent to a different address (#334), a panic on a CR or LF in a
  display name (#335) and unbounded buffering of SMTP replies (#336). Shale sends through its own
  SMTP client, which already refuses bare line breaks and dot-stuffs, so only the message builder
  fixes (#334, #335) touched Shale's path; both are now covered by tests (MAIL-125).

## [0.6.0] - 2026-11-18

### Added

- **Downloads for macOS and Windows** (#71). Every release page now has `shale-<version>-macos-arm64.tar.gz`
  (Apple silicon) and `shale-<version>-windows-x86_64.zip` next to the Linux tarball, built, tested and
  packed the same way (the program, the licence, the README, the changelog, the icon and the docs with the
  user guide), each with a `.sha256` file and covered by the release's build attestation. They are not
  signed or notarised: the release notes and the README say how to start them past macOS Gatekeeper and
  Windows SmartScreen. The release is published only when the Linux, macOS and Windows builds all passed
  (BUILD-024).

## [0.5.1] - 2026-11-18

### Added

- **A folder as one PDF through a LaTeX template** (#309). The export dialog of a folder has the same
  engine choice as a note's: with **LaTeX template** the folder's book is written as one document of a
  kind of the article or book family (publication, report, exercise, thesis, PhD thesis; slides, letters
  and posters are greyed with the reason). In a thesis the subfolders become `\part`s and the notes
  `\chapter`s, in an article kind the same starts at `\section`; the folder notes' text goes under their
  part and the top folder note's before the first chapter; the fields start with the top folder note's
  properties; links between the chapters go to their chapter or heading (`\hyperlink`); pictures of the
  same name in different folders stay apart. LaTeX numbers the parts and chapters and makes the contents
  and the bookmarks (BOOK-013 to BOOK-017).

### Fixed

- **Installing or updating Shale's TeX Live no longer fails on an older CTAN mirror.** The default
  download address sends each request to some CTAN mirror, and the installer and the package step could
  end up on two mirrors of different age; the package manager then refused the older one ("seems to be
  older than the local installation"). An install or update now asks once which mirror to use and takes
  everything from that one mirror, and if that mirror is behind your installation it tries another one,
  three times at most (#320).
- **Windows: new notes and renames with a path over 260 characters work.** A vault deep in your profile
  folder plus a long note name (up to 200 bytes) went over Windows' old path limit, and creating or
  renaming such a note failed with "the system cannot find the path specified" (#321).
- **macOS and Windows: a rename that only changes letter case works** (`plan` → `Plan`). Before, it was
  refused as "a file with that name already exists", because these systems treat both spellings as the
  same file (#321).
- **Names check: a numbered name stays within 200 bytes.** When the portable name the check proposes is
  taken, the number now replaces the end of a long name instead of making it too long again (#321).

### Internal

- **macOS: the closed-port test helper is refused again instead of timing out.** The helper for
  tests of an unreachable server held a bound socket that does not listen on every Unix. Linux
  answers a connect to it with a refusal, but macOS drops it, so the connect timed out and two
  tests failed on the v0.5.0 tag. On macOS the helper now holds the port of a connected socket,
  which is refused and which a plain bind does not get; Linux and Windows keep the bound socket,
  which no bind gets at all. The comment of `ClosedPort` explains the rules of each system (#302).
- **The TeX test image uses one mirror too**: `tests/tex-env/install-texlive.sh` installs TeX Live in one
  step from one resolved mirror, retries `tlmgr` on a fresh mirror when its mirror is older, and records
  the mirror in `/etc/shale-tex-build`. This fixes the red env-tests job of the 0.4.1 tag (#320).
- **The names-check tests run on macOS and Windows**: the check of a folder works on a list of names, so
  names those systems cannot store (`a:b.md`, `Plan.md` next to `plan.md`) are tested everywhere; the
  parts that need such files on disk find out at run time whether the file system holds them and are
  skipped with a note where it does not (#321).
- **The test of "Update set" runs on Windows too** (#323). It wrote the folder it imports from into
  `set.toml` by hand, and a Windows path's backslashes are escapes in a TOML string, so the set could
  not be read and had no **Update set** button. The test now writes `set.toml` the way an import does,
  and a new test checks that a Windows path of a local source is read back unchanged. Sets imported on
  Windows were not affected: the import always wrote the path escaped.
- **Tag runs of the `env-tests` job are faster** (#325). Refreshing the TeX Live image, the real
  TeX Live install and the template import now run only in the weekly scheduled run, not on every tag
  (ADR-0021); a tag run builds the TeX image from its cache and runs the CalDAV, mail and TeX
  compile tests.
- **A mail UI test no longer races on slow machines** (#326). The test for a mail that may have
  been sent waited for the Outbox entry to read "may have been sent" and then expected the notice
  at once, but the entry is re-read from disk before the send job's answer adds the notice; on the
  slower Windows runner the check came in between. The test now waits for both. Shale itself
  was not affected: the mail was classified correctly.
- **Release tags and the weekly run check the current TeX Live; check tags do not** (#325). The
  refresh of the TeX Live image, the real TeX Live install and the template import run only in the
  weekly run and for release tags (`vX.Y.Z`), not for check tags (`vX.Y.Z-rc.N`, ADR-0021), which
  build the TeX image from its cache and run the CalDAV, mail and TeX compile tests. This replaces
  the earlier note that only the weekly run did.
- **Tag runs of the `env-tests` job reuse the TeX image** (#325). Podman's storage of the job is kept on
  a volume of the homelab runner (ADR-0022), so a check tag run no longer builds the TeX Live image and pulls
  the CalDAV and mail images again; unused images are pruned after every run.

### Tests

- **The folder-note test of the PDF book passes on Windows** (#322). It compared the folder note's path
  as OS text (`T\A\Index.md` on Windows) with a vault path; it now compares it as a vault path with `/`
  (`vault::rel_to_string`) and as the vault's own path. The book itself was not affected: it only uses
  the vault's paths and compares them as paths, never as text.

## [0.5.0] - 2026-11-17

### Added

- **Template sets for the LaTeX export.** Settings → LaTeX → Template sets imports the templates a PDF
  is made with into your vault (`templates/tex/<set>/`), so they are synced and backed up with your
  notes. **Import TU Darmstadt templates** downloads the tested tuda-ci 4.06 (its checksum is checked),
  makes the class files with docstrip and sets up the 11 document kinds (publication, report, exercise
  sheet, thesis, doctoral thesis, slides, letter, poster, scientific poster, leaflet, announcement), each a
  small `kinds/<kind>.toml` you can edit. The newest version from CTAN, a GitHub repository, a `.zip`,
  a `.tar.gz` or a folder can be imported as well (a set without Shale's manifests is imported without
  kinds, which are added by hand); archives are read by Shale itself and anything that could write
  outside the set's folder (`..`, absolute paths, links) refuses the whole archive. Importing is a job with
  progress and Cancel and never leaves half a set in the vault; **Update set** keeps your `settings.toml`
  and logo and moves the old files to the vault's trash; **Remove set…** moves a set to the trash.
  **Test page** compiles a small document of the set with your TeX and opens the PDF. The university's logo
  may not be redistributed: **Choose logo…** copies yours into the set, and until then compiles use a
  placeholder and the set says "logo missing: exports are not CI-conformant". The export dialog and the
  conversion of notes follow with the next steps (TEX-005 to TEX-007, TEX-024 to TEX-027, #280, #277).
- **Export a note to PDF through a LaTeX template** (#281). The export dialog of a note has an engine
  choice at the top: **Built-in** (the default, as before) or **LaTeX template**. With the template you pick
  a template set of your vault and a kind (publication, report, exercise sheet, thesis, doctoral thesis,
  slides, letter, poster, scientific poster, leaflet, announcement), fill the kind's fields (they start
  with the note's properties: `author`, `subtitle`, `reviewer`, `recipient`, `subject`, … and a note's
  name is its title), switch the table of contents (for the kinds that have one) and press Export:
  Shale writes the note as a LaTeX document and compiles it with LuaLaTeX in the background, with
  **Cancel**. Headings follow how they are nested starting with `#`: sections for a publication,
  chapters for a thesis, a section and slides for slides (`#` a section, `##` a slide), bold lines in a
  letter, boxes on a scientific poster; the numbers follow the note's setting and the contents and
  the PDF bookmarks list every level. Emphasis, strike-through, inline code, fenced code in its syntax
  colours, quotes, lists, task lists, tables (alignment, header, the column widths you set), web links,
  the colours and highlights of the editor, pictures sized as in the editor, drawings as vector
  graphics and PDF pages are written, and every special character of a note stays text: a note
  cannot run a command or end the document. A file that is missing is a visible line instead of a failed
  compile. When LaTeX fails, the dialog shows the file and line or the missing package, and **Save the
  .tex** writes `main.tex` and its pictures into a folder next to the PDF to debug it with your own TeX.
  The dialog remembers the last engine, set and kind in the vault, and a note can name its template
  with `latex-template: tuda/thesis`. The 11 kinds of the TU Darmstadt set are tested in German and
  English against a real LuaLaTeX (TEX-008 to TEX-016, TEX-018, TEX-019, #281, #277).
- The test image and the managed TeX Live install `ulem` (strike-through) too.
- **A guided setup for the LaTeX export** (#282): **Settings → LaTeX → Set up LaTeX export…**, and by itself
  the first time you choose **LaTeX template** in the export dialog of a vault where no TeX is usable or no
  template set is there (the hints of that dialog for a missing TeX, template set or logo have a **Set up…**
  button as well). It is for people who are not firm in TeX but want to use their university's templates, and
  takes five steps with a step indicator, Back, Next and Cancel, a green tick on every step that is done
  already: **TeX** (found, or installed after you agree: about 100 MB to download and 330 MB on disk, with
  progress and Cancel; the built-in export needs none of it), **Templates** (the tested TU Darmstadt version,
  the newest from CTAN, a file, a folder or GitHub, or a set the vault has), **Logo** (the university's logo
  may not be shipped with Shale: the step says where members of the university get it and takes the file by
  path or by **drag and drop onto the window**; Later skips it and exports carry a placeholder), **Your
  details** (the accent colour as swatches with their codes `0a` to `11d`, the language, your department and,
  if you like, your name, written to the set's `settings.toml` and kept by an update) and a **Test page** that
  is made with your templates and details and opened, or, when it fails, explained in words with **Save the
  .tex** and **Run again**. The setup opens by itself once per vault and returns to the export dialog (on the
  LaTeX engine, with the set chosen) or to Settings.
- **Drag and drop onto the setup and onto Settings → LaTeX**: a PDF or PNG dropped while the setup is on its
  logo step becomes the set's logo, a `.zip`, a `.tar.gz` or a folder dropped on the templates step is
  imported as a template set, and the same works on Settings → LaTeX (an archive or folder is imported, a logo
  goes to the set whose **Choose logo…** is open or to the only set that has a logo slot). These files are no
  longer offered to the Import dialog as notes or media (TEX-017, TEX-028).
- A set's `settings.toml` has an `author` (the guided setup asks for it): it fills the author field of the
  export dialog, and the document, when a note gives none; the `department` does the same for the kinds that
  have one (TEX-018).
- **Word files become notes.** With **Settings → Import → Import Word files as notes** ticked and
  [pandoc](https://pandoc.org) installed, a dropped or picked `.docx` file is a "Word document" in the Import
  dialog and becomes a note: headings, emphasis, underline, sub- and superscript, links, lists, tables
  (with merged cells too), footnotes, math, highlights and pictures with their captions. Pictures and the
  kept original (box "Keep the original .docx") go into one folder `z_media/<year>/<month>/import_docx_<name>/`.
  Pandoc runs in the background with a two-minute limit; a file it cannot read leaves nothing in the vault
  and the message names the file and pandoc's first error line. The settings `docx_import` and
  `pandoc_path` are new; Settings has an Import tab that shows where pandoc was found, its version, and how
  to install it. Off, or without pandoc, a `.docx` is an attachment as before (IMP-035 to IMP-039, #295).
- **Portable file names.** `fsutil::portable_name` makes names that work on Linux, macOS and Windows (no
  characters Windows forbids, no trailing dot or space, no device names like `CON`, at most 127 bytes);
  the Word import uses it first (VAULT-026, #298).
- **Footnotes, underline, subscript, superscript and line breaks in table cells are shown** (#296).
  A footnote reference `[^1]` that has a definition `[^1]: text` (continuation lines indented by four
  spaces or a tab) is a small raised label in the link colour, with its brackets hidden by the Markdown
  preview; the definition shows its label raised and its text a little smaller, and a reference without a
  definition stays as written. In the reading view a click on a reference scrolls to its definition and a
  click on the label of a definition scrolls back. `<u>text</u>` is underlined, `<sub>…</sub>` lowered and
  `<sup>…</sup>` raised and smaller, read with the same rules as `<mark>` and `<span>` (any letter case,
  nesting, pairs only, nothing in code), and `<br>`, `<br/>` and `<br />` inside a cell of a table start a
  new line in the cell (the cell editor keeps the tag). All of it shows in the editor's Markdown preview,
  the reading view, table cells, the outline and the PDF export, where a footnote reference links to its
  definition. These are the forms pandoc writes for a Word document, and common in hand-written notes
  (EDIT-045, EDIT-050, EDIT-051, PDF-011).

- **Footnotes, underline, sub- and superscript and line breaks in table cells are written by the LaTeX export** (#296): `\footnote{…}` with the text of the definition, `\underline`, `\textsubscript`, `\textsuperscript`, and `<br>` as a line break in the cell (TEX-029).
- **Math is typeset** (#297). A formula between dollar signs, `$E = mc^2$`, is set in the text; `$$…$$` on a
  line of its own, `$$` lines around several lines, or a ```` ```math ```` block is set centred in display
  style. Shale does it itself, in pure Rust, with the bundled font STIX Two Math (SIL Open Font License) and
  its OpenType MATH table: no TeX is needed. Supported: letters in math italic, digits and operators
  upright, groups, super- and subscripts, `\frac` `\dfrac` `\tfrac` `\binom`, `\sqrt` and `\sqrt[n]`, Greek
  letters, relations, binary operators, arrows and symbols, big operators with limits (`\sum` `\prod` `\int`
  `\iint` `\oint` `\lim` …, `\limits`, `\nolimits`), function names and `\operatorname`, `\left…\right`
  delimiters that grow, accents, `\text`, `\mathrm` `\mathbf` `\mathit` `\mathbb` `\mathcal`, spaces, and the
  environments `matrix` `pmatrix` `bmatrix` `vmatrix` `cases` `aligned`. `$5 and $10` is no formula, and
  nothing in code or front matter is one. It shows in the reading view, the editor's Markdown preview (the
  cursor line shows its TeX), table cells, the outline and the PDF export (as sharp vector outlines). A
  formula Shale cannot typeset (an unknown command, unbalanced braces, more than 64 levels or 10 000
  characters) stays as its TeX in the code style, with the reason when you point at it. This is how a Word
  document's formulas, which the pandoc import writes as `$…$`, look (EDIT-046 to EDIT-049, PDF-012).

- **Math is written by the LaTeX export** (#297): a formula Shale can typeset goes to LuaLaTeX unchanged as `\(…\)` or `\[…\]`, one it cannot is written as code, so a note cannot run TeX through a formula; `%`, `#`, `&`, `^`, `_`, `$`, `~` inside `\text{…}` must now be written with a backslash (TEX-029).
- **Every name Shale writes is portable.** A name you type for a new note, folder or drawing, or for a
  rename (the title line too), is no longer taken as typed when Windows cannot have it: `< > : " / \ | ? *`
  and control characters become `-`, a trailing dot is dropped, a device name like `CON` gets `_`, and the
  name is cut to 200 bytes. The message tells it ("Saved as `a-b.md`: `:` is not allowed on Windows") and
  links, also a red link you followed, use the name the file got. The media folder, the imports and the
  people notes use names of at most 127 bytes. Existing files are not renamed by this (VAULT-027, #298).
- **Check names for Windows and macOS.** Settings → Vault lists, from a background job, the files and
  folders whose names would break on another system (forbidden characters, a trailing dot or space,
  device names, names over 200 bytes, paths over 240 characters, names that differ only in letter case),
  each with the name it would get. Rename one, or all after a question: links are rewritten as for any
  rename and a name that is taken gets ` 2`, ` 3` (VAULT-028, #298).
- **Esc keeps the cursor in place.** In Vim-style editing, Esc from insert mode now leaves the cursor on the
  character right after where you stopped typing instead of stepping back one character. Settings → Vim →
  "Esc from insert mode" (`esc_cursor` in the settings file) brings back Vim's step back (#303).
- **A Vim tab in Settings**, listed under Editor and drawn indented: the Vim-style editing switch, the cursor
  of normal mode, "Esc from insert mode" and the link preview size moved there from the Editor tab. Editor has
  a "Cursor" section for the cursor while typing and the blinking (#303).
- **A folder as one PDF, a book** (#306). **Export to PDF…** in the menu of a folder in the file list, and in
  the menu of the vault (right-click the empty space under the tree), writes the notes of the folder
  and its subfolders as one PDF: a title page, one table of contents, every note on a new page, numbered
  headings that continue the chapter's number, a small running header with the chapter's title, links
  between the chapters and nested bookmarks. A folder prints as a book without renaming anything: its
  notes are the chapters (`export: false` leaves one out), a folder note (`index.md`, `README.md`, the note
  named like the folder, or `folder-note: true`) introduces a folder and gives the book its `title`,
  `subtitle`, `author` and `date`, and the reading order is the folder note's `order:` list, else the order
  of its links, then the other notes and folders by name with numbers by value. The dialog has a folded
  **Reading order** to check the tree and runs the export in the background with Cancel.
  `shale --export-pdf <folder> <file.pdf>` writes the book without opening a window, and
  `scripts/userguide-pdf.sh` makes the PDF of the user guide, which now follows the convention
  (BOOK-001 to BOOK-012).
- **The user guide as a PDF**: every release has `shale-userguide-<version>.pdf` next to the
  guide's zip, the whole guide as one book to print or read anywhere, with its `.sha256` file and
  the build attestation (#310).

### Changed

- **Settings → Keybindings asks before it overwrites a key** (#294). A key that another action
  already uses is no longer refused: on Enter a question says “Ctrl+H is used by “…”. Overwrite it?”
  (naming every action it clashes with, for a sequence that is the start of others too), with **Yes**
  and **No**. No has the keyboard, so Enter is No; Esc is No, Y and N answer directly. Yes takes the key
  from the other action (it stays without a key, "not set") and saves the new one; No changes nothing.
  While you record, a note under the keys says which action they would clash with as soon as all keys
  are released. Keys that Shale must keep (plain letters for a shortcut that works everywhere, Ctrl+C
  and the like, Enter and Esc of the lists) are still refused with their message (KEY-018).
- **LaTeX export: the gaps of the writer** (#305). Fenced code sits on a light grey box and keeps its
  syntax colours; in documents a long block goes on on the next page. A picture inside a line of text
  (`an icon ![[icon.png]] here`, also in a table cell) is drawn in the line, as high as the line; a missing
  one says `[missing: name]` in red. A link to a heading of the same note (`[[#Results]]`,
  `[[Note#Results]]`) is clickable in the PDF and jumps to the heading; links to other notes are their text
  in the colour of links (red for a note that does not exist), as in the built-in export. A
  `latex-template:` that names a set or kind the vault does not have is no longer replaced silently: the
  export dialog says what was not found and what it uses instead (TEX-030 to TEX-033).
- The user guide shows the export dialog with a TeX that was found and the setup's test page when it
  worked; the screenshots use a pretend TeX made for them (TEX-034).
- The PDF export (of a note and of a book) reflows paragraphs: lines of text that are one paragraph in
  Markdown, such as a note wrapped at 100 columns, are joined and laid out to the page's width; a blank line,
  a heading, a list, a table, a fence, an embed or a hard break (two spaces, a backslash) still ends a line
  (PDF-009). Arrows (`→ ← ↑ ↓ ↗`), `⋯`, `▸` and `📅` are printed too, from the bundled Hack and emoji fonts
  (PDF-010).

### Fixed

- **Videos play with an older ffmpeg** (4.x, as on Ubuntu 22.04). Its `ffprobe` refused one of
  the questions Shale asks about a video, so every video was called damaged and showed no
  player and no first picture, also in the PDF export. Shale now asks again in the older form
  (#299).
- **A video plays on a computer without a sound output** (#304). Before, the player only said "No
  sound output" and showed nothing moving. Now the video plays its pictures without sound, with the
  note "No sound output: playing without sound". A sound file still says "No sound output".

### Internal

- The video tests no longer fail on slow machines (macOS CI): their pretend sound card keeps real
  time (#266).
- The tests of the Alt keys of the note buttons build the Linux/Windows keymap explicitly and check the macOS keymap, which has no Alt defaults, separately, so they pass on macOS too (KEY-002, KEY-014, KEY-015, #300).
- The TeX compile test compares the resolved work folder, so it passes on macOS where the temp folder is
  behind `/var` -> `/private/var`; it now runs its work folder through a symlink on Linux too (#301).
- **macOS: the closed-port test helper holds its port again.** The helper for tests of an
  unreachable server now holds a bound socket that does not listen, since macOS gave the port
  of a connected socket to a later bind with SO_REUSEADDR (#302).
- Spec row IDs are unique again: the picture and video resizing row is now EDIT-052 and the
  captions row EDIT-053 (they shared EDIT-024 and EDIT-025 with the table rows), and a test fails
  when a spec row ID is used twice (DEV-014, #307).
- **Two TeX export tests pass on Windows.** The search path test expected a Unix folder, and the
  install question test a Unix install folder; both now use what the product does on each
  system. `TEXINPUTS` is joined with kpathsea's separator (`;` on Windows, `:` elsewhere) by
  Shale itself, and a template folder whose name has the separator is refused instead of being
  quoted in a form TeX cannot read (#311).
- **One way to start external programs**: gpg, LuaLaTeX and ffmpeg/ffprobe are all started
  through `program::spawn`, which tries a program again that the system briefly calls "busy" right
  after it was written (a test stand-in under load). The ffprobe test no longer fails now and then
  with "Text file busy" (#316).
- **A flaky TeX setup test is steady again.** The TeX setup page tests now wait until no look for
  TeX is running and the page has settled before they check it, so the missing-TeX test no longer
  fails under load (#308).
- **Tests never open real windows.** A test build no longer starts the real `xdg-open` or shell
  call of the opener, so `cargo test` stops popping up PDF viewers (#313).

## [0.4.0] - 2026-11-17

### Added

- **Mail view**: read your IMAP mail in Shale. Ribbon button or Ctrl+Shift+M opens
  accounts and folders (with unread counts), a fast message list (50,000 messages are fine) and
  a plain-text reading pane with the attachments. Accounts are set up in "Accounts…" (password
  in the system keyring, or asked per session without one) with a "Test
  connection" button and a tick box per folder. Mail is synced in the background (on a button and
  every 10 minutes), Trash, Junk and Gmail's All Mail are listed only when you open them, and a
  message is downloaded with "Load this message". Search understands `from:`, `to:`, `subject:`
  and "phrases". "Import to vault" (or `i`) hands a mail, or all marked mails, to the Import
  dialog like a dragged `.eml`. j / k, Enter, Space, Ctrl+J / Ctrl+K, `/` and Esc work without
  the mouse. Syncing never changes anything on the server, shows no HTML and loads nothing from the
  web. **The local mail copy is not encrypted: use full-disk encryption.**
- **Mail: write and send** (phase 3, SMTP). `c` compose, `r` reply, `Shift+R` reply all, `Shift+F`
  forward (`f` is still the flag key), Ctrl+Enter send, Esc close. Plain text with attachments (a
  file, a file of the vault, or a note as markdown), addresses completed from your people notes and
  your mail, a signature, correct `In-Reply-To` / `References`, and the original quoted. Sending is
  set up per account (TLS 465 or mandatory STARTTLS 587, the same password or OAuth2 sign-in as for
  reading; Google and Microsoft are presets). Drafts are saved by themselves (atomically; after a
  crash they are in Drafts), closing asks keep or discard (discard goes to `.trash/`), Send puts the
  mail in an Outbox with an **Undo send** window (10 seconds, setting), and a mail is never sent twice:
  a failure keeps it in the Outbox until you retry, and a mail that may or may not have gone out (the
  connection ended after the whole mail was handed over, or Shale was closed while sending) is shown
  as "may have been sent" for you to decide. Confirmations for an empty subject or text and a
  forgotten attachment. Bcc never appears in the mail, no read receipt, `User-Agent` only on request.
  After sending, the exact message appears in Sent at once and is saved to the server with `APPEND`
  through the same write chokepoint as phase 2 (a failed save never causes a resend). New: ADR-0010,
  `src/compose.rs`, `src/smtp_client.rs` (own small SMTP client; `lettre` only builds the message),
  `src/outbox.rs`, `src/mail_send.rs`, a randomized safety test, and the container test environment
  now has Dovecot's submission service with a Mailpit sink.
- **Mail: signed and encrypted mail** (phase 4, OpenPGP and S/MIME with the system's GnuPG: `gpg`,
  `gpgsm`, `gpg-agent`; no key or passphrase ever passes through Shale, no key lookup on the network).
  A status strip above the mail shows what GnuPG found (valid with signer, fingerprint and trust; bad;
  unknown, expired or revoked key; partly signed; not the sender's address; inline OpenPGP as weaker), built
  from GnuPG's status lines only. Encrypted mail is decrypted when opened, in a job (a passphrase dialog
  may open, Cancel stops it), but **only after the consent in Accounts…, Encryption**: a red banner
  ("encrypted mails WILL ALWAYS BE STORED DECRYPTED LOCALLY") and the exact sentence
  `I agree to decrypted local storage`. The decrypted copy is stored beside the untouched original and
  indexed for search; withdrawing the consent stops decrypting and deletes nothing. EFAIL-safe: only
  wholly encrypted mail is decrypted, decrypted text is its own message, nothing is joined. Writing: Sign
  and Encrypt in the compose window (key found / no key per recipient from the local keyrings, Bcc
  included, always also encrypted to yourself), account key pickers, PGP/MIME (RFC 3156) and S/MIME (RFC 8551)
  built in the sending pipeline with the signed bytes exactly the bytes sent. Signing runs in a job and a
  failure keeps the mail in the window. The subject of an encrypted mail is not encrypted. New: ADR-0011,
  `src/gpg.rs`, `src/mail_crypto.rs`; tests with real keys in a temp `GNUPGHOME` and one against the
  container environment. Your Thunderbird keys: `gpg --import` (README and the settings explain).
- **Fixed**: the local copy of a sent mail, which waits for the server's own, is kept under UIDVALIDITY 0 with
  its own file, so a real server UID can never overwrite or merge with it; the next sync replaces it by the
  server's copy (same Message-ID) and keeps the local file in `.trash/`.
- **Mail: read, flag, move and delete** (phase 2, two-way). `u` read / unread, `s` or `f` flag,
  `d` or Delete to Trash, `m` move (a folder picker you type into), on the open mail, the one
  under the cursor or all marked mails; also as buttons, in the right-click menu of a row and in
  the marked bar. Unread mail is bold, flagged mail has a flag, and changes the server has not
  confirmed yet say so. Changes show at once, wait while you are offline (also across a restart)
  and are undone with a message if the server refuses. "Delete" always moves to the Trash folder;
  "Delete forever" exists only in Trash, asks first and removes only the mails you chose. Mail
  that another program moved or deleted meanwhile is left alone. Opening a mail can mark it read
  after 2 seconds (setting, on by default, in Accounts…). Syncing still never writes to the
  server, and Shale never deletes its own local copy (old files go to `.trash/` in the mail
  folder). New: ADR-0009, `src/mail_ops.rs`, a randomized safety test that checks no mail is ever
  lost, and tests against the Dovecot container.
- **OAuth2 sign-in for mail** (Google, Microsoft, or a custom provider): authorization code with
  PKCE in your browser, a refresh token in the system keyring, `XOAUTH2` or `OAUTHBEARER` at the
  server, and a clear "sign in again" when the sign-in expires or is revoked. Shale has no client
  IDs of its own yet: you enter one you registered (README explains how, in five lines per
  provider). Google's restricted mail scope limits an unverified app to 100 test users.
- **A local mail test environment** (`tests/mail-env/`, podman-compose): Dovecot with TLS and
  seeded mailboxes plus a pretend OAuth2 provider, and tests that sync both accounts against it
  and check that nothing on the server changed (`cargo test -- --ignored mail_env`).
- **Unsaved text is no longer lost at exit**: if a note still cannot be saved when Shale quits,
  its text is written to `~/.local/share/shale/recovery/<date>/…` (never over anything) and the
  next start tells you, with a link to the folder.
- `--screenshot … --view mail` shows the mail view with a made-up mail store.
- **Feeds: Mastodon and Bluesky**: a new Feeds tab (speech-bubble button in the ribbon) to
  scroll your Home timeline, lists, Bluesky Following and saved feeds, with avatars, pictures,
  quotes, link cards, content warnings and "boosted by". The next page loads when you reach the
  end. **Save to vault** opens the Import dialog with the post, or the whole thread when it is a
  thread by one author, its pictures (each can be unticked) and a **Source** link back; posts
  saved before are marked. An option adds other people's replies as a nested "Replies" section. Accounts are added in the dialog **Accounts…**: Mastodon with a code
  from the server's page (or an access token), Bluesky with an app password; secrets go to the
  system keyring. `--view social` and `--view social-import` (with `--screenshot`) show it with
  made-up posts. The `--keys` script got a `scroll:N` step.
- **Several feeds in tabs, and new posts that wait**: each Feeds tab keeps its own feed, scroll
  position and history ("New tab" next to each feed in the picker, Shift+click or middle-click),
  titled "Mastodon · Home" with the number of waiting posts, and open Feeds tabs are restored at
  the next start. Every 5 minutes (setting in **Accounts…**, 0 = off) the feeds open in tabs look
  for newer posts and show "N new posts — show" in a row above the list (which says "Up to date ·
  checked 2 min ago" otherwise, so the list never moves and no post is covered) instead of inserting
  them; clicking it (or `.`) puts them above while the post you were reading stays at the same
  place on the screen. **Refresh** is now **Check now** (it no longer jumps to the top);
  **⋯ → Reload from the top** replaces the list.
- **Drag and drop in the file list**: drag notes, drawings, files or whole folders onto a folder
  to move them there (onto a note: next to it; onto empty space: to the top of the vault). A
  closed folder opens when you hold the pointer on it, the list scrolls at its edges, and links
  written as a path to anything that moved are updated (links by name keep working anyway).
- **Browse search results with the keyboard**: ↓ or Enter in the search box goes into the
  results; j / k move from hit to hit, Ctrl+J / Ctrl+K jump to the next / previous file, and
  Enter opens the note with the cursor on the found text, ready to type. Esc goes back to the
  box. All hits of a note are listed now (up to 20), not only the first 6.
- **Obsidian Excalidraw drawings** (`.excalidraw.md`) open in the drawing editor instead of as a
  note, also when their data is compressed. Saving keeps the plugin's file layout (front
  matter, compression, embedded files) and updates its text list, so Obsidian keeps reading the
  drawing. `[[Drawing.excalidraw]]` links and embeds find these files.
- **Keyboard-only navigation**: Ctrl+H puts the keyboard into the left sidebar, Ctrl+L back
  into the note, and Ctrl+Shift+B opens the file list. There j / k go from file to file,
  Ctrl+J / Ctrl+K from folder to folder, Space opens or closes a folder and Enter opens a file.
- **Vim-style editing** (Settings, off by default): notes open in normal mode with h j k l,
  w b W B, 0 $, gg G, `:line`, `/search` with n / N, i a I A o O to type, x, visual mode (v, V)
  with d to cut and y to copy to the clipboard, and p to paste.
- **Git sync**: connect a vault to a git repository in Settings (or `git init` it yourself) and
  Shale commits, merges and pushes on its own, every few minutes and on "Sync now". Conflicts
  become conflict copies next to the note; nothing is force-pushed or overwritten. The interval
  and a commit message prefix / suffix are settings.
- **Vault settings live in the vault**: `.shale/settings.json` (people folder, git sync) and
  `.shale/state.json` (open notes, last import folder, recent tags), versioned and upgraded on
  load, so a synced vault behaves the same everywhere. They move there from the global settings
  on the first start.
- **Obsidian canvases** (`.canvas`) open in the drawing view, read-only: cards with their
  colours, groups, file and web cards, and labelled arrows. Opening one asks whether to convert
  it into an editable `Name.excalidraw.md` drawing next to it (the canvas is never changed); a
  tick box, also in Settings → Drawings, makes that automatic. A copy made earlier is offered
  instead of a second one.
- **Links in drawings**: `[[` note suggestions, `[[p ` people and the `[!` file picker work in
  drawing labels and texts. Shapes and texts with a link show a ↗ mark; click it (or Ctrl+click
  the shape) to open the note or web page.
- **Drawings in backlinks and the graph**: links in drawings and canvases count like links in
  notes. Renaming or moving a note updates the links in drawings as well; canvases are never
  changed, and the message names those still pointing to the old name.
- **Pictures in drawings**: pictures in Obsidian Excalidraw drawings and excalidraw.com files are
  shown instead of a dashed box, also in embeds and PDF export.

- **Calendar: repeats, single dates and reminders can be edited.** The event dialog sets how an
  event repeats (daily, weekly on chosen days, monthly, yearly; every N; ending never, on a date
  or after N times), the dates it skips, reminders (minutes, hours or days before), status, busy
  or free, categories and the time zone. A repeating event offers "Edit this date" / "Edit all
  repeats" and "Delete this date" / "Delete all repeats". Shale stores reminders; it does not
  ring itself. Every date field has a small calendar button to pick the day from a month.
- "Restore last deleted" in the right-click menu of the empty space of the file list puts the item you moved to the trash last back at its original place. It never replaces anything: if the place is taken, the item stays in the trash and a message says so. (VAULT-020)
- Release downloads come with a SHA-256 checksum file (`shale-linux-x86_64.tar.gz.sha256`, on the "latest" build and every release page); check a download with `sha256sum -c`. It catches a damaged download, not a compromised release page.
- A separate "audit" job in the build workflow runs `cargo audit` on the dependencies, on every push and weekly; a new advisory fails only that job and never blocks a release build.
- **Release check**: a version is only tagged and built if it is valid semver and greater than the
  previous `v*` tag, `Cargo.toml` and `Cargo.lock` agree, and its `CHANGELOG.md` section is not
  empty and mentions every issue closed (`Closes #N`) since the previous tag. `make-release.sh`
  and both CI systems run the same script, `.github/check-release.sh` (BUILD-013) (#3).
- **Commit check**: CI on Forgejo fails for a commit pushed to `main` or in a pull request that
  names no issue and does not start with `no-issue:` (merge commits excepted; FORGE-008) (#4).
- **Keybindings in Settings.** Settings → "Keybindings…" lists every shortcut that can be
  changed (everywhere, file list, search results): press Change, then the new keys (several in a
  row make a sequence), Enter saves, Esc cancels; Reset and Reset all put the defaults back. A key
  that another action already uses is refused with a message naming that action. Only your changes
  are stored in the settings file (KEY-001 … KEY-009) (#10).
- The key tables of the README and the feature list are checked against the shortcuts the app
  really has (NAV-006).
- **Ctrl+Alt+H / Ctrl+Alt+L switch to the previous / next tab**, from the editor, the file list
  and the sub-apps alike. After the last tab comes the first. Both keys can be changed in
  Settings → Keybindings… (NAV-018) (#11).
- **Space Tab in vim-style normal mode** goes back to the note or sub-app (calendar, Feeds, …)
  this tab showed just before; pressing it again comes back, like vim's alternate file. It is
  the first key of a new "Vim-style editing, normal mode" list in Settings → Keybindings…; the
  vim keys themselves cannot be rebound there (NAV-019, EDIT-015). It does not work in the mail
  view and in drawings, where Space and f already have a meaning (#14).
- **Space f f in vim-style normal mode finds a file by name**: a window with a field and a list;
  typing filters (names only, fuzzy), ↓ / ↑ or Ctrl+J / Ctrl+K select, Enter opens the file in
  this tab with the keyboard in the editor, Esc closes. Unlike Ctrl+O it never creates a note
  (NAV-020, NAV-021). The quick switcher takes Ctrl+J / Ctrl+K too (#15).
- **Reorder tabs by dragging.** Drag a tab left or right; a marker shows where it lands. The
  order is kept for the next start (NAV-014, NAV-015) (#12).
- **Pin tabs.** Right-click a tab and choose "Pin tab" / "Unpin tab". Pinned tabs sit at the left
  with a small pin, can be reordered only among themselves, and are pinned again at the next
  start (NAV-016, NAV-017) (#13).
- **Search everything from the keyboard: `Space f g`.** In vim-style normal mode a window
  searches the text of your notes, your mail and the posts of your feeds at once. The hits are
  listed under Notes, Mail and Posts with a count each; type to filter, Ctrl+J / Ctrl+K or the
  arrows select, Enter opens a note at the found line, the mail in the mail view, or the post
  in its feed. `*` and `?` are wildcards (in mail and posts a wildcard makes the word a prefix).
  It is the keyboard way to the post hits that the sidebar search only offers with the mouse
  (NAV-022 … NAV-025).
- **Search in the posts of your feeds.** Every Mastodon and Bluesky post Shale loads is kept in a
  small search index on this computer (text, author name and handle, date, links, and the thread
  around it: the post it replies to, the quoted post, the link card, picture descriptions, who
  boosted it). Type in the sidebar search: matching posts are listed under the notes, and a click
  opens a new Feeds tab scrolled to the post, also when the feed does not hold it any more.
  `from:`, `text:`, `in:`, `link:` and `date:` limit a word to one part. The index keeps at most
  10 000 posts per account and nothing older than a year; removing an account removes its posts
  (SOC-030…SOC-036) (#17).
- **Reorder the icons of the ribbon by drag and drop.** Drag an icon of the left menubar to
  another place; a line shows where it lands. The order is kept in the settings and restored at
  the next start (LAY-001, LAY-002) (#20).
- **The right sidebar can be split into stacked views.** Each view has its own menubar of panel
  icons (Backlinks, Outgoing, Outline, Graph, Calendar) and shows one panel, so several are open
  at once. Icons move between menubars by drag and drop, also to and from the ribbon; icons that
  are no panels are refused with a no-drop pointer; the last icon leaving a view removes it. The
  layout is stored in the settings (LAY-003 to LAY-008, ADR-0014) (#21).
- **Drop zone for new views.** While a panel icon is dragged over the content of the right
  sidebar the area is highlighted; dropping makes a new view with its own menubar, Esc cancels
  (LAY-009, LAY-010). A panel icon in the ribbon shows its panel below the views (LAY-011) (#22).
- **Alternate view from everywhere: Ctrl+6** swaps the tab with the view it showed just before
  and back, also in the mail view and in drawings, where `Space Tab` cannot work because Space
  is the mark key and pans the drawing. It is a normal key action and can be changed (NAV-019,
  KEY-011) (#38).
- **Keybindings: Add and Clear.** Besides Change (replaces the keys of an action) there is now Add
  (one more key, the others stay) and Clear (the action has no key and stays so). (KEY-006, KEY-007)
- **A started key sequence shows in the status bar** (e.g. `Space f`) and is dropped after 1.5
  seconds without a key (KEY-009).
- **Drafts, Outbox, the row menu and the unsent-copies window work from the keyboard.** In
  Drafts and Outbox j / k move a marked cursor, Enter opens, `e` edits, `d` discards, Shift+S
  retries, `z` takes the selected mail back. The menu of a row opens with the Menu key or
  Shift+F10 and is driven with the arrows, Enter and Esc. Shift+U shows the sent mails that are
  only on this computer; there j / k, Enter (Upload again), `d` (Dismiss) and Esc work (MAIL-067,
  MAIL-068, MAIL-069; new Mail view actions, changeable in Settings) (#36).
- **Post search index: follow-ups.** Posts you save to the vault (the whole thread and the replies of
  other people) are now searchable. A reply is found by the text of the post it answers even when
  that post only arrives later. Opening a search hit whose post is gone from the index and the feed
  fetches it from Mastodon or Bluesky (an error message says when that fails). Settings → Feeds has
  a "Post search index" section with the number of indexed posts, **Rebuild** (indexes again what
  your open feeds hold) and **Clear…** (asks first) (SOC-037 … SOC-040) (#37).
- **Data usage dialog.** Settings → Data and caches → Data usage… (or Ctrl+Shift+D) shows what
  Shale keeps on disk: the vault by kind with its largest files and folders, and your mail,
  drafts, outbox, calendars and recovered notes outside it (read-only). Below it, every cache
  (social pictures, social post index, mail index and its backups, damaged mail index copies,
  tag words, keyboard debug log) with its size, age and last cleanup, and a Clear button; the
  mail index is rebuilt from the message files instead, after a question (USE-001 … USE-016) (#51).
- **Caches are cleaned up by themselves.** How long each cache is kept is a setting (social
  pictures 30 days / 500 MB, social posts 365 days / 10 000 per account, 3 mail index backups,
  debug log 10 MB, or "forever" / "no limit"). A background cleanup runs a minute after the
  start, then daily, and after a setting changes. Social pictures no longer grow without end
  (USE-020 … USE-024).
- **Development: `scripts/cross-check.sh` checks the macOS and Windows code on Linux.** It runs clippy for both systems and, with `--wine`, the Windows tests under Wine, so a problem that only shows up there is found before it is pushed. GitHub's macOS and Windows runs stay the real check (DEV-015, raba/shale#134).
- A middle click on the Mail, Feeds or Calendar icon of the ribbon opens that view in a new tab (raba/shale#156).
- **Markdown preview in the editor.** With "Markdown preview in the editor" in Settings →
  Appearance, or the eye icon in the top right of the editor, every line is drawn rendered:
  headings without their `#`s, bold, italic, strike and code without their markers, links as
  just their text. The line the cursor is in shows the raw markdown, and "Raw lines around the
  cursor" adds that many lines before and after; a selection shows all its lines raw. Embedded pictures on
  those raw lines show their link text too. The note
  stays editable, and links and task boxes keep working (EDIT-016, EDIT-017; raba/shale#161).
- The editor shows line numbers left of the text; the setting "Show line numbers in the editor" (Appearance) turns them off (raba/shale#162).
- Mail view: the buttons of the open mail have Alt shortcuts (Alt+I Import to vault, Alt+C Close, Alt+R Reply, Alt+A Reply all, Alt+F Forward, Alt+U Mark read/unread, Alt+G Flag, Alt+M Move, Alt+D Delete). Holding Alt underlines the letter on each button. The keys are listed and can be changed in the Keybindings tab of the settings (raba/shale#163).
- **Vim-style editing: `dd`, `u` and Ctrl+R.** In normal mode `dd` deletes the line and puts it
  on the clipboard (`p` puts it back below), `u` undoes the last step and Ctrl+R redoes it. Each
  note has its own history of the last 200 steps, shared by all tabs of the note and kept in the
  vault (`.shale/undo/`, not synced by git), also across restarts. They are one of the caches of
  Data usage ("Undo histories"): kept for 30 days by default (a setting, also "forever"), pruned
  by the daily cleanup, cleared on request (it asks first). A step is one command that changes the text, or a whole insert session from
  `i`, `a`, `o`, … to Esc; a change from outside (Alt+Up / Down, another tab, the file changed on
  disk) is a step of its own. `u` and Ctrl+R are now fixed keys that cannot be bound in the
  "Vim-style editing, normal mode" list (EDIT-020, EDIT-021, EDIT-022; raba/shale#174).
- **Pictures, PDFs, audio and video are imported as files, not notes.** Dropping an image, PDF,
  audio file (mp3, ogg, opus, m4a, aac, wav, flac) or video file (mp4, webm, mkv, mov, …) now gives
  one item of its own in the Import dialog (Image, PDF, Audio, Video); Import saves it in the media
  folder (`z_media/YYYY/MM/YYMMDD_name`) and makes no note. Dropped on a note, the note gets a link
  line for each file. An image dragged out of a web browser (Wayland) is saved from the picture the
  browser hands over, or downloaded from its address; before, it became a text note holding the
  address (IMP-031, IMP-032; raba/shale#175).
- **Pasting a picture or copied files into the editor saves them to the media folder.** Ctrl+V with
  a picture on the clipboard saves `Pasted image.png` there and inserts `![[z_media/…]]`; pasting
  files copied in a file manager (images, PDFs, audio, video) copies them to the media folder and
  inserts a link for each. Vim's `p` does the same, with the link on a line below the cursor line.
  Other text pastes as before (EDIT-019). GIF pictures are shown too.
- **Sound players in notes**: `![[song.mp3]]` shows a player with the cover from the file's tags (or a tile with the file name), a round play/pause button over it, a progress bar (click to jump, drag to seek on release), the time, a mute button and a volume slider, in the editor, the markdown preview and the reading view. mp3, ogg, oga, flac, m4a, aac and wav play (opus files are recognised, but the decoder is missing); one file plays at a time, and the sound stops when the note's tab is closed or the vault is switched. Seeking, starting and pausing fade over 5 ms, so there are no clicks. New settings: the opacity of the play button (Settings → Appearance, `media_play_button_opacity`, 0.6) and the volume of the players (`media_volume`, 0.8). Nothing ever starts by itself. Linux builds need `libasound2-dev` (raba/shale#178).
- **Video players in notes**: `![[clip.mp4]]` (mp4, m4v, mov, webm, mkv) shows the sound player's card with the first frame of the video as its picture (wide, 16:9, controls below). Playing shows the video; the sound goes through the same output and volume as sound files, one file plays at a time, a click on the progress bar restarts the video at that place, and a video without a sound track is timed by its frames. Videos are decoded by the **ffmpeg on your computer** (`ffmpeg` and `ffprobe`, started with an argument list and no shell). Without ffmpeg the video shows a tile with a play mark, a click opens the file in your system's video player, and Settings → Appearance says that ffmpeg is missing and where to get it (raba/shale#179).
- Git sync can store media files (audio and video) with Git LFS, so they stay out of the git history. With `git-lfs` installed, a repository Shale creates does it from the start, and Settings → Git sync has a "Store media with Git LFS" button for an existing one; it converts the media already tracked in one commit (history is not rewritten). The settings say whether git-lfs is installed and whether the repository uses it. Every sync uploads the LFS files before it pushes, a conflict copy of a media file is stored in LFS too, and a vault that uses LFS is not synced (nothing is committed) on a computer without git-lfs (raba/shale#180).
- Media stored with Git LFS are downloaded on demand. A sound or picture embed whose file on this computer is still an LFS pointer shows "Not downloaded (12 MB) — Download" instead of failing to decode; pressing play downloads the file first and then plays it. The download runs in the background (`git lfs pull` for that file only), shows a spinner, and says in words why when it fails. Settings → Git sync has "Download media files after every sync" (vault setting `sync.lfs_download`: `on_demand`, the default, or `always`) (raba/shale#181).
- **A user guide you can open in Shale.** `docs/userguide` is a vault: a "Start here" note links to one note per
  feature (notes and links, editor, tasks, drawings, calendar, mail, feeds, import, git sync, window layout,
  keys, and more), written with the features it explains, with all the screenshots and a settings reference
  (every setting, its default, and whether it is global or in the vault). Open it with
  `shale --vault docs/userguide` (#182).
- **The user guide reaches you: F1 or Settings → Help → Open user guide.** The guide is a Shale
  vault; Shale copies it once per version into its data folder (a copy you edited is never
  overwritten) and opens it at "Start here". The release archive has it as `docs/userguide/` next to
  the program, and each release also has `shale-userguide-<version>.zip` with its `.sha256` file
  (DEV-020, raba/shale#182).
- **`shale --record clip.webm`** runs a `--keys` script like `--screenshot` and records it as a short
  video (VP9, 30 frames per second of app time, so a clip is the same on a slow and a fast machine),
  encoded by the system `ffmpeg`; a missing ffmpeg is reported in words (DEV-019, raba/shale#184).
  The clips of the user guide are made by `docs/screenshots/regen-clips.sh` from `docs/screenshots/clips.conf`.
- **Tables are drawn as real tables.** In the reading view, and in the editor with the Markdown
  preview on (wherever the cursor is not), a Markdown pipe table is a grid: borders, a bold
  header row, the `|---|` line hidden, columns aligned as `:---`, `:---:` and `---:` say, the
  inline formatting (code, bold, links, tags) in the cells, and long cell text wrapping inside
  its own column instead of across the row. Click the grid or move the cursor into it to edit
  the raw rows. The PDF export draws the same grid: wrapped cells, a filled bold header row,
  borders, alignment, and when a table runs over a page break it continues on the next page
  with the header row repeated. The export dialog has a new checkbox, "Export plain text
  (tables as raw text lines)", off by default (EDIT-024; raba/shale#189).
- Ctrl+J / Ctrl+K move through the `[[` suggestions and the `[!` file picker like ↓ / ↑ (raba/shale#200).
- **Vim-style editing: `gt` follows the link under the cursor.** In normal mode, `gt` (go to)
  does what a click on the link does: a `[[note link]]` opens or creates the note, a Markdown
  link or web address opens in the browser. Off a link it does nothing; `gg` is unchanged
  (EDIT-023; raba/shale#202).
- **User guide: notes for sounds, videos and Git LFS.** New note "Sounds and videos" (players, ffmpeg, downloading media from other computers) and a Git LFS section in "Git sync", with the demo sound and a clip played in the guide itself.
- **An app icon.** Three slate plates stacked on a dark square, in the title bar, the taskbar and
  the macOS Dock. The Linux download has `shale.desktop` and `shale.svg`, so Shale can be put in
  the app menu and shows its icon in the Wayland taskbar too (the README says how; NAV-031;
  raba/shale#213).
- Pictures and videos in the editor can be resized with draggable edges and corners (the width is kept in the link, `![[photo.png|300]]`, and the reading view honours it), and have a round **100%** button for the natural size and a fullscreen button (raba/shale#223).
- A formatting toolbar, centred above the text of a note: bold, italic, strikethrough, highlight, inline code, headings, lists, tasks, quotes, code blocks, rules, tables, note / web links, embeds and "Clear formatting", one undo step per click, also with the Markdown preview and vim-style editing; Settings → Editing, "Show formatting toolbar" and "Toolbar button size" (raba/shale#225).
- Coloured highlights and font colours, stored as `<mark style="background: #FFFF00;">` and `<span style="color: #FF0000;">` (the convention of Obsidian's colour plugins), with a palette in the toolbar (four neon highlights, your own font colours in Settings → Editing, a colour picker, "No highlight" / "Default colour"). They show in the editor, the Markdown preview, the reading view, tables and the PDF export (raba/shale#226).
- **Buttons on the table grid.** Hover a table in the editor's Markdown preview and small
  buttons add a column at the end, add a row at the end, and, for the hovered row and column, add
  one after it or delete it. Only the table's lines change, as one undoable step; other cells keep
  their text exactly, and the table stays a grid (EDIT-025; raba/shale#228).
- **Ctrl+Z steps for programmatic edits.** Without vim-lite, a table button, a line move
  (Alt+Up/Down), a list continued with Enter and a Tab indent are each one Ctrl+Z step, no
  longer merged with the typing around them or with each other (EDIT-025).
- **Edit table cells in the grid.** With the Markdown preview on, a click on a table cell edits
  that cell in place instead of turning the table into raw markdown. Tab / Shift+Tab and
  Enter / Shift+Enter move between cells, Esc leaves; the whole editing is one undo step. A new
  setting "Edit table cells in the grid" (on by default) and a button at each grid switch between
  this and the raw markdown, globally or per table (EDIT-030; raba/shale#234).
- **Resize tables.** Drag the column and row borders, or the right / bottom edge and the corner
  for the whole table; a double click on a border shares the width (height) equally among all
  columns (rows). The sizes are used in the editor and the reading view (EDIT-031).
  Per-table settings and sizes are kept in an HTML comment line above the table.
- **Arrow keys between table cells.** While a cell is edited in the grid, → at the end of its
  text goes to the next cell and ← at its start to the previous one (rolling over to the next /
  previous row); ↑ on the first line and ↓ on the last line go to the cell above / below
  (EDIT-030; raba/shale#235).
- **Syntax highlighting.** Fenced code blocks are coloured by the language on the opening fence
  (```` ```js ````, ```` ```rust ````, `python`, `sh`, `json`, …, with aliases) in the editor and the
  reading view; unknown or missing languages stay plain. Inline code colours its strings, numbers
  and calls. Results are cached (EDIT-032; raba/shale#236).
- **The toolbar formats the cell being edited.** While a table cell is edited in the grid, the
  formatting toolbar's inline buttons (bold, italic, strikethrough, highlight, code, links, colours,
  clear formatting) act on the selection or cursor inside the cell, and the result is part of the
  cell's undo step; the line buttons (headings, lists, quote, code block, rule, table) and the embed
  are greyed out until the editing ends (EDIT-030; raba/shale#237).
- **Fonts and text sizes per area** (#240). Settings has a new Fonts tab: dialogs and menus, the raw
  markdown text of the editor, the rendered text (markdown preview and reading view), mail,
  calendar and feeds each have a font and a size. "Use the same font and size everywhere" (on by
  default) shows one row for all of them. A font is chosen from the fonts installed on the computer
  in a list you can search by typing (arrow keys and Enter, Esc to close). Changes show at once,
  also when you edit `[fonts]` in the settings file. A font that is no longer installed is replaced
  by Shale's own, with a message.
- **Select several table cells.** While a table is edited in the grid, Shift+arrow keys select a
  rectangular block of cells from the edited cell (Shift+Right then Shift+Up: 2 by 2). The selected cells are
  highlighted; the toolbar's inline buttons format all of them, Delete and Backspace clear them (each one undo
  step), typing goes into the top left cell of the block, and a plain arrow key or Esc ends the selection
  (EDIT-030; raba/shale#243).
- **TypeScript, TOML and about 140 more languages in code blocks.** `ts`, `typescript` and `tsx`
  now have their own grammars (they were coloured as JavaScript), and `toml`, `kotlin`, `swift`,
  `dockerfile`, `ini` and many more work too (EDIT-032; raba/shale#244).
- **Split the middle area into panes side by side.** Ctrl+\ (or "Open in split right" in the tab
  menu) opens a tab in a new pane to the right; every pane has its own tab bar, tabs and
  back / forward history, and one pane has the focus (accent line under its tab bar; click into a
  pane or use Ctrl+Alt+→ / Ctrl+Alt+←). Opening, closing, switching tabs, back / forward and the
  reading view act on the focused pane, renames and deletes follow in all panes. The borders
  between panes drag (240 points minimum), closing a pane's last tab (or Ctrl+Alt+W) closes the
  pane, and panes, tabs, focus and widths come back at the next start (NAV-032 to NAV-036,
  raba/shale#249).
- **Link preview in vim-style normal mode.** With the cursor on a link, **Shift+K** (definable,
  for example as Space Space) shows a floating preview like neovim's hover: a note as the reading
  view draws it (from the heading of the link), "Note does not exist yet" for a missing one, a
  picture, or for a web link the page's title, description and the start of its text, loaded in
  the background. Shift+K again moves the keyboard into the preview (j / k, Ctrl+D / Ctrl+U scroll,
  Enter opens the link like `gt`, Ctrl+Enter opens it in a new pane on the right, Esc gives the
  editor the keyboard back); moving the cursor or typing closes it (EDIT-033…036, #250).
- **Security findings become issues**: a daily check (`cargo audit`) opens a GitHub issue labelled
  `security` for every advisory on a dependency (vulnerable, unmaintained, unsound or yanked) and
  closes it once the dependency is fixed. `SECURITY.md` says how to report a vulnerability
  privately (#257).
- **Font samples in Settings → Fonts.** Every font row shows a sample text in its font and size,
  with a bold and an italic word, so all chosen fonts can be seen at once. While the font list of a
  row is open, its sample shows the font under the mouse or the arrow keys before you pick it; the
  list opens on the chosen font (CFG-040, #275).
- **Mail: sent mails that never reached the server's Sent folder are shown, and you can upload them again.** When Shale restores its mail index from a backup, or the server refuses to take the copy of a mail you sent, that copy used to stay on this computer only, without a word. The mail view now says "N sent mails are only on this computer"; "Show…" lists each (subject, recipient, date, account) with "Upload again" and "Dismiss", and "Upload all again" and "Dismiss all". Uploading goes through the normal queue and never makes a second copy, however often you click. "Dismiss" keeps the mail in the local Sent folder and stops the notice; nothing is ever deleted. Mails of an account that is not set up any more can only be dismissed (MAIL-210, MAIL-211, MAIL-212, MAIL-213, MAIL-214).
- **Passwords and tokens go to the macOS Keychain and the Windows Credential Manager**, as they go
  to the system keyring on Linux. CalDAV and mail passwords, OAuth2 tokens and the sign-ins of
  Mastodon and Bluesky are no longer kept in the settings file on those systems (SEC-024, SEC-025).
  The settings dialog names the store in use. If the Keychain cannot be reached, or you cancel its
  unlock prompt, Shale tells you and keeps the secret for this run only (SEC-011).
- **Shale builds and passes its tests on macOS and Windows.** Linux (Wayland and X11), macOS
  (Apple silicon) and Windows (x86_64) are supported; GitHub builds, lints and tests the macOS and
  Windows versions for every change to `main`. There are no release downloads for them yet: build
  from source (README, "Supported systems"). Passwords and tokens go to the
  Keychain and the Credential Manager there (see the entry for raba/shale#26).
- Opening links and files on Windows no longer goes through a command shell; it uses the system's
  "open" call with the same checks as on Linux and macOS (SEC-005, SEC-022).
- A file that must not be replaced (new notes, the media folder, renames) is never replaced on macOS
  and Windows either (DATA-013).
- A missing GnuPG now says where to get it (Homebrew, Gpg4win, your package manager).
- **Releases are attested.** Each release tarball and its `.sha256` file get a build-provenance
  attestation signed through Sigstore, without a key: it shows that the file was built by Shale's
  release workflow on GitHub from the version tag. Check it with
  `gh attestation verify <file> --repo rabalyn/shale --signer-workflow rabalyn/shale/.github/workflows/build.yml --source-ref refs/tags/v<version>`;
  the release page also has the attestation as `<file>.sigstore.json` (BUILD-014).
- **Numbered headings.** The headings of a note (`#` and deeper) show a number before their text, `1`,
  `1.1`, `1.2`, `2`, drawn muted in the editor, the Markdown preview, the reading view, the outline, the
  link preview and the PDF; the number is never written into the file (the note's title is the title
  line above the text, not a `#` heading, #287). Settings → Editor → "Number headings" (on by default) turns it on or off, and a
  note's front matter `numbered-headings: true` or `false` overrides it for that note (LINK-014, CFG-042, #283).
- **Table of contents and bookmarks in the PDF.** The note export has a "Table of contents" checkbox (on):
  after the title, a *Contents* page lists the `#`–`###` headings with their numbers and the pages they
  start on, each entry a link; the text starts on the next page. The PDF also has bookmarks for the
  `#`–`######` headings, nested by level (PDF-008, #283).
- **Heading completion.** After `[[Note#` or `[[#` the link suggestions list the headings of that note, with
  their numbers, and insert the heading's plain text (LINK-016, #283).
- **Settings → LaTeX.** The first part of the PDF export through LaTeX templates: the page finds a
  LuaLaTeX (the one on your computer when its LaTeX kernel is from 2022-06-01 or newer and `biber` is
  next to it, else a TeX Live that Shale installs itself) and says which one is used or why none can
  be. **Install TeX Live…** shows the sizes (about 100 MB to download, 330 MB on disk) first and
  downloads nothing until you agree; it shows the progress, can be cancelled (nothing half-installed is
  left) and runs without touching anything outside Shale's data folder. **Update** and **Remove…**
  (which names the folder and its size) keep it tidy, **Test** compiles a small document with the fonts
  and a bibliography, and the new settings `tex.engine` and `tex.repository` choose the TeX and the
  download address. Compiling runs LuaLaTeX and biber as often as the log asks, in a temporary folder,
  without a shell, with a time limit, and turns the log into readable errors ("package x is missing",
  `file:line: message`). The export dialog that uses it follows with the next steps (TEX-001 to TEX-004,
  TEX-023, CFG-044, #279, #277).
- **Title line without the date prefix.** A note's title line (above line 1) and its tab show the file name
  without `.md` and without a leading `YYMMDD_` date prefix (`261117_Plan.md` shows `Plan`); renaming from
  the title line keeps the prefix. The file list, the quick switcher and links keep the full name
  (VAULT-025, #287).
- **Date prefix for new notes.** Settings → Editor → "Date prefix for new notes" (on by default): a note
  made by Shale (new note, red link, quick switcher, new drawing) is named `YYMMDD_<name>.md` with today's
  date. A red link `[[Plan]]` that makes `261117_Plan.md` is rewritten in its note to `[[261117_Plan|Plan]]`
  so it still reaches the note; imports and daily notes keep their names (CFG-043, #287).
- **Markdown files become notes.** A dropped or picked `.md` / `.markdown` file is imported as a note with
  its text unchanged (listed as "Markdown note") instead of an attachment of a Files note (IMP-033, #288).
- **Lift headings.** When an imported Markdown note has headings but no `#`, the Import dialog has a ticked
  box "Lift headings (## → #, ### → ##, …)": every heading moves up by the same number of levels so that the
  highest becomes `#`; code blocks and front matter stay as they are (IMP-034, #288).
- **Lift headings on paste.** Pasting text whose headings are all `##` or deeper asks "The pasted text has no
  # heading. Lift its headings?" with Lift and Paste as it is (Esc pastes as it is) (EDIT-038, #288).
- **Edit accounts without removing them** (#290). Settings → Calendars: **Edit** on a CalDAV
  calendar changes its address, user name or password (empty password = keep the saved one); a new
  user name or password also goes to the other calendars of the same server and user name. Feeds →
  Accounts…: **Edit** signs in to an account again (a new app password, code or token) and replaces
  its secret, keeping its feeds, posts and open tabs.
- **Alt keys for the buttons of a note** (#292). Every button of the formatting toolbar, the view
  header (edit / reading view, Markdown preview, the ⋯ menu) and the tab bar (New tab) has an Alt key
  (Alt+B bold, Alt+I italic, Alt+E heading menu, Alt+V reading view, Alt+P preview, Alt+N new tab, …),
  and the ribbon's first ten icons answer to Alt+1 … Alt+9 and Alt+0, the sidebars to Alt+, and Alt+.
  The keys work with the keyboard in the text and type nothing. Hold Alt and a small badge with the key
  shows at each button (it follows a key you changed). They are definable in Settings → Keybindings (new
  scope Note view); on macOS they have no default key. A test now checks that no two keys that can be
  active together clash, on every system.
- **Cursor shapes.** Settings → Editor → "Cursor while typing": a bar before the character (as
  before), a bar after it, a block or an underline; "Cursor in normal mode" (Vim-style editing)
  chooses the cursor of normal mode, a block by default; "Blinking cursor" (on by default) can be
  turned off. Exactly one cursor is drawn in every mode: in normal mode the block no longer comes
  with a bar of the text box. The settings file has `cursor_shape`, `normal_cursor_shape` and
  `cursor_blink` (EDIT-039, EDIT-040, EDIT-041, #293).

### Changed

- **Development moves to Forgejo** (`git.home.rabalyn.de/raba/shale`): its issues are now the one
  list of open work and finished work closes its issue; GitHub will only distribute releases
  (ADR-0013, FORGE and DEV rules in the engineering spec) (#1).

- **Every dialog can be moved and resized**: drag the title bar to move it, any edge or corner
  to resize it; the content scrolls when it is made small. Dialogs open centred and as tall as
  their content, and come back where you left them. The headings that were inside the dialogs
  are now their title bars, with a ✕ to close.
- **Path links are stricter**: `[[Archive/Plan]]` is now red when `Archive/Plan.md` does not
  exist, instead of quietly opening some other note called “Plan”. `./` and `../` links work
  relative to the note. If exactly one note has that name, the link is fixed automatically
  when you open the note; if several do, the Outgoing links panel offers “Fix link”.
- The tooltip of a link says when several notes share its name and which one it opens.
- The `[[`, `[[p ` and `[!` helpers moved out of the note editor into their own module
  (`src/link_assist.rs`) so drawings can use them; notes behave as before.
- Dragging something Shale can't take (like a browser tab) across the window no longer leaves a
  message behind; a hint at the pointer says so while it is over the window.
- **Calendar: "Delete event" asks first and keeps a copy.** The event popup shows "Delete “Title”?"
  (or "… with all its repeats?" / "Delete only this date …") with Delete and Keep. Before an
  event or one date of it goes, the whole event is written to `calendar-trash/<date>/` in the data
  folder; if that copy cannot be written, nothing is deleted. The message says where the copy is
  (CAL-011, CAL-017).
- The vault trash keeps where an item came from: it goes to `.trash/<date>/<its path in the vault>`, so two notes of the same name from different folders no longer get mixed up. A name already taken that day gets ` (2)`, ` (3)` … before the extension; nothing in the trash is ever replaced. Entries directly in `.trash/` from earlier versions stay where they are. (VAULT-017)
- Git sync refuses a remote address with a password in it (use a credential helper or an SSH key)
  and `http://` or `git://` addresses unless the host is this computer. A password in an existing
  remote is shown as `***` in the settings and in error messages.
- **Builds: day-to-day CI moved to a self-hosted Forgejo; GitHub builds only releases.** Every
  push and pull request is now formatted, linted, built, tested, packaged with a checked
  `.sha256` file and audited (`cargo audit`, also weekly) on the development server. GitHub runs
  only for version tags: it builds and tests the tag again and publishes the release with its
  `.sha256` file. The rolling "latest" pre-release of `main` is no longer updated; to try an
  unreleased version, build it from source. `make-release.sh` pushes the commit and the tag to
  both servers (BUILD-002, BUILD-009 … BUILD-012) (#2, #52).
- **Internal: the code is split into feature folders and `ShaleApp` has sub-states** (#5, DEV-008).
  The calendar, mail, drawing, import and PDF files moved into `src/calendar/`, `src/mail/`,
  `src/drawing/`, `src/import/` and `src/pdf/` (each with a parent file and its tests next to it), so
  `main.rs` lists only top-level modules. The window state `ShaleApp` went from 66 to 44 fields: drag
  and drop, the calendar views and jobs, tag learning, scripted input and the open tabs now live in
  their own types (`DragState`, `CalendarUi`, `TagLearner`, `ScriptRun`, `TabBar`). No change in
  behaviour.
- **Internal: the last two global clippy allows are gone.** `type_complexity` and `too_many_arguments` are
  linted like everything else; the 22 places that tripped them now use named type aliases and small
  parameter structs. No change in behaviour (DEV-002).
- **Housekeeping: dead code removed, CI fails on an unused dependency.** Removed an unused
  function and redundant `allow` attributes (DEV-002, #6).
- **CI: coverage and the real-server tests.** Two new jobs on the development server, both separate
  from the build. `coverage` measures line coverage with `cargo llvm-cov`, prints it per file and
  fails when the total falls more than 0.5 points below `.forgejo/coverage-baseline`. `env-tests`
  starts the CalDAV and mail test stacks in podman and runs `cargo test -- --ignored caldav_env`
  and `mail_env` on pushes to `main`, on pull requests that touch the calendar or mail code or the
  test environments, and weekly; on a runner that cannot run containers it says so and is skipped.
  `docs/coverage.md` lists the coverage per file and the biggest gaps (#33).
- **CalDAV is now tested against a real server.** `tests/caldav-env/` starts Radicale behind TLS
  with a seeded user and calendars (single, repeating with a skipped and a changed date, reminder,
  all-day, an empty one for moves); `cargo test -- --ignored caldav_env` checks loading, creating,
  editing, moving, deleting, a change made on the server meanwhile and a wrong password against it.
  For developers only: the app itself is unchanged (CALENV-001 to CALENV-003, DEV-005) (#8).
- **The screenshots in the docs can be made again with one command.** `docs/screenshots/regen.sh`
  runs the recipes of `docs/screenshots/recipes.conf` (one `--screenshot --view --keys` run per
  picture, on a private X display) and writes all 27 pictures, or only the names given. New
  pictures: the right sidebar split into two views and a pinned tab with its menu; the mail view
  now shows an open message, and the other pictures were made again. For developers only
  (DEV-007) (#9).
- **`--keys` can use the mouse.** New steps: `rclick`, `hover`, `drag:from>to`, `wait`, `waitfor`
  and `dump`; a step can aim at a drawn text (`click:@Sync`) instead of coordinates. A step that
  does not parse, or a text that is not on screen, now stops with an error instead of making a
  wrong picture. `--size WxH` sets the window size. The window of a screenshot run counts as
  focused, which fixes lost key presses (for example the `[[` suggestions) on an X display
  without window manager (BUILD-007).
- **Pull requests start from a checklist** (`.forgejo/pull_request_template.md`) for the doc,
  screenshot, spec and changelog duties of DEV-006 (DEV-009).
- A key binding now only fires with exactly its modifiers: Ctrl+Alt+L no longer also triggers
  Ctrl+L, and Shift+J no longer counts as j.
- **The Feeds button in the left bar always opens a new Feeds tab** where you pick the account and
  the feed, so a new feed can be added to your tabs. It no longer jumps to a Feeds tab that is
  already open (SOC-022) (#19).
- **The mail view is keyboard first.** The pane that has the keyboard (folders, message list,
  message) is framed in the accent colour, and Ctrl+H / Ctrl+L move between the panes like they
  move between the file list and the editor (from the folders Ctrl+H goes on into the left
  sidebar). j / k act in the focused pane only. New keys cover what needed the mouse: sync
  (Ctrl+R), accounts (`a`), load from the server (Shift+L), attachments (`]`, `o`, Shift+O),
  search scope (`t`) and undo send (`z`). All mail keys are now in Settings → Keybindings…
  (scope Mail view) and can be changed (MAIL-061 … MAIL-066, KEY-002) (#18).
- The text tabs of the right sidebar are replaced by icon menubars.
- **All tabs come back in place, with their pins.** The open tabs (notes, drawings and Feeds
  tabs) are saved as one ordered list, so a restart restores every tab where it was, pinned tabs
  pinned and left-most; before, Feeds tabs came back after the notes and unpinned. Older session
  files are migrated when loaded (NAV-026) (#32).
- **Right sidebar: resizable views.** The border between two views can be dragged to change
  their heights; the heights are kept (LAY-012) (#39).
- **Right-click menu on menubar icons**: remove an icon from the ribbon or a view, restore
  removed icons, or reset the whole layout to the default. The last ribbon icon stays so the menu
  can always be reached (LAY-013, LAY-014).
- The panel shortcuts of the ribbon (local graph, calendar) have glyphs of their own instead of
  those of the Graph and Calendar buttons (LAY-015).
- **Keybindings is a tab of Settings** (General | Keybindings) instead of a separate dialog, and
  the columns line up across the groups (KEY-006) (#34).
- **Documentation screenshots no longer change from run to run.** `docs/screenshots/regen.sh`
  freezes the clock and the build stamp of the pictures (`SHALE_FAKE_NOW`, only with
  `--screenshot`), so diffs show only real changes. In `--keys` scripts an icon button is
  found by its tooltip (`@Outline of the note`) and a tab as `@Tab 1`. The graph now places
  missing notes in the same order on every start (DEV-007, BUILD-007) (#93).
- **A clear notice that Shale is built by AI.** The README now opens with a warning box, and
  every release page starts with the same notice: Shale's code, tests and docs are written by AI
  coding agents (agentic coding), not by hand; the owner sets the goals and specs, reviews and
  tests. People who do not want to support software made this way can see it before they install
  or contribute. CI fails when the notice is missing (BUILD-015, raba/shale#47).
- **Mail view: the keys are shown.** The entries of the row menu show their key on the right, and
  the tooltips of the buttons (toolbar, marked mails, outbox, drafts, unsent copies) name the key; the buttons of the outbox detail (Retry, Edit, Discard, Undo send) also show it on the button.
  They follow Settings → Keybindings: a changed key shows the new one, an action without a key
  shows none. A row of Drafts or Outbox that Tab moved to is now framed (MAIL-072, MAIL-073).
- **Tests: the file-safety paths that never ran are now tested.** Moving a file or folder without
  replacing anything on systems without `renameat2`, link rewrites that cannot finish (a note
  changed or unreadable meanwhile, a drawing that cannot be written), the settings file (save,
  load, broken, newer, not writable) and the reload of the vault settings (DATA-004, VAULT-016,
  CFG-001, CFG-004, CFG-006, CFG-007, DATA-009) (#56).
- **Tests: IMAP answer parsing, `APPEND` failures and the production connectors.** The answer
  parser is tested with odd but legal and with broken server output (cut off at every byte, NUL
  bytes, nested literals); `APPEND` refusals after the literal and cut-off connections; the retry
  of a refused OAuth2 token and the settings of the IMAP and SMTP connectors, against a refused
  loopback port and the pretend servers (MAIL-220 to MAIL-223) (#57).
- **Tests: the move fallbacks for servers without MOVE or UIDPLUS are covered.** A copy the
  server refuses, a mark or expunge that fails, a copy found only by Message-ID and "delete
  forever" without UIDPLUS are checked: the original is never removed before the copy is
  verified, and mail the person did not delete is never expunged (MAIL-103, MAIL-105) (#58).
- **More tests for CalDAV and local calendar failures** (#59). A scripted HTTP server checks what
  the CalDAV client says for redirects (301, 302, 307, 308, also to another server) and for 401,
  403, 404, 412, 5xx and answers that are not HTTP, when finding calendars, saving and deleting;
  the calendar store is tested for local files that cannot be written, one date of a repeating
  event removed, and a CalDAV refresh that fails or finds a changed calendar (CAL-019 to CAL-022).
- Tests for the words of the mail status strip and of failed signing, encrypting and decrypting:
  expired, revoked and unknown signers, a tampered signature, expired signatures, refused
  recipients and the structure checks of odd mails, with real keys made by GnuPG (MAIL-172,
  MAIL-174, MAIL-182, MAIL-193, MAIL-195, MAIL-197) (#60).
- **Drops from other programs can be tested without a compositor.** The part of `wl_drop.rs` that
  does not talk Wayland (which kind to accept, the drag state, turning the read data into a drop,
  ignoring the second copy of a drop) is plain code with unit tests, and the window tests feed
  drops to the window (a folder, a note, the editor, nowhere; hints; unusable drops; moving in the
  file list). For developers only (DEV-012, IMP-002, IMP-012 to IMP-017) (#76).
- **`--keys` can drop files at a place.** New form `drop:T:/a;;/b` (T is `x,y` or `@label`) drops
  files there the way another program does, so the folder, note or editor under it decides where
  the notes go; `drop:/path` works as before (BUILD-007) (#61).
- Tests for the drawing canvas (selecting, moving, resizing, drawing with every tool, panning,
  editing text; DRAW-019) and for the dialogs, the task list and the file tree (VAULT-023,
  VAULT-024, TASK-005) (#62).
- Internal: tests now run the real opener against a recording fake `xdg-open`, and the OAuth2
  and Feeds sign-ins against a pretend browser (approve, deny, wrong state, never answers) and a
  pretend Mastodon and Bluesky server (SEC-006, MAIL-080 … MAIL-083, SOC-001 … SOC-004).
- Internal: the real-opener tests now run on macOS (the recording fake replaces `open`) and on
  Windows (the fake takes the place of the `ShellExecuteW` call), not only on Linux (SEC-006,
  SEC-022).
- **A second start hands its folder or file to the running Shale.** Opening a note from a file
  manager (or starting `shale <folder>`) while Shale runs now brings the window forward and opens
  the file in a tab, or the folder as the vault, instead of showing "already running" (DATA-015) (#78).
- **Calendar connection problems are named in words.** A redirect loop, a server that cannot be
  found or reached, a timeout, an untrusted certificate, an empty reply or an answer cut short now
  say so, instead of "status 302" or curl's own text (CAL-030).
- **A red macOS or Windows run on GitHub now comes back to Forgejo as an issue.** The macOS and
  Windows jobs run on GitHub for every `main` that passed Forgejo's CI, and nobody looked there.
  A scheduled Forgejo workflow (`github-report`, every 30 minutes) reads the runs from GitHub (the
  repository is public, so it needs no GitHub login) and opens the issue "GitHub CI red on main:
  windows failed at 1a2b3c4" with the commit and the links of the run and the failed jobs; further
  red runs are added to it as comments, and it is closed when `main` is green again. Running the
  tests now needs `jq` besides `curl` (BUILD-020; raba/shale#94).
- **The buttons of the long dialogs stay in view.** Mail accounts, Calendars, Import and Data usage
  now keep their buttons (Done, Cancel, Import, Refresh, and the "Yes, clear" question of Data
  usage) in a footer below the content, like Settings: in a short window the content scrolls and
  the buttons no longer have to be scrolled to. The footer takes the height it measured in the
  frame before, so it is not clipped when it holds more text (NAV-028, NAV-029; raba/shale#97).
- **Event dialog: the end follows a changed start.** Typing or picking a later start date or time
  moves the end by the same distance (whole days for an all-day event), so the event keeps its
  length instead of showing "The event must end after it starts". Changing the end never moves
  the start (CAL-031).
- **Internal: `ShaleApp` groups more of its state** (#119, DEV-008). The search box, the file list,
  the two graphs, screenshot mode and the recovery folder now live in their own types (`SearchBox`,
  `FileTree`, `Graphs`, `ScreenshotRun`, `RecoveryState`), and the shown left panel is part of
  `SideState`. The window state went from 44 to 34 fields. No change in behaviour.
- **The Event, Feed accounts and Export to PDF dialogs keep their buttons in view too.** Save (or
  Move here) and Cancel of the event dialog, Sign in and Close of Feed accounts, and Export and
  Cancel of Export to PDF now sit in a footer below the content, like the other long dialogs: in a
  short window the content scrolls and the buttons stay in view. The error of the last try and the
  "Saving to …" line stay next to them, and Ctrl+Enter still saves an event (NAV-028;
  raba/shale#126).
- The made-up mail of `shale --screenshot --view mail` holds a not-sent and a may-have-been-sent outbox mail, so the Outbox detail can be pictured with the new `outbox-failed` and `outbox-unsure` recipes (raba/shale#138).
- The window has a smallest size of 1280x720 points (before: 720x480); it cannot be resized below it, and `--size` takes no less (raba/shale#143).
- **Development: tests no longer start the machine's GnuPG.** In a test build the default GnuPG names programs that do not exist, so an app built by a test cannot run the real `gpg` or `gpgsm` against the tester's own `~/.gnupg`; tests that need GnuPG use a throw-away home (DEV-017, raba/shale#145).
- **Plans for media and the user guide** (no change to the app yet): ADR-0015 decides an inline
  audio and video player (own pure-Rust audio engine, video through the system ffmpeg) and Git
  LFS for media files set up by the git sync; the user guide becomes a Shale vault. Spec rows
  MEDIA-001…011, SYNC-016…022, DEV-018 (raba/shale#178…#182).
- **The screenshots moved** into the guide's media folder, `docs/userguide/z_media/screenshots/`, so a
  vault can show them; `docs/screenshots/regen.sh` writes them there and the recipes stay in
  `docs/screenshots/`. For developers only (DEV-007, DEV-018).
- A test fails when a section of `docs/FEATURES.md` has no guide note or a setting is missing in the
  settings reference (DEV-018).
- **The user guide is built into the program.** F1 (or Settings → Help → Open user guide) unpacks
  the guide into Shale's data folder (once per version, a copy you edited is never overwritten)
  and opens it as a vault, in every build on every system. Shale no longer looks for it next to
  the program or in the source tree (DEV-020, #187).
- **Changes land locally.** `scripts/land.sh <branch>…` merges a branch into `main`, runs the
  commit check, fmt, clippy, the tests (and the real-server suites when CalDAV or mail code
  changed) and pushes only when all pass, one landing at a time. CI on Forgejo runs for `main`,
  tags and the weekly schedule only, no longer for every pull request, which had made merges wait
  for a queue on the single runner. A merge conflict, in docs or code, is resolved in the branch
  and landed the same way. For developers only (FORGE-002, FORGE-010, FORGE-011, ADR-0016) (#210, #215, #217).
- Embedded pictures, drawings, PDFs, videos and sounds have their link as a caption below them in the editor (a click opens the file; `![[photo.png|Sea at dusk]]` sets the words), and the PDF export draws the same thumbnails with the same captions instead of printing the raw link, now also for the first frame of a video and the cover of a sound (raba/shale#224).
- The PDF export draws embedded pictures, drawings and PDF pages as big, in proportion to the text, as the editor shows them (a picture made smaller stays smaller), and sounds and videos as their player card instead of the bare cover; the editor and the export share one sizing rule and the export measures against the real width of the editor's text column (raba/shale#229).
- **The PDF export uses the column widths and row heights stored with a table.** Sizes you set
  by dragging a grid's borders are now used in the PDF: the widths as in the editor (every
  column at least 24 points, scaled down together only when wider than the page's text), a
  stored row height as the least height of its row. A table whose sizes do not match falls
  back to the automatic widths (EDIT-031, PDF-001; raba/shale#238).
- **Settings is sorted into tabs by domain** instead of one long General page: Vault, Editor, Appearance, Sync, Calendar, Mail, Feeds, Data, Help and Keybindings, in a list on the left. It opens on the short Vault page, and again on the tab you used last. The fetch interval and mark-as-read delay of mail, the week start of the calendar and the check interval of the feeds can now be set right on their tabs (raba/shale#239).
- The "Text size" slider of Settings → Appearance is replaced by the Fonts tab: your old size is now
  the size of the two editor areas (settings version 2).
- **The settings are a text file you can edit.** Shale's own settings moved from
  `~/.config/shale/config.json` to `config.toml`, a plain text file with a description above
  every setting. **Settings → Open settings file** opens it in a tab of Shale (it is not a note
  and not part of any vault); saving the tab uses the new values at once, and a change made with
  another editor is picked up within a second. Text with an error is never saved over the file:
  the tab says what is wrong and your text stays. The first start after the upgrade turns the old
  `config.json` into `config.toml` and renames it `config.json.migrated` (raba/shale#241, CFG-009
  to CFG-014).
- **The PDF export prints code as you see it.** Fenced code blocks and inline code have the syntax
  colours of the reading view, on the same dark code background (PDF-007; raba/shale#242).
- Shift+K is no longer a fixed key of vim-style normal mode (plain k still moves up).
- **Development: `scripts/land.sh` runs the macOS and Windows clippy of `scripts/cross-check.sh` before a change lands.** Code that is only used from Linux-only code no longer reaches `main` and breaks GitHub's macOS and Windows runs (BUILD-004, DEV-015, raba/shale#251).
- **Real bold and italic in a chosen font.** With a system font chosen in Settings → Fonts, bold,
  italic and bold-italic text in the editor, the reading view and the link preview is drawn in the font's
  own bold and italic faces where it has them, instead of a slanted or spaced-out imitation of the
  regular face. Fonts with only a regular face keep the imitation (CFG-039, #253).
- **Issues are now on GitHub, the public home of Shale** (<https://github.com/rabalyn/shale/issues>).
  The earlier issues and pull requests of the development server were imported with their
  numbers, so `#N` in commits and notes still means the same issue. Development and day-to-day CI
  stay on the self-hosted Forgejo; GitHub builds only releases now: macOS and Windows are built
  and tested for each release instead of for every change (#256, ADR-0017).
- **Ctrl+H / Ctrl+L walk through the split panes.** Like vim's window moves: Ctrl+H goes from a
  pane into the pane on its left and from the first pane into the left sidebar, Ctrl+L from the
  sidebar into the first pane and on to the right (it stays in the last pane). With one pane
  nothing changes (NAV-011, raba/shale#263).
- **The link preview is bigger and can be resized.** It is 640 x 480 points now (was 520 x 400), and
  its four edges and corners can be dragged to change the size; the preview stays open and the cursor
  does not move. The size is a setting that every preview uses and that is kept for the next start
  (`link_preview_width`, `link_preview_height`, Settings → Editor → "Link preview size", with a
  Reset button). The scrolling keys follow the new height (EDIT-037, #264).
- **PDF export reads the bundled fonts with `skrifa` instead of the unmaintained `ttf-parser`
  (RUSTSEC-2026-0192).** The PDF looks the same. `fontdb` is updated to 0.24, which no longer
  depends on `ttf-parser` either (raba/shale#268).
- The settings dialog's text without a keyring is specific to the system: it points to `secret-tool`
  only on Linux (SEC-003, SEC-021).
- The media folder's date, the conflict-copy stamp and event times use the computer's time zone
  through the Windows time zone call there, and through the C library elsewhere (CAL-018).
- Release builds on macOS refuse core dumps and debugger attach, like Linux does (SEC-019, SEC-023).
- **Passwords and tokens are wiped from memory.** A password, OAuth2 token or client secret you
  type or load now lives in a locked memory area that is cleared as soon as it is no longer
  needed, instead of staying in freed memory. Password fields no longer keep an undo history of
  what you typed, the short-lived copies made while signing in are cleared too, and release
  builds refuse core dumps and memory reads by other programs. Where your system does not allow
  locking memory (RLIMIT_MEMLOCK), secrets are still wiped, but could reach swap: use encrypted
  swap next to full-disk encryption (SEC-014 to SEC-020).
- **Heading links scroll to their heading.** `[[Note#Heading]]`, `[[#Heading]]`, `[text](Note.md#Heading)` and the
  outline now open the note with the heading at the top of the view and keep the tab's mode: in the reading
  view the view scrolls (before, a heading link always switched to the editor and the reading view dropped
  the heading). The heading is found ignoring case, spaces and inline markup; a heading that is not there
  opens the note at its top and says so (LINK-015, #283).
- **The tab list of Settings is as wide as its longest name, and its border can be dragged.** With
  a bigger font "Appearance" and "Keybindings" no longer wrap: the list measures its names. Drag
  the border between the list and the page to set the width (60 points to half of the window;
  kept as `settings_tab_width`), double-click it to make the width automatic again (CFG-041;
  raba/shale#284).
- **`#` is numbered.** With numbering on, a `#` heading is number 1 like any other level (`#` 1, `##` 1.1,
  `###` 1.1.1); the title of a note is its title line (LINK-014, #287).
- **PDF title once, contents `#`–`###`.** The contents page lists the `#`–`###` headings and the bookmarks
  cover `#`–`######`; the title is printed from the title line (without the date prefix), and not a second
  time when the note's first heading is a `#` that says the same (PDF-008, #287).
- The user guide, the sample vault and the screenshot fixtures lost the `# Name` line that repeated the
  title line of each note (#287).
- After a click on a toolbar button, the edit / reading, preview or sidebar buttons or an icon that only
  opens a sidebar panel, the editor has the keyboard again with the cursor and selection where they were.

### Fixed

- **Only one Shale runs at a time**: starting Shale a second time now shows a message and does not open, so a mail can no longer be sent twice and settings changed in one window can no longer be overwritten by the other.

- **Calendar: saving an event no longer drops what Shale does not show.** Before, changing an
  event rewrote it from the few fields Shale knew: reminders, the answers of invited people,
  categories, the status and every field of other programs were lost on the server, a changed
  single date of a repeating event came back as a duplicate, and a repeating event was stored
  in UTC, so other programs showed it an hour off in the other half of the year. Now every line
  that was read and not changed is written back as it was, times keep their zone, and a local
  calendar file keeps its tasks and other entries. A repeating event made by an older Shale is
  repaired by opening it with "Edit all repeats" and saving it once.

- A note or drawing changed by another program right after Shale read it (inside one timestamp tick of the file system) was not reloaded. Shale now also compares size and file identity, not only the modification time.
- **Data safety (ADR-0003)**: a note changed by another program while you edit it is saved as
  `Name (conflict date time).md` next to it and the other version stays, instead of being
  overwritten; open drawings reload when changed outside; a note that cannot be read (not UTF-8,
  no permission) opens read-only and is never written; failed saves stay visible (red dot on the
  tab, "Not saved" in the status bar) and keep your text; a rename or move that cannot update
  every link says which notes were and were not updated. A randomized test runs thousands of
  such operations and checks that nothing is lost.
- A settings file that can't be read is no longer replaced by defaults on the next save (which
  lost the calendars): it is kept as `config.json.broken-<date>` and you are told. Settings from
  a newer Shale are no longer overwritten.

- Opening a drawing with arrows no longer rewrites its file; only an edit does.
- A drawing file that can't be read now opens read-only with the reason, instead of as an empty
  drawing that would replace the file on the first edit.
- Renaming a note rewrites only the links that really pointed to it, keeps their folder part
  (`[[Projects/Old]]` → `[[Projects/New]]`), their `#heading` in markdown links, `<…>` and
  `.md`, and compares names with Unicode case. Renaming a **folder** now updates links to the
  notes inside it, and moving a note keeps its own `../` links working.
- A rename can no longer move a note out of the vault (`../../x`, `/tmp/x`), and a new folder
  name can't point outside it either.
- **Calendar: a CalDAV save or delete without a version tag no longer overwrites a change made on
  the server.** Shale first fetches the event and compares it with what it read; if it differs, the
  save or delete is refused with "the event was changed on the server meanwhile" (CAL-016).
- **Mail: changing the server or user name of an account** no longer applies the old mailbox's local copy and queued actions to the new one. The account becomes a new mailbox with an empty local copy; the old mail stays on disk and the dialog's note says where. Queued actions of an account that is no longer set up are never sent.
- **Mail: a draft is saved when Shale closes**, even while a question is open. If that fails, its text goes to the recovery folder and is announced at the next start.
- **Mail: replacing a draft attachment by another file of the same name and size** now keeps the new file; the old one is moved to the local trash.
- Mail of a folder whose server numbering (UIDVALIDITY) changed no longer disappears from the lists and search when it is older than the three years that are fetched again or is no longer on the server: it stays, shown as not on the server, and no change is sent for it. Mail the new numbering has again shows once.
- An index restored from a backup no longer sends the actions that were queued when the backup was made: they are undone locally and the notice says how many, so you can check them.
- The local copy of a sent mail never overwrites an older file in the Sent folder; it takes the next free number.
- An autosave could land in the middle of a git sync's merge: the note was written, git then overwrote it with the merged version, and the text you had just typed was gone without a conflict copy. The sync and the window now take turns on one lock: the autosave skips a moment while git changes files, and every other save (save all, rename, move, trash, checkbox, fix link) waits for it for up to 30 seconds; if the sync is still busy after that, nothing is saved, your edits stay in the open note and a message says so. (SYNC-013)
- The troubleshooting key recording no longer writes anything typed or pasted into any password
  field (social accounts, the mail password prompt, calendar and mail settings): every password
  field is made one way, and a test refuses a new one made differently. When Shale starts with the
  recording on, a notice says where it is written and how to switch it off.
- A CalDAV or social-account password that the system keyring refuses (for example the unlock
  was cancelled) is no longer written to the settings file in plain text. It is kept for this run,
  Shale says it was not saved, and a password already in the file from an earlier version stays there
  until the keyring takes it. Without any keyring nothing changes (the owner-only settings file).
- A renewed mail sign-in (OAuth) that could not be saved in the keyring is kept for this run, saved
  at the next renewal, and reported once instead of silently needing a new sign-in after a restart.
- GnuPG's temp folders are no longer made directly in the shared temp folder: they are made new
  inside a private folder, and an existing path is never adopted.
- In Drafts and Outbox the message keys (`d`, `u`, `f`, `m`, …) no longer act on a message of the
  folder that was open before.
- **A mail server line longer than the limit is refused even when it arrives in one piece.** The
  length limit of an answer line was only checked while the end of the line had not arrived yet,
  so a line that came in one chunk could be longer than the limit (MAIL-024, MAIL-221).

- **Links written `HREF=` in capitals in an HTML mail are shown as links** (they lost their address in the plain-text view).
- **A CalDAV answer bigger than the allowed size looked like an empty answer.** When the server
  announced an answer over the limit, the request ended with status 200 and no content. It is
  now an error that says the answer is too big (SEC-001).
- **Encrypting to an expired or revoked key now says why.** GnuPG refuses such a recipient without
  a reason of its own; the message used to say only "GnuPG refused the key" and now says that the
  key cannot be used because it has expired, been revoked or been disabled (MAIL-193).
- **Dragging the end of an arrow away from its shape.** The end snapped back to the shape on every
  frame until the mouse button went up, so the arrow was detached but did not move. The end now
  follows the pointer.
- **A mail attachment that Shale refuses to open (a program, a script, a `.desktop` file) no
  longer leaves its copy in Shale's temporary folder.** The copy was made before the check and
  stayed behind when the check said no (SEC-006).
- **Windows: calendar events in a named time zone (`Europe/Berlin`, CalDAV `TZID`) keep their
  zone.** Windows has no zoneinfo files, so such events were shown in the computer's own zone.
  Shale now brings a time zone database of its own there (the crate `jiff-tzdb`, MIT or
  Unlicense) (CAL-018, #72).
- **Summer time far in the future is right.** Time zone files that list no changes after the rules
  became regular (Europe/Berlin: 1996; the bundled database, and the zoneinfo of some Linux
  distributions) kept the last offset for ever, so a winter day in 2030 had summer time; the rule
  at the end of such a file is now used for the later years (CAL-023, #72).
- **Thunderbird links.** A message that Thunderbird has deleted but not yet compacted out of its
  folder is no longer found by the subject or Message-ID search (a live copy next to it is), and when
  only such a deleted copy matches, the import says that the message was deleted in Thunderbird
  instead of “not found”. A
  position in a folder file must now start at a real header line or the mbox `From ` line
  (IMP-030).
- Deleting an event, or one date of a repeating event, from a local calendar whose `.ics` file was deleted outside Shale no longer writes the file again (a series without that date, or an empty calendar). Shale shows an error (“Could not delete the event from “Home”: the calendar file is gone”), writes nothing, and reloads the calendar, which is then shown empty. Saving a new or edited event still creates the file again (raba/shale#82).
- **Mail: a cancelled or wrong passphrase when signing is told in words.** GnuPG reports these
  for signing as a failure line, so the message said only "GnuPG could not do it"; it now says
  that the passphrase dialog was cancelled or the passphrase was not accepted (MAIL-171).
- **Mail: a revoked S/MIME certificate is shown as revoked.** gpgsm reports a signature of a
  revoked certificate as a good one followed by "not trusted, certificate revoked"; the status
  strip now says the certificate was revoked instead of a valid signature (MAIL-174) (#83).
- **The command line no longer guesses.** An unknown option, an option without its value or a
  second folder name stops the start with an error and the usage line (exit code 2). An option an
  older build did not know used to be skipped, and its value was opened as a new vault. That is
  how a stray `1360x840/` folder got into the repository; it is removed.
  `docs/screenshots/regen.sh` now refuses a `shale` binary that is older than the sources (#85).
- **Settings: the Done button stays in view.** In a window shorter than the Settings tab (most of
  all the long Keybindings list) the Done button was below the visible dialog and only came into
  view after scrolling to the end. The tab's content now scrolls inside the dialog and Done stays
  at the bottom (NAV-027, #87).
- Spec: the keybinding row KEY-003 (a binding is a chord or a sequence, stored as text), lost in a
  merge, is back, and a new test fails when a `// spec:` comment in the code names a row that does
  not exist (DEV-014, raba/shale#95).
- **Mail keys work after Tab.** Once Tab had moved the keyboard focus to a row of the Drafts or
  Outbox list, the mail keys (`e`, `j`, `k`, Enter, …) did nothing until you pressed Esc or
  clicked. They now work while a row has the focus; text fields still keep their keys. The rows
  of the message list show the same accent frame as the Drafts and Outbox rows when Tab moves
  there (MAIL-073, MAIL-224) (#96).
- CalDAV redirects work with older curl (7.x, e.g. Debian 12), which put the user name and password into the final address; Shale refused its own redirect and would have kept the password in the address (raba/shale#104).
- Mail sync no longer stops with "a message body that is not a string" when the server's answer arrives in pieces that split a line end between `\r` and `\n` (raba/shale#108).
- "Test connection" in the mail account settings signs in to SMTP with the password typed in the dialog, so an account that is not saved yet no longer fails with "no password for this account" (raba/shale#108).
- Starting Shale again right after quitting it could, very rarely, wrongly say "Shale is already running" when the first one had just started a program such as git or gpg; the second start now tries for 200 ms before it says so (raba/shale#113).
- **The mail view in a narrow window.** Every pane of the mail view now keeps a least width
  (folders 170, message list 220, message 280 points). When the window is too narrow for the three,
  the panes no longer squeeze the message until it is gone: they scroll sideways, and the pane that
  has the keyboard (Ctrl+H / Ctrl+L, a click) is scrolled into view. The detail of an Outbox mail
  scrolls and its buttons wrap, so "Discard" and the others can always be reached
  (MAIL-225, MAIL-226; raba/shale#122).
- **No empty band above the buttons of the Import dialog.** A dialog that fits the window was left
  about 26 px taller than its content, because the window kept the larger size of the first
  frames, when a wrapping line was still measured taller. It now takes the size it measured last
  (NAV-028).
- **A dialog gets shorter with its content.** A dialog you have not resized by hand now follows its
  content both ways: when the content gets shorter, or when the dialog is opened again with less
  content than it had when it was last open (for example Import with one item after one with many
  lines), it no longer keeps its old height with an empty band above the buttons. A dialog that
  grew with its content ends exactly like a new one. A dialog you resized yourself keeps your size
  (NAV-013, NAV-028; raba/shale#142).
- **The mail settings no longer jump when GnuPG's answer arrives.** With the Encryption section
  open, the line "Looking…" was replaced by several lines and, in a window taller than the dialog
  needed, the dialog grew and the controls of the section (or the buttons Done and Cancel) moved
  under the pointer. The room for the answer is now kept from the start (MAIL-191;
  raba/shale#151).
- **The "⋯" menu of the Feeds toolbar no longer jumps while a check runs.** The spinner of a
  running check was put in front of it and pushed it 26 px to the right; it now shows inside the
  "Check now" button, which keeps its size (SOC-041; raba/shale#153).
- The right sidebar can be resized again: it kept snapping back to its first width when the separator was let go (raba/shale#155).
- Mail: rows of the Drafts and Outbox lists that are not selected keep their margin instead of touching the edge of the pane with their first letter cut off (raba/shale#166). The two outbox mails of the screenshot demo mail are always listed in the same order.
- **The mail settings no longer jump when a long GnuPG answer arrives.** The answer in the
  Encryption section has a fixed height of five lines; with more secret keys or certificates than
  fit, the list scrolls inside it instead of making the dialog grow and moving the controls and the
  buttons Done and Cancel (MAIL-191; raba/shale#169).
- **"Save to vault" and "Load more in between" no longer push the buttons next to them aside.**
  Their spinner now shows inside the button, like "Check now" (SOC-042; raba/shale#194).
- Note suggestions: a click on an entry of the `[[` list picks it, like Enter or Tab; before, the list closed under the mouse and nothing was entered (raba/shale#200).
- Pasting a picture copied in a browser saves the picture and links it, instead of pasting its `<img src="image.png">` tag (raba/shale#219).
- **Imported and pasted audio and video now show their player.** Import, drops and pasting wrote a
  plain `[[…]]` link for sound and video files, which stays a link; they now write `![[…]]`.
  Notes that already have the plain link: add a `!` in front (#220).
- **Clicking the play button of a player in the editor no longer moves the text cursor.** The
  button, the mute button and the artwork now take the press like the seek bar and the volume
  slider did (#221).
- **A flag removed in Thunderbird (or any other mail program) shows up in Shale within seconds.**
  Changes made elsewhere only arrived with the next sync, up to ten minutes later. While the mail
  view is open, the folder you have open and each account's Inbox are now watched over a read-only
  IMAP IDLE connection, and a quick check runs when the server reports a change (a server without
  IDLE is asked once a minute). The check never runs beside a full sync of the same account
  (MAIL-230…MAIL-234; raba/shale#227).
- A toolbar colour, highlight, bold etc. on a selection that spans table cells is applied to
  each cell on its own, so it shows in the grid instead of leaving broken tags across the `|`
  (EDIT-027, EDIT-029).
- **The outline shows formatted headings as the editor does.** A heading such as
  `# <mark style="background: #FFFF00;">Audio</mark>` no longer shows its HTML or markdown in the
  Outline panel: bold, italic, code, strike, highlights (with their colour) and links show as
  formatted text, without the markup (LINK-013; raba/shale#248).
- **Settings file tab: text with an error is no longer lost on quit.** If the tab still has text
  that is not saved when Shale closes (it has an error, or the file was changed by another program
  meanwhile), the text goes to the recovery folder as `settings/config.toml` and the next start
  tells you; the settings file itself is left as it is. Valid text typed just before quitting is
  saved first (raba/shale#254, CFG-015).
- **A very short video without sound no longer ends before its first picture.** The clock of a
  video now starts with its first picture, after the start and after each seek, so a slow ffmpeg
  (a loaded machine) cannot play a one-second clip to its end and rewind it before anything was
  shown (MEDIA-009, #259).
- **Links and coloured text in a system font.** With a chosen font such as Calibri, some letters of a
  link (or of any coloured text) were drawn white and out of place, and the underline did not fit:
  egui took the font's embedded black-and-white bitmaps for colour glyphs. Shale now hides those
  bitmaps from fonts that have outlines, so every letter takes the colour of its text (CFG-038, #265).
- **The mail status bar no longer counts changes that can never be sent.** Changes queued for an
  account that is gone, or whose server or user you changed (which makes it a new account), were
  counted as "waiting for the server" although they will never be sent. They are now shown apart
  as "N queued changes belong to removed accounts (not sent)"; they are kept, not deleted
  (MAIL-207, MAIL-208).
- **Mail: a sent copy that was left behind by a restored backup is no longer forgotten.** The restore dropped the waiting upload of the copy but kept the mail, so it was never uploaded and nobody noticed. It is now found and offered for upload again (MAIL-205, MAIL-210).
- **A draft whose attachment was lost when Shale stopped says so, and nothing is sent without it.** When you replace an attachment of a draft, Shale puts the old file in the trash and then writes the new one. If Shale stopped between the two, the draft kept pointing at a file that was gone and nobody told you. Now Shale first writes down what it is about to do. When you open the draft again it tells you which attachment is missing and where the previous version is in the trash, and lets you restore it, remove the attachment, or dismiss the message. A mail in the outbox whose attachment file is missing is not sent: it is marked as not sent and says which attachment is missing. The copy in the trash is never deleted. (MAIL-215 to MAIL-219)
- **Windows: pasting copied files into a note.** A `file:///C:/…` address (what a file manager
  copies) is now understood, so pasted pictures, PDFs and media files are saved to the media
  folder instead of being pasted as text.
- **The keyboard is no longer lost when a pane closes** (#291). Closing the last tab of a split
  pane (or any tab, or the pane itself) now puts the keyboard into the editor of the open note of
  the focused pane. As a guard, when the widget that had the keyboard disappears and nothing else
  takes it, the editor gets it back (not while the sidebar is browsed, a dialog is open or the
  mail view is shown).

### Tests

- A bare-key action (Mail view `s`) does not fire with Shift or Alt held; this already held since
  the exact-modifier match and is now pinned by a test (KEY-010).
- `o` (open attachment) with a pretend program (nothing starts), `]` across several
  attachments and `z` (undo send) are tested (MAIL-065).

### Internal

- **Flaky and platform-specific tests fixed**: tests that failed now and then under load, in
  parallel runs or because of the shared temp folder, and tests that failed only on Windows (#31, #43, #64, #66, #67, #68, #80, #127, #136, #171, #218, #231, #232, #247, #252, #260,
  #261).
- **CI and build fixes**: GitHub actions pinned off Node 20, each commit built once with a kept
  Cargo cache, dead code that only showed in the macOS and Windows clippy removed, and no
  jobserver warning from the local linker shim (#41, #65, #123, #204, #216, #246).
- **Code and test tooling**: a dialog's content closure returns nothing unused, dialog placement is
  tested at any window height, and a setting that was missing from the user guide's settings
  reference was added (#141, #170, #212).
- The changelog names every issue closed since 0.3.0, as the release check asks (#276).
- **Screenshots**: a Markdown table in the editor, the reading view and the PDF export dialog, and
  smaller lossless PNGs (#222, #230).
- **Tests for the Thunderbird reader, the start dialog and starting up.** A generator builds
  throwaway Thunderbird profiles (accounts, mbox and maildir folders, nested and non-ASCII folder
  names, indexes, deleted and large messages, broken files) for the tests of the import from
  Thunderbird (IMP-018). The start dialog (open or create a vault, recent vaults) is driven
  headlessly (VAULT-021, VAULT-022), the single-instance check and the command line are tested
  (DATA-012, DEV-013). No change in behaviour.
- **CI runs for tags only; tags and releases are made by script** (ADR-0018, #274). The Forgejo
  CI no longer runs for every push to `main`: `scripts/land.sh` checks every change before it
  lands, and now also moves the local `main` forward. `scripts/make-tag.sh` makes a pre-release
  check tag (`v0.4.0-rc.1`), which Forgejo checks once before `main` goes to GitHub.
  `scripts/make-release.sh` makes a release: it bumps the version, writes the changelog section
  and tags. Both stop with "the changelog needs an update first" when the changelog has
  nothing new. GitHub builds release tags only, never check tags.
- **Flaky mail watch test fixed**: the pretend IMAP server now tells a client, as soon as its next
  `IDLE` starts, what changed while it was busy between two `IDLE`s, as a real server does; a new
  mail added in that gap was lost and the test timed out (#286).
- **The TeX test image builds on arm64**: it installs the TeX Live binaries of the machine it is
  built on (`aarch64-linux` on the arm64 Forgejo runner, `x86_64-linux` elsewhere) instead of
  always the x86_64 ones (#289).

## [0.3.0] - 2026-11-13

### Security
- CalDAV passwords are kept in the system keyring (Secret Service via `secret-tool`) instead of
  the settings file; without a keyring they stay in the owner-only settings file as before.
- Only `https://` CalDAV addresses are accepted (`http://` only for a server on this computer);
  addresses with a user name or password inside are refused.
- The password is never sent to another server: event addresses from the server must be on the
  calendar's own server, and redirects may only go to https.
- `~/.curlrc` is no longer read for CalDAV requests, version tags with line breaks are refused
  (no header injection), and server answers are limited to 50 MB.
- The keyboard recording (troubleshooting) no longer records anything typed in the calendar
  settings, and its file is readable only by its owner.
- The settings file is written owner-only from the start and replaced in one step (no window
  where it is readable by others, no half-written file after a crash).

### Fixed
- CalDAV: a real XML parser reads the server's answers (namespaces, CDATA, comments); document
  type declarations are refused.
- CalDAV discovery follows the address the server redirected to, leaves out task-only lists and
  marks read-only calendars; read-only calendars can't be chosen for saving.
- CalDAV: the new version tag of a saved event is kept, an event without a known version tag is
  checked before it is overwritten, and different event IDs never share a file on the server.
- CalDAV calendars that didn't change (same ctag / sync-token) aren't downloaded again; "Sync now"
  always downloads.

## [0.2.0] - 2026-11-13

### Added

- **People (contact notes)**: a people folder (default `Adressbuch`, set in Settings → People).
  Type `[[p ` and a name to pick a contact from that folder; the link written is a normal
  `[[Name]]` link. "New contact" makes a contact note from a template (e-mail, phone,
  organization, notes).
- **People when importing**: sender, recipients, organizer and attendees of imported e-mails and
  events are matched to contact notes (by e-mail address, else by name; "Müller, Hans" is
  "Hans Müller"). Known contacts and new senders are ticked; ticked people without a note get
  one, and the imported note gets a "People" line with links. Automatic senders ("noreply") are
  left out.
- **Automatic tags when importing**: tags of the vault written in the imported text are set right
  away (`#lecture-hall-b` for "Lecture Hall B"). Shale also learns from the notes which words are
  typical for each tag and suggests those tags — plain counting, deterministic, no server. The
  word lists are relearned in the background and kept in `.shale/tag-words.json` in the vault.
- The version is shown in the status bar.

### Fixed

- Text with umlauts and other non-ASCII characters can no longer crash the app: due dates like
  `due:Müllabfuhr` and the time field of the event dialog cut characters in half. A new test runs
  every text function with umlauts, ß, €, emoji and combining marks at every position.
- Editing an event no longer replaces the organizer's and attendees' e-mail addresses with
  placeholders (CalDAV servers kept the wrong addresses).

## [0.1.0] - 2026-11-13

First public version (published before releases were tagged).

### Added

- Markdown vault editor with `[[wiki links]]` (blue when the note exists, red when not; click to
  open or create), link suggestions, a file picker (`[!`), lists that continue, indenting,
  moving lines, inline pictures, drawings and PDFs, reading view, PDF export.
- Drawings stored as `.excalidraw` files with a style panel, labels, snapping arrows and automatic
  layout.
- To-do list across all notes, backlinks, outline, local graph and vault graph, tags, search.
- Calendar with month/week/day views, local and CalDAV calendars (sync interval per calendar),
  creating, editing and moving events safely between calendars.
- Import of e-mails, events and files by drag and drop (also from Thunderbird on Wayland, with a
  lookup in Thunderbird's local copy) with folder, tags and attachments.
- Ctrl+Shift+F always focuses the search box and selects the previous search.
- File names with `#` work in links.

[Unreleased]: https://github.com/rabalyn/shale/compare/v0.9.0...HEAD
[0.9.0]: https://github.com/rabalyn/shale/compare/v0.8.2...v0.9.0
[0.8.2]: https://github.com/rabalyn/shale/compare/v0.8.1...v0.8.2
[0.8.1]: https://github.com/rabalyn/shale/compare/v0.8.0...v0.8.1
[0.8.0]: https://github.com/rabalyn/shale/compare/v0.7.6...v0.8.0
[0.7.6]: https://github.com/rabalyn/shale/compare/v0.7.5...v0.7.6
[0.7.5]: https://github.com/rabalyn/shale/compare/v0.7.4...v0.7.5
[0.7.4]: https://github.com/rabalyn/shale/compare/v0.7.3...v0.7.4
[0.7.3]: https://github.com/rabalyn/shale/compare/v0.7.2...v0.7.3
[0.7.2]: https://github.com/rabalyn/shale/compare/v0.7.1...v0.7.2
[0.7.1]: https://github.com/rabalyn/shale/compare/v0.7.0...v0.7.1
[0.7.0]: https://github.com/rabalyn/shale/compare/v0.6.10...v0.7.0
[0.6.10]: https://github.com/rabalyn/shale/compare/v0.6.9...v0.6.10
[0.6.9]: https://github.com/rabalyn/shale/compare/v0.6.8...v0.6.9
[0.6.8]: https://github.com/rabalyn/shale/compare/v0.6.7...v0.6.8
[0.6.7]: https://github.com/rabalyn/shale/compare/v0.6.6...v0.6.7
[0.6.6]: https://github.com/rabalyn/shale/compare/v0.6.5...v0.6.6
[0.6.5]: https://github.com/rabalyn/shale/compare/v0.6.4...v0.6.5
[0.6.4]: https://github.com/rabalyn/shale/compare/v0.6.3...v0.6.4
[0.6.3]: https://github.com/rabalyn/shale/compare/v0.6.2...v0.6.3
[0.6.2]: https://github.com/rabalyn/shale/compare/v0.6.1...v0.6.2
[0.6.1]: https://github.com/rabalyn/shale/compare/v0.6.0...v0.6.1
[0.6.0]: https://github.com/rabalyn/shale/compare/v0.5.1...v0.6.0
[0.5.1]: https://github.com/rabalyn/shale/compare/v0.5.0...v0.5.1
[0.5.0]: https://github.com/rabalyn/shale/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/rabalyn/shale/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/rabalyn/shale/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/rabalyn/shale/compare/6851a04...v0.2.0
[0.1.0]: https://github.com/rabalyn/shale/tree/6851a043e3c1f98af9b92575a43a93202b3b13b7
