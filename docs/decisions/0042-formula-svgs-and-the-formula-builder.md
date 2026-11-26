# ADR-0042: Formula SVGs and the formula builder

- **Status**: Accepted (2026-11-25; the owner decided the design)
- **Date**: 2026-11-25
- **Specs**: EDIT-145 to EDIT-153 ([`docs/spec/links-and-editor.md`](../spec/links-and-editor.md)), VAULT-048 ([`docs/spec/vault-and-files.md`](../spec/vault-and-files.md)), NAV-075 ([`docs/spec/links-and-editor.md`](../spec/links-and-editor.md)), PDF-042 ([`docs/spec/features.md`](../spec/features.md)), TEX-066 ([`docs/spec/tex-export.md`](../spec/tex-export.md)), SITE-084 ([`docs/spec/site-export.md`](../spec/site-export.md)), DOCX-019 ([`docs/spec/word-export.md`](../spec/word-export.md))
- **Issues**: #656 (thesis bar, part of epic #642), #715 (A, the **Formula…** button), #716 (B, the builder), #717 (C, formula SVGs), #718 (D, right-click menu), #719 (E, "Used in"), #720 (F, search); follow-up #721 (a rename keeps the SVG's name and its `source=` in step; extends VAULT-016; not in this batch)
- **Builds on**: [ADR-0039](0039-thesis-citations-and-references.md) (§9, the thesis bar), [ADR-0001](0001-spec-driven-development.md) (spec-driven)

## Context

