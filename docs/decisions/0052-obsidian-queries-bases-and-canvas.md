# ADR-0052: Obsidian's search embeds, Bases and Canvas: read what a vault has, on the query worker and the renderer of #664

- **Status**: Accepted (2026-11-27; the owner's decisions of 2026-11-27 are in; built by lane C after #664, all phases done)
- **Date**: 2026-11-27
- **Specs**: QUERY-039 to QUERY-050 ([`docs/spec/search-queries.md`](../spec/search-queries.md)), EDIT-184 and EDIT-185 ([`docs/spec/links-and-editor.md`](../spec/links-and-editor.md)), all SHOULD BE
- **Issues**: #744 (planned here), #664 (the `shale-query` block; its rows are QUERY-032 to QUERY-038, built first), #742 (typed properties, ADR-0051), #741 (web images, CFG-089)
- **Builds on**: [ADR-0001](0001-spec-driven-development.md); the query language and the search worker
  (QUERY-001 to QUERY-031); boards and lanes (BOARD-003, BOARD-015); ADR-0004 (link rewriting)
- **Checked against** (public pages, 2026-11-27): Obsidian Help, *Bases syntax*
  (`obsidian.md/help/bases/syntax`), *Bases functions* (`…/bases/functions`), *Views* (`…/bases/views`) and
  *Search* (`obsidian.md/help/plugins/search`), and the JSON Canvas 1.0 specification (`jsoncanvas.org/spec/1.0/`).
  What those pages do not say is marked "check" below and is looked at in Obsidian's own sample files before
  the phase that needs it is written.

## Context

People who use Shale as a drop-in replacement for an Obsidian vault have three kinds of content
that Shale does not read:

1. **Search embeds**: a fenced block with the info string `query` that holds an Obsidian search
   (`tag:#project file:meeting`) and shows its results.
2. **Bases**: `.base` files (YAML) and `base` code blocks: filters over the notes, formulas, and
   *views* (table, cards, list) with columns, sorting and grouping.
3. **Canvas**: `.canvas` files (JSON Canvas, an open format): text, file, link and group nodes with
   edges, on an endless surface.

Shale has its own query language and worker (QUERY-001 to QUERY-031), boards that show the result of a
query as lanes (BOARD-003), a drawing viewer with pan and zoom (Excalidraw files, `drawing/`),
and, planned by #664, a `shale-query` code block that draws a list or a table of the notes a query
matches (QUERY-032 to QUERY-038). Shale reads `file:` today as an ordinary property.

## Decision

The principle: **read what the vault has, with Shale's own machinery, and say what is not
understood.** Nothing here is written into a `.base`, `.canvas` or note file in the first phases;
nothing is guessed: a part that Shale cannot translate is named, never silently dropped.

1. **One result renderer: #664's.** The `shale-query` block of #664 (list or table of notes, peek,
   vim keys, PDF) is built first and is the renderer of query results. Everything below produces a
   *request* for the search worker (QUERY-034: a queue of its own, answers of an older state
   dropped, the UI never scans the vault) and hands the result to that renderer, or to the search
   panel's result list for the line view. Phase 0 of this plan is therefore **#664** (lane C builds
   it after #790; **lane C builds #744 too, right after #664**, because the two share the renderer).
   **Lane references** (owner, 2026-11-27): the `shale-query` block gets `board:` and `lane:` lines
   that take the query and the sort of a lane of a board (BOARD-003), so a board's lane can be shown
   in a note, and a Base view can later be saved as a lane. A missing board or lane shows its error
   in the frame (QUERY-012 style).
2. **Obsidian's search syntax is translated into the query language.** `query::from_obsidian(text)`
   turns an Obsidian search into the text of a Shale query (QUERY-001 to QUERY-006) and shows that
   text in the block's header (so it can be copied into the search). What maps today: `tag:#x` →
   `#x` (Obsidian: `tag:#work` does not match `#myjob/work`; Shale's `#a` also matches `#a/b`, a
   difference that is written down), `path:x` → `path:x`, `[prop:value]` → `prop:value`,
   `content:x` and bare words → text, `-x`, `OR`, quotes and parentheses unchanged, `[prop]` (the
   property exists) and `[prop:null]` (it exists and is empty) as terms of their own. What needs new
   terms: **`file:x`** (the file name contains x), `line:(a b)` (all words on one line), `block:(a b)`
   (all words in one block: a paragraph, a list item), `section:(a b)` (all words between two
   headings), `task:x`, `task-todo:x` and `task-done:x` (the text of a task line, open or done), regular
   expressions `/…/` (also after a field: `path:/…/`), and the comparisons `[prop:<5]`. The owner decided
   that **all of these are built** (2026-11-27), not refused: `section:`, `block:` and `task:` need a
   search of the structure of a note (the worker reads notes by line today), `/regex/` needs a regex
   engine under the work budget of QUERY-010 (the `regex` crate with a size limit, as `find.rs` has
   for the find bar) and `match-case:` / `ignore-case:` set the case of the term that follows.
