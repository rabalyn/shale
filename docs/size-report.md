# Binary size report

What occupies the Linux x86-64 release binary of Shale **0.9.0** (2026-12-08): **214.86 MiB** loaded (`225 293 003` bytes). This is the build of the profile `size-report`, which keeps the symbols and has no LTO, so that every byte can be attributed to a crate (see [how it is made](#how-it-is-made-and-what-to-keep-in-mind)). The file is 282.08 MiB, 214.83 MiB stripped. The program that is shipped (profile `dist`: fat LTO, stripped) is **181.31 MB (172.92 MiB)** unpacked and 95.73 MB (91.30 MiB) gzip-compressed: 81.31 MB above the goal of 100.00 MB (see [the shipped program](#the-shipped-program)).

[![Size by group of crates](size-pie.svg)](size-pie.svg)

The picture opens the SVG file, where hovering a slice shows its size.

## By group

| Group | Size | Share |
|---|---:|---:|
| Other | 77.35 MiB | 36.0% |
| Embedded files | 36.94 MiB | 17.2% |
| Strings and unwind data | 22.05 MiB | 10.3% |
| Shale | 19.98 MiB | 9.3% |
| Rust std | 13.62 MiB | 6.3% |
| UI | 8.40 MiB | 3.9% |
| Citations and Unicode data | 7.69 MiB | 3.6% |
| PDF | 6.33 MiB | 2.9% |
| Text and fonts | 5.41 MiB | 2.5% |
| GPU | 4.10 MiB | 1.9% |
| Images, audio and regex | 3.82 MiB | 1.8% |
| TLS and crypto | 3.29 MiB | 1.5% |
| Syntax highlighting | 2.21 MiB | 1.0% |
| SQLite | 1.87 MiB | 0.9% |
| D-Bus | 1.81 MiB | 0.8% |

## The 25 biggest crates

Names in brackets are no crates: what the linker makes (`[linker tables]`, `[merged strings]`), the unwind tables, files that are embedded, padding to the alignment of a section.

| Crate | Size | Share | Group |
|---|---:|---:|---|
| `[embedded files]` | 36.94 MiB | 17.2% | Embedded files |
| `[unwind data]` | 21.07 MiB | 9.8% | Strings and unwind data |
| `shale` | 19.98 MiB | 9.3% | Shale |
| `matrix_sdk` | 13.61 MiB | 6.3% | Other |
| `core` | 7.76 MiB | 3.6% | Rust std |
| `[linker tables]` | 6.84 MiB | 3.2% | Other |
| `typst_library` | 6.51 MiB | 3.0% | Other |
| `matrix_sdk_crypto` | 5.80 MiB | 2.7% | Other |
| `matrix_sdk_ui` | 5.67 MiB | 2.6% | Other |
| `matrix_sdk_sqlite` | 5.55 MiB | 2.6% | Other |
| `hayagriva` | 3.96 MiB | 1.8% | Citations and Unicode data |
| `matrix_sdk_base` | 3.31 MiB | 1.5% | Other |
| `serde_json` | 2.98 MiB | 1.4% | Other |
| `alloc` | 2.86 MiB | 1.3% | Rust std |
| `matrix_sdk_common` | 2.44 MiB | 1.1% | Other |
| `aws_lc_sys` | 2.35 MiB | 1.1% | TLS and crypto |
| `mermaid_rs_renderer` | 2.26 MiB | 1.1% | Other |
| `std` | 2.22 MiB | 1.0% | Rust std |
| `egui` | 2.12 MiB | 1.0% | UI |
| `ruma_events` | 1.95 MiB | 0.9% | Other |
| `two_face` | 1.83 MiB | 0.9% | Syntax highlighting |
| `libsqlite3_sys` | 1.81 MiB | 0.8% | SQLite |
| `skrifa` | 1.72 MiB | 0.8% | Text and fonts |
| `naga` | 1.61 MiB | 0.7% | GPU |
| `hayro_interpret` | 1.56 MiB | 0.7% | PDF |

## By section of the file

| Section | Size | Share |
|---|---:|---:|
| `.text` | 125.00 MiB | 58.2% |
| `.rodata` | 56.61 MiB | 26.3% |
| `.eh_frame` | 12.03 MiB | 5.6% |
| `.gcc_except_table` | 7.46 MiB | 3.5% |
| `.rela.dyn` | 6.64 MiB | 3.1% |
| `.data.rel.ro` | 5.08 MiB | 2.4% |
| `.eh_frame_hdr` | 1.59 MiB | 0.7% |
| `.data` | 227.8 KiB | 0.1% |
| `.got` | 179.5 KiB | 0.1% |
| `.bss` | 32.1 KiB | 0.0% |
| `.dynsym` | 8.2 KiB | 0.0% |
| `.dynstr` | 5.2 KiB | 0.0% |
| `.tdata` | 2.6 KiB | 0.0% |
| `.rela.plt` | 1.9 KiB | 0.0% |
| `.plt` | 1.2 KiB | 0.0% |

## The shipped program

What people download is the profile `dist` (fat LTO, one codegen unit, stripped), built as `.github/workflows/build.yml` does. The goal is a Linux x86-64 program of less than 100 MB (100 000 000 bytes) unpacked. The report only informs; it stops no tag.

| | Bytes | MB | MiB |
|---|---:|---:|---:|
| Unpacked (`target/dist/shale`) | 181 314 832 | 181.31 MB | 172.92 MiB |
| Compressed (gzip, estimate) | 95 729 871 | 95.73 MB | 91.30 MiB |
| Goal | 100 000 000 | 100.00 MB | 95.37 MiB |

Verdict: **81.31 MB above the goal of 100.00 MB**. The compressed size is the deflate stream of miniz_oxide at level 9 plus the 18 bytes of the gzip framing, so it can differ from `gzip -9` by a fraction of a percent.

## History

[![Size per version](size-history.svg)](size-history.svg)

One column per version (a check tag `X.Y.Z-rc.N` or a release), stacked by group (the chart is of the `size-report` build; `Shipped` and `Shipped, compressed` are the `dist` program, – where it was not measured); the numbers are in `size-history.tsv`. A version is measured when its tag is made, so the report of a tag is in the tag's own commit.

<details>
<summary>Numbers per version</summary>

| Version | Date | Total | Shipped | Shipped, compressed | Shale | Rust std | UI | GPU | Text and fonts | PDF | Citations and Unicode data | SQLite | TLS and crypto | D-Bus | Syntax highlighting | Images, audio and regex | Embedded files | Strings and unwind data | Other |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 0.9.0 | 2026-12-08 | 214.86 MiB | 172.92 MiB | 91.30 MiB | 19.98 MiB | 13.62 MiB | 8.40 MiB | 4.10 MiB | 5.41 MiB | 6.33 MiB | 7.69 MiB | 1.87 MiB | 3.29 MiB | 1.81 MiB | 2.21 MiB | 3.82 MiB | 36.94 MiB | 22.05 MiB | 77.35 MiB |
| 0.9.0-rc.1 | 2026-11-28 | 131.69 MiB | – | – | 14.20 MiB | 6.82 MiB | 8.28 MiB | 4.10 MiB | 5.35 MiB | 6.31 MiB | 7.68 MiB | 1.85 MiB | 3.06 MiB | 1.63 MiB | 2.21 MiB | 3.74 MiB | 31.00 MiB | 11.47 MiB | 23.98 MiB |
| 0.8.0-rc.5 | 2026-11-25 | 75.27 MiB | – | – | 10.16 MiB | 5.44 MiB | 8.09 MiB | 4.10 MiB | 4.06 MiB | 3.38 MiB | 5.19 MiB | 1.86 MiB | 1.21 MiB | 1.23 MiB | 1.15 MiB | 3.49 MiB | 13.17 MiB | 7.08 MiB | 5.66 MiB |

</details>

## How it is made and what to keep in mind

`scripts/size-report.sh` builds `cargo rustc --profile size-report --locked --bin shale -- -C link-arg=-Wl,-Map=…` and `examples/size_report.rs` reads the map of the linker (lld). `scripts/make-tag.sh` and `scripts/make-release.sh` run it for every tag (not for every landing), before the version commit.

- **Only what is loaded counts**: the sections that are in memory when the program runs (`.text`, `.rodata`, `.eh_frame`, …). The symbol table, the string table and debug sections take room in the file only, and are left out.
- **Linux only, no LTO.** The size of macOS and Windows builds is not measured. With fat LTO all crates become one object and nothing can be told apart, so this is the build without it, with the symbols; the shipped binary is smaller. The shares are what to look at, not the sizes.
- **Generic code is moved to the crate it comes from.** The objects of `shale` hold 84.79 MiB of the loaded bytes, 27.87 MiB of which are code of other crates that was monomorphised for Shale's types (`Vec<shale::X>::push`, `drop_glue`): a section is named after its symbol, and the crate of the symbol's path gets it. Where a symbol does not tell (an impl on a type of Shale), the code stays with `shale`.
- **Embedded files** are the user guide (`docs/userguide`, bundled by `build.rs`) and the targets of `include_bytes!`: a `.rodata` section of `shale` that has exactly the size of such a file (from 1.0 KiB on). A file that is embedded twice is counted twice.
- **Strings**: most string literals of Rust sit in sections of their own and belong to their crate. `[merged strings]` are what the linker merged (strings of C code, constants).
- **Unwind data** (`.eh_frame`, `.eh_frame_hdr`, `.gcc_except_table`) is one slice, not split by crate.
- The padding that the linker adds between sections for their alignment is `[alignment padding]`.
