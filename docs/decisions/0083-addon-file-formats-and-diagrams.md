# ADR-0083: The add-on API for file formats and diagrams: the add-on knows the file, Shale paints, edits, checks and writes

- **Status**: Accepted (2026-12-15; the owner asked for it and confirmed the six points under "Confirmed by the owner")
- **Date**: 2026-12-15
- **Specs**: EXT-340 to EXT-395, EXT-470 to EXT-476 (EXT-378 to EXT-387: the view-only tab, #1438; EXT-388, EXT-389, EXT-470, EXT-391 to EXT-395: embeds and exports, #1439; EXT-471 to EXT-476: the links and texts of diagrams in the index, #1439) ([`docs/spec/addon-api.md`](../spec/addon-api.md), SHOULD BE except EXT-368 to EXT-375, the painter, and the view part of the host's sessions (EXT-340, EXT-341, EXT-345, EXT-348, EXT-376, EXT-377), which are IS NOW); EXT-220 to EXT-227 are the precedent; DRAW-001, DRAW-006, DRAW-009, DRAW-016, DRAW-017 ([`docs/spec/features.md`](../spec/features.md))
- **Issues**: #1428 (this decision), #1354 (the epic), #1356 (the format-neutral drawing canvas), #1427 (the shape catalogue), #1046 (the sandbox on Windows), #1118 (size goal)
- **Builds on**: [ADR-0001](0001-spec-driven-development.md), [ADR-0056](0056-addon-api-source-protocol.md) (the protocol; no webview), [ADR-0073](0073-engine-contribution-point.md) (the engine contribution point: the nearest precedent), [ADR-0077](0077-addon-sdk-and-two-classes.md), [ADR-0079](0079-text-encodings.md) (the original goes to the trash before Convert), [ADR-0082](0082-shape-catalogue.md) (shapes and ports)

## Context

The epic #1354 brings drawn diagrams to Shale. Excalidraw is built in (DRAW-001). The owner also wants draw.io boards (`.drawio`,
`.dio`, `.drawio.svg`, `.drawio.png`), and other formats may follow. Base Shale must stay as small as possible (#1118),
so a draw.io reader and writer cannot be built into it, and ADR-0056 forbids a webview, so draw.io itself cannot run in Shale. The
shape catalogue (ADR-0082) already says that shapes are data and that "the add-on API for file formats, the display list and the
edit operations" is a separate decision. This is that decision.

Three facts shape it:

- A draw.io file is XML, often compressed, with many details (styles, ids, compression per page, unknown elements). Whoever
  writes it back must keep what it does not understand, or a person loses diagrams.
- An add-on is untrusted and runs in a sandbox with no vault access (EXT-020, EXT-031). It cannot paint, and it must not write
  the vault itself.
- A message is at most 1 MiB (EXT-003), and a diagram can have thousands of items. A drag must not wait for a helper.

The principle of the decision: **the add-on knows the file format, Shale knows the person and the vault.** The add-on parses the
file, answers edits and returns the file. Shale paints, handles mouse and keys, keeps undo, checks every answer and is the only
one that writes.

## Decision

### 1. A file type belongs to an add-on: `[[file_formats]]` in the manifest

A package names its file formats in `manifest.toml`, the way an engine is named (EXT-220). Fields: `id` (key `<addon-id>/<id>`,
EXT-043), `name` (plain text, at most 80 characters), `kind` (only `"diagram"` is known), `suffixes`, `read_only_suffixes` (a
subset), `new_suffix` and `menu_label` (both optional: "New draw.io diagram"), `external_name` (optional: the label of the
open-with button, "draw.io") and `limits` (each with a ceiling set by the host). The draw.io add-on claims `.drawio`, `.dio`,
`.drawio.svg` and `.drawio.png`, the last one read-only.

- The longest suffix wins. A suffix that Shale opens itself (`.md`, `.excalidraw`, `.canvas`, `.svg`, `.png` and so on) is refused
  alone; a two-part suffix that ends in one (`.drawio.svg`) is allowed. A suffix that two add-ons claim stays with the first; the
  second is refused with a message that names both.
- An unknown `kind` or a limit over its ceiling makes the manifest invalid with a message that names the field. A host that does not
  know the table ignores it.
- The host registers the format from the manifest. No add-on is named in `src/`.

### 2. The methods, protocol feature `diagrams`

The methods are used only when both sides list the feature (EXT-004) and they change only by adding. All calls go from the host to
the add-on. Files travel as handles (EXT-003): an input folder that the helper reads, an output folder that it writes, as for an
engine (EXT-222, EXT-224).

- `diagram/open {session, format, file, new}` gives `{pages: [{id, name}], read_only: reason or null, notes: [text], revision}`;
  `new: true` makes an empty diagram.
- `diagram/page {session, page}` gives the handle of the page's display list (JSON).
- `diagram/edit {session, revision, page, ops}` gives `{revision, changed, inverse}`; `changed` is a handle to the changed items and
  the removed ids, `inverse` the ops that undo this edit.
- `diagram/save {session, revision, now, picture?}` gives the handle of the whole new file. `now` is a time the host gives, or
  null (draw.io keeps a modified time in the file); the add-on reads no clock and no random source for what it writes. With `now:
  null` it leaves the times in the file as they are, and without `picture` it leaves the picture as it is (decision 5, the way
  back).
- `diagram/index {files}` gives, per file, the texts and links of every page.
- `diagram/relink {file, renames, now}` gives the handle of the new file. It is only for files that are not open (decision 7).
- `diagram/close {session}`.

**Amended (#1435):** the first four methods are built as protocol types (`crates/shale-source-protocol/src/v1/diagram.rs`); `diagram/edit`, `diagram/save` and
`diagram/relink` come with the editing. The params name the folders, as an engine does, and `session` is an id the host gives:

- `diagram/open {session, format, in_dir, file, out_dir}` gives `{pages: [{id, name}], read_only, notes, revision}`; `file` is a plain name inside `in_dir`.
  The `new` flag comes with the editing.
- `diagram/page {session, page}` gives `{file, bytes}`: the display list is the JSON file `file` in `out_dir`, at most 64 MiB, not a field of the message.
- `diagram/index {format, in_dir, files}` gives `{files: [{file, pages: [{id, name, texts, links}], error?}]}`.
- `diagram/close {session}` has no answer field.

### 3. The display list: what the add-on returns to be painted

The display list is **pure data** in the protocol crate, with no I/O (EXT-073). It holds, per page: id, name, size, background and
layers (id, name, visible, locked), and the items in paint order.

- An **item** has id, parent, layer, bounds, rotation and a kind (`shape`, `edge`, `container`, `picture`, `placeholder`). It
  has paths (move, line, quad, cubic, close, with fill, stroke, width, dash and alpha), texts (box, alignment, wrap, runs with
  bold, italic, underline, size and colour), a picture (a blob handle), optional ports (id, position, kind as in SHAPE-010), a link,
  a tooltip, the style values it allows to change, and what may be done with it (move, resize, connect, edit text).
- An **edge** has both ends (an item and a port, or a free point), waypoints, the route to paint and the arrowheads.
- A colour is a value or a **theme role** (text, line, surface), so a diagram with default colours follows dark mode.

**Amended (#1435):** the display list is `crates/shale-source-protocol/src/v1/display_list.rs` (`DisplayPage`, `DisplayLayer`, `DisplayItem`; `Item` was taken). Units
are page units (one unit is one point at zoom 1) with y down and rotation in degrees. `opacity` is of the item alone, `parent` carries no transform (the add-on resolves
nesting), and an item is painted as paths, picture, texts. A text may have a `rotation` and a `background` behind the text only; a picture may have a `rect`. A path command is `{"M":[x,y]}`, `{"L":[x,y]}`, `{"Q":[..4]}`, `{"C":[..6]}` or `"Z"`. A free end of an edge has no
`from` or `to` and is the first or last point of its paths. The style values an item allows to change and what may be done with it are not in the list yet; they come with
the editing.
- **Text is plain runs.** The add-on reduces HTML labels; markup never reaches the host. The host lays the text out.
- What the add-on cannot draw is a `placeholder` (a dashed box with its label). It stays in the file untouched, as an unknown
  element does in DRAW-001.
- The host validates every list: finite numbers, unique ids, parents that exist without a cycle, the limits of decision 6. A bad
  list is refused whole with the reason.

**On EXT-017.** The rule "an extension never runs drawing code and never gets a webview" stays as it is. A display list is data: the
host paints it with its own painter, as it paints a drawing. The add-on draws nothing.

### 4. Editing

- The ops are a neutral list: `move`, `resize`, `rotate`, `set_text`, `set_style`, `set_link`, `insert`, `paste`, `connect`,
  `set_end`, `set_waypoints`, `delete`, `restore`, `order`, `group`, `ungroup`, `set_parent`, `page_add`, `page_rename`,
  `page_move`, `page_delete`, `layer_set` and `relink` (with `renames`; it is not an undo step), 23 ops in all.
- One `edit` is all or nothing. It names the revision it is based on; an edit on another revision is refused.
- **The host gives the new ids**, so the same ops on the same file always give the same result (replay is deterministic).
  For the same reason `diagram/save` gets its time as `now` from the host (a time or null), and a save without an edit ignores it.
- **No round trip per frame.** During a drag the host moves the painted items itself (edges as simple previews) and sends the ops
  on release. The add-on computes the routes.
- **Inserting from the shape catalogue** (ADR-0082): the host resolves the shape and sends the outline, texts, ports and data
  (SHAPE-012, SHAPE-014, SHAPE-016). The add-on writes them so that draw.io shows the shape without Shale: an inline stencil with
  connection points, and the data as custom properties.
- **Undo is the host's.** Each step keeps the `inverse` ops the add-on answered; `restore` carries a removed part of the file back
  verbatim and is opaque to the host. 200 steps, as DRAW-006.

### 5. What is written, and when (data safety first)

- Opening, looking, switching pages or layers for viewing never changes the file (DRAW-009).
- The add-on changes only what an op touches. Unknown elements, attributes, style keys, page ids and each page's compression stay
  as read. Saving with no edit gives the same bytes.
- **Nothing is written unchecked.** The host opens the returned file in a fresh session and compares the display lists of all pages
  with the edited ones. If they differ, if the file cannot be read, if it is over a limit, or if a page or an item is missing
  that no op removed, nothing is written: the original stays, and the tab says so and keeps the edits. The check compares what is
  shown, so it cannot see the loss of data that the add-on does not show (an unknown attribute). The add-on's own reader reads
  both sides, so a misreading that is the same both times passes too. That is covered by the way back (below), by the add-on's own
  round-trip tests against sample files and by the copy in the trash (below).
- Then the vault's safe write (DATA-004), checked against the fingerprint of the file as it was opened (DATA-003, DATA-022). A file
  changed on disk with no edits in the tab is reloaded. With edits, the edited version is written to `Name (conflict …).ext`, the
  other program's version stays at `Name.ext`, and a program that writes between the check and the replace is found too.
- **Bytes that Shale did not write itself are never replaced without a copy.** The host keeps, in its app data and not in the vault,
  the fingerprint of what it last wrote to each diagram file. Whenever the bytes it is about to replace do not have that
  fingerprint, exactly those bytes go into the vault's trash first (`Vault::trash_bytes`, as Convert does in ADR-0079); if that
  fails, nothing is written. A missing entry (another computer, a lost list) counts as "not ours". This is so because the person
  may edit the file in draw.io after a first backup, also a file Shale created, and that version must be kept too. The rule applies
  to every write, also to a relink. A file edited in another program between two writes of Shale gets a second copy; two writes of
  Shale in a row get none.
- **The way back gives the original bytes.** Before a write that needs a trash copy by the rule above, the host opens the base
  bytes in a separate session, applies the unsaved edits and then their `inverse` ops in reverse order, calls `diagram/save` with
  `now: null` and no `picture`, and compares the result with the base bytes. If they are not byte for byte the same, nothing is
  written, the original stays, the edits are kept and the tab says so. For this the add-on, with `now: null`, leaves the times as
  they are; without `picture` leaves the picture as it is; and writes a page whose XML text is the same as it was read with its
  original bytes, also when it is compressed (it compares the text, never a parsed model, and does not recompress). It finds
  data that an edit dropped without putting it into the inverse. It does not find data that is dropped in the edited file but
  carried in the inverse; for that the trash copy remains. It costs one more open and save, only on such writes, off the UI
  thread. It does not apply to `diagram/relink`, because a rename is not always reversible; the trash copy does. An op `relink`
  among the unsaved edits is left out of the way back, and the other edits are checked.
- **Unsaved edits are never lost without a question** (extends DATA-009, DATA-011). A diagram is one more kind of open buffer:
  when its save failed, the tab has a red dot, trash and switching the vault refuse, and what is still unsaved at exit goes to the
  recovery folder. A drawing does this without a question. A diagram does two things more, because its unsaved edits are a list
  of ops and not a readable file. (a) Closing the last tab of a diagram, or quitting Shale, while edits could not be
  saved asks, naming the file and the number of unsaved edits: stay, or close and keep the edits for recovery. (b) The recovery
  folder gets the base bytes and the ops (data the host wrote, as versioned JSON). Opening that diagram later offers to apply them
  again when the file still has the base bytes, and otherwise makes a conflict copy as above. When Shale ends without asking (the
  system shuts down), the same recovery files are written. A file that the add-on returned and the check refused is never put into
  the vault.
- For `.drawio.svg` the host renders the picture from the display list and passes it as `picture`; the add-on puts the model into
  it. `.drawio.png` is read-only at first.
- A file is saved as drawings are today: after an edit settles, off the UI thread.

### 6. Process, crash and limits

- The helper runs in the sandbox of EXT-031 and EXT-224: its input folder read-only and its output folder, no network, no vault, no
  program. On Windows it runs in process until #1046 (EXT-107).
- It starts with the first diagram and ends when idle. One helper serves all open diagrams of a format package, one session per
  open file. Each file is copied into the input folder only when it is opened and removed on `diagram/close`. So a helper taken over
  by a hostile file can reach the diagrams that are open at that moment and nothing else of the vault; the check of decision 5
  applies to each of them.
- A call that does not answer within its limit ends the helper (EXT-225). The host restarts it, opens the bytes that the session
  was opened with (or, after a save, the bytes last saved; the host keeps them in its spool until the diagram is closed) and
  replays the unsaved ops once. It never opens what is on disk by then; when the disk has changed meanwhile, that is the conflict
  case of decision 5 at the next write. If the replay fails too, the tab turns read-only with the last picture and the reason;
  unsaved ops are never dropped silently, and the message says how many there are.
- **Limits** (host ceilings): file 32 MiB, unpacked 128 MiB, 200 pages, 20,000 items per page, 500,000 path commands per page,
  10,000 characters per text, 64 MiB of display list per page, pictures 64 MiB in all per file, 1,000 ops per edit, and 10 seconds
  per call (for `diagram/index` and `diagram/relink` per file).
- All texts are untrusted (EXT-005). A link is opened only on a click. A remote picture is never fetched; it is a placeholder.

### 7. The rest of Shale

- **Embeds and exports.** `![[x.drawio]]` shows the first page, and `#Page name` picks one. PDF and other exports paint the same
  display list. It is kept in a cache by the digest of the file and the version of the add-on.
- **Links.** `diagram/index` feeds backlinks, the graph, the Outgoing panel and search, as DRAW-016 does for drawings. A rename or
  move with "update links" on relinks a diagram that is open through its session, never around it: the op `relink` in
  `diagram/edit`, saved with the pending edits. `diagram/relink` is only for files that are not open. Both go through the write
  rules of decision 5 (for the way back see there). For a relink the check compares the display lists and the `diagram/index`
  answers before and after: they must be equal except for links whose target is named in `renames`, and those must have the new
  target. Any other difference, a missing or an extra link, writes nothing and the rename names the file as not updated (as
  DRAW-017 does for drawings).
- **Open in the external program.** "Open in <external_name>" opens the file with the system's program; Shale reloads the file when
  it changes. The program is not confined and not started by the add-on.
- **Without the add-on** (EXT-187): a `.drawio` file shows the note with the install button; `.drawio.svg` and `.drawio.png` open as
  the pictures they are; nothing is changed; a rename says which diagrams' links were not updated.

## Alternatives considered

- **A webview in the add-on that runs draw.io.** Best fidelity, but ADR-0056 refuses a webview, and so does the owner.
- **A parser in core.** The format code, its attack surface and its size would be in base Shale (#1118).
- **The whole file in and out on every edit, with no session.** The simplest and crash-proof, but it parses and sends everything on
  every edit, too slow for big files. Its good part is kept: replaying the ops gives the same state.
- **The add-on returns an SVG or a bitmap to show.** No ids, no ports, no text editing, no theme.
- **The host changes the file itself from a neutral model.** It loses everything the model does not know.
- **Undo in the add-on.** It is lost when the helper dies.
- **Trust the returned file.** One add-on bug could destroy diagrams.

## Consequences

- **Cost in core:** a painter for the display list (paths, texts, pictures, theme roles); pointer handling (select, move, resize,
  connect, edit text) on the format-neutral canvas of #1356; the validator of the display list; and the check of every write
  (decision 5). No new crate: the data types go into the protocol crate, which exists.
- A diagram file is checked once before it is written, which means reading the returned file a second time. This costs time off
  the UI thread (point 1 below). The check compares what is shown, and the add-on's own reader reads both sides; the way back, the
  add-on's round-trip tests and the trash copy carry the rest (decision 5). The way back costs one more open and save on a write
  that needs a trash copy.
- Working in turn in Shale and draw.io, or pulling changed diagrams with a sync, makes one trash copy each time Shale replaces
  bytes it did not write.
- The Excalidraw editor and the add-on formats share the canvas (#1356) and the catalogue; the painter of the display list is new. A
  second format is a new add-on with the same methods, not a change of core.
- Base Shale holds no draw.io code. Without the add-on a person loses the view and the editing of a diagram, nothing else.
- What the next phases can build on: phase 2 the draw.io add-on's reader and the viewer; phase 3 editing and the panel of ADR-0082;
  phase 4 the shape sets, libraries and `.drawio.png`. They add ops or kinds; they do not change this API.
- The EXT-266 list of four kinds (source, importer, engine, sink) names no diagram format. `[[file_formats]]` is first-party only
  (EXT-032, EXT-255) until the owner decides whether a third-party add-on may offer one. `diagrams` is one more loose feature flag,
  which folds into the numbered version at the freeze like the others (EXT-263).

## Confirmed by the owner (2026-12-15)

1. **The check before every write**: a second read of the file, off the UI thread (decision 5).
2. **Bytes that Shale did not write itself go to the trash before they are replaced**, so one copy each time another program
   changed the file in between (decision 5).
3. **Without the add-on, links in diagrams are not updated on a rename**, only reported (decision 7).
4. **The limits** of decision 6.
5. **The way back**: before Shale replaces bytes it did not write, the edits and their undo must give the original bytes, or
   nothing is written. Stricter than point 1; it can refuse a save that would have done no harm (decision 5).
6. **Closing a diagram, or Shale, with edits that could not be saved asks**; drawings do not ask today (decision 5).

## Not decided here

- Opening `mxlibrary` files and libraries from an address (phase 4).
- Other kinds than `diagram`.
- Editing of `.drawio.png`.
- Which shapes the draw.io add-on draws: that is its own spec, in phase 2.
- Automatic layout and live collaboration.
- Whether a third-party add-on may offer a file format.

## Amendment 2026-12-24: one drawing editor for Excalidraw and draw.io files (#1642)

The owner decided that `.excalidraw` and `.drawio` files are edited in **one drawing editor**, in the look of the Excalidraw
editor: the same toolbar, style panel, keys and mouse (DRAW-027). The separate tab interface of draw.io files goes. Decisions 1
to 6 stay: the add-on knows the file, Shale paints and edits, the edits are ops with the host's undo, and every write goes
through the check, the trash copy and the way back of decision 5. The reader, the writer and the save safety are not rebuilt.

- **The line between editor and file format.** The editor (tools, toolbar, style panel, keys, mouse gestures, selection,
  the text box, the bars for undo, zoom and arrangement) names no file format. It works on a document through requests in the
  editor's own words (begin a step, move, resize, drop a shape, change a style, delete, ...) and through questions about what
  is on screen (what is hit, where the boxes and line ends are, what the style panel shows). The Excalidraw document does a
  request at once in its scene. A draw.io document will turn it into the ops of decision 4, show a preview while the pointer is
  down, send the ops on release and paint what the add-on answers. The add-on still never writes into the vault.
- **The editor shows only what the open file can store** (DRAW-028). The document says which tools it takes and which parts the
  style panel has for the selected item. Pages, layers and containers appear for draw.io files only. Nothing is stored in a
  file that other programs would drop without a word.
- **A copy, never a conversion in place** (DRAW-030). "Make a draw.io copy" writes a new `.drawio` file from an Excalidraw
  drawing. The original is not changed and an existing file is never overwritten.

- **Shapes of the catalogue** (replaces the inline stencil of decision 4): a device cell with one small child cell per port,
  as the amendment of ADR-0082 of the same day says (SHAPE-014, SHAPE-050, EXT-352).

Order of work (#1642): this amendment and the rows; the Excalidraw editor separated from its format with no visible change and
no change of the written bytes (DRAW-029); draw.io connected to the editor and the old tab interface removed, with a page bar
and layers; the edits of decision 4 that are not built (lines with bends, groups, order, duplicate, rotation); the copy
command; the shape library panel (#1427, its own design).
