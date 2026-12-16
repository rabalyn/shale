//! XML from outside is read here and nowhere else (DIO-015, DIO-016, DEV-038).
//!
//! - **No DTD, no entity declaration.** roxmltree is told to refuse a DTD. Before it runs, an iterative scan of the text looks at every
//!   `<!DOCTYPE`: one without an internal subset (the standard line of an SVG, `<!DOCTYPE svg PUBLIC "…" "…">`) is cut out of the text, because
//!   it declares nothing and nothing it names is ever fetched; one with an internal subset (`[`), one that does not end, and a second one are
//!   [`Error::Doctype`]. An entity that the file uses but does not declare is an XML error as before.
//! - **Depth.** roxmltree reads an element inside an element by calling itself, so the same scan counts how deep the tags nest, without a stack,
//!   and refuses a document over [`Limits::xml_depth`] before roxmltree builds the tree.
//! - **Nodes.** roxmltree stops at [`Limits::xml_nodes`] nodes.
//!
//! A `.drawio.svg` can be large and need not be read in full: [`root_element`] reads only the start tag of the root element.

use crate::error::Error;
use crate::limits::Limits;
use roxmltree::{Document, ParsingOptions};
use std::borrow::Cow;
use std::ops::Range;

/// What the scan finds at a `<`.
#[derive(Debug, PartialEq, Eq)]
enum Markup {
    /// A comment, a CDATA section, a processing instruction or a declaration other than DOCTYPE; the offset after it.
    Skipped(usize),
    /// A `<!DOCTYPE …>`: the offset after it and whether it has an internal subset.
    Doctype(usize, bool),
    /// A tag: the offset after its `>`, whether it closes an element and whether it is empty (`/>`).
    Tag { end: usize, closing: bool, empty: bool },
    /// The markup does not end in this text.
    Unterminated,
}

/// The offset after `end` when it occurs in `rest` from `from` on.
fn skip_to(rest: &str, end: &str, from: usize) -> Option<usize> {
    rest.get(from..)?.find(end).map(|i| from + i + end.len())
}

/// The end (after the `>`) of the tag at the start of `rest`; a `>` inside a quoted attribute value does not count.
fn end_of_tag(rest: &str) -> Option<usize> {
    let bytes = rest.as_bytes();
    let mut i = 1;
    while i < bytes.len() {
        match bytes[i] {
            b'>' => return Some(i + 1),
            q @ (b'"' | b'\'') => i += rest.get(i + 1..)?.find(q as char)? + 1,
            _ => {}
        }
        i += 1;
    }
    None
}

/// The end of a `<!…>` declaration: a `>` in quotes does not count. An internal subset (an unquoted `[`) ends the search with `true`.
fn end_of_declaration(rest: &str) -> Option<(usize, bool)> {
    let bytes = rest.as_bytes();
    let mut i = 2;
    while i < bytes.len() {
        match bytes[i] {
            b'>' => return Some((i + 1, false)),
            b'[' => return Some((i + 1, true)),
            q @ (b'"' | b'\'') => i += rest.get(i + 1..)?.find(q as char)? + 1,
            _ => {}
        }
        i += 1;
    }
    None
}

/// Classifies the markup at the start of `rest`, which starts with `<`.
fn markup_at(rest: &str) -> Markup {
    let skipped = |found: Option<usize>| found.map_or(Markup::Unterminated, Markup::Skipped);
    if rest.starts_with("<!--") {
        skipped(skip_to(rest, "-->", 4))
    } else if rest.starts_with("<![CDATA[") {
        skipped(skip_to(rest, "]]>", 9))
    } else if rest.starts_with("<?") {
        skipped(skip_to(rest, "?>", 2))
    } else if rest.starts_with("<!DOCTYPE") {
        end_of_declaration(rest).map_or(Markup::Unterminated, |(end, subset)| Markup::Doctype(end, subset))
    } else if rest.starts_with("<!") {
        skipped(end_of_declaration(rest).map(|(end, _)| end))
    } else {
        match end_of_tag(rest) {
            Some(end) => Markup::Tag { end, closing: rest.starts_with("</"), empty: rest[..end].ends_with("/>") },
            None => Markup::Unterminated,
        }
    }
}

/// What the scan found out about a text.
struct Scan {
    /// The place of a DOCTYPE without internal subset, to be cut out.
    doctype: Option<Range<usize>>,
}

