//! What a drop of files of the file list does on a target (EDIT-201, EDIT-204, EDIT-206, MAIL-246 to
//! MAIL-248), decided from the items and the target alone, so that it is tested without a window.

use super::links::{self, Item};
use crate::vault::Vault;
use std::path::{Path, PathBuf};

/// What the files are dropped on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// the text of the note being edited
    Editor,
    /// the text of the body of the mail being written
    MailBody,
    /// any other place of the window of the mail being written
    Mail,
}

/// What a drop does: the text to insert, the files to attach, the label at the pointer and, when it does
/// nothing, why.
#[derive(Debug, PartialEq, Eq)]
pub struct Decision {
    /// links to put into the text, one per line (EDIT-203)
    pub insert: String,
    /// vault paths to attach to the mail (MAIL-246)
    pub attach: Vec<PathBuf>,
    /// the small label at the pointer (EDIT-206)
    pub label: String,
    /// the message of a drop that does nothing because of a folder (EDIT-204, MAIL-248)
    pub hint: Option<&'static str>,
}

impl Decision {
    /// Does the drop change nothing?
    pub fn is_noop(&self) -> bool {
        self.insert.is_empty() && self.attach.is_empty()
    }
}

/// What a folder says in a mail (MAIL-248).
pub const ATTACH_FOLDER_HINT: &str = "Folders can't be attached; drop the files instead";

/// What dropping `items` (vault paths) on `target` does; `from` is the note being edited (EDIT-202).
pub fn decide(vault: &Vault, items: &[PathBuf], target: Target, from: Option<&Path>) -> Decision {
    let mut link_items = Vec::new();
    let mut attach = Vec::new();
    let mut folders = 0;
    for rel in items {
        match (links::kind_of(vault, rel), target) {
            (None, _) => {}
            (Some(Item::Folder), _) => folders += 1,
            (Some(_), Target::Editor) => link_items.push(rel.clone()),
            (Some(Item::Note), Target::MailBody) => link_items.push(rel.clone()),
            (Some(_), _) => attach.push(rel.clone()),
        }
    }
    let links = links::for_items(vault, &link_items, if target == Target::Editor { from } else { None });
    let mut parts = Vec::new();
    match (links.count, links.embeds) {
        (0, _) => {}
        (1, 1) => parts.push("Insert embed".to_string()),
        (1, _) => parts.push("Insert link".to_string()),
        (n, _) => parts.push(format!("Insert {n} links")),
    }
    match attach.len() {
        0 => {}
        1 => parts.push("Attach".to_string()),
        n => parts.push(format!("Attach {n} files")),
    }
    let nothing = parts.is_empty();
    let hint = (nothing && folders > 0).then_some(if target == Target::Editor { links::FOLDER_HINT } else { ATTACH_FOLDER_HINT });
    let label = if !nothing {
        parts.join(" and ")
    } else if folders > 0 {
        "Can't drop a folder".to_string()
    } else {
        "Can't drop this".to_string()
    };
    Decision { insert: links.text, attach, label, hint }
}
