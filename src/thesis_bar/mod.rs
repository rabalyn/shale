//! The thesis bar (EDIT-130 to EDIT-132, EDIT-150, ADR-0039 §9): a second row of buttons under the
//! formatting toolbar for the syntax of a thesis: citations, references, labels, markers, parts,
//! captions and the formula builder. It is off by default ([`shown`] says when it is drawn) and takes
//! no room while it is off. Like the formatting toolbar it only returns what a click asked for
//! ([`Request`]); what that does to the text is `edit.rs`, the questions are `dialogs.rs`.

pub mod dialogs;
pub mod edit;
mod keys;

use crate::format_bar::key_list::KeyList;
use crate::format_bar::{caret, key_hover_of, separator, text_galley, text_tool, tool, Label, BUTTON};
use crate::key_badges::{Badges, Face};
use crate::keys::Action;
use crate::theme;
use edit::{CaptionAt, Floats, Insertion, Op, Part};
use eframe::egui::{self, CornerRadius, Pos2, Ui, Vec2};
use std::ops::Range;

/// The properties of a note (or of the top folder note of its book) that show the bar by themselves (EDIT-130).
pub const PROPERTIES: [&str; 4] = ["bibliography", "thesis-part", "float-numbering", "latex-template"];

/// Whether the thesis bar is drawn for a note: the formatting toolbar is, and the setting is on, or the tab switched it
/// on, or the note has one of the thesis properties, or (`top`, the text of the top folder note of its book) the book has (EDIT-130).
pub fn shown(format_toolbar: bool, setting: bool, tab: bool, text: &str, top: Option<&str>) -> bool {
    let has = |t: &str| crate::markdown::front_matter_values(t).iter().any(|(k, _)| PROPERTIES.contains(&k.as_str()));
    format_toolbar && (setting || tab || has(text) || top.is_some_and(has))
}

/// What a click on the bar asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// a change of the text that needs no question
    Op(Op),
    /// Insert citation: the picker of keys
    Cite,
    /// Insert reference: the picker of labels
    Reference,
    /// Label: the question for the id
    Label,
    /// Formula…: the formula builder (EDIT-150)
    Formula,
}

/// A menu of the bar that a key opens (KEY-015).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Menu {
    Insert,
    Part,
    Captions,
}

/// What the bar needs to know of the note to say what its buttons can do.
pub struct Info<'a> {
    /// the note's text, or the cell's while a table cell is edited in the grid (EDIT-030)
    pub text: &'a str,
    /// the note's text with the cursor (bytes): the selection
    pub sel: Range<usize>,
    /// a table cell is being edited: only the formula button works there
    pub cell: bool,
    /// the note of a book: its part is the property `thesis-part:`
    pub in_book: bool,
    /// the note's own text, for what the menus show of it (the cell's text is not the note's)
    pub note: &'a str,
    /// a chapter of a book: the top folder note, whose `table-caption:` and `figure-caption:` count and which the Captions menu changes
    pub captions_in: Option<TopNote<'a>>,
}

/// The top folder note of the book of the open note: its title and text.
#[derive(Clone, Copy)]
pub struct TopNote<'a> {
    pub name: &'a str,
    pub text: &'a str,
}

/// How the buttons are drawn: their scale, the Alt keys to show while Alt is held (KEY-016) and the keys bound now.
#[derive(Clone, Copy)]
pub struct Look<'a> {
    pub badges: &'a Badges,
    pub scale: f32,
    pub keys: &'a crate::note_entries::Keys,
    /// the note's editor: the list of a key stands over it
    pub editor: egui::Id,
}

/// The bar's own state: the list a key opened and the width of last frame (it is drawn centred).
#[derive(Default)]
pub struct ThesisBar {
    by_keys: Option<KeyList<Menu>>,
    width: f32,
}

/// A menu button: its label and a caret.
fn menu_tool(ui: &mut Ui, s: f32, label: &str, tip: &str, enabled: bool) -> egui::Response {
    let width = text_galley(ui.painter(), label, Label::default(), 14.0, theme::palette().text).size().x + 24.0;
    tool(ui, s, width.max(BUTTON), false, enabled, tip, |p, r, c, s| {
        let t = text_galley(p, label, Label::default(), 14.0 * s, c);
        p.galley(Pos2::new(r.left() + 6.0 * s, r.center().y - t.size().y / 2.0), t, c);
        caret(p, Pos2::new(r.right() - 8.0 * s, r.center().y), c, s);
    })
}