3. **`file:` means the file name, everywhere.** In boards, in the search, in the sidebar, in the
   picker and in query blocks, `file:x` is "the file name contains x" (without `.md`, any case). It
   stops being read as the front matter property `file`. A property of that name is found by
   `[file:x]`. **This changes existing board queries** that use `file:` as a property: a **migration**
   is part of phase 1 (a check of the lanes at the first start after the change, named in the
   changelog, in the user guide notes of the search and of boards, and shown in a lane's header as "this
   lane used file: as a property; it now searches file names; use [file:…]" until the lane is
   saved again).
4. **A `query` block draws what the sidebar search draws**: the notes with their matching lines, in the
   frame of #664's block (collapsible per note), over the same worker request as a search of the
   sidebar (QUERY-004 lists the lines with a text term). It is drawn in the editor's preview, the
   reading view, peeks and the PDF (the note titles and lines as text), and only shown (QUERY-033).
5. **Bases are read-only views over the worker.** A `.base` file is parsed (YAML; the reader of
   `markdown::front_matter_values` is for scalars and lists only and Bases need nested maps, so the
   parser is a small YAML subset reader or a vendored crate, with a size limit and a depth limit as
   QUERY-009 has) into the top-level keys the syntax page names: `filters`, `formulas`, `properties`
   (`displayName`), `summaries` and `views` (`type`, `name`, `filters`, `order`, `groupBy` with
   `property` and `direction`, `groupOrder`, `limit`, `summaries`; the page does not document the keys for
   sorting and for the cards' image, **check** in sample files before phase 3: `sort` as a list of
   `property` and `direction`, `image` and `cardSize` are what Shale's reader will expect). A view's
   filters are ANDed with the global ones. A **filter** is a string or an object with one of `and`,
   `or`, `not` holding more of them; a string is an expression that is truthy or falsy. The prefixes are
   `note.` (a property of the front matter; the bare name is the same), `file.` (`backlinks`,
   `ctime`, `embeds`, `ext`, `file`, `folder`, `links`, `mtime`, `name`, `path`, `properties`, `size`,
   `tags`) and `formula.`; `this` is the base, the embedding note or the active note. Comparisons
   (`== != > < >= <=`), `&& || !`, arithmetic and date arithmetic (`date + "1M"`, a difference of two
   dates is a duration) are the operators.
   Expressions are **translated into the query language** where they can be: comparisons of properties
   (new terms, QUERY-043), `file.hasTag("x")` as `#x`, `file.inFolder("x")` and `file.folder` as `path:`,
   `file.name`, `file.ext`, `file.path`, `file.ctime` and `file.mtime` against dates, `contains`, `and` /
   `or` / `not`. What does not translate is **evaluated** per note over the result of the translated part
   (phase 3, below): the worker returns the notes, the evaluator filters them. A part that neither
   translates nor evaluates makes **that view** show a notice that names it, and the other views are
   drawn.
6. **Formulas: a small evaluator** (owner decision, phase 3). The evaluator reads the expression
   language of the syntax page: literals, `+ - * / %`, comparisons, `&& || !`, property reads with the
   three prefixes, method calls, and these functions of the functions page: global `if`, `now`, `today`,
   `date`, `duration`, `number`, `min`, `max`, `list`, `link`, `image`; any `isTruthy`, `toString`,
   `isType`; string `contains`, `containsAll`, `containsAny`, `startsWith`, `endsWith`, `isEmpty`, `lower`,
   `title`, `trim`, `replace`, `repeat`, `reverse`, `slice`, `split`; number `abs`, `ceil`, `floor`, `round`,
   `toFixed`; date `format`, `date`, `time`, `relative`; list `contains`, `containsAll`, `containsAny`,
   `filter`, `flat`, `join`, `map`, `reduce`, `reverse`, `slice`, `sort`, `unique`, `isEmpty`; file
   `asLink`, `hasLink`, `hasProperty`, `hasTag`, `inFolder`; link `asFile`, `linksTo`; object `keys`, `values`;
   regular expression `matches`. **An unknown function, or an error of a formula in one note, is an
   error cell** (a muted "error: …" with the reason on hover); the rest of the table is drawn. The
   evaluator is pure, has a step limit and a depth limit, and never panics (a property test as QUERY-011).
   Summaries (`Average`, `Min`, `Max`, `Sum`, `Range`, `Median`, `Stddev`, `Earliest`, `Latest`,
   `Checked`, `Unchecked`, `Empty`, `Filled`, `Unique`, and custom ones over `values`) are the same
   evaluator.
7. **Table and cards.** The table view is #664's table (columns = `order`, headers = the display
   names). The **cards** view is new: a card per note with the title and the properties of `order`, and
   a **cover image** (owner decision): the image property of the view, as a vault picture shown as an
   embed shows it; a web address follows the setting "Load images from the web" (CFG-089, EDIT-176): with
   the setting off it is the box to click, never fetched. `groupBy` draws group headings, a view
   has several sorts, `limit` caps the list. A view type that Obsidian has only through a plugin
   (a map) or that Shale does not draw yet (a list, a board by group) shows "not supported" with its name.
