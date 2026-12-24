//! Editing a diagram (EXT-349, EXT-354, EXT-477 to EXT-510): the file as text, and each change as a replacement of a part of it. What no op touches is
//! never written again: an unknown element or attribute, a comment, the layout of the file and every other page stay as they are, byte for byte, and a
//! page whose text did not change is written with the bytes it had, compressed pages too.
//!
//! A page is edited as its own XML text (unpacked for a compressed page). After the ops of one call the page is read again by the reader of the viewer;
//! a page that would then need a repair is refused as a whole, so the ops are all or nothing. A page that needs a repair when the file is opened is not
//! edited at all: its cells cannot be told apart by their ids.
//!
//! - [`ops`]: what each op changes in the text of a page.
//! - [`Editor`]: the file, its pages, and the file the edits make ([`Editor::save`]).

mod ops;

pub(crate) use ops::{fixed, locked_cells};

use crate::compress::{pack_page, unpack_exact, Budget};
use crate::container::{self, is_element, Kind, RawPage};
use crate::model::{self, Page};
use crate::xml::{self, Tally};
use crate::{Diagram, Limits};
use roxmltree::Node;
use shale_source_protocol::{EditOp, Splice, MAX_EDIT_OPS, MAX_SPLICE_BYTES};
use std::collections::HashSet;
use std::ops::Range;

/// Why a `.drawio.svg` or `.drawio.png` is not edited (the picture of an SVG would be stale; a PNG is view only).
const ENCODING: &str = "This file says it is written in another encoding than UTF-8, so the add-on does not change it.";

/// Whether the XML declaration of `text`, if it has one, names UTF-8 or no encoding: what is added to the file is written as UTF-8.
fn utf8_declared(text: &str) -> bool {
    let Some(declaration) = text.strip_prefix("<?xml").and_then(|t| t.split_once("?>")).map(|(d, _)| d) else { return true };
    let Some((_, after)) = declaration.split_once("encoding") else { return true };
    let value = after.trim_start().strip_prefix('=').map(str::trim_start).unwrap_or_default();
    let name = value.chars().skip(1).take_while(|c| !matches!(c, '"' | '\'')).collect::<String>();
    name.eq_ignore_ascii_case("utf-8")
}

const PICTURE_FILE: &str = "This diagram is inside a picture file, which the add-on shows but cannot change.";
const DOCTYPE: &str = "This file has a document type declaration, which the add-on does not edit.";
const DAMAGED: &str = "This page has cells without an id of their own, or cells whose parent does not exist. The add-on shows it but does not change it.";
const PACKING: &str = "This page is stored in a form the add-on cannot write back exactly. The add-on shows it but does not change it.";
const TOO_LARGE_UNDO: &str = "This change is too large to be undone, so it was not made.";
const INVALID_AFTER: &str = "This change would damage the page, so it was not made.";

/// Where a page is in the text of the file.
#[derive(Clone, Debug)]
struct Place {
    range: Range<usize>,
    compressed: bool,
}

/// One page as text.
struct PageText {
    /// As the file holds it (unpacked).
    original: String,
    current: String,
    place: Result<Place, &'static str>,
}

/// The file of a session as text.
pub(crate) struct Editor {
    /// The file without its byte order mark.
    text: String,
    bom: bool,
    pages: Vec<PageText>,
    /// The value of `modified` of `<mxfile>`, if it has one.
    modified: Option<Range<usize>>,
}

/// The place of each page, or why it has none, and the place of the `modified` value.
type Places = (Vec<Result<Place, &'static str>>, Option<Range<usize>>);

/// The places of the pages of an mxfile or a model, and of the `modified` value.
fn places(text: &str, raw: &[RawPage], limits: &Limits) -> Result<Places, crate::Error> {
    xml::parse_counted(text, limits, &mut Tally::default(), |doc, src| {
        if src != text {
            return Ok((raw.iter().map(|_| Err(DOCTYPE)).collect(), None));
        }
        let root = doc.root_element();
        if is_element(&root, "mxGraphModel") {
            return Ok((vec![Ok(Place { range: root.range(), compressed: false })], None));
        }
        let modified = root.attributes().find(|a| a.name() == "modified").map(|a| a.range_value());
        let found = root.children().filter(|c| is_element(c, "diagram")).zip(raw).map(|(node, page)| place_of(&node, page, src, limits)).collect();
        Ok((found, modified))
    })
}

fn place_of(diagram: &Node<'_, '_>, page: &RawPage, src: &str, limits: &Limits) -> Result<Place, &'static str> {
    if !page.compressed {
        let model = diagram.children().find(|c| is_element(c, "mxGraphModel")).ok_or(PACKING)?;
        return Ok(Place { range: model.range(), compressed: false });
    }
    let mut children = diagram.children();
    let (Some(only), None) = (children.next(), children.next()) else { return Err(PACKING) };
    let range = only.range();
    let written = &src[range.clone()];
    if !only.is_text() || written.contains(['<', '&']) {
        return Err(PACKING);
    }
    // (white space around the packed text stays where it is)
    let lead = written.len() - written.trim_start().len();
    let packed = written.trim();
    let exact = unpack_exact(packed, &mut Budget::new(limits.unpacked_bytes)).map_err(|_| PACKING)?;
    if exact != page.xml {
        return Err(PACKING);
    }
    let start = range.start + lead;
    Ok(Place { range: start..start + packed.len(), compressed: true })
}

