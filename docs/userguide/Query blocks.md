---
title: Query blocks
language: en
created: 2026-11-27T15:25:49+01:00
---
A **query block** lists the notes a query finds, inside another note, and keeps the list up to date by itself. Back to [[Start here]]; the query language is in [[Search syntax]], boards are in [[Boards]]. The list is only drawn: Shale never writes it into the note, the note keeps the few lines of the query.

A block is a fenced code block whose first line says `shale-query`. This is the block of this note, written as you can copy it:

````
```shale-query
query: status:done due:>-30d
sort: modified desc
```
````

It lists "what moved to Done this month". Open this note in the reading view, or turn on the Markdown preview in the editor ([[Editor]]), to see the result of a block like it. With the preview off, a block is plain code.

# The lines of a block

| Line | What it says |
|---|---|
| `query:` | the query, in the language of the search boxes ([[Search syntax]]); the same as a lane of a board reads |
| `sort:` | the order, as on a board: `due asc, priority desc`, with the keys `created`, `modified`, `due`, `priority`, `title`, `dependencies`. Without it the notes come by title |
| `show:` | `list` (the default) or `table` |
| `columns:` | for a table, the properties to show, separated by commas; the default is `due, status, priority`. Besides `due`, `start`, `status`, `priority`, `tags`, `created` and `modified`, any property of the front matter is a column |
| `limit:` | how many notes at most, 1 to 200 (50 if the line is missing); what is left out is counted: "and 3 more" |
| `board:` and `lane:` | instead of `query:`: the notes the query of a lane of a board finds, for example `board: Sprint` and `lane: Doing`. The block follows the lane when the board file changes. A board or a lane that is not there is said to be missing; it is not an empty list |

A block with no `query:` and no `board:` line is read as one plain query: the lines that are none of these are the query, side by side (a `sort:` line next to it still counts). A line Shale does not know, a query that is wrong and a `limit:` outside 1 to 200 show their reason in the frame of the block; the rest of the note is drawn as ever. The note itself is never in its own list.

A table:

````
```shale-query
query: #todo
show: table
columns: due, status, owner
sort: due asc
limit: 20
```
````

# Peek, open and the keys

Each entry is the title of a note, and a table adds its columns.

- Let the pointer rest on an entry for a second (Settings → Editor, "Preview a link on hover", `peek_hover_delay_ms`; 0 turns it off), or click it once, and the **preview** of the note opens, as for a link ([[Notes and links]]). A resting pointer closes it again when it leaves; a click makes it stay; **Esc** closes it.
- **Double-click** an entry to open the note (a middle click, or Ctrl with a double click, opens a new tab).
- In the editor with the vim-style keys on ([[Editor]]), a block with the cursor in it stays drawn in normal mode: **j** and **k** (or the arrows) move along the entries, **Shift+K** previews the one that is marked, **Enter** opens it, and **i** (or **a**, **o**) turns the block into its lines to edit the query; the block says "i edits the query". **j** after the last entry leaves the block. Without the vim-style keys, click the frame of the block (not an entry) to edit its lines.

# Exports

The PDF, the Word file, the LaTeX export and the site ([[PDF]], [[Publishing a vault]]) write a block as a list or a table of the notes it finds **at the moment of the export**, with their titles as text. A block that cannot be read is written as one line of words saying why.

# Obsidian's `query` blocks

A fenced block whose first line says `query` is an **Obsidian search embed**, and Shale draws it too: the search is translated into Shale's query language ([[Search syntax]]) and the notes it finds are listed in the same frame, with the same preview, keys and exports as a `shale-query` block.

````
```query
tag:#project file:meeting -path:Archive/
```
````

The frame ends with a line "Searches for: …", the text the search was translated into, which you can copy into the search box. What is read: `tag:#x` (as `#x`), `path:`, `file:`, `content:`, `line:(…)`, `block:(…)`, `section:(…)`, `task:`, `task-todo:`, `task-done:`, `match-case:`, `ignore-case:`, `/regular expressions/`, `[property]`, `[property:value]` and `[property:null]`, quotes, `OR`, `-` and parentheses. Two plain words are **two** terms (both must be in the note), as in Obsidian. Something that cannot be read (a quote or a bracket that is not closed) is said in the frame and the rest of the note is drawn. The block lists the notes with their matching lines under each, as Obsidian does; the arrow in front of a title folds the lines away. What you folded stays folded while Shale runs, also when you rename or move the note, the listed note or their folder. Differences from Obsidian are named in [[Search syntax]].

# Obsidian's bases

A `.base` file and a fenced block `base` are drawn in the same frame, as a table (with groups, a summary row and formula columns) or as cards with cover images; see [[Bases]].
