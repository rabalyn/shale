---
features:
  - "Kanban boards"
created: 2026-11-24T08:59:29+01:00
---
![[boards.webp]]

A **board** shows your notes as cards in lanes, like a Kanban board. A lane fills itself from a query
(`status:doing`, `#todo`), so a card is a note, and when the note changes the card moves by itself. Back to
[[Start here]].

# Open the boards

Click the **Boards** icon of the ribbon (three lanes, after Tasks), or press **Space b** (in every main view, as **Space f f**, see [[Keyboard shortcuts]]; you can change the key in
Settings → Keybindings, "Show the boards"). The boards are a tab like [[Graph and backlinks]] and [[Tasks]], and
the tab comes back after a restart with the board it showed ([[Tabs]]).

At the top is a strip with every note of the vault that has `type: board` in its front matter; a click shows that
board. **+ New board** makes a note with one starter lane (`## To do`, `query: #todo`) in the folder of the open
board, or the one you are in, and shows it. **Edit file** opens the board's note in a tab.

# The board is a note

A board is a normal Markdown note: it opens in the editor, it is searchable and linkable, and other apps read it.
Its lanes are `##` headings, and the lines under a heading say what the lane shows:

```
---
type: board
card-shows: due, status, tags
---
# Sprint 48

## Backlog
query: #todo -#done
sort: priority desc, due asc

## Doing
query: status:doing
drop: status: doing

## Pinned by hand
- [[Release notes 0.9]]
- [[Kanban sketch.excalidraw]]
```

- `query:` is the query of the lane, in the language of [[Search syntax]] (`AND`, `OR`, `NOT`, `#tag`, `status:doing`,
  `due:`, `path:` and more). A lane matches whole notes, not lines. A lane without a query, with links, is a manual
  lane. `file:x` finds notes whose **file name** has x (it used to read the property `file`; a lane that used it says so in
  its header until you save its query again, and `[file:x]` is the property).
- `sort:` orders the cards: `priority desc, due asc`. The keys are `created`, `modified`, `due`, `priority` and `title`, each
  `asc` (the default) or `desc`, and `dependencies` (see "Dependencies" below). A note without a value for a key comes last, in either direction. Without a
  `sort:` line the cards come by title. `due` is the `due:` property, else the earliest open task date of the note;
  `created` and `modified` are the properties Shale keeps (see [[Notes and links]]), else the date in the file's name
  and the file's time.
- `drop:` is the property a card gets when it is dropped on the lane (`drop: status: doing` sets `status: doing`).
- `done: true` marks a lane of finished cards. A card in it counts as done on this board (it no longer blocks other
  cards), whatever its `status`. A drop on it only pins the card unless the lane has a `drop:` line.
- `- [[Note]]` lines **pin** cards to a lane, in that order, above the others. A pinned card is only in the lane that
  pins it, even when the query of another lane matches it.
  A file name that `[[ ]]` cannot hold (with `#`, `^`, `|`, `[` or `]`) is pinned as a link with its path,
  `- [Invoice #12](<Mail/Invoice %2312.md>)`; Shale writes that for you when you drop such a card. A pin that finds no note is
  named under the lane's heading ("Not found in the vault: …").
- `cards: every-lane` in the front matter shows a card in every lane that matches it. Without it a card is in the first
  lane that matches. The note of the board is never one of its cards.
- `card-shows: due, start, status, priority, tags` chooses what a card shows besides its title (all of them without the line).

Lines the board does not know stay where they are when the view changes the file, and you can edit the file by hand:
the view follows.

# Lanes in the view

Each lane has a **⋯** menu: **Settings…**, **Rename**, **Move left**, **Move right** and **Delete lane…** (it asks first). **+ Add lane**
(top right) adds one at the end and lets you name it at once. Every change is written to the board's note. A **double click on the
heading** of a lane opens its settings: the same filter and sort form as in the search ([[Search and pickers]]), with
the **drop** property (filled in from a query like `status:doing`) "Cards here are done" and "Shared". The settings stay open until you close them: with the **✕** at the top right, with **Esc** (a list or menu that is open closes first), or with the **⋯** button again; a click outside does not close them. The tag and property fields suggest what is in your vault. What you type in a box (the Advanced text, the sort, the drop property) is kept exactly as typed, spaces included, and written to the board half a second after your last key, when you leave the box, and when you close the settings; a choice from a menu is written at once. The **Board** menu at the
top right sets "A card in every lane it matches" and which chips the cards show.

A lane whose query is wrong shows what is wrong in its heading and stays empty; the other lanes work. A lane asks for
its cards on a background thread, so the window keeps drawing; when a note changes only the lanes it can change ask again.

# Cards

![[board-lane-settings.webp]]

