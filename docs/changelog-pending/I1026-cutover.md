### Changed

- **Typst is an add-on** (#1026): the Typst compiler is no longer part of Shale on Linux; the PDF export with the engine **Typst** is made by the **Typst** add-on, a program of its own that runs shut in its sandbox, sees only the files of that one export (the note, its pictures, the fonts you chose, the template's packages) and is ended when it takes longer than 60 seconds or you press Cancel. The PDF, the fonts, the templates, the error messages, the progress and the cancel are what they were. Shale without it is about 25 MB smaller (11 MB packed). The add-on is **not installed by default**: choose Typst in the export dialog without it and the dialog says so with a button that opens the add-on's page (Export stays off for Typst only); `shale export pdf --engine typst` without it prints a hint on stderr, exits with 1 and writes no file. On Windows and macOS the add-on runs inside Shale for now, because its sandbox is not verified there yet.
- **The page of an add-on with an engine shows it**: Settings → Add-ons → Typst has an engine section with the version of the compiler and the fonts it brings, or, when the add-on does not fit this Shale, that the engine is disabled and why.

### Removed

- **The cargo feature `typst`**: `cargo build --no-default-features` builds without the Matrix client only; the Typst compiler is in the crate `shale-addon-typst`. A build from source that wants Typst on Linux builds the helper `shale-source-typst` too (every `cargo build` does, it is part of the workspace).

### Internal

- The export fills a read-only input folder for the add-on (`src/typst_engine.rs`): pictures and the fonts you chose are hard links of your own files, nothing big is copied where links work; the counts are logged (`typst input folder`) and measured by the new benchmark scenarios `pdf.typst.folder.note`, `pdf.typst.engine.check`, `pdf.export.note.typst` and `pdf.export.book.typst`. `tests/typst_feature.rs` keeps the compiler crates out of `shale` on Linux. The macOS bundle checks `shale-source-typst` and its manifest.
