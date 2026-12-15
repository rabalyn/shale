# ADR-0082: The shape catalogue: shapes are data in sets of files that Shale loads, shows and searches

- **Status**: Accepted (2026-12-15, the owner, on #1354 / #1427): the design; decided while writing and still to be confirmed by the owner: that Shale loads the sets (decision 1), the lists of port kinds and roles and the fit rule (decision 4), the limits (decision 9)
- **Date**: 2026-12-15
- **Specs**: SHAPE-001 to SHAPE-028 ([`docs/spec/shapes.md`](../spec/shapes.md)); EXT-127 ([`docs/spec/addon-api.md`](../spec/addon-api.md)) is the precedent; DRAW-001, DRAW-003, DRAW-009 ([`docs/spec/features.md`](../spec/features.md))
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
