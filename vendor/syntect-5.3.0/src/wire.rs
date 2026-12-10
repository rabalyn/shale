//! The byte format of syntect's dumps, written and read here instead of by the `bincode` crate
//! (RUSTSEC-2025-0141: `bincode` 1.3 is unmaintained). Shale's change, not part of the published crate.
//!
//! It is the format that `bincode::serialize_into` and `bincode::deserialize_from` of the 1.3 series
//! produce and accept with their default options, because the dumps that `two-face` ships were written
//! that way:
//!
//! * integers have their full width, little endian (`u8` and `i8` one byte, `usize` and `isize` are
//!   written as `u64`/`i64` by serde), `f32` and `f64` are their IEEE bits, little endian
//! * `bool` is one byte, 0 or 1; `char` is its UTF-8 encoding (one to four bytes)
//! * a string, a byte string, a sequence and a map are a `u64` length (bytes, elements, pairs) and the
//!   content; a tuple, a struct and a unit have no length (their elements follow one by one)
//! * an `Option` is a `u8` tag (0 none, 1 some) and the value; an enum is the `u32` index of the variant
//!   and its fields
//! * no limit on the size, and bytes after the value are not an error
//!
//! Only what serde's data model needs for this: `deserialize_any`, `deserialize_identifier` and
//! `deserialize_ignored_any` are errors, as in `bincode`. The data is read from a file or from the
//! program itself and is not trusted more than that: a length that is read is never trusted for an
//! allocation (bytes are taken in steps of at most 64 KiB as they arrive, and serde caps what a
//! sequence reserves from its size hint), values nest at most 128 deep, and a broken dump is an
//! `Err`, never a panic. There is no `unsafe` code in this module.

use std::fmt;
use std::io;

/// The error of reading or writing a dump: the same type and variants as `bincode::Error`.
pub type Error = Box<ErrorKind>;

/// The result of reading or writing a dump.
pub type Result<T> = std::result::Result<T, Error>;

/// The kind of error that can happen while reading or writing a dump: the variants of
/// `bincode::ErrorKind` (1.3), so code that matched on them still reads the same.
#[derive(Debug)]
pub enum ErrorKind {
    /// The reader or the writer failed (or the data ended too early).
    Io(io::Error),
    /// A string is not valid UTF-8.
    InvalidUtf8Encoding(std::str::Utf8Error),
    /// A `bool` is neither 0 nor 1.
    InvalidBoolEncoding(u8),
    /// A `char` is not valid UTF-8.
    InvalidCharEncoding,
    /// The tag of an `Option` is neither 0 nor 1.
    InvalidTagEncoding(usize),
    /// The type asked for `deserialize_any`, which the format cannot answer.
    DeserializeAnyNotSupported,
    /// A size limit was reached (this format has none; kept for the variants of `bincode`).
    SizeLimit,
    /// A sequence or a map of unknown length cannot be written.
    SequenceMustHaveLength,
    /// Another error, with a message (from serde, or the nesting limit, or a length that does not fit).
    Custom(String),
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ErrorKind::Io(e) => write!(f, "io error: {e}"),
            ErrorKind::InvalidUtf8Encoding(e) => write!(f, "string is not valid utf8: {e}"),
            ErrorKind::InvalidBoolEncoding(b) => {
                write!(f, "invalid u8 while decoding bool, expected 0 or 1, found {b}")
            }
            ErrorKind::InvalidCharEncoding => f.write_str("char is not valid"),
            ErrorKind::InvalidTagEncoding(t) => {
                write!(f, "tag for enum is not valid, found {t}")
            }
            ErrorKind::DeserializeAnyNotSupported => {
                f.write_str("this format does not support serde::Deserializer::deserialize_any")
            }
            ErrorKind::SizeLimit => f.write_str("the size limit has been reached"),
            ErrorKind::SequenceMustHaveLength => f.write_str(
                "sequences and maps must have a length that is known before they are written",
            ),
            ErrorKind::Custom(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for ErrorKind {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ErrorKind::Io(e) => Some(e),
            ErrorKind::InvalidUtf8Encoding(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for Box<ErrorKind> {
    fn from(e: io::Error) -> Self {
        Box::new(ErrorKind::Io(e))
    }
}

#[cfg(feature = "dump-load")]
impl serde::de::Error for Box<ErrorKind> {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Box::new(ErrorKind::Custom(msg.to_string()))
    }
}

#[cfg(feature = "dump-create")]
impl serde::ser::Error for Box<ErrorKind> {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Box::new(ErrorKind::Custom(msg.to_string()))
    }
}

// ---- writing ----

/// Writes `value` to `writer` in the format of this module (`bincode::serialize_into`).
#[cfg(feature = "dump-create")]
pub(crate) fn serialize_into<W: io::Write, T: ?Sized + serde::Serialize>(
    writer: W,
    value: &T,
) -> Result<()> {
    let mut serializer = Serializer { writer };
    value.serialize(&mut serializer)
}

#[cfg(feature = "dump-create")]
struct Serializer<W> {
    writer: W,
}

#[cfg(feature = "dump-create")]
impl<W: io::Write> Serializer<W> {
    fn put(&mut self, bytes: &[u8]) -> Result<()> {
        self.writer.write_all(bytes)?;
        Ok(())
    }

    fn put_len(&mut self, len: usize) -> Result<()> {
        self.put(&(len as u64).to_le_bytes())
    }
}

#[cfg(feature = "dump-create")]
struct Compound<'a, W> {
    ser: &'a mut Serializer<W>,
}

#[cfg(feature = "dump-create")]
impl<'a, W: io::Write> serde::Serializer for &'a mut Serializer<W> {
    type Ok = ();
    type Error = Error;
    type SerializeSeq = Compound<'a, W>;
    type SerializeTuple = Compound<'a, W>;
    type SerializeTupleStruct = Compound<'a, W>;
    type SerializeTupleVariant = Compound<'a, W>;
    type SerializeMap = Compound<'a, W>;
    type SerializeStruct = Compound<'a, W>;
    type SerializeStructVariant = Compound<'a, W>;

