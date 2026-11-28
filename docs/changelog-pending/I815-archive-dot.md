### Fixed

- **Installing a Typst Universe template works with the real archives**: the archives of packages.typst.org start with a folder entry named `./`, which the archive reader refused ("the archive has an entry named "." (no name)"), so every install failed. A folder entry that is only `.` or `./` is now skipped; `..`, absolute names, links and the size limits are refused as before (TYP-010, TEX-006, #815).
