# ADR-0073: The engine contribution point: a compile service, and the Typst compiler as an add-on

- **Status**: Accepted (owner, 2026-12-12; two checks stay open, see the end of Consequences)
- **Date**: 2026-12-12
- **Specs**: EXT-220 to EXT-229 ([`docs/spec/addon-api.md`](../spec/addon-api.md), all SHOULD BE); amends the pointer of EXT-034
- **Issues**: #1026 (engines and sinks as extensions; this record is the engine half), #1118 (size goal), #1046 (the sandbox on Windows and macOS), #1130 (smaller add-on programs, later)
- **Builds on**: [ADR-0053](0053-typst-engine.md) (Typst built in behind the feature `typst`; "#810 may move the engine out"), [ADR-0055](0055-confinement-at-the-program-chokepoint.md) (confinement at the program chokepoint), [ADR-0056](0056-addon-api-source-protocol.md) (the protocol; decision 6 names engines and defines nothing), [ADR-0064](0064-network-allowlist-and-socket-relay.md) and [ADR-0065](0065-one-connection-broker.md) (the host alone opens connections)
- **Related**: [ADR-0019](0019-latex-export-managed-texlive.md) (LaTeX stays in core for now), ADR-0075 (reserved: git sync and site publish, a later batch)

## Context

ADR-0053 built the Typst compiler into `shale` behind the default cargo feature `typst`, and said that
#810 might move the engine out. ADR-0056 decision 6 lists "engines" next to sources and sinks, but only
sinks (EXT-132 to EXT-156) and importers (EXT-144 to EXT-148) have a contribution point so far. There is
no manifest table, no method and no sandbox rule for an engine.

The size report of #1118 (BUILD-067 to BUILD-069) measures what Typst costs in the shipped `dist` build:
**-25.6 MB unpacked and -11.0 MB gzip** when it leaves (the `typst`, `typst-layout` and `typst-pdf` crates
and about 120 more, with their own copies of hayro, skrifa, two_face and toml, and hayagriva's citation
styles). Core `hayagriva` (biblatex only) stays. Typst is the last big item of the size goal after
Matrix, and the owner wants Typst out **before the next release** (decision of 2026-12-10).

What the code looks like today (research for #1026, 2026-12-12):

- `src/pdf/typst/writer.rs` and the templates are built in every build (about 1100 lines); the
  compiler, export, book, packages and fonts (`compile.rs`, `export.rs`, `book.rs`, `reads.rs`,
  `packages.rs`, `fonts.rs`, about 2500 production lines) are behind the feature, with 36
  `cfg(feature = "typst")` sites.
- The Typst writer is **not** the document tree of EXT-149. It parses Shale Markdown itself and handles
  citations, the glossary, abbreviations, labels, boards, thesis and books. That tree has none of these
  nodes (`crates/shale-source-protocol/src/v1/doc.rs`).
- The compile has a budget today (SEC-089): a thread with a deadline of 60 s. Typst cannot be cancelled,
  so after the deadline the thread keeps running until it ends by itself.

## Options

1. **A compile service: the writer stays in core, only the compiler moves** (recommended). The host does
   everything it does today (reads the notes, embedded notes, pictures, comments, book assembly, thesis,
   the Typst writer, the bibliography, fonts the person chose, Typst Universe packages) and gives the
   helper a prepared **read-only folder**. The helper compiles it to one PDF. It is a pure function: no
   vault, no Markdown, no document tree, no network, no credential.
2. **The full writer in the add-on.** The add-on gets the notes as a document tree and writes the Typst
   source itself, as the sinks do (EXT-149). This needs a **document tree v2** with citation, glossary,
   abbreviation, label, page-break, board and thesis nodes, each with the safety rules of EXT-149 and
   SEC-086, and a second parser of the same Markdown in the add-on. Large, and it moves about 3000
   lines of writer that cost no size.
3. **Keep Typst built in.** No work, but the size goal of #1118 is not met.

## Decision

**Option 1** (owner decision T1, 2026-12-12: yes, a compile service only; the writer stays in core).
The decision has these parts.

1. **A new contribution point `[[engines]]`** in the manifest, with the protocol feature `engines` and
   the methods `engine/check`, `engine/compile` and `engine/result`, on the transport, sandbox and
   spool of the sinks (EXT-136, EXT-101). An engine declares `id`, `name`, `output = "pdf"`,
   `accepts = "typst"` and its `limits`.
2. **`engine/compile`**: the host hands over a **prepared read-only input folder** with `main.typ`,
   `refs.bib` (when the document cites), the pictures, the **checked** Typst Universe packages
   (`packages/`) and the fonts (`fonts/`). The folder is made of **hard links or read-only mounts** of
   the host's own files, never a copy of a big set of pictures (a thesis can have hundreds of MB of
   them). The helper writes into a write-only **output folder**.
