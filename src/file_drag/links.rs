//! The text that links files of the file list (EDIT-211, EDIT-212, EDIT-213): one routine for the drop
//! on a note, the drop on a mail's body, the menu entry and the key. The forms are the ones of the
//! link completion and of a board's pins ([`crate::board::file::pin_item`]): the file's name when that
//! finds it from where the link is written, else its vault path, and a Markdown link when `[[ ]]` cannot
//! hold the name.

use crate::vault::{rel_to_string, FileKind, Vault};
use std::path::{Path, PathBuf};

/// What the hint says about a folder (EDIT-213).
pub const FOLDER_HINT: &str = "Folders can't be linked; drop the notes instead";

/// What an item of the file list is for a drop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    /// a note: a link, and in a mail's body also a link (MAIL-247)
    Note,
    /// a drawing, picture, PDF, sound or video: an embed `![[…]]`
    Embed,
    /// any other file: a link
    File,
    /// a folder: nothing (EDIT-213)
    Folder,
}

/// What `rel` is, or none when the vault has no such file or folder (the list was stale).
pub fn kind_of(vault: &Vault, rel: &Path) -> Option<Item> {
    if let Some(f) = vault.file(rel) {
        return Some(match f.kind {
            FileKind::Note => Item::Note,
            FileKind::Drawing => Item::Embed,
            FileKind::Base | FileKind::Text => Item::File,
            FileKind::Other if crate::media::media_kind(rel).is_some() => Item::Embed,
            FileKind::Other => Item::File,
        });
    }
    vault.folders.iter().any(|f| f == rel).then_some(Item::Folder)
}

/// The link to the file `rel` as written in the note `from` (none: in no note, as in a mail), or none for a
/// folder and for what the vault does not have (EDIT-211).
pub fn link_for(vault: &Vault, rel: &Path, from: Option<&Path>) -> Option<String> {
    let kind = kind_of(vault, rel)?;
    if kind == Item::Folder {
        return None;
    }
    let name = rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let finds = |t: &str| vault.resolve(t, from).as_deref() == Some(rel);
    let by_name = finds(crate::markdown::strip_md_ext(&name)) || finds(&name);
    let link = crate::board::file::pin_item(&name, &rel_to_string(rel), by_name);
    Some(if kind == Item::Embed { format!("!{link}") } else { link })
}

/// The links of some items, one per line in the order given, and how many folders were left out
/// (EDIT-212, EDIT-213).
pub struct Links {
    pub text: String,
    pub count: usize,
    pub embeds: usize,
    pub folders: usize,
}

/// The links of `items` (vault paths) as written in the note `from` (none: in a mail).
pub fn for_items(vault: &Vault, items: &[PathBuf], from: Option<&Path>) -> Links {
    let mut out = Links { text: String::new(), count: 0, embeds: 0, folders: 0 };
    let mut lines = Vec::new();
    for rel in items {
        match (kind_of(vault, rel), link_for(vault, rel, from)) {
            (Some(Item::Folder), _) => out.folders += 1,
            (Some(kind), Some(link)) => {
                out.embeds += usize::from(kind == Item::Embed);
                lines.push(link);
            }
            _ => {}
        }
    }
    out.count = lines.len();
    out.text = lines.join("\n");
    out
}

/// `text` with `links` put in at the byte `at`; links of several lines get a line break before them unless the
/// place is at a line's start, and after them unless it is at a line's end (EDIT-212). None when `at` is no
/// place of the text or there is nothing to put in.
pub fn insert_at(text: &str, at: usize, links: &str) -> Option<String> {
    if links.is_empty() || at > text.len() || !text.is_char_boundary(at) {
        return None;
    }
    let (before, after) = text.split_at(at);
    let lines = links.contains('\n');
    let lead = if lines && !before.is_empty() && !before.ends_with('\n') { "\n" } else { "" };
    let trail = if lines && !after.is_empty() && !after.starts_with('\n') { "\n" } else { "" };
    Some(format!("{before}{lead}{links}{trail}{after}"))
}
