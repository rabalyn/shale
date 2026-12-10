//! Writing: the serde `Serializer` builds a small tree, which is then written in block style, the layout serde_yaml (libyaml) has:
//! two spaces for a map inside a map, a sequence inside a map at the key's own indent, `- ` items, `[]` and `{}` for empty ones,
//! enum variants with data as a tag (`!Variant value`). Strings that would read back as something else (null, booleans, numbers,
//! dates, anything with a character YAML gives a meaning) are quoted, so our own reader and any YAML 1.2 reader reads back the
//! same value. Not as serde_yaml: long lines are not folded, a string with a line break is written double-quoted with `\n` (not as a
//! literal block), a key that is a sequence or a map is an error (as is one longer than the 1024 characters a simple key may have).

use crate::error::{Error, Result};
use crate::load::MAX_DEPTH;
use crate::scalar::plain_would_not_be_this_string;
use crate::value::float_text;
use serde::ser::{self, Serialize};
use std::fmt::Write as _;

pub(crate) fn to_string<T: ?Sized + Serialize>(value: &T) -> Result<String> {
    let node = value.serialize(Builder { depth: 0 })?;
    let mut out = String::new();
    match &node {
        n if is_inline(n) => {
            write_inline(&mut out, n);
            out.push('\n');
        }
        Node::Seq(items) => write_seq(&mut out, items, 0, false)?,
        Node::Map(entries) => write_map(&mut out, entries, 0, false)?,
        Node::Tagged(tag, inner) => {
            out.push('!');
            out.push_str(tag);
            out.push('\n');
            write_block(&mut out, inner, 0)?;
        }
        Node::Scalar(_) => {}
    }
    Ok(out)
}

enum Node {
    /// The text as it is written, quotes included.
    Scalar(String),
    Seq(Vec<Node>),
    Map(Vec<(Node, Node)>),
    /// A variant with data: the name of the variant and its content.
    Tagged(String, Box<Node>),
}

fn is_inline(node: &Node) -> bool {
    match node {
        Node::Scalar(_) => true,
        Node::Seq(items) => items.is_empty(),
        Node::Map(entries) => entries.is_empty(),
        Node::Tagged(_, inner) => is_inline(inner),
    }
}

fn write_inline(out: &mut String, node: &Node) {
    match node {
        Node::Scalar(text) => out.push_str(text),
        Node::Seq(_) => out.push_str("[]"),
        Node::Map(_) => out.push_str("{}"),
        Node::Tagged(tag, inner) => {
            out.push('!');
            out.push_str(tag);
            out.push(' ');
            write_inline(out, inner);
        }
    }
}

fn pad(out: &mut String, indent: usize) {
    out.extend(std::iter::repeat_n(' ', indent));
}

/// A collection that follows a tag, one level in.
fn write_block(out: &mut String, node: &Node, indent: usize) -> Result<()> {
    match node {
        Node::Seq(items) => write_seq(out, items, indent, false),
        Node::Map(entries) => write_map(out, entries, indent, false),
        other => {
            pad(out, indent);
            write_inline(out, other);
            out.push('\n');
            Ok(())
        }
    }
}

/// `first_inline`: the first item continues the line of a `- ` that is already written.
fn write_seq(out: &mut String, items: &[Node], indent: usize, first_inline: bool) -> Result<()> {
    for (i, item) in items.iter().enumerate() {
        if !(i == 0 && first_inline) {
            pad(out, indent);
        }
        out.push('-');
        match item {
            n if is_inline(n) => {
                out.push(' ');
                write_inline(out, n);
                out.push('\n');
            }
            Node::Seq(inner) => {
                out.push(' ');
                write_seq(out, inner, indent + 2, true)?;
            }
            Node::Map(inner) => {
                out.push(' ');
                write_map(out, inner, indent + 2, true)?;
            }
            Node::Tagged(tag, inner) => {
                out.push_str(" !");
                out.push_str(tag);
                out.push('\n');
                write_block(out, inner, indent + 2)?;
            }
            Node::Scalar(_) => {}
        }
    }
    Ok(())
}

