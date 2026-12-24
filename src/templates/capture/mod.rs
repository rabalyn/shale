//! Capture (TPL-030 to TPL-038, #1151), after org-mode's `org-capture`: one key picks a template of kind `capture`, the
//! prompts are asked, a small window shows only the new text, and Done writes it to the template's target (a new note, a
//! heading of a note, today's entry of a journal) and goes back to where the person was.
//!
//! - `plan`: the text of a note in, the edited text out (a pure function);
//! - `target`: what the template's `capture:` block says, and the names made from its patterns;
//! - `follow`: the moves Shale made while a capture was on its way, which the window follows (#1405);
//! - `keys`: the keys of the menu, prefixes and clashes (pure);
//! - `window`: the one-key menu and the capture window.
//!
//! What a click does in the window, the writing and the `shale capture` verb are `app/capture.rs`.

pub mod follow;
pub mod keys;
pub mod plan;
pub mod target;
pub mod window;

#[cfg(test)]
mod ui_tests;

pub use follow::Follow;
#[cfg(test)]
pub use follow::Move;
pub use keys::Keys;
pub use plan::{insert, Spot};
pub use window::{Back, Dest, Menu, MenuStep, Outcome, Window};

use super::model::Kind;
use super::source::{List, Shipped};
use super::{resolve, Template};
use std::path::Path;

/// The templates of the capture menu of the vault at `root` (the vault's own and the shipped ones), in the order of the menus: the
/// captures and the drop-ins (TPL-103).
pub fn templates(root: &Path, shipped: &[Box<dyn Shipped>]) -> Vec<Template> {
    let list = List::build(root, shipped);
    list.entries.iter().filter(|e| e.kinds.iter().any(|k| matches!(k, Kind::Capture | Kind::Insert))).filter_map(|e| resolve(root, shipped, &e.id).ok()).collect()
}