8. **Where a Base appears.** (a) A `.base` file opens in a tab as a read-only view with a switcher for
   its views (a new file kind, `FileKind::Base`); (b) `![[x.base]]` and `![[x.base#View name]]` embed
   a view in a note, and a fenced block `base` holds a base inline; both are drawn in the editor's
   preview, the reading view and the PDF export (as a table of the result). The file is never
   changed by Shale in these phases; editing a cell would write the property through the writer of
   ADR-0051 (`properties::write`, EDIT-179) and is phase 4.
9. **Canvas: read-only, and Convert to drawing** (owner decision). A `.canvas` file (JSON Canvas 1.0:
   `nodes` and `edges`; node fields `id`, `type`, `x`, `y`, `width`, `height`, `color`; `text` nodes with
   `text`, `file` nodes with `file` and an optional `subpath`, `link` nodes with `url`, `group` nodes with
   `label`, `background` and `backgroundStyle`; edges with `fromNode`, `toNode`, `fromSide`, `toSide`,
   `fromEnd`, `toEnd`, `color`, `label`; `nodes` earlier in the array are drawn lower) opens in a tab as a
   pan and zoom view built on the drawing module: text nodes as cards with their Markdown text, file nodes
   as cards with the note's title and its first lines (a picture file shows the picture; a `subpath` names
   the heading or block), link nodes as a card with the address (a click opens the browser), groups as
   labelled frames, edges as arrows with their labels and the sides they leave and arrive at, the preset
   colours `"1"` to `"6"` (red, orange, yellow, green, cyan, purple) from the theme's palette and hex
   colours as written. The parsed JSON is kept whole (unknown keys survive). The tab has **Convert to
   drawing**, a one-way copy as an Excalidraw note next to the canvas; the canvas file is not changed.
   Editing in place is not planned.
10. **Links in canvases are links.** A file node and a `[[link]]` in a text node count as links of
    the vault index (backlinks, graph, the broken-link check), and **renaming or moving a note
    rewrites the `file` of the nodes in `.canvas` files, the `[[links]]` in their text nodes and the path of `.base` embeds** as it
    rewrites links in notes (ADR-0004, LINK-013). Owner decision of 2026-11-27: a canvas gets this one write and is read-only otherwise; the
    rewrite is textual (only the changed JSON strings, every other byte stays, EDIT-190). This is the part with data-safety weight and is
    its own phase, with property tests as for note links.

## Phases

0. **#664** (lane C): the `shale-query` block, its list and table renderer, the peek, vim keys, the PDF;
   then the `board:` and `lane:` lines. QUERY-032 to QUERY-038, QUERY-050.
1. **Query translation and the `query` block**: `query::from_obsidian`, the new terms (`file:` and its
   migration, `line:`, `block:`, `section:`, `task:`, regular expressions, property comparisons), the
   `query` block. QUERY-039 to QUERY-043 and QUERY-049.
2. **Bases, read-only**: the YAML reader, the filter translation, `FileKind::Base`, the table view
   in a tab, `![[x.base]]` and the `base` block, the PDF. QUERY-044 to QUERY-046.
3. **Cards with cover images, grouping, summaries and the formula evaluator** (QUERY-047, QUERY-048) and the
   canvas viewer with Convert to drawing (EDIT-184).
4. **Links and rename for canvases and base embeds** (EDIT-185); editing a cell (needs ADR-0051);
   saving a view as a lane.

Each phase lands with its tests (a corpus of real `.base` and `.canvas` files and Obsidian search
strings in `tests/`, with the expected translation, so every claim above is checked), its user
guide notes, and its changelog entries.

## Consequences

- The query language grows by the terms of 2. They are new Shale features as well and are specified once
  (QUERY-040 to QUERY-043).
- The meaning of `file:` changes everywhere. A saved board lane that uses `file:` as a property stops
  matching; the migration of 3 names it. The user guide notes of the search and of boards say so.