fn write_map(out: &mut String, entries: &[(Node, Node)], indent: usize, first_inline: bool) -> Result<()> {
    for (i, (key, value)) in entries.iter().enumerate() {
        let Node::Scalar(key) = key else {
            return Err(Error::message("a map key that is a sequence or a map cannot be written as YAML".to_string()));
        };
        if key.chars().count() > 1024 {
            return Err(Error::message("a map key longer than 1024 characters cannot be written as YAML".to_string()));
        }
        if !(i == 0 && first_inline) {
            pad(out, indent);
        }
        out.push_str(key);
        out.push(':');
        match value {
            n if is_inline(n) => {
                out.push(' ');
                write_inline(out, n);
                out.push('\n');
            }
            Node::Seq(inner) => {
                out.push('\n');
                write_seq(out, inner, indent, false)?;
            }
            Node::Map(inner) => {
                out.push('\n');
                write_map(out, inner, indent + 2, false)?;
            }
            Node::Tagged(tag, inner) => {
                out.push_str(" !");
                out.push_str(tag);
                out.push('\n');
                write_block(out, inner, indent + 2)?;
            }
            Node::Scalar(_) => {}
        }
    }
    Ok(())
}

/// A character that is written as an escape in a double-quoted scalar: the controls (also those of C1), the line and paragraph
/// separators, the byte order mark and the two characters that YAML does not allow.
fn needs_escape(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{FEFF}' | '\u{FFFE}' | '\u{FFFF}')
}

/// A string as a scalar: plain when that reads back as the same string, else single-quoted, or double-quoted when it has a
/// character that needs an escape.
fn render_str(s: &str) -> String {
    if s.chars().any(needs_escape) {
        let mut out = String::with_capacity(s.len() + 2);
        out.push('"');
        for c in s.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                '\0' => out.push_str("\\0"),
                '\u{7}' => out.push_str("\\a"),
                '\u{8}' => out.push_str("\\b"),
                '\u{b}' => out.push_str("\\v"),
                '\u{c}' => out.push_str("\\f"),
                '\u{1b}' => out.push_str("\\e"),
                '\u{85}' => out.push_str("\\N"),
                '\u{2028}' => out.push_str("\\L"),
                '\u{2029}' => out.push_str("\\P"),
                c if needs_escape(c) => {
                    let n = u32::from(c);
                    // writing to a String cannot fail
                    let _ = if n <= 0xFF {
                        write!(out, "\\x{n:02X}")
                    } else if n <= 0xFFFF {
                        write!(out, "\\u{n:04X}")
                    } else {
                        write!(out, "\\U{n:08X}")
                    };
                }
                c => out.push(c),
            }
        }
        out.push('"');
        out
    } else if needs_quotes(s) {
        format!("'{}'", s.replace('\'', "''"))
    } else {
        s.to_string()
    }
}

/// Whether a printable string has to be quoted: it would read back as another type (null, a boolean, a number, a date), or it has
/// a character that means something in YAML where it stands. This errs on the side of quotes, and also covers what YAML 1.1 readers
/// take for a boolean (`yes`, `on`...) or for the merge key.
fn needs_quotes(s: &str) -> bool {
    let first = s.chars().next();
    let second = s.chars().nth(1);
    let bytes = s.as_bytes();
    plain_would_not_be_this_string(s)
        || s.starts_with(' ')
        || s.ends_with(' ')
        || s.starts_with("---")
        || s.starts_with("...")
        || s.contains(": ")
        || s.contains(" #")
        || s.ends_with(':')
        || matches!(first, Some(',' | '[' | ']' | '{' | '}' | '#' | '&' | '*' | '!' | '|' | '>' | '\'' | '"' | '%' | '@' | '`'))
        || (matches!(first, Some('-' | '?' | ':')) && second.is_none_or(char::is_whitespace))
        || ["y", "n", "yes", "no", "on", "off", "<<", "="].iter().any(|word| s.eq_ignore_ascii_case(word))
        // a date (`2026-12-08`, with or without a time)
        || (bytes.len() >= 5 && bytes[..4].iter().all(u8::is_ascii_digit) && bytes[4] == b'-')
        // YAML 1.1 numbers (`1_000`, `1:30`, `0o17`, `0xFF`) and anything that looks like one
        || (bytes.first().is_some_and(u8::is_ascii_digit) && bytes.iter().all(|b| b.is_ascii_hexdigit() || b"_:.,+-xXoO".contains(b)))
}

/// The name of a variant as the tag `!name`; only letters, digits and `_ - .` are safe in a tag.
fn tag_name(variant: &str) -> Result<String> {
    if !variant.is_empty() && variant.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')) {
        Ok(variant.to_string())
    } else {
        Err(Error::message(format!("the variant name {variant:?} cannot be written as a YAML tag")))
    }
}