A card shows the note's title and chips: the **due** date (red when it is past), the **start** date (`start:`), the
**status**, the **priority** (`priority:` in the front matter, from `highest` to `lowest`) and the **tags**. A card
that waits for another note also shows a red **blocked** chip, and in a lane sorted by dependencies its **step**,
whatever `card-shows:` says. A drawing is a card too, with its picture;
it is found by name, path and links only.

- **Click** selects a card and opens its **peek**. **Ctrl+Click**, or **Enter** on the selected card, opens the note in
  a tab. The arrow keys move the selection (when no field has the keyboard).
- The **peek** is a small window next to the card, the size of the link preview (the setting "Link preview size", which dragging its edges also changes):
  a real editor of the note, which saves as the editor does. Drag its title to move it, its edges to resize it. The
  **Priority** control sets `priority:` in the front matter; it changes the front matter only, so `modified:` stays.
  **Open** shows the note in a tab, **×** or **Esc** closes the peek, and so does a **click anywhere outside it** (what you typed is saved). A click on another card closes it and opens that card's peek in one go. Dragging a card does not close it, and neither does a click in its menu. The lane settings stay open when you click outside them (they close with ✕ or Esc). With vim-style editing on, Esc first leaves insert
  mode, and **Space Space** ticks the task on the cursor's line.

  Without the mouse: **F6** goes from the peek's text to its title and back. On the title the menu key makes the peek
  wider, narrower, taller or lower, or closes it, and Tab reaches the priority, **Open** and **×**.

![[board-peek.webp]]

# Moving cards

**Drag a card** onto a lane to move it. The card follows the pointer as a small ghost, the lane it would land in gets an
outline and a line shows the place among its cards. **Esc** cancels the drag, and letting go outside the lanes does
nothing.

- A lane with a `drop:` line, or with a query that is one property such as `status:doing`, **sets that property** in the
  card's note (`status: doing`). Only the front matter changes: `modified:` stays, the change is a normal checked save
  and, when the note is open, a step you can undo in it. The lane then searches again and shows the card.
- A lane **without** a drop property (`query: #todo`, or none) cannot change the note. The drop **pins** the card there,
  at the place you dropped it: a `- [[Note]]` line is added to the lane in the board's note.
- **Manual order** is the list of `- [[Note]]` lines: dropping a card inside its lane, or on a manual lane, rewrites that
  list. In a lane with a property, a card dropped among its pinned cards on top is pinned there too.
- A card that was pinned in the lane it comes from is unpinned there, otherwise it would stay in that lane.
- Lanes are exclusive (see above): when a lane before the target matches the card's new property too, the card shows
  in that earlier lane. The card stays selected and is scrolled into view, so you can see where it went.
- When the card's note changed since the board drew it, nothing is moved and a message says so.

**From the file list**: drag a **note or drawing** from the file list onto a lane and it is dropped like a card: a lane
with a property sets it in the note's front matter (`modified:` stays), any other lane pins the note at the place you
dropped it. A note that is a card of another lane moves there instead of showing twice. A drawing has no front matter, so
it is only pinned (a message says so on a lane with a property). Drag a **folder** onto a lane and every note and drawing
in it, also in its subfolders and in path order, is pinned there at that place: a snapshot that writes nothing into the
notes, one step to undo in the board's note. Notes that are cards already, and the board's own note, are skipped. Drag a
folder onto the empty part of the board, or onto **+ Add lane**, and a new lane at the end follows the folder with
`query: path:Folder/` (in quotes when the name has spaces or brackets). While you drag, the lane and the place are marked
and a text at the pointer says what the drop does; **Esc** cancels. Over the file list itself a drag still moves the file
into a folder.

**With the keys**: with a card selected, **Shift+L** (or **Alt+Shift+→**) moves it to the next lane and **Shift+H** (or **Alt+Shift+←**) to the previous
one, as if you had dropped it below the pinned cards of that lane. The card stays selected and in view. At the first or
last lane nothing happens, and the keys do nothing while a text field or the peek's editor has the keyboard. Change
them in Settings → Keybindings (Boards).

**Long lanes and wide boards**: while you drag a card, hold it near the top or bottom edge of a lane and the lane
scrolls, near the left or right edge of the board and the board scrolls, faster the closer you get, so you can drop the
card further away.

# Dependencies

A note says what it waits for in its front matter: `blocked-by: [[Foundation]], [[Permit]]`, next to `due:` and
`start:`. The links are read by name, like links in the vault. You can write the line by hand or set the blockers in
the board (below).

![[board-dependencies.webp]]

