//! The dialog of the "New document…" wizard (TEX-071, TEX-072): the kinds of every set of the vault,
//! the choices of the chosen kind's fields that list their values, and Create. What Create does to
//! the vault is `app/tex_newdoc.rs`.

use super::newdoc::Wizard;
use crate::app::muted;
use crate::clickable::ComboBoxPointer;
use crate::dialog::Dialog;
use eframe::egui::{self, Context, Ui};

/// What the person did in a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Create,
    Cancel,
    SetUp,
    /// The button of the note of the missing LaTeX add-on: the window opens its page (EXT-275).
    OpenAddon,
}

/// Show the dialog; what a button asked for.
pub fn show(ctx: &Context, w: &mut Wizard) -> Option<Act> {
    let mut state = (w, None);
    let resp = Dialog::new("new-tex-document", "New document from a template").width(520.0).show_with_footer(ctx, &mut state, |ui, (w, act)| body(ui, w, act), |ui, (w, act)| footer(ui, w, act));
    state.1.or(resp.should_close().then_some(Act::Cancel))
}

fn body(ui: &mut Ui, w: &mut Wizard, act: &mut Option<Act>) {
    if let Some(note) = w.addon.clone() {
        if crate::pdf::export_dialog::engine_note_row(ui, &note, "latex-addon", true, &mut |_, r| r) {
            *act = Some(Act::OpenAddon);
        }
    }
    if w.sets.is_empty() {
        crate::theme::problem(ui, "This vault has no template sets yet: import one in Settings → Add-ons → LaTeX → Template sets.");
        if ui.button("Set up…").on_hover_text("The guided setup imports the templates").clicked() {
            *act = Some(Act::SetUp);
        }
        return;
    }
    crate::theme::paragraph(ui, "Choose the kind of document. The new note has the fields of the kind in its properties and the headings the template expects.");
    let mut picked = None;
    for (i, set) in w.sets.iter().enumerate() {
        ui.add_space(4.0);
        ui.label(egui::RichText::new(&set.meta.name).strong());
        for (id, kind) in &set.kinds {
            ui.horizontal(|ui| {
                let on = w.set == i && w.kind == *id;
                if crate::clickable::pointer(ui.selectable_label(on, &kind.name)).clicked() {
                    picked = Some((i, id.clone()));
                }
                ui.label(muted(&kind.description));
            });
        }
    }
    if let Some((i, id)) = picked {
        w.choose(i, &id);
    }
    ui.add_space(8.0);
    if w.has_hand_written() {
        crate::theme::hint(ui, "This set ships its own starter note for this kind; it is used as it is, with the files next to it.");
        return;
    }
    let fields: Vec<_> = w.current_kind().map(|k| k.fields.iter().filter(|f| !f.choices.is_empty()).cloned().collect()).unwrap_or_default();
    for f in fields {
        ui.horizontal(|ui| {
            ui.label(muted(if f.label.is_empty() { &f.key } else { &f.label }));
            let shown = w.picks.get(&f.key).cloned().unwrap_or_default();
            egui::ComboBox::from_id_salt(("new-tex-document-choice", &f.key)).selected_text(shown).show_pointer(ui, |ui| {
                for c in &f.choices {
                    let on = w.picks.get(&f.key) == Some(c);
                    if crate::clickable::pointer(ui.selectable_label(on, c)).clicked() {
                        w.picks.insert(f.key.clone(), c.clone());
                    }
                }
            });
        });
    }
}

fn footer(ui: &mut Ui, w: &mut Wizard, act: &mut Option<Act>) {
    ui.horizontal(|ui| {
        if ui.add_enabled(w.current_kind().is_some(), egui::Button::new("Create")).clicked() {
            *act = Some(Act::Create);
        }
        if ui.button("Cancel").clicked() {
            *act = Some(Act::Cancel);
        }
    });
}
