//! The serde `Deserializer` over the list of events. The behaviour follows serde_yaml 0.9.34, whose `de.rs` this is ported from
//! (c) David Tolnay, MIT OR Apache-2.0: the same scalar rules, enums by tag, options, one document. What differs is on purpose:
//! no `panic!` on a broken event list (an error), a local tag does not make `deserialize_any` offer an enum (the tag is
//! ignored there, as Typst documents it), and the work of alias expansion is counted per node, not per jump.

use crate::error::{Error, Result};
use crate::load::{locate, Document, Event, Scalar, Style, Tag, MAX_DEPTH};
use crate::path::Path;
use crate::scalar::{parse_bool, parse_f64, parse_i128, parse_i64, parse_null, parse_u128, parse_u64, visit_string, visit_tagged_int, visit_untagged_scalar};
use saphyr_parser::Marker;
use serde::de::value::StrDeserializer;
use serde::de::{self, Deserialize, DeserializeSeed, Expected, IgnoredAny, Unexpected, Visitor};
use std::cell::Cell;
use std::fmt;

/// The work that alias expansion may do, per node of the text and per 64 bytes of text, plus a floor for small texts. A text without
/// aliases uses about one unit per node, so this is a repetition limit of 32 for the aliases of a real file.
const WORK_FACTOR: usize = 32;
const WORK_FLOOR: usize = 1_000_000;

impl Document<'_> {
    fn work_budget(&self) -> usize {
        WORK_FACTOR.saturating_mul(self.events.len() + self.text.len() / 64).saturating_add(WORK_FLOOR)
    }
}

/// Read one value of type `T` from the single document of `document`.
pub(crate) fn deserialize<'de, T: Deserialize<'de>>(document: &Document<'de>) -> Result<T> {
    let mut pos = 0;
    let work = Cell::new(0);
    let value = T::deserialize(&mut DeserializerFromEvents { document, pos: &mut pos, work: &work, budget: document.work_budget(), path: Path::Root, remaining_depth: MAX_DEPTH as u8, current_enum: None })?;
    if document.more_than_one {
        return Err(Error::more_than_one_document());
    }
    Ok(value)
}

struct DeserializerFromEvents<'de, 'document> {
    document: &'document Document<'de>,
    pos: &'document mut usize,
    work: &'document Cell<usize>,
    budget: usize,
    path: Path<'document>,
    remaining_depth: u8,
    current_enum: Option<CurrentEnum<'document>>,
}

#[derive(Copy, Clone)]
struct CurrentEnum<'document> {
    name: Option<&'static str>,
    tag: &'document str,
}

/// The tag that names a variant of an enum (`!Variant`).
fn local_tag(tag: &Option<Tag>) -> Option<&str> {
    match tag {
        Some(Tag::Local(name)) => Some(name),
        _ => None,
    }
}

fn broken() -> Error {
    Error::message("unexpected end of a collection".to_string())
}

impl<'de, 'document> DeserializerFromEvents<'de, 'document> {
    fn peek_event(&self) -> Result<&'document Event<'de>> {
        self.peek_event_mark().map(|(event, _mark)| event)
    }

    fn peek_event_mark(&self) -> Result<(&'document Event<'de>, Marker)> {
        match self.document.events.get(*self.pos) {
            Some((event, mark)) => Ok((event, *mark)),
            None => Err(Error::end_of_stream()),
        }
    }

    fn next_event_mark(&mut self) -> Result<(&'document Event<'de>, Marker)> {
        let (event, mark) = self.peek_event_mark()?;
        *self.pos += 1;
        self.current_enum = None;
        self.charge(1 + if let Event::Scalar(scalar) = event { scalar.value.len() / 64 } else { 0 })?;
        Ok((event, mark))
    }

    /// Count work; the limit makes an alias bomb an error.
    fn charge(&self, units: usize) -> Result<()> {
        let work = self.work.get().saturating_add(units);
        self.work.set(work);
        if work > self.budget {
            Err(Error::repetition_limit())
        } else {
            Ok(())
        }
    }

