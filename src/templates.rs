//! Note templates (TPL, ADR-0068, #1150). A template is a Markdown note in the vault's `templates/notes/`
//! whose own `template:` block of the front matter is taken out and whose placeholders (`{{title}}`,
//! `{{date}}`, `{{prompt:Label}}`, …) are replaced when a note is made from it or it is inserted into
//! one. There are no scripts: a template is data, and every value is written for the place it lands.
//!
//! - `model`: reading the file, the limits, the problem list;
//! - `expand`, `escape`: the engine, a pure function (template, answers, context) → (text, cursor, file name);
//! - `placeholders`: the one table of the placeholders and of the date letters (TPL-003) that the guide and the editor's `{{` list read;
//! - `assist`, `assist_front`: the editor's help in a template note, the lists after `{{` and in the `template:` block and the
//!   mark of an unknown placeholder (EDIT-295 to EDIT-298);
//! - `event`: the calendar event `{{event:…}}` is filled from, the keys a note keeps of it and what "Update from event" works out (TPL-081 to TPL-086);
//! - `ask`: the prompts as a flow that the palette's steps ask (`app/templates.rs`, TPL-004);
//! - `source`: the vault's own templates and the shipped ones ([`Shipped`]: the program's [`Builtin`] set and the add-ons',
//!   registered sources, TPL-066), the person's copies, "Restore original", "a newer original exists";
//! - `capture`: the one-key menu, the capture window and where the text goes (TPL-030 to TPL-038);
//! - `merge`: the template's front matter merged into a note it is inserted into, a pure function (TPL-076 to TPL-080);
//! - `menu`: the entries of the file list's and the note's menus;
//! - `examples`: the example templates of a new vault and "Add the example templates" (TPL-071 to TPL-074);
//! - `rules`: the folder rules, which template a note made in a folder starts from (TPL-040 to TPL-044).
//!
//! What a click does in the window is `app/templates.rs`.

mod ask;
mod assist;
mod assist_front;
pub mod capture;
mod escape;
pub mod event;
pub mod event_details;
pub mod example_texts;
pub mod examples;
mod expand;
mod menu;
pub mod merge;
mod model;
pub mod placeholders;
pub mod rules;
mod source;

#[cfg(test)]
mod assist_tests;
#[cfg(test)]
mod event_tests;
#[cfg(test)]
mod examples_tests;
#[cfg(test)]
mod expand_tests;
#[cfg(test)]
mod merge_tests;
#[cfg(test)]
mod model_tests;
#[cfg(test)]
mod rules_tests;
#[cfg(test)]
mod rules_ui_tests;
#[cfg(test)]
mod source_tests;
#[cfg(test)]
mod ui_tests;

pub use ask::{Flow, InsertAt, Split, Target};
pub(crate) use assist::aid;
pub use assist::is_template_note;
pub use escape::plain_name;
#[cfg(test)]
pub(crate) use expand::{expand as expand_for_test, prompts};
pub use expand::{reads, Context, Expanded, Mode, Stamp};
pub use menu::{insert as insert_menu, new_note as new_note_menu, Pick};
#[cfg(test)]
pub(crate) use model::Kind;
pub use model::{Problem, Template};
#[cfg(test)]
pub(crate) use source::State;
pub use source::{copy_of, copy_rel, edit_path, id_of, newer_original, own_file, register, resolve, shipped, shipped_generation, Hint, List, Newer, Offered, Shipped};

use std::sync::Arc;

/// Text in the muted colour of the theme.
pub(crate) fn muted(t: impl Into<String>) -> eframe::egui::RichText {
    eframe::egui::RichText::new(t).color(crate::theme::palette().muted)
}

/// The list of the menus for `vault`, kept for a moment (a menu draws every frame; the folder is read again when the
/// vault changed or after a second and a half).
pub fn cached(ctx: &eframe::egui::Context, vault: &crate::vault::Vault) -> Arc<List> {
    let id = eframe::egui::Id::unique("templates-list");
    // the add-ons' templates change with the switches of the add-ons and of the sinks, which are not a change of the vault
    let (now, key) = (ctx.input(|i| i.time), (vault.uid, vault.generation, shipped_generation()));
    if let Some((k, at, list)) = ctx.data(|d| d.get_temp::<((u64, u64, u64), f64, Arc<List>)>(id)) {
        if k == key && (now - at).abs() < 1.5 {
            return list;
        }
    }
    let list = Arc::new(List::build(&vault.root, &shipped()));
    ctx.data_mut(|d| d.insert_temp(id, (key, now, list.clone())));
    list
}
