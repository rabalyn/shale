//! The footnote definitions the website loses (EDIT-319, #1472): Goldmark reads no Markdown inside an HTML block, so a mark in one is characters and
//! the definition it names is not on the page. A definition that no mark uses at all is named by `export_prep::check_footnotes`; this names the ones
//! that **only a mark inside an HTML block** uses, with the note, the label and the line, never the words.

use crate::markdown::html_raw;
use crate::markdown::{self, footnote_unused};
use std::ops::Range;

/// The notices for the definitions of the note `name` (its stored text `text`) that only a mark inside an HTML block uses.
pub fn lost_in_html(text: &str, name: &str) -> Vec<String> {
    if !text.contains('<') || !text.contains("]:") {
        return Vec::new();
    }
    // the text the export reads: without the person's versions (the lines are then those of the file only when none was taken out) and without comments
    let own = markdown::export_prep::quietly(|| markdown::export_prep::private_out(text, "").into_owned());
    let same_lines = own.matches('\n').count() == text.matches('\n').count();
    let open = markdown::comments::strip(&own).into_owned();
    let math: Vec<Range<usize>> = markdown::find_math(&open).into_iter().map(|m| m.range).collect();
    let raw = html_raw::analyse(&open, &math);
    if raw.blocks.is_empty() {
        return Vec::new();
    }
    let plain = footnote_unused::unused(&open);
    footnote_unused::unused_where(&open, &|at| raw.block_at(at).is_some())
        .into_iter()
        .filter(|u| !plain.contains(u))
        .map(|u| {
            let at = if same_lines { format!(" (line {})", u.line + 1) } else { String::new() };
            format!("“{name}”: footnote “{}”{at} is only used inside an HTML block, where the website does not read it as a footnote, and is left out", u.label)
        })
        .collect()
}
