# ADR-0044: Callouts: Obsidian's syntax, one model, colours from the theme, Shale's own icons, the fold mark in the file

- **Status**: Accepted (2026-11-26; the owner's decisions on #730)
- **Date**: 2026-11-26
- **Specs**: EDIT-158 to EDIT-163 ([`docs/spec/links-and-editor.md`](../spec/links-and-editor.md)), CFG-085 ([`docs/spec/vault-and-files.md`](../spec/vault-and-files.md)), PDF-044, TEX-068, SITE-086, DOCX-021
- **Issues**: #730
- **Builds on**: [ADR-0001](0001-spec-driven-development.md) (spec-driven), EDIT-142 (the carousel, #711)

## Context

People who try Shale as a drop-in replacement for an Obsidian vault have notes with callouts
(`> [!info] Title`, with colours, icons and folds). The only callout Shale knew was
`> [!carousel]`; any other callout showed as a plain quote with the marker as text, in the editor,
the reading view and every export.

## Decision

1. **One model, one parser.** `callout::find` reads a callout as: type (case-insensitive, 13
   built-in types with Obsidian's aliases, an unknown type is a `note`), an optional fold mark
   `-` or `+`, an optional title, and the body as a line range, with nesting (`> > [!todo]`). The
   markdown is not changed and stays valid for Obsidian and GitHub. `[!carousel]` is one type of
   the same parser; its behaviour (EDIT-142 to EDIT-144) does not change. The default title is the
   name of the type in the language of the note (`thesis::Lang`: German or English).
2. **Colours come from the theme.** Each type takes a hue from the palette of the window (link blue,
   operator cyan, accent, `good`, `warn`, `link_missing`, keyword magenta, `quote` grey) and gets a
   bar, a tint and a title colour, derived as CFG-064 and CFG-082 derive the other colours: the tint
   is a share of the hue over the background, reduced until `text` reads on it, the title colour is
   moved towards white or black until it reads on the tint, the bar until it has 3 against the
   backgrounds. So every built-in theme and every user theme passes the contrast checks, and the
   test says so.
3. **Icons are Shale's own** (owner decision; not Obsidian's Lucide shapes, which would match
   Obsidian's look but add a licence and a look that is not Shale's). A shape is **path data** on a
   24 by 24 grid (`M L H V C Z`, absolute, as in SVG), defined once. `layout::paint_icon` draws it
   with the painter; the exports read the same data: path operators for the PDF, TikZ for LaTeX,
   inline `<svg>` for the site. There is no SVG renderer crate and none is added.
4. **The fold state is the file's** (owner decision; unlike Obsidian, whose fold state lives in
   the view). A click on the title of a foldable callout, in the reading view or in the editor,
   flips the mark `-`/`+`: one character, through the note's normal save (atomic, conflict check,
   debounce) and as one undo step. A note that cannot be written still folds on the screen and says
   the mark was not saved. Consequences accepted: a fold is a one-character diff for sync and git;
   nothing is written on open, close or scroll; the guide says folding changes the file. Folding
   works in the editor too, with a chevron, one dimmed "…" line for the hidden body, and find and
   go-to-line opening a folded callout (which writes `+`, since the text has to show).
5. **Print uses a fixed palette.** PDF, LaTeX, Word and the site's default stylesheet colour the
   types with one light palette that is the same in every theme and readable on white, not the
   colours of the window (paper is light; a theme's dark tint would print as a dark box). LaTeX
   writes one `tcolorbox` style per type in the preamble of every set, with the icon as a TikZ path.
   A folded callout prints open; the site uses `<details>`/`<summary>` and the classes of Obsidian
   Publish (`callout`, `data-callout`, `callout-title`, `callout-content`).
6. **Custom types come later** (phase 7, EDIT-162): a table in the vault's `.shale` settings with a
   colour, one of the built-in shapes and aliases.

## Phases

0 spec and this record; 1 model, parser, palette and icons (the carousel reads its head through the
parser); 2 reading view with folding; 3 editor with folding; 4 PDF, site and Word; 5 LaTeX with a
podman test; 6 the guide, after #728; 7 custom types.

## Consequences

- The reading view and the editor need the same "flip the mark" code, so phase 2 comes before 3.
- `prepare_for_export` (EDIT-154) is where the exports will see a callout once (phase 4).
- The carousel's old rule "a `[!carousel]` without images is a plain quote" becomes "a note
  callout" when the reading view draws callouts (EDIT-158).
