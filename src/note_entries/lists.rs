//! Which entries each menu has, in which order and with which lines between them (EDIT-328, EDIT-332). The toolbar's menus
//! and the right-click menu walk these lists; neither has a list of its own.

use super::row::Columns;
use super::{callouts, headings, inserts, links, of, sources, template, Item, What};
use crate::callout::Kind;
use crate::format::Cmd;
use crate::i18n::tr;
use crate::markdown::Align;
use eframe::egui::Ui;

/// One line of a menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    Rule,
    Entry(Item),
    /// an entry that opens a list
    Sub(Sub),
}

/// A list that opens from a line of another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sub {
    Headings,
    Lists,
    Callouts,
    Templates,
    Highlight,
    Font,
}

impl Sub {
    /// The line that opens the list.
    pub fn item(self) -> Item {
        match self {
            Sub::Headings => headings(),
            Sub::Lists => Item::plain(tr("menu-list"), Cmd::Bullet),
            Sub::Callouts => callouts(),
            Sub::Templates => template(),
            Sub::Highlight => Item::plain(tr("menu-highlight-colour"), Cmd::HighlightColour(None)),
            Sub::Font => Item::plain(tr("menu-font-colour"), Cmd::FontColour(None)),
        }
    }
}

/// The commands for lists, the inline styles and the alignments with clear formatting, in their order.
pub const LISTS: [Cmd; 3] = [Cmd::Bullet, Cmd::Numbered, Cmd::Task];
pub const STYLES: [Cmd; 5] = [Cmd::Bold, Cmd::Italic, Cmd::Strike, Cmd::Highlight, Cmd::Code];
pub const ALIGNS: [Cmd; 4] = [Cmd::Align(Align::Left), Cmd::Align(Align::Center), Cmd::Align(Align::Right), Cmd::Clear];

fn commands(cmds: &[Cmd]) -> Vec<Line> {
    cmds.iter().map(|c| Line::Entry(of(*c))).collect()
}

/// Link ▾ and Link to ▸ (EDIT-330).
pub fn link_menu() -> Vec<Line> {
    let mut out: Vec<Line> = links().into_iter().map(Line::Entry).collect();
    let sources = sources();
    if !sources.is_empty() {
        out.push(Line::Rule);
    }
    out.extend(sources.into_iter().map(Line::Entry));
    out
}

/// Insert ▾ (EDIT-331), which Insert ▸ has below [`insert_first`]. What the link sources can insert stands below a line.
pub fn insert_menu() -> Vec<Line> {
    let mut out = vec![];
    let mut parted = false;
    for item in inserts() {
        if matches!(item.what, What::Insert(_)) && !std::mem::replace(&mut parted, true) {
            out.push(Line::Rule);
        }
        out.push(match item.what {
            What::Cmd(Cmd::Callout(_)) => Line::Sub(Sub::Callouts),
            What::Template => Line::Sub(Sub::Templates),
            _ => Line::Entry(item),
        });
    }
    out
}

/// What Insert ▸ of the right-click menu has on top: the toolbar has a button for each (EDIT-331).
pub fn insert_first() -> Vec<Line> {
    let mut out = vec![Line::Sub(Sub::Headings), Line::Sub(Sub::Lists)];
    out.extend(commands(&[Cmd::Quote]));
    out.push(Line::Rule);
    out
}

/// Format ▸ (EDIT-322).
pub fn format_menu() -> Vec<Line> {
    let mut out = commands(&STYLES);
    out.extend([Line::Rule, Line::Sub(Sub::Highlight), Line::Sub(Sub::Font), Line::Rule]);
    out.extend(commands(&ALIGNS));
    out
}

pub fn list_menu() -> Vec<Line> {
    commands(&LISTS)
}

/// Normal text, then the levels 1 to 6.
pub fn heading_menu() -> Vec<Line> {
    (0..=6).map(|n| Line::Entry(of(Cmd::Heading(n)))).collect()
}

/// The built-in callout types (EDIT-200).
pub fn callout_menu() -> Vec<Line> {
    Kind::BUILTIN.iter().map(|k| Line::Entry(of(Cmd::Callout(*k)))).collect()
}

/// The colours of a list: the presets, then none. `font`: the font colour, otherwise the highlight.
pub fn colour_menu(font: bool, presets: &[[u8; 3]]) -> Vec<Line> {
    let cmd = if font { Cmd::FontColour } else { Cmd::HighlightColour };
    presets.iter().map(|c| Some(*c)).chain([None]).map(|c| Line::Entry(of(cmd(c)))).collect()
}

/// The columns of a list: whether some entry has a picture, some line opens a list, and what is typed in its rows.
pub fn columns(ui: &Ui, lines: &[Line]) -> Columns {
    let icons = lines.iter().any(|l| matches!(l, Line::Entry(item) if item.picture().is_some()));
    let arrows = lines.iter().any(|l| matches!(l, Line::Sub(_)));
    let typed: Vec<String> = lines
        .iter()
        .filter_map(|l| match l {
            Line::Rule => None,
            Line::Entry(item) => Some(item.syntax.clone()),
            Line::Sub(sub) => Some(sub.item().syntax),
        })
        .collect();
    Columns::new(ui, icons, arrows, typed.iter().map(String::as_str))
}

/// Draw the lines of a list: the lines between the groups here, everything else by `draw`, which is given the columns of the
/// list, so that the names, what is typed and the keys of all its rows stand below each other.
pub fn walk(ui: &mut Ui, lines: &[Line], mut draw: impl FnMut(&mut Ui, &Line, Columns)) {
    let columns = columns(ui, lines);
    for line in lines {
        match line {
            Line::Rule => {
                ui.separator();
            }
            _ => draw(ui, line, columns),
        }
    }
}

/// Where the two menus differ on purpose: what only one of them has, and why. The test that compares them reads it.
#[cfg(test)]
pub const MEANT: [(Only, &str, &str); 10] = [
    (Only::RightClick, "menu-heading", "Insert: the toolbar has a button for headings"),
    (Only::RightClick, "menu-list", "Insert: the toolbar has buttons for bullet, numbered and task lists"),
    (Only::RightClick, "menu-quote", "Insert: the toolbar has a button for a quote"),
    (Only::RightClick, "menu-thesis", "the toolbar has the thesis bar for these"),
    (Only::RightClick, "the entries of the clicked place", "there is a place only where a click was, with Copy code"),
    (Only::RightClick, "menu-cut, menu-copy, menu-paste, menu-select-all", "clipboard entries, of the text under the menu"),
    (Only::RightClick, "menu-citation, menu-reference, menu-label", "Thesis: the thesis bar has a button for each"),
    (Only::Toolbar, "the thesis bar's Part and Captions", "they set properties of the note, which the right-click menu has no entry for"),
    (Only::Toolbar, "toolbar-choose", "it chooses the buttons of the toolbar"),
    (Only::Toolbar, "toolbar-custom-colour", "the colour picker and the digit keys (0 for none) belong to the open palette of the toolbar"),
];

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Only {
    RightClick,
    Toolbar,
}