    fn serialize_bool(self, v: bool) -> Result<()> {
        self.put(&[u8::from(v)])
    }

    fn serialize_i8(self, v: i8) -> Result<()> {
        self.put(&v.to_le_bytes())
    }

    fn serialize_i16(self, v: i16) -> Result<()> {
        self.put(&v.to_le_bytes())
    }

    fn serialize_i32(self, v: i32) -> Result<()> {
        self.put(&v.to_le_bytes())
    }

    fn serialize_i64(self, v: i64) -> Result<()> {
        self.put(&v.to_le_bytes())
    }

    fn serialize_i128(self, v: i128) -> Result<()> {
        self.put(&v.to_le_bytes())
    }

    fn serialize_u8(self, v: u8) -> Result<()> {
        self.put(&[v])
    }

    fn serialize_u16(self, v: u16) -> Result<()> {
        self.put(&v.to_le_bytes())
    }

    fn serialize_u32(self, v: u32) -> Result<()> {
        self.put(&v.to_le_bytes())
    }

    fn serialize_u64(self, v: u64) -> Result<()> {
        self.put(&v.to_le_bytes())
    }

    fn serialize_u128(self, v: u128) -> Result<()> {
        self.put(&v.to_le_bytes())
    }

    fn serialize_f32(self, v: f32) -> Result<()> {
        self.put(&v.to_le_bytes())
    }

    fn serialize_f64(self, v: f64) -> Result<()> {
        self.put(&v.to_le_bytes())
    }

    fn serialize_char(self, v: char) -> Result<()> {
        let mut buf = [0u8; 4];
        let encoded = v.encode_utf8(&mut buf);
        self.put(encoded.as_bytes())
    }

    fn serialize_str(self, v: &str) -> Result<()> {
        self.put_len(v.len())?;
        self.put(v.as_bytes())
    }

    fn serialize_bytes(self, v: &[u8]) -> Result<()> {
        self.put_len(v.len())?;
        self.put(v)
    }

    fn serialize_none(self) -> Result<()> {
        self.put(&[0])
    }

