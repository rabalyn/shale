//! The menus of the thesis bar used by the keyboard alone (KEY-090, KEY-015): their rows for the list of
//! `format_bar::key_list`, and where it stands.

use super::edit::{self, CaptionAt, Floats, Insertion, Op, Part};
use super::{Info, Look, Menu, Request, ThesisBar};
use crate::format_bar::key_list::{Does, KeyList, Row, Source};
use crate::i18n::tr;
use crate::note_entries::Item;
use eframe::egui::{self, Pos2, Ui};

/// The menus in the order of their buttons.
const ORDER: [Menu; 3] = [Menu::Insert, Menu::Part, Menu::Captions];

/// A row that asks for `op`; `typed`: what a person types for the same thing.
fn row(name: String, typed: String, op: Op) -> Row<Request> {
    let mut item = Item::plain(name, crate::format::Cmd::Bullet);
    item.syntax = typed;
    Row { item, does: Does::Act(Request::Op(op)), off: None, on: false }
}

fn rows(menu: Menu, info: &Info) -> Vec<Row<Request>> {
    let cell = |r: Row<Request>| match info.cell {
        true => Row { off: Some(tr("menu-off-table-cell")), ..r },
        false => r,
    };
    match menu {
        Menu::Insert => Insertion::menu()
            .into_iter()
            .flatten()
            .map(|i| match i {
                Insertion::Marker(m) => {
                    let off = edit::has_marker(info.note, m).then(|| tr("menu-off-marker"));
                    Row { off, ..row(i.label().to_string(), i.typed(), Op::Marker(m)) }
                }
                Insertion::Block(b) => row(i.label().to_string(), i.typed(), Op::Block(b)),
            })
            .map(cell)
            .collect(),
        Menu::Part => Part::ALL.into_iter().map(|part| cell(row(part.label().to_string(), String::new(), Op::Part { part, in_book: info.in_book }))).collect(),
        Menu::Captions => {
            let text = info.captions_in.map_or(info.note, |t| t.text);
            let mut rows = Vec::new();
            for (floats, name) in [(Floats::Tables, "Table"), (Floats::Figures, "Figure")] {
                let now = edit::caption_at(text, floats);
                for (at, word) in [(CaptionAt::Above, "above"), (CaptionAt::Below, "below"), (CaptionAt::Default, "default")] {
                    let r = row(format!("{name} captions {word}"), String::new(), Op::Captions { floats, at });
                    rows.push(cell(Row { on: now == at, ..r }));
                }
            }
            rows
        }
    }
}

impl ThesisBar {
    /// The key of the list of `menu`: it opens with the keyboard in it, and closes again.
    pub fn key_list(&mut self, menu: Menu) {
        self.by_keys = match &self.by_keys {
            Some(open) if open.menu == menu => None,
            _ => Some(KeyList::new(menu)),
        };
    }

    /// Is a list that takes the keys open?
    pub fn keys_open(&self) -> bool {
        self.by_keys.is_some()
    }

    pub fn close_keys(&mut self) {
        self.by_keys = None;
    }

    /// Close the list when the note it stands over is not the one of the last frame.
    pub fn keep_keys(&mut self, note: u64, frame: u64) {
        if self.by_keys.as_mut().is_some_and(|l| !l.stays(note, frame)) {
            self.close_keys();
        }
    }

    /// One frame of the open list at `at`; what was chosen.
    pub fn keys_at(&mut self, ui: &mut Ui, at: Pos2, info: &Info, look: Look) -> Option<Request> {
        let list = self.by_keys.as_mut()?;
        let menu = list.menu;
        let rows = |_| rows(menu, info);
        let above = info.captions_in.filter(|_| menu == Menu::Captions).map(|t| format!("in {}, the top note of the book", t.name));
        let layer = egui::Id::unique(("insert-keys", look.editor));
        let done = list.show(ui, at, &Source { layer, rows: &rows, above, keys: look.keys, icon: &|_, _, _, _| {} });
        if done.close {
            self.by_keys = None;
        }
        done.act
    }

    /// The list below its button (`buttons`, in the order of the menus). An arrow pressed while the mouse's menu is open
    /// takes it over (EDIT-492).
    pub(super) fn keys_under(&mut self, ui: &mut Ui, info: &Info, look: Look, buttons: &[egui::Response]) -> Option<Request> {
        for (menu, button) in ORDER.into_iter().zip(buttons) {
            let id = egui::Popup::default_response_id(button);
            if egui::Popup::is_id_open(ui.ctx(), id) && ui.input(|i| i.key_pressed(egui::Key::ArrowDown) || i.key_pressed(egui::Key::ArrowUp)) {
                egui::Popup::close_id(ui.ctx(), id);
                self.by_keys = Some(KeyList::new(menu));
            }
        }
        let open = self.by_keys.as_ref()?.menu;
        let at = ORDER.iter().zip(buttons).find(|(m, _)| **m == open)?.1.rect.left_bottom();
        self.keys_at(ui, at, info, look)
    }
}
