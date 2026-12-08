# Local changes of vendored crates

Every change is listed in the header of `CHECKSUMS`; after a change run `sh scripts/check-vendor.sh --update`.

## hayro-interpret: render deadline

In `src/interpret/mod.rs`, before `pub fn interpret`, add a thread-local `DEADLINE: Cell<Option<Instant>>`,
`pub fn set_deadline(Option<Instant>)` and `fn deadline_passed()`; at the top of the `while let Some(op) = ops.next()`
loop of `interpret` add `if deadline_passed() { break; }`. Shale sets it per page in `src/pdf/view.rs` (`render_each`).

## hayro-syntax: inflate output cap

In `src/filter/lzw_flate.rs` add `const MAX_INFLATED: usize = 128 << 20;` and, in the flate2 (`unsafe` feature) decode, read
each stream through `.take(MAX_INFLATED + 1)`; a longer result is refused (`None`) and no other decoder is tried.

## biblatex and hayagriva: no `paste`

`paste` (RUSTSEC-2024-0436, unmaintained) only builds the names `set_<field>` and joins texts for `#[doc]`. Both are written out (#681):

- biblatex `src/macros.rs`: `fields!`, `alias_fields!` and `date_fields!` take the setter name as a second identifier
  (`author, set_author: "author" => Vec<Person>`), the doc texts are `#[doc = concat!(...)]`, and `fields!` takes its field name as
  `literal` (all call sites are string literals). `src/lib.rs`: the call sites name their setters, `use paste::paste;` is gone.
- hayagriva `src/lib.rs`: `entry!` takes the setter name after the getter name (`"title" => title, set_title: FormatString`), its `@set`
  arm is a plain `pub fn $set` with a `concat!` doc; `use paste::paste;` is gone.
- Both `Cargo.toml`: the `paste` dependency is removed; hayagriva's two `[[test]]` entries are removed (the tests are not vendored).
- The public API is the same: every setter keeps its name and signature (119 setters, compared by a script).
