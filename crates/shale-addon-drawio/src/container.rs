//! What the bytes are (DIO-002, DIO-003, DIO-005, DIO-006): one function, [`open`], decides by the content and never by a file name and
//! returns the container kind, the attributes of the `<mxfile>` element and the pages as text.
//!
//! | Bytes | Kind |
//! |---|---|
//! | `<mxfile>` with plain or compressed `<diagram>` elements | [`Kind::Mxfile`] |
//! | a bare `<mxGraphModel>` | [`Kind::Model`], one page |
//! | an `<svg>` whose `content` attribute holds an mxfile as text (`.drawio.svg`) | [`Kind::Svg`] |
//! | a PNG with an `mxfile` text chunk (`.drawio.png`) | [`Kind::Png`] |
//!
//! An svg whose `content` starts with `%` holds the mxfile percent-encoded; it is decoded under the budget first.
//!
//! The text is UTF-8 with or without a byte order mark; UTF-16 is refused with its reason. Everything that unpacks is charged to one
//! [`Budget`] for the whole file (DIO-012).

use crate::compress::{percent_decode, unpack_page, Budget, Unpack};
use crate::error::Error;
use crate::limits::Limits;
use crate::png;
use crate::xml::{self, Tally};
use roxmltree::Node;

/// Where the model was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A file of `<mxfile>` (`.drawio`, `.dio`, `.xml`).
    Mxfile,
    /// A file that is a single `<mxGraphModel>`.
    Model,
    /// A `.drawio.svg`: the mxfile is in the `content` attribute of the root.
    Svg,
    /// A `.drawio.png`: the mxfile is in a text chunk.
    Png,
}

/// One page as the file holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawPage {
    /// The `id` of the `<diagram>` element, when it has one.
    pub id: Option<String>,
    /// The `name` of the `<diagram>` element, when it has one.
    pub name: Option<String>,
    /// The text of the `<mxGraphModel>` of the page: as the file has it for a plain page, unpacked for a compressed one. Empty for a page
    /// with no content.
    pub xml: String,
    /// Whether the page was compressed in the file.
    pub compressed: bool,
}

/// What [`open`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Container {
    pub kind: Kind,
    /// The attributes of the `<mxfile>` element in file order (`host`, `modified`, `agent`, `version`, `compressed`, …); empty for a bare model.
    pub attributes: Vec<(String, String)>,
    pub pages: Vec<RawPage>,
    /// The attributes of the XML read so far (DIO-021); the pages' own XML is counted on top of it.
    pub tally: Tally,
}

/// Reads the bytes of a file under the limits.
pub fn open(bytes: &[u8], limits: &Limits) -> Result<Container, Error> {
    if bytes.is_empty() {
        return Err(Error::Empty);
    }
    if bytes.len() > limits.file_bytes {
        return Err(Error::FileTooLarge { limit: limits.file_bytes });
    }
    let mut budget = Budget::new(limits.unpacked_bytes);
    let mut tally = Tally::default();
    if bytes.starts_with(&png::SIGNATURE) {
        let text = png::mxfile_text(bytes, &mut budget)?;
        return from_text(&text, Some(Kind::Png), limits, &mut budget, &mut tally);
    }
    let text = utf8_text(bytes)?;
    from_text(text, None, limits, &mut budget, &mut tally)
}

/// The bytes as text: a UTF-8 byte order mark is dropped, UTF-16 and UTF-32 (with or without a mark) are refused with their reason.
fn utf8_text(bytes: &[u8]) -> Result<&str, Error> {
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        return Err(Error::Utf16);
    }
    // XML starts with `<` or a space; a zero byte in the first four means two or four bytes per character
    if bytes.iter().take(4).any(|&b| b == 0) {
        return Err(Error::Utf16);
    }
    let body = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(bytes);
    std::str::from_utf8(body).map_err(|_| Error::NotUtf8)
}