/// Where the word of a [`menu_tool`] ends, for its badge (KEY-016): the caret is after it.
fn menu_face(s: f32) -> Face {
    Face::Text { pad: 18.0 * s }
}

/// A popup under a menu button, opened by a click; the entry the person chose.
fn popup<T>(resp: &egui::Response, content: impl FnOnce(&mut Ui) -> Option<T>) -> Option<T> {
    let mut out = None;
    egui::Popup::from_toggle_button_response(resp).close_behavior(egui::PopupCloseBehavior::CloseOnClick).show(|ui| {
        ui.set_min_width(170.0);
        out = content(ui);
    });
    out
}

/// One entry of a menu: a flat button the same way the heading menu draws its own.
fn entry(ui: &mut Ui, label: &str, enabled: bool, on: bool) -> bool {
    let text = egui::RichText::new(label).color(if !enabled {
        theme::palette().faint
    } else if on {
        theme::palette().accent
    } else {
        theme::palette().text
    });
    let b = ui.add_enabled(enabled, egui::Button::new(text).frame(false).min_size(Vec2::new(160.0, 22.0)));
    crate::script::hint(ui.ctx(), label, b.rect);
    b.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    b.clicked()
}

/// A row of the Insert menu: the name and what is typed, drawn as the rows of the other menus are (EDIT-328).
fn insertion_row(ui: &mut Ui, row: Insertion, enabled: bool) -> bool {
    let typed = row.typed();
    let columns = crate::note_entries::row::Columns::new(ui, false, false, [typed.as_str()]);
    let name = egui::RichText::new(row.label()).color(if enabled { theme::palette().text } else { theme::palette().faint });
    let atoms = crate::note_entries::row::atoms(ui, name, "", (&typed, ""), columns, false);
    let b = ui.add_enabled(enabled, egui::Button::new(atoms).frame(false).min_size(Vec2::new(160.0, 22.0)));
    crate::script::hint(ui.ctx(), row.label(), b.rect);
    b.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, row.label()));
    b.clicked()
}

impl ThesisBar {
    /// Draw the bar centred under the formatting toolbar; returns what a click asked for.
    pub fn show(&mut self, ui: &mut Ui, info: &Info, look: Look) -> Option<Request> {
        let full = ui.available_width();
        let pad = ((full - self.width) / 2.0).max(0.0).floor();
        let frame = ui.horizontal_top(|ui| {
            ui.add_space(pad);
            self.frame(ui, info, look)
        });
        let (size, req, menus) = frame.inner;
        let req = self.keys_under(ui, info, look, &menus).or(req);
        let width = if size.y > BUTTON * look.scale * 1.5 { full } else { size.x };
        if (width - self.width).abs() > 0.5 {
            self.width = width;
            ui.ctx().request_repaint();
        }
        req
    }

