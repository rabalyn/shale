//! The error type. The shape, the messages and `Location` follow serde_yaml 0.9.34 (c) David Tolnay, MIT OR Apache-2.0.

use crate::path::Path;
use serde::{de, ser};
use std::fmt::{self, Debug, Display};

/// An error that happened serializing or deserializing YAML data.
pub struct Error(Box<ErrorImpl>);

/// A `Result` with this crate's [`Error`].
pub type Result<T> = std::result::Result<T, Error>;

enum ErrorImpl {
    /// An error of serde or of a `Deserialize` implementation; the place is added when the error passes the node it belongs to.
    Message(String, Option<Pos>),
    /// An error of the parser, of a check of the input or of a limit, with its place.
    Parse(String, Location),
    EndOfStream,
    MoreThanOneDocument,
    RecursionLimitExceeded(Location),
    RepetitionLimitExceeded,
    BytesUnsupported,
    SerializeNestedEnum,
}

struct Pos {
    location: Location,
    path: String,
}

/// The place in the input where an error happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Location {
    index: usize,
    line: usize,
    column: usize,
}

impl Location {
    pub(crate) fn new(index: usize, line: usize, column: usize) -> Self {
        Location { index, line, column }
    }

    /// The byte index of the error.
    pub fn index(&self) -> usize {
        self.index
    }

    /// The line of the error, counted from 1.
    pub fn line(&self) -> usize {
        self.line
    }

    /// The column of the error, counted from 1, in characters.
    pub fn column(&self) -> usize {
        self.column
    }
}

impl Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "line {} column {}", self.line, self.column)
    }
}

impl Error {
    /// The place of the error, when it has one (not every error has).
    pub fn location(&self) -> Option<Location> {
        self.0.location()
    }

    pub(crate) fn parse(message: impl Into<String>, location: Location) -> Error {
        Error(Box::new(ErrorImpl::Parse(message.into(), location)))
    }

    pub(crate) fn end_of_stream() -> Error {
        Error(Box::new(ErrorImpl::EndOfStream))
    }

    pub(crate) fn more_than_one_document() -> Error {
        Error(Box::new(ErrorImpl::MoreThanOneDocument))
    }

    pub(crate) fn recursion_limit(location: Location) -> Error {
        Error(Box::new(ErrorImpl::RecursionLimitExceeded(location)))
    }

    pub(crate) fn repetition_limit() -> Error {
        Error(Box::new(ErrorImpl::RepetitionLimitExceeded))
    }

    pub(crate) fn bytes_unsupported() -> Error {
        Error(Box::new(ErrorImpl::BytesUnsupported))
    }

    pub(crate) fn nested_enum() -> Error {
        Error(Box::new(ErrorImpl::SerializeNestedEnum))
    }

    pub(crate) fn message(message: String) -> Error {
        Error(Box::new(ErrorImpl::Message(message, None)))
    }

    /// Give a serde error without a place the place of the node it came from (the location is worked out only when it is needed).
    pub(crate) fn fix_mark(mut self, location: impl FnOnce() -> Location, path: Path) -> Error {
        if let ErrorImpl::Message(_, none @ None) = self.0.as_mut() {
            *none = Some(Pos { location: location(), path: path.to_string() });
        }
        self
    }
}

impl std::error::Error for Error {}

impl Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.0.message_no_mark(f)?;
        if let Some(location) = self.0.location() {
            // as in serde_yaml, a serde error at the very first character of the text does not name its place
            let first_character = matches!(*self.0, ErrorImpl::Message(..)) && location.line == 1 && location.column == 1;
            if !first_character {
                write!(f, " at {location}")?;
            }
        }
        Ok(())
    }
}

impl Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        struct MessageNoMark<'a>(&'a ErrorImpl);
        impl Display for MessageNoMark<'_> {
            fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
                self.0.message_no_mark(f)
            }
        }
        f.write_str("Error(")?;
        Debug::fmt(&MessageNoMark(&self.0).to_string(), f)?;
        if let Some(location) = self.0.location() {
            write!(f, ", line: {}, column: {}", location.line, location.column)?;
        }
        f.write_str(")")
    }
}

impl ser::Error for Error {
    fn custom<T: Display>(msg: T) -> Self {
        Error::message(msg.to_string())
    }
}

impl de::Error for Error {
    fn custom<T: Display>(msg: T) -> Self {
        Error::message(msg.to_string())
    }
}

impl ErrorImpl {
    fn location(&self) -> Option<Location> {
        match self {
            ErrorImpl::Message(_, Some(Pos { location, .. })) | ErrorImpl::Parse(_, location) | ErrorImpl::RecursionLimitExceeded(location) => Some(*location),
            _ => None,
        }
    }

    fn message_no_mark(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            ErrorImpl::Message(msg, None) | ErrorImpl::Parse(msg, _) => f.write_str(msg),
            ErrorImpl::Message(msg, Some(Pos { path, .. })) => {
                if path != "." {
                    write!(f, "{path}: ")?;
                }
                f.write_str(msg)
            }
            ErrorImpl::EndOfStream => f.write_str("EOF while parsing a value"),
            ErrorImpl::MoreThanOneDocument => f.write_str("deserializing from YAML containing more than one document is not supported"),
            ErrorImpl::RecursionLimitExceeded(_) => f.write_str("recursion limit exceeded"),
            ErrorImpl::RepetitionLimitExceeded => f.write_str("repetition limit exceeded"),
            ErrorImpl::BytesUnsupported => f.write_str("serialization and deserialization of bytes in YAML is not implemented"),
            ErrorImpl::SerializeNestedEnum => f.write_str("serializing nested enums in YAML is not supported yet"),
        }
    }
}
