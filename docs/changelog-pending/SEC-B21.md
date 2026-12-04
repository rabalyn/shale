### Security

- **Files from outside are read within budgets**: a `.base` file with YAML aliases is refused before it is parsed; an event of a calendar keeps at most 10 000 `RDATE` and 10 000 `EXDATE` values and the week view checks them in linear time; pictures are decoded only as PNG, JPEG, WebP, GIF or BMP; the answer of a web request is read through a cap and the transfer is stopped past it; a drop from another program on Wayland reads at most 16 kinds and 64 MiB; the picture of a diagram reads no file; the confining start accepts its policy only from a sealed file (SEC-059, SEC-060, QUERY-044).

### Added

- **A fuzz harness for the file parsers**: `cargo test --release -- --ignored dev_fuzz_` runs the readers of bases, calendars, pictures, mail, XML, bibliographies, Markdown front matter and links, and TeX formulas on mutated copies of the repository's own files (`SHALE_FUZZ_SECS` sets the seconds per target, DEV-121).