/// Whether the reader needed no repair that stands in the way of an edit, and every cell is named by the id in the file.
fn editable(page: &Page) -> bool {
    let r = &page.repairs;
    let repaired = r.missing_ids + r.duplicate_ids + r.missing_parents + r.unknown_parents + r.cut_parents + r.cut_texts + r.dropped_styles;
    repaired == 0 && !r.no_root && !page.layers.is_empty() && page.cells.iter().all(|c| c.item_id == c.id && c.id != page.root_id)
}

/// The page read again from its text.
fn read_page(xml: &str, old: &Page, index: usize, limits: &Limits) -> Result<Page, String> {
    let raw = RawPage { id: old.id.clone(), name: Some(old.name.clone()), xml: xml.to_string(), compressed: old.compressed };
    let mut page = model::build_page(&raw, old.item_id.clone(), index, limits, &mut Tally::default(), &mut 0).map_err(|e| e.to_string())?;
    page.name.clone_from(&old.name);
    Ok(page)
}

/// Makes the replacements (ranges of `xml`, not overlapping) and says how to take them back.
fn replace(xml: &str, mut parts: Vec<(Range<usize>, String)>) -> Result<(String, Vec<Splice>), String> {
    parts.sort_by_key(|(r, _)| (r.start, r.end));
    let mut out = String::with_capacity(xml.len());
    let mut back = Vec::with_capacity(parts.len());
    let mut done = 0;
    for (range, new) in parts {
        if range.start < done || range.end > xml.len() || !xml.is_char_boundary(range.start) || !xml.is_char_boundary(range.end) {
            return Err(INVALID_AFTER.to_string());
        }
        out.push_str(&xml[done..range.start]);
        back.push(Splice { at: out.len(), now: new.clone(), was: xml[range.clone()].to_string() });
        out.push_str(&new);
        done = range.end;
    }
    out.push_str(&xml[done..]);
    Ok((out, back))
}

/// The replacements that take `splices` back; the text has to be what they say it is.
fn restoring(xml: &str, splices: &[Splice]) -> Result<Vec<(Range<usize>, String)>, String> {
    splices
        .iter()
        .map(|s| {
            let end = s.at.checked_add(s.now.len()).ok_or(INVALID_AFTER)?;
            (xml.get(s.at..end) == Some(s.now.as_str())).then(|| (s.at..end, s.was.clone())).ok_or_else(|| "This change cannot be undone: the page is not as it was left.".to_string())
        })
        .collect()
}

/// What the ops of one call did.
#[derive(Debug)]
pub(crate) struct Applied {
    pub(crate) removed: Vec<String>,
    pub(crate) inverse: Vec<EditOp>,
}

impl Editor {
    /// The editor of the file, or why the file is not edited.
    pub(crate) fn new(bytes: &[u8], diagram: &Diagram, limits: &Limits) -> Result<Editor, String> {
        let found = container::open(bytes, limits).map_err(|e| e.to_string())?;
        if !matches!(found.kind, Kind::Mxfile | Kind::Model) {
            return Err(PICTURE_FILE.to_string());
        }
        let bom = bytes.starts_with(&[0xEF, 0xBB, 0xBF]);
        let text = std::str::from_utf8(&bytes[if bom { 3 } else { 0 }..]).map_err(|_| PACKING.to_string())?.to_string();
        if !utf8_declared(&text) {
            return Err(ENCODING.to_string());
        }
        let (places, modified) = places(&text, &found.pages, limits).map_err(|e| e.to_string())?;
        if places.len() != diagram.pages.len() {
            return Err(PACKING.to_string());
        }
        let pages = found
            .pages
            .into_iter()
            .zip(places)
            .zip(&diagram.pages)
            .map(|((raw, place), page)| {
                let place = if editable(page) { place } else { Err(DAMAGED) };
                PageText { original: raw.xml.clone(), current: raw.xml, place }
            })
            .collect::<Vec<_>>();
        match pages.iter().find_map(|p| p.place.as_ref().err()) {
            // a file of which no page can be changed is read-only as a whole
            Some(&why) if pages.iter().all(|p| p.place.is_err()) => Err(why.to_string()),
            _ => Ok(Editor { text, bom, pages, modified }),
        }
    }

