//! The diagrams of a note in the Word file (MERM-013): a fenced `mermaid` block becomes a PNG picture of the diagram (made
//! by `mermaid::png`, two pixels for each unit) written into the work folder and an image of it in the text pandoc reads,
//! as wide as the diagram is on a screen and no wider than the text of the page. A block that cannot be drawn stays the code
//! block with the line "Not drawn as a diagram: why." under it and a warning of the export. The picture's address is one that
//! Shale wrote itself, so the filter lets pandoc read it (DOCX-023).

use crate::pdf::tex::compile::WorkDir;
use std::ops::Range;
use std::sync::{Arc, Mutex};

/// How many CSS pixels (a diagram unit) make an inch.
const UNITS_PER_INCH: f32 = 96.0;

/// The words of the width a picture is shown with: the filter reads them from the title of the image and makes the width of
/// the picture of them (a title of that form is never the person's, it is written only here).
pub const WIDTH_TITLE: &str = "shale-width=";

/// The text with each drawable `mermaid` block written as an image of its PNG in `work`, the address of each picture added to
/// `outside` (the pictures the filter may let through) and the warnings of the blocks that stay code added to `told`.
/// `note` is the name of the note, which a warning starts with; `text_width` is the width of the page's text in inches.
pub fn embed(text: &str, note: &str, work: &WorkDir, text_width: f32, outside: &mut Vec<String>, told: &Arc<Mutex<Vec<String>>>) -> String {
    let lines = crate::markdown::lines_with_offsets(text);
    let texts: Vec<&str> = lines.iter().map(|l| l.1).collect();
    let fences: Vec<_> = crate::syntax::fences(&texts).into_iter().filter(|f| f.lang == "mermaid" && f.closed).collect();
    let mut out = text.to_string();
    let mut warnings: Vec<String> = Vec::new();
    // from the end, so that the ranges before stay right
    for fence in fences.iter().rev() {
        let code = texts[fence.open + 1..fence.end - 1].join("\n");
        let range: Range<usize> = lines[fence.open].0..lines[fence.end - 1].0 + lines[fence.end - 1].1.len();
        let written = match picture(&code, work, text_width) {
            Ok((address, width)) => {
                if !outside.contains(&address) {
                    outside.push(address.clone());
                }
                format!("![](<{address}> \"{WIDTH_TITLE}{width:.4}in\")")
            }
            Err(why) => {
                let at = if note.is_empty() { String::new() } else { format!("{note}: ") };
                let w = format!("{at}{}: {why}", crate::mermaid::export::PRINTED_AS_CODE);
                if !warnings.contains(&w) {
                    warnings.push(w);
                }
                format!("{}\n\n_{}_", &text[range.clone()], plain(&format!("Not drawn as a diagram: {why}.")))
            }
        };
        out.replace_range(range, &written);
    }
    warnings.reverse();
    let mut all = told.lock().unwrap_or_else(|e| e.into_inner());
    for w in warnings {
        if !all.contains(&w) {
            all.push(w);
        }
    }
    out
}

/// The picture of the diagram `code` in `work`: its address and its width in inches, or why it is not a picture.
fn picture(code: &str, work: &WorkDir, text_width: f32) -> Result<(String, f32), String> {
    let list = crate::mermaid::export::draw(code)?;
    let bytes = crate::mermaid::png::png(&list)?;
    let name = crate::mermaid::export::file_name_as(code, "png");
    work.write(&name, &bytes).map_err(|e| format!("the picture of the diagram could not be written: {e}"))?;
    let address = crate::web_images::file_address(&work.path().join(&name));
    Ok((address, (list.width / UNITS_PER_INCH).min(text_width.max(0.5))))
}

/// `words` as Markdown text: what could be markup is escaped, so a reason that names a character is read as the words it is.
fn plain(words: &str) -> String {
    let mut out = String::with_capacity(words.len());
    for c in words.chars() {
        if matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '!' | '#' | '|' | '$' | '~' | '=') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
#[path = "diagram_tests.rs"]
mod tests;
