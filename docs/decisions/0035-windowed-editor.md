# ADR-0035: A windowed editor for very long notes: stitched block layouts first, a window over the text only if that is not enough

- **Status**: Accepted by the owner on 2026-12-08 (his answers of 2026-12-01 and 2026-12-08 are in "The owner's answers" at the end; every question is answered)
- **Date**: 2026-11-23
- **Specs**: EDIT-099, EDIT-104 to EDIT-109 (what exists today), EDIT-193 (step 1, SHOULD BE: its gate is missed), EDIT-230 to EDIT-236 (step 3, part A: the cut rule and the block table), EDIT-237, EDIT-240 to EDIT-254 (step 3, parts B and C: the window)
- **Issues**: #399 (this decision), #375 (block-incremental formatting), #343 (the benchmark harness)
- **Amends**: nothing

## Context

Issue #399 asks what it takes to lay out and paint only the visible blocks of a very long note,
after #375 made the *format* of the text block by block (EDIT-109). The owner decided on
2026-11-22 to write this ADR before any code, and to decide a windowed editor only if the cost left
after #375 is not good enough.

### What a key press costs today (measured, v0.7.6, `docs/perf/results/v0.7.6.json`)

The generated long note of the harness has about 20 000 lines (`Generated::long_note`).

| Scenario | Median | Allocations |
|---|---|---|
| `ui.frame.editor.long` (a frame with nothing typed) | 2.3 ms | 9 936 |
| `ui.scroll.editor.long` (one wheel step) | 2.4 ms | 10 060 |
| `ui.type.editor.long` (one `x` in the middle) | 23.4 ms | 145 954 (72 MB) |

EDIT-099/EDIT-109 name the parts: the format of the text 1.5 ms, "egui laying out the one galley"
about 8 ms. The rest of the 23 ms (about 14 ms) is **not yet split by anyone**. Reading the code
and the egui 0.37 sources it is made of more than the layout, all of it growing with the note:

- **egui's layout of the job.** `Fonts::layout_job` already caches each paragraph on its own
  (`GalleyCache`, `allow_split_paragraphs`), so the shaping of unchanged text is not repeated. What
  remains is O(note): hashing the whole `LayoutJob`, cutting it into one job per paragraph (text
  and sections copied), hashing each, and merging the paragraph galleys into one.
- **`TextEdit` copies the text.** `egui::TextEdit::show` takes `text.to_owned()` for `prev_text` and
  feeds the text to its own undoer twice per frame (`widgets/text_edit/builder.rs`, lines 556,
  1215, 1519 of egui 0.37), in the frames where it handles input. That is three copies of the whole
  note, and an `Undoer` that keeps whole-text snapshots.
- **Shale's own whole-note work**: `FoldUi::begin` (1 to 3 ms after an edit, EDIT-099), the number
  and formula marks, `GalleyIndex::new` for the new galley (`galley_index.rs`), the comparison
  that finds the cached layout.

### How the editor is built (what a change has to live with)

- **One `egui::TextEdit::multiline` over the whole `String`** (`editor.rs`, `NoteEditor::show`,
  about line 1872) with a `.layouter()` that returns one `Arc<Galley>` for the whole note, cached
  as `Laid` in `LayoutCache` (`editor_cache.rs`, EDIT-105) under a `LayoutKey` of the text, links,
  fonts, wrap width, raw lines and the rows that embeds, tables and folds change.
- **The note scrolls in `layout.rs`** (`egui::ScrollArea::vertical`, `("note-scroll", tab id)`,
  about line 964). The title, the banners and the toolbar are inside that scroll area; the editor
  is one tall widget in it. `TextEdit` itself does not scroll.
- **Everything is addressed by a char or byte offset into the one text and by a position in the one
  galley.** `editor.rs` (5 700 lines) holds 66 uses of the galley or `last_layout`; the painters
  `paint_numbers`, `paint_math`, `paint_page_breaks`, `task_box::paint_in_galley`, the inline
  pictures (`images`, `remap_images`), the cursor shapes (EDIT-039), `fold_ui.rs` (hidden rows,
  badges), `table_grid.rs` (tables as grids over the text), `galley_index.rs` and the link
  preview all take the galley and the text, and all turn an offset into a rectangle by
  `galley.pos_from_cursor`.
- **The cursor and the selection live in egui's `TextEditState`** (`TextEditState::load(ctx, id)`,
  more than 30 places in `editor.rs`), as char ranges. `vim.rs` (`Vim`, 960 lines, no UI) works on
  the text and a char cursor; `NoteEditor::vim_apply_cursor` copies its cursor into the state and
  `vim_scroll` scrolls to it.
- **Two undo mechanisms exist.** Typing in the box is undone by egui's own `Undoer` inside
  `TextEditState` (whole-text snapshots; `record_edit`, `editor.rs` ~1413, adds program changes to
  it); vim-lite and the files of EDIT-022 use `undo::History`, which keeps small edits
  (`Edit { at, removed, inserted }`).
- **A precedent for windows exists**: `virtual_list.rs` (`RowHeights`, PERF-001) draws only the
  rows in view and keeps the scroll bar's length with measured and estimated heights; the feed view
  (PERF-006) keeps a scroll anchor.
- **Jumps** (outline, links, vault search hits) are `pending_cursor: Option<usize>`
  (`editor.rs`, set from `app.rs`), which `show` turns into `ui.scroll_to_rect` after the galley
  is known. There is **no find-in-note bar** today (none in `editor.rs` or `layout.rs`); search is
  the vault search, which opens the note at the hit.

