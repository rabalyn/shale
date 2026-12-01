# ADR-0057: Mermaid diagrams: mermaid-rs-renderer in the core, painted with egui, six diagram types first, the code block as the fallback

- **Status**: Accepted (2026-12-01, owner decision on #738: the revised text of 0b641da41; the owner decided "no Node, no `mmdc`, no external runtime, a native Rust renderer" on 2026-11-26 and answered the 12 open questions on 2026-12-01, recorded at the end)
- **Date**: 2026-12-01
- **Specs**: MERM-001 to MERM-024 ([`docs/spec/mermaid.md`](../spec/mermaid.md)), SEC-064, USE-035; EDIT-032 points to them
- **Issues**: #738
- **Builds on**: [ADR-0001](0001-spec-driven-development.md), [ADR-0024](0024-gpl-licence.md) (GPL-3.0-or-later), [ADR-0042](0042-formula-svgs-and-the-formula-builder.md) (a picture the editor draws itself), [ADR-0053](0053-typst-engine.md) (Typst, which is a cargo feature; Mermaid has none)
- **Related**: #810 and [ADR-0056](0056-addon-api-source-protocol.md) (the extension API; Mermaid is its one core exception and never becomes an extension)

## Context

Obsidian draws a fenced block whose language is `mermaid` as a diagram (flowchart, sequence, gantt,
class, state, ER, pie and more). Shale draws it as plain monospace code (EDIT-032 lists `mermaid` as an
unknown language), and so do all its exports. People who use Shale as a drop-in for an Obsidian vault
see source text where they had a picture (found by the Obsidian-compatibility review of 2026-11-26).

The owner's decision (#738, 2026-11-26): **no Node.js, no `mmdc`, no other external runtime**; Shale
gets its own native Rust renderer; **the scope** (which diagram types, which syntax) **is agreed with
the owner before anything is built**. The owner agreed the scope on 2026-12-01 (below).

What the code base gives us today (checked 2026-12-01):

- The editor and the reading view are drawn in egui, which cannot draw SVG by itself. Shale has no SVG
  rasterizer of its own; formulas are laid out and painted by Shale's own code (`math::typeset`, EDIT-146).
- With the `typst` feature (default), `Cargo.lock` already holds `resvg` and `usvg` 0.47 and `krilla-svg`
  (Typst's own SVG image support), and Typst embeds an SVG as an image. Without that feature there is no
  SVG reader (the painted path below does not need one for the screen).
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
mostly have already). That probe was for `merman`, which the owner did not choose. The binary size of
`mermaid-rs-renderer` is **not measured**, and the owner decided that none is needed before acceptance.

## How a diagram is drawn

**Decided (question 8): painted with egui** from the layout, not rasterised from SVG. The renderer's
pipeline is public in stages (`parse_mermaid`, `compute_layout`, `render_svg`; verified 2026-12-01 in
the crate's `lib.rs`), so Shale takes the layout (nodes, edges, labels) after the layout stage and
paints it with the egui painter, as it paints math (EDIT-146): sharp at any zoom, in the theme's colours
(CFG-061), text in the editor font. The crate also has an optional `scene` feature, a vector display
list (fill paths, clips, layers) made from its SVG by `usvg`; whether that or the layout structs are the
better source for painting is the first thing the plan must find out.

**The risk, recorded:** `mermaid-rs-renderer` exposes **less layout data** than `merman` (whose layout
model is a public stage). Its layout structs may not give every edge point, label box, shape and
decoration that painting needs, and the crate calls its own output "early development" with quality that
"may not yet match mermaid-cli". If the layout structs prove too thin, the fallbacks, in order, are: the
`scene` display list; parsing the crate's SVG (a small subset: paths, rects, text) into paint commands
ourselves; an SVG raster through `resvg` for that diagram type only. This is found out in a spike before
the painter is written (see the decision). Because painting is Shale's own code, the render path does not
need `resvg` or `usvg` for the screen, and the crate is used with `default-features = false` (no `cli`,
no `png`).

For the exports, **all five are in the first change** (question 9). Each writer takes the same layout
and, where it needs a file, the crate's SVG:

- **Built-in PDF:** the layout is drawn with the PDF writer's own vector primitives (paths and text),
  so it stays vector.
- **LaTeX:** a PDF file made by the same vector path next to the `.tex` and an `\includegraphics`
  (TeX Live reads it).
- **Typst:** `image(..., format: "svg")` of the crate's SVG; Typst has no `<foreignObject>`.
- **Word (pandoc):** a PNG (Word's SVG support through pandoc is poor); the PNG is rasterised from the
  SVG, which needs `resvg` (already in the lock file through Typst, or the crate's `png` feature) for
  this export only.
- **Site (Hugo):** the SVG as a file, `<img>` in the page (the way formula SVGs are, ADR-0042 §5); no
  client script.
- **A diagram that fails** (a syntax error, a type outside the scope, a size over the limit) is drawn as
  the code block it is today, with one line saying why in the editor, and as a code block in every export.

## Options

1. **Do nothing.** A `mermaid` fence stays code. Zero cost; the Obsidian gap stays.
2. **Embed `merman`.** The most complete and best maintained crate, but one maintainer, MSRV equal to our
   compiler, an ELK licence (EPL-2.0) to decide, and a 0.x API. (Proposed first; the owner chose
   otherwise.)
3. **Embed `mermaid-rs-renderer` (MIT)** (chosen). Smaller and very fast; covers the six first-scope
   types and more (see below); exposes less layout data; "early development" by its own README.
4. **Write our own parser and layout.** The most control, no dependency, and a long, hard job (layered
   graph drawing) that repeats for every diagram type.
5. **An extension later** (ADR-0056): ruled out by the owner. Mermaid stays in the core.

## Decision

Option 3: **`mermaid-rs-renderer`**, always built in, in the core for good. Each step its own change
after the owner accepts this record:

1. **First scope: flowchart (`flowchart` and `graph`, `TD` `TB` `LR` `RL` `BT`, node shapes, edge kinds
   and labels, subgraphs, `classDef` and `style`), sequence, state, class, ER and pie.** Every other
   diagram type stays a code block for now and **all of them are wanted later** (gantt, mindmap,
   timeline, git graph, C4 and the rest of the crate's 23).
2. **Engine and build: `mermaid-rs-renderer`, MIT**, with no cargo feature: always built in, so a
   `mermaid` fence is drawn in every build. **It stays in the core for good** and never becomes an
   extension under #810 (the owner's exception to "engines move out", ADR-0056). The `merman` ELK
   licence question does not arise.
3. **Where:** the reading view shows the diagram instead of the block. The editor keeps the code and
   shows a diagram preview while the cursor is outside the block, as for math and tables (EDIT-016,
   EDIT-047).
4. **On screen: painted with egui** from the layout, not an SVG raster. A spike first finds out how to
   get nodes, edges and labels out of the crate (the risk above); its result is noted on #738 and in
   the plan before the painter is built.
5. **Exports: all five in the first change:** the built-in PDF (vector), the site (an SVG file), Typst,
   LaTeX and Word (PNG).
6. **The theme:** the Shale theme (CFG-061) by default, light and dark. A block's
   `%%{init: {theme: ...}}%%` directive is **honoured** when present (it overrides the Shale theme for
   that block), and `classDef` and `style` apply.
7. **Limits and hostile input:** about **200 nodes and 2 s** per diagram, a fixed limit with no
   measurement behind it; beyond it the code block is shown with a line saying why. The renderer gets
   one block's text, a size limit and a time limit and runs on a background job (JOB-001) with a cache
   keyed by the text, the theme and the init directive; an `href`, `click` or `<script>` is never
   followed or run. Diagrams are hostile input like any imported file.
8. **The fallback is the code block**, everywhere, for every failure and every type outside the scope.
9. **Docs:** `docs/dataflow/` and the specs keep their fenced `mermaid` blocks; no generated SVG files.
10. **No size measurement** before acceptance; the build can start once the owner accepts this record.

## Consequences

- **Good:** parity with Obsidian for the six most used diagram types, no external runtime, a small
  pure-Rust dependency (its own regular dependencies are `anyhow`, `fontdb`, `json5`, `once_cell`,
  `regex`, `serde`, `serde_json`, `thiserror` and `ttf-parser`), sharp themed diagrams on screen and in
  the vector PDF, and one place where Mermaid lives.
- **Cost:** a painter for six diagram types (flowchart nodes and edges, sequence lifelines, state,
  class, ER and pie sectors), five export writers to teach, and a rendering that is "close to
  Mermaid", not identical; documented as such. No cargo feature means no build without it; the size
  is paid by every build (not measured).
- **Risk:** a young crate with one maintainer (7 releases, MIT) whose layout data is thinner than
  `merman`'s (spike first; fallbacks above); its lib sets `#![allow(clippy::...)]` for its own code, which
  does not touch our `-D warnings`; text measurement differs from a browser, so a label can be wider
  than its box; large diagrams are slow (the 200 node, 2 s limits).

## Decisions of 2026-12-01

The owner's answers to the 12 open questions (the "Owner decision" comment on #738, 2026-12-01). This
record stays **Proposed**; the owner accepts it separately.

1. **First scope:** flowchart and sequence, plus state, class, ER and pie, in the first change.
2. **Diagram types in use** (second wave): gantt, mindmap, timeline, state/class/ER, git graph, C4 and
   others. All of them are wanted later.
3. **Engine:** `mermaid-rs-renderer` (MIT), not `merman`. This changes the proposal. It covers the six
   first-scope types (checked, see "What was verified"). With it, the ELK/EPL question (5) does not
   arise.
4. **Build:** always built in, with no cargo feature. Mermaid stays in the core for good: it never
   becomes an extension under #810 (the owner's exception to "engines move out").
5. **ELK licence:** does not apply (no `merman`).
6. **Where:** the reading view shows the diagram. The editor keeps the code, with a diagram preview
   while the cursor is outside the block, as for math and tables.
7. **Measure first:** no. The record can be accepted without the size report.
8. **On screen:** painted with egui from the layout (sharp at any zoom, themed), not an SVG raster. This
   changes the proposal. `mermaid-rs-renderer` exposes less layout data than `merman`, so the plan has to
   find out how to get nodes, edges and labels from it.
9. **Exports in the first change:** all of them: built-in PDF (vector), site (SVG file), Typst, LaTeX and
   Word (PNG).
10. **Colours:** the Shale theme by default, and a block's `%%{init: {theme: ...}}%%` directive is
    honoured when it is there. `classDef` and `style` apply.
11. **Limits:** about 200 nodes and 2 s per diagram. Beyond that the code block is shown, with a line
    saying why. Diagrams are hostile input.
12. **Docs:** `docs/dataflow/` and the specs keep fenced `mermaid` blocks; no generated SVG files.

## What was verified (2026-12-01)

Checked on 2026-12-01 against crates.io (its API), the crate's repository and its `Cargo.toml`, `lib.rs`
and README:

- **Name and version:** `mermaid-rs-renderer` 0.3.1 (released 2026-07-06; 0.3.0 on 2026-07-03, 0.2.x
  from 2026-03), about 342k downloads, repository `1jehuang/mermaid-rs-renderer`, binary name `mmdr`.
- **Licence:** MIT (compatible with GPL-3.0-or-later, ADR-0024). Edition 2024; no `rust-version` is
  declared.
- **Diagram types:** 23 by its description; its `lib.rs` lists flowchart (`flowchart`/`graph`, TD, TB, LR,
  RL, BT), sequence, class, state (`stateDiagram-v2`), ER, pie, XY chart, quadrant, gantt, timeline,
  journey, mindmap and git graph; the README adds Sankey, Kanban, C4, Block, Architecture, Requirement,
  ZenUML, Packet, Radar and Treemap. **All six first-scope types are supported.** Whether each
  syntax feature we list (subgraphs, `classDef`, `%%{init}%%`, every shape) is complete was **not**
  tested; the spike and the tests of the first change do that.
- **Features:** `default = ["cli", "png"]`, `scene` (a vector display list through `usvg`) and
  `benchmark`; `cli` adds `clap`, `png` adds `resvg` and `usvg`. Shale would use `default-features =
  false`. Whether `scene` is in the published 0.3.1 or only in the repository was not checked.
- **Pipeline:** `parse_mermaid`, `compute_layout`, `render_svg` are public stages (its documentation).
- **Not verified:** binary size, build time, the exact fields of the layout structs, rendering quality
  against Mermaid, behaviour on hostile or huge input.

## Spike and owner answers, 2026-12-01

This record stays **Accepted**. The spike that the decision asked for ran on 2026-12-01
(`mermaid-rs-renderer` 0.3.1, `default-features = false`, release build), and the owner answered the three
questions it raised on #738.

**The spike, in brief.** The public layout stage (`parse_mermaid` then `compute_layout`) is enough to paint all
six first-scope types with egui; none of the fallbacks above is needed (the `scene` feature is not in the
published 0.3.1, it is on the crate's git main only). The layout structs carry the node boxes, shapes and label
lines, the edge polylines with label anchors, arrow kinds and decorations, the subgraph boxes, the sequence
lifelines, frames, notes and activations, and the pie slices in radians. Shale has to build the corner
rounding, the arrowhead geometry and the class and ER compartments itself (the crate does them only in its
private SVG code). Findings:

1. **Layout time** grows with the number of edges and cannot be cancelled (`compute_layout` is synchronous and
   returns no `Result`): a 200-node chain takes 0.16 s, a 100-node DAG with 193 edges 5.1 s, a 200-node DAG with
   393 edges 17.5 s, 40 fully connected nodes 155 s; a 300-message sequence diagram 0.12 s, a 500-slice pie
   0.3 ms. A node limit alone is therefore not enough, and a thread cannot be stopped.
2. **Text widths** come from the crate's own font lookup (system fonts through `fontdb`, which writes a font
   cache to `$XDG_CACHE_HOME/mmdr/font-cache/`, else `$HOME/.cache/mmdr/font-cache/`; there is no setting to
   move or switch it off, only the environment variable).
3. **`%%{init}%%`** is parsed (`ParseOutput::init_config`) but not applied by the library.
4. **Silent losses:** sequence messages with `-x`, `--x`, `-)` and `--)` are dropped; a node that is reached only
   by an invisible link (`~~~`) is dropped; a class annotation `<<interface>>` is a parse error; `->` and `->>`
   are not told apart and `actor` is drawn as a box.
5. Malformed input never panicked in about 30 cases; some return `Ok` with an empty diagram.

**The owner's answers** (#738, 2026-12-01):

1. **Limits and a kill.** Nodes and edges are counted after the parse and before the layout; the limits are about
   200 nodes and 120 edges for the graph types (flowchart, state, class, ER), more for sequence and pie (the
   numbers are in MERM-018). The layout runs in a **sandboxed subprocess that is killed at 2 s**: a thread
   cannot be killed. The subprocess is Shale's own executable in a helper mode started through
   `program::confined` (ADR-0055), so the sandbox of every other program applies to it; it gets the block text,
   the theme and the limits on its standard input and answers with the paint list on its standard output. A
   limit, a timeout, an error or an empty result (`parse_mermaid_strict`; no nodes, no edges and no slices)
   shows the code block with one line saying why.
2. **Crate gaps are detected, not drawn wrong.** A diagram that uses `-x`, `--x`, `-)` or `--)` messages, an
   invisible link `~~~` or a class annotation `<<...>>` is shown as its code block with a line that names the
   gap. `->` against `->>` and `actor` against `participant` are **not** detected, they are a stated limitation
   (MERM-020): a diagram that differs only by an arrowhead or an actor box is still the right diagram, and
   detecting them would make most sequence diagrams code blocks. A bug report for the crate is drafted for the
   owner; nothing is posted upstream.
3. **System fonts, not `fast_text_metrics`.** The layout subprocess may read the system font folders, read-only.
   Its font cache is not a hidden `~/.cache/mmdr`: Shale sets `XDG_CACHE_HOME` for the helper to a folder of its
   own below its cache folder, the folder is the one write place of the helper's policy, and it is a cache row
   in the data usage (USE-035, DEV-089). Font lookup does not depend on the machine in the tests (MERM-021).

The theme (Shale's CFG-061 palette onto the crate's `Theme`, a block's `%%{init}%%` applied by Shale itself) and
the renderer-neutral **paint list** that the screen painter and the exports of the next parts share are in
MERM-022 and MERM-023.
