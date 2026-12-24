# Spec: the shape catalogue (SHAPE)

**IS NOW** = true of the code today · **SHOULD BE** = agreed target.
Format: [ADR-0001](../decisions/0001-spec-driven-development.md). Decision: [ADR-0082](../decisions/0082-shape-catalogue.md). Issues: #1427 (this spec), #1354 (the epic), #1426 (groups in the Excalidraw editor), #1642 (the one drawing editor and the library panel).

A shape is a TOML file in a set of shapes that Shale loads, validates, lists and searches; an add-on only carries sets (SHAPE-001), as it carries note templates (EXT-127). All rows are `SHOULD BE`: nothing is built yet. The add-on API for file formats and edit operations is a separate decision. Rows that need groups in the Excalidraw editor name #1426. The app calls a set a **library**. A **label** in the storage rows is the data Shale keeps on an element or cell, not the text a person reads.

## Sets, ids and the format

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| SHAPE-001 | **A package names its shape sets as `[[shape_sets]]` in `manifest.toml`** (the way `[[templates]]` of EXT-127 does; extends EXT-009). Fields: `id` (one part of a key, 1 to 48 characters of `a-z`, `0-9`, `-`, `_`, starting with a letter or digit, unique in the package: the key rules of EXT-043), `name` (plain text, at most 80 characters) and `dir` (a folder of the package). The host reads the set; no add-on process runs for it. A bad entry is refused with a message that names it and the others stay. An older Shale ignores the table. Base Shale ships no set. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-002 | **Sets come from two places and stand side by side.** An add-on's sets and the vault's own sets in `.shale/shapes/` have the same format. The full key of a set is prefixed by its origin (the add-on's id, or the vault), so a vault set never replaces a shipped one of the same name; both are listed. A vault set works without any add-on. Vault sets stay in the vault, also when it lies in a synced folder: they are the person's content and travel with it, unlike `state.json` (NET-016). The change that builds this adds `shapes/` to VAULT-004. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-003 | **The folders are the order**: `<set>/<family>/<shape>.toml`. A set has a `set.toml` (name, version, licence, source) and a family may have a `family.toml` (title, order; optional). A family without one is titled by its folder name. A new shape is one file, a new family one folder, a new set one folder; nothing is registered in code. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-004 | **The id of a shape is its path without the extension** (`extron/nav/nav-sd-501`), made of `a-z`, `0-9`, `-` and `/`; a file name with any other character is refused with its reason. `aliases` in a shape file lists its former ids, and a lookup by an alias finds the shape. The repository keeps a list of the released ids of the shipped sets, and the check of the shipped sets (SHAPE-028) fails when one of them is neither the id of a shape nor an alias. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-005 | **A shape file is TOML with `format = 1`.** A file with a newer format number is listed as "needs a newer Shale" and not loaded. An unknown key is ignored. A port of an unknown kind is drawn neutrally. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-006 | **The fields of a shape**: `format`, `name`, `title`, `description` (one line), `url`, `role` (SHAPE-007), `status` (`current`, `retired` or `unknown`; a missing or other value is `unknown`), `keywords`, `aliases`, `source`, `variants`, `slots`, `fits`, `ports` (SHAPE-009), a picture (SHAPE-045) and the look (`body` or `outline`, SHAPE-012). A file without `name` is refused with its reason. #1354 #1427 #1642 | SHOULD BE | — | — |
| SHAPE-007 | **The roles** are one fixed list in Shale, used by the filter: encoder, decoder, transmitter, receiver, matrix, switcher, scaler, player, recorder, amplifier, audio-processor, control-processor, control-panel, display, projector, camera, microphone, loudspeaker, plate, board, manager, switch, router, firewall, access-point, server, storage, rack, patch-panel, virtual-machine, cloud, symbol, other. A missing or unknown role is read as `other`. A role is added without a new format number and is never renamed or removed. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-008 | **Variants and slots.** `variants` is a list of entries with an `article` number (colours, fibre types, power options of one device). A modular frame has `slots`; a slot has `id`, `label` and `takes`, a name such as `xtp-board`. A board has `fits` with the same name and goes into a slot whose `takes` is that name. #1354 #1427 | SHOULD BE | — | — |

## Ports

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| SHAPE-009 | **A port has `id`, `kind`, `dir` (`in`, `out` or `both`), `side` (`left`, `right`, `top` or `bottom`) and `label`**, and may have a free position in the picture; without one it sits on its side. Port ids are unique in a shape; a file that repeats one is refused with its reason. Each kind has a label and a colour of the theme; the colour is never the only sign. #1354 #1427 #1642 | SHOULD BE | — | — |
| SHAPE-010 | **The port kinds** are one fixed list in Shale: hdmi, displayport, dvi, vga, sdi, usb, ethernet, fibre-mm, fibre-sm, xtp, dtp, hdbaset, audio-analog, audio-digital, speaker, rs232, ir, relay, contact, power, dmx, knx, other. `dtp` covers DTP, DTP2 and DTP3. For `usb` the `out` side is the host (computer) side; for `power` `out` supplies. A kind is added without a new format number and is never renamed or removed. #1354 #1427 #1642 | SHOULD BE | — | — |
| SHAPE-011 | **Two ports fit when they share a kind and their directions allow a cable** (an `out` with an `in`, and `both` with any); the kinds of a port are its modes (SHAPE-030) and the kinds it also works with (SHAPE-031), and adapters count (SHAPE-032). `other` and an unknown kind fit nothing. **A fit means plausible**: it promises nothing about resolution, length or power. It steers the offers (SHAPE-021, SHAPE-037, SHAPE-043, SHAPE-058); the port-kind chip of the search filters by kind, whatever the direction. #1354 #1427 #1642 | SHOULD BE | — | — |
| SHAPE-029 | **Ports are drawn on the shape with their label and type**, in every place a shape is shown on a board. #1427 #1642 | SHOULD BE | — | — |
| SHAPE-030 | **A port may have several modes** (for example an output that is set to DTP, XTP or HDBaseT). It fits each of them; one connector with modes is one port, not several. #1427 #1642 | SHOULD BE | — | — |
| SHAPE-031 | **A port may be marked as also working with another kind or generation, with a note** that says how far (for example a DTP3 port with DTP endpoints up to 4K at 30 Hz). The note is shown with the offer. #1427 #1642 | SHOULD BE | — | — |
| SHAPE-032 | **Kinds that need an adapter fit "with adapter"** (HDMI and DVI); the offer says so and lists them after direct fits. #1427 #1642 | SHOULD BE | — | — |
| SHAPE-033 | **Dante and NAV are network ports with a protocol label.** They fit any network switch; a Dante port is never suggested as the partner of a NAV port. #1427 #1642 | SHOULD BE | — | — |
| SHAPE-034 | **DMX goes from out to in**, and a thru port passes it on, so devices are offered as a chain. #1427 #1642 | SHOULD BE | — | — |
| SHAPE-035 | **A KNX line is a bus**: many devices sit on one line, so a KNX port takes several cables. #1427 #1642 | SHOULD BE | — | — |
| SHAPE-036 | **A port says how many cables it takes**: one, or several. One is the default. #1427 #1642 | SHOULD BE | — | — |

## The look

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| SHAPE-012 | **The body is generated from the data**: the name on top, the article number below, a picture when the shape has one, the ports without a position along their sides in file order, the size following from the number of ports. `body` picks a template (`box`, `rack-1u`, `rack-2u`, `wallplate`); an `outline` with paths is for shapes such as a cloud or a cylinder. The same input gives the same geometry. #1354 #1427 #1642 | SHOULD BE | — | — |
| SHAPE-013 | **A port keeps its id when the ports of a file are reordered**, so a connection to it holds after the file changes its order. #1354 #1427 | SHOULD BE | — | — |

## One shape, two outputs, and the copy

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| SHAPE-014 | **In a draw.io board a shape is a device cell with one small child cell per port, attached to it**, so names and port dots show in draw.io without Shale. The labels (SHAPE-050) are properties of these cells. A cable is a normal edge with a source and a target. #1354 #1427 #1642 | SHOULD BE | — | — |
| SHAPE-015 | **In the Excalidraw editor a shape is one group of ordinary elements** (DRAW-001), each port its own small element so that an arrow binds to it (DRAW-003). The labels (SHAPE-050) are in `customData`; the body element carries the device page as its `link`. A cable is an arrow with the normal start and end bindings. The file stays valid for excalidraw.com and the Obsidian plugin. #1354 #1426 #1427 #1642 | SHOULD BE | — | — |
| SHAPE-016 | **An inserted shape is a copy.** A board is complete without the catalogue and without the add-on: it opens, draws and can be edited, but a new shape of that set cannot be inserted. A later change of a set does not reach a board. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-017 | **Update shapes is explicit.** It offers the newer version per shape, applies it only on the person's choice, and is one undo step. Cables of ports that still exist are kept; the ports that are gone are named, and their cables are handled as in a replacement (SHAPE-060). Opening a board changes nothing (DRAW-009). #1354 #1427 #1642 | SHOULD BE | — | — |

## What a drawing keeps

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| SHAPE-050 | **The labels**: the device has the shape id, the article number and the set version; each port has the port id, its kind or kinds, its direction and how many cables it takes. A cable carries no data of Shale. The drawing is complete without the library (SHAPE-016). #1427 #1642 | SHOULD BE | — | — |
| SHAPE-051 | **Devices, ports and cables are recognised by the labels and bindings only**, never by look or text. A cable end that is only near a port is not connected. #1427 #1642 | SHOULD BE | — | — |
| SHAPE-052 | **A broken or hostile label makes that part an ordinary element**; nothing in the file is changed for it. #1427 #1642 | SHOULD BE | — | — |
| SHAPE-053 | **A port belongs to the device of its group** (Excalidraw) or its parent (draw.io), which tells copies apart. After ungrouping, or when parts are gone, what is left stays drawn as ordinary elements. #1427 #1642 | SHOULD BE | — | — |
| SHAPE-054 | **A device is inserted only into a file that keeps the labels and the groups** (`.excalidraw`, `.excalidraw.md`, `.drawio`), so not into an Obsidian `.canvas`. #1427 #1642 | SHOULD BE | — | — |
| SHAPE-064 | **Round trips are part of done**: a drawing made in Shale is opened, changed and saved in draw.io, Excalidraw and the Obsidian Excalidraw plugin, opened in Shale again, and still has its devices, ports and cables. #1427 #1642 | SHOULD BE | — | — |

## Browse and search

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| SHAPE-018 | **The shape panel** sits beside the board. From the top: a search field; *On this board*, *Recent* and *Favourites*; the tree library, family, shape. Every level folds, and a whole library can be switched off. **No shape is a bare icon**: each shows its picture, name, one-line description and its ports with type and direction. #1354 #1427 #1642 | SHOULD BE | — | — |
| SHAPE-019 | **Search** goes over name, title, article number, family, role, keywords, port kinds and the body template. A typed word matches the start of a word in these fields, or any part of an article number; letter case is ignored. Every typed word must match (`nav dec`, `60-1525` and `wallplate hdmi` find their devices). Hits are grouped by family. Chips filter by set, role and port kind. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-020 | **A key opens the same search as a picker at the pointer.** Enter inserts the shape there; the key pressed again offers the last inserted shape first. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-021 | **A cable dropped on empty canvas offers the shapes with a fitting port** (SHAPE-011) and connects the chosen one to the cable's end. #1354 #1426 #1427 #1642 | SHOULD BE | — | — |
| SHAPE-022 | **Fold state, favourites, switched-off libraries and recent shapes are per-person state**, kept by Shale and never written into a set. #1354 #1427 #1642 | SHOULD BE | — | — |

## Fitting shapes and general equipment

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| SHAPE-037 | **With a port or a device selected, the panel lists the fitting shapes on top** ("Fits ..."), across all libraries that are switched on. For a device, any of its ports counts. #1427 #1642 | SHOULD BE | — | — |
| SHAPE-038 | **Types help and never forbid.** The other shapes are greyed but can still be selected and placed, any two ports can be connected by hand, and no warning pops up. #1427 #1642 | SHOULD BE | — | — |
| SHAPE-039 | **Common equipment stands beside the Extron devices as general shapes**: IT (switch, router, firewall, server, laptop, display and so on), audio (DSP, amplifier, loudspeaker, microphone, Dante devices), light (DMX) and building control (KNX). #1427 #1642 | SHOULD BE | — | — |
| SHAPE-040 | **The number and the types of the ports of a general shape can be changed on the placed shape.** The change is in the drawing only and is one undo step. #1427 #1642 | SHOULD BE | — | — |

## Suggested cables

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| SHAPE-041 | **Cables are suggested for the selected device only**, drawn dimmed, and inserted by a double click. #1427 #1642 | SHOULD BE | — | — |
| SHAPE-042 | **A suggestion is never written to the file, exported or printed**, and it makes no undo step and no unsaved change. #1427 #1642 | SHOULD BE | — | — |
| SHAPE-043 | **A suggestion goes to a fitting port.** A taken port gets none unless it takes several cables. Of several candidates the nearest is shown, and the others when the port is selected. A network port is offered a switch when one is on the board. #1427 #1642 | SHOULD BE | — | — |
| SHAPE-044 | **"Connect all" inserts the suggestions of the selected device as one undo step.** Suggestions can also be chosen and inserted with the keyboard. #1427 #1642 | SHOULD BE | — | — |

## Extending from Shale

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| SHAPE-023 | **Save selection as shape, the New device form and Duplicate write a shape file, only into a vault set**, and only Shale writes it, through the vault's safe write (DATA-004), and a new shape never over an existing file (DATA-013). An own shape can be edited again; when its file changed on disk since it was read, nothing is overwritten and the person is asked. A person can start from a copy of a shipped shape; shipped sets are read-only. #1354 #1427 #1642 | SHOULD BE | — | — |
| SHAPE-045 | **An own shape is made in Shale**: choose a known icon or load an SVG, mark where each port sits, and set the properties of the shape and of each port. Own shapes and own libraries are kept in the vault (SHAPE-002). #1427 #1642 | SHOULD BE | — | — |
| SHAPE-046 | **A marked port snaps to the edge of the picture but may sit anywhere**, and a port can be duplicated. #1427 #1642 | SHOULD BE | — | — |
| SHAPE-047 | **A type that is not in the list is `other` with the person's own label.** It can be connected by hand and is never suggested. #1427 #1642 | SHOULD BE | — | — |
| SHAPE-048 | **A loaded SVG goes through the SVG safety of Shale** (`src/svg_safe.rs`): no script, no content from outside and a size limit. Only a picture Shale writes anew from what it read is kept, never the bytes of the loaded file. #1427 #1642 | SHOULD BE | — | — |
| SHAPE-049 | **The picture of a shape is embedded in the drawing**, so it shows without the library and in other programs. #1427 #1642 | SHOULD BE | — | — |

## Turn into a device, and replace

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| SHAPE-055 | **"Turn into a device" works on ordinary drawn elements and on library shapes.** Ordinary elements become the picture of the device or are replaced by a chosen shape; arrows bound to them are kept and offered to ports as in a replacement. #1427 #1642 | SHOULD BE | — | — |
| SHAPE-056 | **A replacement keeps the place, the person's own name and text, the group and the links.** #1427 #1642 | SHOULD BE | — | — |
| SHAPE-057 | **It works on one device, on the selection, or on all devices of one kind on the board**; in a draw.io file the person chooses this page or all pages. #1427 #1642 | SHOULD BE | — | — |
| SHAPE-058 | **A cable moves to the new port with the same kind and direction**, chosen among several by label and then by order. #1427 #1642 | SHOULD BE | — | — |
| SHAPE-059 | **Cables are judged after all replacements of the step**, so a cable whose two ends change from XTP to LAN is kept as a LAN cable. #1427 #1642 | SHOULD BE | — | — |
| SHAPE-060 | **By default nothing is removed.** A cable that does not fit stays, attached to the device itself, and is marked on screen only; the mark is never stored. #1427 #1642 | SHOULD BE | — | — |
| SHAPE-061 | **After a replacement the person is offered**: remove only the cables that do not fit; remove all cables of the replaced devices; replace the device at the other end, fitting ones first; keep them; or undo. #1427 #1642 | SHOULD BE | — | — |
| SHAPE-062 | **A preview says before the replacement how many cables fit.** #1427 #1642 | SHOULD BE | — | — |
| SHAPE-063 | **The whole replacement is one undo step**, with its cables. #1427 #1642 | SHOULD BE | — | — |

## Untrusted data, limits and shipped sets

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| SHAPE-024 | **A set is read as hostile input.** It holds data only: no scripts, no includes, no remote pictures. A symbolic link, and a path that leaves the set folder, is refused. Names and labels are plain text with control and direction characters removed. A link is only `http` or `https`, is shown, and is opened only on a click. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-025 | **Limits**: 5,000 shapes per set, 64 KiB per file, 256 ports and 64 slots per shape, 2,000 outline points, 200 characters per label, 1,000 characters per other text, 64 keywords. A file or entry over a limit is refused with the reason, and the others stay. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-026 | **A broken file is listed with its file, line and reason and never hides the others.** Loading runs off the UI thread, and the result is cached until a file of the sets changes. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-027 | **A device made by us is drawn from public specs**: the name and the article number are text only, with no logo and no vendor artwork. `source` is required for a device with an article number, and no port is entered that the source does not show. #1354 #1427 | SHOULD BE | — | — |
| SHAPE-028 | **A test checks every shipped set**: every file parses, ids, aliases and port ids are unique, article numbers are unique across the set, every device with an article number has a `source`, and every released id is a shape or an alias (SHAPE-004). #1354 #1427 | SHOULD BE | — | — |