    fn jump<'anchor>(&'anchor mut self, pos: &'anchor mut usize) -> Result<DeserializerFromEvents<'de, 'anchor>> {
        self.charge(1)?;
        Ok(DeserializerFromEvents { document: self.document, pos, work: self.work, budget: self.budget, path: Path::Alias { parent: &self.path }, remaining_depth: self.remaining_depth, current_enum: None })
    }

    fn fix(&self, err: Error, mark: Marker) -> Error {
        err.fix_mark(|| locate(self.document.text, mark), self.path)
    }

    /// Skip the next node, whatever it holds (a loop with a counter, not a recursion).
    fn ignore_any(&mut self) -> Result<()> {
        let mut depth = 0usize;
        loop {
            match self.next_event_mark()?.0 {
                Event::Alias(_) | Event::Scalar(_) | Event::Void => {}
                Event::SequenceStart(_) | Event::MappingStart(_) => depth += 1,
                Event::SequenceEnd | Event::MappingEnd => depth = depth.checked_sub(1).ok_or_else(broken)?,
            }
            if depth == 0 {
                return Ok(());
            }
        }
    }

    fn visit_sequence<V: Visitor<'de>>(&mut self, visitor: V, mark: Marker) -> Result<V::Value> {
        let (value, len) = self.recursion_check(mark, |de| {
            let mut seq = SeqAccess { empty: false, de, len: 0 };
            let value = visitor.visit_seq(&mut seq)?;
            Ok((value, seq.len))
        })?;
        self.end_sequence(len)?;
        Ok(value)
    }

    fn visit_mapping<V: Visitor<'de>>(&mut self, visitor: V, mark: Marker) -> Result<V::Value> {
        let (value, len) = self.recursion_check(mark, |de| {
            let mut map = MapAccess { empty: false, de, len: 0, key: None };
            let value = visitor.visit_map(&mut map)?;
            Ok((value, map.len))
        })?;
        self.end_mapping(len)?;
        Ok(value)
    }

    fn end_sequence(&mut self, len: usize) -> Result<()> {
        let total = {
            let mut seq = SeqAccess { empty: false, de: self, len };
            while de::SeqAccess::next_element::<IgnoredAny>(&mut seq)?.is_some() {}
            seq.len
        };
        match self.next_event_mark()?.0 {
            Event::SequenceEnd | Event::Void => {}
            _ => return Err(broken()),
        }
        if total == len {
            Ok(())
        } else {
            struct ExpectedSeq(usize);
            impl Expected for ExpectedSeq {
                fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                    if self.0 == 1 {
                        write!(formatter, "sequence of 1 element")
                    } else {
                        write!(formatter, "sequence of {} elements", self.0)
                    }
                }
            }
            Err(de::Error::invalid_length(total, &ExpectedSeq(len)))
        }
    }

    fn end_mapping(&mut self, len: usize) -> Result<()> {
        let total = {
            let mut map = MapAccess { empty: false, de: self, len, key: None };
            while de::MapAccess::next_entry::<IgnoredAny, IgnoredAny>(&mut map)?.is_some() {}
            map.len
        };
        match self.next_event_mark()?.0 {
            Event::MappingEnd | Event::Void => {}
            _ => return Err(broken()),
        }
        if total == len {
            Ok(())
        } else {
            struct ExpectedMap(usize);
            impl Expected for ExpectedMap {
                fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                    if self.0 == 1 {
                        write!(formatter, "map containing 1 entry")
                    } else {
                        write!(formatter, "map containing {} entries", self.0)
                    }
                }
            }
            Err(de::Error::invalid_length(total, &ExpectedMap(len)))
        }
    }

    fn recursion_check<F: FnOnce(&mut Self) -> Result<T>, T>(&mut self, mark: Marker, f: F) -> Result<T> {
        let previous_depth = self.remaining_depth;
        self.remaining_depth = match previous_depth.checked_sub(1) {
            Some(depth) => depth,
            None => return Err(Error::recursion_limit(locate(self.document.text, mark))),
        };
        let result = f(self);
        self.remaining_depth = previous_depth;
        result
    }
}

