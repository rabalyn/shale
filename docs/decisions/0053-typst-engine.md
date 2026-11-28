# ADR-0053: Typst as a second template engine: embed the compiler, one writer, templates as data

- **Status**: Accepted (2026-11-27: the owner decided to ship it built in for now; extensions as packages are the epic #810)
- **Date**: 2026-11-27
- **Specs**: TYP-001 to TYP-005 ([`docs/spec/tex-export.md`](../spec/tex-export.md)), TYP-005 is the folder as a book
- **Issues**: #705
- **Report**: [`docs/typst-evaluation.md`](../typst-evaluation.md) (the numbers, the mapping tables, the gaps)
- **Builds on**: [ADR-0001](0001-spec-driven-development.md) (spec-driven), [ADR-0019](0019-latex-export-managed-texlive.md) (PDF export through LaTeX templates), [ADR-0024](0024-gpl-licence.md) (GPL-3.0-or-later), [ADR-0039](0039-thesis-citations-and-references.md) (the thesis syntax)

## Context

Shale's template engine is LaTeX only (ADR-0019): a managed TeX Live of about 330 MB, LuaLaTeX and
biber as processes, a compile of several seconds. Many current thesis templates are not written for
it any more but for **Typst**, for example the Typst Universe package `modern-hsh-thesis` (the
template of the Bachelor thesis in `docs/hsh-templates.md`). The owner asked on 2026-11-26 to explore it:
Typst is a Rust library, so Shale could **embed** it, with no TeX Live, no child process and a compile
in milliseconds. The prototype measured +41.5 MB (+45 %) for it. **On 2026-11-27 the owner decided to ship Typst built in for now** and to plan, as a separate epic (#810), an add-on / extension API in which optional features such as this one become separate packages; this record is the built-in decision and #810 may move the engine out later.

## Options

1. **LaTeX only (today).** No new code, no new dependency. People who want a Typst template port it to
   a LaTeX set by hand or go without. The managed TeX Live stays the only way to a themed PDF.
2. **Typst as a second engine, embedded** (`typst`, `typst-pdf` and `typst-assets` as crates): one
   process, no download, a template is a function that a note's properties call. A second writer to
   keep next to the LaTeX writer.
3. **Typst as a second engine through the `typst` command-line program**: a managed download like
   TeX Live, a child process, the compile output as text. Smaller binary, but a download of its own and a
   second engine manager for a program that is a single static file.
4. **Typst instead of LaTeX.** Out of scope: the tuda-ci sets, biber and every LaTeX template people have
   (ADR-0019) would be given up.

## Decision

Option 2. The engine stays behind a **cargo feature `typst` that is a default feature**, rather than losing its gate:
the release build (default features) has it, and `cargo build --no-default-features` builds without it, so the 120 crates
and 9 MB of fonts can still be left out for a quick build, for a test of the other engines, or when #810 moves the engine into an
add-on. The gate costs a few `cfg`s (the compile and the export of a note; the writer and the templates are built in every
build) and keeps the later move cheap, so it is kept. The user reaches the engine through the **PDF export dialog**: an engine choice
**Typst** next to Built-in and LaTeX template, for a note or a folder (TYP-005), with the limits shown (TYP-004); the command line gets
`export pdf --engine typst` through the options field `ExportOptions::typst`. The prototype's `shale --typst-pdf` mode is removed.

1. **One writer per target language, one block model.** The Typst writer reads the blocks of the
   LaTeX writer (`tex::blocks`), so the two exports cannot disagree about what a heading, a list, a
   table, a label or a callout is; the two things that differ are written twice: the inline text
   (the prototype has a small scanner of its own; a real writer would share the styled pieces the LaTeX
   writer takes from the reading view's painter) and the math (TeX to Typst, below).
2. **A template is a function and a mapping of fields.** A LaTeX kind names a class, a mapping and fields
   (`\title{…}`); a Typst kind names a file or package, a function (`#show: thesis.with(…)`), the same
   three mappings (thesis = book, pub = article, beamer) and fields (property → named argument, as text,
   a list or a date). `template.rs` holds it as data; a catalogue entry (#703) would say it in a TOML
   file the way `kinds/<kind>.toml` does.
3. **Typst Universe is fetched, not shipped.** A package is `https://packages.typst.org/preview/<name>-<version>.tar.gz`
   (a pinned version, a checksum recorded in the catalogue entry, as for tuda-ci: ADR-0019); the compile
   reads its files from a per-vault cache and fetches nothing else. The prototype does not fetch.
4. **Math is the open problem.** Typst math is not TeX math. The prototype translates the common subset
   itself (about 150 lines); a real engine would take a converter crate (`tex2typst-rs`, `mitex`: to be
   evaluated, their licences and sizes were not checked) or write Typst math in the note.
5. **The default build has it.** `typst`, `typst-pdf` and `typst-assets` are optional dependencies that the default
   feature `typst` turns on; the writer and the templates are built (and tested) in every build, the compiler only with the feature.
   Tests and clippy run both ways (default, and `--no-default-features`).

## Consequences

- **Binary size**: about +41 MB (+45 %) on the release build (91.4 to 132.9 MB, see the report); the dependency count grows by 125 packages, 9.3 MB of it fonts that `typst-assets` embeds. (#815, TYP-008: those fonts are no longer embedded; Typst's fonts are the export fonts of ADR-0040 plus Libertinus Serif, 1.2 MB, and the fonts Shale bundles anyway. See the size in the changelog entry of #815.)
- **Licence**: every new crate is MIT, Apache-2.0, BSD, Unicode-3.0 or Unlicense (the typst crates are
  Apache-2.0); no copyleft, none that ADR-0024 does not already list. The embedded fonts are OFL-1.1,
  the GUST Font License and DejaVu's (all free, as the fonts of ADR-0040); their licence texts must ship
  with the binary (the `NOTICE` of `typst-assets`), as `assets/fonts/` does for Shale's own.
- **Two lock files' worth of duplicates**: `typst` pulls its own copies of `hayro`, `skrifa`, `fontdb`,
  `toml` and `quick-xml` at other versions than the vendored and patched ones Shale uses (BUILD-044,
  #646); a Typst build compiles two PDF readers.
- **A second set of known gaps** next to the LaTeX writer's: abbreviations and the glossary
  (written by Shale without a package, TYP-007, #815) and callout colours (TYP-006) were gaps of the prototype and are closed; CSL styles (Typst reads `.csl` files, so
  Shale's styles could be passed), fonts (ADR-0040 would need a second resolver).
- **Maintenance**: Typst releases often and has broken its Rust API between minor versions (0.15 here:
  `World`, `FileId`, `RootedPath` are new); the engine follows its releases like `hayro` does.

## Risks

1. **Size and build time**: +41 MB and +18 % CPU time for a release build, now in every default build and in the test cycle of
   `land.sh`; accepted by the owner. `--no-default-features` is the way to build without.
2. **API churn of the typst crates** between minor versions; the prototype is pinned at 0.15.1.
3. **Package trust**: a Typst package is code that runs in the compiler's sandbox (no files outside the
   project, no network, but plugins in WebAssembly: `wasmi` is in the tree). Fetching needs the pinned
   checksum, and plugin packages may be refused.
4. **Two engines to keep equal** as the thesis syntax grows (ADR-0039): every new block has two writers,
   and the callout and glossary rows of the LaTeX export show that the second one lags.
5. **Math fidelity** of the TeX to Typst translation for anything beyond the common subset.
6. **Typst's PDF is not PDF/A-conformant by default** and tuda-ci's PDF/A needs of TEX-007 would not carry
   over (Typst has PDF/A-2b and A-3b options: `PdfOptions::standards`).

## Settled by the owner (2026-11-27)

- The engine is wanted and the size is acceptable for now: built in, not a download.
- The first release has the three stand-in templates; `modern-hsh-thesis` and the catalogue (#703) follow, and #810 decides how
  optional features are packaged.

## Was to confirm

- Whether the engine is wanted at all, and whether the size (report) is acceptable for the release.
- Whether Typst may be a download (like TeX Live) instead of a crate, to keep the binary small.
- Whether the first target is `modern-hsh-thesis` (the owner's concrete case) or the general catalogue (#703).
