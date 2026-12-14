# Typst as a second template engine: evaluation (#705)

Written 2026-11-27 on `claude/typst-705`, before the decision. Decision record: [ADR-0053](decisions/0053-typst-engine.md) (Accepted: the owner decided the same day to ship Typst built in, so its recommendation below not to ship it was not followed; the numbers stand).
Specs: TYP-001 to TYP-003 in [`spec/tex-export.md`](spec/tex-export.md). Everything below was measured or
read in this prototype; where something is from memory and not checked, it says so.

## In short

- **It works.** A note with a title page, contents, headings with labels, nested lists, a table with a
  caption, a labelled equation, citations from a `.bib`, a callout, code, a bibliography and a list of
  figures compiles in the process to a 5-page PDF in **about 80 ms** (first run 114 ms), with no
  TeX Live and no child process. (The prototype was reached by a command-line mode, `shale --typst-pdf`, which is gone; the engine is now the choice **Typst** in the PDF export dialog.)
- **The price is the binary: +41.5 MB (+45 %)** on a 91.4 MB release build. That is more than a third of
  the size of the managed TeX Live's download (about 100 MB) for something that replaces only the part of it
  that Typst templates need; see "Binary size" for what could shrink it.
- **Licences are not a problem.** 125 new crates, all MIT, Apache-2.0, BSD, Unicode-3.0 or Unlicense; the
  fonts are OFL, GUST and DejaVu. Nothing copyleft; ADR-0024 (GPL-3.0-or-later) is not touched.