## Decision

Do it in steps (0 to 3) that each pay on their own and each have a gate, and **stop at the first step
whose gate meets the target**. Steps 1 and 2 keep one `TextEdit` over the whole text; only step 3
is a windowed editor, and it is **decided** (2026-12-08): the gates of steps 1 and 2 are missed (12.5 to 13.8 ms against 12 and 6 ms), and the owner's target is at most 4 ms per key, flat from 1 000 to 100 000 lines.

1. **Measure first (step 0, no behaviour change).** Split the 23 ms with `scripts/bench.sh
   --flamegraph --filter ui.type.editor.long` and write the split into EDIT-099. Add scenarios to
   the harness that the decision depends on: the same note at 5 000, 20 000 and 100 000 lines
   (`ui.type.editor.long`, `.xl`, `.xxl`), with a narrow wrap width (`ui.type.editor.long.narrow`:
   more wrapped rows), a jump to the last line (`ui.jump.editor.long`), a select-all
   (`ui.select_all.editor.long`) and a scrollbar drag (`ui.scroll.editor.long.drag`: ten wheel
   steps of 1 000 points). They are the gates below; nothing else may be called "better".
2. **Stitched block layouts (step 1).** Lay out each block of EDIT-109 (`format::cuts`) as its own
   `LayoutJob`, keep each block's `Arc<Galley>` and its height in the block cache under the key it
   already has, and build the note's `Galley` by **stitching** the blocks' rows (`Galley` and
   `PlacedRow` have public fields and rows are `Arc<Row>` in epaint 0.37) with the y offsets and the
   whole `job` text that `TextEdit` and the painters expect. A block is a run of whole paragraphs
   cut at a blank line, so its rows are the rows the whole job gives (to be proven by a test that
   compares both galleys, glyph for glyph, on the test notes). A typed key lays out one block (about
   0.1 ms) and stitches (O(rows) pointer copies) instead of hashing and cutting the whole job. No
   widget, no offset, no painter changes. This removes the 8 ms of egui's layout and keeps every
   whole-note operation working as today.
3. **Take the O(note) work out of the frame (step 2).** What step 0 finds and is not the layout:
   the three copies in `TextEdit` and its snapshot `Undoer`, `FoldUi::begin`, `GalleyIndex::new`,
   the cache comparison. The candidates: move typing undo to `undo::History` (edit-based, no
   snapshots; needs the owner's answer to question 3, and removes the use of egui's `Undoer` in
   `record_edit`), make `GalleyIndex` incremental per block, and give the fold frame a per-block
   cache. Each is its own change with its own scenario gate.
4. **A window over the text (step 3, only if the gates are still missed).** `TextEdit` gets a
   **slice** of the note (the blocks in view plus a margin, whole blocks only) and Shale maps
   offsets between the slice and the note; the blocks above and below are an empty space of their
   cached or estimated height, as in `virtual_list.rs`. Described below; the **own text widget is
   rejected** (option B), unless step 3 turns out to be impossible for a reason found while doing
   it, in which case the owner decides again.

### The target