    /// Makes the ops on page `index` of `diagram`, all or nothing: the diagram and the text change only when every op worked.
    pub(crate) fn apply(&mut self, diagram: &mut Diagram, index: usize, ops: &[EditOp], limits: &Limits, cancelled: &dyn Fn() -> bool) -> Result<Applied, String> {
        let text = self.pages.get(index).ok_or("The diagram has no such page.")?;
        text.place.as_ref().map_err(|why| why.to_string())?;
        if ops.len() > MAX_EDIT_OPS {
            return Err("There are too many changes in one step.".to_string());
        }
        let mut xml = text.current.clone();
        let mut page = diagram.pages[index].clone();
        let (mut inverse, mut size) = (Vec::new(), 0usize);
        for op in ops {
            if cancelled() {
                return Err(crate::session::CANCELLED.to_string());
            }
            let parts = match op {
                EditOp::Restore { splices } => restoring(&xml, splices)?,
                other => ops::parts(&xml, &page, other, limits)?,
            };
            if parts.is_empty() {
                continue;
            }
            let (next, splices) = replace(&xml, parts)?;
            size = splices.iter().fold(size, |n, s| n.saturating_add(s.now.len() + s.was.len()));
            if size > MAX_SPLICE_BYTES {
                return Err(TOO_LARGE_UNDO.to_string());
            }
            page = read_page(&next, &page, index, limits)?;
            if !editable(&page) {
                return Err(INVALID_AFTER.to_string());
            }
            xml = next;
            inverse.push(EditOp::Restore { splices });
        }
        self.check_size(diagram, index, &xml, &page, limits)?;
        inverse.reverse();
        // what is gone, whatever op took it: a delete, or a restore that takes an insert back
        let there: HashSet<&str> = page.cells.iter().map(|c| c.item_id.as_str()).collect();
        let removed = diagram.pages[index].cells.iter().filter(|c| !there.contains(c.item_id.as_str())).map(|c| c.item_id.clone()).collect();
        diagram.pages[index] = page;
        self.pages[index].current = xml;
        Ok(Applied { removed, inverse })
    }

    /// The edited file stays within what the reader accepts.
    fn check_size(&self, diagram: &Diagram, index: usize, xml: &str, page: &Page, limits: &Limits) -> Result<(), String> {
        let others = |i: usize| i != index;
        let unpacked: usize = self.pages.iter().enumerate().filter(|(i, _)| others(*i)).map(|(_, p)| p.current.len()).sum();
        let cells: usize = diagram.pages.iter().enumerate().filter(|(i, _)| others(*i)).map(|(_, p)| p.cells.len()).sum();
        let fits = unpacked.saturating_add(xml.len()) <= limits.unpacked_bytes && cells.saturating_add(page.cells.len()) < limits.cells_per_file;
        fits.then_some(()).ok_or_else(|| "The diagram would be too large, so the change was not made.".to_string())
    }

    /// The file as it is now. Without a change it is the bytes that were opened; `now` then is not used (EXT-354). The result is read again and
    /// its pages have to be the edited ones, or nothing is given out.
    pub(crate) fn save(&self, now: Option<&str>, limits: &Limits) -> Result<Vec<u8>, String> {
        let mut parts = Vec::new();
        for page in &self.pages {
            if page.current == page.original {
                continue;
            }
            let place = page.place.as_ref().map_err(|why| why.to_string())?;
            let written = if place.compressed { pack_page(&page.current) } else { page.current.clone() };
            parts.push((place.range.clone(), written));
        }
        if let (false, Some(range), Some(now)) = (parts.is_empty(), &self.modified, now) {
            parts.push((range.clone(), ops::attribute_text(now)));
        }
        let (text, _) = replace(&self.text, parts)?;
        let mut bytes = if self.bom { vec![0xEF, 0xBB, 0xBF] } else { Vec::new() };
        bytes.extend_from_slice(text.as_bytes());
        if bytes.len() > limits.file_bytes {
            return Err("The diagram is too large to be saved.".to_string());
        }
        let again = container::open(&bytes, limits).map_err(|e| format!("The file to be written cannot be read again, so it was not written. {e}"))?;
        if !again.pages.iter().map(|p| &p.xml).eq(self.pages.iter().map(|p| &p.current)) {
            return Err("The file to be written is not the edited diagram, so it was not written.".to_string());
        }
        Ok(bytes)
    }
}
