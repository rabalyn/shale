# ADR-0057: Mermaid diagrams: a native Rust renderer, a small first scope, the code block as the fallback

- **Status**: Proposed (2026-12-01; the owner decided "no Node, no `mmdc`, no external runtime, a native Rust renderer" on 2026-11-26 and asked to agree the scope first; nothing is built until the questions below are answered)
- **Date**: 2026-12-01
- **Specs**: MERM-001 to MERM-016 ([`docs/spec/mermaid.md`](../spec/mermaid.md), all SHOULD BE); EDIT-032 points to them
- **Issues**: #738
- **Builds on**: [ADR-0001](0001-spec-driven-development.md), [ADR-0024](0024-gpl-licence.md) (GPL-3.0-or-later), [ADR-0042](0042-formula-svgs-and-the-formula-builder.md) (a picture the editor draws itself), [ADR-0053](0053-typst-engine.md) (a cargo feature that is on by default)
- **Related**: #810 and [ADR-0056](0056-addon-api-source-protocol.md) (a heavy optional feature may later be an add-on)

## Context

Obsidian draws a fenced block whose language is `mermaid` as a diagram (flowchart, sequence, gantt,
class, state, ER, pie and more). Shale draws it as plain monospace code (EDIT-032 lists `mermaid` as an
unknown language), and so do all its exports. People who use Shale as a drop-in for an Obsidian vault
see source text where they had a picture (found by the Obsidian-compatibility review of 2026-11-26).

The owner's decision (#738, 2026-11-26): **no Node.js, no `mmdc`, no other external runtime**; Shale
gets its own native Rust renderer; **the scope** (which diagram types, which syntax) **is agreed with
the owner before anything is built**. This record proposes options and a first scope.

What the code base gives us today (checked 2026-12-01):

- The editor and the reading view are drawn in egui, which cannot draw SVG by itself. Shale has no SVG
  rasterizer of its own; formulas are laid out and painted by Shale's own code (`math::typeset`, EDIT-146).
