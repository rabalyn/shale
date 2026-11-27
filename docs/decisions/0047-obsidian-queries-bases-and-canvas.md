# ADR-0047: Obsidian's search embeds, Bases and Canvas: read what a vault has, on the query worker and the renderer of #664

- **Status**: Proposed (2026-11-27; a plan for the owner, no code yet)
- **Date**: 2026-11-27
- **Specs**: QUERY-039 to QUERY-046 ([`docs/spec/search-queries.md`](../spec/search-queries.md)), EDIT-184 and EDIT-185 ([`docs/spec/links-and-editor.md`](../spec/links-and-editor.md)), all SHOULD BE
- **Issues**: #744 (planned here), #664 (the `shale-query` block; its rows are QUERY-032 to QUERY-038, built first), #742 (typed properties, ADR-0046)
- **Builds on**: [ADR-0001](0001-spec-driven-development.md); the query language and the search worker
  (QUERY-001 to QUERY-031); boards and lanes (BOARD-003, BOARD-015); ADR-0004 (link rewriting)

## Context

People who use Shale as a drop-in replacement for an Obsidian vault have three kinds of content
that Shale does not read:

1. **Search embeds**: a fenced block with the info string `query` that holds an Obsidian search
   (`tag:#project file:meeting`) and shows its results.
2. **Bases**: `.base` files (YAML) and `base` code blocks: filters over the notes, formulas, and
   *views* (table, cards) with columns, sorting and grouping.
3. **Canvas**: `.canvas` files (JSON Canvas, an open format): text, file, link and group nodes with
   edges, on an endless surface.

Shale has its own query language and worker (QUERY-001 to QUERY-031), boards that show the result of a
query as lanes (BOARD-003), a drawing viewer with pan and zoom (Excalidraw files, `drawing/`),
and, planned by #664, a `shale-query` code block that draws a list or a table of the notes a query
matches (QUERY-032 to QUERY-038). Shale reads `file:` today as an ordinary property.

## Decision (proposed)

The principle: **read what the vault has, with Shale's own machinery, and say what is not
understood.** Nothing here is ever written into a `.base`, `.canvas` or note file in the first
phases; nothing is guessed: a part that Shale cannot translate is named, never silently dropped.

1. **One result renderer: #664's.** The `shale-query` block of #664 (list or table of notes, peek,
   vim keys, PDF) is built first and is the only renderer of query results. Everything below
   produces a *request* for the search worker (QUERY-034: a queue of its own, answers of an older
   state dropped, the UI never scans the vault) and hands the result to that renderer, or to the
   search panel's result list for the line view. Phase 0 of this plan is therefore **#664**.
   **Lane references** (owner, 2026-11-27): the `shale-query` block gets `board:` and `lane:` lines
   that take the query and the sort of a lane of a board (BOARD-003), so a board's lane can be shown
   in a note, and a Base view can later be saved as a lane. A missing board or lane shows its error
   in the frame (QUERY-012 style).
2. **Obsidian's search syntax is translated, not run.** `query::from_obsidian(text)` turns an
   Obsidian search into the text of a Shale query (QUERY-001 to QUERY-006) and shows that text in
   the block's header (so it can be copied into the search). What maps today: `tag:#x` → `#x`,
   `path:x` → `path:x`, `[prop:value]` → `prop:value`, `content:x` and bare words → text, `-x`, `OR`,
   quotes and parentheses unchanged. What needs a new term: `file:x` (the file name contains x), and
   **`file:` stops being read as a property** (a note with a front matter key `file` is found by
   `[file:x]`: the migration cost is small and documented; **owner decision needed**, see below), and
   `line:(a b)` (both on one line). What is **not** translated and is named in an error that
   keeps the rest of the note drawn: regular expressions `/…/`, `match-case:`, `ignore-case:`,
   `section:`, `block:`, `task:`, `task-todo:`, `task-done:`.
3. **A `query` block draws what the sidebar search draws**: the notes with their matching lines, in the
   frame of #664's block (collapsible per note), over the same worker request as a search of the
   sidebar (QUERY-004 lists the lines with a text term). It is drawn in the editor's preview, the
   reading view, peeks and the PDF (the note titles and lines as text), and only shown (QUERY-033).
4. **Bases are read-only views over the worker.** A `.base` file is parsed (YAML, with `serde_yaml`-style
   reading already in the project for front matter? **no**: the reader of `markdown::front_matter_values`
   is for scalars and lists only; Bases need nested maps, so the new parser is a small YAML subset
   reader or a vendored crate: a decision for the implementation, with a size limit and depth limit as
   QUERY-009 has) into `filters`, `formulas`, `properties` (display names) and `views`
   (`type: table | cards`, `name`, `filters`, `order`, `sort`, `groupBy`, `limit`). The filters are
   translated into a Shale query tree: comparisons of properties (`==`, `!=`, `>`, `<`, `>=`, `<=`,
   which need a new query term, QUERY-042), `file.hasTag("x")`, `file.name`, `file.path`,
   `file.folder`, `file.ext`, `file.ctime` and `file.mtime` against dates, `contains`, and
   `and` / `or` / `not`. A filter part that cannot be translated makes **that view** show a notice
   naming the part (`formulas.total` or `file.hasLink(this.file)`), and the other views are drawn.
   **Formulas** are not evaluated in the first phases: a column that is a formula says "formula, not
   supported" (a small evaluator for arithmetic and `if` is phase 3, if the owner wants it).
