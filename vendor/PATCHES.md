# Local changes of vendored crates

Every change is listed in the header of `CHECKSUMS`; after a change run `sh scripts/check-vendor.sh --update`.

## hayro-interpret: render deadline

In `src/interpret/mod.rs`, before `pub fn interpret`, add a thread-local `DEADLINE: Cell<Option<Instant>>`,
`pub fn set_deadline(Option<Instant>)` and `fn deadline_passed()`; at the top of the `while let Some(op) = ops.next()`
loop of `interpret` add `if deadline_passed() { break; }`. Shale sets it per page in `src/pdf/view.rs` (`render_each`).

## hayro-syntax: inflate output cap

In `src/filter/lzw_flate.rs` add `const MAX_INFLATED: usize = 128 << 20;` and, in the flate2 (`unsafe` feature) decode, read
each stream through `.take(MAX_INFLATED + 1)`; a longer result is refused (`None`) and no other decoder is tried.
