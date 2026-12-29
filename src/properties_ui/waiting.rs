//! A value that waits for the person's answer (#1499, PPL-063): how it is said, its buttons, and its rows at the card of its note
//! (NAV-085). The view of all of them ([`crate::unlinked::approve`]) draws the same words and buttons. All of it is plain text: a waiting
//! file comes from other devices and sources.

use crate::people::waiting::answer::{label, offered, Answer};
use crate::people::waiting::{Entry, What};
use crate::reader::ReaderAction;
use crate::theme;
use crate::vault::rel_to_string;
use eframe::egui::{self, Id, Ui};
use std::path::Path;
use std::sync::Arc;

/// Where the window keeps the entries for the cards, which are drawn far from its state.
fn key() -> Id {
    Id::unique("waiting-entries")
}

/// The entries of the open vault, for the cards of the notes.
pub fn publish(ctx: &egui::Context, entries: Arc<Vec<Entry>>) {
    ctx.data_mut(|d| d.insert_temp(key(), entries));
}

/// Whether a value waits for the note `rel`: its card is then drawn also where the editor shows one line (NAV-085).
pub fn waits(ctx: &egui::Context, rel: &Path) -> bool {
    ctx.data(|d| d.get_temp::<Arc<Vec<Entry>>>(key())).is_some_and(|all| all.iter().any(|e| e.note == rel))
}

/// What the entry asks about, and the two values (or what would change).
pub fn describe(e: &Entry) -> (String, String) {
    let empty = |v: &str| if v.is_empty() { "(empty)".to_string() } else { v.to_string() };
    match &e.what {
        What::Stored { field, anonymized: true, .. } => (field.clone(), "The note was anonymized; the value is not shown.".into()),
        What::Stored { field, value, current, .. } | What::New { field, value, current, .. } => (field.clone(), format!("in the note: {}  →  waiting: {}", empty(current), empty(value))),
        What::Block { group, added, removed, nth } => {
            let mut parts = vec![];
            if !added.is_empty() {
                parts.push(format!("added {}", added.join(", ")));
            }
            if !removed.is_empty() {
                parts.push(format!("removed {}", removed.join(", ")));
            }
            (group_name(group, *nth), parts.join("; "))
        }
        What::Removed { group, person, own_text, nth } => {
            let kept = if *own_text { " The line holds your own text and stays." } else { "" };
            (group_name(group, *nth), format!("{person} was removed from the group.{kept}"))
        }
    }
}

/// The group of a row, and which of its blocks in the note it is about when there are several (PPL-076).
fn group_name(group: &str, nth: Option<(usize, usize)>) -> String {
    let name = rel_to_string(Path::new(group));
    match nth {
        Some((n, total)) => format!("group {name} (list {n} of {total})"),
        None => format!("group {name}"),
    }
}

/// Where the value comes from and of which day; a source gives none.
pub fn origin(e: &Entry) -> String {
    if e.day.is_empty() {
        e.source.clone()
    } else {
        format!("{} · {}", e.source, e.day)
    }
}

/// Why the entry offers less than the others of its kind, if it does.
pub fn why_less(e: &Entry) -> Option<&'static str> {
    match &e.what {
        _ if e.missing => Some("The note is missing."),
        What::Stored { locked: true, .. } | What::New { locked: true, .. } => Some("Shale does not edit the form this field is written in, so it can only be kept."),
        _ => None,
    }
}

/// The buttons of the answers of `e`, none preselected; the one clicked.
pub fn buttons(ui: &mut Ui, e: &Entry) -> Option<Answer> {
    let mut clicked = None;
    for a in offered(e) {
        if ui.small_button(label(e, a)).clicked() {
            clicked = Some(a);
        }
    }
    clicked
}

/// The question before `n` waiting values are thrown away (NAV-084): true for yes, false for no.
pub fn discard_question(ui: &mut Ui, n: usize) -> Option<bool> {
    let mut said = None;
    ui.horizontal_wrapped(|ui| {
        ui.label(egui::RichText::new(format!("Discard {n} waiting value(s)? They are thrown away.")).strong());
        if ui.button("Discard them").clicked() {
            said = Some(true);
        }
        if ui.button("Cancel").clicked() {
            said = Some(false);
        }
    });
    said
}

/// The waiting values of the note `rel`, at the top of its properties.
pub(super) fn rows(ui: &mut Ui, rel: &Path, out: &mut Option<ReaderAction>) {
    let Some(all) = ui.ctx().data(|d| d.get_temp::<Arc<Vec<Entry>>>(key())) else { return };
    let asked = Id::unique("waiting-discard");
    for e in all.iter().filter(|e| e.note == rel) {
        let (field, change) = describe(e);
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("not accepted yet").small().strong().color(theme::palette().link_missing));
            super::muted(ui, &format!("{field}: {change} ({})", origin(e)));
        });
        // an answer that throws the value away is asked about first, as the view asks (NAV-084)
        match ui.horizontal_wrapped(|ui| buttons(ui, e)).inner {
            Some(Answer::Discard) => {
                ui.ctx().data_mut(|d| d.insert_temp(asked, e.clone()));
            }
            Some(a) => *out = Some(ReaderAction::Waiting(Box::new(e.clone()), a)),
            None => {}
        }
        if ui.ctx().data(|d| d.get_temp::<Entry>(asked)).as_ref() == Some(e) {
            if let Some(yes) = discard_question(ui, 1) {
                ui.ctx().data_mut(|d| d.remove::<Entry>(asked));
                if yes {
                    *out = Some(ReaderAction::Waiting(Box::new(e.clone()), Answer::Discard));
                }
            }
        }
        if let Some(why) = why_less(e) {
            super::muted(ui, why);
        }
    }
}
