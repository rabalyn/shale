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
