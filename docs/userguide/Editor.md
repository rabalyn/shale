---
features:
  - "Keyboard only: sidebar, file list and vim-style editing"
created: 2026-11-16T18:29:35+01:00
---
How you write in Shale. Back to [[Start here]]; the links and embeds are in [[Notes and links]].

# Lists and lines

- **Enter** continues a list (also numbered lists and to-dos `- [ ]`), a quote or callout (its `>` marks; two Enters leave it, see [[Callouts]]), and a carousel: at the end of a slide line it starts the next slide (`> ![[` and the list of files opens), on an empty slide line it ends the carousel; in vim-style editing **o** does the same on those lines (see [[Reading view]]).
- **Tab / Shift+Tab** indent list items, or change heading levels. In a numbered list the items below are renumbered.
- **Alt+↑ / Alt+↓** move the current line.
- A gutter on the left shows **line numbers** (Settings → Editor, on by default);
  a wrapped line keeps one number. They count the text of the note: the properties at the top (the
  front matter) have no numbers, and the first line after them is 1. `:12` and the line numbers in
  search results mean the same lines.
- The **cursor** has a shape of your choice (Settings → Editor → Cursor): a bar before the character at the
  cursor (the default), a bar after it, a block or an underline. With vim-style editing the cursor in
  normal mode has its own choice (Settings → Vim, default: block). "Blinking cursor" turns the blinking off. A cursor that blinks stands still, shown, after 10 seconds without a key, a click or the window getting the focus, and blinks again with the next one.

# Folding

Headings, quotes and lists can be folded away so that a long note is short again:

- a **heading** folds everything up to the next heading of the same or a higher level (so folding `##` keeps its
  `###` inside, and folding `#` takes all of them);
- a **quote** folds its second and later `>` lines;
- a **list item** folds its nested items and continued lines, and a **list** with two or more items folds all of
  them (fold the first item once for the item, once more for the whole list);
