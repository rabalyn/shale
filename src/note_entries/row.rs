//! How a row of a menu is drawn (EDIT-328, EDIT-332), the same in the toolbar's menus and the right-click menu: icon, name,
//! what is typed for the same thing and the key.

use super::{key_of, Item, Keys};
use crate::callout::Kind;
use crate::theme;
use eframe::egui::containers::menu::SubMenuButton;
use eframe::egui::{self, Align2, Atom, AtomExt as _, Color32, Pos2, Rect, Response, RichText, Stroke, Ui, Vec2};

/// Paints the icon with a name of the host's icon set into a rectangle.
pub type PaintNamed<'a> = dyn Fn(&egui::Painter, Rect, &str, Color32) + 'a;

/// The side of an icon and the room between it and the name.
pub const ICON: f32 = 16.0;
pub const GAP: f32 = 8.0;

/// The widths of the two columns behind the names.
const SYNTAX_WIDTH: f32 = 140.0;
const KEY_WIDTH: f32 = 96.0;

/// What is drawn in front of a name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Picture {
    /// an icon of the host's icon set
    Named(String),
    /// the icon of a callout type, in the colour of its bar
    Callout(Kind),
    /// a square of the colour
    Swatch([u8; 3]),
}

/// What all the rows of one list share, so that their columns stand below each other.
#[derive(Clone, Copy, Debug, Default)]
pub struct Columns {
    /// some row has a picture: every row leaves room for one
    pub icons: bool,
    /// some row opens a list: every row leaves room for its arrow
    pub arrows: bool,
    /// the width of the column of what is typed
    typed: f32,
}

impl Columns {
    /// `typed`: what is typed in the rows of the list. A longer text (a marker of the thesis) widens the column, and so the
    /// menu, for all rows.
    pub fn new<'a>(ui: &Ui, icons: bool, arrows: bool, typed: impl IntoIterator<Item = &'a str>) -> Self {
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let widest = typed.into_iter().map(|t| ui.painter().layout_no_wrap(t.to_owned(), font.clone(), Color32::PLACEHOLDER).size().x.ceil());
        Self { icons, arrows, typed: widest.fold(SYNTAX_WIDTH, f32::max) }
    }
}

/// The columns of a menu row: room for an icon, the name, a hint behind it, what is typed (monospace), the key and, last,
/// the arrow of a row that `opens` a list, or its room.
pub fn atoms(ui: &Ui, name: impl Into<RichText>, hint: &str, (syntax, key): (&str, &str), columns: Columns, opens: bool) -> egui::Atoms<'static> {
    // a column of a fixed width needs the height of its line too, or its text hangs below the name
    let height = ui.text_style_height(&egui::TextStyle::Monospace);
    let mut atoms = egui::Atoms::default();
    if columns.icons {
        // the button puts its own gap between two columns, which is part of the room behind the icon
        atoms.push_right(Atom::default().atom_size(Vec2::new(ICON + GAP - ui.spacing().icon_spacing, ICON)));
    }
    atoms.push_right(name.into());
    if !hint.is_empty() {
        atoms.push_right(RichText::new(hint).small().weak());
    }
    atoms.push_right(Atom::grow());
    for (text, width) in [(RichText::new(syntax).monospace().weak(), columns.typed.max(SYNTAX_WIDTH)), (RichText::new(key).weak(), KEY_WIDTH)] {
        atoms.push_right(text.atom_size(Vec2::new(width, height)).atom_align(Align2::LEFT_CENTER));
    }
    if opens {
        atoms.push_right(SubMenuButton::arrow_atom(None));
    } else if columns.arrows {
        atoms.push_right(Atom::default().atom_size(Vec2::splat(ui.spacing().icon_width)));
    }
    atoms
}

/// The button of the row of `item`, drawn with `name`.
pub fn button(ui: &Ui, keys: &Keys, item: &Item, name: impl Into<RichText>, hint: &str, columns: Columns) -> egui::Button<'static> {
    egui::Button::new(atoms(ui, name, hint, (&item.syntax, &key_of(keys, item.action)), columns, false))
}

/// The row that opens a list of a menu, and the list. Its arrow is one of the columns, so that it moves no other.
pub fn opener(ui: &mut Ui, keys: &Keys, item: &Item, columns: Columns, content: impl FnOnce(&mut Ui)) -> Response {
    let atoms = atoms(ui, item.name.clone(), "", (&item.syntax, &key_of(keys, item.action)), columns, true);
    SubMenuButton::from_button(egui::Button::new(atoms)).ui(ui, content).0
}

/// What a row has besides its columns, once it is on screen: its picture, and what a screen reader calls it.
pub fn dress(ui: &Ui, response: &Response, label: &str, picture: Option<&Picture>, paint: &PaintNamed) {
    if let Some(picture) = picture {
        let min = Pos2::new(response.rect.left() + ui.spacing().button_padding.x, response.rect.center().y - ICON / 2.0);
        let at = Rect::from_min_size(min, Vec2::splat(ICON));
        match picture {
            Picture::Named(name) => paint(ui.painter(), at, name, ui.visuals().text_color()),
            Picture::Callout(kind) => crate::callout::icons::paint(ui.painter(), at, *kind, crate::callout::palette::tokens(&theme::palette(), *kind).bar),
            Picture::Swatch(c) => {
                let square = at.shrink(2.0);
                ui.painter().rect_filled(square, 3.0, Color32::from_rgb(c[0], c[1], c[2]));
                ui.painter().rect_stroke(square, 3.0, Stroke::new(1.0, theme::palette().border), egui::StrokeKind::Inside);
            }
        }
    }
    let enabled = response.enabled();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
}
