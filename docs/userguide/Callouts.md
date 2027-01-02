---
title: Callouts
language: en
created: 2026-11-26T20:18:42+01:00
---
A **callout** is a highlighted box in a note, as in Obsidian: a quote whose first line says what kind of box it is. Back to [[Start here]]; the editor is in [[Editor]], the rendered note in [[Reading view]]. This note is itself the demo: what you see below is written with the lines shown further down.

> [!note] A callout is a quote with a marker
> It has a coloured bar, an icon, a title and a body. The body is ordinary Markdown: **bold**, [[Start here|links]], lists and more.

> [!tip] Foldable
> A callout with a fold mark has a chevron at the right of its title in the reading view. Click the title to close it.

> [!question]- Is this one open? (it starts folded)
> No: the `-` after the marker made it start closed. Click the title to open it. This changes the file, see [[#Folding changes the file]].

> [!warning]+ This one starts open
> The `+` makes a callout start open; a click folds it.

# The syntax

```markdown
> [!type] Title
> The body, on the lines that follow, each starting with `>`.

> [!tip]- Starts folded
> A `-` after the marker starts folded, a `+` starts open.

> [!info] A title and nothing else

> [!note]
> No title: the title is the name of the type.

> [!example] A callout in a callout
> > [!todo] The inner one
> > Add one more `>` for each level.
```

- The type is not case-sensitive: `[!NOTE]` and `[!note]` are the same. An alias gives the type it belongs to (the list below). **A type Shale does not know is drawn as a note**; the word stays as you wrote it in the file.
- The **title** is the rest of the first line. A callout may have a title and no body at all.
- The **body** is every following line that starts with `>`; the callout ends at the first line that does not. A marker after other lines of a quote is plain text, and a marker in a code block or in the properties at the top of the note is no callout.
- Callouts nest: a quote inside the body that starts with `[!type]` is a callout in a box of its own, to any depth.

> [!example] Nested callouts
> The outer box holds a list, a link and another callout:
>
> - [[Editor]]
> - [[Reading view]]
>
> > [!todo] The inner callout
> > It has its own bar, its own icon and its own body.

Because the file stays plain Markdown, Obsidian and GitHub show the same boxes.

# The 13 types

Each type has a colour and an icon of its own. A callout with no title shows the name of the type, written in the language of the note (the `language:` property of its front matter): in German "Hinweis", "Zusammenfassung", "Info", "Aufgabe", "Tipp", "Erfolg", "Frage", "Warnung", "Fehlschlag", "Gefahr", "Fehler", "Beispiel" and "Zitat"; a note in any other language shows the English names, which are the ones below. The boxes below have no title, so they show those names.

> [!note]
> Aliases: none.

> [!abstract]
> Aliases: `summary`, `tldr`.

> [!info]
> Aliases: none.

> [!todo]
> Aliases: none.

> [!tip]
> Aliases: `hint`, `important`.

> [!success]
> Aliases: `check`, `done`.

> [!question]
> Aliases: `help`, `faq`.

> [!warning]
> Aliases: `caution`, `attention`.

> [!failure]
> Aliases: `fail`, `missing`.

> [!danger]
> Aliases: `error`.

> [!bug]
> Aliases: none.

> [!example]
> Aliases: none.

> [!quote]
> Aliases: `cite`.

Zammad tickets use four more words, `zammad-in`, `zammad-out`, `zammad-internal` and `zammad-system` ([[Zammad]]); they are drawn as info, success, warning and quote.

`[!carousel]` is a type of its own, for a row of pictures with buttons to step through them (see [[Reading view]]); one with no picture line is a note.

# Writing in a callout

**Enter** starts the next line with the same `>` marks, so you write a long callout or quote without typing them. A list or to-do in it goes on as anywhere else (next number, open box), and Enter on an empty item ends the list while the quote goes on. **Enter on a line with only the marks** takes off one level, so two Enters at the end leave the callout (in a nested one, one level at a time). **Shift+Enter** is a plain new line. In vim-style editing, **o** and **O** keep the marks too.

# Inserting a callout

You do not have to type the marker. **Insert** → **Callout** in the formatting toolbar (see [[Editor]]) opens a menu of the 13 types, each with its icon and colour. Pick one:

- With **nothing selected**, `> [!type] ` is written as a block of its own (a blank line before and after it, so it never joins the paragraph around it), and the cursor stands after `] `, ready for the title.
- With **text selected**, the lines of the selection become the callout's body: each gets a `> ` in front (a line that is a quote already goes one level deeper), and the head `> [!type] ` is put above them. The cursor goes to the end of the body.

Either way it is one undo step. The entry is off in a table cell (the tooltip says so). It has no key until you bind `note.callout` ("Note: Callout button") in Settings → Keybindings; that key opens the menu. You can still type `[!` in a quote for the list of types, or `!` at the start of a line for the insert menu ([[Editor]]).

![[editor-callout-menu.webp]]

# Attendee lists

A list of the people of a meeting, where a tick means "present":

```
> [!attendees]
> - [x] [[Ada Lovelace]]
> - [ ] [[Bob Stone]]
```

The box shows "1 of 2 present" at the right of its title. A ticked person has a green tick; a person not ticked is written a little faint, and nobody is struck through. The count is only shown, never written into the note. These ticks are **no tasks**: they are in no task list, board or count. A tick box anywhere else, also under a heading "Attendees", is an ordinary task.

- **Make one**: "Attendee list" in the Insert menu (formatting toolbar or right-click), in the command palette (no default key; bind `note.attendees`), or type `> [!att`.
- **Add person**: the button in the title row asks for a person and adds a line at the end of the box.
- **Add a group**: pick a contact group ([[Tags and people#Contact groups]]) from the same two lists, shown as `Team A (group, 4 people)`. Its people are written as a group block in the box, those who are there already are left out and named. A line that only links a group has **Put in its people** in the menu of the box.
- **Or just type**: Enter behind the title of a box with no line writes `> - [ ] `, and Enter at the end of a line writes the next one (vim's `o` too). Type a few letters of a name and pick the person from the list; Enter writes the link in place of what you typed. On the empty line the list is already open, but nothing is chosen: arrow keys choose, and Enter on the empty line leaves the box. A name without a note can stay as plain text (Esc closes the list if it offers someone else).
- **Nobody twice**: who stands in the box already is left out of both lists, also when written another way (another name of the note, or the path). When everyone who matches is in the box, the list says "Already in the list".
- **An existing list**: right-click a tick list of people under an "Attendees" heading and choose **Turn into attendee list**. Nothing is turned by itself.
- Shale writes into the box for you: the meeting examples, **Update from event** ([[Templates]]) and a group of people ([[Tags and people]]). A note that only has the older list under the heading keeps being updated there.

Other programs show the box as an ordinary callout. If you prefer another word, such as `presence` or `anwesend`, add it under **Settings → Vault → Words for attendee lists** and pick which word Shale writes. `attendees` always works. Removing a word only changes how such boxes look; no note is rewritten.

# Folding changes the file

A callout with a fold mark can be folded in the [[Reading view]] and in the [[Editor]]. In the reading view click its title (or focus it and press Enter or Space); in the editor click the chevron at the start of its title line, or the dimmed `…` line that stands for a folded body.

![[callouts-reading.webp]]

**Folding writes into the note.** Unlike Obsidian, where the fold state is only remembered by the app, in Shale the fold state is the mark in the file: a click turns `[!tip]-` into `[!tip]+` or back. That is **one character on one line and nothing else**, saved like typing, and one undo step (Ctrl+Z in the editor brings the old mark back; two clicks are two steps). So a fold you made is still there when you reopen the note, on another computer after a sync, and in the other view. Nothing is written when a note is only opened, scrolled or closed.

A callout with no mark cannot fold and has no chevron.

![[callouts-editor.webp]]

In the editor the lines of a folded callout are hidden: the title stays, with a dimmed `…` under it. The arrow keys jump over it, so you cannot type into a folded body; a selection across it takes the hidden lines along, and copy and cut include them. Find and go to line open a folded callout that holds the match or the line, which writes `+`, because the body has to show. While the cursor is in a title line the `[!type]` marker shows as written, so you can change the type or type the mark by hand.

# Your own types

A vault can have callout types of its own, such as `> [!idea]`. They live in **Settings → Vault → Callout types**, a table with a row for each type:

| Field | What it is |
|---|---|
| name | The word of the marker (`idea` for `> [!idea]`), one word, not case-sensitive. A callout with no title shows it with a capital letter ("Idea"). |
| colour | `#rrggbb` (or `#rgb`). Shale moves the colour towards white on a dark theme and towards black on a light one until the title, the bar and the text read well, so any colour works in every theme; the small square shows the bar as it comes out now. |
| icon | The shape of one of the built-in types (note, tip, bug, quote, …), chosen from a list. |
| aliases | More words that name the same type, separated by commas. |

**Add a type** adds a row; **Remove** takes one away (its callouts are drawn as notes). A change shows in your notes at once and is saved in the vault's `.shale/settings.json` under the key `callout_types` (see [[Vault settings]]), so it travels with the vault and git sync:

```json
"callout_types": [
  { "name": "idea", "colour": "#e0a030", "icon": "tip", "aliases": ["lightbulb"] }
]
```

**The built-in types always win.** A name that is a built-in word (`note`, `tldr`, `warning`, …) is refused, and an alias that is a built-in word, or a word of an earlier type, is dropped. A row with a colour that is not `#rrggbb`, a shape that does not exist or a name used twice is skipped, and the editor says why under the row; your other types go on working, and a callout of a skipped type is drawn as a note, like any word Shale does not know. Obsidian does not know your types and shows such a callout as a note.

# Notes that cannot be written

A note that is read-only, has an open conflict with a change from outside, or is a preview of a file outside the vault **still folds in the reading view**, so you can read it, but Shale shows a short hint that the mark was not saved and writes nothing; the next time you open it the callout is as the file says.

# Exports

The exports (PDF, LaTeX, Word and the Hugo site, see [[PDF]], [[Writing a thesis]] and [[Publishing a vault]]) print a callout **open**, whatever its mark says: paper cannot fold. In the **PDF** (the built-in one), the **Hugo site** and **Word** a callout is a box with a bar and a tint in the colour of its type: the PDF and Word use one light **print palette**, the same in every theme (a dark theme does not print a dark box), and the site's stylesheet has a light and a dark scheme and shows a folded callout as a `<details>` that opens on a click. The PDF and the site draw the icon; Word does not. In the PDF a citation or a label inside a callout is printed as written. The **LaTeX** export draws each type as a coloured box (a `tcolorbox`) with the icon and the bold title, in the same print palette; a callout of your own type has the box of the built-in type whose icon you chose.
