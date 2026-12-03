//! What the `[[` and `![[` list shows besides the name of a file (EDIT-001, EDIT-201): its kind, its folder when
//! another listed file has the same name, the text a pick writes, and the order (notes before other files after `[[`).

use crate::media::{self, Kind};
use crate::vault::{self, FileEntry, FileKind, Vault};
use std::path::Path;

/// The short kind label of a file: none for a note; `Picture`, `PDF`, `Video`, `Audio`, `Drawing` and `Base` for those;
/// `Text` for a text or code file (VAULT-061); the upper-case extension for any other file (`File` when it has none).
pub(crate) fn kind_label(f: &FileEntry) -> Option<String> {
    match f.kind {
        FileKind::Note => None,
        FileKind::Drawing => Some("Drawing".into()),
        FileKind::Base => Some("Base".into()),
        FileKind::Text => Some("Text".into()),
        FileKind::Other => Some(match media::media_kind(Path::new(&f.link_name)) {
            Some(Kind::Image) => "Picture".to_string(),
            Some(k) => k.label().to_string(),
            None => Path::new(&f.link_name).extension().map_or_else(|| "File".to_string(), |e| e.to_string_lossy().to_uppercase()),
        }),
    }
}

/// The text between the brackets that a pick writes for `f`: its name when that finds it, else its path (VAULT-041).
pub(crate) fn link_text(vault: &Vault, f: &FileEntry) -> String {
    // notes of one name stay one entry, as before (CHAT-540)
    if f.kind == FileKind::Note || vault.resolve(&f.link_name, None).as_deref() == Some(f.rel.as_path()) {
        f.link_name.clone()
    } else {
        vault::rel_to_string(&f.rel)
    }
}

/// The group a file is ranked in after `[[`: notes and drawings (0) before every other file (1). After `![[` all are one group.
pub(crate) fn group(f: &FileEntry, embed: bool) -> u8 {
    u8::from(!embed && !f.kind.is_note_or_drawing())
}

/// The label of a listed file: its name, the kind after it when it has one, the folder when `with_folder`.
pub(crate) fn label(f: &FileEntry, shown: &str, with_folder: bool) -> String {
    let mut s = shown.to_string();
    if let Some(k) = kind_label(f) {
        s.push_str(&format!("  ·  {k}"));
    }
    if with_folder {
        let folder = f.rel.parent().map(vault::rel_to_string).unwrap_or_default();
        s.push_str(&format!("  ·  {}", if folder.is_empty() { "/" } else { &folder }));
    }
    s
}