    fn serialize_some<T: ?Sized + serde::Serialize>(self, value: &T) -> Result<()> {
        self.put(&[1])?;
        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<()> {
        Ok(())
    }

    fn serialize_unit_struct(self, _name: &'static str) -> Result<()> {
        Ok(())
    }

    fn serialize_unit_variant(
        self,
        _name: &'static str,
        variant_index: u32,
        _variant: &'static str,
    ) -> Result<()> {
        self.put(&variant_index.to_le_bytes())
    }

    fn serialize_newtype_struct<T: ?Sized + serde::Serialize>(
        self,
        _name: &'static str,
        value: &T,
    ) -> Result<()> {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: ?Sized + serde::Serialize>(
        self,
        _name: &'static str,
        variant_index: u32,
        _variant: &'static str,
        value: &T,
    ) -> Result<()> {
        self.put(&variant_index.to_le_bytes())?;
        value.serialize(self)
    }

    fn serialize_seq(self, len: Option<usize>) -> Result<Compound<'a, W>> {
        let len = len.ok_or(ErrorKind::SequenceMustHaveLength)?;
        self.put_len(len)?;
        Ok(Compound { ser: self })
    }

    fn serialize_tuple(self, _len: usize) -> Result<Compound<'a, W>> {
        Ok(Compound { ser: self })
    }

    fn serialize_tuple_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<Compound<'a, W>> {
        Ok(Compound { ser: self })
    }

    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        variant_index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Compound<'a, W>> {
        self.put(&variant_index.to_le_bytes())?;
        Ok(Compound { ser: self })
    }

    fn serialize_map(self, len: Option<usize>) -> Result<Compound<'a, W>> {
        let len = len.ok_or(ErrorKind::SequenceMustHaveLength)?;
        self.put_len(len)?;
        Ok(Compound { ser: self })
    }

    fn serialize_struct(self, _name: &'static str, _len: usize) -> Result<Compound<'a, W>> {
        Ok(Compound { ser: self })
    }

    fn serialize_struct_variant(
        self,
        _name: &'static str,
        variant_index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Compound<'a, W>> {
        self.put(&variant_index.to_le_bytes())?;
        Ok(Compound { ser: self })
    }

    fn is_human_readable(&self) -> bool {
        false
    }
}

#[cfg(feature = "dump-create")]
impl<W: io::Write> serde::ser::SerializeSeq for Compound<'_, W> {
    type Ok = ();
    type Error = Error;

    fn serialize_element<T: ?Sized + serde::Serialize>(&mut self, value: &T) -> Result<()> {
        value.serialize(&mut *self.ser)
    }

    fn end(self) -> Result<()> {
        Ok(())
    }
}

#[cfg(feature = "dump-create")]
impl<W: io::Write> serde::ser::SerializeTuple for Compound<'_, W> {
    type Ok = ();
    type Error = Error;

    fn serialize_element<T: ?Sized + serde::Serialize>(&mut self, value: &T) -> Result<()> {
        value.serialize(&mut *self.ser)
    }

    fn end(self) -> Result<()> {
        Ok(())
    }
}

#[cfg(feature = "dump-create")]
impl<W: io::Write> serde::ser::SerializeTupleStruct for Compound<'_, W> {
    type Ok = ();
    type Error = Error;

    fn serialize_field<T: ?Sized + serde::Serialize>(&mut self, value: &T) -> Result<()> {
        value.serialize(&mut *self.ser)
    }

    fn end(self) -> Result<()> {
        Ok(())
    }
}

#[cfg(feature = "dump-create")]
impl<W: io::Write> serde::ser::SerializeTupleVariant for Compound<'_, W> {
    type Ok = ();
    type Error = Error;

    fn serialize_field<T: ?Sized + serde::Serialize>(&mut self, value: &T) -> Result<()> {
        value.serialize(&mut *self.ser)
    }

    fn end(self) -> Result<()> {
        Ok(())
    }
}

#[cfg(feature = "dump-create")]
impl<W: io::Write> serde::ser::SerializeMap for Compound<'_, W> {
    type Ok = ();
    type Error = Error;

    fn serialize_key<T: ?Sized + serde::Serialize>(&mut self, key: &T) -> Result<()> {
        key.serialize(&mut *self.ser)
    }

    fn serialize_value<T: ?Sized + serde::Serialize>(&mut self, value: &T) -> Result<()> {
        value.serialize(&mut *self.ser)
    }

    fn end(self) -> Result<()> {
        Ok(())
    }
}

