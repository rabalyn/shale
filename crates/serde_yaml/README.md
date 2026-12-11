# serde_yaml (Shale's adapter, not dtolnay's crate)

This crate has the name and the version of the deprecated `serde_yaml` 0.9.34 on purpose: the root `Cargo.toml` patches
`serde_yaml` with it (`[patch.crates-io]`), so `hayagriva` and `typst-library` (and Shale's own `.base` reader) use it
without a patched copy of those crates. **It is Shale's own code, not the crate of David Tolnay.** The original needed
`unsafe-libyaml`, an unmaintained C translation (RUSTSEC-2024-0449); this crate reads with `saphyr-parser` and is
`#![forbid(unsafe_code)]`.

What it has: `from_str`, `from_slice`, `to_string`, `Error` (with `location()`), `Location`, and a small `Value` with
`Mapping` and `Number` for Shale's `.base` reader and its workflow tests. What it does not have: `from_reader`, `to_writer`,
`Deserializer` and `Serializer` types, multi-document reading, merge keys (`<<` is an ordinary key, as in serde_yaml),
`Value::Tagged`, bytes.

Hostile input (#682): depth 128, a limit of nodes, a limit of the work that alias expansion may do, an alias that is inside
what it names is an error, a NUL byte or invalid UTF-8 is an error with a place. No `unsafe`, no recursion without a bound.

Parts of the reading rules (scalars, enums, the error type) and of the tests are ported from serde_yaml 0.9.34,
(c) David Tolnay, MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`).
