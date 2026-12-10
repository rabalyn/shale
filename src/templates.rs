//! Note templates (TPL, ADR-0068, #1150). A template is a Markdown note in the vault's `templates/notes/`
//! whose own `template:` block of the front matter is taken out and whose placeholders (`{{title}}`,
//! `{{date}}`, `{{prompt:Label}}`, …) are replaced when a note is made from it or it is inserted into
//! one. There are no scripts: a template is data, and every value is written for the place it lands.
//!
//! - `model`: reading the file, the limits, the problem list;
//! - `expand`, `escape`: the engine, a pure function (template, answers, context) → (text, cursor, file name);
//! - `ask`: the prompts as a flow that an [`Asker`] asks (`ask_modal` is the temporary asker until the
//!   palette's steps are in);
//! - `source`: the vault's own templates and the shipped ones ([`Shipped`]: the program's [`Builtin`] set, later
//!   the add-ons'), the person's copies, "Restore original", "a newer original exists";
//! - `capture`: the one-key menu, the capture window and where the text goes (TPL-030 to TPL-038);
//! - `menu`: the entries of the file list's and the note's menus;
//! - `rules`: the folder rules, which template a note made in a folder starts from (TPL-040 to TPL-044).
//!
//! What a click does in the window is `app/templates.rs`.

mod ask;
mod ask_modal;
pub mod capture;
mod escape;
mod expand;
mod hint;
mod menu;
mod model;
pub mod rules;
mod source;
mod xwiki_set;

#[cfg(test)]
mod expand_tests;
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
#[cfg(test)]
mod xwiki_set_tests;

pub use ask::{Asker, Flow, Target};
pub use ask_modal::{AskModal, Step};
pub use expand::{reads, Context, Expanded, Mode, Stamp};
pub use hint::{Hint, Opens};
pub use menu::{insert as insert_menu, new_note as new_note_menu, Pick};
pub use model::Template;
pub use source::{copy_of, copy_rel, edit_path, id_of, newer_original, resolve, shipped, List, Newer, Shipped};

use std::sync::Arc;

/// The list of the menus for `vault`, kept for a moment (a menu draws every frame; the folder is read again when the
/// vault changed, when a hint was dismissed or after a second and a half). `dismissed` are the ids of the hints the person
/// does not want to see on this device (TPL-054).
pub fn cached(ctx: &eframe::egui::Context, vault: &crate::vault::Vault, dismissed: &[String]) -> Arc<List> {
    let id = eframe::egui::Id::new("templates-list");
    let (now, key) = (ctx.input(|i| i.time), (vault.uid, vault.generation));
    if let Some((k, d, at, list)) = ctx.data(|d| d.get_temp::<((u64, u64), Vec<String>, f64, Arc<List>)>(id)) {
        if k == key && d == dismissed && (now - at).abs() < 1.5 {
            return list;
        }
    }
    let mut list = List::build(&vault.root, &shipped());
    list.hints.retain(|h| !dismissed.contains(&h.id));
    let list = Arc::new(list);
    ctx.data_mut(|d| d.insert_temp(id, (key, dismissed.to_vec(), now, list.clone())));
    list
}

/// What a note made from the shipped template `id` says, for the tests of the sets: the prompts answered with their first
/// choice, the title `title`, the clock at a fixed moment.
#[cfg(test)]
pub(crate) fn made_for_test(id: &str, title: &str) -> String {
    let text = shipped().iter().find_map(|s| s.text(id)).unwrap_or_else(|| panic!("no shipped template {id}"));
    let template = Template::parse(id, &text).unwrap();
    let answers: Vec<String> = expand::prompts(&template, Mode::NewNote).iter().map(|p| p.default_answer()).collect();
    let mut ctx = Context::new(Stamp { year: 2026, month: 12, day: 3, hour: 9, minute: 5, second: 0 });
    ctx.title = title.to_string();
    expand::expand(&template, Mode::NewNote, &answers, &ctx).text
}