Shale typesets TeX math itself (EDIT-047, pure Rust, the font STIX Two Math, no TeX needed) and
shows it in the editor's preview, the reading view, table cells and the outline (EDIT-048). A
person who writes a thesis (#642) still has to type the TeX by hand, and has no way to keep a
formula as a picture that other programs can use (a slide, a web page, a drawing program).

The owner wants (2026-11-25):

- a **builder**: a dialog with a field for the TeX, a large live preview, palettes of symbols and
  buttons for structures, reachable from the thesis bar (ADR-0039 §9);
- **formula SVGs**: a formula written as a vector picture file in the vault, which any program
  shows, and which Shale can open again in the builder and change, so that every note that embeds
  it shows the new formula;
- the same formula in every export, as math and not as a picture where the target has math;
- a right-click menu on a formula (copy as text, copy as image, edit);
- to see where a formula SVG is used before changing it;
- to find a formula by its TeX in the search over everything.

What exists: `markdown::find_math` (EDIT-046), `math::typeset` and the painters (EDIT-047,
EDIT-048), the math in the PDF (PDF-012), the LaTeX export (TEX-029), the site's math (SITE-028),
the portable media names (VAULT-026 to VAULT-028, `media::free_media_path`), the board's peek
frame (EDIT-033, BOARD-012), the search over everything (NAV-022) and the thesis bar (EDIT-130
to EDIT-132).

## Decision

### 1. The builder is a dialog, and it reuses the engine

The builder (#716) is a modal dialog with a TeX field, a large preview and errors shown live
with their reason (EDIT-049). The preview is `math::typeset` and the same paint as the editor, so
what the dialog shows is what the note and the PDF will show. It has no second parser or layout.

**Palettes** are tabs built from the tables of the parser (`SYMBOLS` and `FUNCTIONS` in
`math/parse.rs`): relations, operators, arrows, Greek, other. Each entry is in exactly one tab
(*other* takes what no other tab claims), so a new symbol in the parser appears without a change
to the dialog. Each tile is drawn by the engine; an entry that does not typeset is not offered.

**Structures** (fraction, root, scripts, sum, integral, limit, `\left…\right`, matrices, cases,
accents, `\text`, `\mathbb`, `\mathbf`, `\mathcal`) insert a snippet with **placeholders**; each tile is drawn from a sample of its own (`\mathbb{R}`, `\hat{x}`), because boxes in every place would make `\mathbb`, `\mathbf` and `\mathcal` look the same. A
placeholder is the character `□` (U+25A1) in the TeX field: it is a plain character that the
field, the undo history and a pasted text handle without a second kind of marker. The parser does
not know it, so a formula that still has one is a formula Shale cannot render, which is the rule
that keeps a half-filled formula out of an SVG (§4). After an insert the first placeholder is
selected; Tab and Shift+Tab move between them.

### 2. Where the builder opens, and what an insert writes

It opens on the `$…$` or `$$…$$` at the cursor (`find_math`), or on a formula SVG embed at the
cursor (§3), or empty (a selection becomes the starting TeX). An inline/display toggle starts
from what it was opened on.

Two insert actions:

- **Insert as LaTeX** (the default, except on an SVG) writes `$…$` or `$$…$$`, display math on
  lines of its own. It is always allowed. When Shale cannot render the formula, a warning line
  says so, because the LaTeX export may still handle it.
- **Insert as SVG** writes the file (§3) and an `![[…svg]]` embed: in the line for inline math,
  on a line of its own for display math. It is enabled only when Shale can render the formula.

Opened on an SVG, the default is Insert as SVG and it **rewrites that file in place** (the same
path), so every link to it keeps working. Choosing LaTeX there replaces the embed with `$…$` text
and leaves the file. One insert is one undo step; Esc or Cancel changes nothing.

### 3. A formula SVG is a picture and the source of the formula

The writer lays the formula out with the engine at a font size of 16 px and writes the glyph
outlines (read with `skrifa` from the engine's own math font) as `<path>` and the rules (fraction
bars, roots) as `<rect>`. No font is needed to view it. `width`, `height` and `viewBox` are in
those px. Black fill, and a `<style>` with `@media (prefers-color-scheme: dark)` for a light ink
(`#e6e6e6`), so a browser shows it on a dark page. A `<title>` holds the TeX for assistive
technology.

The **source** is in the file: a `<metadata>` holding `<shale:math>` in a Shale namespace
(`urn:shale:formula:1`) with the attributes `version="1"`, `display="true|false"`, `descent` (the
depth below the baseline, in em, a decimal) and `source` (the vault path of the note it was made
in), and the TeX as CDATA (a `]]>` in the TeX is split across two CDATA sections). The output is
deterministic: the same TeX gives the same bytes, so a sync tool sees no change for no change.

The reader (`roxmltree`) takes only a file with `<shale:math>` of a version it knows; any other
SVG is an ordinary image and cannot be reopened in the builder.

The **file name** is `z_media/YYYY/MM/YYMMDD_<note name> formula <N>.svg` through the media
naming (`free_media_path`, VAULT-026 to VAULT-028): at most 127 bytes, portable on Linux, macOS
and Windows. N is the first free number from 1. When the name has to be cut, the note-name part
is cut, never ` formula N.svg`.

### 4. Shale shows the TeX, not the picture

In Shale the SVG is never drawn as a picture. The editor's preview, the reading view, table cells
and the outline read the TeX from the file (through a cache keyed by path and modification time)
and typeset it themselves with the colour of the theme, as for `$…$`. An embed inside a line of
text sits on the baseline, using `descent`; an embed on a line of its own is display math,
centred. One look, one engine; the picture exists for the programs outside Shale.

### 5. The exports use the TeX

The built-in PDF draws the formula as vector glyphs like `$…$` (PDF-012). The LaTeX export writes
`\(…\)` or `\[…\]`, as for every formula (TEX-029 applies). The Word export hands pandoc the TeX as math, so Word gets
real Word math. The site export copies the SVG as an image, an inline one with `vertical-align`
from `descent`, and needs no script. A formula that Shale cannot render never becomes an SVG (§2),
so no export has to guess.

### 6. Right-click on a formula (#718)

On `$…$`, `$$…$$` and a formula SVG, in the editor's preview, the reading view and table cells:
**Copy as text** (the TeX with its delimiters), **Copy as image** (a PNG at about 4x, black ink,
a white background in a dark theme and a transparent one in a light theme, through the system
clipboard) and **Edit formula…** (the builder on it). Copy as image is disabled for a formula
that does not typeset. The hit test is the one the reading view (`MathAt`) and the editor's math
marks already have.

### 7. "Used in" (#719)

Changing a formula SVG changes every embed of it. When the builder edits one, it shows "N uses in
M notes" from the link index. A click opens the board's peek frame (EDIT-033, BOARD-012), on that
note, scrolled to the embed and marking it; Previous and Next walk through all uses in note order,
then text order, and the frame says "Use 2 of 5". The peek is reused; there is no second preview.

### 8. Search (#720)

The search over everything (NAV-022) indexes the TeX inside formula SVGs, so `\alpha` or `x^2`
finds them. A hit is the SVG together with the notes that embed it. The index follows the file:
when Shale writes or changes the SVG, and when another program does (through the vault watcher).

### 9. The thesis bar gets a button (#715)

The thesis bar (EDIT-130 to EDIT-132, ADR-0039 §9) gets **Formula…**, which opens the builder
(§1). It acts on the note or on the table cell being edited, like the other buttons, and has a
definable action and an Alt key in scope Note view (KEY-015), none by default.

## Alternatives considered

- **PNG instead of SVG**: not sharp when zoomed or printed, no TeX in it to reopen, larger. SVG is
  the same outlines Shale already draws in the PDF.
- **SVG with `<text>` and a font**: needs the math font on the viewer's machine, and a browser's
  text layout does not make fractions, roots or growing delimiters. Outlines as `<path>` look the
  same everywhere.
- **TeX only in a sidecar file** (`x.svg` and `x.tex`): two files that can be separated by a sync
  tool or a move. The source in `<metadata>` travels with the picture.
- **MathML**: Word and browsers read it, but Shale would need a second writer and a second
  renderer, and a picture for programs that read no MathML. The TeX is already the source of
  every export.
- **Reading the picture in Shale** (decode the SVG as an image): not theme-coloured, a second
  pipeline for the same result, and the layout would differ from `$…$`. Typesetting the stored
  TeX again keeps one look.
- **A second preview for "Used in"**: duplicates the peek; the peek frame already shows a note
  scrolled to a place.
- **A marker in the field other than `□`** (a private-use character or `\placeholder{}`): the
  parser would have to know it, or the field would show something the person cannot type or
  copy. `□` is visible, typeable and refused by the parser.

## Consequences

- Existing notes do not change: nothing is a formula SVG without the `<shale:math>` element.
- One engine draws the dialog, the editor, the reading view, the PDF and the SVG, so they agree.
- The SVG writer is a second consumer of `math::layout` items (`Item::Glyph`, `Item::Rule`), next
  to `raster.rs` and the PDF; a change to the layout items has to keep it working.
- A new vault file kind is read at index time (the TeX for search, the embeds for "Used in").
  The reader's cache keeps a frame from reading files.
- The `source=` attribute of a formula SVG follows a rename or move of its note, and the file's
  name too while it is still the name made for that note (VAULT-049, #721). `source` is still
  information only: nothing depends on it.
- A formula SVG edited by hand outside Shale (the `<shale:math>` TeX changed, the paths not) shows
  the new TeX in Shale and the old picture elsewhere until the builder writes it again.
- More rows in the spec: [ADR-0001](0001-spec-driven-development.md) rows are SHOULD BE until each
  piece lands.
