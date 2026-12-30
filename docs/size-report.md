# Binary size report

What occupies the Linux x86-64 release binary of Shale **0.10.0-rc.1** (2026-12-30): **125.89 MiB** loaded (`132 005 006` bytes). This is the build of the profile `size-report`, which keeps the symbols and has no LTO, so that every byte can be attributed to a crate (see [how it is made](#how-it-is-made-and-what-to-keep-in-mind)). The file is 161.86 MiB, 125.87 MiB stripped. The program that is shipped (profile `dist`: fat LTO, stripped) is **117.78 MB (112.32 MiB)** unpacked and 59.75 MB (56.98 MiB) gzip-compressed: 17.78 MB above the goal of 100.00 MB (see [the shipped programs](#the-shipped-programs)).

## The shipped programs

What people download is the profile `dist` (fat LTO, one codegen unit, stripped), built as `.github/workflows/build.yml` does (`cargo build --profile dist --locked`: `shale`, and next to it the helper programs of the add-ons, `shale-source-<id>`, EXT-106). The goal is a Linux x86-64 program of less than 100 MB (100 000 000 bytes) unpacked; #1118 states it for `shale` alone, so the verdict is about `shale`. The report only informs; it stops no tag.

| | Bytes | MB | MiB |
|---|---:|---:|---:|
| Unpacked (`target/dist/shale`) | 117 780 608 | 117.78 MB | 112.32 MiB |
| Compressed (gzip, estimate) | 59 747 539 | 59.75 MB | 56.98 MiB |
| Goal | 100 000 000 | 100.00 MB | 95.37 MiB |

Verdict: **17.78 MB above the goal of 100.00 MB**. The compressed size is the deflate stream of miniz_oxide at level 9 plus the 18 bytes of the gzip framing, so it can differ from `gzip -9` by a fraction of a percent.

| Program | Unpacked | Compressed (gzip, estimate) |
|---|---:|---:|
| `shale` | 117.78 MB (112.32 MiB) | 59.75 MB (56.98 MiB) |
| `shale-source-caldav` | 0.98 MB (959.1 KiB) | 0.49 MB (481.0 KiB) |
| `shale-source-dokuwiki` | 2.73 MB (2.60 MiB) | 1.16 MB (1.11 MiB) |
| `shale-source-drawio` | 1.51 MB (1.44 MiB) | 0.74 MB (721.0 KiB) |
| `shale-source-forge` | 2.21 MB (2.11 MiB) | 1.03 MB (1009.5 KiB) |
| `shale-source-immich` | 1.25 MB (1.19 MiB) | 0.59 MB (574.1 KiB) |
| `shale-source-latex` | 1.28 MB (1.22 MiB) | 0.62 MB (602.1 KiB) |
| `shale-source-matrix` | 56.65 MB (54.02 MiB) | 23.55 MB (22.46 MiB) |
| `shale-source-netbox` | 1.42 MB (1.35 MiB) | 0.66 MB (649.0 KiB) |
| `shale-source-typst` | 37.42 MB (35.69 MiB) | 16.40 MB (15.64 MiB) |
| `shale-source-xwiki` | 1.80 MB (1.72 MiB) | 0.84 MB (824.5 KiB) |
| `shale-source-zammad` | 1.58 MB (1.50 MiB) | 0.75 MB (728.4 KiB) |
| **all together** | **226.60 MB (216.10 MiB)** | 106.58 MB (101.64 MiB) |

All programs together are 226.60 MB: 126.60 MB above the 100 MB of the goal. The goal is about `shale` alone, so this is a plain number and no verdict; it shows what the split into helper programs costs as more add-ons move out.

[![Size by group of crates](size-pie.svg)](size-pie.svg)

The picture opens the SVG file, where hovering a slice shows its size.

## By group

| Group | Size | Share |
|---|---:|---:|
| Shale | 30.14 MiB | 23.9% |
| Embedded files | 17.22 MiB | 13.7% |
| Rust std | 14.23 MiB | 11.3% |
| Other | 14.20 MiB | 11.3% |
| Strings and unwind data | 12.53 MiB | 10.0% |
| UI | 9.68 MiB | 7.7% |
| Text and fonts | 4.94 MiB | 3.9% |
| GPU | 4.10 MiB | 3.3% |
| Images, audio and regex | 3.98 MiB | 3.2% |
| Citations and Unicode data | 3.67 MiB | 2.9% |
| PDF | 3.52 MiB | 2.8% |
| TLS and crypto | 3.05 MiB | 2.4% |
| SQLite | 1.84 MiB | 1.5% |
| D-Bus | 1.63 MiB | 1.3% |
| Syntax highlighting | 1.16 MiB | 0.9% |

## Heavy dependencies

What a dependency costs as a whole, not crate by crate: Matrix, for one, is spread over `matrix_sdk`, `matrix_sdk_crypto`, `ruma_events` and many more. There is a row per direct dependency of `shale` and per cargo feature of `shale` that switches optional dependencies on (both read from `cargo metadata`, so a new dependency or feature shows up by itself), sorted by what would go away:

- **Own** is the bytes of the crate itself in the map.
- **Only with it** is its own size plus that of every crate that is in the build only because of it, that is, not reachable from `shale` any more when it is removed (for a feature: when all its optional dependencies are removed). It is what moving it out would save at least; a crate that another dependency needs too stays, and its bytes are not in this number.
- **Crates that go** is how many that are, and the biggest of them are named.

A dependency that belongs to a feature is marked in **Part of**: it is counted in the row of the feature too, so do not add the two. The sizes are those of the build without LTO: the unwind data and the merged strings are not split by crate, so the real saving is different. Generic code of a dependency that was monomorphised for Shale is counted as the first rule of [how it is made](#how-it-is-made-and-what-to-keep-in-mind) says. Rows from 0.5 MiB up are shown.

| Dependency | Part of | Own | Only with it | Crates that go | The biggest of them |
|---|---|---:|---:|---:|---|
| `eframe` | – | 749.7 KiB | 12.39 MiB | 56 | `egui` 3.38 MiB, `naga` 1.61 MiB, `wgpu_core` 1.40 MiB |
| `mermaid-rs-renderer` | – | 2.26 MiB | 2.31 MiB | 4 | `mermaid_rs_renderer` 2.26 MiB, `json5` 46.8 KiB, `anyhow` 3.7 KiB |
| `symphonia` | – | 19.6 KiB | 1.18 MiB | 16 | `symphonia_format_isomp4` 204.6 KiB, `symphonia_metadata` 199.2 KiB, `symphonia_format_ogg` 115.1 KiB |
| `hayro` | – | 0 B | 942.1 KiB | 2 | `hayro_font` 936.4 KiB, `ab_glyph_rasterizer` 5.7 KiB |

58 more dependencies and features take less than 512.0 KiB with them and are left out.

### In the build in several versions

The map names a crate by its library, so the versions of a crate share one number. A crate like that goes away only when all its versions do. From 100.0 KiB up:

| Crate | Versions | Bytes together |
|---|---|---:|
| `skrifa` | 0.49.0, 0.50.0, 0.42.1, 0.44.0 | 1.33 MiB |
| `vello_cpu` | 0.4.0, 0.0.8, 0.2.0 | 1.01 MiB |
| `hashbrown` | 0.15.5, 0.16.1, 0.17.1 | 971.2 KiB |
| `two_face` | 0.4.5, 0.5.2+bat-0.26.1 | 960.7 KiB |
| `toml` | 0.8.23, 1.2.1+spec-1.1.0 | 727.7 KiB |
| `read_fonts` | 0.46.0, 0.47.0, 0.39.2, 0.41.0 | 723.7 KiB |
| `hayro_syntax` | 0.10.0, 0.7.2 | 470.1 KiB |
| `hayro_interpret` | 0.10.0, 0.7.0 | 467.4 KiB |
| `tiny_skia` | 0.11.4, 0.12.0 | 393.2 KiB |
| `hayro_jpeg2000` | 0.6.0, 0.3.5 | 363.7 KiB |
| `vello_common` | 0.4.0, 0.0.8, 0.0.9, 0.2.0 | 332.8 KiB |
| `hayro` | 0.10.0, 0.7.1 | 303.7 KiB |
| `hayro_jbig2` | 0.5.0, 0.3.1 | 294.4 KiB |
| `glifo` | 0.5.0, 0.1.1, 0.3.0 | 183.1 KiB |
| `roxmltree` | 0.20.0, 0.21.2 | 109.9 KiB |
| `tiny_skia_path` | 0.11.4, 0.12.0 | 106.5 KiB |

## The 25 biggest crates

Names in brackets are no crates: what the linker makes (`[linker tables]`, `[merged strings]`), the unwind tables, files that are embedded, padding to the alignment of a section.

| Crate | Size | Share | Group |
|---|---:|---:|---|
| `shale` | 28.91 MiB | 23.0% | Shale |
| `[embedded files]` | 17.22 MiB | 13.7% | Embedded files |
| `[unwind data]` | 11.75 MiB | 9.3% | Strings and unwind data |
| `core` | 6.69 MiB | 5.3% | Rust std |
| `[linker tables]` | 3.79 MiB | 3.0% | Other |
| `alloc` | 3.63 MiB | 2.9% | Rust std |
| `egui` | 3.38 MiB | 2.7% | UI |
| `std` | 2.81 MiB | 2.2% | Rust std |
| `serde_json` | 2.37 MiB | 1.9% | Other |
| `aws_lc_sys` | 2.35 MiB | 1.9% | TLS and crypto |
| `mermaid_rs_renderer` | 2.26 MiB | 1.8% | Other |
| `libsqlite3_sys` | 1.81 MiB | 1.4% | SQLite |
| `naga` | 1.61 MiB | 1.3% | GPU |
| `citationberg` | 1.56 MiB | 1.2% | Citations and Unicode data |
| `wgpu_core` | 1.40 MiB | 1.1% | GPU |
| `accesskit_unix` | 1.36 MiB | 1.1% | UI |
| `skrifa` | 1.33 MiB | 1.1% | Text and fonts |
| `zbus` | 1.28 MiB | 1.0% | D-Bus |
| `epaint` | 1.18 MiB | 0.9% | UI |
| `icu_collator` | 1.14 MiB | 0.9% | Citations and Unicode data |
| `vello_cpu` | 1.01 MiB | 0.8% | Text and fonts |
| `shale_source_protocol` | 1.01 MiB | 0.8% | Shale |
| `hashbrown` | 971.2 KiB | 0.8% | Rust std |
| `two_face` | 960.7 KiB | 0.7% | Syntax highlighting |
| `hayro_font` | 936.4 KiB | 0.7% | PDF |

## By section of the file

| Section | Size | Share |
|---|---:|---:|
| `.text` | 78.27 MiB | 62.2% |
| `.rodata` | 29.05 MiB | 23.1% |
| `.eh_frame` | 6.83 MiB | 5.4% |
| `.gcc_except_table` | 4.08 MiB | 3.2% |
| `.rela.dyn` | 3.68 MiB | 2.9% |
| `.data.rel.ro` | 2.93 MiB | 2.3% |
| `.eh_frame_hdr` | 860.2 KiB | 0.7% |
| `.got` | 93.8 KiB | 0.1% |
| `.data` | 62.4 KiB | 0.0% |
| `.bss` | 24.1 KiB | 0.0% |
| `.dynsym` | 8.3 KiB | 0.0% |
| `.dynstr` | 5.2 KiB | 0.0% |
| `.tdata` | 3.0 KiB | 0.0% |
| `.rela.plt` | 1.9 KiB | 0.0% |
| `.plt` | 1.2 KiB | 0.0% |
| `.tbss` | 1.2 KiB | 0.0% |
| `.relro_padding` | 1.2 KiB | 0.0% |

## The helper program `shale-source-caldav`

The build of the profile `size-report` of this helper is **1.16 MiB** loaded (`1 214 627` bytes). Its own code is shown as `shale_source_caldav` (the objects of its binary and generic code of other crates that was monomorphised for it). Crates from 100.0 KiB up:

| Group | Size | Share |
|---|---:|---:|
| Own code (`shale_source_caldav` and the crates of Shale) | 466.3 KiB | 39.3% |
| Rust std | 303.7 KiB | 25.6% |
| Other | 202.2 KiB | 17.0% |
| Strings and unwind data | 201.9 KiB | 17.0% |
| TLS and crypto | 12.0 KiB | 1.0% |

| Crate | Size | Share | Group |
|---|---:|---:|---|
| `shale_addon_caldav` | 277.0 KiB | 23.3% | Own code (`shale_source_caldav` and the crates of Shale) |
| `[unwind data]` | 188.0 KiB | 15.9% | Strings and unwind data |
| `std` | 186.8 KiB | 15.8% | Rust std |

### Heavy dependencies

No dependency would take this much with it.

8 more dependencies and features take less than 100.0 KiB with them and are left out.

## The helper program `shale-source-dokuwiki`

The build of the profile `size-report` of this helper is **2.97 MiB** loaded (`3 115 931` bytes). Its own code is shown as `shale_source_dokuwiki` (the objects of its binary and generic code of other crates that was monomorphised for it). Crates from 100.0 KiB up:

| Group | Size | Share |
|---|---:|---:|
| Images, audio and regex | 1.21 MiB | 40.7% |
| Own code (`shale_source_dokuwiki` and the crates of Shale) | 531.5 KiB | 17.5% |
| Other | 412.1 KiB | 13.5% |
| Rust std | 381.1 KiB | 12.5% |
| Strings and unwind data | 365.6 KiB | 12.0% |
| Citations and Unicode data | 101.3 KiB | 3.3% |
| TLS and crypto | 12.0 KiB | 0.4% |

| Crate | Size | Share | Group |
|---|---:|---:|---|
| `regex_syntax` | 653.6 KiB | 21.5% | Images, audio and regex |
| `regex_automata` | 388.2 KiB | 12.8% | Images, audio and regex |
| `shale_addon_dokuwiki` | 373.2 KiB | 12.3% | Own code (`shale_source_dokuwiki` and the crates of Shale) |
| `[unwind data]` | 324.3 KiB | 10.7% | Strings and unwind data |
| `[linker tables]` | 301.2 KiB | 9.9% | Other |
| `std` | 225.8 KiB | 7.4% | Rust std |
| `aho_corasick` | 191.2 KiB | 6.3% | Images, audio and regex |
| `unicode_normalization` | 101.3 KiB | 3.3% | Citations and Unicode data |

### Heavy dependencies

| Dependency | Part of | Own | Only with it | Crates that go | The biggest of them |
|---|---|---:|---:|---:|---|
| `regex` | – | 6.2 KiB | 1.21 MiB | 4 | `regex_syntax` 653.6 KiB, `regex_automata` 388.2 KiB, `aho_corasick` 191.2 KiB |

7 more dependencies and features take less than 100.0 KiB with them and are left out.

## The helper program `shale-source-drawio`

The build of the profile `size-report` of this helper is **1.71 MiB** loaded (`1 788 196` bytes). Its own code is shown as `shale_source_drawio` (the objects of its binary and generic code of other crates that was monomorphised for it). Crates from 100.0 KiB up:

| Group | Size | Share |
|---|---:|---:|
| Own code (`shale_source_drawio` and the crates of Shale) | 837.9 KiB | 48.0% |
| Rust std | 418.1 KiB | 23.9% |
| Strings and unwind data | 263.4 KiB | 15.1% |
| Other | 226.9 KiB | 13.0% |

| Crate | Size | Share | Group |
|---|---:|---:|---|
| `shale_addon_drawio` | 653.6 KiB | 37.4% | Own code (`shale_source_drawio` and the crates of Shale) |
| `[unwind data]` | 242.9 KiB | 13.9% | Strings and unwind data |
| `std` | 225.3 KiB | 12.9% | Rust std |

### Heavy dependencies

No dependency would take this much with it.

7 more dependencies and features take less than 100.0 KiB with them and are left out.

## The helper program `shale-source-forge`

The build of the profile `size-report` of this helper is **2.30 MiB** loaded (`2 410 680` bytes). Its own code is shown as `shale_source_forge` (the objects of its binary and generic code of other crates that was monomorphised for it). Crates from 100.0 KiB up:

| Group | Size | Share |
|---|---:|---:|
| Own code (`shale_source_forge` and the crates of Shale) | 1.30 MiB | 56.6% |
| Rust std | 346.0 KiB | 14.7% |
| Strings and unwind data | 345.1 KiB | 14.7% |
| Other | 201.6 KiB | 8.6% |
| Citations and Unicode data | 116.4 KiB | 4.9% |
| TLS and crypto | 12.0 KiB | 0.5% |

| Crate | Size | Share | Group |
|---|---:|---:|---|
| `shale_addon_forge` | 1.12 MiB | 48.6% | Own code (`shale_source_forge` and the crates of Shale) |
| `[unwind data]` | 323.1 KiB | 13.7% | Strings and unwind data |
| `std` | 213.2 KiB | 9.1% | Rust std |
| `shale_source_protocol` | 119.4 KiB | 5.1% | Own code (`shale_source_forge` and the crates of Shale) |
| `unicode_normalization` | 116.4 KiB | 4.9% | Citations and Unicode data |

### Heavy dependencies

No dependency would take this much with it.

5 more dependencies and features take less than 100.0 KiB with them and are left out.

## The helper program `shale-source-immich`

The build of the profile `size-report` of this helper is **1.31 MiB** loaded (`1 378 546` bytes). Its own code is shown as `shale_source_immich` (the objects of its binary and generic code of other crates that was monomorphised for it). Crates from 100.0 KiB up:

| Group | Size | Share |
|---|---:|---:|
| Own code (`shale_source_immich` and the crates of Shale) | 504.5 KiB | 37.5% |
| Rust std | 345.5 KiB | 25.7% |
| Strings and unwind data | 208.8 KiB | 15.5% |
| Other | 171.0 KiB | 12.7% |
| Citations and Unicode data | 116.4 KiB | 8.6% |

| Crate | Size | Share | Group |
|---|---:|---:|---|
| `shale_addon_immich` | 350.0 KiB | 26.0% | Own code (`shale_source_immich` and the crates of Shale) |
| `std` | 213.7 KiB | 15.9% | Rust std |
| `[unwind data]` | 195.3 KiB | 14.5% | Strings and unwind data |
| `unicode_normalization` | 116.4 KiB | 8.6% | Citations and Unicode data |

### Heavy dependencies

No dependency would take this much with it.

5 more dependencies and features take less than 100.0 KiB with them and are left out.

## The helper program `shale-source-latex`

The build of the profile `size-report` of this helper is **1.45 MiB** loaded (`1 517 912` bytes). Its own code is shown as `shale_source_latex` (the objects of its binary and generic code of other crates that was monomorphised for it). Crates from 100.0 KiB up:

| Group | Size | Share |
|---|---:|---:|
| Own code (`shale_source_latex` and the crates of Shale) | 638.2 KiB | 43.1% |
| Rust std | 417.5 KiB | 28.2% |
| Strings and unwind data | 249.2 KiB | 16.8% |
| Other | 177.5 KiB | 12.0% |

| Crate | Size | Share | Group |
|---|---:|---:|---|
| `shale_addon_latex` | 449.2 KiB | 30.3% | Own code (`shale_source_latex` and the crates of Shale) |
| `std` | 265.8 KiB | 17.9% | Rust std |
| `[unwind data]` | 230.3 KiB | 15.5% | Strings and unwind data |

### Heavy dependencies

No dependency would take this much with it.

8 more dependencies and features take less than 100.0 KiB with them and are left out.

## The helper program `shale-source-matrix`

The build of the profile `size-report` of this helper is **74.72 MiB** loaded (`78 347 973` bytes). Its own code is shown as `shale_source_matrix` (the objects of its binary and generic code of other crates that was monomorphised for it). Crates from 100.0 KiB up:

| Group | Size | Share |
|---|---:|---:|
| Matrix | 33.24 MiB | 44.5% |
| Own code (`shale_source_matrix` and the crates of Shale) | 18.79 MiB | 25.1% |
| Strings and unwind data | 10.75 MiB | 14.4% |
| Other | 5.62 MiB | 7.5% |
| TLS and crypto | 3.08 MiB | 4.1% |
| SQLite | 1.83 MiB | 2.5% |
| Images, audio and regex | 866.9 KiB | 1.1% |
| Rust std | 461.6 KiB | 0.6% |
| Citations and Unicode data | 109.1 KiB | 0.1% |
| D-Bus | 3.1 KiB | 0.0% |
| PDF | 1.2 KiB | 0.0% |

| Crate | Size | Share | Group |
|---|---:|---:|---|
| `shale_addon_matrix` | 18.49 MiB | 24.7% | Own code (`shale_source_matrix` and the crates of Shale) |
| `matrix_sdk` | 10.80 MiB | 14.5% | Matrix |
| `[unwind data]` | 10.48 MiB | 14.0% | Strings and unwind data |
| `matrix_sdk_sqlite` | 5.38 MiB | 7.2% | Matrix |
| `matrix_sdk_ui` | 4.70 MiB | 6.3% | Matrix |
| `matrix_sdk_crypto` | 4.52 MiB | 6.1% | Matrix |
| `matrix_sdk_base` | 2.86 MiB | 3.8% | Matrix |
| `aws_lc_sys` | 2.35 MiB | 3.1% | TLS and crypto |
| `matrix_sdk_common` | 2.35 MiB | 3.1% | Matrix |
| `[linker tables]` | 2.05 MiB | 2.7% | Other |
| `libsqlite3_sys` | 1.81 MiB | 2.4% | SQLite |
| `ruma_events` | 1.01 MiB | 1.4% | Matrix |
| `[alignment padding]` | 761.4 KiB | 1.0% | Other |
| `reqwest` | 752.1 KiB | 1.0% | Other |
| `ruma_client_api` | 675.1 KiB | 0.9% | Matrix |
| `rustls` | 552.4 KiB | 0.7% | TLS and crypto |
| `regex_automata` | 388.4 KiB | 0.5% | Images, audio and regex |
| `web_atoms` | 319.9 KiB | 0.4% | Other |
| `h2` | 304.8 KiB | 0.4% | Other |
| `ruma_common` | 304.1 KiB | 0.4% | Matrix |
| `regex_syntax` | 279.4 KiB | 0.4% | Images, audio and regex |
| `ruma_html` | 276.8 KiB | 0.4% | Matrix |
| `[merged strings]` | 270.0 KiB | 0.4% | Strings and unwind data |
| `std` | 256.0 KiB | 0.3% | Rust std |
| `shale_source_protocol` | 222.6 KiB | 0.3% | Own code (`shale_source_matrix` and the crates of Shale) |
| `vodozemac` | 214.3 KiB | 0.3% | Matrix |
| `aho_corasick` | 191.2 KiB | 0.2% | Images, audio and regex |
| `matrix_sdk_store_encryption` | 179.3 KiB | 0.2% | Matrix |
| `decancer` | 175.3 KiB | 0.2% | Other |
| `idna` | 152.0 KiB | 0.2% | Other |
| `serde_json` | 116.1 KiB | 0.2% | Other |
| `tokio` | 115.9 KiB | 0.2% | Other |
| `jiff` | 115.4 KiB | 0.2% | Other |
| `hyper` | 106.0 KiB | 0.1% | Other |
| `core` | 105.1 KiB | 0.1% | Rust std |
| `curve25519_dalek` | 104.7 KiB | 0.1% | Other |
| `unicode_normalization` | 101.3 KiB | 0.1% | Citations and Unicode data |

### Heavy dependencies

| Dependency | Part of | Own | Only with it | Crates that go | The biggest of them |
|---|---|---:|---:|---:|---|
| `matrix-sdk-ui` | – | 4.70 MiB | 4.70 MiB | 8 | `matrix_sdk_ui` 4.70 MiB, `async_cell` 697 B |

13 more dependencies and features take less than 100.0 KiB with them and are left out.

## The helper program `shale-source-netbox`

The build of the profile `size-report` of this helper is **1.47 MiB** loaded (`1 546 466` bytes). Its own code is shown as `shale_source_netbox` (the objects of its binary and generic code of other crates that was monomorphised for it). Crates from 100.0 KiB up:

| Group | Size | Share |
|---|---:|---:|
| Own code (`shale_source_netbox` and the crates of Shale) | 651.7 KiB | 43.2% |
| Rust std | 349.3 KiB | 23.1% |
| Strings and unwind data | 225.0 KiB | 14.9% |
| Other | 167.9 KiB | 11.1% |
| Citations and Unicode data | 116.4 KiB | 7.7% |

| Crate | Size | Share | Group |
|---|---:|---:|---|
| `shale_addon_netbox` | 502.9 KiB | 33.3% | Own code (`shale_source_netbox` and the crates of Shale) |
| `std` | 213.7 KiB | 14.2% | Rust std |
| `[unwind data]` | 210.5 KiB | 13.9% | Strings and unwind data |
| `unicode_normalization` | 116.4 KiB | 7.7% | Citations and Unicode data |

### Heavy dependencies

No dependency would take this much with it.

5 more dependencies and features take less than 100.0 KiB with them and are left out.

## The helper program `shale-source-typst`

The build of the profile `size-report` of this helper is **40.44 MiB** loaded (`42 407 317` bytes). Its own code is shown as `shale_source_typst` (the objects of its binary and generic code of other crates that was monomorphised for it). Crates from 100.0 KiB up:

| Group | Size | Share |
|---|---:|---:|
| Typst | 13.16 MiB | 32.5% |
| Citations and Unicode data | 6.93 MiB | 17.1% |
| Other | 5.48 MiB | 13.5% |
| Strings and unwind data | 4.12 MiB | 10.2% |
| PDF | 3.09 MiB | 7.6% |
| Own code (`shale_source_typst` and the crates of Shale) | 2.60 MiB | 6.4% |
| Images, audio and regex | 1.72 MiB | 4.3% |
| Text and fonts | 1.47 MiB | 3.6% |
| Syntax highlighting | 1.44 MiB | 3.6% |
| Rust std | 437.0 KiB | 1.1% |

| Crate | Size | Share | Group |
|---|---:|---:|---|
| `typst_library` | 6.48 MiB | 16.0% | Typst |
| `[unwind data]` | 3.82 MiB | 9.5% | Strings and unwind data |
| `hayagriva` | 3.79 MiB | 9.4% | Citations and Unicode data |
| `shale_addon_typst` | 2.45 MiB | 6.1% | Own code (`shale_source_typst` and the crates of Shale) |
| `[linker tables]` | 2.20 MiB | 5.4% | Other |
| `typst_layout` | 1.28 MiB | 3.2% | Typst |
| `icu_collator` | 1.14 MiB | 2.8% | Citations and Unicode data |
| `wasmi` | 1.13 MiB | 2.8% | Typst |
| `hypher` | 1.12 MiB | 2.8% | Typst |
| `hayro_interpret` | 1.07 MiB | 2.7% | PDF |
| `citationberg` | 1.06 MiB | 2.6% | Citations and Unicode data |
| `two_face` | 920.0 KiB | 2.2% | Syntax highlighting |
| `krilla` | 907.9 KiB | 2.2% | Typst |
| `regex_syntax` | 655.3 KiB | 1.6% | Images, audio and regex |
| `skrifa` | 617.0 KiB | 1.5% | Text and fonts |
| `typst_eval` | 546.2 KiB | 1.3% | Typst |
| `usvg` | 544.6 KiB | 1.3% | Other |
| `regex_automata` | 519.8 KiB | 1.3% | Images, audio and regex |
| `typst_pdf` | 435.6 KiB | 1.1% | Typst |
| `hayro_syntax` | 433.5 KiB | 1.0% | PDF |
| `rustybuzz` | 425.5 KiB | 1.0% | Text and fonts |
| `typst_html` | 391.3 KiB | 0.9% | Typst |
| `moxcms` | 357.4 KiB | 0.9% | PDF |
| `icu_segmenter` | 352.9 KiB | 0.9% | Citations and Unicode data |
| `wasmparser` | 327.3 KiB | 0.8% | Other |
| `resvg` | 325.1 KiB | 0.8% | Other |
| `[alignment padding]` | 325.0 KiB | 0.8% | Other |
| `typst_svg` | 320.0 KiB | 0.8% | Typst |
| `hayro_svg` | 313.5 KiB | 0.8% | PDF |
| `[merged strings]` | 307.7 KiB | 0.7% | Strings and unwind data |
| `hayro_jbig2` | 264.9 KiB | 0.6% | PDF |
| `hayro_jpeg2000` | 262.7 KiB | 0.6% | PDF |
| `syntect` | 262.6 KiB | 0.6% | Syntax highlighting |
| `write_fonts` | 255.1 KiB | 0.6% | Other |
| `std` | 242.6 KiB | 0.6% | Rust std |
| `tiny_skia` | 221.9 KiB | 0.5% | Other |
| `typst_syntax` | 215.3 KiB | 0.5% | Typst |
| `subsetter` | 214.2 KiB | 0.5% | PDF |
| `toml_edit` | 201.5 KiB | 0.5% | Other |
| `biblatex` | 191.8 KiB | 0.5% | Citations and Unicode data |
| `aho_corasick` | 191.2 KiB | 0.5% | Images, audio and regex |
| `read_fonts` | 153.6 KiB | 0.4% | Text and fonts |
| `idna` | 152.9 KiB | 0.4% | Other |
| `serde_yaml` | 146.5 KiB | 0.4% | Citations and Unicode data |
| `yaml_rust2` | 143.3 KiB | 0.3% | Syntax highlighting |
| `ttf_parser` | 141.0 KiB | 0.3% | Text and fonts |
| `krilla_svg` | 134.7 KiB | 0.3% | Typst |
| `fancy_regex` | 133.5 KiB | 0.3% | Syntax highlighting |
| `pdf_writer` | 124.7 KiB | 0.3% | PDF |
| `pxfm` | 116.4 KiB | 0.3% | Other |
| `zlib_rs` | 116.1 KiB | 0.3% | Other |
| `unicode_normalization` | 111.6 KiB | 0.3% | Citations and Unicode data |
| `image_webp` | 107.4 KiB | 0.3% | Images, audio and regex |
| `core` | 102.4 KiB | 0.2% | Rust std |

### Heavy dependencies

| Dependency | Part of | Own | Only with it | Crates that go | The biggest of them |
|---|---|---:|---:|---:|---|
| `typst` | – | 17.9 KiB | 2.74 MiB | 24 | `hayro_interpret` 1.07 MiB, `typst_eval` 546.2 KiB, `typst_html` 391.3 KiB |
| `typst-pdf` | – | 435.6 KiB | 2.67 MiB | 12 | `krilla` 907.9 KiB, `typst_pdf` 435.6 KiB, `resvg` 325.1 KiB |

6 more dependencies and features take less than 100.0 KiB with them and are left out.

## The helper program `shale-source-xwiki`

The build of the profile `size-report` of this helper is **2.01 MiB** loaded (`2 103 615` bytes). Its own code is shown as `shale_source_xwiki` (the objects of its binary and generic code of other crates that was monomorphised for it). Crates from 100.0 KiB up:

| Group | Size | Share |
|---|---:|---:|
| Own code (`shale_source_xwiki` and the crates of Shale) | 1.14 MiB | 56.8% |
| Rust std | 335.4 KiB | 16.3% |
| Strings and unwind data | 315.6 KiB | 15.4% |
| Other | 223.8 KiB | 10.9% |
| TLS and crypto | 12.0 KiB | 0.6% |

| Crate | Size | Share | Group |
|---|---:|---:|---|
| `shale_addon_xwiki` | 939.6 KiB | 45.7% | Own code (`shale_source_xwiki` and the crates of Shale) |
| `[unwind data]` | 291.3 KiB | 14.2% | Strings and unwind data |
| `std` | 203.9 KiB | 9.9% | Rust std |
| `shale_source_protocol` | 117.4 KiB | 5.7% | Own code (`shale_source_xwiki` and the crates of Shale) |

### Heavy dependencies

No dependency would take this much with it.

8 more dependencies and features take less than 100.0 KiB with them and are left out.

## The helper program `shale-source-zammad`

The build of the profile `size-report` of this helper is **1.70 MiB** loaded (`1 779 921` bytes). Its own code is shown as `shale_source_zammad` (the objects of its binary and generic code of other crates that was monomorphised for it). Crates from 100.0 KiB up:

| Group | Size | Share |
|---|---:|---:|
| Own code (`shale_source_zammad` and the crates of Shale) | 930.8 KiB | 53.5% |
| Rust std | 336.6 KiB | 19.4% |
| Strings and unwind data | 272.5 KiB | 15.7% |
| Other | 186.2 KiB | 10.7% |
| TLS and crypto | 12.0 KiB | 0.7% |

| Crate | Size | Share | Group |
|---|---:|---:|---|
| `shale_addon_zammad` | 764.8 KiB | 44.0% | Own code (`shale_source_zammad` and the crates of Shale) |
| `[unwind data]` | 257.6 KiB | 14.8% | Strings and unwind data |
| `std` | 190.2 KiB | 10.9% | Rust std |

### Heavy dependencies

No dependency would take this much with it.

9 more dependencies and features take less than 100.0 KiB with them and are left out.

## Carried by several programs

A crate that two programs both use is linked into both (`std`, `serde_json`, `tokio`, …): that is the price of splitting `shale` into helper programs, and it grows with every add-on that moves out. From the maps of the programs (the build without LTO, which keeps more than the shipped programs do); the crates of a program's own code are left out.

147 crates are in two or more programs; **25.69 MiB** of them is there more than once (what one program holding each crate once would save). From 100.0 KiB up:

| Crate | In each program | Together | More than once |
|---|---|---:|---:|
| `std` | `shale` 2.81 MiB, `shale-source-caldav` 186.8 KiB, `shale-source-dokuwiki` 225.8 KiB, `shale-source-drawio` 225.3 KiB, `shale-source-forge` 213.2 KiB, `shale-source-immich` 213.7 KiB, `shale-source-latex` 265.8 KiB, `shale-source-matrix` 256.0 KiB, `shale-source-netbox` 213.7 KiB, `shale-source-typst` 242.6 KiB, `shale-source-xwiki` 203.9 KiB, `shale-source-zammad` 190.2 KiB | 5.19 MiB | 2.38 MiB |
| `aws_lc_sys` | `shale` 2.35 MiB, `shale-source-matrix` 2.35 MiB | 4.69 MiB | 2.35 MiB |
| `libsqlite3_sys` | `shale` 1.81 MiB, `shale-source-matrix` 1.81 MiB | 3.61 MiB | 1.81 MiB |
| `regex_syntax` | `shale` 655.2 KiB, `shale-source-dokuwiki` 653.6 KiB, `shale-source-matrix` 279.4 KiB, `shale-source-typst` 655.3 KiB | 2.19 MiB | 1.55 MiB |
| `regex_automata` | `shale` 531.0 KiB, `shale-source-dokuwiki` 388.2 KiB, `shale-source-matrix` 388.4 KiB, `shale-source-typst` 519.8 KiB | 1.78 MiB | 1.27 MiB |
| `icu_collator` | `shale` 1.14 MiB, `shale-source-typst` 1.14 MiB | 2.27 MiB | 1.14 MiB |
| `citationberg` | `shale` 1.56 MiB, `shale-source-typst` 1.06 MiB | 2.62 MiB | 1.06 MiB |
| `shale_source_protocol` | `shale` 1.01 MiB, `shale-source-caldav` 55.9 KiB, `shale-source-dokuwiki` 51.7 KiB, `shale-source-drawio` 78.8 KiB, `shale-source-forge` 119.4 KiB, `shale-source-immich` 94.8 KiB, `shale-source-latex` 80.6 KiB, `shale-source-matrix` 222.6 KiB, `shale-source-netbox` 89.1 KiB, `shale-source-typst` 53.7 KiB, `shale-source-xwiki` 117.4 KiB, `shale-source-zammad` 96.4 KiB | 2.04 MiB | 1.04 MiB |
| `two_face` | `shale` 960.7 KiB, `shale-source-typst` 920.0 KiB | 1.84 MiB | 920.0 KiB |
| `serde_json` | `shale` 2.37 MiB, `shale-source-caldav` 68.5 KiB, `shale-source-dokuwiki` 63.9 KiB, `shale-source-drawio` 63.5 KiB, `shale-source-forge` 92.0 KiB, `shale-source-immich` 86.2 KiB, `shale-source-latex` 63.7 KiB, `shale-source-matrix` 116.1 KiB, `shale-source-netbox` 73.0 KiB, `shale-source-typst` 79.6 KiB, `shale-source-xwiki` 68.2 KiB, `shale-source-zammad` 89.1 KiB | 3.22 MiB | 863.8 KiB |
| `core` | `shale` 6.69 MiB, `shale-source-caldav` 51.6 KiB, `shale-source-dokuwiki` 72.6 KiB, `shale-source-drawio` 79.4 KiB, `shale-source-forge` 65.7 KiB, `shale-source-immich` 62.0 KiB, `shale-source-latex` 66.5 KiB, `shale-source-matrix` 105.1 KiB, `shale-source-netbox` 65.8 KiB, `shale-source-typst` 102.4 KiB, `shale-source-xwiki` 62.9 KiB, `shale-source-zammad` 78.2 KiB | 7.48 MiB | 812.3 KiB |
| `unicode_normalization` | `shale` 129.9 KiB, `shale-source-dokuwiki` 101.3 KiB, `shale-source-forge` 116.4 KiB, `shale-source-immich` 116.4 KiB, `shale-source-matrix` 101.3 KiB, `shale-source-netbox` 116.4 KiB, `shale-source-typst` 111.6 KiB | 793.3 KiB | 663.5 KiB |
| `skrifa` | `shale` 1.33 MiB, `shale-source-typst` 617.0 KiB | 1.93 MiB | 617.0 KiB |
| `shale_addon_sdk` | `shale-source-caldav` 57.6 KiB, `shale-source-dokuwiki` 59.7 KiB, `shale-source-drawio` 62.1 KiB, `shale-source-forge` 64.2 KiB, `shale-source-immich` 56.3 KiB, `shale-source-latex` 55.7 KiB, `shale-source-matrix` 58.4 KiB, `shale-source-netbox` 56.3 KiB, `shale-source-typst` 55.7 KiB, `shale-source-xwiki` 58.6 KiB, `shale-source-zammad` 57.5 KiB | 642.0 KiB | 577.8 KiB |
| `aho_corasick` | `shale` 191.2 KiB, `shale-source-dokuwiki` 191.2 KiB, `shale-source-matrix` 191.2 KiB, `shale-source-typst` 191.2 KiB | 764.9 KiB | 573.7 KiB |
| `rustls` | `shale` 563.2 KiB, `shale-source-matrix` 552.4 KiB | 1.09 MiB | 552.4 KiB |
| `usvg` | `shale` 540.2 KiB, `shale-source-typst` 544.6 KiB | 1.06 MiB | 540.2 KiB |
| `hayro_interpret` | `shale` 467.4 KiB, `shale-source-typst` 1.07 MiB | 1.53 MiB | 467.4 KiB |
| `hayro_syntax` | `shale` 470.1 KiB, `shale-source-typst` 433.5 KiB | 903.6 KiB | 433.5 KiB |
| `rustybuzz` | `shale` 424.8 KiB, `shale-source-typst` 425.5 KiB | 850.3 KiB | 424.8 KiB |
| `hayagriva` | `shale` 364.3 KiB, `shale-source-typst` 3.79 MiB | 4.14 MiB | 364.3 KiB |
| `idna` | `shale` 153.2 KiB, `shale-source-matrix` 152.0 KiB, `shale-source-typst` 152.9 KiB | 458.1 KiB | 304.9 KiB |
| `rustc_demangle` | `shale` 25.2 KiB, `shale-source-caldav` 25.2 KiB, `shale-source-dokuwiki` 25.2 KiB, `shale-source-drawio` 25.2 KiB, `shale-source-forge` 25.2 KiB, `shale-source-immich` 25.2 KiB, `shale-source-latex` 25.2 KiB, `shale-source-matrix` 25.2 KiB, `shale-source-netbox` 25.2 KiB, `shale-source-typst` 25.2 KiB, `shale-source-xwiki` 25.2 KiB, `shale-source-zammad` 25.2 KiB | 302.8 KiB | 277.6 KiB |
| `hayro_jbig2` | `shale` 294.4 KiB, `shale-source-typst` 264.9 KiB | 559.3 KiB | 264.9 KiB |
| `hayro_jpeg2000` | `shale` 363.7 KiB, `shale-source-typst` 262.7 KiB | 626.4 KiB | 262.7 KiB |
| `moxcms` | `shale` 255.9 KiB, `shale-source-typst` 357.4 KiB | 613.4 KiB | 255.9 KiB |
| `shale_fsio` | `shale` 103.5 KiB, `shale-source-dokuwiki` 43.3 KiB, `shale-source-drawio` 40.5 KiB, `shale-source-latex` 49.2 KiB, `shale-source-matrix` 22.7 KiB, `shale-source-typst` 39.2 KiB, `shale-source-xwiki` 49.3 KiB | 347.8 KiB | 244.3 KiB |
| `tiny_skia` | `shale` 393.2 KiB, `shale-source-typst` 221.9 KiB | 615.1 KiB | 221.9 KiB |
| `roxmltree` | `shale` 109.9 KiB, `shale-source-caldav` 53.1 KiB, `shale-source-drawio` 51.1 KiB, `shale-source-typst` 55.6 KiB, `shale-source-xwiki` 53.1 KiB | 322.7 KiB | 212.9 KiB |
| `miniz_oxide` | `shale` 93.9 KiB, `shale-source-caldav` 11.7 KiB, `shale-source-dokuwiki` 11.7 KiB, `shale-source-drawio` 52.7 KiB, `shale-source-forge` 11.7 KiB, `shale-source-immich` 11.7 KiB, `shale-source-latex` 28.3 KiB, `shale-source-matrix` 29.6 KiB, `shale-source-netbox` 11.7 KiB, `shale-source-typst` 11.7 KiB, `shale-source-xwiki` 11.7 KiB, `shale-source-zammad` 11.7 KiB | 298.1 KiB | 204.2 KiB |
| `zmij` | `shale` 19.1 KiB, `shale-source-caldav` 17.9 KiB, `shale-source-dokuwiki` 17.9 KiB, `shale-source-drawio` 17.9 KiB, `shale-source-forge` 17.9 KiB, `shale-source-immich` 17.9 KiB, `shale-source-latex` 17.9 KiB, `shale-source-matrix` 17.9 KiB, `shale-source-netbox` 17.9 KiB, `shale-source-typst` 17.9 KiB, `shale-source-xwiki` 17.9 KiB, `shale-source-zammad` 17.9 KiB | 216.2 KiB | 197.2 KiB |
| `biblatex` | `shale` 195.8 KiB, `shale-source-typst` 191.8 KiB | 387.6 KiB | 191.8 KiB |
| `alloc` | `shale` 3.63 MiB, `shale-source-caldav` 13.3 KiB, `shale-source-dokuwiki` 18.4 KiB, `shale-source-drawio` 18.0 KiB, `shale-source-forge` 15.0 KiB, `shale-source-immich` 17.0 KiB, `shale-source-latex` 15.2 KiB, `shale-source-matrix` 17.7 KiB, `shale-source-netbox` 17.0 KiB, `shale-source-typst` 18.6 KiB, `shale-source-xwiki` 16.4 KiB, `shale-source-zammad` 16.1 KiB | 3.81 MiB | 182.7 KiB |
| `read_fonts` | `shale` 723.7 KiB, `shale-source-typst` 153.6 KiB | 877.2 KiB | 153.6 KiB |
| `ttf_parser` | `shale` 148.2 KiB, `shale-source-typst` 141.0 KiB | 289.3 KiB | 141.0 KiB |
| `fancy_regex` | `shale` 133.4 KiB, `shale-source-typst` 133.5 KiB | 266.9 KiB | 133.4 KiB |
| `serde_yaml` | `shale` 131.6 KiB, `shale-source-typst` 146.5 KiB | 278.1 KiB | 131.6 KiB |
| `pxfm` | `shale` 135.6 KiB, `shale-source-typst` 116.4 KiB | 252.0 KiB | 116.4 KiB |
| `image_webp` | `shale` 351.1 KiB, `shale-source-typst` 107.4 KiB | 458.4 KiB | 107.4 KiB |
| `url` | `shale` 53.4 KiB, `shale-source-matrix` 61.4 KiB, `shale-source-typst` 51.2 KiB | 166.0 KiB | 104.6 KiB |

## History

[![Size per version](size-history.svg)](size-history.svg)

One column per version (a check tag `X.Y.Z-rc.N` or a release), stacked by group (the chart is of the `size-report` build of `shale` alone; `Shipped` and `Shipped, compressed` are the `dist` program `shale`, `Helpers` the helper programs together and `All together` the sum, – where it was not measured); the numbers are in `size-history.tsv` and, for the helpers, `size-programs.tsv`. Rows from before the groups `Matrix` and `Typst` have no value for them: their crates were in `Other` then. The two groups hold only the crates that are Matrix or Typst by name; what they really cost is in [Heavy dependencies](#heavy-dependencies), worked out from the dependency graph. A version is measured when its tag is made, so the report of a tag is in the tag's own commit.

<details>
<summary>Numbers per version</summary>

| Version | Date | Total | Shipped | Shipped, compressed | Helpers | All together | Shale | Rust std | UI | GPU | Text and fonts | PDF | Citations and Unicode data | SQLite | TLS and crypto | D-Bus | Syntax highlighting | Images, audio and regex | Embedded files | Strings and unwind data | Other |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 0.10.0-rc.1 | 2026-12-30 | 125.89 MiB | 112.32 MiB | 56.98 MiB | 103.78 MiB | 216.10 MiB | 30.14 MiB | 14.23 MiB | 9.68 MiB | 4.10 MiB | 4.94 MiB | 3.52 MiB | 3.67 MiB | 1.84 MiB | 3.05 MiB | 1.63 MiB | 1.16 MiB | 3.98 MiB | 17.22 MiB | 12.53 MiB | 14.20 MiB |
| 0.9.0 | 2026-12-08 | 214.86 MiB | 172.92 MiB | 91.30 MiB | – | 172.92 MiB | 19.98 MiB | 13.62 MiB | 8.40 MiB | 4.10 MiB | 5.41 MiB | 6.33 MiB | 7.69 MiB | 1.87 MiB | 3.29 MiB | 1.81 MiB | 2.21 MiB | 3.82 MiB | 36.94 MiB | 22.05 MiB | 77.35 MiB |
| 0.9.0-rc.1 | 2026-11-28 | 131.69 MiB | – | – | – | – | 14.20 MiB | 6.82 MiB | 8.28 MiB | 4.10 MiB | 5.35 MiB | 6.31 MiB | 7.68 MiB | 1.85 MiB | 3.06 MiB | 1.63 MiB | 2.21 MiB | 3.74 MiB | 31.00 MiB | 11.47 MiB | 23.98 MiB |
| 0.8.0-rc.5 | 2026-11-25 | 75.27 MiB | – | – | – | – | 10.16 MiB | 5.44 MiB | 8.09 MiB | 4.10 MiB | 4.06 MiB | 3.38 MiB | 5.19 MiB | 1.86 MiB | 1.21 MiB | 1.23 MiB | 1.15 MiB | 3.49 MiB | 13.17 MiB | 7.08 MiB | 5.66 MiB |

</details>

## How it is made and what to keep in mind

`scripts/size-report.sh` builds `cargo rustc --profile size-report --locked --bin shale -- -C link-arg=-Wl,-Map=…` and `examples/size_report.rs` reads the map of the linker (lld). `scripts/make-tag.sh` and `scripts/make-release.sh` run it for every tag (not for every landing), before the version commit.

- **Only what is loaded counts**: the sections that are in memory when the program runs (`.text`, `.rodata`, `.eh_frame`, …). The symbol table, the string table and debug sections take room in the file only, and are left out.
- **Linux only, no LTO.** The size of macOS and Windows builds is not measured. With fat LTO all crates become one object and nothing can be told apart, so this is the build without it, with the symbols; the shipped binary is smaller. The shares are what to look at, not the sizes.
- **Generic code is moved to the crate it comes from.** The objects of `shale` hold 67.49 MiB of the loaded bytes, 21.36 MiB of which are code of other crates that was monomorphised for Shale's types (`Vec<shale::X>::push`, `drop_glue`): a section is named after its symbol, and the crate of the symbol's path gets it. Where a symbol does not tell (an impl on a type of Shale), the code stays with `shale`.
- **Embedded files** are the user guide (`docs/userguide`, bundled by `build.rs`) and the targets of `include_bytes!`: a `.rodata` section of `shale` that has exactly the size of such a file (from 1.0 KiB on). A file that is embedded twice is counted twice.
- **Strings**: most string literals of Rust sit in sections of their own and belong to their crate. `[merged strings]` are what the linker merged (strings of C code, constants).
- **Several programs** (BUILD-069): `shale` and every helper program of an add-on (`shale-source-<id>`, found in `cargo metadata`: a member of the workspace with such a binary) have a map of their own. In the map of a helper its own binary is the crate `shale_source_<id>`, and the crates of Shale's workspace it uses are counted as its own code.
- **Unwind data** (`.eh_frame`, `.eh_frame_hdr`, `.gcc_except_table`) is one slice, not split by crate.
- The padding that the linker adds between sections for their alignment is `[alignment padding]`.
