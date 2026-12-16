//! The pictures of a note in the Word file (DOCX-026, #1440): a picture written the Markdown way, `![alt](target "title")`,
//! is looked up like the reading view and the other exports look it up (`Vault::resolve_media`: the note's own folder, the
//! vault's top folder, a bare name anywhere) and written with the percent-encoded vault path of its file, so that pandoc,
//! which searches only the work folder and the vault's top folder, finds it (the `![[…]]` embeds are written the same way
//! by `prepare_text_with`, DOCX-003). A picture that will not be in the Word file is named in the export's warnings (DOCX-016).
//! Only files of the vault get a path: a picture from outside stays as written and the filter drops it (DOCX-023).

use crate::vault::{rel_to_string, Shown, Vault};
use std::ops::Range;
use std::path::Path;

/// What a path must not hold to be written in `![[…]]` (DOCX-003): the characters that end a target or the link.
pub const UNWRITABLE: [char; 4] = ['#', '|', '[', ']'];

/// What becomes of one picture.
enum Fate {
    /// not a matter of this module
    Leave,
    /// the destination is written as this (encoded) vault path
    Write(String),
    /// the picture will not be in the Word file: why
    Warn(String),
}

/// The bytes of the front matter, which the export takes off.
fn front_matter_len(text: &str) -> usize {
    text.split_inclusive('\n').take(crate::markdown::front_matter_lines(text)).map(str::len).sum()
}

/// What happens to the picture `target` of the note `rel`; `wiki`: written `![[target]]`, which `prepare_text_with` writes itself,
/// so that only a path it cannot write is a matter here.
fn fate(vault: &Vault, rel: &Path, target: &str, wiki: bool, formula: &dyn Fn(&str) -> Option<String>) -> Fate {
    let picture = crate::media::is_image(Path::new(target));
    if !(picture || crate::math::svg::is_svg_target(target)) || (target.contains("://") && !crate::media::outside::is_file_link(target)) {
        return Fate::Leave;
    }
    match vault.resolve_media(target, Some(rel)) {
        Shown::Vault(p) if wiki => {
            let path = rel_to_string(&p);
            if picture && formula(target).is_none() && path.contains(UNWRITABLE) {
                Fate::Warn(format!("“{path}” has a character in its path that a [[link]] cannot hold (# | [ ]); write the picture as ![](…) or rename the folder; it is not in the Word file"))
            } else {
                Fate::Leave
            }
        }
        Shown::Vault(p) => Fate::Write(crate::encoding::percent_path(&rel_to_string(&p))),
        Shown::Outside(_) if picture => Fate::Warn(format!("“{target}” is outside the vault; only pictures of the vault are put in the Word file, so it is left out")),
        Shown::Outside(_) | Shown::Checking { .. } => Fate::Leave,
        Shown::Nothing if picture => Fate::Warn(format!("“{target}” was not found in the vault; it is not in the Word file")),
        Shown::Nothing => Fate::Leave,
    }
}

/// The range of the destination of a Markdown picture without the blanks around it (angle brackets are part of it).
fn destination(text: &str, target_range: &Range<usize>) -> Option<Range<usize>> {
    let raw = text.get(target_range.clone())?;
    let start = target_range.start + (raw.len() - raw.trim_start().len());
    Some(start..start + raw.trim().len())
}

/// `text`, the text of the note `rel`, with the destination of each Markdown picture of the vault written as the percent-encoded
/// vault path of its file (alt text and title stay as they are), and the warnings of the pictures that will not be in the
/// Word file, once for each. Nothing in code, comments or the front matter, and no web address.
pub fn vault_paths(vault: &Vault, rel: &Path, text: &str, formula: &dyn Fn(&str) -> Option<String>) -> (String, Vec<String>) {
    let mut warnings: Vec<String> = Vec::new();
    if !text.contains("![") {
        return (text.to_string(), warnings);
    }
    let body = front_matter_len(text);
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for link in crate::markdown::find_links(text).iter().filter(|l| l.embed && l.range.start >= body) {
        let wiki = text.get(link.range.clone()).is_some_and(|t| t.starts_with("![["));
        if !wiki && !link.markdown_style {
            // `<img src>` is no picture of the Word file today
            continue;
        }
        match fate(vault, rel, &link.target, wiki, formula) {
            Fate::Leave => {}
            Fate::Write(path) => edits.extend(destination(text, &link.target_range).map(|r| (r, path))),
            Fate::Warn(why) => {
                if !warnings.contains(&why) {
                    warnings.push(why);
                }
            }
        }
    }
    let mut out = text.to_string();
    // from the end, so that the ranges before stay right
    for (range, path) in edits.into_iter().rev() {
        out.replace_range(range, &path);
    }
    (out, warnings)
}

#[cfg(test)]
#[path = "pictures_tests.rs"]
mod tests;
