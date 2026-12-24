//! Links and the index (DIO-088, DIO-089): the `link` and the `tooltip` of a cell go on its item as text, and the host opens a link only on a click
//! (EXT-361). `index` gives the texts and the links of every page for the search, the backlinks and the graph (EXT-363), within the limits of the
//! protocol. Nothing is opened or fetched here.

use crate::answer::MAX_ANSWER;
use crate::limits::Limits;
use crate::model::{Cell, Diagram};
use crate::scene::text::Names;
use crate::style::Style;
use shale_source_protocol::{DisplayItem, IndexedPage, MAX_DISPLAY_ITEMS, MAX_LINK_CHARS, MAX_NAME_CHARS, MAX_TEXT_CHARS, MAX_TOOLTIP_CHARS};

/// A link as the protocol takes it: no control character, at most 2,048 characters; none when nothing is left.
pub fn clean_link(text: &str) -> Option<String> {
    let out: String = text.chars().filter(|c| !c.is_control()).take(MAX_LINK_CHARS).collect();
    Some(out).filter(|o| !o.trim().is_empty())
}

/// A tooltip: line feeds and tabs stay, at most 1,000 characters.
pub fn clean_tooltip(text: &str) -> Option<String> {
    let out: String = text.chars().filter(|c| *c == '\n' || *c == '\t' || !c.is_control()).take(MAX_TOOLTIP_CHARS).collect();
    Some(out).filter(|o| !o.trim().is_empty())
}

/// A name without control characters, at most 200 characters.
pub fn clean_name(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(MAX_NAME_CHARS).collect()
}

/// Puts the `link` and the `tooltip` of the cell on its item.
pub fn attach(item: &mut DisplayItem, cell: &Cell) {
    if let Some(w) = &cell.wrapper {
        item.link = w.link.as_deref().and_then(clean_link);
        item.tooltip = w.tooltip.as_deref().and_then(clean_tooltip);
    }
}

/// For each page: its id and name, the texts of its cells (placeholders put in) and their links, in the order of the cells.
pub fn index(diagram: &Diagram, limits: &Limits) -> Vec<IndexedPage> {
    index_within(diagram, limits, MAX_ANSWER, &|| false)
}

/// [`index`], which stops collecting when the texts and links have together `room` bytes: more never fits in an answer.
pub(crate) fn index_within(diagram: &Diagram, limits: &Limits, mut room: usize, cancelled: &dyn Fn() -> bool) -> Vec<IndexedPage> {
    let count = diagram.pages.len();
    diagram
        .pages
        .iter()
        .enumerate()
        .map(|(n, page)| {
            let names = Names::new(page, n + 1, count);
            let mut texts: Vec<String> = Vec::new();
            let mut links: Vec<String> = Vec::new();
            for (i, cell) in page.cells.iter().enumerate() {
                if room == 0 || cancelled() {
                    break;
                }
                if texts.len() < MAX_DISPLAY_ITEMS {
                    let style = Style::parse(&cell.style).with_defaults(cell.kind);
                    let text: String = names.label(i, &style, limits).text().chars().take(MAX_TEXT_CHARS).collect();
                    if !text.trim().is_empty() {
                        room = room.saturating_sub(text.len() + 1);
                        texts.push(text);
                    }
                }
                if let Some(link) = cell.wrapper.as_ref().and_then(|w| w.link.as_deref()).and_then(clean_link) {
                    if links.len() < MAX_DISPLAY_ITEMS {
                        room = room.saturating_sub(link.len() + 1);
                        links.push(link);
                    }
                }
            }
            IndexedPage { id: page.item_id.clone(), name: clean_name(&page.name), texts, links }
        })
        .collect()
}
