//! The files the test helper can edit: lines of the form `id x y` for a box of 40 by 30 (followed by `key=value` words for what an edit changed: `w`, `h`, `text`, `from`, `to` and the style keys), `page <id>` for the start of a page (the first is `p1`), and `#` comments that no page shows; the
//! first line is `boxes`.
#![cfg(test)]

use super::testkit::{page_json, SaveOut};
use shale_source_protocol::{DiagramPageInfo, DisplayItem, DisplayPage, EditOp, ItemKind, Splice};

#[derive(Clone)]
enum Line {
    Page(String),
    Item(String, f64, f64, Extra),
    Other(String),
}

/// The `key=value` words of a line, in the order they were set.
type Extra = Vec<(String, String)>;

/// The items of one page: id, x, y and the words.
type Items<'a> = Vec<(&'a str, f64, f64, &'a Extra)>;

fn set(extra: &mut Extra, key: &str, value: Option<String>) {
    let at = extra.iter().position(|(k, _)| k == key);
    match (at, value) {
        (Some(at), Some(value)) => extra[at].1 = value,
        (Some(at), None) => drop(extra.remove(at)),
        (None, Some(value)) => extra.push((key.to_string(), value)),
        (None, None) => {}
    }
}

fn get<'a>(extra: &'a Extra, key: &str) -> Option<&'a str> {
    extra.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

fn size(extra: &Extra, key: &str, other: f64) -> f64 {
    get(extra, key).and_then(|v| v.parse().ok()).unwrap_or(other)
}

/// The item of one line: its text, if it has one, as one run.
fn item(id: &str, x: f64, y: f64, extra: &Extra) -> DisplayItem {
    let bounds = [x, y, size(extra, "w", 40.0), size(extra, "h", 30.0)];
    let mut item = DisplayItem::new(id, "l1", ItemKind::Placeholder, bounds);
    if let Some(text) = get(extra, "text") {
        let text = serde_json::json!({"rect": bounds, "align": "center", "valign": "middle", "runs": [{"text": text.replace('+', " "), "size": 12.0}]});
        item.texts = serde_json::from_value(text).into_iter().collect();
    }
    item
}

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
                [id, x, y, rest @ ..] if rest.iter().all(|w| w.contains('=')) => match (x.parse(), y.parse()) {
                    (Ok(x), Ok(y)) => Line::Item((*id).to_string(), x, y, rest.iter().filter_map(|w| w.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect()),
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
                Line::Item(id, x, y, extra) => extra.iter().fold(format!("{id} {x} {y}"), |line, (k, v)| format!("{line} {k}={v}")),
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
                Line::Item(id, x, y, extra) => pages.last_mut().into_iter().for_each(|p| p.1.push((id.as_str(), *x, *y, extra))),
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
                shown.items = items.iter().map(|(id, x, y, extra)| item(id, *x, *y, extra)).collect();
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

    fn find(&mut self, wanted: &str) -> Result<(&mut f64, &mut f64, &mut Extra), &'static str> {
        let found = self.lines.iter_mut().find_map(|l| match l {
            Line::Item(id, x, y, extra) if id == wanted => Some((x, y, extra)),
            _ => None,
        });
        found.ok_or("no such item")
    }

    fn add(&mut self, id: &str, x: f64, y: f64, extra: Extra) -> Result<(), &'static str> {
        if self.find(id).is_ok() {
            return Err("the id is taken");
        }
        let end = self.lines.iter().position(|l| matches!(l, Line::Page(_))).unwrap_or(self.lines.len());
        self.lines.insert(end, Line::Item(id.to_string(), x, y, extra));
        Ok(())
    }

    fn one(&mut self, op: &EditOp, removed: &mut Vec<String>) -> Result<(), &'static str> {
        let word = |v: &str| v.replace(' ', "+");
        match op {
            EditOp::Move { ids, dx, dy } => {
                for id in ids {
                    let (x, y, _) = self.find(id)?;
                    (*x, *y) = (*x + dx, *y + dy);
                }
            }
            EditOp::Resize { id, dx, dy, dw, dh } => {
                let (x, y, extra) = self.find(id)?;
                (*x, *y) = (*x + dx, *y + dy);
                let (w, h) = (size(extra, "w", 40.0) + dw, size(extra, "h", 30.0) + dh);
                set(extra, "w", Some(w.to_string()));
                set(extra, "h", Some(h.to_string()));
            }
            EditOp::SetText { id, text } => set(self.find(id)?.2, "text", Some(word(text))),
            EditOp::SetStyle { ids, key, value } => {
                for id in ids {
                    let key = serde_json::to_value(key).ok().and_then(|v| v.as_str().map(str::to_string)).ok_or("key")?;
                    set(self.find(id)?.2, &key, value.clone());
                }
            }
            EditOp::Insert { id, x, y, width, height, text, .. } => {
                let mut extra = vec![("w".to_string(), width.to_string()), ("h".to_string(), height.to_string())];
                if !text.is_empty() {
                    set(&mut extra, "text", Some(word(text)));
                }
                self.add(id, *x, *y, extra)?;
            }
            EditOp::Connect { id, source, target, .. } => {
                self.find(source)?;
                self.find(target)?;
                self.add(id, 0.0, 0.0, vec![("from".to_string(), source.clone()), ("to".to_string(), target.clone())])?;
            }
            EditOp::Delete { ids } => {
                for wanted in ids {
                    self.find(wanted)?;
                    self.lines.retain(|l| !matches!(l, Line::Item(id, ..) if id == wanted));
                    removed.push(wanted.clone());
                }
            }
            EditOp::Restore { .. } => return Err("restore stands alone"),
        }
        Ok(())
    }

    /// The answer is the ops that undo these, and the ids of the items that are gone.
    pub(super) fn apply(&mut self, ops: &[EditOp]) -> Result<(Vec<EditOp>, Vec<String>), &'static str> {
        let before = String::from_utf8(Boxes::text(&self.lines)).map_err(|_| "text")?;
        let mut removed = Vec::new();
        for op in ops {
            match op {
                EditOp::Restore { splices } => {
                    let was = splices.first().ok_or("no splice")?.was.clone();
                    self.lines = Boxes::parse(was.as_bytes()).ok_or("splice")?.lines;
                }
                op => self.one(op, &mut removed)?,
            }
        }
        let now = String::from_utf8(Boxes::text(&self.lines)).map_err(|_| "text")?;
        // (as the real add-on: ops that change nothing have nothing to take back)
        if now == before {
            return Ok((Vec::new(), removed));
        }
        self.revision += 1;
        Ok((vec![EditOp::Restore { splices: vec![Splice { at: 0, now, was: before }] }], removed))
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
