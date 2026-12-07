### Fixed

- **A new TeX document in a folder below a file** (Windows): when the folder of a starter's extra file (such as `refs.bib`) cannot be made because a path part is a file, Shale now says "Could not create refs.bib" instead of taking Windows' "already exists" answer for a file that is kept (TEX-074).