#[cfg(feature = "dump-create")]
impl<W: io::Write> serde::ser::SerializeStruct for Compound<'_, W> {
    type Ok = ();
    type Error = Error;

    fn serialize_field<T: ?Sized + serde::Serialize>(
        &mut self,
        _key: &'static str,
        value: &T,
    ) -> Result<()> {
        value.serialize(&mut *self.ser)
    }

    fn end(self) -> Result<()> {
        Ok(())
    }
}

#[cfg(feature = "dump-create")]
impl<W: io::Write> serde::ser::SerializeStructVariant for Compound<'_, W> {
    type Ok = ();
    type Error = Error;

    fn serialize_field<T: ?Sized + serde::Serialize>(
        &mut self,
        _key: &'static str,
        value: &T,
    ) -> Result<()> {
        value.serialize(&mut *self.ser)
    }

    fn end(self) -> Result<()> {
        Ok(())
    }
}

// ---- reading ----

/// How many bytes of a string or a byte string are taken in one step: what a length from the data can
/// make the reader reserve beyond what has actually arrived.
#[cfg(feature = "dump-load")]
const READ_STEP: usize = 1 << 16;

/// How deep values may nest (sequences in structures in sequences ...); the types of syntect nest
/// a handful of levels.
#[cfg(feature = "dump-load")]
const MAX_DEPTH: u32 = 128;

/// Reads a value of type `T` from `reader` in the format of this module (`bincode::deserialize_from`).
/// Bytes after the value are left alone. Reads are many and small: give it a buffered reader.
#[cfg(feature = "dump-load")]
pub(crate) fn deserialize_from<R: io::Read, T: serde::de::DeserializeOwned>(reader: R) -> Result<T> {
    let mut deserializer = Deserializer {
        reader,
        scratch: Vec::new(),
        depth: 0,
    };
    T::deserialize(&mut deserializer)
}

#[cfg(feature = "dump-load")]
struct Deserializer<R> {
    reader: R,
    /// The bytes of the last string, kept to reuse its memory.
    scratch: Vec<u8>,
    depth: u32,
}

/// Reads exactly `len` bytes into `buf` (which is emptied first). The buffer grows in steps of
/// `READ_STEP` as the bytes come in, so a `len` that is far more than the data holds is an
/// `UnexpectedEof` error after at most one step of memory, not an allocation of `len` bytes.
#[cfg(feature = "dump-load")]
fn read_into<R: io::Read>(reader: &mut R, buf: &mut Vec<u8>, len: usize) -> Result<()> {
    buf.clear();
    let mut done = 0;
    while done < len {
        let step = (len - done).min(READ_STEP);
        buf.resize(done + step, 0);
        reader.read_exact(&mut buf[done..])?;
        done += step;
    }
    Ok(())
}

/// The length of the UTF-8 sequence that starts with `first`, 0 for a byte that starts none.
#[cfg(feature = "dump-load")]
fn utf8_width(first: u8) -> usize {
    match first {
        0x00..=0x7F => 1,
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => 0,
    }
}

#[cfg(feature = "dump-load")]
impl<R: io::Read> Deserializer<R> {
    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut bytes = [0u8; N];
        self.reader.read_exact(&mut bytes)?;
        Ok(bytes)
    }

    fn read_len(&mut self) -> Result<usize> {
        let len = u64::from_le_bytes(self.array()?);
        usize::try_from(len).map_err(|_| {
            Box::new(ErrorKind::Custom(format!(
                "invalid size {len}: sizes must fit in a usize (0 to {})",
                usize::MAX
            )))
        })
    }

    /// Runs `f` one level deeper, or fails when values nest too deep.
    fn nested<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.depth >= MAX_DEPTH {
            return Err(Box::new(ErrorKind::Custom(
                "values nest too deep".to_owned(),
            )));
        }
        self.depth += 1;
        let result = f(self);
        self.depth -= 1;
        result
    }
}