fn float_f32(v: f32) -> String {
    if v.is_finite() {
        format!("{v:?}")
    } else {
        float_text(f64::from(v))
    }
}

#[derive(Clone, Copy)]
struct Builder {
    depth: usize,
}

impl Builder {
    fn nested(self) -> Result<Builder> {
        if self.depth >= MAX_DEPTH {
            Err(Error::message("recursion limit exceeded while writing YAML".to_string()))
        } else {
            Ok(Builder { depth: self.depth + 1 })
        }
    }
}

struct SeqBuilder {
    inner: Builder,
    items: Vec<Node>,
    tag: Option<String>,
}

struct MapBuilder {
    inner: Builder,
    entries: Vec<(Node, Node)>,
    key: Option<Node>,
    tag: Option<String>,
}

fn scalar(text: impl Into<String>) -> Result<Node> {
    Ok(Node::Scalar(text.into()))
}

impl ser::Serializer for Builder {
    type Ok = Node;
    type Error = Error;
    type SerializeSeq = SeqBuilder;
    type SerializeTuple = SeqBuilder;
    type SerializeTupleStruct = SeqBuilder;
    type SerializeTupleVariant = SeqBuilder;
    type SerializeMap = MapBuilder;
    type SerializeStruct = MapBuilder;
    type SerializeStructVariant = MapBuilder;

    fn serialize_bool(self, v: bool) -> Result<Node> {
        scalar(if v { "true" } else { "false" })
    }

    fn serialize_i8(self, v: i8) -> Result<Node> {
        scalar(v.to_string())
    }

    fn serialize_i16(self, v: i16) -> Result<Node> {
        scalar(v.to_string())
    }

    fn serialize_i32(self, v: i32) -> Result<Node> {
        scalar(v.to_string())
    }

    fn serialize_i64(self, v: i64) -> Result<Node> {
        scalar(v.to_string())
    }

    fn serialize_i128(self, v: i128) -> Result<Node> {
        scalar(v.to_string())
    }

    fn serialize_u8(self, v: u8) -> Result<Node> {
        scalar(v.to_string())
    }

    fn serialize_u16(self, v: u16) -> Result<Node> {
        scalar(v.to_string())
    }

    fn serialize_u32(self, v: u32) -> Result<Node> {
        scalar(v.to_string())
    }

    fn serialize_u64(self, v: u64) -> Result<Node> {
        scalar(v.to_string())
    }

    fn serialize_u128(self, v: u128) -> Result<Node> {
        scalar(v.to_string())
    }

    fn serialize_f32(self, v: f32) -> Result<Node> {
        scalar(float_f32(v))
    }

    fn serialize_f64(self, v: f64) -> Result<Node> {
        scalar(float_text(v))
    }

    fn serialize_char(self, v: char) -> Result<Node> {
        scalar(render_str(&v.to_string()))
    }

    fn serialize_str(self, v: &str) -> Result<Node> {
        scalar(render_str(v))
    }

    fn serialize_bytes(self, _v: &[u8]) -> Result<Node> {
        Err(Error::bytes_unsupported())
    }

    fn serialize_none(self) -> Result<Node> {
        scalar("null")
    }

