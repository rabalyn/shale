//! Reading the text into a flat list of events with their places (the same shape serde_yaml 0.9 keeps), from the event parser of
//! `saphyr-parser`. All the checks of hostile input that need the text are here: NUL bytes, invalid UTF-8, the depth, the number
//! of nodes, aliases to anchors that are still open. The parser itself keeps its state in vectors (no recursion; the event loop
//! below is a plain `while`), and the list of events is flat, so neither reading nor dropping the result recurses.

use crate::error::{Error, Location, Result};
use saphyr_parser::{Event as Yaml, Marker, Parser, ScalarStyle, ScanError};
use std::borrow::Cow;

/// The deepest nesting of sequences and maps (serde_yaml's limit too).
pub(crate) const MAX_DEPTH: usize = 128;
/// The most events (scalars, aliases, starts and ends of collections) a document may have: about 300 MB of events at most.
pub(crate) const MAX_EVENTS: usize = 4_000_000;

/// What a tag says, as far as reading cares: the core tags of scalars, the local tags (`!name`, the variant of an enum) and
/// any other global tag, which keeps a scalar a string.
#[derive(Debug, PartialEq)]
pub(crate) enum Tag {
    Bool,
    Int,
    Float,
    Null,
    Str,
    Local(String),
}

fn tag_of(tag: Option<Cow<'_, saphyr_parser::Tag>>) -> Option<Tag> {
    let tag = tag?;
    Some(if tag.is_yaml_core_schema() {
        match tag.suffix.as_str() {
            "bool" => Tag::Bool,
            "int" => Tag::Int,
            "float" => Tag::Float,
            "null" => Tag::Null,
            _ => Tag::Str,
        }
    } else if tag.handle == "!" {
        Tag::Local(tag.suffix.clone())
    } else if tag.handle.is_empty() && tag.suffix == "!" {
        Tag::Local("!".to_string())
    } else {
        Tag::Str
    })
}

/// How a scalar was written: plain, a literal block (`|`), or another way (quoted, or a folded block), which is always a string.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Style {
    Plain,
    Literal,
    Quoted,
}

#[derive(Debug)]
pub(crate) struct Scalar<'de> {
    pub value: Cow<'de, str>,
    pub style: Style,
    pub tag: Option<Tag>,
}

#[derive(Debug)]
pub(crate) enum Event<'de> {
    /// The index of the event of the anchored node.
    Alias(usize),
    Scalar(Scalar<'de>),
    SequenceStart(Option<Tag>),
    SequenceEnd,
    MappingStart(Option<Tag>),
    MappingEnd,
    /// The text has no document at all.
    Void,
}

pub(crate) struct Document<'de> {
    pub text: &'de str,
    pub events: Vec<(Event<'de>, Marker)>,
    /// More than one document: reading stops at the second one, and the caller reports it when the first read fine.
    pub more_than_one: bool,
}

/// The place of a character index of the parser (it counts characters, the error reports bytes).
pub(crate) fn locate(text: &str, mark: Marker) -> Location {
    let index = text.char_indices().nth(mark.index()).map_or(text.len(), |(byte, _)| byte);
    Location::new(index, mark.line(), mark.col() + 1)
}

/// The place of a byte of the text, which must be at a character boundary.
fn locate_byte(text: &str, at: usize) -> Location {
    let before = text.get(..at).unwrap_or(text);
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
    Location::new(at, line, column)
}

fn scan_error(text: &str, e: &ScanError) -> Error {
    Error::parse(e.info(), locate(text, *e.marker()))
}

/// The text of the bytes: invalid UTF-8 is an error at the first bad byte, the text is never cut there.
pub(crate) fn decode(bytes: &[u8]) -> Result<&str> {
    std::str::from_utf8(bytes).map_err(|e| {
        let valid = std::str::from_utf8(&bytes[..e.valid_up_to()]).unwrap_or("");
        Error::parse("invalid UTF-8 sequence", locate_byte(valid, e.valid_up_to()))
    })
}

/// A sequence or a map starts: one level deeper, or the limit.
fn open_collection(text: &str, open: &mut Vec<usize>, mark: Marker, anchor: usize) -> Result<()> {
    if open.len() >= MAX_DEPTH {
        return Err(Error::recursion_limit(locate(text, mark)));
    }
    open.push(anchor);
    Ok(())
}

/// Remember the event of an anchored node (anchor 0 is none).
fn register(anchored: &mut Vec<usize>, anchor: usize, at: usize) {
    if anchor > 0 {
        if anchored.len() <= anchor {
            anchored.resize(anchor + 1, usize::MAX);
        }
        anchored[anchor] = at;
    }
}

pub(crate) fn load(text: &str) -> Result<Document<'_>> {
    // The parser takes a NUL for the end of the text and would stop reading there without saying so
    if let Some(at) = text.find('\0') {
        return Err(Error::parse("found a NUL character (U+0000), which YAML text must not have", locate_byte(text, at)));
    }
    let mut parser = Parser::new_from_str(text);
    let mut doc = Document { text, events: Vec::new(), more_than_one: false };
    // the anchor id of each open collection (0: it has none), and the event index of every anchored node by anchor id
    let mut open: Vec<usize> = Vec::new();
    let mut anchored: Vec<usize> = Vec::new();
    let mut documents = 0usize;
    let mut last = Marker::default();
    while let Some(next) = parser.next_event() {
        let (event, span) = next.map_err(|e| scan_error(text, &e))?;
        let mark = span.start;
        last = mark;
        let at = doc.events.len();
        let event = match event {
            Yaml::Nothing | Yaml::StreamStart | Yaml::DocumentEnd => continue,
            Yaml::StreamEnd => break,
            Yaml::DocumentStart(_) => {
                documents += 1;
                if documents > 1 {
                    doc.more_than_one = true;
                    break;
                }
                continue;
            }
            Yaml::Alias(id) => {
                if open.contains(&id) {
                    return Err(Error::parse("an alias refers to the anchor of the collection it is in, which has no end", locate(text, mark)));
                }
                match anchored.get(id) {
                    Some(&target) if target != usize::MAX => Event::Alias(target),
                    _ => return Err(Error::parse("unknown anchor", locate(text, mark))),
                }
            }
            Yaml::Scalar(value, style, anchor, tag) => {
                register(&mut anchored, anchor, at);
                let style = match style {
                    ScalarStyle::Plain => Style::Plain,
                    ScalarStyle::Literal => Style::Literal,
                    _ => Style::Quoted,
                };
                Event::Scalar(Scalar { value, style, tag: tag_of(tag) })
            }
            Yaml::SequenceStart(anchor, tag) => {
                open_collection(text, &mut open, mark, anchor)?;
                register(&mut anchored, anchor, at);
                Event::SequenceStart(tag_of(tag))
            }
            Yaml::MappingStart(anchor, tag) => {
                open_collection(text, &mut open, mark, anchor)?;
                register(&mut anchored, anchor, at);
                Event::MappingStart(tag_of(tag))
            }
            Yaml::SequenceEnd => {
                open.pop();
                Event::SequenceEnd
            }
            Yaml::MappingEnd => {
                open.pop();
                Event::MappingEnd
            }
        };
        if doc.events.len() >= MAX_EVENTS {
            return Err(Error::parse(format!("the document has more than {MAX_EVENTS} nodes"), locate(text, mark)));
        }
        doc.events.push((event, mark));
    }
    if doc.events.is_empty() {
        doc.events.push((Event::Void, last));
    }
    Ok(doc)
}