- A YAML reader with nesting and an expression evaluator are new code on untrusted text: they get limits
  and property tests as QUERY-009 and QUERY-011 have.
- `FileKind` gets two kinds (`Base`, `Canvas`): every `match` on it is visited, and the file list,
  search (the text of canvases is not indexed in phase 1) and sync treat them as files.
- Nothing is written to a `.base` or `.canvas` file before phase 4 (Convert to drawing writes a new
  file; the one later write is the link fix of a rename, EDIT-190), so a mistake in the readers cannot damage a vault.

## The YAML reader (phase 2)

The reader of `.base` files first used the `serde_yaml` crate, pinned as `=0.9.34`. That crate is **deprecated
upstream** (it gets no more releases) and it needs `unsafe-libyaml`, an unmaintained C translation (RUSTSEC-2024-0449).
That was fine for a while, because it was already in the dependency tree through `hayagriva` (the citation formatter,
ADR-0039), but it left a finding in `cargo audit` that no upgrade could clear (#682). Since #682 `serde_yaml` is
**Shale's own adapter** (`crates/serde_yaml`, BUILD-066): it has the name and the version of the old crate, so that
`[patch.crates-io]` gives it to `hayagriva` and `typst-library` too, and it reads with `saphyr-parser` (pure Rust, no
`unsafe`, maintained by the people behind `yaml-rust2`) and writes by itself. The research of replacement crates found
no maintained `serde_yaml` fork that is old, supported and in wide use (`serde-saphyr` is young, one person and has its
own parser fork; `serde_yaml_ng` still sits on `unsafe-libyaml`; `serde_norway` has had no release since 2024), so the
adapter is a few hundred lines on the parser that is. It limits depth, nodes and the work of alias expansion, and
refuses a NUL byte and invalid UTF-8 with a place (the parser would stop reading at a NUL). All use of YAML for bases is
still in one file, `src/bases/read.rs`, which turns the YAML into Shale's own types (`Base`, `View`, `Filter`) and
applies the limits before and after parsing (size, depth, number of entries and views, and no aliases; QUERY-044), so a
later swap for another reader (the Saphyr project has serde support in the works) changes that file and the adapter
only. A property test (QUERY-011) feeds it hostile text.

## Decisions of the owner (2026-11-27)

1. `file:` is "the file name contains" in boards, the search and query blocks; existing board queries are migrated (see 3).
2. `task:`, regular expressions `/…/`, `section:` and `block:` are all built.
3. Bases formulas: a small evaluator in phase 3; an unknown function is an error cell.
4. Canvas: read-only plus Convert to drawing.
5. Cards show cover images: local ones always, web ones as the setting of #741 says.
6. The `.base` syntax is checked against Obsidian's public help (named above); the rows are corrected.
7. Lane C builds #744 right after #664.

## The keys checked for phase 3 (2026-11-27)

The syntax page (`obsidian.md/help/bases/syntax`) and the views page (`obsidian.md/help/bases/views`) were read again for the
keys that the plan marked "check". **Documented there**: a view's `type`, `name`, `limit`, `filters`, `order`, `summaries`
(a property to the name of a summary), `groupBy` (`property` and `direction`) and `groupOrder` (the groups shown, in order; `null`
for the notes with no value); the top-level `summaries` (a name to a formula over `values`). **Not documented there**: how a view
is sorted and which key holds a card's cover. They were checked in public examples of `.base` files instead: a post of the
Obsidian forum ("Bases: Can't get card view images to be displayed", `forum.obsidian.md/t/…/103264`) writes `image: yamlimage`
and `image: formula.name` (a property by its bare name, or a formula) on a `cards` view, and a public guide
(`systemsculpt.com/blog/obsidian-bases`) writes `image: note.cover` and `sort:` as a list of `property` and `direction`
(`ASC` or `DESC`). Those are the keys Shale reads. `cardSize`, `imageFit` and `imageAspectRatio` are named in public posts only as
hearsay and are **not verified**: `cardSize` is read and ignored, the other two are not read. A card's cover may be a vault
picture (`cover.png`, `[[cover.png]]`), an address, or (the same posts) a hex colour; a colour is not drawn.

**What the evaluator does where the pages are silent** (all of it written in the user guide): a missing property is `null`, a
comparison with `null` is false, `&&` and `||` give a boolean, a date has no time zone, a duration in months is a calendar one
when added to a date (and 30.44 days when compared), `file.name` is the name without `.md` as the title column shows it, and
`file.tags` holds the tags without `#`. Cards are drawn as one card per row, each with its cover at the left (a grid needs the
width before the editor reserves the block's height, QUERY-035); a `list` and a `map` view keep their "not supported yet" notice.