The gates (the owner's, 2026-12-08: at most 4 ms per key, flat to 100 000 lines), all on the owner's
workstation (ADR-0031), in the `quick` profile of the harness, release build:

| Scenario | Today | After step 1 | After step 2 | After step 3 |
|---|---|---|---|---|
| `ui.type.editor.long` (20 000 lines) | 23.4 ms | at most 12 ms | at most 6 ms | at most 4 ms |
| the same at 100 000 lines | not measured | within 1.5 x of the 20 000 | within 1.5 x | within 1.2 x (flat) |
| `ui.frame.editor.long` / `ui.scroll.editor.long` | 2.3 / 2.4 ms | not worse | not worse | at most 1.5 ms |
| peak bytes of `ui.type.editor.long` | 22 MB | not worse | at most 12 MB | at most 8 MB |

The numbers after step 1 and 2 are estimates from the split above, not measurements; step 0 replaces
them by measured ones before the owner signs them.

## The options and what they cost

### A. Window the text: `TextEdit` over a slice (step 3 of the decision)

`TextEdit::multiline(&mut slice)` where `slice` is a `String` made of the blocks of the window.
Everything `TextEdit` does (cursor, selection, IME, accessibility, clipboard, word movement,
multi-click) stays egui's. Costs:

- **A mapping layer** `Window { first_block, byte_base, char_base, top_space, bottom_space }` and
  one rule: *the note is the master, the slice is a view*. Edits are written back (`replace_range`
  on the note, by the changed range only, not the whole slice, to keep the cost O(window)). Every
  consumer that takes the galley and the text (the 66 uses) takes the window's text or an offset
  base: `last_layout`, `pending_cursor`, `vim_cursor_rect`, `selection_bytes`, `restore_selection_chars`,
  `fold.at(text)`, `remap_images`, `paint_*`. This is mechanical but wide; a wrapper `View` with
  `to_note(char)` / `to_slice(char)` and no raw `galley.job.text` outside it is the way to make
  it reviewable and to keep it from rotting.
- **The window moves while the cursor stays**: when the window shifts, the stored
  `TextEditState` cursor range is rewritten with the new base in the same frame, before
  `TextEdit` runs. What counts is **the view, not the cursor** (owner, 2026-12-08): the slice follows
  the view. The cursor's block (and the anchor of a selection) is **pinned** into the slice only when it is
  within a few screens of the view (`max_gap`); a cursor farther away would make the slice everything in
  between, and `TextEdit` takes one contiguous slice. Then the cursor is kept in **note
  coordinates** (a char of the note), no caret is shown, and a typed key, a cursor move or a paste first
  **jumps**: it scrolls the view to the cursor's block and takes the window for that view, before the key is
  applied. The rule and its support (`NoteBlocks::window` with pins, `Window::outside`, the conversions) are
  in the module doc of `note_blocks.rs` (EDIT-234).
- **Typing undo** by egui's `Undoer` holds slice snapshots and breaks when the window moves; so step
  3 requires step 2's move of typing undo to `undo::History` on the master text.
- **Height of the unseen**: the space above the window is the sum of the heights of the blocks
  above (measured when laid out once, else estimated; **every block is measured once in the background
  when the note opens**, nearest to the view first, so the scroll bar becomes exact: owner, 2026-12-08).
  A block measured later moves everything
  after it; anchor the scroll to the first visible block so the text in view does not jump
  (the way PERF-006 anchors the feed). The estimate of a block is its wrapped row count (chars
  times the average glyph width of the fonts over the wrap width, per line) times the row height,
  with the heading scale (`heading_scale`) and fixed heights for the ranges the embeds, tables and
  folds already know (`LayoutKey::ranges`); calibrate the average glyph width from the blocks
  measured so far. A width change or a font change invalidates every measured height (the
  `LayoutKey` already contains the wrap width and the fonts); the old heights, scaled by the ratio of
  the widths, stay as the estimate so the bar does not jump to the default.
- **Block boundaries** are the cuts of EDIT-109, **one rule for the format and the window**
  (`block_cuts::CutScan`, EDIT-230, read by `format::cuts` and by the block table of `note_blocks.rs`): never inside the front
  matter, a code fence, a multi-line formula or comment, a wrapper, a link, or before a `---` line. The window needs more:
  **a table is never cut** (`table_grid.rs` edits it as a grid over its text; a table has no blank line, so a cut
  after a blank line is never in one, EDIT-236), a folded block
  with its hidden lines is one unit (`fold.rs`), and a list or a quote that a fold can hide is
  not cut at its folds. A block of the cut kind that is huge (a code fence of 5 000 lines) is
  laid out as a whole, never split (owner, 2026-12-01): the window cannot be smaller than one block; the
  limit is stated, not hidden.
- **The whole text stays in memory**; only the format, the layout and the resolving of links are limited to the
  window (owner, 2026-12-08). Work for text outside the view may come later (100 ms is fine) but is never
  repeated for text that did not change (a test counts it); an edit that reaches further (an opened code fence)
  is worked out block by block until the cut rule's state is the same as before (EDIT-232).
- **Everything outside the window is untouched text**: saving, the vault index, search, export,
  the status bar counts (EDIT-107) and the link parse work on the full `String` as today. The
  slice is a copy for the box only.

### B. An own text widget (rejected)

A widget that holds cursor, selection and the per-block galleys itself. It would remove every
`TextEdit` limit (selections over any length, no slice copy, own undo). It costs: the cursor and
selection model across block galleys (up and down by x position over a block boundary, word and
line movement, double and triple click, drag selection with autoscroll), IME composition and
pre-edit text, the accessibility tree (egui's `TextEdit` feeds AccessKit), the platform clipboard
and primary selection, the key map of text editing per platform (Alt, Ctrl, Cmd, Home, End,
Page keys), the context menu, and every one of the 30 places that now read `TextEditState`
(and the tests behind them). egui's `text_selection` helpers cover the cursor over one galley,
not over many. It is months, not weeks, with the highest risk of regressions in the base of the
app (typing), for a gain that A gives for the case that matters: a note too long for the box. Only
if A fails (for example IME or accessibility cannot be kept with a slice) is B back on the table.

### C. Stitched layouts without a window (step 1 and 2 of the decision)

Described above. It is the cheapest and removes the *layout* floor of #399, not the O(note) work of
`TextEdit` (the copies, the snapshots), the painters (`tessellator` culls rows outside the clip, so
the paint is already O(visible) — to be confirmed by step 0) and the number of rows `pos_from_cursor`
searches. Its limit is a note so long that the copies alone matter (hundreds of thousands of lines);
that is where the window is the only fix.

### D. Do nothing

23 ms for a key in a 20 000-line note is a frame at 43 fps: noticeable, not broken. A note that long
is rare and the owner's own large-note case (EDIT-099). The cost of D is that every future feature
that goes over the whole text adds to the 23 ms.

## Whole-note operations in a window (step 3)

| Operation | Rule |
|---|---|
| **Select all** (Ctrl+A) | A **virtual selection** kept by Shale in note coordinates (owner, 2026-12-08): the window does not grow. The selection's ends are pins that are not joined to the slice while they are far from the view, and copy, cut and typing over it work on the note's chars (the master text). |
| **Copy / cut across the window** | Same rule: the selection is in note coordinates; copy and cut read the master text, a selection inside the slice is the slice's text. |
| **Drag selection with autoscroll** | The anchor is kept in note coordinates; the slice follows the view as it scrolls, and the end of the selection is the char under the pointer. |
| **Typing undo / redo** | `undo::History` on the note (needs step 2). The cursor after an undo comes from the history (`History::undo` returns it) and is a jump, below. |
| **Vim motions** | `vim.rs` works on the whole text and a char cursor and does not care about the window. `G`, `gg`, `/`-like searches and `%` set `vim.cursor` far from the window: `vim_scroll` becomes a jump. Vim keeps the **master text** and its cursor; the slice only shows. A motion that needs the layout (`j` / `k` over wrapped rows, `H` `M` `L`) uses the rows of the window and, when the target row is outside it, moves by logical lines (the same as for a note that is long today, to be checked in step 3). |
| **Jumps** (outline, links, search hits, `pending_cursor`, `vim_scroll`, the cursor after undo) | The target char is mapped to its block by its byte position (a binary search in the block table), the window is moved there **before** the layout of the frame, and the scroll is set to the block's top (measured or estimated), then corrected in the next frame once the block is measured (the anchor rule above). A jump therefore takes two frames to be exact. |
| **Find / replace in the note** | There is none today. When it comes it works on the master text and jumps like the search hits; replace-all is one `String` operation and one undo step. |
| **Fold commands** | The fold engine already works on the whole text (`fold.rs`, `fold_ui.rs`); folding or unfolding a block changes the height of its block: the block's height is invalidated and the anchor rule keeps the view still. |
| **The cursor leaves the window** (arrow keys, Page Down) | The cursor block is a pin while it is near the view; at the slice edge the window moves by a block first, so `TextEdit` never meets the end of the slice while the note goes on. A cursor that is far from the view is kept in note coordinates and a key first jumps to it (see above). |
| **Saving, the index, search, export, counts** | Unchanged: they take the full `String`. |
| **Tables, embeds, pictures, math** | Painted from the same marks as today, restricted to the window; the marks are found per block (the ranges of `LayoutKey::ranges` and the `MathMark` / `NumberMark` lists are already made per block in `FormatCache`). |

## Consequences

- Steps 0 to 2 change no behaviour and no spec row; they change numbers (EDIT-099, EDIT-109 get the
  new timings) and may change how typing undo is stored (question 3).
- Step 3 is the large one: the window layer, the offset wrapper in every galley consumer, the
  estimated heights and anchoring, the typing-undo move. It is a feature branch of its own
  (several issues), and it brings new tests: a differential test of the window against the plain
  editor (the same keys, the same note, the same final text and cursor), property tests of the
  mapping, and the large-note scenarios as gates.
- **One code path for every note** (owner, 2026-12-08): there is no threshold and no second state of the editor.
  A short note is a window that holds all its blocks. That is more code every note runs and less to keep in two
  states; the tests of the window run on the notes of every size.
- The scroll bar of a long note is approximate until the background pass has measured every block once (it
  starts when the note opens, nearest to the view first): a small jitter of the thumb in that time, the price
  named in #399.
- The behaviour the owner sees changes in two places only: a jump into a part that is not measured yet scrolls
  with a small correction, and a block longer than the window is laid out whole. Select all is virtual and
  costs no more than a key.

## Measurements: step 0 and step 1 (2026-12-01, #399)

Release build (`bench-release`), `quick` profile, the same note of about 20 000 lines, one `x` typed
in the middle, perf flamegraph of `ui.type.editor.long` (`scripts/bench.sh --flamegraph`), a
workstation that was building other lanes at the same time (the shares are steady, the milliseconds
move by 10 to 30 % from run to run; the pairs below are interleaved runs of the two binaries).

**Step 0, the split of a typed key before any change** (shares of the whole frame, which was 16 to
18 ms on a quiet run and 21 ms on the profiled one, not the 23.4 ms of v0.7.6):

| Part | Share | About |
|---|---|---|
| egui's layout of the job (`GalleyCache::layout`: hashing every section, cutting into paragraphs, merging) | 15.7 % | 2.7 ms |
| `make_room_for_numbers` (headings of the whole text found again, sections cut) | 6.5 % | 1.1 ms |
| the format of the blocks (`highlight_marked`, EDIT-109) | 5.2 % | 0.9 ms |
| the rest of the layouter (`LayoutCache::get`: key, text copy and compare) | 4 % | 0.7 ms |
| `fold_ui::Frame::at` (called for the layouter and again after it) | 8.2 % | 1.4 ms |
| `FoldUi::begin` | 2.1 % | 0.4 ms |
| `web_images::images`, `refresh_links` (a new `find_links` of the whole text) | 4.9 %, 4.4 % | 0.8, 0.7 ms |
| `Vault::reparse` of the note (the vault's own parse after the edit) | 8.5 % | 1.4 ms |
| `GalleyIndex::new`, tessellation | 0.8 %, 1.3 % | 0.1, 0.2 ms |
| what `TextEdit` itself adds to its layouter (copies of the text, its `Undoer`) | about 1 % | 0.2 ms |
| the rest of the frame (status bar, backlinks, tasks, unlinked mentions, format bar: the other panels) | about 32 % | 5 ms |

What this changes in the reasoning above: **egui's layout was about 3 ms, not the 8 ms assumed**, and
the copies in `TextEdit` are small (the allocation count says the same: 66 200 per key, not 145 954).
The O(note) work is spread over many small pieces, each of 1 to 2 ms, mostly outside the layout and
outside `TextEdit`. The gate of step 1 (12 ms) was an estimate that took the 8 ms for real; the
measured split says that stitching can take away at most the 15.7 %.

**Step 1, stitched block layouts** (`stitch.rs`, EDIT-193). The layouter lays out each block of EDIT-109
as its own galley and stitches the blocks with `Galley::concat` (public in epaint 0.37, so `Galley`'s
private `intrinsic_size` is no obstacle); a block is found again by the id of its format
(`FormatCache`), the rooms made for numbers and icons in it, the wrap width, the scale and the pass of
the fonts, so no format is hashed section by section. The first version hashed every section of the
note (10 % of the frame, no better than egui's own 15.7 %); keying by the format's id brought the
whole of `Stitcher::layout` to 4.3 % (of which `concat` 2.3 %). The test of the stitched against the
whole galley compares every row, glyph position and cursor position on sample notes at three widths.

| `quick` profile | Before | After step 1 | Gate |
|---|---|---|---|
| `ui.type.editor.long` | 16.3 to 18.4 ms (20.98 in the noisy run) | 15.3 to 16.0 ms (15.25 against 20.98, 16.00 against 18.41 in two interleaved pairs; one run of 28 ms was taken while another build ran) | at most 12 ms: **missed** |
| allocations of that scenario | 66 200 | 58 965 | not worse: met |
| peak bytes | 21.3 MiB | 18.9 MiB | not worse: met |
| `ui.frame.editor.long`, `ui.scroll.editor.long` | 3.2 to 3.8, 3.1 to 3.6 ms | 3.5 to 4.1, 3.5 to 4.0 ms (within the noise of the runs) | not worse: met |

So step 1 gives about 2 ms of the 17 and meets its other gates, and the 12 ms gate is **not met**. It
is not tuned further: the remaining 15 ms is the work listed above, which is the work of step 2 (and
of an own look at `Vault::reparse`, `Frame::at` called twice, `find_links` run three times per key,
`make_room_for_numbers`) and not of the layout. EDIT-193 stays SHOULD BE. The gates of steps 2 and 3
(6 and 4 ms) should be re-read against this split by the owner before step 2 starts: 4 ms is below the
sum of the "rest of the frame" panels and of the vault's reparse, so it needs those cut or moved off
the key press as well.

**Owner decision, 2026-12-01 (#399):** the gates stay as they are: 12, 6 and 4 ms are the targets
for step 2, not re-set from this split. Step 1 stays as built, and EDIT-193 stays SHOULD BE until a
later step meets its gate. Step 2 is its own round (#953).

**Step 2, part a (2026-12-02, #953, EDIT-194):** `Vault::reparse` per key, `find_links` (three times per
key) and `fold_ui::Frame::at` (twice per key, and a third time at the next frame's `begin`) are taken out
of the key press when it lands in a line of plain prose: the lines the key changed are found by a
comparison of the old and the new text (`markdown::line_edit::Span`), and when nothing in them is read by
the parsers the index, the editor's links and the fold blocks are the old ones with the places after the
lines moved. Every other key parses as before, so the result is always that of a new parse (random
tests compare the two). Release build (`bench-release`, `quick` profile), three runs of the two binaries
in turns, the same machine, the lane's other builds idle: `ui.type.editor.long` 14.3 to 15.0 ms before,
12.8 to 13.1 ms after (allocations 58 966 to 54 112; peak bytes the same); `ui.frame.editor.long` and
`ui.scroll.editor.long` 3.1 to 3.5 and 3.1 to 3.3 ms before, 2.9 to 3.1 and 2.9 to 3.1 ms after. About
1.7 ms of the 14.5 are gone; the gate of step 1 (12 ms) is still missed, by about 1 ms. Left for part b:
`make_room_for_numbers`, `heading_numbers`, `highlight_marked`, `web_images::images` and the full-text
copies; for part c: typing undo and the new measurement.

**Step 2, part b (2026-12-02, #953, EDIT-195):** the headings of the note and the widths of their numbers
(`make_room_for_numbers`, `heading_numbers`), the web links behind the images from the web
(`web_images::images`, with the per-image line counts made once over the text) and the blocks of
`FormatCache::highlight_marked` (looked up by their text where it lies, no copy of every block) are kept
from key to key; a key typed into plain prose moves what lies after it. Measured as part a, the part-a and
the part-b binary in turns, three runs each: `ui.type.editor.long` 12.9 to 13.7 ms before, 12.6 to 13.9 ms
after, so **no change that the noise of the runs (about 1 ms) shows**; allocations 54 112 to 51 468;
`ui.frame.editor.long` 3.0 to 3.1 ms before, 2.1 to 2.5 ms after, `ui.scroll.editor.long` 3.1 to 3.5 before,
2.1 to 2.5 after (the frames in which no key is typed gained about 0.7 ms: the text compares replaced hashes
of the whole text). What is left of the 13 ms is spread over the other O(note) walks of the layouter
(`cuts`, the hidden rows of the tables, queries, diagrams and folds, the citations, `join` and the
stitcher's section cuts, each of the order of 0.1 to 0.5 ms and each a pass over the whole note) and the
panels around the editor; the two full-text copies named in #953 (`LayoutKey.text` and the job of `join`)
are one memcpy each (well under 0.1 ms for this note) and were left. A flamegraph of part b was not made
(the sandbox refused `perf record` from the lane); part c measures again.

**Step 2, part c and the result of step 2 (2026-12-02, #953, EDIT-196):** typing undo is moved into
`undo::History` (owner decision of 2026-12-01): without vim-lite, Ctrl+Z, Ctrl+Y and Ctrl+Shift+Z are taken by
the editor before the text box sees them; typing that rests for a second is one step (`TYPING_REST`), the
program's own changes were steps already, and the cursor goes where the step was, moved by it. The text box
keeps feeding its own undoer with two copies of the whole text per frame (egui 0.37 does that in
`TextEdit`, whatever is done with the result: it cannot be switched off from outside), so the move gains
memory (the up to a hundred snapshots of the note are dropped at each step) and persistence (typing steps
survive a restart, EDIT-022), and **no time on a key**: `ui.type.editor.long` is the same before and after
part c, within the noise.

Final measurement of step 2, release build (`bench-release`, `quick` profile), the base, the part-b and the
part-c binary in turns, four runs each, a workstation that was building other lanes (the milliseconds move
by 10 to 20 % from run to run; the order of the three is the same in every round):

| `quick` profile | Before step 2 | After part b | After part c | Gate |
|---|---|---|---|---|
| `ui.type.editor.long` | 14.9 to 15.8 ms | 12.5 to 13.8 ms | 12.6 to 13.8 ms | step 1: at most 12 ms, **missed** by about 1 ms; step 2: 6 ms, not met |
| allocations of that scenario | 58 966 | 51 468 | 51 470 | not worse: met |
| peak bytes | 18.9 MiB | 18.9 MiB | 18.9 MiB | not worse: met |
| `ui.frame.editor.long` | 3.3 to 3.6 ms | 2.0 to 2.5 ms | 2.0 to 2.5 ms | not worse: met |
| `ui.scroll.editor.long` | 3.3 to 3.7 ms | 2.4 to 2.5 ms | 2.2 to 2.4 ms | not worse: met |

So step 2 takes about 2 ms (13 %) off a key in a note of 20 000 lines; the 12 ms gate of step 1 is missed by
about 1 ms (EDIT-193 stays SHOULD BE) and the 6 ms target of step 2 is far. The gates of steps 2 and 3 stay
the owner's targets (decision of 2026-12-01), but **they cannot be met without step 3's windowing or a
block-incremental layouter**: what remains is made of passes that each walk the whole note for each key and
that no per-key shortcut of the kind used so far removes, because each of them is a function of the whole
text and its results are not kept per block. The remaining O(note) passes, named from the code and the
step-0 profile (a flamegraph of the final binary is for the owner to make, the command is in the report of
#953) and the share each had at step 0, are the starting point of step 3:

- `FormatCache::highlight_marked`: `cuts` (a walk over every line), the key of every block (a hash of its
  text), the block table, and `join` (the job of the whole note: its text copied, its sections put together);
  0.9 ms at step 0;
- the hidden rows made for each key from the whole text: `table_rows` and `Parse::tables`, `query_ui::hidden`,
  `mermaid_ui::hidden`, `carousel::hidden_lines`, the byte ranges of the folds (`View::byte_ranges`,
  `veiled_bytes`);
- `cite_cache.get` (the citations and references of the text) and `remap_images` for the embeds;
- `callout_ui::make_room` and `make_room_for_numbers` cutting the sections of the job (each a rebuild of the
  list of sections of the whole note), and `LayoutCache::get` (the key and its text copy and compare);
- the stitcher: `sections_of`, the hash of each block over its sections, `Galley::concat` of all the blocks
  (2.3 % at step 1);
- `GalleyIndex::new` over the whole galley, and the painters over it;
- the panels around the editor, about 5 ms at step 0: status bar, backlinks, tasks, unlinked mentions, format
  bar.

**Step 3, part a: the layer between the note and the text box (2026-12-08, #399, EDIT-240 to EDIT-244):** no window yet and
no change of behaviour, only the offset wrapper the decision above asks for before any window is built. `editor/view.rs` has the
`Base` (the byte, char and line of the note where the box's text starts; zero), the `View` (the galley of a frame seen from the
note: conversions, rectangles on the screen, the visible lines and bytes) and `Sel` (the one pair that reads and sets the
selection of the note editor in chars of the note); `NoteText::from(note, base)` lets the box edit the note from the base on, so
there is no copy to write back. Every consumer of the galley, its text and the box's state goes through them, and
`tests/editor_layer.rs` fails for a use outside the layer. A test switch (`skip_lines`, EDIT-243) leaves the first lines of the
note out of the box, and the painters, clicks, selection, marks and gutter numbers answer in note coordinates as the whole note
does. EDIT-244 lists what a base that is not zero still cannot do (folds, front matter, numbers of headings, the tables, queries
and carousels of the part left out, the box's own undo points, jumps outside the box) and is the work of the window itself.
`NoteEditor::show_text` lost the planning of the embeds, the inputs of the layouter and the painting after the box to
`editor/embeds.rs`, `layouter.rs`, `paint.rs` and `requests.rs` (moved, not changed).

## Step 3, parts B and C: the window (2026-12-08, #399, EDIT-245 to EDIT-254)

The text box shows a window of the note for every note, one code path (`editor/window.rs`). Where the design above and the build differ:

- **The slice leaves out its last line break.** A block ends with a break; a text box given it would add an empty row that the whole note does not have (the blank line before the next block is the row). Slicing `note[base..end - break]` makes the rows of the slice the rows of the whole note, and the heights of the blocks add up to the height of the one galley of the whole note (tested to 2 points on a note of 1 500 lines).
- **The selection is kept by the editor, not by the text box** (`Sel`, EDIT-246): a master in chars of the note, given to the box in the chars of the slice each frame and taken back when the box moved it, or when code wrote the box's state directly (existing tests do). Without it egui puts a place outside the slice at its edge and the editor would take that for a move.
- **A cursor key never meets the end of the slice** because the cursor's block and its two neighbours are pinned. Ctrl+Home, Ctrl+End, Ctrl+Up, Ctrl+Down and Ctrl+A are done by the editor (the text box would take them to the ends of the slice). A selection joined the window whatever its size here; part D (below) makes it virtual.
- **Heights are measured by the display and by a pass of the same code.** `NoteEditor::show_text` can lay out one block instead of showing a window (`probe`, `measure_in_background`): the planning of a frame for the block, its text laid out at the width of the box, with caches of its own swapped in, so that the layout of the window is not taken away. It runs in frames without a key, at most about 2 ms, and asks for a frame while blocks are left.
- **What is in view does not move**: a change of the height of a block above the view is taken by the space above the window in the same frame and by the scroll area in the next (`anchor_shift`). A block that enters the window from above before it was measured can still move the view by the difference of its estimate and its height for one frame (a fast wheel scroll upward into a note that was not measured yet).
- **Folds** are the note's: `Frame::of_part` makes the frame of the slice with the numbers of the note; a folded block is always whole inside the window. Heading numbers go on from the open headings above the slice (`HeadingState`).
- **Not done here (lane E)**: the passes over the whole note that every frame still makes: the copy and comparison of the text for the table (a memcmp), `fold.begin`, the parse of tables and links, `heading` state hash, `line_count` for the gutter. They are the remaining cost of a key; the split is in the report of the lane.

**Measured (2026-12-08, release build `bench-release`, `quick` profile, the same workstation, the base `21ee69c2f` and this branch run one after the other):**

| Scenario | Base (block table, no window) | Window | Gate |
|---|---|---|---|
| `ui.type.editor.long` | 7.63 ms, 25 379 allocations, 19.7 MiB peak | 5.17 to 6.68 ms, 17 213 allocations, 0.72 MiB peak | at most 4 ms: **missed** |
| `ui.frame.editor.long` | 0.61 ms, 1 953 allocations | 3.3 to 3.6 ms, 13 258 allocations | at most 1.5 ms: **missed, and worse than the base** |
| `ui.scroll.editor.long` | 0.76 ms, 2 033 allocations | 3.5 to 3.7 ms | at most 1.5 ms: **missed, and worse than the base** |

A key lays out and formats the same blocks in a note of 1 000 and of 100 000 lines (EDIT-252, tested), the memory of a key fell from 19.7 MiB to 0.7 MiB, and the layout, the format and the painting are limited to the window. What is left of a key and of an idle frame is made of passes over the whole note that a frame still makes and that no cache of the window removes (this lane did not profile them: `perf record` is not allowed in the sandbox of the lane): the copy of the text and its comparison with the table's copy, `FoldUi::begin` (a parse and a comparison of the whole text), the planning of tables, queries, diagrams, carousels and embeds over the whole note, `refresh_links`, `line_count` for the gutter, the hash of the text before the window for the heading numbers. A frame of a note of 20 000 lines in a test does no layout, no format and no stitching once the note is measured (counted), so the 3.4 ms are not the layout; that is as far as the lane could tell. Removing them is lane E.

**Lane E (2026-12-09, #399, EDIT-280 to EDIT-286):** the passes over the whole note are taken out of the key and the frame by one mechanism, values kept per block of the table (`editor/block_memo.rs`, a `rev` per block that moves when an edit reads it again): footnotes, links (resolved only in the window), web links, heading levels and numbers, carousels, and the vault's index of the open note (`Vault::set_note_text_in` reads again the bytes a key changed). The background measuring waits 0.3 s for quiet. The idle frame of the former measurement (3.4 ms) was the background pass itself (the bench opened a note and measured while the pass ran). At rest and at 20,000 lines the gates are met (key 1.9 to 2.0 ms, frame 0.5 ms, scroll 0.6 ms); at 100,000 lines they are not (key 9.0 ms, frame and scroll 2.3 to 2.4 ms: about six comparisons of the whole text per frame and the copy the vault keeps). `docs/perf/typing-and-idle.md` 6.1 has the table.

## Step 3, part D: keys in order and the virtual selection (2026-12-09, #399, EDIT-260 to EDIT-267)

The rule: no key may be lost, be done twice, or land elsewhere, and no edit may touch text the user did not select. What was built:

- **`editor/held_keys.rs` orders the frame's key events** before anything in the editor reads them (after the app's own shortcuts). The box gets the events it can handle right now; the rest is held for the next frame (a repaint is asked for). Cuts: before a key that goes to an end of the note (done by the editor), when a frame has moved the cursor by 120 lines already, when a selection the box only holds clamped is read or replaced after a key that moved it, and when the cursor is far from the view (the view scrolls to it, the key waits). Held events are dropped when the note changes or the box loses the keyboard. The slice holds as many lines around the cursor as the frame's keys may move it by.
- **The selection is virtual.** `window_pins` pins the moving end only (and the other end when it is near the view); a selection with an end outside the view's reach is read and replaced by the editor on the note's text (copy, cut, typing, paste, input method text, Enter, Backspace, Delete, Tab, Left, Right), one step of the typing history. The box keeps its clamped copy, which paints the selected part of the view. `Sel` takes back from the box only the ends it changed, and a press on the box sets the ends it made.
- **What differs from the whole-note editor**: Enter over a selection that is outside the view is a newline without list continuation (as it is for any selection); Ctrl+H over such a selection deletes it (the whole-note box deletes the previous char); a double-click or triple-click drag goes on by characters once the window has moved (egui keeps its word anchor in the chars of the slice and forgets it when the slice changes); a word movement over more than 5 000 blank lines is not covered by the slice; a key waits one frame for a far cursor.
- **Not tested, not done**: macOS emacs bindings (Ctrl+A/E/P/N/B/F) are counted as moves of one line but untested there; accessibility actions that set the selection or text; drag and drop of selected text does not exist in Shale or egui's text box.

## Step 3, part E2: the last speed gaps (2026-12-10, #399, #1104, EDIT-290 to EDIT-292)

What was left of the passes over the whole note was found by a profile of a key at 100,000 lines (callers by a script over `perf script`, `perf record --user-callchains`), not guessed: a key cost 9.0 ms and a frame at rest 2.4 ms. What was done, in the order of what it saved:

- **A typed char is one edit.** egui's box reports a typed char to the buffer as a delete of nothing and an insert; the table took that for two edits and followed the key by comparing and copying the whole note (and the vault's index of the note, which asks for one edit, read the note again). `Windowed::edited` counts only what changed bytes and joins inserts that follow each other (EDIT-292).
- **Facts per block, one walk** (`editor/block_memo.rs`: footnotes, heading levels, carousels, quote level, tables, query blocks, diagrams), the headings open at a block from a checkpoint every 16 blocks (the background pass was quadratic in the blocks), the byte of a char and the bytes of lines from the table (EDIT-290).
- **A revision of the text** (`doc_text::DocText`, every write moves it, no writer can be missed): the book view and the heading numbers are not made from a hash of 5 MB in every frame; the vault's copy of the note is not compared with the text again for a key; the folds of a frame at rest are not compared with the text, and the folds of a key come from the changed lines (EDIT-291, EDIT-292).
- **What the profile still shows** at 100,000 lines: the layout of the slice (about half of a key, the same at every length: it is the cost of the window, which is why a key costs less in a note shorter than the window, 100 and 500 lines, and the same from 1,000 lines on), the comparison of the note with the table's copy at the start of a frame, and the vault's copy of the note (a move of its tail and the moving of its links).

## The owner's answers (2026-12-01 and 2026-12-08)

The questions were these; the answers are decisions, and the text above is written to them.

1. **The targets**: at most **4 ms per key**, **flat** from 1 000 to 100 000 lines (2026-12-08). Steps 0 and 1 alone are not enough.
2. **The threshold**: none. **The window is used for every note, one code path** (2026-12-08).
3. **Typing undo on `undo::History`**: yes (2026-12-01, EDIT-196, done in step 2).
4. **Select all**: a **virtual selection** in note coordinates; the window does not grow (2026-12-08).
5. **A block longer than the window**: **laid out whole, never split** (2026-12-01).
6. **Heights**: **every block is measured once in the background when the note opens**, so the scroll bar is exact (2026-12-08).
7. **Step 1 (stitched layouts)**: approved and built (EDIT-193); its test of the stitched against the plain galley stays the check at each egui upgrade.
8. **Accessibility in a window** (2026-12-01): a screen reader that reads only the slice is **acceptable for now**. The limit goes into the user guide when the window is switched on; an accessibility tree of the whole note is #914.

More from 2026-12-08: the **whole text stays in memory**, only the format, the layout and the resolving of links are limited to the
window. **What counts is the current view, not the cursor.** Work for text outside the view may come later (100 ms is fine) but is never
repeated for text that did not change, and a test that counts work guards that. An edit that reaches further (an opened code fence)
is worked out block by block until the state is the same as before.

## Step 3, part A: the block table (2026-12-08)

`block_cuts.rs` is the one cut rule (EDIT-230), a forward scan over lines that `format::cuts` and the table both read; it reads forward,
so an opener (`$$`, `%%`, `<!--`, `<div align>`) asks whether a closer follows, with the parsers' own rules, and one that is never closed is text, so the cuts are exactly those of a scan of the whole text that finds formulas, comments and wrappers first (review of 2026-12-08: a formula typed near the top of a long note must not make the rest of it one block).
The block table keeps for each block what its lines hold of closers and which of its openers found none, so the question is a lookup, and an edit that adds or removes a closer reads again from the opener above that it may change. `note_blocks.rs` is the table (EDIT-231 to EDIT-236): per block its bytes,
chars, line breaks, cut state, a stable name and a height, in chunks of at most 256 blocks with their sums, so an edit changes
the blocks it touches and a lookup adds up a few chunks; an edit reads again only the blocks the changed lines touch and goes on until
a cut and the state agree with the old ones. The window, the pins and the rule for a cursor far from the view are in its module doc. It has
no user in the editor yet (it is compiled for the tests only); the editor lane wires it in.

## Alternatives not taken

- **An own text widget** (B above): too large and too risky for the base of typing.
- **Cut the long note into several `TextEdit`s, one per block**: simple, but a selection, a
  cursor movement or an IME composition cannot cross widgets, and every key at a block edge becomes a
  focus change; the same problems as B with less of the control.
- **Layout on a thread**: the galley must be there in the frame that types the key, or the text lags
  behind the key.
- **Skipping the layout for text outside the clip rect, inside one `TextEdit`**: egui lays the whole
  job out before it knows the clip; the culling the tessellator does is after the work.