- With the `typst` feature (default), `Cargo.lock` already holds `resvg` and `usvg` 0.47 and `krilla-svg`
  (Typst's own SVG image support), and Typst embeds an SVG as an image. Without that feature there is no
  SVG reader.
- Exports: the built-in PDF writer (PDF-001...) draws its own vectors and pictures; the LaTeX and Typst
  writers (TEX, TYP) write `\includegraphics` and `image(...)` of files; the Word export goes through
  pandoc; the site export copies pictures and writes HTML.
- `docs/dataflow/*.md` already contain Mermaid sequence diagrams (DEV-026) that GitHub draws. They stay
  plain code in Shale until this lands.

## The Rust crates (crates.io and the crates' own documentation, 2026-12-01)

No crate is "the" Mermaid renderer; there are a dozen, all young (the oldest is from January 2026):

| Crate | Version, age | Licence | What it is |
|---|---|---|---|
| `merman` (+ `merman-core`, `-render`, `dugong`) | 0.11.0, 32 releases since 2026-02, updated 2026-11-21, 385k downloads, MSRV 1.95 (our toolchain: 1.95.0) | MIT OR Apache-2.0 for its own code; **default Rust rendering features pull an Eclipse ELK port under EPL-2.0** | "Parity-focused, headless" port of Mermaid 12.4.0: parse, layout (a Dagre port, ELK and Cytoscape layouts) and SVG; 34 diagram families, each behind a cargo feature (`diagram-flowchart`, `diagram-sequence`, `diagram-state`, ...); also PNG, JPEG, PDF export and Unicode text output as separate features. Says that Zed uses it. One maintainer. |
| `mermaid-rs-renderer` ("mmdr") | 0.3.1, 7 releases, updated 2026-07 | MIT | "23 diagram types", very fast, SVG and optional PNG through `resvg`; its README says output quality "may not yet match mermaid-cli". Forks exist (`markdoc-mermaid-renderer`, `scrybe-mermaid-render`). |
| `selkie-rs`, `mermaid-svg`, `mermaid-render`, `mermaid-little`, `ferrigura`, `pelers`, `liemermaid`, `mmdflux` | 0.3 to 2.6, all under a year old, 1 to 20 releases | MIT (or MIT OR Apache-2.0) | Other pure Rust parsers and SVG renderers, each claiming 10 to 25 diagram types; small user bases. |
| `flowmaid` | 0.40, 57 releases, updated 2026-11-19 | GPL-3.0-or-later | A "Mermaid-like" engine (flowchart, ER, class, sequence, pie, state...) in pure std Rust; its own dialect, not full Mermaid syntax. |
| `mermaid-text`, `mermaid-rs-cli`, `graphs-tui` | | MIT | Unicode box drawing in a terminal: not a picture. |
| `mermaid-parser`, `oak-mermaid`, `tree-sitter-mermaid` | | | Parsers only (a class-diagram parser; a tolerant tree-sitter grammar used for editor tooling), no layout. |

A throwaway probe (`merman =0.11.0`, `default-features = false`, `svg`, `diagram-flowchart`,
`diagram-sequence`) resolved to about 130 packages before sharing with our lock file (among them
`dugong`, `kurbo`, `cssparser`, `html5ever`, `quick-xml`, three MPL-2.0 ones and the ICU crates we
mostly have already). The binary size of the first scope is **not measured**; question 7 asks to
measure it before the choice is final.

## How a diagram would be drawn

1. **SVG, then a picture.** The renderer returns an SVG string (every crate above does). Shale turns it
   into pixels with `resvg` (already in the lock file through Typst) and shows the texture in egui.
   Easy, and the same SVG serves the exports. Costs: a raster at the zoom the screen has (sharpness at
   zoom, a re-render on resize or theme change), text drawn by `resvg` with its own fonts, and SVG
   features Mermaid uses that `resvg` does not draw (HTML labels in `<foreignObject>`; merman has an
   SVG-text mode for hosts that cannot, which the first scope would use).
2. **The layout as data, painted by Shale.** `merman-render` also produces the layout (nodes, edges
   with their points, labels) before it makes SVG. Shale paints that with the egui painter, as it paints
   math: sharp at any scale, in the theme's colours (CFG-061), text in the editor font, selectable
   labels. More code, and it ties Shale to a crate's internal model that is not a promise.
3. **Both.** Painter for the screen, SVG for the exports. The most work; the best result.

For the exports:

- **Built-in PDF:** the SVG goes through `usvg` into vector paths the PDF writer can draw, or is placed as
  a raster; the vector form keeps the text sharp but needs a path converter in the PDF writer.
- **LaTeX:** a PDF or PNG file next to the `.tex` and `\includegraphics` (the TeX Live of ADR-0019 reads
  both); a vector PDF needs the PDF export of the renderer (`merman`'s `pdf` feature, via krilla) or a
  conversion; a PNG needs none.
- **Typst:** Typst reads SVG itself (`image(..., format: "svg")`); it has no `<foreignObject>`.
- **Word (pandoc):** a PNG (Word's SVG support through pandoc is poor).
- **Site (Hugo):** the SVG as a file, `<img>` in the page (the way formula SVGs are, ADR-0042 §5);
  no client script, so the published site needs no JavaScript Mermaid either.
- **A diagram that fails** (a syntax error, a type outside the scope, a size over the limit) is drawn as
  the code block it is today, with one line saying why in the editor, and as a code block in every export.

## Options

1. **Do nothing.** A `mermaid` fence stays code. Zero cost; the Obsidian gap stays.
2. **Embed `merman`, limited by cargo features to the agreed diagram families, SVG into `resvg` for the
   screen and the exports** (recommended). The most complete and best maintained crate, MIT OR Apache-2.0,
   one cargo feature (`mermaid`) behind which the dependency sits, like `typst` (ADR-0053). Risks: one
   maintainer, MSRV equal to our compiler, an ELK licence that needs a decision, a 0.x API.
3. **Embed `mermaid-rs-renderer` (MIT).** Smaller, faster, fewer layout choices, less parity, "early
   development" by its own README, and a lower-quality look than the parity port.
4. **Write our own parser and layout for a few types** (flowchart, sequence), painted by the egui
   painter as the layout of the formula builder is. The most control, no dependency, and a long, hard
   job to get a flowchart layout (layered graph drawing) right; every later diagram type is another job.
   `dugong` (a Dagre port, MIT OR Apache-2.0) could do the layered layout alone.
5. **An add-on later** (ADR-0056): Mermaid as an optional package, if the size warrants it. Not before
   #810 is decided; compatible with option 2 (the cargo feature is the first cut).

## Decision (proposed)

Option 2, in this order, each step its own change after the owner's go:

1. **First scope: flowchart (`flowchart` and `graph`, `TD` `TB` `LR` `RL` `BT`, the node shapes, edge
   kinds and labels, subgraphs, `classDef` / `style`) and sequence diagrams.** They cover most diagrams
   in notes (and the sequence diagrams of `docs/dataflow/`), they are the best covered by the crate, and
   they need only the Dagre layout, so **ELK (EPL-2.0) is not enabled** (question 5).
2. **Second wave, if the first lives well:** state, class, ER, pie, gantt, journey, mindmap, timeline,
   git graph; chosen by the owner one by one, each its own cargo feature in the crate.
3. **Everything else** (the 34 families of the crate, architecture, C4, sankey, ZenUML, ...) stays code.
4. **The screen:** SVG into a texture with `resvg` first (option 1 of "How a diagram would be drawn"),
   the painted layout later if sharpness or the theme asks for it (question 8).
5. **The theme:** the diagram uses the colours of the current Shale theme (CFG-061), not Mermaid's
   default blue, light and dark.
6. **No scripts and no network:** the renderer gets the text of one block, a size limit and a time
   limit, and runs on a background job (JOB-001) with a cache keyed by the text and the theme; an
   `href`, `click` or `<script>` of a diagram is never followed or run, and the SVG is cleaned of
   anything but drawing elements before it is shown or written. Diagrams are hostile input like any
   imported file.
7. **The fallback is the code block**, everywhere, for every failure and every type outside the scope.

## Consequences

- **Good:** parity with Obsidian for the two most used diagram types, no external runtime, the same
  SVG for the screen, the PDF, the Typst, the LaTeX and the site export, and a one-feature switch to
  leave it out.
- **Cost:** a dependency of about 130 packages (many shared), a texture and `resvg` path in the editor
  (EDIT-146 has the painted-math path as the nearest model), five export writers to teach, and a
  rendering that is "close to Mermaid", not identical; documented as such.
- **Risk:** a young, single-maintainer crate; the EPL licence of ELK if enabled; text measurement
  differs from a browser, so a label can be wider than its box; large diagrams are slow (limits).

## Open questions for the owner

1. **Agree the first scope?** Flowchart and sequence only (recommended), or also state, class, ER and
   pie in the first change, or a different set (name the types and the syntax you rely on, for example
   `classDef`, `click`, `%%{init}%%` directives, markdown strings in labels, Font Awesome icons)?
2. **Which diagrams do you actually use** in your vaults (a list helps decide the second wave: gantt,
   journey, mindmap, git graph, timeline, C4, architecture...)?
3. **Which engine?** Embed `merman` (recommended), `mermaid-rs-renderer`, or our own parser and layout for
   flowchart and sequence only (more work, no young dependency)?
4. **A cargo feature `mermaid`, on by default** like `typst` (ADR-0053), so a build without it stays
   possible, or always built in?
5. **The licence of ELK.** `merman`'s default features include an EPL-2.0 port of ELK; the proposal
   leaves it out (Dagre only). Is a Dagre-only layout acceptable, and may the dependency tree contain the
   MPL-2.0 packages it brings (they are compatible with the GPL)?
6. **Where the diagram is drawn.** Replace the code block by the diagram in the reading view and keep the
   code in the editor with a preview next to it, as for tables and math (EDIT-016, EDIT-047)? Or a
   diagram only in the reading view, with a button to open the code?
7. **Measure first?** Build the probe into the size report (`scripts/size-report.sh`) before this record is
   accepted, so the decision has the binary size of the first scope and of all families?
8. **Painter or picture?** Start with the SVG as a texture (recommended, least code; blurry when
   zoomed, a re-render on a theme change), or paint the layout with egui straight away (sharp, themed,
   more code)?
9. **The exports.** Which of the writers must draw the diagram in the first change: the built-in PDF,
   LaTeX, Typst, Word, the site (all, or a subset and the others keep the code block)? Vector or
   raster in the PDF (vector is more work)?
10. **Colours.** The theme's colours always (recommended), or Mermaid's own default theme as an option,
    or the `%%{init: {theme: ...}}` directive of the block honoured?
11. **Size and time limits.** Is a limit of about 200 nodes and 2 seconds per diagram, falling back to the
    code block with a line saying why, acceptable?
12. **A second source of truth for docs.** Once it renders, should `docs/dataflow/` and the specs that
    hold Mermaid text keep it as fenced `mermaid` (drawn by GitHub and by Shale), or be rendered to SVG
    files at build time?
