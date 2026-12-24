//! The files the test helper can edit: lines of the form `id x y` for a box of 40 by 30, `page <id>` for the start of a page (the first is `p1`), and `#` comments that no page shows; the
//! first line is `boxes`.
#![cfg(test)]

use super::testkit::{page_json, SaveOut};
use shale_source_protocol::{DiagramPageInfo, DisplayItem, DisplayPage, EditOp, ItemKind};

#[derive(Clone)]
enum Line {
    Page(String),
    Item(String, f64, f64),
    Other(String),
}

/// The items of one page: id, x and y.
type Items<'a> = Vec<(&'a str, f64, f64)>;

pub(super) struct Boxes {
    lines: Vec<Line>,
    pub revision: u64,
}

impl Boxes {
    pub(super) fn parse(bytes: &[u8]) -> Option<Boxes> {
        let text = std::str::from_utf8(bytes).ok()?;
        let rest = text.strip_prefix("boxes\n")?;
        let line = |l: &str| {
            let words: Vec<&str> = l.split(' ').collect();
            match words.as_slice() {
                ["page", id] => Line::Page((*id).to_string()),
                [id, x, y] => match (x.parse(), y.parse()) {
                    (Ok(x), Ok(y)) => Line::Item((*id).to_string(), x, y),
                    _ => Line::Other(l.to_string()),
                },
                _ => Line::Other(l.to_string()),
            }
        };
        Some(Boxes { lines: rest.lines().map(line).collect(), revision: 1 })
    }

    fn text(lines: &[Line]) -> Vec<u8> {
        let mut out = "boxes\n".to_string();
        for line in lines {
            out += match line {
                Line::Page(id) => format!("page {id}"),
                Line::Item(id, x, y) => format!("{id} {x} {y}"),
                Line::Other(text) => text.clone(),
            }
            .as_str();
            out.push('\n');
        }
        out.into_bytes()
    }

    /// The pages with their items.
    fn split(&self) -> Vec<(String, Items<'_>)> {
        let mut pages = vec![("p1".to_string(), Vec::new())];
        for line in &self.lines {
            match line {
                Line::Page(id) => pages.push((id.clone(), Vec::new())),
                Line::Item(id, x, y) => pages.last_mut().into_iter().for_each(|p| p.1.push((id.as_str(), *x, *y))),
                Line::Other(_) => {}
            }
        }
        pages
    }

    pub(super) fn pages(&self) -> Vec<DiagramPageInfo> {
        self.split().into_iter().map(|(id, _)| DiagramPageInfo { name: id.clone(), id }).collect()
    }

    pub(super) fn page_json(&self, page: &str) -> Vec<u8> {
        let mut shown: DisplayPage = serde_json::from_slice(&page_json(page, 0)).unwrap();
        for (id, items) in self.split() {
            if id == page {
                shown.items = items.iter().map(|(id, x, y)| DisplayItem::new(id, "l1", ItemKind::Placeholder, [*x, *y, 40.0, 30.0])).collect();
            }
        }
        serde_json::to_vec(&shown).unwrap()
    }

    /// The last item of the first page is gone.
    pub(super) fn lose_an_item(&mut self) {
        let end = self.lines.iter().position(|l| matches!(l, Line::Page(_))).unwrap_or(self.lines.len());
        if let Some(at) = self.lines[..end].iter().rposition(|l| matches!(l, Line::Item(..))) {
            self.lines.remove(at);
        }
    }

    /// `move` only; the answer is the ops that undo these.
    pub(super) fn apply(&mut self, ops: &[EditOp]) -> Result<Vec<EditOp>, &'static str> {
        let mut inverse = Vec::new();
        for op in ops {
            let EditOp::Move { ids, dx, dy } = op else { return Err("this op is not known") };
            for wanted in ids {
                let found = self.lines.iter_mut().find_map(|l| match l {
                    Line::Item(id, x, y) if id == wanted => Some((x, y)),
                    _ => None,
                });
                let Some((x, y)) = found else { return Err("no such item") };
                (*x, *y) = (*x + dx, *y + dy);
            }
            inverse.insert(0, EditOp::Move { ids: ids.clone(), dx: -dx, dy: -dy });
        }
        self.revision += 1;
        Ok(inverse)
    }

    pub(super) fn save(&self, how: SaveOut, original: Vec<u8>) -> Vec<u8> {
        let mut lines = self.lines.clone();
        match how {
            SaveOut::Good | SaveOut::EditLosesItem => {}
            SaveOut::Damaged => return b"damaged".to_vec(),
            SaveOut::Empty => return Vec::new(),
            SaveOut::TooBig => return vec![b'#'; (1 << 20) + 1],
            SaveOut::Stale => return original,
            SaveOut::LostPage => {
                let at = lines.iter().rposition(|l| matches!(l, Line::Page(_))).unwrap_or(lines.len());
                lines.truncate(at);
            }
            SaveOut::LostItem => {
                let mut kept = Boxes { lines, revision: 0 };
                kept.lose_an_item();
                lines = kept.lines;
            }
            SaveOut::LostComment => lines.retain(|l| !matches!(l, Line::Other(_))),
        }
        Boxes::text(&lines)
    }
}
