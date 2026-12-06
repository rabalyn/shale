//! An embedded text file in the exports (PDF-046): `![[file.rs]]` and `![[file.rs#L10-L40]]` alone on a line are written
//! as a fenced code block in the language of the file's extension, with its name above it, so that every export
//! (the built-in PDF, LaTeX and Typst, Word, the site and books) draws it as it draws any code block, coloured where
//! the exporter colours code. [`crate::markdown::export_embeds`] calls [`written`] for every embed it finds.

use super::embed::{prepare, Code, Embed};
use crate::markdown::LinkSpan;
use crate::vault::Vault;
use std::path::Path;

/// The fence for `text`: backticks, one more than the longest run in it (at least three), so that the text cannot end its own
/// block and write markdown after it (SEC-069, EDIT-189).
fn fence(text: &str) -> String {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    "`".repeat((longest + 1).max(3))
}

/// `s` as plain words in a line of markdown: what has a meaning there has a backslash before it.
fn plain(s: &str) -> String {
    s.chars().flat_map(|c| if "\\*_`[]<>#|&".contains(c) { vec!['\\', c] } else { vec![c] }).collect()
}

/// The words above the block: the name, and the lines when the link asks for a range.
fn caption(code: &Code) -> String {
    let name = plain(&code.name);
    match (&code.part, code.shown) {
        (Some(_), n) if n > 0 => format!("*{name}, lines {}-{}*", code.first, code.first + n - 1),
        _ => format!("*{name}*"),
    }
}

/// The text the embed `l` in the note `host` is written as; None when it is no text file (it stays as it is).
pub fn written(vault: &Vault, host: &Path, l: &LinkSpan) -> Option<String> {
    Some(match prepare(vault, host, &l.target, l.heading.as_deref())? {
        Embed::Notice(words) => format!("*{}*", plain(&words)),
        Embed::Code(code) => {
            let fence = fence(&code.text);
            let mut out = caption(&code);
            if code.shown > 0 {
                out.push_str(&format!("\n\n{fence}{}\n{}\n{fence}", code.word, code.text));
            }
            if let Some(note) = &code.note {
                out.push_str(&format!("\n\n*{}*", plain(note)));
            }
            out
        }
    })
}