- a **code block** (see [[#Code blocks]]) folds from its opening fence to the closing one;
- the **properties** at the top of the note (the front matter) fold to one line, see [[#Properties]];
- a **signature**, a line that is exactly `-- ` (also `--`), folds up to the next heading or the end of the note.

A folded block shows its first line and a muted badge such as `… 4 lines`; the hidden lines have no line number.
Hover a line that starts such a block: a small ▾ appears left of the text (in the gutter, or left of the text without
line numbers). Click it to fold; a folded block always shows ▸, and clicking it or the badge unfolds it.

| Keys | What it does |
|---|---|
| Ctrl+Shift+[ | fold the block at the cursor (on a line inside a block: that block, and the cursor goes to its first line; on an already folded line: the block around it) |
| Ctrl+Shift+] | unfold the block at the cursor (folds inside it stay folded); on keyboards that type the brackets with AltGr the keys are Ctrl+F8 (fold) and Ctrl+F11 (unfold) |
| Ctrl+K Ctrl+0, Ctrl+K Ctrl+J | fold all, unfold all (press Ctrl+K, then Ctrl+0 or Ctrl+J) |
| `zc` `zo`, `zM` `zR` | vim-style editing, normal mode: fold, unfold, fold all, unfold all |
| Page Down / Page Up, Shift for a selection | one page (the visible height less a line) down / up in the same column, passing over a folded block, which stays folded; in vim-style normal mode also Ctrl+F / Ctrl+B (a page, like vim) and Ctrl+D / Ctrl+U (half a page). There Ctrl+F is no longer Find: use F3, the command palette or `/` (see [[Keyboard shortcuts]]) |

The keys can be changed in Settings → Keybindings (Note view), see [[Keyboard shortcuts]]. The text is never
changed by folding, and undo, selection and copy work as always. The cursor never stays in hidden text: if you move into a folded block
with the arrow keys, or a link or a search result jumps there, it opens. Select all (Ctrl+A) leaves folds alone.
Folds are remembered per note, also after you quit and start Shale again (in the vault's `.shale/state.json`, see [[Vault settings]]), and are never written into the note; a fold whose block you deleted is forgotten, and a renamed or moved note keeps its folds. The [[Reading view]] folds the same blocks, with the same folds: what you fold in one is folded in the other.

## Quotes

A line that starts with `>` is a quote. A quote inside a quote, written `> >` (or `>>`), is a **second level**, and so on. Every level has **its own bar**, in its own colour and width (the colours come from your theme and are checked to read on its background, light or dark), so you see which reply answers which. Plain one-level quotes look as before. In the editor the bars are drawn between the line numbers and the text while the Markdown preview is on, and in the [[Reading view]] the text is indented by the level.

![[quotes-reading.webp]]

Each level folds on its own: hover its first line and click the ▾, and everything inside it (the deeper levels, too) folds to the badge `… n lines`. Click the ▸ or the badge to open it again. A note with `type: zammad-ticket` opens with the second level and deeper folded, as an imported mail folds its quotes, and its badge says `… n quoted lines`. Callouts (`> [!note]`) are drawn as boxes and fold by their own mark, see [[Callouts]].

![[quotes-editor.webp]]

## Callouts

All types, aliases and the details of folding are in [[Callouts]].

A quote that starts with `> [!note]` (also `info`, `tip`, `warning`, `bug`, … and their aliases) is a **callout**, as in Obsidian. The editor draws it as a box: a bar at the left in the colour of its type, a tint behind its lines, and the title in bold with the type's icon (no title: the name of the type). While the cursor is not in the title line the `[!type]` marker is hidden; put the cursor in the line and it shows as written, so you can change the type or type the fold mark by hand.

Typing `[!` at the start of a quote line lists the callout types (the built-in ones with their aliases, `carousel` and your own types from [[Callouts]]); keep typing to filter, **Enter** or **Tab** writes the type and the `]`, **Esc** closes the list. Outside a quote, `[!` still opens the file picker.

**The `!` menu.** Type `!` at the start of a line (or after only spaces, a list marker such as `- `, `1. ` or `- [ ] `, or quote marks such as `> `) and a small menu offers *Image carousel*, *Callout* and *Embed a file*; keep typing to filter (`!car`), **Enter** runs the action. It never opens for an exclamation mark after a word, a number or punctuation (`Done!`), and not in code, math or the properties. A space or **Esc** closes it and leaves what you typed; `![[` still starts an embed. In vim-style editing it works in insert mode only.

A callout with a fold mark, `> [!tip]- Title` (starts folded) or `> [!tip]+ Title` (starts open), has a chevron at the start of its title line. A click on it, or on the muted `…` that stands for a folded body, flips the mark and hides or shows the body. **Folding a callout changes the note**: the mark `-` or `+` is the fold state and Shale writes it, one character, as one undo step (Ctrl+Z brings the other mark back), saved like typing. A callout with no mark has no chevron and cannot fold. The arrow keys jump over a folded body, so you cannot type into it; selecting across it selects its hidden lines, and copy and cut take them along. Find, and `:` + a line number in vim-lite, open a folded callout that holds the match or the line (which writes `+`). Select all leaves it folded. The [[Reading view]] draws the same boxes and folds them with the same mark.

## Properties

A note whose first line is `---` has properties (the front matter, see [[Notes and links]]). When you open it, the
editor folds them to one muted line, `▸ Properties · email · Anna Müller · 2026-11-12 · #work`, so that an imported mail
or a Word import starts with its text, not with a block of YAML. Click the line, or move the cursor into it (arrow
keys, `gg`, Ctrl+Home), and the properties open as raw, editable lines; when the cursor leaves them again they fold
again, whoever opened them: the raw lines are for editing, the line or the card is what the note shows. **Settings → Appearance →
Properties in the editor** is `Folded` (the default: the one line), `Card` (the folded properties are drawn as the same
card as in the reading view, a mail header for a mail, the time and place for an event, and so on; a click on the card
opens the lines, and a person with a note or a date in it works as in the reading view; a card with many properties is cut off after the number of lines of **Longest properties card** (8 by default) and scrolls inside that height, and the ▸ / ▾ marker left of it switches between the short card and the whole one) or `Raw`, which opens a note
with its properties unfolded.

The folded line and the card leave out the ids and settings that are meant for programs, among them the keys Shale writes for itself (`message-id`, `thread-id`, `event-data`, `event-stamp` and so on). They are still in the note: **All properties** and the raw lines show them.

**Links in properties.** A value that is a link is a link in the card and in the folded line: `[[Julia Agent]]` or `[[Folder/Julia Agent|Julia]]` (also several, in a list), a Markdown link to a note, and a web address starting with `http://` or `https://`. A click opens the note (Ctrl or the middle button: in a new tab; a link to a note that is not there is red and a click offers to create it) or the address in your browser. A link inside other text is a link and the rest stays text. In the raw lines of the editor the same links work as in the text of the note.

### Editing properties in the card

The card of the [[Reading view]] (and the properties line of the reading view, when the setting is `Folded`) has an **Edit**
button next to **All properties**. It turns each row into the widget of its type, and **Done** turns the card back:

- **Checkbox** (`done: true` or `false`): a box; a click writes `true` or `false`.
- **Number** (`12`, `-3.5`): a one-line field. The number is written when you press Enter or click elsewhere; text that is
  no number is not written, and an empty field writes an empty value. Escape drops what you typed.
- **Text**: a one-line field that works the same way. Text is put in quotes only where YAML needs them (`a: b`, a
  leading `[`, or text that would read as a number, a date or `true`).
- **Date** (`2026-11-12`): a field and a **📅** button that opens a month to pick the day from (its weeks start on
  Monday or Sunday as **Settings → Calendar** says). Dates are always **ISO**, `YYYY-MM-DD`: type one, or click a day. A
  day that does not exist is not written, and a date written another way (`12.11.2026`) is text, shown as it is and
  never changed.
- **Date and time** (`2026-11-12T14:30`): the date as above and a time field (`14:30`; seconds and a time zone stay
  if the property has them). It is written as `2026-11-12T14:30`.
- **List** (`tags`, `aliases`, any `[a, b]` or `- a` list): a chip for each item with a **✕** that removes it, and an
  **add** field: Enter or a comma adds the item, Backspace in the empty field takes the last chip back.

A property has the type its **value** shows: `true` / `false` a checkbox, a number a number, `2026-11-12` a date, an ISO
date with a time a date and time, a list a list, the rest text
(`tags` and `aliases` are always lists). If your vault has Obsidian's `.obsidian/types.json`, the type it names for a
property wins, as long as the value fits it; a value that does not fit (`due: soon` for a date) is shown and edited as
text and is never changed. A text block (`key: |`), a nested map, a list over
several lines in `[ ]`, an anchor, and a value with a `# comment` after it are shown as they are and cannot be edited in
the card; edit their lines in the editor. Mail and event cards keep their look; **Edit** lists all of their properties as rows.

**Types, adding and deleting.** Each row ends with a button that names its type (**Text**, **List**, **Number**, **Checkbox**,
**Date**, **Date and time**); a click opens the six, and the one you choose is the type of that property name from then on
in this vault, and the value of the open note is changed to that type where nothing is lost: `3` becomes a number, `yes` or `true` a checked box (`no` or `false` an empty one), a single value a list of one item, a list of one item text, and a date like `2026-11-12` a date (with a time, a date and time). Anything else stays as you wrote it, and the row says why in a short note (`kept as written: it is not a number`). One undo step takes the change back. Shale keeps your choices in the vault's `.shale/settings.json` (`property_types`, [[Settings reference]]),
and never writes Obsidian's `.obsidian/types.json`: a name that file types keeps its type, and its button is greyed. The
**⋯** button of a row has **Delete property**, which takes the property and its lines out of the note. **Add property** at
the end has a name field that suggests the property names your notes already use (the most used first; click one to take
it), a type and **Add** (or Enter). A new property has no value yet: a box not ticked, an empty list, or a bare `name:`.
A name that is in the note already, or that YAML cannot take (`a: b`, `#a`), is not added. While you edit, the card shows
every property of the note and is as high as its rows.

**In the editor too.** With **Settings → Appearance → Properties in the editor** set to `Card`, the folded card of the
editor has the same **Edit** button at its end and the same widgets. A change edits the note's text (one undo step, saved
like typing), and the card is drawn again from the new text. The raw lines stay the way to edit YAML by hand.

**A change writes the note.** Only the lines of that property change: the key keeps its spelling and its place, a
list stays in the form it had (`[a, b]` stays a flow list, a `- a` list stays a block list), a comment after a value
stays, the line ends of the note stay, and every other line is the same as before. It is one undo step (Ctrl+Z in
the editor brings the old value back) and it is saved like typing. **A card edit is an edit of the note**, so it sets
`modified:` to the time of the change. A note that cannot be written (it could not be read, or has a conflict copy that
is not settled yet) is left as it is and a message says that the property was not saved. A NUL character in pasted text is replaced by the replacement character (U+FFFD), and the paste says so once.

### Completing properties

While you type in the properties of a note, the editor lists what fits, in the same small list as for tags and citations
(↓ ↑ or Ctrl+J / Ctrl+K choose, **Enter**, **Tab** or a click pick, **Esc** closes it, and it stays closed on that line; in
vim-style editing it works in insert mode). Nothing is listed in the text of the note.

- **Property names** are listed as soon as you are on an empty line of the properties, before you type anything, each
  with a short description. What fits the note comes first: `members` in a group note, the contact fields in a note of
  an address book, `attendees` in a meeting note. Then come the names your vault uses (the most used first) and then
  everything else Shale reads. The list scrolls, and typing narrows it (the letters need not be next to each other:
  `ltp` finds `latex-template`). Enter on that empty line is still a new line, and Tab still indents, until you choose
  an entry with the arrows or type a letter. Names the note already has are not offered. A pick writes `name: `.
- **Values** are listed as soon as the cursor is behind `name: `, with nothing chosen until you type or use the arrows.
- **People** (`members`, `attendees`, `owner`, ...) lists the people of your address books; you need not type `[[`. A
  pick writes the link in quotes, and behind `members:` it starts a list item, so you can pick the next one.
- **`type`, `status`, `priority`** and similar list the words Shale knows, a date property today and tomorrow, a yes or
  no property `true` and `false`.
- **`order:`** lists the notes and folders of the note's folder that it does not list yet, also inside `[ ... ]` and in
  a list with `- `.
- **`latex-template:`** lists the template sets and their kinds (`set/kind`); **`bibliography:`** lists the `.bib` files of
  the vault, the ones in the note's folder first; a template field with a fixed set of choices lists them.
- **`citation-style`, `language`, `float-numbering`, `thesis-part`** and similar properties list the words they know.
  `tags:` lists your tags, as in the text.
- **Any other property** lists the values it has in your other notes, the most used first. An address, a phone number
  or the name of a contact from another note is offered only where it stands in this note already.

The properties card (**Edit**, and **Add property**) offers the same names and values below the field.

### Created, modified and priority

Shale keeps two properties in every Markdown note it saves. `created:` is the time of the first save, written once
and never changed afterwards. `modified:` is the time of the last save that changed the **text** of the note;
changing only its properties (a priority, a card moved on a board) does not move it; a property you change in the
properties card does, because that is an edit of the note. Both are full ISO 8601
times with the time zone, for example `2026-11-23T14:05:09+01:00`. A note without properties gets them at the top
when you save it; an empty note stays empty, and drawings and other files are never touched. Notes that carry no
`created:` (made before, or by another program) are dated by the `YYMMDD_` prefix of their name and then by the file
time, so **Created** and **Modified** in the file list sort by these dates. If you edit a note in another program,
Shale notices at its next save, which then sets `modified:`. A new note made from the text of another note (a copy, a template) does not take over `created:` and `modified:`; it gets its own when it is made.

The first save of a note that has no `created:` does not write the time of that save: it takes the best date the note
knows, the `date:` of an import (a mail's sent date, an event's start, a clipped page, a chat day), else the `YYMMDD_` prefix of
its name, else the month folder of a note an add-on made, and only then the time of the save. So a mail of 2019 that you edit
today stays a mail of 2019. Notes that Shale makes (an import, a contact, a ticket) get `created:` and `modified:` when they are
made: from the source where it knows them (a ticket's `created:` and `updated:`, a mail's `date:`), else the time they were made. Notes already
on disk are not rewritten; the older keys (`date:` of an import, `updated:` of a ticket) are read where `created:` and
`modified:` are missing, so they work at once.

`priority:` is optional and yours to set, with the five levels of Obsidian Tasks: `highest`, `high`, `medium`,
`low` or `lowest`. Any other value is ignored. A note with a priority shows it in its folded properties line.
Boards will show it as a chip and sort by it ([[Settings reference]]).

### Aliases

`aliases:` lists other names of a note, as a list (`- Short name` lines), as `[a, b]` or as one value (`alias:` is
read too; `aliases: a, b` written as one plain line is two names). The links `[[Short name]]` find the note, the `[[` suggestions offer `Short name → Note`, and the unlinked
mentions find the alias in plain text ([[Notes and links#Links]]).

## Mail notes

A note imported from a mail (its properties say `type: email`, see [[Import]]) also starts with its quoted replies
(`> …` lines, shown as `… 12 quoted lines`) and its signature folded. Click the badge to read them.

## Code blocks

With the Markdown preview on, a fenced code block (three backticks or `~~~`) is drawn as a box: a rounded
rectangle on the code colour with a thin border, and a small badge at its top right with the language you wrote
after the fence (`code` when there is none). The fence lines themselves are hidden; put the cursor in the block and
they show again. A code block folds like the other blocks: a folded one shows its opening row with the badge and
`… n lines`. With the preview off the code is shown raw, without a box, but still folds. The reading view draws
the same box.

To copy the code, point at the box: a small copy icon shows at its top right, left of the badge (also while the cursor
is in the block, and always on a folded block). A click copies the code inside the block, without the fence lines and
without a newline at the end, so a command you paste does not run at once; the icon turns into a tick and "Copied" for
a moment. The click does not move the cursor or unfold the block. **Ctrl+Shift+C** copies the code block at the cursor;
when the cursor is in no code block nothing happens.

A code block of 20 lines or more shows as plain code for a moment when it first appears (or after you edit it) and gets its
colours a few tens of milliseconds later: it is coloured on a background thread so the note stays responsive. The block does
not change size when the colours arrive. Exports are always fully coloured.

![[editor-code-box.webp]]

A code block whose first line says `shale-query` is a **query block**: with the preview on it is drawn as the list or the table of the notes its query finds, and the cursor in it shows its lines. In vim-style normal mode it stays drawn: `j` and `k` move along its entries, Shift+K previews one, Enter opens it and `i` edits the query. See [[Query blocks]].

# The title line and pasting

Above the first line a note shows its **title line**: the file name without `.md` and without a
leading date prefix `YYMMDD_` (a note called `261117_Plan.md` shows `Plan`). Edit it to rename the
note; the prefix stays and links in other notes are updated. Tabs show the name without the prefix
too; the file list and links keep the full name.

A rename or move that is interrupted (a crash, a power cut) is finished when Shale next opens the vault:
it completes the links it had not yet updated and names those notes. For that it first notes in its own
data folder what is about to move (no note text); if it cannot write there, nothing is renamed.
Nothing is deleted: if two copies of a file were left, Shale keeps both and names them.

A note with a `title:` property (a ticket from a sync, a clipped page) shows **that title** in the title line
and in its tab instead of the file name. Edit the title line and the property changes (one undo step, saved like
any edit); the file name and the links to the note stay as they are. In a link, `[[ticket-4711|Printer is on fire]]`
is the portable form: the file name finds the note, the title is only its label, and the link works in Obsidian and
Zettlr too. A bare `[[Printer is on fire]]` does **not** find a note by its title. The `[[` suggestions and the quick
switcher (Ctrl+P) match the title, the title line and the aliases: an entry `Printer is on fire → ticket-4711` writes
`[[ticket-4711|Printer is on fire]]`. Shale does not rewrite such a label when the title changes later: the label is
your text, so change it by hand where you want it new. Settings → Editor → "Date prefix for new notes"
(on by default) names the notes Shale makes `YYMMDD_<name>` with today's date. The title line is not
part of the text, so a `#` heading in the note is an ordinary heading, numbered like the others.

Pasting text whose headings are all `##` or deeper asks "The pasted text has no # heading. Lift its
headings?": **Lift** moves them up so that the highest becomes `#`, **Paste as it is** (or Esc) pastes
the text unchanged. Text without headings, or with a `#`, is pasted at once, and so is every paste into a
[[Boards|board]] or a chat note.

# Heading levels

A note whose headings skip levels gets a thin bar above its text, below the toolbar, in the editor and in the
[[Reading view]]. It names what is missing, from the shallowest heading found to the deepest: "Headings: no level 1
heading" for a note that starts at `##`, "Headings: level 2 is skipped" for a `#` followed by a `###`, or both
("Headings: no level 1 heading, level 3 is skipped" for `##` and `####`). A note without headings, and one whose levels
run from `#` to the deepest with none missing, shows nothing. Headings in code blocks, in `$$` math blocks and in the
front matter are not counted; only `#` headings are (a title underlined with `===` is none). A [[Boards|board]] shows no
bar: its `##` headings are its lanes, and nothing moves them.

When the highest heading is deeper than `#`, the bar has a button **Move all up by 1** (or 2, …: the highest level found
minus one) that takes that many `#` off the start of every heading, so `##` and `###` become `#` and `##`. It is one
undo step (Ctrl+Z, or `u` with Vim-style editing), and it works the same in the reading view. A gap in the middle is only
warned about: the button moves all headings by the same amount, and if a gap is left the bar stays and names it. The
**×** at the right hides the bar for this note, until you quit Shale; it is not written anywhere.

![[editor-heading-bar.webp]]

# Formatting toolbar

![[editor-colours.webp]]

One row of buttons centred above the text of a note (not in the reading view): **B**old, *I*talic,
~~S~~trikethrough, the highlight colour and font colour split buttons (apply the current colour, ▾ for the palette);
a **H** menu for headings (Normal text, Heading 1 to 6); bullet list, numbered list, task, quote; **Link**, **Insert**
and **⋯** (**More buttons**).

- **Link** offers a link to a note, a person or a web address, and below a line every source of links the vault has in
  use (for example Paperless documents or a forge), each with what you can type instead, such as `[[d `. Choosing a
  note, a person or a source opens a search box where the cursor is; selected words are searched for first and become
  the words of the link. Nothing changes until you choose a row; Esc leaves the note as it was, and one Ctrl+Z takes
  the link back.

![[editor-link-menu.webp]]

- **Link** works without the mouse in the same way: **Alt+Shift+K** (no key on macOS).
- Without a key, as on macOS, the command palette (**Ctrl+Shift+P**, Cmd+Shift+P) opens the **Insert** and **Link**
  menus and the thesis menus, and has **Insert citation…**, **Insert reference…**, **Label this element…** and
  **Formula builder…**, also while the toolbar is hidden.
- **Insert** works without the mouse: **Alt+Shift+I** opens it, with the first entry marked, also while the
  toolbar is hidden (then at the cursor). Arrows or **Ctrl+J** / **Ctrl+K** move, **Enter** inserts, **→** opens
  the callouts and templates, **←** goes back, typing narrows the entries (`war` finds the warning callout) and
  **Esc** clears what you typed, then closes, leaving the note as it was.
- **Insert** has file or picture (it opens the `[!` file picker of [[Notes and links]]), image carousel (a carousel
  callout with an empty embed to fill, see [[Callouts]]), table, **callout** (the 13 types: it writes the head
  `> [!type] ` as a block of its own, or makes the selected lines the callout's body, see
  [[Callouts#Inserting a callout]]), code block, formula, horizontal rule, page break (a dashed rule in the preview
  and the reading view, a new page in the PDF, see [[PDF]]) and template.
  At the end, an add-on can offer something to insert, such as **Picture from Immich**: it opens the add-on's search
  with Download chosen.
- **⋯** has **Plain highlight** (it writes Markdown's `==text==`; the highlighter button in the row writes a colour), `<>` inline code, left, centre and right alignment of the paragraphs under the cursor
  (see [[PDF#Aligned paragraphs]]) and "Clear formatting". The row never wraps: in a narrow pane the buttons that do
  not fit go into **⋯** too and work there as before. **Choose buttons** in **⋯** lists every button with a box, so
  you keep in the row only the ones you use.

![[editor-toolbar-narrow.webp]]

Every menu row and every tooltip shows what you can type for the same thing and the key bound to it now.
The image carousel has the key Alt+Shift+M (none on macOS); the callout menu has no key until you give it one
(Settings → Keybindings, "Note: Callout button"). Everything here is also in [[#The right-click menu]].

- With text selected, an inline button wraps it in the markers; click it again and they come
  off. With nothing selected it puts the markers in and the cursor between them.
  Press the same style key (or button) again with the cursor just before the closing marker and
  the cursor steps out behind it instead of opening a new pair, so you can write
  `text`, Alt+B, bold, Alt+B, `text`. Inside bold, Alt+I opens an italic and Alt+I again leaves it;
  only the same style leaves. On an empty pair the second press takes the pair off again.
- A line button (heading, list, task, quote) works on every line the selection touches, and
  toggles off when they all have it. A heading replaces a list marker and the other way round.
- Every click is one undo step, and the keyboard stays in the note, with the Markdown preview on
  or off and with vim-style editing (insert mode stays, otherwise you are in normal mode).
- Every button has an Alt key: hold **Alt** and a small badge with the key shows at each button
  (Alt+B bold, Alt+I italic, Alt+E the heading menu, Alt+V edit / reading view, Alt+P Markdown
  preview, Alt+N new tab, Alt+1 … Alt+0 the ribbon icons, Alt+, and Alt+. the sidebars; the list is
  in [[Keyboard shortcuts]]). A key does what a click does, with the keyboard staying in the note,
  and does nothing where the button is not there or greyed out. The keys can be changed in
  Settings → Keybindings (scope Note view); on macOS they have no key until you set one.
- Settings → Editor → Editing, "Show formatting toolbar" turns the toolbar off; "Toolbar button size"
  makes its buttons bigger or smaller (80 % to 200 %, 110 % by default).
- For a thesis a second row can be switched on under the toolbar: [[#The thesis bar]].

# The right-click menu

A **right click** on the text of a note opens **Cut**, **Copy**, **Paste** and **Select all**, then **Link to ▸**,
**Insert ▸** and **Format ▸**, and below a line **Turn selection into note** and **Change type to ▸**.
Their lists are the toolbar's: the same entries in the same order, with the same keys and the same icons in front of
the callout types, link sources and colours.

![[editor-menu-callouts.webp]]

![[editor-menu.webp]]

![[editor-menu-headings.webp]]

![[editor-menu-preview.webp]]

A click outside the selection moves the cursor to where you clicked; a click inside it keeps the
selection. Paste does what Ctrl+V does, with pictures, files and links.

- **Turn selection into note**: select some text, choose the entry, give the new note a name (suggested from the
  first heading or line) and a folder. The text moves into the new note and a link to it takes its place; one Ctrl+Z
  brings the text back (the new note stays). The text is taken out only once the new note is written, and no file is
  overwritten. Pictures and links keep leading to the same files; a footnote the text uses is copied along. A folder
  with a template rule makes the note from its template. It is also a command of the palette, and you can give it a key.
- **Change type to**: Note, Person, Meeting, Journal or Task list / board. Shale sets `type:` and adds the missing
  properties of the type, empty; nothing else in the note changes. A person can be moved into your address book. The
  entry is off for imported notes, for synced address books and when the properties cannot be read safely.
- **Link to**: the same as the toolbar's **Link** button. The search box opens where you clicked. In a table cell
  only the note link (around the words) and the web link can be chosen.
- **Insert**: a heading, a list, a quote, then the same as the toolbar's **Insert** button (file or picture, image
  carousel, table, callout, code block, formula, horizontal rule, page break, template), and, while the thesis bar is
  shown, the entries of [[#The thesis bar]]. What an add-on can insert, such as **Picture from Immich**, is there too.
- **Format**: bold, italic, strikethrough, highlight, inline code, highlight and font colour, alignment, clear
  formatting. Each entry does what the toolbar button does and shows
  what you can type for it and its key.
- It all happens **where you clicked**: a link goes between those two characters, a table or a rule splits the line
  there. One Ctrl+Z takes it back. A quote, callout or list item is never cut in two: a block goes behind it.
- **Preview**: rest the pointer on an entry, or go through the menu with the arrow keys, and the note shows how
  it would look, marked **Preview**. Nothing is changed or saved until you choose the entry; Esc or a click
  outside closes the menu and the preview with it. Entries that first ask for something (a link, a formula, a
  citation, a template) have none.
- **What fits the place** is on top: rows and columns in a table, another item or a sub-item in a list, another
  line in a quote or callout, another picture in a carousel, a heading of the same level or one deeper on a heading,
  a caption or a carousel on a picture, **Copy code** in a code block.
- The **heading** list marks the level of the section you clicked in ("this section", "one deeper", "one higher") and
  ticks the level of a heading line.
- An entry that would break what you clicked in is greyed out and says why: in the properties, a code block, a
  formula, or a table cell.
- On a formula or a Paperless link the menu has its own entries first. In a table, right-click a cell that you are
  not editing.

# Colours

The **highlight colour** and **font colour** buttons are split buttons. A click on the coloured part
applies the colour it shows (neon yellow and red at first, then the last colour you picked, which Shale remembers in the vault, also after a restart) to the
selection at once. The small ▾ beside it opens a palette; a colour picked there is applied and becomes
the button's colour. The highlight palette has four neon colours (yellow, green, cyan, magenta),
"No highlight", and "Custom colour…" with a colour picker; "No highlight" and "Default colour" take the
colour off and keep the button's colour. The **font colour** palette does the same
with your own preset colours: edit them under "Font colours" in Settings → Editor → Editing (the
highlight presets are there too). A new colour on text that already has one replaces it.

With the keyboard: **Alt+Y** (highlight) and **Alt+F** (font colour) apply the button's current colour, like
a click on its coloured part; **Alt+Shift+Y** and **Alt+Shift+F** open the palette, like the ▾. While a
palette is open, the digit keys pick: **1** to **8** the swatches in order (each swatch shows its digit),
**0** "No highlight" / "Default colour". A pick works like a click on it and closes the palette; the digit
is not typed into the note. Hold Alt to see the keys on the buttons (`Y` on the coloured part, `⇧Y` on the ▾).

The colours are stored in the note as plain HTML, the way Obsidian's colour plugins write it, so
other editors and renderers show them too:

```
<mark style="background: #FFFF00;">highlighted</mark> and <span style="color: #E53E3E;">red text</span>
```

`==text==` stays the plain highlight. Shale also reads `background-color:`, short `#RGB` and
`#RRGGBBAA` colours, and single quotes, but always writes this form. A tag without its closing
tag, or inside inline code, is just text. Colours show in the editor (the tags dimmed; the
Markdown preview hides them), in the [[Reading view]], in table cells and in the [[PDF]] export.

# Escapes

A backslash before punctuation makes the character plain text, as in Markdown: `\*not italic\*`,
`\# not a tag`, `1\. not a list`, `\\` for a backslash. The reading view and the [[PDF]] show the
character without the backslash; the Markdown preview hides it. In code a backslash stays.

# Images from the web

An image written `![alt](https://example.org/pic.png)` alone on its line is not loaded by default,
so that a note cannot tell a server that you read it: a box says "Click to load the image from
example.org", and a click loads that one image. **Settings → Editor → Load images from the web**
loads every such image when the preview or the [[Reading view]] shows it. Shale fetches it with
the system's `curl` (no login is sent, a very large file is refused) into its own cache, "Pictures from the web", which
you find under Data usage; PNG, JPEG, WebP, GIF and BMP pictures work. An address on your own computer or in your
local network (`127.0.0.1`, `192.168.…`) is never fetched, and nor is one that a redirect leads to. In the reading view a click on
the picture opens its address in the browser. An image inside a line of text stays a link in the editor
and the reading view.

The exports ([[PDF]], LaTeX, [[Import#Export to Word|Word]], the site) have a box of their own, **Include
images from the web**, off by default and independent of that setting. Ticked, the export downloads every
image of the note through the same cache (inside a line too) and puts it in; an image that cannot be had
(offline, too large, refused) is printed as a link with its alt text, named in the export's warnings, and the
export still finishes. Not ticked, the images stay links. A book (a folder as one PDF, also through a LaTeX
template) has the same box and does the same for all its notes.

# Pasting files and pictures

Copy a file in your file manager, or a picture anywhere, and paste it with **Ctrl+V** (**Cmd+V** on macOS), with
**Paste** in the right-click menu, or with `p` in vim mode. Shale does not ask: the file is **copied** into the
[[Notes and links#The media folder|media folder]] and the link is put where you pasted. The original stays where it
is, also when the file manager said "cut".

- **In a note** any kind of file works. Pictures, PDFs, sound and video are shown (`![[…]]`), other files linked
  (`[[…]]`); several files go on one line each, and one undo takes them all back. With **Settings → Import → Files from
  outside the vault** on **Link where they are**, pictures, PDFs, sound and video are linked and not copied.
- **In a mail** the files are attached. **In a chat room** they are linked in the box and sent with the message
  ([[Chat]]). **In a post** pictures and videos join it ([[Feeds]]).
- The same file pasted twice is stored once; another file with the same name gets a number. Nothing is overwritten.
- At most 50 files at once. Folders, symbolic links and files on the network or a device are not copied, and a
  message names them. A file that has no path of its own (an attachment shown in another program) cannot be pasted:
  save it first.
- A big copy runs in the background (it is listed with the other running tasks and can be stopped). Go on writing: the
  link goes to the place of the paste. If that place changed, it goes to the cursor and a message says so. If you closed
  the note, the mail or the post meanwhile, the files stay in the media folder and a message names them.

## A pasted path asks

When you paste **text** that is the path or `file://` address of files that are there (several lines, one each),
Shale asks first, whatever the setting says: you may only want to link them.

- **Copy into the vault** (**C**): as for a pasted file.
- **Link where it is** (**L**): a link to the file where it is, nothing is copied. Offered for pictures, PDFs, sound
  and video, and for files that are in the vault already.
- **Paste as text** (**T**): the text goes in as it is.
- **Esc**: nothing is pasted and nothing changes.

Nothing is read or copied before you answer. This is only in a note; a mail, a post and a chat message take pasted
text as text. A path on another computer (`\\server\share\…`) is never looked at and pastes as text.

# Footnotes, underline, subscript and superscript

A footnote is a reference in the text and a definition anywhere in the note:

```
The claim[^1] is old, as H<sub>2</sub>O and x<sup>2</sup> are, and <u>this</u> matters.

[^1]: The source of the claim
    with a second line, indented by two spaces, four or a tab.
```

A reference `[^label]` (letters, digits, `-` and `_`) with a definition shows only its label, raised
and small, in the link colour; the brackets and the `^` are hidden by the Markdown preview. The
definition `[^label]: text` at the start of a line shows its label raised and its text a little
smaller; lines after it that start with two spaces or more, or a tab, belong to it. With the cursor in a line
you see its raw text, as with every other markup. A reference without a definition is shown as
written. In the [[Reading view]] a click on a reference scrolls to its definition, and a click on
the label of a definition scrolls back to the first reference. Links, `#tags` and formatting work
inside a definition. Footnotes in inline or fenced code are just text.

A footnote can also be written where it belongs, as in Obsidian: `The claim^[The source of the
claim] is old.` The text in the brackets is the footnote (brackets inside it must be balanced, it
stays on one line), and it is numbered together with the `[^1]` footnotes in the order they appear
in the note. The Markdown preview hides the brackets and shows the text raised and small; the
[[Reading view]] shows its number raised, and the text when you point at it. The [[PDF]] export,
the LaTeX export, the site and the Word export write it as a real footnote.

`<u>…</u>` underlines, `<sub>…</sub>` lowers and `<sup>…</sup>` raises its text, both at about 70% of
the size. They follow the rules of the colour tags above: any letter case, they nest with `<mark>`,
`<span>` and each other, and a tag without its partner or inside inline code is plain text. The tags
are hidden by the Markdown preview. In a table cell, `<br>` (also `<br/>` and `<br />`) starts a new
line in the cell, where the table is drawn as a grid; the cell editor keeps the tag as you wrote it.

`<img src="pic.png" alt="text" width="300">` shows the picture like `![[pic.png|text|300]]` does (an address on the web stays text for now); the [[Import#Export to Word|Word export]] writes it as a picture too. `<iframe src="https://…"></iframe>` shows no web content; it is a link to the address. `<kbd>Ctrl</kbd>` is a key: it is drawn as code in the preview, the [[Reading view]] and the PDF.

`<details>` is a block you can fold:

```
<details>
<summary>The title</summary>

Any Markdown, also a list or another block.
</details>
```

The [[Reading view]] shows the bold title with a chevron; click it to show or hide the body (`<details open>` starts open; the click is not written into the note). The editor preview hides the tags and makes the title bold. The exports (PDF, LaTeX, Word, the site) print the block open, with the title as a bold line. The tags must stand on lines of their own, as above; `</details>` alone on its line, or the block stays text.

All of this also shows in the heading titles of the outline, in table cells, and in the [[PDF]]
export, where a footnote reference links to its definition. Word notes imported with pandoc use
exactly these forms (see [[Import]]).

# Math

A formula between dollar signs is set in the text, `$E = mc^2$`, and two dollar signs make a display formula, centred in a row of its own:

```
The roots of a quadratic are $x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}$.

$$
\sum_{k=1}^{n} k^2 = \frac{n(n+1)(2n+1)}{6}
$$
```

![[math-editor.webp]]

The opening `$` is not followed by a space, the closing one is not preceded by a space and not followed by a digit, and both are on one line, so `costs $5 and $10` is no formula; `\$` is a plain dollar sign. A display formula is `$$…$$` on one line, or `$$` on lines of their own around one or more lines, or a ```` ```math ```` block. Nothing in code or in the front matter is a formula.

Shale typesets formulas itself, with the bundled font STIX Two Math (SIL Open Font License, its licence is beside it in the program's sources) and no TeX installed. It knows letters in math italic, digits and operators upright, `{}` groups, `^` and `_` (also both, and nested), `\frac`, `\dfrac`, `\tfrac`, `\binom`, `\sqrt` and `\sqrt[n]`, Greek letters, the usual relations, binary operators, arrows and symbols, big operators with limits (`\sum`, `\prod`, `\int`, `\iint`, `\oint`, `\lim`; the limits stand below and above in display style and beside the symbol in the text; `\limits` and `\nolimits` change that), function names (`\sin`, `\log`, `\max`, `\operatorname{…}`), `\left…\right` delimiters that grow with their content, accents (`\hat`, `\bar`, `\vec`, `\dot`, `\tilde`, `\overline`, `\underline`), `\text{…}`, `\mathrm`, `\mathbf`, `\mathit`, `\mathbb`, `\mathcal`, the spaces `\,` `\:` `\;` `\quad` `\qquad` `\!`, and the environments `matrix`, `pmatrix`, `bmatrix`, `vmatrix`, `cases` and `aligned` (rows `\\`, columns `&`). The environments `align`, `align*`, `gather`, `equation`, `split` and `multline` are drawn like `aligned` (without equation numbers), `\nonumber` and `\notag` are accepted and draw nothing, and `\tag{1}` puts `(1)` at the end of the formula.

With the Markdown preview on, a formula takes the place of its TeX; the line with the cursor shows the TeX, as with every other markup (the TeX stays in the note, so the cursor, selection and search work on it). The same formulas are drawn in the [[Reading view]], in table cells, in the headings of the outline and in the [[PDF]] export. A formula Shale cannot typeset (an unknown command, braces that do not match, `\left` without `\right`, more than 64 levels of nesting or more than 10 000 characters) stays as its TeX in the code style, and the reason shows when you point at it. Word files imported with pandoc bring their formulas as `$…$` and `$$…$$` (see [[Import]]).

## A formula as an SVG file

(The [[Formulas and the formula builder]] note shows how to make and change one with the formula builder.)

A formula can also be a **formula SVG**: a picture file in the vault that other programs (a slide, a web page, a drawing program) show as a picture and that holds its TeX inside, so Shale can read it again. It is embedded like a picture, `![[261125_Thesis formula 1.svg]]`, and its file lives in the media folder, named after the note it was made in and a number (`z_media/2026/11/261125_Thesis formula 1.svg`; a long note name is cut, the ` formula 1.svg` never). Shale does not draw the picture: the preview, the [[Reading view]], table cells and the outline typeset the TeX stored in the file, as for `$…$`, in the colour of the theme and sharp at any size. An embed in a line of text sits on the line's baseline; an embed alone on its line is a display formula, centred. The line with the cursor shows the embed as text, as it does for every embed. When the file changes (another program, a sync tool, Shale itself) the formula is shown as the file now says. An SVG that holds no formula of Shale's (a picture from elsewhere, or a formula that Shale cannot typeset) is nothing special to Shale: it stays the link it was. Exports use the TeX and not the picture: the [[PDF]] draws it as vector glyphs, the LaTeX export writes it as math, the Word export hands it to pandoc as math (Word math, which you can edit in Word) and the published site copies the picture and sets it on the baseline of the line.

# The bibliography of a thesis

For a thesis or a paper, a note can name a **bibliography**: a BibLaTeX or BibTeX `.bib` file in the vault, as
Zotero (with Better BibTeX), JabRef or Citavi export it. The editor and the reading view work with it; the exports
follow in the next parts of thesis writing. A complete small thesis in this guide, with a walk-through of the features
and of the exports, is in [[Writing a thesis]].

- **Which file.** The property `bibliography:` of the note (a path in the vault, a file name or `[[refs.bib]]`; a list
  names several), or, for a note without it, the **Bibliography file** of Settings → Vault ([[Settings reference]]).
  A thesis of several notes is a folder (a book, see [[PDF]]): the notes of the folder are its chapters, and the
  properties of the folder's note (`bibliography:`, `citation-style:`, `float-numbering:`, `language:`, `figure-caption:`
  and `table-caption:`) are the thesis's, for every chapter.
- **What Shale reads.** The file is read in the background ([[Background work]]) into an index of the keys with their
  authors, year, title and type, and read again when the file changes. An entry that cannot be read is skipped and
  counted; a file that is missing or holds no entry means no bibliography, and Settings says why.
- **What Settings shows.** Under the field: what the file holds ("refs.bib: 231 entries, 2 skipped as bad"), and for
  the note you have open, the file it uses and which keys it cites that the file does not have.
- **How a citation is written.** In Pandoc's way: `[@key]`, `[@key, p. 12]`, `[see @key, p. 12]`, `[@a; @b]`,
  `[-@key]`, and `@key` in the text when the author is the subject (a bare `@key` counts only when the bibliography
  has the key, so `@todo` and `@name@host.social` stay plain text). Nothing in code, math, links, addresses or mails
  is read as a citation.
- **Labels and references.** A figure, a table, an equation or a section gets a label, and is referred to by it:
  `![[plot.png|Results of run 2]]{#fig:results}` (the alias is the caption), a line `: Caption {#tbl:runs}` right
  below a table, `$$ E = mc^2 $$ {#eq:energy}`, and `## Method {#sec:method}`. `@fig:results` then reads "Figure 3"
  (or "Abbildung 3": the property `language:` of the note says `de` or `en`), `@eq:energy` "Equation (2.1)", and
  `[-@fig:results]` the number alone. The numbers are worked out, never written into the file: they run through the
  note, or start again in each chapter of a book (`float-numbering: continuous` or `chapter`). A table's caption
  stands above it and a figure's below it, unless `table-caption:` or `figure-caption:` says `above` or `below`.
- **Front matter and appendix.** The property `thesis-part:` (`abstract`, `declaration`, `preface` or `appendix`) of a note of a
  book makes it front matter, with roman page numbers before chapter 1, or an appendix chapter lettered A, B, …
  ([[PDF]]); in a single note a heading takes the class after it: `# Abstract {.abstract}`, `# Declaration {.declaration}`,
  `# Appendix {.appendix}`. Both exports (the built-in PDF and the LaTeX export) write them.
- **Finding a key while you type.** After `[@`, `; @` or `@` the editor lists the keys that match, each with its
  authors, year and title; a word of the author or the title finds a key too. ↑ ↓ choose, Enter or Tab pick, Esc
  closes it. After `@fig:`, `@tbl:`, `@eq:` or `@sec:` it lists the labels of the document with their number and
  caption. Without a bibliography the list says so and links to Settings.
- **Peek and marks.** Hold the pointer on a key to see its entry (authors, year, title, venue), or on a reference to see
  its number and caption; Ctrl+click keeps the peek open until Esc. A key the bibliography does not have, a reference
  to a label that does not exist and a label that is used twice are drawn red, like a link to a note that is not
  there, and say why when the pointer rests on them.
![[thesis-editor.webp]]

- **The reading view** draws the thesis as it is exported: a citation as the style writes it (`(Knuth 1984, 12)`,
  `[3]`; the property `citation-style:` is `numeric`, `authoryear` (the default), `alphabetic`, `ieee` or `apa`), a
  reference as its word and number, the labels hidden, a numbered caption with each figure and table, an equation's
  number at the right margin, and the list of references at the end of the note, or where a line of its own,
  `<!-- shale: bibliography -->`, puts it. In a book the list belongs to the book, so a chapter shows it only at that
  marker.

![[thesis-reading.webp]]

- **Abbreviations and a glossary.** Two fenced blocks, anywhere in the note or the book (usually one note of their
  own), define them: in ```` ```abbreviations ```` a line is `key: short | long` (`ml: ML | Machine Learning`), in
  ```` ```glossary ```` it is `key: name | description`. `@abbr:ml` writes the long form with the short one in
  brackets at its first use ("Machine Learning (ML)") and the short form after that, `[-@abbr:ml]` is always the short
  form, and `@gls:entropy` is the term's name. The editor draws a key a block defines like a link (hold the pointer on
  it to see the long form or the description) and one it does not define red. The blocks themselves are not shown in
  the reading view or in an export. `<!-- shale: list-of-abbreviations -->` and `<!-- shale: list-of-glossary -->` on a
  line of their own print the lists where they stand: every entry of the blocks, sorted by name, under the heading of
  the note's language ("Abkürzungsverzeichnis", "Glossar"); in a book all chapters share one list.

- **The exports.** The built-in [[PDF]] export and the site ([[Publishing a vault]]) write the same without TeX: the
  citations as the style formats them (in the PDF and on the site a click on one goes to its entry), figures, tables
  and equations with their numbers and captions (a table's caption above and a figure's below unless
  `table-caption:` and `figure-caption:` say otherwise; a table's caption is its `: Caption {#tbl:x}` line, a figure's
  its alias), references as links to the place ("Figure 3"), and the bibliography at the end or at
  `<!-- shale: bibliography -->`. In the export dialog of a note, the boxes **List of figures** and **List of tables** (off by default) print the lists after the contents (the LaTeX dialog has two more, **List of abbreviations** and **Glossary**), and **Citation style** chooses the style for this export instead of the note's `citation-style:`; a marker line puts its list where it stands and the box then adds no second one. Two more lines of their own, `<!-- shale: list-of-figures -->` and
  `<!-- shale: list-of-tables -->`, print the lists of figures and tables with their captions (the PDF with the pages)
  where they stand; a list with nothing in it prints nothing. A key the bibliography lacks, a reference to a label
  nobody has, a label used twice and citations without a bibliography are warnings of the export, and what does not
  resolve is printed as written. The [[Import#Export to Word]] of a note takes the same syntax: pandoc formats the
  citations (`--citeproc`, with the same style as the PDF), Shale writes the numbers, captions and references. A book of several notes is exported as one document in a later phase.

# The thesis bar

![[thesis-bar.webp]]

A second row of buttons under the [[#Formatting toolbar]] for the syntax above. It is **off by default** and takes no room
until it is on; no button of the formatting toolbar moves. It is shown when

- the setting **Show thesis toolbar** (Settings → Editor → Editing, `thesis_toolbar`) is on, for every note,
- the note has `bibliography:`, `thesis-part:`, `float-numbering:` or `latex-template:` in its properties (in a book:
  the folder's note has one), or
- you switched it on for this tab: the entry **Thesis tools** of the note's ⋯ menu, or the action `note.thesis_bar`.
  That is not saved.

With **Show formatting toolbar** off it is hidden too, as in the reading view. Its buttons are as big as the toolbar's
(**Toolbar button size**) and work on the note, one undo step each, with the keyboard staying in the text:

- **`[@]` Insert citation** opens a list of the keys of the bibliography (author, year, title; type to filter, ↑ ↓ and
  Enter) and writes `[@key]` at the cursor, or adds `; @key` inside a group the cursor is in. A selection like `p. 12`
  is written after the key. Without a bibliography it says so and opens Settings.
- **`@¶` Insert reference** lists the labels of the note (of the whole book in a book) with their word, number and
  caption and writes `@fig:results`; the box **Number only** writes `[-@fig:results]`.
- **`{#}` Label** is on when the cursor is on a figure (an embed on a line of its own), a table, a `$$` equation or a
  heading that has no label yet. It asks for an id (suggested from the caption or the heading, and refused when the
  document has it) and writes `{#fig:id}`, `: Caption {#tbl:id}`, `{#eq:id}` or `{#sec:id}` where they belong.
- **Insert** puts a marker line (`<!-- shale: bibliography -->`, `list-of-figures`, `list-of-tables`,
  `list-of-abbreviations`, `list-of-glossary`; one of each, a marker the note has is greyed out) or a block
  **Abbreviations** or **Glossary** with an example line after the cursor's line. A block that is there already is
  jumped to.
- **Part** marks the note as an abstract, a declaration, a preface, an appendix or a chapter: in a note of a book it
  sets `thesis-part:` (Chapter takes it off), in a single note the class `{.abstract}` and the like on the heading the
  cursor is on.
- **Captions** sets `table-caption:` and `figure-caption:` of the note to above, below, or the default (the property
  is taken out). In a chapter of a book it changes the folder's top note, whose properties count for every chapter; the
  menu says which note that is.
- **Σ Formula…** opens the **Formula builder** on the formula at the cursor, on the embed of a formula SVG there, or on
  a new one. A table cell you edit in the grid takes it too, and then it works on the cell; the other buttons are
  greyed out in a cell. The builder has a TeX field with a live preview, symbol palettes, structure buttons and two
  inserts, as LaTeX (`$…$`) or as a formula SVG; see [[Formulas and the formula builder]].

**Without the mouse:** **Alt+Shift+T** (Insert), **Alt+Shift+P** (Part) and **Alt+Shift+C** (Captions) open the menu
with the keyboard in it: arrows move, typing narrows, Enter inserts, Esc closes and leaves the note as it was. A grey
entry says why, and in Captions the choice in effect is ticked. They work while the bar is not shown too (the list is
then at the cursor); Part only where a part can be set, none of them in a table cell. **Alt+Shift+B** (citation),
**Alt+Shift+R** (reference), **Alt+Shift+N** (label) and **Alt+Shift+E** (formula) press the other buttons while the
bar is shown. All are definable actions in Settings → Keybindings (see [[Keyboard shortcuts]]), have no default key on
macOS, show as a badge at the button while Alt is held, and are named by the button's hover text.

# Code

Code is coloured: write the language after the opening fence, as in ```` ```js ````
or ```` ```rust ```` (also `python`, `sh`, `json`, `yaml`, `typescript`, `tsx`, `toml` and about 140 more; the usual short names such as `rs`,
`py` and `yml` work too), and keywords, strings, numbers, comments, functions and types get their
own colours, in the editor, in the reading view and in the [[PDF]] export. A block with no language, or one Shale does
not know, stays plain. Inline code (`console.log("hi")`) has no language, so only its strings,
numbers and called names are coloured.

# Markdown preview

![[editor-preview.webp]]

![[preview-toggle.webm]]

Turn it on with Settings → Editor, or the eye icon in the top right of the
editor (off by default). Every line is drawn rendered: headings at their size, bold, italic,
strike and code without their markers, links as just their text. Only the line the cursor is in
shows the raw markdown; with "Raw lines around the cursor" that many lines before and after do
too (or all the lines of a selection). The note stays editable: links still open with a click
and task boxes still tick.

A task (`- [ ] text` or `- [x] text`, also numbered and indented) away from the cursor is drawn with a
real checkbox instead of its `- [ ]`, ticked for a done task; click the box to tick or untick it
(the cursor stays where it was; the line with the cursor shows the `[ ]` as written).

A list item (`- `, `* ` or `+ `, at any indent) away from the cursor is drawn with a dot instead of its
dash or star: filled on the first level, hollow on the next (each four spaces of indent is a level),
filled again on the third, and so on. Numbered items keep their numbers, a task keeps its box, and
the line with the cursor shows the marker as written.

A table (`| a | b |` rows with a `|---|---|` line below the header) away from the cursor is drawn as
a real grid: borders, a bold header row, columns aligned as `:---`, `:---:` or `---:` say, code,
bold and links inside the cells, and long text wrapping inside its own column.

Click a cell to edit it right in the grid: the cell shows its own markdown in a small box, and
what you type goes into the note at once (a `|` you type is written as `\|`). **Tab** and
**Shift+Tab** go to the next and previous cell, **Enter** and **Shift+Enter** to the cell below
and above, **Esc** (or a click elsewhere) leaves. The arrow keys move inside the cell's text
and, at its edge, on to the next cell: **→** at the end of the text goes to the next cell (from
the last column to the next row), **←** at its start to the previous one, **↑** on the first line
of the text to the cell above and **↓** on its last line to the cell below. Everything from the click to leaving is one
step you can undo. Moving the cursor into the table with the keyboard still shows its raw rows.

While a cell is edited, the [[#Formatting toolbar]] works on the cell: bold, italic, strikethrough,
highlight, code, links, colours and "Clear formatting" format the selected text in the cell (or
put the markers in at the cursor), and the change is part of the cell's undo step. The buttons
for headings, lists, tasks, quotes, code blocks, rules, tables and embeds are greyed out then,
because they make no sense inside a cell.

**Shift+arrow keys** select several cells: from the cell you edit, Shift+→ and then Shift+↑ select
a block of 2 by 2 cells (it can span rows and columns, and shrinks again with the opposite arrow).
Inside a cell's text the Shift+arrow keys select text first; at the edge of the text they go on to
the cells. All selected cells are highlighted. A toolbar button (bold, italic, …) formats every
selected cell, **Delete** or **Backspace** clears all of them, and both are part of the editing's
one undo step. Typing ends the selection: the text goes into the top left cell of the block. A
plain arrow key (it moves one cell on from the cell you started in) or **Esc** (it keeps that cell
edited) ends the selection too.

![[table-cell-edit.webp]]

![[table-cell-block.webp]]

The clip selects a block with Shift+→ and Shift+↓, makes it bold with the toolbar and clears it
with Backspace:

![[table-cell-block.webm]]

If you prefer the raw markdown, turn off "Edit table cells in the grid" in Settings → Editor: a click on a table then shows its raw rows to edit. A single table can be switched
either way by the small button above the top right corner of its grid (**md**: edit this table
as raw markdown; the grid icon: edit its cells in the grid).

Drag a border between two columns to make the left one wider or narrower, the border under a
row to make it taller, and the right edge, the bottom edge or the bottom right corner to resize
the whole table. Double-click a column border to give all columns the same width (sharing the
table's current width), or a row border to give all rows the same height.

Without the mouse: press the menu key on a cell (in the cell you are typing in, or with the cursor on a cell of the
table's text). The menu has **Column wider**, **Column narrower**, **Row taller**, **Row lower** and **Equal sizes**,
and the entries of the formula in the cell when it has one.

The switch and the sizes are kept in the note, in a comment line right above the table, e.g.
`<!-- shale-table edit=raw cols=160,90 rows=30,30,44 -->`. It is hidden with the grid, in the
reading view and in the PDF (which uses the sizes); other apps such as Obsidian ignore HTML comments.

While the pointer is over the grid, small buttons appear: a **+** right of the header adds a
column at the end, a **+** bar under the table adds a row at the end, and for the row and the
column under the pointer a **+** adds one after it and a **×** deletes it (the header row, the
last row and the last column stay). Each click changes only the table's lines, as one step you
can undo, and the table stays a grid.

![[table-grid.webp]]

# Sound players

![[sound-player.webp]]

A sound embedded with `![[song.mp3]]` shows a player in the editor, the markdown preview and the
reading view; videos work the same way. All about them is in [[Sounds and videos]].

# Resizing pictures and videos

Move the mouse over a picture or a video in the editor: its edges and corners
become handles, and a drag changes the size (the proportions stay). The width is written into
the link when you let go: `![[photo.png|300]]` (points; this is also what Obsidian writes), and
the reading view shows the embed at that width. A link with both, `![[photo.png|300x200]]`, draws the picture exactly that size, as Obsidian does (a drag writes a width only). A PDF embed takes `![[paper.pdf#page=3]]` (that page alone: only that page is drawn, not the ones before it). A PDF in a note draws at most two documents at a time (the others wait), keeps at most 256 MB of pages and spends at most a minute on one document; a PDF that goes over says how many pages are not shown, and opening it in your PDF viewer shows them all and `#height=400` (at most that high), also together as `#page=3&height=400`. Two round buttons sit in the corner of the
picture, looking like the play button of the sound player: **100%** sets the natural size, and the
fullscreen button shows the picture (or the video, with its controls) over the whole window; Esc,
the cross or a click beside it closes it.

Without the mouse: put the cursor on the line of the picture or video and run
**Picture at the cursor: wider** or **Picture at the cursor: narrower** from the command palette
(50 points a step; neither has a key of its own, you can give them one in the settings).

**Small icons stay in the line.** A picture with text around it on its line and a small size in its link (`an icon ![[icon.png|18]] here`, `![[icon.png|alt|18]]`, `![[icon.png|18x18]]` or Obsidian's Markdown form `![alt|18](icon.png)`; small is a height of at most one and a half lines, of the heading's lines on a heading) is drawn inside the line at that size, in the editor and in the [[Reading view]], and the text goes on around it. It has no handles or buttons and no caption; the link text comes back while the cursor is in it. A picture alone on its line, or with a larger size, is a block as before. The web clipper writes the icons of a page this way. The PDF and LaTeX exports draw such an icon at its size too.

![[inline-icons-editor.webp]]

![[image-resize.webp]]

![[image-resize.webm]]

Videos resize the same way (the controls stay below the picture; **100%** is the video's own size, and fullscreen keeps the controls):

![[video-resize.webm]]

# Vim-style editing

Settings → Vim (listed under Editor), off by default. Notes open in normal mode. The cursor in normal mode is a block
unless you choose another shape ("Cursor in normal mode"); typing uses "Cursor while typing" (Settings → Editor).
When you press Esc to leave insert mode, the cursor stays on the character right after where you stopped
typing; "Esc from insert mode" can make it step back one character like Vim does.

| Keys | What it does |
|---|---|
| h j k l, w b e, W B E, 0 ^ $, gg G | move |
| Home, End, Ctrl+Home, Ctrl+End | to the start and end of the line (like `0` and `$`) and to the first and last character of the note; also after `d`, `c`, `y` and in visual mode |
| a number first: `3j`, `5w`, `3x`, `2p`, `5G` | repeat the motion or command; `5G` and `5gg` go to line 5; the status bar shows the keys typed so far (`2d3`) |
| `:12` | jump to line 12 |
| `/text`, n, N | search and go on |
| i a I A o O | start typing; Esc stops |
| x | delete a character |
| v, V | select with the same motions; d cuts, c cuts and types, y copies, p pastes |
| d, c, y with a motion | `dw` `d$` `dG` `d2j` `c2w` `y3w`: delete, change (delete and type) or copy what the motion covers; the text goes onto the clipboard; `cw` changes up to the end of the word; one operator is one undo step |
| dd, cc, yy, D, C, Y | the same for whole lines (`3dd`), or to the end of the line (`D`, `C`) |
| `iw` `aw`, `i"` `a"`, `i(` `a(` ... after d, c or y (or in visual mode) | text objects: the word (`aw` with its blanks), the text in quotes `"` `'` or backtick on the line, the text in brackets `(` `[` `{` `<` (nesting counted, across lines; `b` is `(` and `B` is `{`): `ciw`, `di"`, `ci(`, `da[`; nothing changes when there is none |
| Ctrl+O, Ctrl+I | back and forward in the jump list: `gg`, `G`, `:12`, `/`, `n` and `N` leave the place they came from (100 per note, one per line); in insert mode Ctrl+O is the quick switcher |
| u, Ctrl+R | undo, redo: up to 200 steps per note, an insert session is one step; kept in the vault for 30 days, so it works after a restart ([[Data usage and caches]]) |
| gt | follow the link under the cursor like a click (a note link or a web address) |
| za, zc, zo, zM, zR | toggle, fold, unfold, fold all, unfold all (see Folding above) |
| Shift+K | preview the link under the cursor (see below) |

**Link preview.** With the cursor on a link, **Shift+K** shows a floating window (640 x 480 points at first) below
the cursor, like neovim's hover. A note link shows the note as the reading view draws it, from the
heading when the link has one (`[[Note#Heading]]`); a note that does not exist yet says so; a picture
is shown; a web link shows the page's title, its description and the start of its text. The page is
loaded in the background (only `https://`, at most 30 seconds and 1.5 MB, remembered for this
session), so the window never waits: it says "Loading …" first, and says why when the page could not be
read. The editor keeps the keyboard: moving the cursor, typing or **Esc** closes the preview. Press
**Shift+K** again and the keyboard moves into the preview: **j / k** or **↓ / ↑** scroll,
**Ctrl+D / Ctrl+U** or **PageDown / PageUp** scroll a page, **Enter** opens the link exactly as `gt`
does (for a missing note Shale asks where to make it), **Ctrl+Enter** opens it in a new pane to the right of this
one (see [[Tabs]]; a web link opens in the browser as with Enter), and **Esc** closes the preview and gives the keyboard back to the
editor, with the cursor where it was and the text unchanged. **Esc** always closes one layer, the
innermost: a picture shown fullscreen in front of a preview or a peek closes first, the next Esc closes
the preview or the peek. Off a link, Shift+K only says so in the
status bar. The key is one of the definable ones (Settings → Keybindings → Vim-style editing, normal
mode): you can give it, for example, **Space P**.

**Preview on hover.** Rest the mouse pointer on a link to a note for a second and the same preview opens
below the link, in a note, in the [[Reading view]] and on the mark of a link in a drawing. The preview closes by itself when the
pointer has left both the link and the preview for a moment, on **Esc** or on a click elsewhere; a click
inside it, or **Shift+K** (in the editor), makes it stay like one opened by the keyboard. Links to a note that does not
exist show no hover preview, nor do web links, except one with a card (below). Settings → Editor → "Preview a link on
hover" sets the time in milliseconds; 0 turns it off.

**The command.** **Preview the link at the cursor** (in the command palette; it has no key of its own until you
give it one) opens the same preview with or without the vim-style keys.

**Cards of add-ons.** An add-on that declares a link source knows the pages of its server. A web link to one of them
(below the address of one of the add-on's accounts) shows a card in the preview: what the thing is, its state, some
fields and tags. It opens when the pointer rests on the link, with **Shift+K** or with the command; **Enter** opens
the browser. Shale asks the add-on only then, and keeps the cards in memory only: a card older than five minutes is
shown with its time while it is asked again. When there is no card, the preview says why.

The preview's size can be changed: drag one of its four edges or four corners (the mouse pointer
turns into a resize arrow). The preview stays open while you drag, and the editor's cursor stays where
it is. The size is a setting that every preview uses and that is still there after a restart:
Settings → Vim → "Link preview size" shows it as two numbers (width and height in points;
at least 240 x 160, and never bigger than the window) with a **Reset size** button, see [[Settings reference]].

The status bar shows NORMAL, INSERT, VISUAL or V-LINE, and after it the keys of a command that is not finished yet
(`NORMAL  2d3`). The vim keys themselves cannot be
rebound, except the jump keys Ctrl+O and Ctrl+I (Settings → Keybindings → Vim-style editing, normal mode). In normal mode **Space Tab** goes back to the view this tab showed just before, and
again to return. **Space f f** and **Space f g** open the pickers of [[Search and pickers]] (in every view, not only here).

# Find in the note

(The [[Find and replace in a note]] note has all of it, with replace.)

**Ctrl+F** (macOS: Cmd+F) opens the find bar between the toolbar and the text of the note. If one line of text is selected,
it becomes the text to find. Every match is shaded behind the text, the current one stronger and with an outline, and the bar
says "3 of 12" (or "No matches"). **Enter** or **F3** (macOS: Cmd+G) goes to the next match, **Shift+Enter** or **Shift+F3**
(Cmd+Shift+G) to the previous one; after the last match the first comes again. Three buttons next to the field switch **Match case**,
**Whole word** and **Regular expression** (the pattern of the Rust `regex` crate; an invalid one is named in the bar and
nothing is shaded). The options are shared by all notes and last until Shale closes. A match inside a fold opens the fold.
**Esc** closes the bar and leaves the cursor on the current match (with vim-style editing, in normal mode on its first character);
**F3** with the bar closed opens it again and goes to the next match. Each pane has a bar of its own. In vim-style editing,
`/`, `n` and `N` search the same way, ignoring case, but keep their own last search and show no shading (see Vim-style editing above).

# Keyboard only

![[keybindings.webp]]

Ctrl+0 puts the keyboard in the left sidebar and Ctrl+1 to Ctrl+9 in the first to ninth pane (with Vim-style editing
Space w h / Space w l move it one place to the left / right). Ctrl+Shift+E opens
the file list with the open note selected: j / k go from file to file, Shift+J / Shift+K from
folder to folder, l goes into a folder and h out of it, Space opens or closes a folder, Enter opens a file. All of this can be
changed in Settings → Keybindings, see [[Keyboard shortcuts]].

# Text size and width

"Readable line length" is in Settings → Appearance. The font and size of the raw markdown text and
of the rendered text (the preview and the reading view) are two settings of their own in
Settings → Fonts, see [[Fonts]] and [[Settings reference]].

# Long notes

A note of any length is edited the same way, and a note of tens of thousands of lines answers a key as fast as a short one. The text
box does not hold the whole note: it holds the part you are looking at and about a screen of the note above and below it (whole
paragraphs and blocks, never a cut one), and the room of the rest is left empty, as high as it is. The note itself is always whole, in
memory and on disk; saving, search, the backlinks, the counts in the status bar and the exports read all of it.

What you may notice:

- **The scroll bar settles.** When a note opens, Shale lays out every block of it once in the background, the ones nearest to the
  view first, so that the scroll bar gets its true length. Until then the thumb may move a little as the estimate of a block that was not
  seen yet is replaced by its real height; the text in view does not move when that happens.
- **A jump takes a moment longer in a very long note.** A link to a heading, a hit of the search, `G` in vim-style editing, Ctrl+Home
  and Ctrl+End scroll to where the place is expected and then to where it is, with at most one small correction.
- **A cursor far from the view stays where it is.** Scrolling away with the mouse wheel does not move the cursor. The next key you
  type, a paste or a cursor key takes the view back to the cursor first (one frame later) and then does what it says. Keys that do
  nothing to the cursor (Ctrl+S, Ctrl+F, a copy with nothing selected) leave the view where it is.
- **Select all and a very large selection cost no more than a key.** The selection is the note's, not the text box's: it does not
  make the part in the text box larger. Select all takes the view to the end of the note, as in a short note. What you copy, cut,
  type over, paste over, replace with Enter, delete with Backspace or Delete, or indent with Tab is the whole selection, also where it
  is far outside the view; the text in view is shown as selected. It is one step of Ctrl+Z. Dragging a selection with the mouse keeps
  the place where you pressed however far you scroll; a drag that started with a double or triple click goes on by characters (not by
  words or lines) once the view has moved a long way.
- **A burst of keys is done in order.** A key that goes to the end of the note (Ctrl+End, Ctrl+Home, Ctrl+A; on a Mac Cmd+Down, Cmd+Up, Cmd+A) takes effect between the
  keys you typed before and after it; a very long burst (hundreds of cursor keys held down after the program stalled) is done over a few
  frames.
- **A screen reader reads the part in the text box**, not the whole note (a tree of the whole note for screen readers is planned, #914).

# A note that cannot be read

Shale never replaces a file it could not read. A note whose bytes are not text, and a note that makes Shale itself fail while it reads it
(an error in Shale, not in your note), are both opened as **a note that cannot be read**: it stays in the file list, it opens read-only with
the reason ("Shale had an error while reading it"), and Shale does not change the file. No save, rename of a note it links to, checkbox,
property change or link fix touches it, and no sync or push treats it as deleted (a push to a wiki waits and names the note). A toast
names it once: “Plan” could not be read because of an error in Shale. Its file is unchanged. Several at once are one toast with the count.
When you change the file with another program, or fix it in a text editor, Shale reads it again and it is a normal note. Shale writes a report of the error in its folder of
crash reports; please send it so that the error can be fixed.

If the text you **type** makes the reading fail, nothing you typed is lost: the note stays open and editable, and it is saved as usual. Until
the text reads again, search and the link lists do not see it.

#userguide #editor