struct SeqAccess<'de, 'document, 'seq> {
    empty: bool,
    de: &'seq mut DeserializerFromEvents<'de, 'document>,
    len: usize,
}

impl<'de> de::SeqAccess<'de> for SeqAccess<'de, '_, '_> {
    type Error = Error;

    fn next_element_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<Option<T::Value>> {
        if self.empty {
            return Ok(None);
        }
        match self.de.peek_event()? {
            Event::SequenceEnd | Event::Void => Ok(None),
            _ => {
                let mut element_de = DeserializerFromEvents {
                    document: self.de.document,
                    pos: self.de.pos,
                    work: self.de.work,
                    budget: self.de.budget,
                    path: Path::Seq { parent: &self.de.path, index: self.len },
                    remaining_depth: self.de.remaining_depth,
                    current_enum: None,
                };
                self.len += 1;
                seed.deserialize(&mut element_de).map(Some)
            }
        }
    }
}

struct MapAccess<'de, 'document, 'map> {
    empty: bool,
    de: &'map mut DeserializerFromEvents<'de, 'document>,
    len: usize,
    key: Option<&'document str>,
}

impl<'de> de::MapAccess<'de> for MapAccess<'de, '_, '_> {
    type Error = Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>> {
        if self.empty {
            return Ok(None);
        }
        match self.de.peek_event()? {
            Event::MappingEnd | Event::Void => Ok(None),
            Event::Scalar(scalar) => {
                self.len += 1;
                self.key = Some(&*scalar.value);
                seed.deserialize(&mut *self.de).map(Some)
            }
            _ => {
                self.len += 1;
                self.key = None;
                seed.deserialize(&mut *self.de).map(Some)
            }
        }
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value> {
        let mut value_de = DeserializerFromEvents {
            document: self.de.document,
            pos: self.de.pos,
            work: self.de.work,
            budget: self.de.budget,
            path: if let Some(key) = self.key { Path::Map { parent: &self.de.path, key } } else { Path::Unknown { parent: &self.de.path } },
            remaining_depth: self.de.remaining_depth,
            current_enum: None,
        };
        seed.deserialize(&mut value_de)
    }
}

struct EnumAccess<'de, 'document, 'variant> {
    de: &'variant mut DeserializerFromEvents<'de, 'document>,
    name: Option<&'static str>,
    tag: &'document str,
}

impl<'de, 'document, 'variant> de::EnumAccess<'de> for EnumAccess<'de, 'document, 'variant> {
    type Error = Error;
    type Variant = DeserializerFromEvents<'de, 'variant>;

    fn variant_seed<V: DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Self::Variant)> {
        let str_de = StrDeserializer::<Error>::new(self.tag);
        let variant = seed.deserialize(str_de)?;
        let visitor = DeserializerFromEvents {
            document: self.de.document,
            pos: self.de.pos,
            work: self.de.work,
            budget: self.de.budget,
            path: self.de.path,
            remaining_depth: self.de.remaining_depth,
            current_enum: Some(CurrentEnum { name: self.name, tag: self.tag }),
        };
        Ok((variant, visitor))
    }
}

impl<'de> de::VariantAccess<'de> for DeserializerFromEvents<'de, '_> {
    type Error = Error;

    fn unit_variant(mut self) -> Result<()> {
        Deserialize::deserialize(&mut self)
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(mut self, seed: T) -> Result<T::Value> {
        seed.deserialize(&mut self)
    }

    fn tuple_variant<V: Visitor<'de>>(mut self, _len: usize, visitor: V) -> Result<V::Value> {
        de::Deserializer::deserialize_seq(&mut self, visitor)
    }

    fn struct_variant<V: Visitor<'de>>(mut self, fields: &'static [&'static str], visitor: V) -> Result<V::Value> {
        de::Deserializer::deserialize_struct(&mut self, "", fields, visitor)
    }
}

struct UnitVariantAccess<'de, 'document, 'variant> {
    de: &'variant mut DeserializerFromEvents<'de, 'document>,
}

