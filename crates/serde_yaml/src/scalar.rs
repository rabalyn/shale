//! What a plain scalar is: null, a boolean, an integer, a float or a string. The rules are those of serde_yaml 0.9.34 (YAML 1.2 core
//! schema, with `0x`, `0o` and `0b` integers; a number with a leading zero stays a string), ported from its `de.rs`,
//! (c) David Tolnay, MIT OR Apache-2.0.

use serde::de::{Error as _, Visitor};
use std::borrow::Cow;
use std::num::ParseIntError;

use crate::error::Result;

type FromStrRadix<T> = fn(&str, u32) -> std::result::Result<T, ParseIntError>;

pub(crate) fn parse_null(scalar: &str) -> bool {
    matches!(scalar, "null" | "Null" | "NULL" | "~")
}

pub(crate) fn parse_bool(scalar: &str) -> Option<bool> {
    match scalar {
        "true" | "True" | "TRUE" => Some(true),
        "false" | "False" | "FALSE" => Some(false),
        _ => None,
    }
}

/// `rest` of a `0x`, `0o` or `0b` number: a sign here would let `0x-5` through.
fn radix<T>(rest: &str, base: u32, from_str_radix: FromStrRadix<T>) -> Option<T> {
    if rest.starts_with(['+', '-']) {
        return None;
    }
    from_str_radix(rest, base).ok()
}

fn parse_unsigned_int<T>(scalar: &str, from_str_radix: FromStrRadix<T>) -> Option<T> {
    let unpositive = scalar.strip_prefix('+').unwrap_or(scalar);
    for (prefix, base) in [("0x", 16), ("0o", 8), ("0b", 2)] {
        if let Some(rest) = unpositive.strip_prefix(prefix) {
            if rest.starts_with(['+', '-']) {
                return None;
            }
            if let Ok(int) = from_str_radix(rest, base) {
                return Some(int);
            }
        }
    }
    if unpositive.starts_with(['+', '-']) || digits_but_not_number(scalar) {
        return None;
    }
    from_str_radix(unpositive, 10).ok()
}

fn parse_signed_int<T>(scalar: &str, from_str_radix: FromStrRadix<T>) -> Option<T> {
    let unpositive = if let Some(unpositive) = scalar.strip_prefix('+') {
        if unpositive.starts_with(['+', '-']) {
            return None;
        }
        unpositive
    } else {
        scalar
    };
    for (prefix, base) in [("0x", 16), ("0o", 8), ("0b", 2)] {
        if let Some(rest) = unpositive.strip_prefix(prefix) {
            if let Some(int) = radix(rest, base, from_str_radix) {
                return Some(int);
            }
        }
        if let Some(rest) = scalar.strip_prefix(&format!("-{prefix}")) {
            if let Ok(int) = from_str_radix(&format!("-{rest}"), base) {
                return Some(int);
            }
        }
    }
    if digits_but_not_number(scalar) {
        return None;
    }
    from_str_radix(unpositive, 10).ok()
}

fn parse_negative_int<T>(scalar: &str, from_str_radix: FromStrRadix<T>) -> Option<T> {
    for (prefix, base) in [("-0x", 16), ("-0o", 8), ("-0b", 2)] {
        if let Some(rest) = scalar.strip_prefix(prefix) {
            if let Ok(int) = from_str_radix(&format!("-{rest}"), base) {
                return Some(int);
            }
        }
    }
    if digits_but_not_number(scalar) {
        return None;
    }
    from_str_radix(scalar, 10).ok()
}

pub(crate) fn parse_i64(scalar: &str) -> Option<i64> {
    parse_signed_int(scalar, i64::from_str_radix)
}

pub(crate) fn parse_i128(scalar: &str) -> Option<i128> {
    parse_signed_int(scalar, i128::from_str_radix)
}

pub(crate) fn parse_u64(scalar: &str) -> Option<u64> {
    parse_unsigned_int(scalar, u64::from_str_radix)
}

pub(crate) fn parse_u128(scalar: &str) -> Option<u128> {
    parse_unsigned_int(scalar, u128::from_str_radix)
}