/// The container in `text`. `outer` is the kind of the container `text` came out of (an SVG or a PNG), which then must hold an mxfile or a
/// model and no other container.
fn from_text(text: &str, outer: Option<Kind>, limits: &Limits, budget: &mut Budget, tally: &mut Tally) -> Result<Container, Error> {
    let (name, attributes) = xml::root_element(text, limits, tally)?;
    match name.as_str() {
        "mxfile" | "mxGraphModel" => read_xml(text, outer, limits, budget, tally),
        "svg" if outer.is_none() => {
            let content = attributes.iter().find(|(k, _)| k == "content").map(|(_, v)| v.as_str()).ok_or(Error::NotDrawio)?;
            // draw.io also writes the content percent-encoded
            if content.trim_start().starts_with('%') {
                let decoded = match percent_decode(content.as_bytes(), budget.left()) {
                    Ok(text) => text,
                    Err(Unpack::TooBig { .. }) => return Err(budget.exceeded()),
                    Err(Unpack::Damaged) => return Err(Error::BadPercent),
                };
                budget.take(decoded.len())?;
                return from_text(&decoded, Some(Kind::Svg), limits, budget, tally);
            }
            budget.take(content.len())?;
            from_text(content, Some(Kind::Svg), limits, budget, tally)
        }
        _ => Err(Error::NotDrawio),
    }
}

/// Whether `node` is an element with this local name (a namespace on it does not matter).
pub fn is_element(node: &Node<'_, '_>, name: &str) -> bool {
    node.is_element() && node.tag_name().name() == name
}

/// `value` cut to `max` characters.
fn cut(value: &str, max: usize) -> String {
    value.chars().take(max).collect()
}

/// The text children of `node`, joined.
fn text_of(node: &Node<'_, '_>) -> String {
    node.children().filter(|c| c.is_text()).filter_map(|c| c.text()).collect()
}

fn read_xml(text: &str, outer: Option<Kind>, limits: &Limits, budget: &mut Budget, tally: &mut Tally) -> Result<Container, Error> {
    let mut found = xml::parse_counted(text, limits, tally, |doc, src| {
        let root = doc.root_element();
        if is_element(&root, "mxGraphModel") {
            let xml = src[root.range()].to_string();
            budget.take(xml.len())?;
            let page = RawPage { id: None, name: None, xml, compressed: false };
            return Ok(Container { kind: outer.unwrap_or(Kind::Model), attributes: Vec::new(), pages: vec![page], tally: Tally::default() });
        }
        let diagrams: Vec<Node<'_, '_>> = root.children().filter(|c| is_element(c, "diagram")).collect();
        if diagrams.len() > limits.pages {
            return Err(Error::TooManyPages { limit: limits.pages });
        }
        if diagrams.is_empty() {
            return Err(Error::NotDrawio);
        }
        let mut pages = Vec::with_capacity(diagrams.len());
        for (index, diagram) in diagrams.iter().enumerate() {
            let page = read_page(diagram, src, limits, budget).map_err(|cause| Error::InPage { page: index + 1, cause: Box::new(cause) })?;
            pages.push(page);
        }
        let attributes = root.attributes().map(|a| (a.name().to_string(), cut(a.value(), limits.text_chars))).collect();
        Ok(Container { kind: outer.unwrap_or(Kind::Mxfile), attributes, pages, tally: Tally::default() })
    })?;
    found.tally = *tally;
    Ok(found)
}

/// One `<diagram>`: a plain page has the `<mxGraphModel>` as its child, a compressed one has text.
fn read_page(diagram: &Node<'_, '_>, src: &str, limits: &Limits, budget: &mut Budget) -> Result<RawPage, Error> {
    let id = diagram.attribute("id").map(|v| cut(v, limits.text_chars));
    let name = diagram.attribute("name").map(|v| cut(v, limits.text_chars));
    if let Some(model) = diagram.children().find(|c| is_element(c, "mxGraphModel")) {
        let xml = src[model.range()].to_string();
        budget.take(xml.len())?;
        return Ok(RawPage { id, name, xml, compressed: false });
    }
    let text = text_of(diagram);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(RawPage { id, name, xml: String::new(), compressed: false });
    }
    // XML that was written into the element as escaped text is plain, not compressed
    if trimmed.starts_with('<') {
        budget.take(trimmed.len())?;
        return Ok(RawPage { id, name, xml: trimmed.to_string(), compressed: false });
    }
    let xml = unpack_page(trimmed, budget)?;
    Ok(RawPage { id, name, xml, compressed: true })
}
