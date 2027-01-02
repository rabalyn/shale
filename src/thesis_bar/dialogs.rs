//! The questions of the thesis bar (EDIT-131): the picker of the keys of the bibliography, the picker
//! of the labels of the document and the question for the id of a new label. Each is a dialog of its
//! own (`Modal::Thesis`); what it was asked for is copied into it when it opens, so it needs nothing
//! of the window while it is shown, and it answers with the [`Op`] to do to the text.

use super::edit::{self, Op};
use crate::keys::Keymap;
use crate::markdown::citations::Kind;
use crate::markdown::fuzzy_score;
use crate::picker::ListKeys;
use crate::theme;
use eframe::egui::{self, Context, Key};
use std::ops::Range;
use std::path::{Path, PathBuf};

/// A key of the bibliography with what the list shows of it (authors, year, title).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyRow {
    pub key: String,
    pub text: String,
}

/// A label of the document with its word, number and caption.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabelRow {
    pub kind: Kind,
    pub id: String,
    pub text: String,
}

/// What is asked.
#[derive(Clone, Debug)]
pub enum Ask {
    Cite {
        rows: Vec<KeyRow>,
        query: String,
        sel: usize,
    },
    Reference {
        rows: Vec<LabelRow>,
        query: String,
        sel: usize,
        number_only: bool,
    },
    /// the id of a new label of `kind`; `used` are the ids of that kind the document has
    Label {
        kind: Kind,
        id: String,
        used: Vec<String>,
    },
}

/// The dialog: the question, the note it is for, its text then and the selection (bytes of it) the button was pressed on.
#[derive(Clone, Debug)]
pub struct Dialog {
    pub rel: PathBuf,
    pub text: String,
    pub at: Range<usize>,
    pub ask: Ask,
    /// why the last answer changed nothing (EDIT-506): the dialog stays open
    pub error: Option<String>,
}

impl Dialog {
    pub fn new(rel: &Path, text: &str, at: Range<usize>, ask: Ask) -> Dialog {
        Dialog { rel: rel.to_path_buf(), text: text.to_string(), at, ask, error: None }
    }
}

/// What the dialog says after a frame.
pub enum Outcome {
    Keep,
    Close,
    /// do this to the text, then close
    Apply(Op),
}

impl Ask {
    fn title(&self) -> &'static str {
        match self {
            Ask::Cite { .. } => "Insert citation",
            Ask::Reference { .. } => "Insert reference",
            Ask::Label { .. } => "Label",
        }
    }
}

/// The word of a kind of label as the lists show it.
pub fn word(kind: Kind) -> &'static str {
    match kind {
        Kind::Figure => "Figure",
        Kind::Table => "Table",
        Kind::Equation => "Equation",
        Kind::Section => "Section",
        Kind::Abbreviation => "Abbreviation",
        Kind::Glossary => "Glossary term",
    }
}

/// The lines of a list that a query keeps, best first (the order of the list for the same score).
fn matching<'a>(rows: impl Iterator<Item = (usize, String)> + 'a, query: &str) -> Vec<usize> {
    let mut hits: Vec<(i32, usize)> = rows.filter_map(|(i, hay)| fuzzy_score(query, &hay).map(|s| (s, i))).collect();
    hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    hits.into_iter().map(|(_, i)| i).collect()
}