3. **`engine/result`**: `outcome`, `pages`, `diagnostics` (level, file, line, text; every text through
   `remote_text`, EXT-017) and the file name `out.pdf`, which stays in the output folder as a spool
   handle (a blob; it does not travel in a message). The host checks it (a size cap, the `%PDF` start,
   the page count) before it takes it.
4. **A hard kill at the time limit.** The wall limit (60 s today, SEC-089) becomes a real kill of the
   helper process by the host, plus a memory budget where the system allows one. This replaces the
   detached thread that keeps running after the deadline: a security gain of the move.
5. **No network for the helper.** The host fetches Typst Universe packages (the SHA-256 check of
   TYP-010 stays on the host) and mounts them read-only.
6. **Without the add-on** (applied from the owner's rule for Matrix of the same day, ADR-0072 M4, **to
   confirm** for Typst): the add-on is **not installed by default**. Wherever Typst would be used (the
   export dialog with the engine Typst, and its settings) a note with a button opens the add-on's
   install and setup inside Shale (EXT-088, ADR-0056 decision 11); nothing installs without a click and
   nothing else changes. `shale export pdf --engine typst` without the add-on prints a hint with the
   install command and exits non-zero. The CLI has no exit code for a missing add-on yet (CLI-008: 5 is
   "no running Shale or a version mismatch", 7 "refused"), so the command ends with 1 (failed) and the
   hint; a code of its own would be a change of CLI-008.
7. **Speed.** The benchmarks `pdf.export.note.long` and `pdf.export.book.large` (BUILD-038) must not
   regress: the owner's rule is "no speed for size" (BUILD-070). The process start and the folder
   preparation are measured before the lane lands; hard links keep the cost of the folder small.
8. **Windows and macOS.** The sandbox is verified on Linux only (EXT-107). Until #1046, the engine runs
   **in process** on Windows and macOS, as Zammad does. The helper ships inside the app bundle on macOS
   (EXT-083), so the size win there is the gzip split only. Whether the size goal is Linux only is for
   the owner (it is measured on Linux x86-64).
   *Amended (#1046, 2026-12-14): macOS runs the engine as its own helper in its Seatbelt sandbox, as Linux does; only Windows
   still runs it in process.*
9. **LaTeX stays in core for now** (*superseded by [ADR-0078](0078-latex-engine-addon.md): LaTeX moved into an engine add-on, #1239*) (owner decision T4, 2026-12-12; a separate issue covers the later
   move). It has no size gain (a managed 330 MB TeX
   Live outside the binary, no crate), about 24k lines tangled with the Word export, the updater and
   the settings, and the host already confines LuaLaTeX per ADR-0055. If it moves later, it is a copy
   of this pattern with the program `lualatex` as a `programs` capability.
   Owner 2026-12-13: it moves out as an engine add-on (#1239) after the add-on SDK (#1269, ADR-0077), before the next release.
10. **Git sync and the site publish** are handled in a later batch (ADR-0075, reserved). They buy no
    megabytes and need a typed host git service. For the record, the owner's answers of 2026-12-12 for
    that batch: **T2** git sync becomes a helper with typed `git/*` requests; **T3** for the site
    publish the host pushes the output folder and the add-on never touches git.
11. **Helper size (#1130, owner S1, 2026-12-12).** Compiler settings such as `opt-level` and `panic`
    are chosen **per helper** only, and each needs a measurement that shows no slowdown where it
    matters (the owner's rule: no speed for size, BUILD-070). For Typst the benchmarks of EXT-228
    are that gate.

## Consequences

- **Size.** On the shipped Linux build `shale` loses about 25.6 MB unpacked and 11.0 MB gzip; the
  Typst helper `shale-source-typst` carries them and is an add-on (`crates/shale-addon-typst`). A guard
  test keeps the Typst crates out of `shale` on Linux (EXT-229), as `matrix_feature.rs` does for Matrix.
- **Core.** The cargo feature `typst` goes; about 3000 lines of writer, the templates, the packages
  download (335 lines) and the dialog stay. The 36 feature sites become calls to the engine.
- **Tests.** The tests that compile real Typst (`compile`, `book`, `math_safety`, `packages`) move with
  the compiler into the add-on crate; the writer tests stay in the host. The host tests use a fake
  engine add-on, as the Zammad fake does for sources.
- **Costs.** A process start and a folder preparation per export; one more add-on to ship and to keep
  in step with Shale (EXT-030). Fonts the add-on embeds are its own copies; STIX and Liberation may be
  shared with the core PDF export, which must be checked before the move so that nothing is embedded
  twice.
- **Safety.** The compile runs without vault, network or credentials, and a runaway document is killed
  instead of left running (SEC-089's remaining limit goes away).
- **Open checks, not decisions**: whether the size goal counts macOS and Windows (decision 8), and
  whether STIX and Liberation fonts can be shared with the core PDF export. Also to confirm: decision
  6 is the Matrix rule applied to Typst.
- **Later.** #1124 (a picture in another folder) and #1188 (person colours in the exports) touch the
  same files and land or rebase first. #1130 measures the helper's own size after the extractions.