- A card is **blocked** while a note it names exists and is not done. A note is done with `status: done`, or when
  it is a card in a lane marked `done: true` on the board. (The query words `blocked` and `blocking` of
  [[Search syntax]] use `status: done` only: a lane's cards come from its query, so the query cannot know the lanes.)
- **Select a card** and arrows show what it waits for and what waits for it: from the blocker to the card that waits.
  Cards in one lane are joined beside the cards between them. A blocker that is not on the board has no arrow; the
  selected card names it ("Also blocked by … (not on this board)").
- `sort: dependencies` puts the lane in **dependency order**: every card after the cards it waits for (those that are
  cards of the same lane). The cards get a step: **step 1** waits for nothing, **step 2** only for step 1, and so
  on; cards that can run side by side share a step and are lettered, **step 3a** and **step 3b**. Within a step the
  earlier due day comes first, then the higher priority, then the title. Pinned cards stay on top.
- Cards in a **cycle** (A waits for B, B for A) cannot be ordered. They are marked **circular** and listed after
  the others, with the cards that only wait for them.
- **Set a blocker without editing the note.** The peek of a card has two lines under its title: **Blocked by** (the
  notes it waits for) and **Blocks** (the notes that wait for it), each with a **✕** that takes the link away.
  **+ Add blocker** and **+ Add blocked card** open a field: type part of a note's name, the list shows the cards of the
  board first and then other notes (↓ / ↑ and Enter, or a click, choose; Esc closes the field, the next Esc the peek).
  The link is written to the **waiting** note's `blocked-by:`, next to its other blockers, in its front matter; the
  last ✕ removes the line. The note's `modified:` day does not change, and Ctrl+Z in the note undoes it.
![[board-blockers.webp]]

- **Drag to connect**: the selected card has a small round handle at its top right. Drag it onto another card; the
  hint says "A blocks B" and the arrow runs from the blocker to the card that waits, as the selected card shows it. Esc
  cancels. A **right click** on a card has **Add blocker…**, **Add blocked card…** and, when it has some, **Remove
  blocker ▸** and **Remove blocked card ▸**.
- A card cannot block itself and a blocker is not added twice. A blocker that makes a **cycle** is still added; Shale
  tells you, and the cards show **circular**. Names that `[[ ]]` cannot hold (a `#` in a mail note's name) are
  written as a markdown link, `[Mail #12](<Inbox/Mail %2312.md>)`, which `blocked-by:` reads too.
- The **▾** menu next to **+ Add lane** has the preset **My dependency chain**: a lane with
  `query: blocked OR blocking`, `sort: dependencies` and `cards: shared`. A **shared** lane shows every card its query
  matches, whatever the board's card mode is, and it neither takes cards away from the other lanes nor loses cards
  to them, so it works wherever you put it. Any lane can be made shared with the checkbox "Shared: show every match,
  whatever other lanes show" in its settings (or `cards: shared` under its heading).

# Export as a PDF

**Export PDF…** (top right of the board view, or **Export to PDF** in the menu of the board's note) opens the export
dialog of a book ([[PDF#A folder as one PDF]]): paper, text size, title page, contents, each note on a new page, where to
save. The PDF has

- the **board** on landscape pages, the lanes as columns with their cards: the title and the chips the board shows. A
  drawing card shows its drawing as vector lines. A lane whose query is wrong has the reason under its name. When
  more lanes than fit the width of a page, the next lanes follow on the next page, left to right; when a column has more
  cards than fit the height, the cards go on the next page with the same columns ("continued"). A card is never cut in two.
- then the **notes of the cards** on portrait pages, lane by lane and card by card (the order of the view), each lane a
  part of the book and each card a chapter. A card in several lanes (the setting "A card in every lane it matches")
  is printed once, in the first lane that has it. A card whose note says `export: false` stays on the board page and is
  not printed; so is a card whose note Shale cannot read, and the export's warnings name it.
- a **contents** page whose first line is the board; each card on the board page is a link to its note, and the PDF has
  bookmarks for the board, the lanes and the cards.

**Through a LaTeX template.** The dialog has the same **Engine** choice as a folder's ([[PDF#A folder through a LaTeX template]]):
with **LaTeX template** and a kind of the article or book family the board is written as one LaTeX document. The order is
the same: the board on landscape pages of their own (the page itself is landscape, and the template's header and page number sit at the top and bottom of it as on the other pages; lanes as columns of framed cards with the title, a
link to the card's chapter, and the chips; up to three lanes side by side, the next lanes on the next landscape page,
columns that do not fit the page go on with "(continued)"), then a part for each lane that has cards with the cards as
chapters, and the contents with the board first. A drawing card's chapter is its drawing. A lane whose query is wrong has
the reason under its name. The board note's properties (`author`, `latex-template` …) fill the fields like a folder
note's. LaTeX decides the paper, so the dialog's paper choice does not apply. LaTeX also fills each landscape page
with as many cards as fit (a card is never cut in two).

# Try it

This guide has a board of its own, [[Guide board]]: its lanes are made from the tags of the guide's notes. Open it with
**Space b**, change a query and watch the cards move.

#userguide #boards
