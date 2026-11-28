//! Callouts in the editor (EDIT-160), without a window: which lines a folded callout hides, where
//! its head line has the marker and the title, and which callouts a line is in. The editor
//! (`editor/callout_ui.rs`) draws and acts on this; the folds of headings and blocks (`fold.rs`) take
//! the hidden lines into their view.

use super::model::Callout;
use std::ops::Range;

/// What the folded callouts hide: the lines with no height (the body but its first line), and the
/// first body lines, which keep their row for the dimmed "…" that is painted over them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hidden {
    pub hidden: Vec<Range<usize>>,
    pub veiled: Vec<usize>,
}

/// The callouts the editor draws as callouts: all of `model::find`, but the carousels that show pictures
/// (EDIT-144 draws those).
pub fn find(text: &str) -> Vec<Callout> {
    let mut found = super::model::find(text);
    if found.iter().any(|c| c.kind == super::Kind::Carousel) {
        let cars = crate::carousel::find(text);
        found.retain(|c| !cars.iter().any(|k| k.lines.start == c.lines.start));
    }
    found
}

/// Is the body of `c` hidden: a mark `-`, and a body to hide.
pub fn is_folded(c: &Callout) -> bool {
    c.starts_folded() && !c.body.is_empty()
}

/// The lines the folded callouts of `callouts` (in the order they start) hide. A callout inside the
/// body of a folded one is hidden with it and adds nothing of its own.
pub fn hidden(callouts: &[Callout]) -> Hidden {
    let mut out = Hidden::default();
    let mut inside = 0;
    for c in callouts {
        if c.lines.start < inside || !is_folded(c) {
            continue;
        }
        inside = c.lines.end;
        out.veiled.push(c.body.start);
        if c.body.len() > 1 {
            out.hidden.push(c.body.start + 1..c.body.end);
        }
    }
    out
}

/// The folded callouts whose hidden body holds `line`, outer first (the body's first line included:
/// the cursor does not stay there either).
pub fn folded_at(callouts: &[Callout], line: usize) -> Vec<&Callout> {
    callouts.iter().filter(|c| is_folded(c) && c.body.contains(&line)).collect()
}

/// Where the parts of a callout's head line are, in bytes of the line: the quote marks, the marker
/// `[!type]`, its fold mark and the blanks after it (what the editor hides while the cursor is
/// elsewhere: the range from the start of the line) and the start of the title. `None` for a line
/// that holds no marker.
pub fn head_parts(line: &str) -> Option<(Range<usize>, usize)> {
    let open = line.find("[!")?;
    let close = open + line[open..].find(']')? + 1;
    let mut end = close;
    if matches!(line.as_bytes().get(end), Some(b'-' | b'+')) {
        end += 1;
    }
    let title = end + (line[end..].len() - line[end..].trim_start().len());
    Some((0..title, title))
}