impl<'de> de::EnumAccess<'de> for UnitVariantAccess<'de, '_, '_> {
    type Error = Error;
    type Variant = Self;

    fn variant_seed<V: DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Self::Variant)> {
        Ok((seed.deserialize(&mut *self.de)?, self))
    }
}

impl<'de> de::VariantAccess<'de> for UnitVariantAccess<'de, '_, '_> {
    type Error = Error;

    fn unit_variant(self) -> Result<()> {
        Ok(())
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, _seed: T) -> Result<T::Value> {
        Err(de::Error::invalid_type(Unexpected::UnitVariant, &"newtype variant"))
    }

    fn tuple_variant<V: Visitor<'de>>(self, _len: usize, _visitor: V) -> Result<V::Value> {
        Err(de::Error::invalid_type(Unexpected::UnitVariant, &"tuple variant"))
    }

    fn struct_variant<V: Visitor<'de>>(self, _fields: &'static [&'static str], _visitor: V) -> Result<V::Value> {
        Err(de::Error::invalid_type(Unexpected::UnitVariant, &"struct variant"))
    }
}

fn visit_scalar<'de, V: Visitor<'de>>(visitor: V, scalar: &Scalar<'de>, tagged_already: bool) -> Result<V::Value> {
    let v: &str = &scalar.value;
    if let (Some(tag), false) = (&scalar.tag, tagged_already) {
        match tag {
            Tag::Bool => {
                return match parse_bool(v) {
                    Some(v) => visitor.visit_bool(v),
                    None => Err(de::Error::invalid_value(Unexpected::Str(v), &"a boolean")),
                }
            }
            Tag::Int => return visit_tagged_int(visitor, v),
            Tag::Float => {
                return match parse_f64(v) {
                    Some(v) => visitor.visit_f64(v),
                    None => Err(de::Error::invalid_value(Unexpected::Str(v), &"a float")),
                }
            }
            Tag::Null => {
                return if parse_null(v) { visitor.visit_unit() } else { Err(de::Error::invalid_value(Unexpected::Str(v), &"null")) };
            }
            Tag::Local(_) if scalar.style == Style::Plain => return visit_untagged_scalar(visitor, &scalar.value),
            Tag::Local(_) | Tag::Str => {}
        }
    } else if scalar.style == Style::Plain {
        return visit_untagged_scalar(visitor, &scalar.value);
    }
    visit_string(visitor, &scalar.value)
}

fn is_plain_or_tagged_literal_scalar(expected: Tag, scalar: &Scalar, tagged_already: bool) -> bool {
    match (scalar.style, &scalar.tag, tagged_already) {
        (Style::Plain, _, _) => true,
        (Style::Literal, Some(tag), false) => *tag == expected,
        _ => false,
    }
}

fn invalid_type(event: &Event, exp: &dyn Expected) -> Error {
    enum Void {}

    struct InvalidType<'a> {
        exp: &'a dyn Expected,
    }

    impl<'de> Visitor<'de> for InvalidType<'_> {
        type Value = Void;

        fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
            self.exp.fmt(formatter)
        }
    }

    match event {
        Event::Scalar(scalar) => match visit_scalar(InvalidType { exp }, scalar, false) {
            Ok(void) => match void {},
            Err(invalid_type) => invalid_type,
        },
        Event::SequenceStart(_) => de::Error::invalid_type(Unexpected::Seq, exp),
        Event::MappingStart(_) => de::Error::invalid_type(Unexpected::Map, exp),
        Event::Void => Error::end_of_stream(),
        Event::Alias(_) | Event::SequenceEnd | Event::MappingEnd => broken(),
    }
}