- **The writer is the easy half, math and templates are the work.** Blocks, inline markup, labels, references and
  citations map one to one onto Typst. TeX math has to be translated (the prototype does a subset),
  and a real Typst Universe template is a function whose arguments Shale has to know (a catalogue entry, #703).
- **Recommendation: do not ship it now; keep the prototype branch.** Proceed (as a separate, later step,
  in a release of its own) only if the owner wants Typst Universe templates such as `modern-hsh-thesis` more than a
  45 % larger download. If it goes ahead: a build option first, off in the default release; math through a
  converter crate; templates as catalogue entries fetched at a pinned version. The alternative that costs
  no binary size is a port of the one template people ask for to a LaTeX set (`docs/hsh-templates.md`).

## What was built

| Part | Where | Always built |
|---|---|---|
| Markdown to Typst writer (TYP-001) | `src/pdf/typst/writer.rs` | yes (tested in every build) |
| Templates as data, three stand-ins (TYP-002) | `src/pdf/typst/template.rs`, `*-lite.typ` | yes |
| In-process compile to PDF, `shale --typst-pdf` (TYP-003) | `src/pdf/typst/compile.rs`, `cli.rs`, `main.rs` | only with `--features typst` |

Without the feature `typst`, `typst-pdf`, `typst-layout` and `typst-assets` are not compiled; the writer and the
templates are plain text and are built only in test builds (a release build does not contain them).

## Measurements

Machine: the dev box, loaded by other agents' builds (load average about 20), so times are rough.
Release profile as `cargo build --release` (strip = symbols, no LTO), same commit, same target dir.

| | default | `--features typst` | difference |
|---|---|---|---|
| Release binary | 91,373,048 B (87.1 MiB) | 132,888,736 B (126.7 MiB) | **+41,515,688 B (+39.6 MiB, +45 %)** |
| Packages in the normal dependency tree (Linux) | 418 | 543 | **+125** |
| CPU time of the release build (`user`) | 999 s | 1,183 s | +184 s (+18 %) |
| Wall time of the compile step | 4 m 00 s | 4 m 00 s | the typst crates were built on top of cached shared ones |
| Compile of the sample note (5 pages) | none | 114 ms, then 77 and 80 ms | writer: 0.5 ms |

Not measured: the compile time of LaTeX on the same note (no LuaLaTeX on this machine; the report on TeX
Live in ADR-0019 is the reference), the dist profile (fat LTO, BUILD-044), and macOS and Windows sizes.

### Binary size

- **Fonts: the font files are 9.3 MB** of the 41.5 MB. `typst-assets` with its `fonts` feature embeds Libertinus Serif, New
  Computer Modern (text and math) and DejaVu Sans Mono. The compile could instead use the fonts Shale
  already finds (ADR-0040: the system, the vault, the TeX Live) and embed only New Computer Modern Math, which Typst needs
  for formulas; most of the 9.3 MB would go.
- **Two PDF stacks.** `typst-pdf` pulls `krilla` and with it its own `hayro` 0.7, `skrifa` 0.42, `fontdb` 0.23, `resvg`,
  `tiny-skia`, `toml` 0.8, `quick-xml` 0.42, next to Shale's vendored and patched `hayro` 0.10, `skrifa` 0.49 and 0.50
  and the rest (BUILD-044, #646). Unifying them is not possible while Shale vendors patched copies.
- Other sources of size: `wasmi` (Typst plugins), `icu_segmenter` data, `rayon`, `typst-html`, `typst-svg`
  (needed by `typst` itself; `typst` has no feature to leave them out).
- A **compile on a separate, optional download** (the `typst` command-line program, option 3 of the ADR)
  costs no binary size, but it is a second managed program like TeX Live and the output is text to parse.
- The size-report tool (BUILD-045) was not run; the numbers above are file sizes. `cargo bloat`-style
  attribution per crate would be the next step before deciding.

### Dependencies (extra packages)

125 more packages; the biggest groups are the `typst-*` crates (13), `krilla`, `resvg`, `usvg`, `tiny-skia`,
`hayro` (second copy), `wasmi`, `icu_segmenter`, `rayon`, `rustybuzz`, `palette`, `ciborium`, `comemo` (Typst's
incremental cache) and `ecow`. The list is `cargo tree --features typst` minus `cargo tree`. `Cargo.lock` gains
about 1,500 lines (it holds the optional crates even when the feature is off).

## Licences

The project has no `deny.toml`; the policy is ADR-0024: every crate in `Cargo.lock` is GPL-3 compatible. The new ones, by licence field:

| Licence | Crates | Notes |
|---|---|---|
| MIT OR Apache-2.0 / Apache-2.0 OR MIT / MIT/Apache-2.0 | 77 | used under MIT |
| MIT | 20 | |
| Apache-2.0 | 18 | all `typst-*` crates, `typst-assets`, `comemo`, `ecow` |
| Unicode-3.0 | 3 | `icu_segmenter`, `icu_segmenter_data`, `icu_provider_blob` (ICU data, already listed in ADR-0024) |
| BSD-3-Clause | 2 | `tiny-skia`, `tiny-skia-path` |
| BSD-2-Clause | 2 | `kamadak-exif`, `mutate_once` |
| Unlicense/MIT | 2 | `csv`, `csv-core` |
| Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | 1 | |

Apache-2.0 is compatible with GPL-3.0-or-later (one way, which is the direction Shale uses it). No MPL, LGPL, GPL or AGPL.

The embedded fonts (`typst-assets/NOTICE`): Libertinus Serif under OFL-1.1; New Computer Modern under the GUST Font
License (the Regular text face under a distribution exception); DejaVu Sans Mono under the Bitstream Vera/DejaVu licence;
the Foxit PDF standard fonts (probably not linked, as nothing reads them; not checked), ICC profiles under CC0. All allow redistribution
in a binary; **the NOTICE text has to ship with the program** (as `assets/fonts/` licence files do, ADR-0040), and a font
that is only embedded in a PDF follows ADR-0040's rules (OFL and GUST allow it; the `fsType` check is done by Typst).

`cargo audit` was not run on the new lock entries (BUILD-009 runs it on tags); an advisory on any of the 125
crates would become an issue as usual.

## The writer: what maps and what does not

The writer reads the same `Block` list as the LaTeX writer (`tex::blocks::parse_anchored`), so headings,
lists, quotes, tables, labels, callouts and markers are found by the same code. Inline text has its own scanner
here (the LaTeX writer reads the styled runs of the reading view's painter, which needs a vault and fonts).

| Markdown | LaTeX writer | Typst writer (prototype) | State |
|---|---|---|---|
| Headings, nested from `#` | `\chapter`, `\section`, … by kind | `=`, `==`, …; the first `#` is the title | done |
| `{#sec:id}` and `@sec:id` | `\label`, `\ref` | `<sec:id>`, `#ref(<sec:id>)` | done |
| `**`, `*`, `_`, `~~`, `==`, `` ` `` | `\textbf`, `\textit`, `\sout`, colour box, `\texttt` | `#strong`, `#emph`, `#strike`, `#highlight`, raw | done; colours, underline, super/subscript and tags not |
| `[text](url)`, wiki links to headings | `\href`, `\hyperlink` | `#link`; wiki links are their text | links to headings: not yet |
| Lists, tasks, numbers | `itemize`, `enumerate` | `-`, `3.`, ☐ / ☒ | done (depth is free in Typst) |
| Quotes | `quote` env | `#quote(block: true)` | done |
| Code | `lstlisting`-like box | raw block, language kept | done; syntax colours are Typst's |
| Tables, with a caption and a label | `xltabular`, `\caption` | `#table`, `#figure(kind: table)`, `<tbl:id>` | done; column widths by content not set |
| Pictures, with a label and a caption | `\includegraphics`, `figure` | `#image`, `#figure`, `<fig:id>` | done for files next to the note; other formats are not converted, drawings and PDFs not |
| Display and inline math, `{#eq:id}` | `\[…\]`, `\(…\)` | `$ … $`, `<eq:id>` | **subset only**: letters, scripts, `\frac`, `\sqrt`, Greek, operators, relations, fonts; matrices, `cases`, `align`, `aligned`, `gather` and `\tag` too (#815); other environments are warnings |
| Citations `[@k, p. 12]`, `-@k`, `@k` | biblatex `\parencite` etc. | `#cite(<k>, supplement:, form:)` | done; style is the template's (`#bibliography(style:)` not set; Typst reads `.csl`, so Shale's CSL styles could be passed) |
| Bibliography, lists of figures and tables | `\printbibliography`, `\listof…` | `#bibliography`, `#outline(target: …)` | done |
| Abbreviations and glossary | `glossaries-extra` | written by Shale as text and a grid, no package (TYP-007) | `glossarium` would add links and a back-reference list |
| Footnotes | `\footnote` | `#footnote[…]` | done |
| Callouts | `tcolorbox` per type with icons | one `#shale-callout` box | box only; types, colours (ADR-0044) and icons not |
| Alignment wrappers, page breaks, rules | environments, `\newpage` | `#align`, `#pagebreak`, `#line` | done |
| Fonts (ADR-0040), PDF/A, colours of the note's `print-*` | many | none | not done |
| Books (BOOK) | `book.rs` | none | not done |

Tests: `src/pdf/typst/writer_tests.rs` (12 tests, run in every build) and `compile_tests.rs` (2, with the feature; one compiles
a note with every block kind and asserts that the compiler found no unresolved label or reference and no warning).

## Mapping of templates to Shale's kinds and fields

A LaTeX kind of Shale is `kinds/<kind>.toml`: `class`, `mapping` (article, book, beamer, letter, poster), `options`, `preamble`,
`[[fields]]` with `key` (the property of the note), `command` or `komavar`, `required`, `default`, `choices`. A Typst template is a
function; the same record needs different parts:

| LaTeX kind field | Typst equivalent | In the prototype |
|---|---|---|
| `class = "tudapub"` | the file or package and the function: `#import "@preview/pkg:1.0.0": thesis` | `Template.file`, `Template.function` |
| `mapping = "book"` / `"article"` / `"beamer"` | how the note's headings reach the template (depth of a chapter, a section, a slide) | `Template.kind`: `Thesis`, `Pub`, `Beamer` |
| `[[fields]] key = "author"`, `command = "author"` | a named argument: `author: "…"` | `Template.fields`: key to argument |
| a field with several values (`supervisor`) | an array: `supervisors: ("A", "B",)` | `Arg::List` |
| a date | `datetime(year:, month:, day:)` (templates often call `.display()`) | `Arg::Date` |
| `choices` | a string the template matches on (a degree, a faculty) | not needed; same TOML field |
| `options`, `preamble` | further named arguments (colour, logo as `image(…)`, language), or `#set` and `#show` rules before the document | partly: `lang`; a logo or colour would be a field of kind "image" or "choice" |
| `logo` | `image("logo.pdf")` as an argument; files of the package or the vault | not done |
| `table_caption`, `figure_caption` | `#show figure.where(kind: table): set figure.caption(position: top)` | in the template, not the writer |

The three stand-ins (`thesis-lite`, `pub-lite`, `beamer-lite`) take the title and the language, and: thesis: author, matriculation,
supervisor(s), faculty, degree, date; pub: authors, abstract, date; beamer: author, institute, date. They are written for this prototype
(about 25 lines each) and are **not** copies of any package.

### Typst Universe templates (from memory, not checked: nothing was downloaded)

The names below are what I know of Typst Universe; **their argument names and versions must be read from the packages
before a catalogue entry is written**. Do not rely on this table.

| Package (Universe) | Shale kind | Properties that would map | Remarks |
|---|---|---|---|
| `modern-hsh-thesis` (the one of `docs/hsh-templates.md`, v1.1.1 there) | thesis (book) | title, author, matriculation number, supervisors, faculty, degree, date, language | the owner's case; its title page and its coloured boxes would come from the template; it uses `glossarium`-style glossary, which the writer cannot write |
| `charged-ieee` (IEEE conference paper) | pub (article) | title, authors (with affiliations: a dictionary, not a list), abstract, keywords | authors need a structured value; Shale properties are flat |
| `clean-acmart` | pub | like IEEE; ACM format fields | the same |
| `basic-report`, `ilm` | thesis or report | title, author, date, abstract | simple ones; good first catalogue entries |
| `touying` (slides, themes), `polylux` | beamer | title, author, institute, date; frames from `##` | a frame is `== Title` with content below; touying also wants `#slide[…]` bodies in some themes: the writer would have to open a function per slide |
| `glossarium`, `mitex` | libraries | | glossary and TeX math (below) |

A kind written for a Typst package would live where the LaTeX sets do (`templates/typst/<set>/kinds/<kind>.toml`), with
`engine = "typst"`, the package name and version, the SHA-256 of its archive, and the fields above.

### How Universe packages would be fetched

Packages are `https://packages.typst.org/preview/<name>-<version>.tar.gz` (the scheme of the Typst CLI; to be confirmed
against the current index when it is built). The prototype's `World` does not fetch: a file that lives in a package is
"not found". A real one would (1) download a pinned archive on the person's say-so, as the TeX Live and tuda-ci are
downloaded (ADR-0019, TEX-006), (2) check its SHA-256 from the catalogue entry (no trust on first use), (3) unpack it into a
per-vault cache under `templates/typst/packages/<name>/<version>/`, and (4) answer `file()` for `@preview/name:version` from
that folder, and for nothing else. Typst has no network or file access outside the project, but a package may load a
**WebAssembly plugin** (`wasmi` is in the tree): the catalogue should refuse plugin packages or list them one by one.
No package was downloaded, built or run for this report.

## What a real engine would still need

1. **Math.** The subset translator is about 150 lines and covers common formulas. Environments (`align`, `cases`,
   matrices), `\left…\right` pairs, `\operatorname`, accents on groups and user macros are not covered; the compile
   would fail or show wrong math. Candidates: the crates `tex2typst-rs` or `mitex` (found on crates.io; their licence,
   size and coverage were not checked), or the package `mitex` run inside Typst (a WebAssembly plugin). The note's
   formula SVGs (ADR-0042) could also be passed as pictures, at the cost of selectable math.
2. **Inline text on the shared painter.** The LaTeX writer's inline pass takes colours, highlights, tags and wiki links
   from the reading view's painter. A Typst writer on the same pass would need that pass to return a neutral list of
   styled runs (it returns egui types now); then both writers would share it.
3. **Citations in Shale's styles.** Typst formats citations itself (hayagriva, the library Shale already uses for CSL); the
   styles of `assets/csl/` can be handed to `#bibliography(style: "…csl")`, so the two engines would agree.
4. **Fonts and PDF/A.** ADR-0040's resolver would feed Typst's `World`; `PdfOptions::standards` has PDF/A options, but
   TEX-007's rules were not looked at.
5. **Books, boards, the dialog, the settings page, the error display.** None of it exists for Typst; the compile
   errors come as messages with spans that would map to the `.typ` text, not the note.
6. **Tests against a real corpus.** The tests here are the writer's text and one compile of a stand-in template.

## Risks

See the ADR. In one line each: the size (45 %), the API churn of the typst crates (0.15 changed `World` and
`FileId`; every minor version needs work), two PDF stacks in one binary, the trust in packages (WebAssembly),
two writers to keep equal as the thesis syntax grows, and TeX math.

## Recommendation

1. **Do not land this in the batch.** It is a prototype; the owner discusses it first (as the issue says).
2. **Decide on the size.** If +41 MB is acceptable (the managed TeX Live is 330 MB on disk and Shale is not small), the
   next steps are, in order: (a) the font cut (embed only the math font; about 8 MB less), (b) a math converter, (c) a
   catalogue entry for `modern-hsh-thesis` as the first real template, fetched at a pinned version, (d) the dialog
   (an engine choice next to the template set), (e) the callouts and the glossary.
3. **If it is not acceptable**, keep the writer and the compile in the branch, close the issue with the numbers, and
   port the one wanted template to LaTeX (`docs/hsh-templates.md` already shows the HsH LaTeX thesis works).
4. A **middle way** worth one more measurement: Typst as a separate, optional download (the `typst` program, a few tens of MB, not measured)
   driven like LuaLaTeX. No binary growth, no licence or API-churn exposure, a second engine manager.

## How to try it

```sh
cargo build --release --features typst
target/release/shale --typst-pdf note.md out.pdf --template thesis --bib refs.bib --emit-typ out.typ
```

`--template` is `thesis`, `pub` or `beamer`; pictures are read next to the note.
