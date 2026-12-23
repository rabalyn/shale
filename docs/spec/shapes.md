# Spec: the shape catalogue (SHAPE)

**IS NOW** = true of the code today · **SHOULD BE** = agreed target.
Format: [ADR-0001](../decisions/0001-spec-driven-development.md). Decision: [ADR-0082](../decisions/0082-shape-catalogue.md). Issues: #1427 (this spec), #1354 (the epic), #1426 (groups in the Excalidraw editor).

A shape is a TOML file in a set of shapes that Shale loads, validates, lists and searches; an add-on only carries sets (SHAPE-001), as it carries note templates (EXT-127). All rows are `SHOULD BE`: nothing is built yet. The add-on API for file formats and edit operations is a separate decision. Rows that need groups in the Excalidraw editor name #1426.

## Sets, ids and the format

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| SHAPE-001 | **A package names its shape sets as `[[shape_sets]]` in `manifest.toml`** (the way `[[templates]]` of EXT-127 does; extends EXT-009). Fields: `id` (one part of a key, 1 to 48 characters of `a-z`, `0-9`, `-`, `_`, starting with a letter or digit, unique in the package: the key rules of EXT-043), `name` (plain text, at most 80 characters) and `dir` (a folder of the package). The host reads the set; no add-on process runs for it. A bad entry is refused with a message that names it and the others stay. An older Shale ignores the table. Base Shale ships no set. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-002 | **Sets come from two places and stand side by side.** An add-on's sets and the vault's own sets in `.shale/shapes/` have the same format. The full key of a set is prefixed by its origin (the add-on's id, or the vault), so a vault set never replaces a shipped one of the same name; both are listed. A vault set works without any add-on. Vault sets stay in the vault, also when it lies in a synced folder: they are the person's content and travel with it, unlike `state.json` (NET-016). The change that builds this adds `shapes/` to VAULT-004. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-003 | **The folders are the order**: `<set>/<family>/<shape>.toml`. A set has a `set.toml` (name, version, licence, source) and a family may have a `family.toml` (title, order; optional). A family without one is titled by its folder name. A new shape is one file, a new family one folder, a new set one folder; nothing is registered in code. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-004 | **The id of a shape is its path without the extension** (`extron/nav/nav-sd-501`), made of `a-z`, `0-9`, `-` and `/`; a file name with any other character is refused with its reason. `aliases` in a shape file lists its former ids, and a lookup by an alias finds the shape. The repository keeps a list of the released ids of the shipped sets, and the check of the shipped sets (SHAPE-028) fails when one of them is neither the id of a shape nor an alias. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-005 | **A shape file is TOML with `format = 1`.** A file with a newer format number is listed as "needs a newer Shale" and not loaded. An unknown key is ignored. A port of an unknown kind is drawn neutrally. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-006 | **The fields of a shape**: `format`, `name`, `title`, `url`, `role` (SHAPE-007), `status` (`current`, `retired` or `unknown`; a missing or other value is `unknown`), `keywords`, `aliases`, `source`, `variants`, `slots`, `fits`, `ports` (SHAPE-009) and the look (`body` or `outline`, SHAPE-012). A file without `name` is refused with its reason. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-007 | **The roles** are one fixed list in Shale, used by the filter: encoder, decoder, transmitter, receiver, matrix, switcher, scaler, player, recorder, amplifier, audio-processor, control-processor, control-panel, display, projector, camera, microphone, loudspeaker, plate, board, manager, switch, router, firewall, access-point, server, storage, rack, patch-panel, virtual-machine, cloud, symbol, other. A missing or unknown role is read as `other`. A role is added without a new format number and is never renamed or removed. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-008 | **Variants and slots.** `variants` is a list of entries with an `article` number (colours, fibre types, power options of one device). A modular frame has `slots`; a slot has `id`, `label` and `takes`, a name such as `xtp-board`. A board has `fits` with the same name and goes into a slot whose `takes` is that name. #1354 #1427 | SHOULD BE | — | — |

## Ports

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| SHAPE-009 | **A port has `id`, `kind`, `dir` (`in`, `out` or `both`), `side` (`left`, `right`, `top` or `bottom`) and `label`.** Port ids are unique in a shape; a file that repeats one is refused with its reason. Each kind has a label and a colour of the theme; the colour is never the only sign, because the label is drawn or shown in the tooltip. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-010 | **The port kinds** are one fixed list in Shale: hdmi, displayport, dvi, vga, sdi, usb, ethernet, fibre-mm, fibre-sm, xtp, dtp, audio-analog, audio-digital, speaker, rs232, ir, relay, contact, power, other. `dtp` covers DTP, DTP2 and DTP3. NAV and Dante are `ethernet` or fibre ports, told apart by the label. For `usb` the `out` side is the host (computer) side; for `power` `out` supplies. A connector that can be one of two kinds is entered as two ports. A kind is added without a new format number and is never renamed or removed. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-011 | **Two ports fit when their kinds are the same and their directions allow a cable** (an `out` with an `in`, and `both` with any). The kind `other` and an unknown kind fit nothing, so they are never offered. This rule serves the cable offer (SHAPE-021) only; the port-kind chip of the search (SHAPE-019) filters by kind, whatever the direction. #1354 #1427 | SHOULD BE | — | — |

## The look

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| SHAPE-012 | **The body is generated from the data**: the name on top, the article number below, the ports along their sides in file order, the size following from the number of ports. `body` picks a template (`box`, `rack-1u`, `rack-2u`, `wallplate`); an `outline` with paths is for shapes such as a cloud or a cylinder. The same input gives the same geometry. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-013 | **A port keeps its id when the ports of a file are reordered**, so a connection to it holds after the file changes its order. #1354 #1427 | SHOULD BE | — | — |

## One shape, two outputs, and the copy

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| SHAPE-014 | **In a draw.io board a shape is one cell with a named connection point per port**, and it carries the shape id, the article number and the version of its set. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-015 | **In the Excalidraw editor a shape is a group of ordinary elements** (DRAW-001), each port its own small element so that an arrow binds to it (DRAW-003). The element that draws the outline of the body carries the device page as its `link` and, in `customData`, the shape id, the article number and the set version. The file stays valid for excalidraw.com and the Obsidian plugin. #1354 #1426 #1427 | SHOULD BE | — | — |
| SHAPE-016 | **An inserted shape is a copy.** A board is complete without the catalogue and without the add-on: it opens, draws and can be edited, but a new shape of that set cannot be inserted. A later change of a set does not reach a board. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-017 | **Update shapes is explicit.** It offers the newer version per shape, applies it only on the person's choice, and is one undo step. Connections to ports that still exist are kept; the ports that are gone are named. Opening a board changes nothing (DRAW-009). #1354 #1427 | SHOULD BE | — | — |

## Browse and search

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| SHAPE-018 | **The shape panel** sits beside the board. From the top: a search field; *On this board*, *Recent* and *Favourites*; the tree of set, family and shapes with small previews. Families fold; a set can be hidden. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-019 | **Search** goes over name, title, article number, family, role, keywords, port kinds and the body template. A typed word matches the start of a word in these fields, or any part of an article number; letter case is ignored. Every typed word must match (`nav dec`, `60-1525` and `wallplate hdmi` find their devices). Hits are grouped by family. Chips filter by set, role and port kind. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-020 | **A key opens the same search as a picker at the pointer.** Enter inserts the shape there; the key pressed again offers the last inserted shape first. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-021 | **A cable dropped on empty canvas offers the shapes with a fitting port** (SHAPE-011) and connects the chosen one to the cable's end. #1354 #1426 #1427 | SHOULD BE | — | — |
| SHAPE-022 | **Fold state, favourites, hidden sets and recent shapes are per-person state**, kept by Shale and never written into a set. #1354 #1427 | SHOULD BE | — | — |

## Extending from Shale

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| SHAPE-023 | **Save selection as shape, the New device form and Duplicate write a shape file, and only into a vault set**, through the vault's safe write (DATA-004), and never over an existing file (DATA-013). Shipped sets are read-only. #1354 #1427 | SHOULD BE | — | — |

## Untrusted data, limits and shipped sets

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| SHAPE-024 | **A set is read as hostile input.** It holds data only: no scripts, no includes, no remote pictures. A symbolic link, and a path that leaves the set folder, is refused. Names and labels are plain text with control and direction characters removed. A link is only `http` or `https`, is shown, and is opened only on a click. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-025 | **Limits**: 5,000 shapes per set, 64 KiB per file, 256 ports and 64 slots per shape, 2,000 outline points, 200 characters per label, 1,000 characters per other text, 64 keywords. A file or entry over a limit is refused with the reason, and the others stay. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-026 | **A broken file is listed with its file, line and reason and never hides the others.** Loading runs off the UI thread, and the result is cached until a file of the sets changes. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-027 | **A device made by us is drawn from public specs**: the name and the article number are text only, with no logo and no vendor artwork. `source` is required for a device with an article number, and no port is entered that the source does not show. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-028 | **A test checks every shipped set**: every file parses, ids, aliases and port ids are unique, article numbers are unique across the set, every device with an article number has a `source`, and every released id is a shape or an alias (SHAPE-004). #1354 #1427 | SHOULD BE | — | — |