#[cfg(feature = "dump-load")]
macro_rules! read_int {
    ($method:ident, $visit:ident, $ty:ty) => {
        fn $method<V: serde::de::Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
            visitor.$visit(<$ty>::from_le_bytes(self.array()?))
        }
    };
}

#[cfg(feature = "dump-load")]
impl<'de, 'a, R: io::Read> serde::Deserializer<'de> for &'a mut Deserializer<R> {
    type Error = Error;

    fn deserialize_any<V: serde::de::Visitor<'de>>(self, _visitor: V) -> Result<V::Value> {
        Err(ErrorKind::DeserializeAnyNotSupported.into())
    }

    fn deserialize_bool<V: serde::de::Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        match self.array::<1>()?[0] {
            0 => visitor.visit_bool(false),
            1 => visitor.visit_bool(true),
            other => Err(ErrorKind::InvalidBoolEncoding(other).into()),
        }
    }

    read_int!(deserialize_i8, visit_i8, i8);
    read_int!(deserialize_i16, visit_i16, i16);
    read_int!(deserialize_i32, visit_i32, i32);
    read_int!(deserialize_i64, visit_i64, i64);
    read_int!(deserialize_i128, visit_i128, i128);
    read_int!(deserialize_u8, visit_u8, u8);
    read_int!(deserialize_u16, visit_u16, u16);
    read_int!(deserialize_u32, visit_u32, u32);
    read_int!(deserialize_u64, visit_u64, u64);
    read_int!(deserialize_u128, visit_u128, u128);
    read_int!(deserialize_f32, visit_f32, f32);
    read_int!(deserialize_f64, visit_f64, f64);

    fn deserialize_char<V: serde::de::Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        let mut buf = [0u8; 4];
        self.reader.read_exact(&mut buf[..1])?;
        let width = utf8_width(buf[0]);
        if width == 0 {
            return Err(ErrorKind::InvalidCharEncoding.into());
        }
        if width > 1 && self.reader.read_exact(&mut buf[1..width]).is_err() {
            return Err(ErrorKind::InvalidCharEncoding.into());
        }
        match std::str::from_utf8(&buf[..width])
            .ok()
            .and_then(|s| s.chars().next())
        {
            Some(c) => visitor.visit_char(c),
            None => Err(ErrorKind::InvalidCharEncoding.into()),
        }
    }

    fn deserialize_str<V: serde::de::Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        let len = self.read_len()?;
        read_into(&mut self.reader, &mut self.scratch, len)?;
        match std::str::from_utf8(&self.scratch) {
            Ok(s) => visitor.visit_str(s),
            Err(e) => Err(ErrorKind::InvalidUtf8Encoding(e).into()),
        }
    }

    fn deserialize_string<V: serde::de::Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        let len = self.read_len()?;
        let mut bytes = Vec::new();
        read_into(&mut self.reader, &mut bytes, len)?;
        match String::from_utf8(bytes) {
            Ok(s) => visitor.visit_string(s),
            Err(e) => Err(ErrorKind::InvalidUtf8Encoding(e.utf8_error()).into()),
        }
    }

    fn deserialize_bytes<V: serde::de::Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        let len = self.read_len()?;
        read_into(&mut self.reader, &mut self.scratch, len)?;
        visitor.visit_bytes(&self.scratch)
    }

    fn deserialize_byte_buf<V: serde::de::Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        let len = self.read_len()?;
        let mut bytes = Vec::new();
        read_into(&mut self.reader, &mut bytes, len)?;
        visitor.visit_byte_buf(bytes)
    }

    fn deserialize_option<V: serde::de::Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        match self.array::<1>()?[0] {
            0 => visitor.visit_none(),
            1 => self.nested(|de| visitor.visit_some(de)),
            other => Err(ErrorKind::InvalidTagEncoding(usize::from(other)).into()),
        }
    }

    fn deserialize_unit<V: serde::de::Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        visitor.visit_unit()
    }

    fn deserialize_unit_struct<V: serde::de::Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value> {
        visitor.visit_unit()
    }

    fn deserialize_newtype_struct<V: serde::de::Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value> {
        self.nested(|de| visitor.visit_newtype_struct(de))
    }

    fn deserialize_seq<V: serde::de::Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        let len = self.read_len()?;
        serde::Deserializer::deserialize_tuple(self, len, visitor)
    }

    fn deserialize_tuple<V: serde::de::Visitor<'de>>(
        self,
        len: usize,
        visitor: V,
    ) -> Result<V::Value> {
        self.nested(|de| visitor.visit_seq(Counted { de, left: len }))
    }

    fn deserialize_tuple_struct<V: serde::de::Visitor<'de>>(
        self,
        _name: &'static str,
        len: usize,
        visitor: V,
    ) -> Result<V::Value> {
        serde::Deserializer::deserialize_tuple(self, len, visitor)
    }

    fn deserialize_map<V: serde::de::Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        let len = self.read_len()?;
        self.nested(|de| visitor.visit_map(Counted { de, left: len }))
    }

    fn deserialize_struct<V: serde::de::Visitor<'de>>(
        self,
        _name: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value> {
        serde::Deserializer::deserialize_tuple(self, fields.len(), visitor)
    }

    fn deserialize_enum<V: serde::de::Visitor<'de>>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value> {
        self.nested(|de| visitor.visit_enum(de))
    }

    fn deserialize_identifier<V: serde::de::Visitor<'de>>(self, _visitor: V) -> Result<V::Value> {
        Err(serde::de::Error::custom(
            "this format does not support Deserializer::deserialize_identifier",
        ))
    }

    fn deserialize_ignored_any<V: serde::de::Visitor<'de>>(self, _visitor: V) -> Result<V::Value> {
        Err(serde::de::Error::custom(
            "this format does not support Deserializer::deserialize_ignored_any",
        ))
    }

    fn is_human_readable(&self) -> bool {
        false
    }
}