    fn serialize_some<T: ?Sized + Serialize>(self, value: &T) -> Result<Node> {
        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<Node> {
        scalar("null")
    }

    fn serialize_unit_struct(self, _name: &'static str) -> Result<Node> {
        scalar("null")
    }

    fn serialize_unit_variant(self, _name: &'static str, _index: u32, variant: &'static str) -> Result<Node> {
        scalar(render_str(variant))
    }

    fn serialize_newtype_struct<T: ?Sized + Serialize>(self, _name: &'static str, value: &T) -> Result<Node> {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: ?Sized + Serialize>(self, _name: &'static str, _index: u32, variant: &'static str, value: &T) -> Result<Node> {
        let tag = tag_name(variant)?;
        match value.serialize(self.nested()?)? {
            Node::Tagged(..) => Err(Error::nested_enum()),
            inner => Ok(Node::Tagged(tag, Box::new(inner))),
        }
    }

    fn serialize_seq(self, len: Option<usize>) -> Result<SeqBuilder> {
        Ok(SeqBuilder { inner: self.nested()?, items: Vec::with_capacity(len.unwrap_or(0).min(1024)), tag: None })
    }

    fn serialize_tuple(self, len: usize) -> Result<SeqBuilder> {
        self.serialize_seq(Some(len))
    }

    fn serialize_tuple_struct(self, _name: &'static str, len: usize) -> Result<SeqBuilder> {
        self.serialize_seq(Some(len))
    }

    fn serialize_tuple_variant(self, _name: &'static str, _index: u32, variant: &'static str, len: usize) -> Result<SeqBuilder> {
        let tag = tag_name(variant)?;
        let mut seq = self.serialize_seq(Some(len))?;
        seq.tag = Some(tag);
        Ok(seq)
    }

    fn serialize_map(self, len: Option<usize>) -> Result<MapBuilder> {
        Ok(MapBuilder { inner: self.nested()?, entries: Vec::with_capacity(len.unwrap_or(0).min(1024)), key: None, tag: None })
    }

    fn serialize_struct(self, _name: &'static str, len: usize) -> Result<MapBuilder> {
        self.serialize_map(Some(len))
    }

    fn serialize_struct_variant(self, _name: &'static str, _index: u32, variant: &'static str, len: usize) -> Result<MapBuilder> {
        let tag = tag_name(variant)?;
        let mut map = self.serialize_map(Some(len))?;
        map.tag = Some(tag);
        Ok(map)
    }
}

impl SeqBuilder {
    fn push<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<()> {
        self.items.push(value.serialize(self.inner)?);
        Ok(())
    }

    fn finish(self) -> Result<Node> {
        let seq = Node::Seq(self.items);
        Ok(match self.tag {
            Some(tag) => Node::Tagged(tag, Box::new(seq)),
            None => seq,
        })
    }
}

impl ser::SerializeSeq for SeqBuilder {
    type Ok = Node;
    type Error = Error;

    fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<()> {
        self.push(value)
    }

    fn end(self) -> Result<Node> {
        self.finish()
    }
}

impl ser::SerializeTuple for SeqBuilder {
    type Ok = Node;
    type Error = Error;

    fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<()> {
        self.push(value)
    }

    fn end(self) -> Result<Node> {
        self.finish()
    }
}

impl ser::SerializeTupleStruct for SeqBuilder {
    type Ok = Node;
    type Error = Error;

    fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<()> {
        self.push(value)
    }

    fn end(self) -> Result<Node> {
        self.finish()
    }
}

impl ser::SerializeTupleVariant for SeqBuilder {
    type Ok = Node;
    type Error = Error;

    fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<()> {
        self.push(value)
    }

    fn end(self) -> Result<Node> {
        self.finish()
    }
}

impl MapBuilder {
    fn finish(self) -> Result<Node> {
        let map = Node::Map(self.entries);
        Ok(match self.tag {
            Some(tag) => Node::Tagged(tag, Box::new(map)),
            None => map,
        })
    }

    fn field<T: ?Sized + Serialize>(&mut self, key: &'static str, value: &T) -> Result<()> {
        let value = value.serialize(self.inner)?;
        self.entries.push((Node::Scalar(render_str(key)), value));
        Ok(())
    }
}

impl ser::SerializeMap for MapBuilder {
    type Ok = Node;
    type Error = Error;

    fn serialize_key<T: ?Sized + Serialize>(&mut self, key: &T) -> Result<()> {
        self.key = Some(key.serialize(self.inner)?);
        Ok(())
    }

    fn serialize_value<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<()> {
        let key = self.key.take().ok_or_else(|| Error::message("a map value without a key".to_string()))?;
        let value = value.serialize(self.inner)?;
        self.entries.push((key, value));
        Ok(())
    }

    fn end(self) -> Result<Node> {
        self.finish()
    }
}

impl ser::SerializeStruct for MapBuilder {
    type Ok = Node;
    type Error = Error;

    fn serialize_field<T: ?Sized + Serialize>(&mut self, key: &'static str, value: &T) -> Result<()> {
        self.field(key, value)
    }

    fn end(self) -> Result<Node> {
        self.finish()
    }
}

impl ser::SerializeStructVariant for MapBuilder {
    type Ok = Node;
    type Error = Error;

    fn serialize_field<T: ?Sized + Serialize>(&mut self, key: &'static str, value: &T) -> Result<()> {
        self.field(key, value)
    }

    fn end(self) -> Result<Node> {
        self.finish()
    }
}
