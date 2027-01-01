# ADR-0082: The shape catalogue: shapes are data in sets of files that Shale loads, shows and searches

- **Status**: Accepted (2026-12-15, the owner, on #1354 / #1427), with the points decided while writing: that Shale loads the sets (decision 1), the lists of port kinds and roles and the fit rule (decision 4), the limits (decision 9)
- **Date**: 2026-12-15
- **Amended**: 2026-12-24 (#1427, #1642) and 2026-12-28 (#1743), see the amendments at the end; where they differ from the decisions below, they hold
- **Specs**: SHAPE-001 to SHAPE-064 ([`docs/spec/shapes.md`](../spec/shapes.md)); EXT-127 ([`docs/spec/addon-api.md`](../spec/addon-api.md)) is the precedent; DRAW-001, DRAW-003, DRAW-009 ([`docs/spec/features.md`](../spec/features.md))
- **Issues**: #1427 (this decision), #1354 (the epic), #1426 (groups in the Excalidraw editor), #1356 (the format-neutral drawing canvas), #1118 (size goal)
- **Builds on**: [ADR-0001](0001-spec-driven-development.md), [ADR-0068](0068-note-templates-and-capture.md) (templates shipped by an add-on), [ADR-0077](0077-addon-sdk-and-two-classes.md)

## Context

The epic #1354 brings drawn diagrams to Shale in two editors: draw.io boards and the Excalidraw editor (DRAW-001). The owner wants
shapes that we make ourselves, above all the Extron devices (the first round is 22 devices of the families NAV, XTP, DTP and SMD,
with article numbers and variants) and a network and IT set (switch, router, firewall, access point, server, rack, patch panel),
and also flowchart, UML, ER and general shapes. They must be usable in both editors, extensible by a person without a release,
ordered by family, and easy to browse and search while drawing.

Three facts shape the decision:

- A device is data: a name, an article number, a link and ports with a kind, a direction and a side. Nobody should have to draw it.
- An add-on may not read the vault (EXT-025), and the shapes must work in the Excalidraw editor too, which is part of Shale itself.
- Base Shale stays as small as possible (#1118), so the sets cannot be built into it.

## Decision

### 1. The host loads the sets; the add-on only carries them

A shape set is pure data. Shale reads, validates and lists it; no add-on process runs for it. An add-on package names its sets in
`manifest.toml` as `[[shape_sets]]`, the way it names note templates as `[[templates]]` (EXT-127): the same key rules, the same
untrusted text, a bad entry refused with a message while the others stay. The draw.io add-on ships the Extron, network, general,
flowchart, UML and ER sets. Base Shale ships none. A **vault set** in `.shale/shapes/` works without any add-on and travels with the
vault. No new crate: `toml` is already a dependency.

### 2. Order by family

The folders are the order: `set / family / shape file`. Nothing is registered in code. A new device is one file, a new family one
folder, a new vendor one set.

```
shapes/
  extron/            set.toml (name, version, licence, source)
    nav/             family.toml (title, order; optional)
      nav-sd-501.toml
    xtp/  dtp-crosspoint/  dtp-tx-rx/  smd/
  network/           switching/  wireless/  security/  servers/  rack/
  flowchart/  uml/  er/  general/
```

The id of a shape is its path without the extension, for example `extron/nav/nav-sd-501`. Its characters are `a-z`, `0-9` and `-`
(and `/` between the parts). It is stable once released; when a shape moves, `aliases` lists its former ids. The repository keeps a list of the released ids, and the check of the shipped sets fails when one is neither a shape nor an alias. The full key is prefixed
by where the set comes from (an add-on's id, or the vault), so a vault set never replaces a shipped one with the same name: both are
listed.

### 3. The format

A shape is a TOML file with `format = 1`. A file with a newer number is listed as "needs a newer Shale" and not loaded. Unknown keys
are ignored, and an unknown port kind is drawn neutrally, so a newer set still opens in an older Shale. An example (the ports are
an example only; the real ones come from the spec sheet):

```toml
format = 1
name = "NAV SD 501"
title = "1G HDMI, Ethernet, USB scaling decoder"
url = "https://www.extron.com/product/navsd501"
role = "decoder"
status = "unknown"
keywords = ["av over ip", "receiver"]
source = "NAV brochure 68-3341-01 rev. B2, 2023-03"

[[variants]]
article = "60-1525-03"

[[ports]]
id = "hdmi-out"
kind = "hdmi"
dir = "out"
side = "right"
label = "HDMI"

[[ports]]
id = "nav"
kind = "ethernet"
dir = "both"
side = "left"
label = "NAV 1G"
```

- `role` is from a fixed list in Shale (decision 4; it feeds a filter). `status` is `current`, `retired` or `unknown`.
- `variants` holds colours, fibre types and power options, each with its article number.
- A modular frame (the XTP CrossPoint frames) has `slots`; a slot has `id`, `label` and `takes`, a name such as `xtp-board`. A board is a shape of its own with `fits` and the same name.
- The look is `body`, a template (`box`, `rack-1u`, `rack-2u`, `wallplate` and so on), or an `outline` with paths for shapes such as
  a cloud or a cylinder.
- **Generated body.** Nobody has to draw a device. The body is made from the data: the name on top, the article number below, the
  ports along their sides in file order, the size following from the number of ports. It is deterministic: the same input gives the
  same geometry. Port ids do not change when a file's ports are reordered, so connections hold.

### 4. Port kinds

The kinds are one fixed list in Shale: hdmi, displayport, dvi, vga, sdi, usb, ethernet, fibre-mm, fibre-sm, xtp, dtp, audio-analog, audio-digital, speaker, rs232, ir, relay, contact, power, other. Each has a label and a theme colour. The colour is never the only sign: the label
is always drawn or in the tooltip. `dtp` covers DTP, DTP2 and DTP3; NAV and Dante are `ethernet` or fibre ports, told apart by the
label; for `usb` the `out` side is the host (computer) side; for `power` `out` supplies. A connector that can be one of two kinds is
entered as two ports.

The roles are one fixed list too: encoder, decoder, transmitter, receiver, matrix, switcher, scaler, player, recorder, amplifier, audio-processor, control-processor, control-panel, display, projector, camera, microphone, loudspeaker, plate, board, manager, switch, router, firewall, access-point, server, storage, rack, patch-panel, virtual-machine, cloud, symbol, other. A missing or unknown role is read as `other`.

A kind or a role is added without a new format number and is never renamed or removed.

Which kinds fit each other is decided by kind plus direction: an `out` with an `in`, and `both` with any. `other` and an unknown kind
fit nothing, so they are never offered. This rule serves the cable offer only; the port-kind chip of the search filters by kind,
whatever the direction.

### 5. One shape, two outputs

- **draw.io:** one cell with named connection points, one per port.
- **Excalidraw:** a group of ordinary elements, each port its own small element so that arrows bind to it (DRAW-003). The element
  that draws the outline of the body carries the device page as its `link` and, in `customData`, the shape id, the article number and
  the version of the set. The file
  stays valid for excalidraw.com and the Obsidian plugin (DRAW-001). This needs groups in the Excalidraw editor (#1426).

### 6. Copy, not reference

An inserted shape is a copy; a board is complete without the catalogue, and without the add-on a board that holds such shapes still
opens and can be edited. "Update shapes" is explicit, per shape and undoable. It keeps the connections to ports that still exist and
names those that do not. Opening a board changes nothing (DRAW-009).

### 7. Browse and search

- A **panel** beside the board, in both editors: a search field, then *On this board*, *Recent*, *Favourites*, then the tree set >
  family > shapes with small previews. Families fold; sets can be hidden.
- **Search** goes over name, title, article number, family, role, keywords, port kinds and the body template. A typed word matches the
  start of a word in these fields, or any part of an article number; letter case is ignored. Every typed word must match, so `nav dec`,
  `60-1525` and `wallplate hdmi` find their devices. Hits are grouped by family. Chips filter by set, role and port kind.
- A key opens the same search as a **picker at the pointer**; Enter inserts there, and the key again offers the last shape first.
- A **cable dropped on empty canvas** offers the shapes with a fitting port and connects the chosen one.
- Fold state, favourites and recent shapes are per-person state, never written into a set. The code reuses the `registry` (the sets),
  `palette` and `name_match` (normalising and scoring), `picker`, and `virtual_list` (the panel); see `docs/shared-modules.md`.

### 8. Extending from Shale

*Save selection as shape*, a *New device* form (name, article number, link, ports as rows, with a live preview) and *Duplicate* write
a shape file. They write only into vault sets, through the vault's safe write (DATA-004), and never overwrite an existing file
(DATA-013). Shipped sets are read-only.

### 9. Sets are untrusted data

A set can come from another person, so it is parsed as hostile input: no scripts, no includes, no remote pictures; symbolic links
and paths that leave the set folder are refused; names and labels are plain text with control and direction characters removed;
links are only `http` and `https`, are shown, and are opened only on a click. Limits: 5,000 shapes per set, 64 KiB per file, 256
ports and 64 slots per shape, 2,000 outline points, 200 characters per label, 1,000 per other text, 64 keywords. A broken file is
reported with file, line and reason and never hides the others. Loading runs off the UI thread and is cached until files change.

### 10. Vendor devices and checks

Vendor devices are drawn by us from public specs. The name and the article number are text only; there are no logos and no vendor
artwork. `source` is required for a device with an article number, and no port is entered that the source does not show. A test
checks every shipped set: every file parses, ids, aliases and port ids are unique, article numbers are unique across a set, and
`source` is present.

## Alternatives considered

- **draw.io stencil and `mxlibrary` files.** They carry one format's shape language, with no ports that have kinds and no article
  numbers, and they would tie the Excalidraw editor to draw.io. Importing them stays possible in phase 4.
- **Shapes in code.** No one could extend them without a release, and base Shale would grow (#1118).
- **A picture or SVG per device.** No ports, no theme colours, and it needs vendor artwork.
- **One big file per vendor.** Merge conflicts, and one mistake hides everything.
- **The add-on loads the shapes at run time.** An add-on cannot read the vault (EXT-025), it needs a process per palette, and it
  cannot serve the Excalidraw editor.

## Consequences

- A new device, family or vendor needs no change of code. The first sets are data and tests, not Rust.
- The loader, the validation and the generated bodies are in Shale; the add-on holds files only. Both editors share one catalogue.
- Wrong or missing data in a shipped set is a data bug with a `source` to check against; the check of decision 10 catches the
  structural ones.
- The Excalidraw side waits for groups (#1426). The draw.io side comes first.
- Order of work: phase 0 this ADR and its spec rows; phase 2 the loader and generated bodies, used by the viewer; phase 3 the panel
  and search in the draw.io editor; phase 4 the Extron and network sets, the panel in the Excalidraw editor, vault sets, the form and
  the cable offer.

## Not decided here

- The add-on API for file formats, the display list and the edit operations: a separate ADR, also phase 0.
- Import of `mxlibrary` files and of libraries from an address (phase 4).
- Sharing sets between people.

## Amendment 2026-12-24: the panel, typed ports, suggestions, own shapes, replacing

Issues: #1427, #1642. The editor itself (one drawing editor for both file types) is the amendment of ADR-0083 of the same day.

### Decided by the owner

1. **The panel shows no bare icons.** Each shape has its picture, name, one-line description and ports with type and direction. The tree is library, family, shape; every level folds and a whole library can be switched off. Search stays (SHAPE-018, SHAPE-019).
2. **Ports are drawn on the shape** with label and type. A selected port or device puts the fitting shapes on top ("Fits ..."), across the libraries switched on. The others are greyed but stay usable. Types help and never forbid; no warnings pop up (SHAPE-029, SHAPE-037, SHAPE-038).
3. **Common IT, audio, DMX and KNX equipment** stands beside Extron as general shapes whose ports can be changed on the placed shape (SHAPE-039, SHAPE-040).
4. **Suggested cables** only for the selected device, dimmed, inserted by double click, never written, exported or printed (SHAPE-041, SHAPE-042).
5. **Own shapes and libraries** in the vault: a known icon or a loaded SVG, ports marked where they sit, properties of the shape and of each port (SHAPE-045).
6. **"Turn into a device"** for ordinary elements and for library shapes (replace), for example an XTP installation upgraded to NAV; afterwards the ports are compared and there are actions for what does not fit (SHAPE-055 to SHAPE-063).

### Proposed by the orchestrator, shown to the owner

- **Ports** (replaces parts of decisions 3 and 4): new kinds `dmx`, `knx`, `hdbaset`; a port may have several modes (some DTP CrossPoint 4K outputs: DTP, XTP or HDBaseT) instead of being entered twice; it may also work with another kind or generation, with a note (DTP3 with DTP up to 4K at 30 Hz); HDMI and DVI fit "with adapter"; Dante and NAV are network ports with a protocol label; DMX runs out to in with thru; KNX is a bus; a port takes one cable or several; a port may have a free position in the picture. A fit means plausible only (SHAPE-009 to SHAPE-011, SHAPE-030 to SHAPE-036).
- **Suggestions:** none for a taken port unless it takes several; the nearest candidate, the others when the port is selected; "Connect all"; a keyboard way; one undo step (SHAPE-043, SHAPE-044).
- **Own shapes:** start from a copy of a shipped one; shipped sets stay read-only; ports snap to the edge but may sit anywhere; duplicate a port; description, link, keywords; an unknown type is `other` with a label. A loaded SVG passes the SVG safety of `src/svg_safe.rs` and is embedded in the drawing. Only Shale writes the files, through the safe write, a new shape never over an existing file (SHAPE-023, SHAPE-045 to SHAPE-049).
- **Storage** (replaces decision 5): a label on the device (shape id, article number, set version) and a new one per port (port id, kinds, direction, cables). Excalidraw: `customData` on the elements of one group; cables are the normal bindings to the port elements. draw.io: a device cell with a child cell per port instead of one cell with invisible connection points, the labels as cell properties, cables as normal edges. No Shale data on cables. Detection is by labels only (SHAPE-014, SHAPE-015, SHAPE-050 to SHAPE-054).
- **Replace:** keeps place, name, text, group and links; one device, the selection, or all of a kind on the board (with a page scope in draw.io); cables move by kind and direction, then label, then order, and are judged after all replacements; nothing is removed by default; a preview first; one undo step (SHAPE-055 to SHAPE-063).

### Added while writing the rows, not yet shown to the owner

- A device is not inserted into an Obsidian `.canvas`, which cannot keep labels and groups (SHAPE-054).
- What is kept of a loaded SVG is a picture Shale writes anew from what it read, never the file's own bytes: `src/svg_safe.rs` checks what Shale reads and does not clean a text for other programs (SHAPE-048).
- Changing the ports of a placed general shape is one undo step (SHAPE-040); a suggestion makes no undo step and no unsaved change (SHAPE-042).
- An own shape can be edited again after saving; a file that changed on disk meanwhile is not overwritten (SHAPE-023).
- "Update shapes" treats the cables of ports that are gone as a replacement does (SHAPE-017).

### Boards in the slots of a frame, confirmed by the owner on 2026-12-27 (#1721)

A frame is drawn with its slots; a board is chosen per slot, the fitting ones first and the others greyed but usable; its ports come onto the frame, named with the slot. Changing a board is a replacement for the cables of that slot only. The drawing keeps the board per slot (SHAPE-066 to SHAPE-072).

### Round-trip tests

Part of done (SHAPE-064). Proposed way, to be settled in its issue:

- **In the normal tests:** fixtures that each of draw.io, Excalidraw and the Obsidian plugin has saved after a change (made once by hand, with the program version recorded), read by Shale and checked for devices, ports and cables. No program is needed to run them; they prove the past version only.
- **For new versions:** a separate job with pinned copies that opens, changes and saves a drawing: Excalidraw's and draw.io's web code in a headless browser. The Obsidian plugin needs Obsidian itself and may stay a manual step with a saved fixture. Whether each can be scripted is not yet checked.

## Amendment 2026-12-28: the board model is independent of the file format (#1743)

The owner's rule: the data design of shapes, ports, cables and device details "MUST be independant of the view/editor". The catalogue was so from
the start; what is found on a board was not, because its types stood beside the code that reads Excalidraw. It becomes three layers (SHAPE-097 to SHAPE-101):

- **The model and all rules** in `src/shapes/`: devices, ports, slots, cables and labels as plain data, without a format, a window or JSON.
- **A format** reads its file into the model and carries out steps of requests in the terms of the model. It alone knows groups, parents, bindings and where a label is stored.
- **The editor and the panels** use the model and that interface.

A step is plain data and promises no result at once, because draw.io files are edited by an add-on in another process that answers later. The alternative, that the
editor calls the format item by item, would have been simpler for Excalidraw and would not work for draw.io.

Because the answer can come later, a step carries the state it was planned on, and a file that has changed since refuses it. Checking only whether its items still exist was
not enough: an item can exist and mean something else by then.

A board holds all pages of a file, not one board per page: a replacement on all pages is one step and one undo.

A handle is what a format calls an item. Other programs give new ids on a copy, so a handle is never kept: the vault and inventories know devices by the id of their details or their
address, ports by slot and port id, cables by their two ends.

A made-up board in memory is the second implementation from the first day. It keeps the rules honest before draw.io arrives, and a common set of tests that every
format passes replaces trust by a check.