    /// The bar itself: its size, what a click asked for, and the three menu buttons.
    fn frame(&mut self, ui: &mut Ui, info: &Info, look: Look) -> (Vec2, Option<Request>, Vec<egui::Response>) {
        let mut out = None;
        let mut menus = Vec::new();
        let (s, cell) = (look.scale, info.cell);
        let resp = egui::Frame::new().fill(theme::palette().bg_secondary).corner_radius(CornerRadius::same(6)).inner_margin(egui::Margin::symmetric(6, 3)).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(1.0, 2.0);
                let mono = Label { mono: true, ..Default::default() };
                let mut asks: Vec<Option<Request>> = Vec::new();
                let button = |ui: &mut Ui, text: &str, l: Label, enabled: bool, tip: &str, action: Action, req: Request| {
                    let r = text_tool(ui, s, text, l, false, enabled, tip);
                    if enabled {
                        look.badges.paint(ui, r.rect, action);
                    }
                    let r = key_hover_of(r, look.keys, action);
                    r.clicked().then_some(req)
                };
                asks.push(button(ui, "[@]", mono, !cell, "Insert citation: pick a key of the bibliography ([@key])", Action::NoteCite, Request::Cite));
                asks.push(button(ui, "@¶", mono, !cell, "Insert reference: pick a figure, table, equation or section (@fig:x)", Action::NoteReference, Request::Reference));
                let labelled = !cell && edit::site(info.text, info.sel.clone()).is_some_and(|site| !site.labelled);
                asks.push(button(ui, "{#}", mono, labelled, "Label: give the figure, table, equation or heading under the cursor an id ({#fig:id})", Action::NoteLabel, Request::Label));
                separator(ui, s);
                // Insert: the markers and the blocks
                let r = menu_tool(ui, s, "Insert", "Insert a marker or a block of the thesis", !cell);
                if !cell {
                    look.badges.paint_on(ui, r.rect, menu_face(s), Action::NoteMarkers);
                }
                let r = key_hover_of(r, look.keys, Action::NoteMarkers);
                menus.push(r.clone());
                let note = info.note;
                asks.push(popup(&r, |ui| {
                    let mut pick = None;
                    for row in Insertion::menu() {
                        let Some(row) = row else {
                            ui.separator();
                            continue;
                        };
                        let (enabled, op) = match row {
                            Insertion::Marker(m) => (!edit::has_marker(note, m), Op::Marker(m)),
                            Insertion::Block(b) => (true, Op::Block(b)),
                        };
                        if insertion_row(ui, row, enabled) {
                            pick = Some(Request::Op(op));
                        }
                    }
                    pick
                }));
                // Part: the note's thesis-part, or the class of the heading
                let applies = !cell && edit::part_applies(note, info.sel.clone(), info.in_book);
                let r = menu_tool(ui, s, "Part", "Part of the thesis: abstract, declaration, preface, appendix, chapter", applies);
                if applies {
                    look.badges.paint_on(ui, r.rect, menu_face(s), Action::NotePart);
                }
                let r = key_hover_of(r, look.keys, Action::NotePart);
                menus.push(r.clone());
                let in_book = info.in_book;
                asks.push(popup(&r, |ui| {
                    let mut pick = None;
                    for part in Part::ALL {
                        if entry(ui, part.label(), true, false) {
                            pick = Some(Request::Op(Op::Part { part, in_book }));
                        }
                    }
                    pick
                }));
                // Captions: above or below, the default takes the property out
                let tip = match &info.captions_in {
                    Some(top) => format!("Where the captions stand: above, below or the default, in {}", top.name),
                    None => "Where the captions stand: above, below or the default".to_string(),
                };
                let r = menu_tool(ui, s, "Captions", &tip, !cell);
                if !cell {
                    look.badges.paint_on(ui, r.rect, menu_face(s), Action::NoteCaptions);
                }
                let r = key_hover_of(r, look.keys, Action::NoteCaptions);
                menus.push(r.clone());
                let (caption_text, top_name) = (info.captions_in.map_or(note, |t| t.text), info.captions_in.map(|t| t.name));
                asks.push(popup(&r, |ui| {
                    let mut pick = None;
                    if let Some(name) = top_name {
                        ui.label(egui::RichText::new(format!("in {name}, the top note of the book")).color(theme::palette().muted));
                    }
                    for (floats, name) in [(Floats::Tables, "Table"), (Floats::Figures, "Figure")] {
                        let now = edit::caption_at(caption_text, floats);
                        for (at, word) in [(CaptionAt::Above, "above"), (CaptionAt::Below, "below"), (CaptionAt::Default, "default")] {
                            let label = format!("{name} captions {word}");
                            if ui.selectable_label(now == at, &label).clicked() {
                                pick = Some(Request::Op(Op::Captions { floats, at }));
                            }
                        }
                        if floats == Floats::Tables {
                            ui.separator();
                        }
                    }
                    pick
                }));
                separator(ui, s);
                asks.push(button(ui, "Σ", Label { bold: true, ..Default::default() }, true, "Formula builder: write or change a formula", Action::NoteFormula, Request::Formula));
                out = asks.into_iter().flatten().next();
            });
        });
        (resp.response.rect.size(), out, menus)
    }
}