impl<'de> de::Deserializer<'de> for &mut DeserializerFromEvents<'de, '_> {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        let tagged_already = self.current_enum.is_some();
        let (next, mark) = self.next_event_mark()?;
        match next {
            Event::Alias(mut pos) => self.jump(&mut pos)?.deserialize_any(visitor),
            Event::Scalar(scalar) => visit_scalar(visitor, scalar, tagged_already),
            Event::SequenceStart(_) => self.visit_sequence(visitor, mark),
            Event::MappingStart(_) => self.visit_mapping(visitor, mark),
            Event::SequenceEnd | Event::MappingEnd => Err(broken()),
            Event::Void => visitor.visit_none(),
        }
        // the serde errors have no place yet: this is the node they belong to
        .map_err(|err| self.fix(err, mark))
    }

    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        let tagged_already = self.current_enum.is_some();
        let (next, mark) = self.next_event_mark()?;
        match next {
            Event::Alias(mut pos) => self.jump(&mut pos)?.deserialize_bool(visitor),
            Event::Scalar(scalar) if is_plain_or_tagged_literal_scalar(Tag::Bool, scalar, tagged_already) => match parse_bool(&scalar.value) {
                Some(boolean) => visitor.visit_bool(boolean),
                None => Err(invalid_type(next, &visitor)),
            },
            _ => Err(invalid_type(next, &visitor)),
        }
        .map_err(|err| self.fix(err, mark))
    }

    fn deserialize_i8<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        self.deserialize_i64(visitor)
    }

    fn deserialize_i16<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        self.deserialize_i64(visitor)
    }

    fn deserialize_i32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        self.deserialize_i64(visitor)
    }

    fn deserialize_i64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        let tagged_already = self.current_enum.is_some();
        let (next, mark) = self.next_event_mark()?;
        match next {
            Event::Alias(mut pos) => self.jump(&mut pos)?.deserialize_i64(visitor),
            Event::Scalar(scalar) if is_plain_or_tagged_literal_scalar(Tag::Int, scalar, tagged_already) => match parse_i64(&scalar.value) {
                Some(int) => visitor.visit_i64(int),
                None => Err(invalid_type(next, &visitor)),
            },
            _ => Err(invalid_type(next, &visitor)),
        }
        .map_err(|err| self.fix(err, mark))
    }

    fn deserialize_i128<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        let tagged_already = self.current_enum.is_some();
        let (next, mark) = self.next_event_mark()?;
        match next {
            Event::Alias(mut pos) => self.jump(&mut pos)?.deserialize_i128(visitor),
            Event::Scalar(scalar) if is_plain_or_tagged_literal_scalar(Tag::Int, scalar, tagged_already) => match parse_i128(&scalar.value) {
                Some(int) => visitor.visit_i128(int),
                None => Err(invalid_type(next, &visitor)),
            },
            _ => Err(invalid_type(next, &visitor)),
        }
        .map_err(|err| self.fix(err, mark))
    }

    fn deserialize_u8<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        self.deserialize_u64(visitor)
    }

    fn deserialize_u16<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        self.deserialize_u64(visitor)
    }

    fn deserialize_u32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        self.deserialize_u64(visitor)
    }

    fn deserialize_u64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        let tagged_already = self.current_enum.is_some();
        let (next, mark) = self.next_event_mark()?;
        match next {
            Event::Alias(mut pos) => self.jump(&mut pos)?.deserialize_u64(visitor),
            Event::Scalar(scalar) if is_plain_or_tagged_literal_scalar(Tag::Int, scalar, tagged_already) => match parse_u64(&scalar.value) {
                Some(int) => visitor.visit_u64(int),
                None => Err(invalid_type(next, &visitor)),
            },
            _ => Err(invalid_type(next, &visitor)),
        }
        .map_err(|err| self.fix(err, mark))
    }

    fn deserialize_u128<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        let tagged_already = self.current_enum.is_some();
        let (next, mark) = self.next_event_mark()?;
        match next {
            Event::Alias(mut pos) => self.jump(&mut pos)?.deserialize_u128(visitor),
            Event::Scalar(scalar) if is_plain_or_tagged_literal_scalar(Tag::Int, scalar, tagged_already) => match parse_u128(&scalar.value) {
                Some(int) => visitor.visit_u128(int),
                None => Err(invalid_type(next, &visitor)),
            },
            _ => Err(invalid_type(next, &visitor)),
        }
        .map_err(|err| self.fix(err, mark))
    }

    fn deserialize_f32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        self.deserialize_f64(visitor)
    }

    fn deserialize_f64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        let tagged_already = self.current_enum.is_some();
        let (next, mark) = self.next_event_mark()?;
        match next {
            Event::Alias(mut pos) => self.jump(&mut pos)?.deserialize_f64(visitor),
            Event::Scalar(scalar) if is_plain_or_tagged_literal_scalar(Tag::Float, scalar, tagged_already) => match parse_f64(&scalar.value) {
                Some(float) => visitor.visit_f64(float),
                None => Err(invalid_type(next, &visitor)),
            },
            _ => Err(invalid_type(next, &visitor)),
        }
        .map_err(|err| self.fix(err, mark))
    }

    fn deserialize_char<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        self.deserialize_str(visitor)
    }

    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        let (next, mark) = self.next_event_mark()?;
        match next {
            Event::Scalar(scalar) => visit_string(visitor, &scalar.value),
            Event::Alias(mut pos) => self.jump(&mut pos)?.deserialize_str(visitor),
            other => Err(invalid_type(other, &visitor)),
        }
        .map_err(|err: Error| self.fix(err, mark))
    }

    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        self.deserialize_str(visitor)
    }

    fn deserialize_bytes<V: Visitor<'de>>(self, _visitor: V) -> Result<V::Value> {
        Err(Error::bytes_unsupported())
    }

    fn deserialize_byte_buf<V: Visitor<'de>>(self, _visitor: V) -> Result<V::Value> {
        Err(Error::bytes_unsupported())
    }

    /// `null` is `None`, anything else is `Some(...)`.
    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        let is_some = match self.peek_event()? {
            Event::Alias(mut pos) => {
                *self.pos += 1;
                return self.jump(&mut pos)?.deserialize_option(visitor);
            }
            Event::Scalar(scalar) => {
                let tagged_already = self.current_enum.is_some();
                if scalar.style != Style::Plain {
                    true
                } else if let (Some(tag), false) = (&scalar.tag, tagged_already) {
                    if *tag == Tag::Null {
                        if parse_null(&scalar.value) {
                            false
                        } else {
                            return Err(de::Error::invalid_value(Unexpected::Str(&scalar.value), &"null"));
                        }
                    } else {
                        true
                    }
                } else {
                    !scalar.value.is_empty() && !parse_null(&scalar.value)
                }
            }
            Event::SequenceStart(_) | Event::MappingStart(_) => true,
            Event::SequenceEnd | Event::MappingEnd => return Err(broken()),
            Event::Void => false,
        };
        if is_some {
            visitor.visit_some(self)
        } else {
            *self.pos += 1;
            self.current_enum = None;
            visitor.visit_none()
        }
    }

    fn deserialize_unit<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        let tagged_already = self.current_enum.is_some();
        let (next, mark) = self.next_event_mark()?;
        match next {
            Event::Scalar(scalar) => {
                let is_null = if scalar.style != Style::Plain {
                    false
                } else if let (Some(tag), false) = (&scalar.tag, tagged_already) {
                    *tag == Tag::Null && parse_null(&scalar.value)
                } else {
                    scalar.value.is_empty() || parse_null(&scalar.value)
                };
                if is_null {
                    visitor.visit_unit()
                } else {
                    Err(de::Error::invalid_value(Unexpected::Str(&scalar.value), &"null"))
                }
            }
            Event::Alias(mut pos) => self.jump(&mut pos)?.deserialize_unit(visitor),
            Event::Void => visitor.visit_unit(),
            other => Err(invalid_type(other, &visitor)),
        }
        .map_err(|err| self.fix(err, mark))
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(self, _name: &'static str, visitor: V) -> Result<V::Value> {
        self.deserialize_unit(visitor)
    }

    /// A newtype struct is its content.
    fn deserialize_newtype_struct<V: Visitor<'de>>(self, _name: &'static str, visitor: V) -> Result<V::Value> {
        let (_event, mark) = self.peek_event_mark()?;
        self.recursion_check(mark, |de| visitor.visit_newtype_struct(de))
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        let (next, mark) = self.next_event_mark()?;
        match next {
            Event::Alias(mut pos) => self.jump(&mut pos)?.deserialize_seq(visitor),
            Event::SequenceStart(_) => self.visit_sequence(visitor, mark),
            other => {
                if match other {
                    Event::Void => true,
                    Event::Scalar(scalar) => scalar.value.is_empty() && scalar.style == Style::Plain,
                    _ => false,
                } {
                    visitor.visit_seq(SeqAccess { empty: true, de: self, len: 0 })
                } else {
                    Err(invalid_type(other, &visitor))
                }
            }
        }
        .map_err(|err| self.fix(err, mark))
    }

    fn deserialize_tuple<V: Visitor<'de>>(self, _len: usize, visitor: V) -> Result<V::Value> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(self, _name: &'static str, _len: usize, visitor: V) -> Result<V::Value> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        let (next, mark) = self.next_event_mark()?;
        match next {
            Event::Alias(mut pos) => self.jump(&mut pos)?.deserialize_map(visitor),
            Event::MappingStart(_) => self.visit_mapping(visitor, mark),
            other => {
                if match other {
                    Event::Void => true,
                    Event::Scalar(scalar) => scalar.value.is_empty() && scalar.style == Style::Plain,
                    _ => false,
                } {
                    visitor.visit_map(MapAccess { empty: true, de: self, len: 0, key: None })
                } else {
                    Err(invalid_type(other, &visitor))
                }
            }
        }
        .map_err(|err| self.fix(err, mark))
    }

    fn deserialize_struct<V: Visitor<'de>>(self, _name: &'static str, _fields: &'static [&'static str], visitor: V) -> Result<V::Value> {
        self.deserialize_map(visitor)
    }

    /// An enum is a single `key: value` pair whose key names the variant, or a tag (`!Variant value`); a string is a unit variant.
    fn deserialize_enum<V: Visitor<'de>>(self, name: &'static str, variants: &'static [&'static str], visitor: V) -> Result<V::Value> {
        let (next, mark) = self.peek_event_mark()?;
        if let Some(current_enum) = self.current_enum {
            if let Event::Scalar(scalar) = next {
                if !scalar.value.is_empty() {
                    return visitor.visit_enum(UnitVariantAccess { de: self }).map_err(|err| self.fix(err, mark));
                }
            }
            let message = if let Some(name) = current_enum.name {
                format!("deserializing nested enum in {}::{} from YAML is not supported yet", name, current_enum.tag)
            } else {
                format!("deserializing nested enum in !{} from YAML is not supported yet", current_enum.tag)
            };
            return Err(self.fix(Error::message(message), mark));
        }
        match next {
            Event::Alias(mut pos) => {
                *self.pos += 1;
                self.jump(&mut pos)?.deserialize_enum(name, variants, visitor)
            }
            Event::Scalar(scalar) => match local_tag(&scalar.tag) {
                Some(tag) => visitor.visit_enum(EnumAccess { de: self, name: Some(name), tag }),
                None => visitor.visit_enum(UnitVariantAccess { de: self }),
            },
            Event::MappingStart(tag) => match local_tag(tag) {
                Some(tag) => visitor.visit_enum(EnumAccess { de: self, name: Some(name), tag }),
                None => Err(de::Error::invalid_type(Unexpected::Map, &"a YAML tag starting with '!'")),
            },
            Event::SequenceStart(tag) => match local_tag(tag) {
                Some(tag) => visitor.visit_enum(EnumAccess { de: self, name: Some(name), tag }),
                None => Err(de::Error::invalid_type(Unexpected::Seq, &"a YAML tag starting with '!'")),
            },
            Event::SequenceEnd | Event::MappingEnd => Err(broken()),
            Event::Void => Err(Error::end_of_stream()),
        }
        .map_err(|err| self.fix(err, mark))
    }

    fn deserialize_identifier<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        self.deserialize_str(visitor)
    }

    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        self.ignore_any()?;
        visitor.visit_unit()
    }
}
