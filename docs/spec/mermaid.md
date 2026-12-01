# Spec: Mermaid diagrams (MERM)

**IS NOW** = true of the code today · **SHOULD BE** = agreed target. Format: [ADR-0001](../decisions/0001-spec-driven-development.md).
Design: [ADR-0057](../decisions/0057-mermaid-diagrams.md) (**Proposed**; the owner answered its 12 questions on 2026-12-01 and the rows follow them; the owner accepts the record separately). Issue: #738.
Every row is SHOULD BE and **provisional** until ADR-0057 is Accepted; nothing of this is built. Today a `mermaid` fence is plain monospace code (EDIT-032).

## The renderer and the scope (MERM-001 to MERM-005)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| MERM-001 | A fenced block whose language word is `mermaid` (EDIT-032, EDIT-189) and whose text is a diagram of the agreed scope is drawn as that diagram, in the reading view and (as a preview while the cursor is outside the block) in the editor, by the Rust crate `mermaid-rs-renderer` (MIT) inside Shale's process: no Node.js, no `mmdc`, no browser, no other external program, no network. (#738) | SHOULD BE | `mermaid/mod.rs` | — |
| MERM-002 | The first scope is the flowchart (`flowchart` and `graph`, all five directions, node shapes, edge kinds and labels, subgraphs, `classDef` and `style`), the sequence, state, class, ER and pie diagrams; every other diagram type stays a code block until it is added (all of them are wanted later, ADR-0057 decisions 1 and 2). (#738) | SHOULD BE | `mermaid/mod.rs` | — |
| MERM-003 | A diagram that cannot be drawn (a syntax error, a type outside the scope, more than the size or time limit) is the code block it is today, with one line that says why in the editor, and a code block in every export; it is never an error dialog and never blocks the note. (#738) | SHOULD BE | `mermaid/mod.rs` | — |
| MERM-004 | The renderer works on one block's text under a limit of about 200 nodes and 2 s per diagram (beyond it MERM-003 applies, with a line saying why), on a background job (JOB-001) with a cache keyed by the text and the theme; it never follows or runs an `href`, a `click` action or a script of a diagram, and the SVG it makes holds only drawing elements. (#738) | SHOULD BE | `mermaid/mod.rs`, `jobs.rs` | — |
| MERM-005 | The renderer is always built in, with no cargo feature (the crate is used with `default-features = false`), and it stays in the core for good: it is never an extension of the API of ADR-0056. (#738) | SHOULD BE | `Cargo.toml` | — |

## On screen (MERM-006 to MERM-009 and MERM-017)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| MERM-006 | A drawn diagram uses the colours of the current theme (CFG-061), light or dark, and re-draws when the theme changes; a block's `%%{init: {theme: ...}}%%` directive is honoured when present and `classDef` and `style` apply. (#738) | SHOULD BE | `mermaid/draw.rs`, `theme.rs` | — |
| MERM-007 | In the reading view a diagram is drawn instead of its block, as wide as the text column allows and no wider than its own size, with a way to open its code; in the editor the Markdown preview (EDIT-016) shows the diagram next to or below its code, and the cursor on the block shows the code. (#738) | SHOULD BE | `reader.rs`, `editor.rs` | — |
| MERM-008 | A diagram in a table cell, a callout, a quote or a list item is drawn as in the body (EDIT-024), and the outline, search and links see its text as the code block they were. (#738) | SHOULD BE | `reader.rs` | — |
| MERM-009 | The text of the diagram stays the note's text: nothing is written to the vault when a diagram is drawn, and editing the block is editing the note (EDIT-032). (#738) | SHOULD BE | `mermaid/mod.rs` | — |
| MERM-017 | On screen a diagram is painted with the egui painter from the renderer's layout (nodes, edges, labels), not rasterised from SVG, so it is sharp at any zoom and in the editor font; a spike before the painter finds out how to get that layout from the crate, which exposes less of it than `merman` (ADR-0057, decision 8). (#738) | SHOULD BE | `mermaid/draw.rs` | — |

## In the exports (MERM-010 to MERM-015; all five in the first change)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| MERM-010 | The built-in PDF export (PDF-005) draws a diagram of the scope as vector paths and text in the size it has on screen, in the colours of the PDF's own page, and a diagram it cannot draw as the code block with the colours of PDF-007. (#738) | SHOULD BE | `pdf/export.rs` | — |
| MERM-011 | The LaTeX export (TEX) writes a diagram as a picture file next to the `.tex` and an `\includegraphics` of it, and a diagram it cannot draw as the code block of TEX-030. (#738) | SHOULD BE | `pdf/tex/writer.rs` | — |
| MERM-012 | The Typst export (TYP-001) writes a diagram as an `image` of its SVG, and a diagram it cannot draw as the code block it writes today. (#738) | SHOULD BE | `pdf/typst/writer.rs` | — |
| MERM-013 | The Word export (DOCX) embeds a diagram as a PNG picture and a diagram it cannot draw as the code block. (#738) | SHOULD BE | `export/docx.rs` | — |
| MERM-014 | The site export (SITE) copies a diagram as an SVG file into the site's media and writes it as an image in the page with the code as its alt text; the published site needs no JavaScript for it. (#738) | SHOULD BE | `site_export/` | — |
| MERM-015 | A book (BOOK-028) and a folder export through any engine treat a diagram as its note does, with no rule of their own. (#738) | SHOULD BE | `pdf/book.rs` | — |

## Documentation (MERM-016)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| MERM-016 | The docs keep their fenced `mermaid` blocks (`docs/dataflow/`, the specs), drawn by GitHub and by Shale, with no generated SVG files; the user guide says which diagram types Shale draws, which stay code and why, and that a rendering is close to Mermaid's but not identical; EDIT-032 and FEATURES.md name the same list. (#738) | SHOULD BE | `docs/` | — |
