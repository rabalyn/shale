//! `![[file.rs]]` and `![[file.rs#L10-L40]]` (EDIT-205, LINK-025, LINK-026): the lines of a text file that an embed
//! shows, and the words around them. The reading view, the editor and the exports all start here.

use super::file::{cached, Loaded, TextFile};
use super::range::LineRange;
use crate::vault::{FileKind, Vault};
use std::path::{Path, PathBuf};

/// The most lines an embed shows; the rest is a note that says how many are left (EDIT-205).
pub const MAX_LINES: usize = 200;

/// What an embed of a text file shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Embed {
    Code(Code),
    /// the file cannot be shown: what is wrong
    Notice(String),
}

/// The lines of an embed.
#[derive(Clone, Debug, PartialEq)]
pub struct Code {
    pub rel: PathBuf,
    /// the name above the block
    pub name: String,
    /// the part after `#` as written (`L10-L40`), shown after the name
    pub part: Option<String>,
    /// the language word for the highlighting
    pub word: String,
    /// the lines shown, without a last line end
    pub text: String,
    /// the number of the first line shown (counted from 1): the numbers of the block start here
    pub first: usize,
    pub shown: usize,
    /// a line of words below the block: lines left out, a range past the end, a file that was cut
    pub note: Option<String>,
}

/// The lines of `file` that the range `part` asks for (the whole file when it asks for none): the text, the number of
/// the first line, how many lines, and the note below them. A range clamps to the lines that exist, a range past the
/// end shows none and says how long the file is; more than [`MAX_LINES`] are cut with a note.
pub fn lines_of<'a>(file: &'a TextFile, part: Option<&str>) -> (&'a str, usize, usize, Option<String>) {
    let total = file.line_count();
    let range = part.and_then(LineRange::parse);
    let mut notes = Vec::new();
    let (first, last) = match range.map(|r| r.clamp(total).ok_or(r)) {
        Some(Ok(clamped)) => clamped,
        Some(Err(_)) => {
            notes.push(format!("The file has {total} line{}", if total == 1 { "" } else { "s" }));
            return ("", 1, 0, Some(notes.join(" · ")));
        }
        None => (1, total),
    };
    let last_shown = last.min(first + MAX_LINES - 1);
    if last_shown < last {
        let left = last - last_shown;
        notes.push(format!("{left} more line{} in the file", if left == 1 { "" } else { "s" }));
    }
    if file.truncated && last == total {
        notes.push("Only the start of the file is shown".to_string());
    }
    let shown = if total == 0 { 0 } else { last_shown + 1 - first };
    (if shown == 0 { "" } else { file.lines(first - 1, last_shown - 1) }, first, shown, (!notes.is_empty()).then(|| notes.join(" · ")))
}

/// The embed `target` with the part `part` after the `#`, written in the note `host`; None when the target is no text
/// file of the vault (the caller draws it as before).
pub fn prepare(vault: &Vault, host: &Path, target: &str, part: Option<&str>) -> Option<Embed> {
    let rel = vault.resolve(target, Some(host)).filter(|r| vault.file(r).is_some_and(|f| f.kind == FileKind::Text))?;
    // a text file that a usable format of an add-on claims (`a.boxes.txt`) is a diagram, not lines of text (EXT-388)
    if matches!(crate::diagram_embed::service().claim(&rel), crate::diagram_embed::Claim::Usable(_)) {
        return None;
    }
    let name = vault.file(&rel).map(|f| f.display_name()).unwrap_or_default();
    Some(match &*cached(&vault.abs(&rel)) {
        Loaded::Text(file) => {
            let (text, first, shown, note) = lines_of(file, part);
            let part = part.map(str::trim).filter(|p| LineRange::parse(p).is_some()).map(str::to_string);
            Embed::Code(Code { word: super::kind::language_of(&name), rel, name, part, text: text.to_string(), first, shown, note })
        }
        Loaded::NotText => Embed::Notice(format!("“{name}” is not a text file")),
        Loaded::Unreadable(why) => Embed::Notice(format!("“{name}” cannot be read: {why}")),
    })
}
