//! The error of the reader (DIO-019). Its text is a plain English sentence that a person can read. It never holds a piece of the file: a
//! parser's own message quotes names and values of the input, so it is turned into a fixed sentence here, with at most a line number or a limit.

use std::fmt;

/// Why a file could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The file has no bytes.
    Empty,
    /// The bytes are no draw.io file, or the file holds no diagram.
    NotDrawio,
    /// The file is encoded as UTF-16 or UTF-32 (DIO-003).
    Utf16,
    /// The file is not valid UTF-8.
    NotUtf8,
    /// The file is larger than the limit (bytes).
    FileTooLarge { limit: usize },
    /// The pages together unpack to more than the limit (bytes).
    UnpackedTooLarge { limit: usize },
    /// The file has more pages than the limit.
    TooManyPages { limit: usize },
    /// A page has more cells than the limit.
    TooManyCells { limit: usize },
    /// The XML has more nodes than the limit.
    TooManyNodes,
    /// A start tag has more attributes than the limit.
    TooManyAttributes { limit: usize },
    /// The XML of the file has more attributes in all than the limit.
    TooManyAttributesInFile { limit: usize },
    /// A document declares more namespaces than the limit.
    TooManyNamespaces { limit: usize },
    /// The pages together have more cells than the limit.
    TooManyCellsInFile { limit: usize },
    /// The XML nests deeper than the limit.
    TooDeep { limit: usize },
    /// The XML has a document type declaration with an internal subset, or one that does not end (DIO-015).
    Doctype,
    /// The XML is not well-formed; the line where the parser gave up.
    BadXml { line: u32 },
    /// The text of a compressed page is not base64.
    BadBase64,
    /// The text of a compressed page does not inflate.
    BadDeflate,
    /// The text of a compressed page or of a PNG has a broken percent-encoding or is not UTF-8 after it.
    BadPercent,
    /// The PNG is damaged: what is wrong, as a fixed phrase.
    BadPng(&'static str),
    /// The page with this number (counted from 1) could not be read, for the reason inside.
    InPage { page: usize, cause: Box<Error> },
    /// The page cannot be turned into a display list (DIO-070 to DIO-089): a plain sentence about a limit, with no piece of the file in it.
    Display(String),
}

/// A size in words: whole MiB from 1 MiB on, bytes below.
fn size(bytes: usize) -> String {
    if bytes >= 1024 * 1024 && bytes.is_multiple_of(1024 * 1024) {
        format!("{} MiB", bytes / (1024 * 1024))
    } else {
        format!("{bytes} bytes")
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Empty => write!(f, "The file is empty."),
            Error::NotDrawio => write!(f, "This is not a draw.io file, or it holds no diagram."),
            Error::Utf16 => write!(f, "The file is encoded as UTF-16 or UTF-32, which is not supported. Save it again as UTF-8."),
            Error::NotUtf8 => write!(f, "The file is not valid UTF-8 text."),
            Error::FileTooLarge { limit } => write!(f, "The file is larger than {}.", size(*limit)),
            Error::UnpackedTooLarge { limit } => write!(f, "The pages of the file are larger than {} when unpacked.", size(*limit)),
            Error::TooManyPages { limit } => write!(f, "The file has more than {limit} pages."),
            Error::TooManyCells { limit } => write!(f, "A page has more than {limit} cells."),
            Error::TooManyAttributes { limit } => write!(f, "An element has more than {limit} attributes."),
            Error::TooManyAttributesInFile { limit } => write!(f, "The file has more than {limit} attributes in all."),
            Error::TooManyNamespaces { limit } => write!(f, "The file declares more than {limit} namespaces."),
            Error::TooManyCellsInFile { limit } => write!(f, "The pages of the file have more than {limit} cells in all."),
            Error::TooManyNodes => write!(f, "The file has too many elements."),
            Error::TooDeep { limit } => write!(f, "The file nests its elements deeper than {limit} levels."),
            Error::Doctype => write!(f, "The file has a document type declaration with definitions, which is not allowed."),
            Error::BadXml { line } => write!(f, "The file is not well-formed XML (near line {line})."),
            Error::BadBase64 => write!(f, "The text of a compressed page is not valid base64."),
            Error::BadDeflate => write!(f, "The text of a compressed page cannot be unpacked."),
            Error::BadPercent => write!(f, "The text of a compressed page or picture has a broken encoding."),
            Error::BadPng(why) => write!(f, "The PNG picture is damaged: {why}."),
            Error::InPage { page, cause } => write!(f, "Page {page} cannot be read. {cause}"),
            Error::Display(sentence) => write!(f, "{sentence}"),
        }
    }
}

impl std::error::Error for Error {}