/// Draw the dialog and read its keys.
pub fn show(ctx: &Context, d: &mut Dialog, keymap: &Keymap) -> Outcome {
    let mut out = Outcome::Keep;
    let title = d.ask.title();
    let resp = crate::dialog::Dialog::new(("thesis-bar", title), title).width(520.0).show(ctx, |ui| {
        if let Some(why) = &d.error {
            theme::problem(ui, why.as_str());
        }
        match &mut d.ask {
            Ask::Cite { rows, query, sel } => {
                let field = ui.add(egui::TextEdit::singleline(query).hint_text("Filter: key, author, year, title…").desired_width(f32::INFINITY));
                field.request_focus();
                let shown = matching(rows.iter().enumerate().map(|(i, r)| (i, format!("{} {}", r.key, r.text))), query);
                let pick = list(ui, keymap, &shown, sel, |i| format!("{}  ·  {}", rows[i].key, rows[i].text), if rows.is_empty() { "The bibliography has no entries." } else { "No key matches." });
                out = match pick.row {
                    Some(i) => Outcome::Apply(Op::Cite { key: rows[i].key.clone() }),
                    None if pick.esc => Outcome::Close,
                    None => Outcome::Keep,
                };
            }
            Ask::Reference { rows, query, sel, number_only } => {
                let field = ui.add(egui::TextEdit::singleline(query).hint_text("Filter: figure, table, equation, section, caption…").desired_width(f32::INFINITY));
                field.request_focus();
                crate::clickable::pointer(ui.checkbox(number_only, "Number only: [-@fig:x]")).on_hover_text("Writes the number without its word, as in “see Figure @fig:x” written “see Figure [-@fig:x]”");
                let shown = matching(rows.iter().enumerate().map(|(i, r)| (i, format!("{} {}:{}", r.text, r.kind.prefix(), r.id))), query);
                let empty = if rows.is_empty() { "The document has no labels yet. Give a figure, table, equation or heading one with the Label button." } else { "No label matches." };
                let pick = list(ui, keymap, &shown, sel, |i| format!("{}  ·  {}:{}", rows[i].text, rows[i].kind.prefix(), rows[i].id), empty);
                out = match pick.row {
                    Some(i) => Outcome::Apply(Op::Reference { kind: rows[i].kind, id: rows[i].id.clone(), number_only: *number_only }),
                    None if pick.esc => Outcome::Close,
                    None => Outcome::Keep,
                };
            }
            Ask::Label { kind, id, used } => {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(format!("{{#{}:", kind.prefix())).monospace());
                    let field = ui.add(egui::TextEdit::singleline(id).desired_width(260.0));
                    field.request_focus();
                    ui.label(egui::RichText::new("}").monospace());
                });
                let problem = (!id.is_empty()).then(|| edit::check_id(id, &|i| used.iter().any(|u| u == i), *kind)).flatten();
                match &problem {
                    Some(p) => theme::problem(ui, p.as_str()),
                    None => theme::hint(ui, "The id of the label: letters, digits, _ - . and :. A reference to it is written @fig:id."),
                };
                let enter = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter));
                let ready = !id.is_empty() && problem.is_none();
                ui.horizontal(|ui| {
                    if (ui.add_enabled(ready, egui::Button::new("Label")).clicked() || (enter && ready)) && ready {
                        out = Outcome::Apply(Op::Label { kind: *kind, id: id.clone() });
                    }
                    if ui.button("Cancel").clicked() {
                        out = Outcome::Close;
                    }
                });
            }
        }
    });
    if resp.should_close() && matches!(out, Outcome::Keep) {
        out = Outcome::Close;
    }
    out
}

/// What a list asked for: the row Enter or a click picked, and that Esc was pressed.
struct Pick {
    row: Option<usize>,
    esc: bool,
}

/// A list of lines with the keys of every list window (↑/↓, Enter, Esc, NAV-049): the index of the row that was
/// picked by Enter or a click. `shown` are the rows that pass the filter, best first.
fn list(ui: &mut egui::Ui, keymap: &Keymap, shown: &[usize], sel: &mut usize, text: impl Fn(usize) -> String, none: &str) -> Pick {
    let keys = ListKeys::take(ui, keymap);
    let before = *sel;
    keys.select(sel, shown.len());
    let mut pick = (keys.enter && !shown.is_empty()).then(|| shown[(*sel).min(shown.len() - 1)]);
    if shown.is_empty() {
        theme::hint(ui, none);
    }
    egui::ScrollArea::vertical().max_height(320.0).auto_shrink([false, true]).show(ui, |ui| {
        for (n, &i) in shown.iter().enumerate() {
            let r = ui.selectable_label(n == *sel, text(i));
            if n == *sel && *sel != before {
                r.scroll_to_me(None);
            }
            if r.clicked() {
                pick = Some(i);
            }
        }
    });
    crate::theme::prose(ui, egui::RichText::new(ListKeys::hint(keymap)).color(theme::palette().muted));
    Pick { row: pick, esc: keys.esc }
}
