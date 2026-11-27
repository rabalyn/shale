//! What `![[Note]]`, `![[Note#Heading]]` and `![[Note#^id]]` show of the other note (LINK-019): the
//! whole text without its properties, the section of a heading, or one block. Pure text, no UI.

use super::{blocks, find_headings, front_matter_lines, lines_with_offsets};

/// The text of `text` an embed with `part` (the written `#…` of the link, without the `#`) shows:
/// - none: everything after the front matter;
/// - `^id`: the lines of that block (the item of a list; the paragraph, quote or table above an ID
///   that stands on a line of its own), the ID not included;
/// - a heading: from its line to the next heading of the same or a higher level.
///
/// None when the heading or the ID is not in the note.
pub fn excerpt(text: &str, part: Option<&str>) -> Option<String> {
    let lines: Vec<&str> = lines_with_offsets(text).into_iter().map(|(_, l)| l).collect();
    let front = front_matter_lines(text);
    let part = part.map(str::trim).filter(|p| !p.is_empty());
    let range = match part {
        None => front..lines.len(),
        Some(p) if p.starts_with('^') => block_lines(text, &lines, p)?,
        Some(p) => section_lines(text, &lines, p)?,
    };
    let joined = lines[range].join("\n");
    Some(blocks::strip(&joined).trim_matches('\n').to_string())
}

/// Whether an embed of `target` is a note and not a file: no extension, or `.md`.
pub fn names_a_note(target: &str) -> bool {
    let t = target.trim();
    t.is_empty() || t.ends_with(".md") || !std::path::Path::new(t).file_name().is_some_and(|n| n.to_string_lossy().contains('.'))
}

pub(super) fn is_item(line: &str) -> bool {
    let t = line.trim_start();
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    ["- ", "* ", "+ "].iter().any(|m| t.starts_with(m)) || (digits > 0 && [". ", ") "].iter().any(|m| t[digits..].starts_with(m)))
}

fn block_lines(text: &str, lines: &[&str], id: &str) -> Option<std::ops::Range<usize>> {
    let want = id.trim_start_matches('^').to_lowercase();
    let b = blocks::find(text).into_iter().find(|b| b.id.to_lowercase() == want)?;
    if b.own_line {
        let mut end = b.line;
        while end > b.target && lines[end - 1].trim().is_empty() {
            end -= 1;
        }
        return Some(b.target..end.max(b.target + 1));
    }
    let start = b.target;
    Some(start..b.line + 1)
}

fn section_lines(text: &str, lines: &[&str], heading: &str) -> Option<std::ops::Range<usize>> {
    let start = super::find_heading(text, heading)?;
    let level = super::heading_level(lines[start])?;
    let end = find_headings(text).into_iter().find(|(l, lv, _)| *l > start && *lv <= level).map_or(lines.len(), |(l, _, _)| l);
    Some(start..end)
}