/// The elements of a tuple, a structure or a sequence, and the pairs of a map: `left` more of them.
#[cfg(feature = "dump-load")]
struct Counted<'a, R> {
    de: &'a mut Deserializer<R>,
    left: usize,
}

#[cfg(feature = "dump-load")]
impl<'de, R: io::Read> serde::de::SeqAccess<'de> for Counted<'_, R> {
    type Error = Error;

    fn next_element_seed<T: serde::de::DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>> {
        if self.left == 0 {
            return Ok(None);
        }
        self.left -= 1;
        seed.deserialize(&mut *self.de).map(Some)
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.left)
    }
}

#[cfg(feature = "dump-load")]
impl<'de, R: io::Read> serde::de::MapAccess<'de> for Counted<'_, R> {
    type Error = Error;

    fn next_key_seed<K: serde::de::DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>> {
        if self.left == 0 {
            return Ok(None);
        }
        self.left -= 1;
        seed.deserialize(&mut *self.de).map(Some)
    }

    fn next_value_seed<V: serde::de::DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value> {
        seed.deserialize(&mut *self.de)
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.left)
    }
}

#[cfg(feature = "dump-load")]
impl<'de, 'a, R: io::Read> serde::de::EnumAccess<'de> for &'a mut Deserializer<R> {
    type Error = Error;
    type Variant = Self;

    fn variant_seed<V: serde::de::DeserializeSeed<'de>>(
        self,
        seed: V,
    ) -> Result<(V::Value, Self)> {
        use serde::de::IntoDeserializer;
        let index = u32::from_le_bytes(self.array()?);
        let value: Result<V::Value> = seed.deserialize(index.into_deserializer());
        Ok((value?, self))
    }
}

#[cfg(feature = "dump-load")]
impl<'de, 'a, R: io::Read> serde::de::VariantAccess<'de> for &'a mut Deserializer<R> {
    type Error = Error;

    fn unit_variant(self) -> Result<()> {
        Ok(())
    }

    fn newtype_variant_seed<T: serde::de::DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value> {
        seed.deserialize(self)
    }

    fn tuple_variant<V: serde::de::Visitor<'de>>(self, len: usize, visitor: V) -> Result<V::Value> {
        serde::Deserializer::deserialize_tuple(self, len, visitor)
    }

    fn struct_variant<V: serde::de::Visitor<'de>>(
        self,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value> {
        serde::Deserializer::deserialize_tuple(self, fields.len(), visitor)
    }
}
