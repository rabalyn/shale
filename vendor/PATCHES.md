# Local changes of vendored crates

Every change is listed in the header of `CHECKSUMS`; after a change run `sh scripts/check-vendor.sh --update`.

## hayro 0.10.0 (#1278)

`hayro`, `hayro-interpret`, `hayro-syntax` 0.10.0, `hayro-font` 0.6.0, `hayro-cmap` 0.1.2, `hayro-ccitt` 0.6.0, `hayro-jbig2` 0.5.0 and
`hayro-jpeg2000` 0.6.0 are the crates.io sources of 2026-12-07 (`hayro-postscript` 0.2.0 is unchanged), with `vello_cpu` and `vello_common`
0.4.0, `glifo` 0.5.0, `skrifa` 0.50.0, `read-fonts` 0.47.0 and `fearless_simd_macros` 0.1.0 (new with the vello 0.4 crates), none of them in
the offline cache. `skrifa` 0.49.0 and `read-fonts` 0.46.0 stay (glifo 0.5 and the Mermaid and window code use them), so those two have
two entries each in `[patch.crates-io]` (`skrifa_49`, `skrifa_50`, `read-fonts_46`, `read-fonts_47`, with `package =`). Four changes of Shale,
each marked by a `Shale` comment where it is made. Check them again at the next hayro release: the two upstream ones are dropped when 0.10.1
has them, and hayro's own cancel hook (LaurenzV/hayro#1052) would replace the deadline.

### hayro-interpret: render deadline

In `src/interpret/mod.rs`, before `pub fn interpret`, add a thread-local `DEADLINE: Cell<Option<Instant>>`,
`pub fn set_deadline(Option<Instant>)` and `fn deadline_passed()`; at the top of the `while let Some(op) = ops.next()`
loop of `interpret` add `if deadline_passed() { break; }`. Shale sets it per page in `src/pdf/view.rs` (`render_each`). Forms, tiling
patterns and Type 3 glyphs all run their content through `interpret`, so one check covers them (0.10 rewrote the file; the patch was
applied again by hand).

### hayro-syntax: inflate output cap

In `src/filter/lzw_flate.rs` (0.10 inflates with its own loops over `zlib-rs`, or `miniz_oxide` without the feature `unsafe`; the loops
of 0.9 on `flate2` are gone) add `const MAX_INFLATED: usize = 128 << 20;` and an enum `Inflated { Done, Partial, TooLong }` as the
result of both `inflate` functions. Each loop grows its output buffer to at most `MAX_INFLATED + 1` bytes (the zero window of the second try in
front of it not counted) and returns `TooLong` when more than `MAX_INFLATED` bytes came out; `decode` then returns `None` and does not try
the zero-window pass. Tests: `src/pdf/hayro_tests.rs::sec_045_a_flate_stream_*`.

### hayro-interpret, hayro: negative dash lengths (upstream PR #1974, fixes LaurenzV/hayro#1971)

Not in 0.10.0, merged upstream on 2026-12-12. A dash array with a negative length made kurbo run for ever. `src/convert.rs` gets
`convert_dash_array` (an array with a negative length is dropped, a zero becomes 0.01, as before), `src/interpret/mod.rs` and
`src/interpret/state.rs` call it for `d` and for `/D` of an ExtGState, and `hayro/src/path.rs` sums the lengths without `abs()`. Comments:
"Shale: from upstream PR #1974, drop at hayro 0.10.1". Tests: `src/pdf/hayro_tests.rs::sec_098_*dash*`.

### hayro-syntax: the end of an inline image (upstream PR #1979, fixes LaurenzV/hayro#1610)

Not in 0.10.0, merged upstream on 2026-12-13. The end of inline image data was looked for by reading the rest of the content, which holds
more inline images: the time doubled per image and a long chain overflowed the stack. `src/content/mod.rs`: `read_inline_image` calls
`image_end` (one pass over the data; `InlineImageState` remembers that no later `EI` is followed by content), `is_image_end` and
`follows_content` replace `starts_with_content`, and `UntypedIter` carries the state. Comments: "Shale: from upstream PR #1979, drop at
hayro 0.10.1". The three PDFs of the upstream tests are not vendored. Tests: `src/pdf/hayro_tests.rs::sec_098_*inline*`.