/// One pass over the tags of `text`: the depth is counted (comments, CDATA, processing instructions, declarations, quoted attribute values and
/// `/>` do not count) and the DOCTYPE is looked at. Text that is not well-formed ends the scan without an error: roxmltree says so.
fn scan(text: &str, max_depth: usize) -> Result<Scan, Error> {
    let mut depth = 0usize;
    let mut seen_element = false;
    let mut doctype: Option<Range<usize>> = None;
    let mut at = 0;
    while let Some(found) = text[at..].find('<') {
        let start = at + found;
        match markup_at(&text[start..]) {
            Markup::Skipped(end) => at = start + end,
            Markup::Doctype(end, subset) => {
                if subset || seen_element || doctype.is_some() {
                    return Err(Error::Doctype);
                }
                doctype = Some(start..start + end);
                at = start + end;
            }
            Markup::Tag { end, closing, empty } => {
                seen_element = true;
                if closing {
                    depth = depth.saturating_sub(1);
                } else if !empty {
                    depth += 1;
                    if depth > max_depth {
                        return Err(Error::TooDeep { limit: max_depth });
                    }
                }
                at = start + end;
            }
            Markup::Unterminated => {
                // an unfinished DOCTYPE is refused here; any other unfinished markup is roxmltree's error
                if text[start..].starts_with("<!DOCTYPE") {
                    return Err(Error::Doctype);
                }
                break;
            }
        }
    }
    Ok(Scan { doctype })
}

/// The text without its DOCTYPE, after the checks of [`scan`].
fn prepare<'t>(text: &'t str, limits: &Limits) -> Result<Cow<'t, str>, Error> {
    let found = scan(text, limits.xml_depth)?;
    match found.doctype {
        None => Ok(Cow::Borrowed(text)),
        Some(range) => {
            let mut clean = String::with_capacity(text.len() - range.len());
            clean.push_str(&text[..range.start]);
            clean.push_str(&text[range.end..]);
            Ok(Cow::Owned(clean))
        }
    }
}

/// Turns the error of roxmltree into one with a fixed sentence: its own text names parts of the input.
fn map_error(error: &roxmltree::Error) -> Error {
    match error {
        roxmltree::Error::NodesLimitReached | roxmltree::Error::AttributesLimitReached | roxmltree::Error::NamespacesLimitReached => Error::TooManyNodes,
        roxmltree::Error::DtdDetected => Error::Doctype,
        other => Error::BadXml { line: other.pos().row },
    }
}

fn options(limits: &Limits) -> ParsingOptions {
    ParsingOptions { allow_dtd: false, nodes_limit: limits.xml_nodes }
}

/// Parses `text` under the rules above and hands the document to `f` together with the text it was parsed from (the text without its
/// DOCTYPE; `Node::range` counts into it). The text is owned here for as long as the document lives, which is why this takes a closure.
pub fn parse_with<T>(text: &str, limits: &Limits, f: impl FnOnce(&Document<'_>, &str) -> Result<T, Error>) -> Result<T, Error> {
    let clean = prepare(text, limits)?;
    let doc = Document::parse_with_options(&clean, options(limits)).map_err(|e| map_error(&e))?;
    f(&doc, &clean)
}

/// The name of the root element and its attributes (decoded, in order), read from its start tag alone: what comes before it (a declaration,
/// comments, a DOCTYPE without internal subset) is skipped, what comes after it is never looked at. The name is the local name.
pub fn root_element(text: &str, limits: &Limits) -> Result<(String, Vec<(String, String)>), Error> {
    let mut at = 0;
    let (start, end) = loop {
        let Some(found) = text[at..].find('<') else { return Err(Error::NotDrawio) };
        let start = at + found;
        match markup_at(&text[start..]) {
            Markup::Skipped(end) => at = start + end,
            Markup::Doctype(end, false) => at = start + end,
            Markup::Doctype(_, true) => return Err(Error::Doctype),
            Markup::Tag { end, closing: false, .. } => break (start, start + end),
            Markup::Tag { closing: true, .. } => return Err(Error::NotDrawio),
            Markup::Unterminated => return Err(Error::NotDrawio),
        }
    };
    let tag = &text[start..end];
    let mini: Cow<'_, str> = if tag.ends_with("/>") {
        Cow::Borrowed(tag)
    } else {
        let name: String = tag[1..].chars().take_while(|c| !c.is_whitespace() && *c != '/' && *c != '>').collect();
        Cow::Owned(format!("{tag}</{name}>"))
    };
    let doc = Document::parse_with_options(&mini, options(limits)).map_err(|e| map_error(&e))?;
    let root = doc.root_element();
    let attributes = root.attributes().map(|a| (a.name().to_string(), a.value().to_string())).collect();
    Ok((root.tag_name().name().to_string(), attributes))
}
