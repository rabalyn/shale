//! The rows the Insert and the Link list of the toolbar give to the list of the keyboard (`key_list`): those of
//! `note_entries::lists`, which the mouse menus draw too.

use super::key_list::{Does, Row};
use super::{enabled_entry, Act, Palettes};
use crate::i18n::tr;
use crate::note_entries::lists::{self, Line, Sub};
use crate::note_entries::Item;

/// Why a row is grey: in a table cell only what keeps to its line can be chosen.
fn off(enabled: bool) -> Option<String> {
    (!enabled).then(|| tr("menu-off-table-cell"))
}

/// The row of a line of a list; none for a line between groups and for the lists the row of buttons has.
fn row_of(line: Line, cell: bool) -> Option<Row<Act>> {
    match line {
        Line::Rule => None,
        Line::Sub(sub @ (Sub::Callouts | Sub::Templates)) => Some(Row { item: sub.item(), does: Does::Open(sub), off: off(!cell), on: false }),
        Line::Sub(_) => None,
        Line::Entry(item) => Some(Row { off: off(enabled_entry(&item, cell)), does: Does::Act(Act::Do(item.what.clone())), item, on: false }),
    }
}

/// The rows of the Link list (`link`) or the Insert list, or of the list `sub` inside it.
pub(super) fn rows(link: bool, sub: Option<Sub>, cell: bool, palettes: &Palettes) -> Vec<Row<Act>> {
    let lines = match sub {
        None if link => lists::link_menu(),
        None => lists::insert_menu(),
        Some(Sub::Templates) => {
            let of = |(id, name): (String, String)| Row { item: Item::plain(name, crate::format::Cmd::Bullet), does: Does::Act(Act::Template(id)), off: off(!cell), on: false };
            return (palettes.template_names)().into_iter().map(of).collect();
        }
        Some(_) => return lists::callout_menu().into_iter().filter_map(|l| row_of(l, cell)).map(|r| Row { off: off(!cell), ..r }).collect(),
    };
    lines.into_iter().filter_map(|l| row_of(l, cell)).collect()
}
