### Added

- **Typst for a folder as a book** (TYP-005, #815): the export dialog of a folder offers **Typst** with the templates Thesis and Article, and `shale export pdf <folder> --engine typst` makes the same book. The chapters come in the reading order with the folder note's text first, a subfolder is a part, front matter has roman page numbers and an appendix letters, embedded notes are written out, images from the web follow the box, labels work across the chapters, and a book of its own is a part with labels of its own. All books share one bibliography at the end (Typst has one), and a link to another note prints its text.
- **Pictures from the web in a Typst export**: with the box **Include images from the web**, a picture that was fetched is printed in the Typst PDF of a note too (it stayed a link before).

### Changed

- `export pdf --engine typst` no longer refuses a folder; `--template beamer` (Slides) with a folder is a usage error (CLI-037).
