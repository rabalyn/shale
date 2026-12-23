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

/// What the entry asks about, and the two values (or what would change).
pub fn describe(e: &Entry) -> (String, String) {
    let empty = |v: &str| if v.is_empty() { "(empty)".to_string() } else { v.to_string() };
    match &e.what {
        What::Stored { field, anonymized: true, .. } => (field.clone(), "The note was anonymized; the value is not shown.".into()),
        What::Stored { field, value, current, .. } | What::New { field, value, current, .. } => (field.clone(), format!("yours: {}  →  new: {}", empty(current), empty(value))),
        What::Block { group, added, removed } => {
            let mut parts = vec![];
            if !added.is_empty() {
                parts.push(format!("added {}", added.join(", ")));
            }
            if !removed.is_empty() {
                parts.push(format!("removed {}", removed.join(", ")));
            }
            (format!("group {}", rel_to_string(Path::new(group))), parts.join("; "))
        }
        What::Removed { group, person, own_text } => {
            let kept = if *own_text { " The line holds your own text and stays." } else { "" };
            (format!("group {}", rel_to_string(Path::new(group))), format!("{person} was removed from the group.{kept}"))
        }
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

/// The waiting values of the note `rel` below its properties.
pub(super) fn rows(ui: &mut Ui, rel: &Path, out: &mut Option<ReaderAction>) {
    let Some(all) = ui.ctx().data(|d| d.get_temp::<Arc<Vec<Entry>>>(key())) else { return };
    for e in all.iter().filter(|e| e.note == rel) {
        let (field, change) = describe(e);
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("not accepted yet").small().strong().color(theme::palette().link_missing));
            ui.label(crate::app::muted(format!("{field}: {change} ({} {})", e.source, e.day)));
            if let Some(a) = buttons(ui, e) {
                *out = Some(ReaderAction::Waiting(Box::new(e.clone()), a));
            }
        });
        if let Some(why) = why_less(e) {
            ui.label(crate::app::muted(why));
        }
    }
}
