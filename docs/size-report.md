# Binary size report

What occupies the Linux x86-64 release binary of Shale **0.9.0-rc.1** (2026-11-28): **131.69 MiB** loaded (`138 089 202` bytes). This is the build of the profile `size-report`, which keeps the symbols and has no LTO, so that every byte can be attributed to a crate (see [how it is made](#how-it-is-made-and-what-to-keep-in-mind)). The file is 167.53 MiB, 131.66 MiB stripped. The binary that is shipped (profile `dist`: fat LTO, stripped) is smaller than this.

[![Size by group of crates](size-pie.svg)](size-pie.svg)

The picture opens the SVG file, where hovering a slice shows its size.

## By group

| Group | Size | Share |
|---|---:|---:|
| Embedded files | 31.00 MiB | 23.5% |
| Other | 23.98 MiB | 18.2% |
| Shale | 14.20 MiB | 10.8% |
| Strings and unwind data | 11.47 MiB | 8.7% |
| UI | 8.28 MiB | 6.3% |
| Citations and Unicode data | 7.68 MiB | 5.8% |
| Rust std | 6.82 MiB | 5.2% |
| PDF | 6.31 MiB | 4.8% |
| Text and fonts | 5.35 MiB | 4.1% |
| GPU | 4.10 MiB | 3.1% |
| Images, audio and regex | 3.74 MiB | 2.8% |
| TLS and crypto | 3.06 MiB | 2.3% |
| Syntax highlighting | 2.21 MiB | 1.7% |
| SQLite | 1.85 MiB | 1.4% |
| D-Bus | 1.63 MiB | 1.2% |

## The 25 biggest crates

Names in brackets are no crates: what the linker makes (`[linker tables]`, `[merged strings]`), the unwind tables, files that are embedded, padding to the alignment of a section.

| Crate | Size | Share | Group |
|---|---:|---:|---|
| `[embedded files]` | 31.00 MiB | 23.5% | Embedded files |
| `shale` | 14.20 MiB | 10.8% | Shale |
| `[unwind data]` | 10.70 MiB | 8.1% | Strings and unwind data |
| `typst_library` | 6.50 MiB | 4.9% | Other |
| `[linker tables]` | 4.36 MiB | 3.3% | Other |
| `hayagriva` | 3.96 MiB | 3.0% | Citations and Unicode data |
| `core` | 3.27 MiB | 2.5% | Rust std |
| `aws_lc_sys` | 2.35 MiB | 1.8% | TLS and crypto |
| `egui` | 2.00 MiB | 1.5% | UI |
| `two_face` | 1.83 MiB | 1.4% | Syntax highlighting |
| `libsqlite3_sys` | 1.81 MiB | 1.4% | SQLite |
| `skrifa` | 1.72 MiB | 1.3% | Text and fonts |
| `naga` | 1.61 MiB | 1.2% | GPU |
| `std` | 1.59 MiB | 1.2% | Rust std |
| `hayro_interpret` | 1.56 MiB | 1.2% | PDF |
| `citationberg` | 1.56 MiB | 1.2% | Citations and Unicode data |
| `alloc` | 1.42 MiB | 1.1% | Rust std |
| `wgpu_core` | 1.40 MiB | 1.1% | GPU |
| `accesskit_unix` | 1.36 MiB | 1.0% | UI |
| `zbus` | 1.30 MiB | 1.0% | D-Bus |
| `typst_layout` | 1.28 MiB | 1.0% | Other |
| `epaint` | 1.17 MiB | 0.9% | UI |
| `icu_collator` | 1.14 MiB | 0.9% | Citations and Unicode data |
| `wasmi` | 1.13 MiB | 0.9% | Other |
| `hypher` | 1.12 MiB | 0.8% | Other |

## By section of the file

| Section | Size | Share |
|---|---:|---:|
| `.text` | 65.91 MiB | 50.1% |
| `.rodata` | 47.44 MiB | 36.0% |
| `.eh_frame` | 6.38 MiB | 4.8% |
| `.rela.dyn` | 4.22 MiB | 3.2% |
| `.gcc_except_table` | 3.46 MiB | 2.6% |
| `.data.rel.ro` | 3.06 MiB | 2.3% |
| `.eh_frame_hdr` | 877.7 KiB | 0.7% |
| `.data` | 178.8 KiB | 0.1% |
| `.got` | 128.2 KiB | 0.1% |
| `.bss` | 31.8 KiB | 0.0% |
| `.dynsym` | 7.8 KiB | 0.0% |
| `.dynstr` | 4.9 KiB | 0.0% |
| `.tdata` | 2.5 KiB | 0.0% |
| `.rela.plt` | 1.9 KiB | 0.0% |
| `.relro_padding` | 1.6 KiB | 0.0% |
| `.plt` | 1.2 KiB | 0.0% |

## History

[![Size per version](size-history.svg)](size-history.svg)

One column per version (a check tag `X.Y.Z-rc.N` or a release), stacked by group; the numbers are in `size-history.tsv`. A version is measured when its tag is made, so the report of a tag is in the tag's own commit.

<details>
<summary>Numbers per version</summary>

| Version | Date | Total | Shale | Rust std | UI | GPU | Text and fonts | PDF | Citations and Unicode data | SQLite | TLS and crypto | D-Bus | Syntax highlighting | Images, audio and regex | Embedded files | Strings and unwind data | Other |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 0.9.0-rc.1 | 2026-11-28 | 131.69 MiB | 14.20 MiB | 6.82 MiB | 8.28 MiB | 4.10 MiB | 5.35 MiB | 6.31 MiB | 7.68 MiB | 1.85 MiB | 3.06 MiB | 1.63 MiB | 2.21 MiB | 3.74 MiB | 31.00 MiB | 11.47 MiB | 23.98 MiB |
| 0.8.0-rc.5 | 2026-11-25 | 75.27 MiB | 10.16 MiB | 5.44 MiB | 8.09 MiB | 4.10 MiB | 4.06 MiB | 3.38 MiB | 5.19 MiB | 1.86 MiB | 1.21 MiB | 1.23 MiB | 1.15 MiB | 3.49 MiB | 13.17 MiB | 7.08 MiB | 5.66 MiB |

</details>

## How it is made and what to keep in mind

`scripts/size-report.sh` builds `cargo rustc --profile size-report --locked --bin shale -- -C link-arg=-Wl,-Map=…` and `examples/size_report.rs` reads the map of the linker (lld). `scripts/make-tag.sh` and `scripts/make-release.sh` run it for every tag (not for every landing), before the version commit.

- **Only what is loaded counts**: the sections that are in memory when the program runs (`.text`, `.rodata`, `.eh_frame`, …). The symbol table, the string table and debug sections take room in the file only, and are left out.
- **Linux only, no LTO.** The size of macOS and Windows builds is not measured. With fat LTO all crates become one object and nothing can be told apart, so this is the build without it, with the symbols; the shipped binary is smaller. The shares are what to look at, not the sizes.
- **Generic code is moved to the crate it comes from.** The objects of `shale` hold 54.93 MiB of the loaded bytes, 9.73 MiB of which are code of other crates that was monomorphised for Shale's types (`Vec<shale::X>::push`, `drop_glue`): a section is named after its symbol, and the crate of the symbol's path gets it. Where a symbol does not tell (an impl on a type of Shale), the code stays with `shale`.
- **Embedded files** are the user guide (`docs/userguide`, bundled by `build.rs`) and the targets of `include_bytes!`: a `.rodata` section of `shale` that has exactly the size of such a file (from 1.0 KiB on). A file that is embedded twice is counted twice.
- **Strings**: most string literals of Rust sit in sections of their own and belong to their crate. `[merged strings]` are what the linker merged (strings of C code, constants).
- **Unwind data** (`.eh_frame`, `.eh_frame_hdr`, `.gcc_except_table`) is one slice, not split by crate.
- The padding that the linker adds between sections for their alignment is `[alignment padding]`.
