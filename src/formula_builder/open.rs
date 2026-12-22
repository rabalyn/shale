//! What Insert writes (EDIT-149): LaTeX is a change of the note's text; an SVG is a file in the vault, written first,
//! and then (for a new one) its embed in the text. The file comes first so that a failed write changes nothing
//! (DATA-009): the note is changed only by the [`Edit`] that comes back.

use super::{edit, embed_edit, Edit, How, Insert, Place};
use crate::git::TreeGuard;
use crate::math::svg;
use std::io;
use std::path::{Path, PathBuf};

/// What an insert did.
#[derive(Debug, PartialEq)]
pub struct Written {
    /// the change to the text of the note (none when a formula SVG was only rewritten in place)
    pub edit: Option<Edit>,
    /// the formula SVG file that was written, a path in the vault
    pub file: Option<PathBuf>,
}

/// How often a free name is asked for again when another program takes it first.
const TRIES: usize = 20;

/// Do the insert `req` for `place`, in the note `note`, of the vault at `root` (`date` is the day the name carries,
/// VAULT-048). LaTeX only builds the change; an SVG writes its file: a new one with `create_new` at a free name, or, when
/// the dialog was opened on one, the same file in place (`write_atomic`, its links keep working). The error says why
/// nothing was written.
pub fn insert(tree: Option<&TreeGuard>, root: &Path, note: &Path, place: &Place, req: &Insert, date: (i32, u32, u32)) -> Result<Written, String> {
    match req.how {
        How::Latex => {
            let e = edit(place, &req.tex, req.display).ok_or("A formula SVG that was opened from its file has no place in a note: use Insert as SVG.")?;
            Ok(Written { edit: Some(e), file: None })
        }
        // a formula SVG is a file of the vault: written only under its lock (SYNC-160)
        How::Svg => match (place.svg(), tree.ok_or_else(|| crate::i18n::tr("formula-tree-busy"))?) {
            (Some((file, old)), tree) => {
                // rewritten in place: the note it was made in stays what the file says
                let bytes = svg::write(&req.tex, req.display, &old.source)?;
                rewrite_in_place(tree, root, file, place.svg_bytes().unwrap_or_default(), &bytes)?;
                Ok(Written { edit: None, file: Some(file.to_path_buf()) })
            }
            (None, tree) => {
                let bytes = svg::write(&req.tex, req.display, &crate::vault::rel_to_string(note))?;
                let rel = new_file(tree, root, note, &bytes, date)?;
                let e = embed_edit(place, &rel, req.display);
                Ok(Written { edit: e, file: Some(rel) })
            }
        },
    }
}

/// Replace the formula SVG `file` with `bytes` only if it still holds `read`, the bytes the dialog was opened on (`vault::replace_file_bytes`, #1433). The dialog can be
/// open for minutes: when another program saved or deleted the file meanwhile, nothing is written, no retry, and the error says what to do; the dialog stays open with the
/// typed formula.
fn rewrite_in_place(tree: &TreeGuard, root: &Path, file: &Path, read: &[u8], bytes: &[u8]) -> Result<(), String> {
    let changed = |why: &str| format!("{} was {why} while the formula was open. Nothing was written. Copy your formula, close this window and open the picture again.", file.display());
    match crate::vault::replace_file_bytes(tree, root, file, read, bytes) {
        Ok(crate::vault::BytesWrite::Written) => Ok(()),
        Ok(crate::vault::BytesWrite::Changed { copy: None }) => Err(changed("changed by another program")),
        Ok(crate::vault::BytesWrite::Changed { copy: Some(copy) }) => Err(format!("{} (A version that was saved at the same moment is kept as {}.)", changed("changed by another program"), copy.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err(changed("deleted by another program")),
        Err(e) => Err(format!("could not write {}: {e}", file.display())),
    }
}

/// Write `bytes` to a new formula SVG for `note` (VAULT-048): the first free name, asked for again when it was taken in
/// the meantime. The path in the vault.
fn new_file(tree: &TreeGuard, root: &Path, note: &Path, bytes: &[u8], date: (i32, u32, u32)) -> Result<PathBuf, String> {
    tree.covers(root).map_err(|e| e.to_string())?;
    for _ in 0..TRIES {
        let rel = crate::media::formula_svg_path(root, note, date).map_err(|e| format!("could not make a name for the formula: {e}"))?;
        match crate::fsutil::create_new(&root.join(&rel), bytes) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("could not write {}: {e}", rel.display())),
            Ok(()) => return Ok(rel),
        }
    }
    Err("could not find a free name for the formula".to_string())
}
