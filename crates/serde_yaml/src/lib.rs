//! **Shale's own adapter with the name and the version of `serde_yaml` 0.9.34. This is not the crate of David Tolnay.**
//!
//! The root `Cargo.toml` of Shale patches `serde_yaml` with this crate (`[patch.crates-io]`), so `hayagriva` and `typst-library`
//! read and write YAML through it, and the `.base` reader of Shale uses it directly (#682). The deprecated original needs
//! `unsafe-libyaml`, an unmaintained C translation (RUSTSEC-2024-0449). This crate reads with the pure-Rust event parser
//! `saphyr-parser` and writes by itself; it is `#![forbid(unsafe_code)]`.
//!
//! It has what those callers use: [`from_str`], [`from_slice`], [`to_string`], [`Error`] with [`Error::location`], and a small
//! [`Value`] (with [`Mapping`] and [`Number`]). It reads **one** document (more is an error), with the scalar rules of serde_yaml 0.9
//! (YAML 1.2 core schema), and it limits what a hostile text can cost: depth 128, 4 million nodes, a budget for the work of alias
//! expansion, no alias inside the collection it names, no NUL byte, no invalid UTF-8.
//!
//! See `README.md` for what differs from serde_yaml. Parts are ported from serde_yaml 0.9.34, (c) David Tolnay, MIT OR Apache-2.0.

#![forbid(unsafe_code)]

mod de;
mod error;
mod load;
mod path;
mod scalar;
mod ser;
mod value;

pub use crate::error::{Error, Location, Result};
pub use crate::value::{Mapping, MappingIter, Number, Value};

use serde::{Deserialize, Serialize};

/// Read a value of type `T` from the single YAML document in `s`.
///
/// # Errors
/// A syntax error, a text that is not one document, a limit that the text exceeds, or a value that does not fit `T`.
pub fn from_str<'de, T: Deserialize<'de>>(s: &'de str) -> Result<T> {
    de::deserialize(&load::load(s)?)
}

/// Read a value of type `T` from the bytes of a YAML document (UTF-8; a byte order mark at the start is fine).
///
/// # Errors
/// As [`from_str`], and invalid UTF-8 (the error says where).
pub fn from_slice<'de, T: Deserialize<'de>>(v: &'de [u8]) -> Result<T> {
    from_str(load::decode(v)?)
}

/// Write `value` as a YAML document in block style.
///
/// # Errors
/// A value that YAML cannot hold here (bytes, a map key that is a sequence or a map, an enum in an enum) or one nested deeper than 128.
pub fn to_string<T: ?Sized + Serialize>(value: &T) -> Result<String> {
    ser::to_string(value)
}