### read-fonts 0.47.0

`src/tables/name/language.rs`: line endings only (CRLF to LF), as for 0.46.0.

## biblatex and hayagriva: no `paste`

`paste` (RUSTSEC-2024-0436, unmaintained) only builds the names `set_<field>` and joins texts for `#[doc]`. Both are written out (#681):

- biblatex `src/macros.rs`: `fields!`, `alias_fields!` and `date_fields!` take the setter name as a second identifier
  (`author, set_author: "author" => Vec<Person>`), the doc texts are `#[doc = concat!(...)]`, and `fields!` takes its field name as
  `literal` (all call sites are string literals). `src/lib.rs`: the call sites name their setters, `use paste::paste;` is gone.
- hayagriva `src/lib.rs`: `entry!` takes the setter name after the getter name (`"title" => title, set_title: FormatString`), its `@set`
  arm is a plain `pub fn $set` with a `concat!` doc; `use paste::paste;` is gone.
- Both `Cargo.toml`: the `paste` dependency is removed; hayagriva's two `[[test]]` entries are removed (the tests are not vendored).
- The public API is the same: every setter keeps its name and signature (119 setters, compared by a script).

## oauth2: `jiff` instead of `chrono`

`chrono` (RUSTSEC-2026-0543) is only needed by `oauth2` 5.0.0 (through `matrix-sdk` and `oauth2-reqwest`). Written after the open pull request
ramosbugs/oauth2-rs 355 (#853), reviewed, and with one addition of ours:

- `Cargo.toml`: `chrono` is replaced by `jiff` 1 with `default-features = false` and the features `std` and `serde` only (no time zone
  database, no system time zone); for `target_arch = "wasm32"` a second entry `jiff` with `js` (and no default features), which is what
  `chrono`'s `wasmbind` was for `Timestamp::now()` in a browser (our addition; Shale builds no wasm).
- `src/devicecode.rs`: the clock is `Fn() -> jiff::Timestamp` (`Timestamp::now`, and `set_time_fn` takes the same); the time-out is
  `SignedDuration::try_from(Duration)` and `Timestamp::checked_add`, and a time-out that does not fit either is the same
  `RequestTokenError::Other` as before ("failed to convert ..." / "failed to calculate timeout"), never a panic.
- `src/introspection.rs`: `exp`, `iat` and `nbf` of an introspection answer are `Option<jiff::Timestamp>` (the trait methods, the
  setters and the stored fields), read and written as seconds by `jiff::fmt::serde::timestamp::second::optional`. A number outside the
  range of a `Timestamp` (years -9999 to 9999, narrower than chrono's) or one that is no integer is a deserialisation error, as before.
- The unit tests in the two files follow the types. `matrix-sdk` and `oauth2-reqwest` use none of these types. Tests of Shale's own:
  `tests/oauth2_jiff.rs`.

## wasm_evt_listener: no `derivative`

`derivative` (RUSTSEC-2024-0388, unmaintained) is only needed by `wasm_evt_listener` 0.1.0, which is in `Cargo.lock` for the wasm part of
`matrix-sdk` and in no build of Shale (#851). Its derives are replaced by impls with the same bounds (none, `bound = ""`) and the same
fields:

- `src/attached.rs`: `impl<'a, T> Debug for AttachedListener<'a, T>` (`listener`, `tuples`).
- `src/listener.rs`: `impl<T> Debug for Listener<T>` (`closure`, `opts`, `rx`).
- `src/builder.rs`: `impl<T> Clone`, `Debug`, `PartialEq` and `Eq for ListenerBuilder<T>` (`passive`, `capture`, `once`); the field `_arg`
  (`PhantomData<T>`) is left out of `Debug` and `PartialEq`, as `Debug = "ignore", PartialEq = "ignore"` said, and `Clone` builds a new one.
- `Cargo.toml`: the `derivative` dependency is removed; the `Derivative` derive and its `use` are gone from the three files.

## syntect: no `bincode`, no `yaml-rust`

`syntect` 5.3.0 (Shale's code highlighting, and `typst-library`'s through `two-face` 0.4.5) is the only user of both `bincode` 1.3.3
(RUSTSEC-2025-0141, unmaintained) and `yaml-rust` 0.4.5 (RUSTSEC-2024-0320, unmaintained; its `linked-hash-map` goes with it). Both are out
of `Cargo.lock` (#267, #850). The published `assets/` (the default dumps of the features `default-syntaxes` and `default-themes`, which no
build of Shale turns on), `examples/`, `tests/` and `benches/` are not vendored. Drop this copy once syntect releases its own change (its master has moved off
`yaml-rust`, and `bincode` is being replaced there) and the owner accepts the replacement crates it takes.

- **`yaml-rust2` 0.13.2 for `yaml-rust`** (`src/parsing/yaml_load.rs`, `Cargo.toml`): the two `use` lines and a doc comment, as syntect's master does it,
  with `default-features = false` (no `encoding_rs`). The public `ParseSyntaxError::InvalidYaml` keeps a `ScanError` (now `yaml_rust2::ScanError`:
  `marker()` with `index()`, `line()`, `col()` as before, `col` is 0-based in both), because `typst-library` reads its position. `hashlink` is the
  0.12.2 already in the tree (one copy). Differences in how a plain scalar resolves, which can change a `.sublime-syntax` that is loaded from text:
  `True`/`TRUE`/`False`/`FALSE` are booleans (strings before), an empty plain scalar is null, and a float needs a digit or `.inf`/`.nan`
  (before, `inf`, `infinity`, `nan` and `NaN` became floats, and `.NaN` was a string); a `variables:` value or a name spelled like one of those is
  a boolean or null and no longer a string, as it is in the YAML 1.2 core schema. The scanner is also a newer, more complete one. The syntaxes that
  `two-face` ships are built dumps and do not go through it.
- **`src/wire.rs` (new), `src/dumps.rs`, `src/lib.rs`, `Cargo.toml`: a private module in place of `bincode`.** It is a serde `Serializer` and `Deserializer`
  over `Write` and `Read` for exactly what `bincode::serialize_into` and `deserialize_from` of 1.3 do with their default options (fixed-size
  little-endian integers, `u64` lengths, `u32` variant index, `u8` option tag and bool, UTF-8 chars, no limit, trailing bytes allowed;
  `deserialize_any`, `_identifier` and `_ignored_any` are errors as there). The dumps of `two-face` and the lazy contexts that `SyntaxSetBuilder::build`
  writes are in this format, so both directions are needed. Safe Rust. A broken dump is an `Err`: a length from the data never makes more than 64 KiB
  of buffer ahead of the bytes that have arrived (`bincode` zero-filled the whole length first), serde caps what a sequence or map reserves, and values nest at
  most 128 deep. `dumps.rs` takes `Error`, `ErrorKind` and `Result` from it with the names and variants of `bincode::Error`, `ErrorKind` and `Result`
  (`pub use`, so `syntect::dumps::Result<T>` is the type the functions return, as `bincode::Result<T>` was). Reading a zlib dump goes through a 32 KiB `BufReader`
  (`bincode` read it through the decompressor in pieces of a few bytes). `Cargo.toml`: the `bincode` dependency and the feature name `bincode`
  (the features `dump-load` and `dump-create` keep their names) are gone. Tests of Shale's own: `tests/syntect_dumps.rs`.

## mermaid-rs-renderer and sctk-adwaita: no `ttf-parser` (#268)

`ttf-parser` (RUSTSEC-2026-0192, unmaintained) is also needed by Typst's crates, `krilla` and `usvg`/`fontdb` 0.23; those stay until a Typst
release moves off it (#268, #852 stay open). The two users outside Typst are changed here and both end on `skrifa` 0.49, the copy of
`vendor/skrifa-0.49.0` that Shale already uses. `ab_glyph` and `owned_ttf_parser` are out of `Cargo.lock` with them. The published `tests/`,
`benches/`, `examples/`, `Cargo.lock`, the CI folder and, for `mermaid-rs-renderer`, `flake.nix` and `clippy.toml` are not vendored.

- **`mermaid-rs-renderer` 0.3.1: text widths on `skrifa`, `fontdb` 0.24.** `src/font_metrics.rs` (new) is what `ttf_parser::Face` gave
  `src/text_metrics.rs`: `Face::parse(data, index)`, `units_per_em`, `glyph_index(char)` and `glyph_hor_advance(glyph)`, written rule by rule after
  `ttf-parser` 0.25 so that the widths, which decide the layout of every diagram, stay the same: the same refusals of a font (a face index
  that does not exist, `head` of at least 54 bytes with 16 to 16384 units per em and a location format of 0 or 1, `hhea` of at least 36 bytes,
  `maxp` of version 0.5 or 1.0 with at least one glyph), the same lookup (every Unicode `cmap` subtable in file order, the first hit wins, format 0
  never maps to glyph 0) and the same `hmtx` rules (the last long record serves the glyphs after it, none for a glyph the table does not cover or
  for a table that is too short). The raw table bytes are read with checked reads, the `cmap` subtables with `read-fonts`; nothing panics on a
  broken font. Known differences: a variable font is measured at its default instance by both; `cmap` formats 2 and 8 never map (they are not
  Unicode tables), and a few malformed subtables may be read differently by `read-fonts` and `ttf-parser`. `src/text_metrics.rs`: the `use`
  line and six call sites (`Option` for `Result`, the glyph is a `u16`). `src/lib.rs`: `mod font_metrics;`. `Cargo.toml`: `ttf-parser` is
  replaced by `skrifa` "0.49", `fontdb` "0.23" by "0.24" (same public API, no `ttf-parser`), and the `[[example]]`, `[[test]]` and `[[bench]]`
  entries and the `criterion` dev-dependency are removed with their files. The optional `resvg` and `usvg` stay. The crate still keeps its font
  copies in `$XDG_CACHE_HOME/mmdr/font-cache` as before (MERM-021). Test of Shale's own: `src/mermaid/fonts_tests.rs`.
- **`sctk-adwaita` 0.10.1: the title text on `skrifa`.** The window frame that winit draws on Wayland when the compositor draws none
  (GNOME) draws the title with the feature `ab_glyph`, which winit 0.30.13 turns on. `src/title/skrifa_renderer.rs` is the title renderer of
  `sctk-adwaita` 0.12.0, unchanged (the system title font through `fc-match`, the memory-mapped file, the bundled Cantarell as the fallback when
  the system font does not parse, the size in points times 96/72 and the scale, the colour; no kerning, and a hinted outline drawn with
  `tiny-skia`, so the glyphs are not pixel for pixel those of `ab_glyph`); `src/title/ab_glyph_renderer.rs` is removed and
  `src/title.rs` names the new module and type in its three places. `Cargo.toml`: the dependency `ab_glyph` is replaced by `skrifa` "0.49" (the
  published 0.12.0 allows `>=0.40, <=0.44`), and the feature `ab_glyph` keeps its name (winit asks for it) and now means `dep:skrifa` with
  `memmap2`. Everything else of 0.10.1 (`smithay-client-toolkit` 0.19, `tiny-skia` 0.11) is unchanged.

## oauth2 and syntect: the lifetime lint of rustc 1.100

Path dependencies are not lint-capped, so `cargo build` warned (`mismatched_lifetime_syntaxes`) about code of the published crates. The elided lifetime
is written `'_` and nothing else changes: in oauth2 `src/client.rs` ten return types (`AuthorizationRequest<'_>`, `ClientCredentialsTokenRequest<'_, TE, TR>`,
`CodeTokenRequest<'_, TE, TR>`, `DeviceAuthorizationRequest<'_, TE>`, `RevocationRequest<'_, RT, TRE>`, also inside `Result<...>`); in syntect
`src/parsing/yaml_load.rs` `Parser<'_>` of `Parser::new`.

`sctk-adwaita` also gets the `'_` fix of the lifetime lint (`src/parts.rs` `Iter<'_, Part>`; `src/theme.rs` five `Paint<'_>` return types), nothing else changes there.