5. **Table and cards.** The table view is #664's table (columns = `order`, headers = the display
   names). The **cards** view is new: a card per note, the title, the chosen properties and, when the
   base names an `image` property, the picture (a vault picture, as an embed shows it). `groupBy`
   draws group headings, `sort` has several keys, `limit` caps the list. Summaries (sum, average) come with
   phase 3. A view that Obsidian only has through plugins (a map, a calendar) shows "not supported".
6. **Where a Base appears.** (a) A `.base` file opens in a tab as a read-only view with a switcher for
   its views (a new file kind, `FileKind::Base`); (b) `![[x.base]]` and `![[x.base#View name]]` embed
   a view in a note, and a fenced block `base` holds a base inline; both are drawn in the editor's
   preview, the reading view and the PDF export (as a table of the result). The file is never
   changed by Shale in these phases; editing a cell would write the property through the writer of
   ADR-0046 (`properties::write`, EDIT-179) and is phase 4.
7. **Canvas: a read-only picture first, in-place editing only if the owner wants it.** A `.canvas` file
   (JSON Canvas) opens in a tab as a pan and zoom view built on the drawing module: text nodes as
   cards with their Markdown text, file nodes as cards with the note's title and its first lines (a
   picture file shows the picture), link nodes as a card with the address (a click opens the browser),
   groups as labelled frames, edges as arrows with their labels and the side they leave and arrive
   at, the six preset colours from the theme's palette. The file is read into a lossless model (the
   parsed JSON value is kept, so unknown keys survive). **Choices for the owner:** read-only only;
   read-only plus **Convert to drawing** (a one-way copy as an Excalidraw note); or editing in place
   (move, add, delete nodes and edges; every change writes the whole file, preserving unknown
   keys). The plan recommends read-only plus the conversion, and editing later if asked.
8. **Links in canvases are links.** A file node and a `[[link]]` in a text node count as links of
   the vault index (backlinks, graph, the broken-link check), and **renaming or moving a note
   rewrites the `file` of the nodes in `.canvas` files and the path of `.base` embeds** as it
   rewrites links in notes (ADR-0004, LINK-013). This is the part with data-safety weight and is
   its own phase, with property tests as for note links.

## Phases

0. **#664** (lane C builds it after #790): the `shale-query` block, its list and table renderer,
   the peek, vim keys, the PDF; then the `board:` and `lane:` lines. QUERY-032 to QUERY-038.
1. **Query translation and the `query` block**: `query::from_obsidian`, the new terms (`file:`,
   `line:`, property comparisons), the `query` block. QUERY-039 to QUERY-042.
2. **Bases, read-only**: the YAML reader, the filter translation, `FileKind::Base`, the table view
   in a tab, `![[x.base]]` and the `base` block, the PDF. QUERY-043 to QUERY-045.
3. **Cards, grouping, summaries, small formulas** (QUERY-046) and the canvas viewer (EDIT-184).
4. **Links and rename for canvases and base embeds** (EDIT-185); editing a cell (needs ADR-0046);
   saving a view as a lane; canvas editing if wanted.

Each phase lands with its tests (a corpus of real `.base` and `.canvas` files and Obsidian search
strings in `tests/`, with the expected translation, so every claim above is checked), its user
guide notes, and its changelog entries.

## Consequences

- The query language grows: three new terms (file name, same line, property comparison). They
  are new Shale features as well and are specified once (QUERY-040, QUERY-041, QUERY-042).
- The meaning of `file:` changes. A saved board lane that uses `file:` as a property stops matching;
  a one-time check of lanes and a note in the changelog are part of phase 1.
- A YAML reader with nesting is new code on untrusted text: it gets the limits and the property
  test of QUERY-009 and QUERY-011.
- `FileKind` gets two kinds (`Base`, `Canvas`): every `match` on it is visited, and the file list,
  search (the text of canvases is not indexed in phase 1) and sync treat them as files.
- Nothing is ever written to a `.base` or `.canvas` file before phase 4, so a mistake in the readers
  cannot damage a vault.

## Open questions for the owner

1. **`file:`** may become "the file name contains" (as in Obsidian) and stop being a property: yes?
2. **Operators with no translation** (`/regex/`, `section:`, `block:`, `task:`): an error that names
   them (recommended), or should some be built? `section:` and `task:` need a search of the structure of
   a note, which the worker does not have.
3. **Formulas in Bases**: none (recommended for phase 2), or a small evaluator in phase 3?
4. **Canvas**: read-only plus Convert to drawing (recommended), or editing in place?
5. **Cards**: is the cover picture (`image` property) wanted in phase 3?
6. **The syntax of `.base`** is taken from Obsidian's documentation as I know it (filters with
   `and` / `or` / `not`, `formulas`, `properties`, `views` with `type`, `order`, `sort`, `groupBy`);
   it must be checked against the current Obsidian help and sample files before phase 2 is written.
