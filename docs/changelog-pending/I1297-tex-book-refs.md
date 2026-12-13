### Fixed

- A LaTeX book whose headings are not numbered (the setting Number headings is off, or a front matter chapter) no longer prints `??` for a reference to a chapter or section: the reference is the heading's title, as a link (#1297). Figures, tables and equations of such a book count on from 1 instead of `0.1` (the export says so), a chapter without a number sets its title as the running head instead of keeping "Inhaltsverzeichnis", and so does the text of the top folder note after the contents.

### Added

- The export window says "Headings are not numbered" while the setting Number headings is off, with what that means for the export and a link, "Number headings…", that opens Settings at that setting (#1297).