pub(crate) fn parse_f64(scalar: &str) -> Option<f64> {
    let unpositive = if let Some(unpositive) = scalar.strip_prefix('+') {
        if unpositive.starts_with(['+', '-']) {
            return None;
        }
        unpositive
    } else {
        scalar
    };
    if let ".inf" | ".Inf" | ".INF" = unpositive {
        return Some(f64::INFINITY);
    }
    if let "-.inf" | "-.Inf" | "-.INF" = scalar {
        return Some(f64::NEG_INFINITY);
    }
    if let ".nan" | ".NaN" | ".NAN" = scalar {
        return Some(f64::NAN.copysign(1.0));
    }
    // Rust's parser also takes `inf` and `nan`; the filter for finite numbers leaves them strings, as serde_yaml does
    unpositive.parse::<f64>().ok().filter(|f| f.is_finite())
}

/// Leading zero(s) followed by digits is a string in YAML 1.2.
pub(crate) fn digits_but_not_number(scalar: &str) -> bool {
    let scalar = scalar.strip_prefix(['-', '+']).unwrap_or(scalar);
    scalar.len() > 1 && scalar.starts_with('0') && scalar[1..].bytes().all(|b| b.is_ascii_digit())
}

fn visit_int<'de, V: Visitor<'de>>(visitor: V, v: &str) -> std::result::Result<Result<V::Value>, V> {
    if let Some(int) = parse_u64(v) {
        return Ok(visitor.visit_u64(int));
    }
    if let Some(int) = parse_negative_int(v, i64::from_str_radix) {
        return Ok(visitor.visit_i64(int));
    }
    if let Some(int) = parse_u128(v) {
        return Ok(visitor.visit_u128(int));
    }
    if let Some(int) = parse_negative_int(v, i128::from_str_radix) {
        return Ok(visitor.visit_i128(int));
    }
    Err(visitor)
}

/// Hand an integer scalar to the visitor (the tag `!!int`); the error says what the text is not.
pub(crate) fn visit_tagged_int<'de, V: Visitor<'de>>(visitor: V, v: &str) -> Result<V::Value> {
    match visit_int(visitor, v) {
        Ok(result) => result,
        Err(_) => Err(crate::Error::invalid_value(serde::de::Unexpected::Str(v), &"an integer")),
    }
}

/// The string of a scalar: borrowed from the input when it is.
pub(crate) fn visit_string<'de, V: Visitor<'de>>(visitor: V, v: &Cow<'de, str>) -> Result<V::Value> {
    match v {
        Cow::Borrowed(borrowed) => visitor.visit_borrowed_str(*borrowed),
        Cow::Owned(owned) => visitor.visit_str(owned),
    }
}

/// A plain scalar without a tag: null, a boolean, an integer, a float or else a string.
pub(crate) fn visit_untagged_scalar<'de, V: Visitor<'de>>(visitor: V, v: &Cow<'de, str>) -> Result<V::Value> {
    if v.is_empty() || parse_null(v) {
        return visitor.visit_unit();
    }
    if let Some(boolean) = parse_bool(v) {
        return visitor.visit_bool(boolean);
    }
    let visitor = match visit_int(visitor, v) {
        Ok(result) => return result,
        Err(visitor) => visitor,
    };
    if !digits_but_not_number(v) {
        if let Some(float) = parse_f64(v) {
            return visitor.visit_f64(float);
        }
    }
    visit_string(visitor, v)
}

/// Whether `v` written as a plain scalar would be read as something else than the string `v`: the writer quotes it then.
pub(crate) fn plain_would_not_be_this_string(v: &str) -> bool {
    v.is_empty()
        || parse_null(v)
        || parse_bool(v).is_some()
        || digits_but_not_number(v)
        || parse_u64(v).is_some()
        || parse_negative_int(v, i64::from_str_radix).is_some()
        || parse_u128(v).is_some()
        || parse_negative_int(v, i128::from_str_radix).is_some()
        || parse_f64(v).is_some()
}
