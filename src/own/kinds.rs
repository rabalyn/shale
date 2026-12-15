//! The shapes of the notes whose parts the host can tell without asking anyone (OWN-013): a whole-note proposal (one part, `note`) and an import (two parts, `front` and
//! `body`). The rewrite of a link or of a property by the host (`note_rules::rewritten`) needs the parts of the note before and after, and the writers of these notes
//! (`extension::services::whole`, `import::own_text`) read the same parts: so the readers are here, below both. Pure: text in, text out.

use super::blocks;

/// What a merge made.
#[derive(Debug, PartialEq, Eq)]
pub struct Made {
    pub text: String,
    /// The note is to be copied whole before it is written (OWN-017, OWN-019).
    pub copy: bool,
    /// The person's versions written as blocks.
    pub blocks: u32,
}

/// The note's line is of a newer Shale: it is left as it is.
#[derive(Debug, PartialEq, Eq)]
pub struct Foreign;

/// The id of the one part of a whole note.
pub const WHOLE_PART: &str = "note";

/// A whole note has one part, which starts at its title line.
pub fn whole_is_start(l: &str) -> bool {
    l.starts_with("# ")
}

/// The index of the title line: the first line of the rest of the note that starts with `# ` and is neither in a block of the person's nor in a fenced code block.
pub(crate) fn title_at(lines: &[&str], spans: &[(usize, usize)]) -> Option<usize> {
    let mut fence: Option<&str> = None;
    for (i, l) in lines.iter().enumerate() {
        if spans.iter().any(|s| s.0 <= i && i <= s.1) {
            continue;
        }
        let t = l.trim_start();
        match fence {
            Some(f) if t.starts_with(f) => fence = None,
            Some(_) => {}
            None if t.starts_with("```") => fence = Some("```"),
            None if t.starts_with("~~~") => fence = Some("~~~"),
            None if l.starts_with("# ") => return Some(i),
            None => {}
        }
    }
    None
}

/// The parts of a whole note's text without its check line, as the rule hashes them: `(id, text)` (OWN-013).
pub fn whole_parts(text: &str) -> Vec<(String, String)> {
    let lines: Vec<&str> = text.split('\n').collect();
    let n = crate::markdown::front_matter_lines(text).min(lines.len());
    let rest = &lines[n..];
    let spans = blocks::spans(rest, &whole_is_start);
    let at = title_at(rest, &spans).unwrap_or(0);
    let body = blocks::outside(rest, &spans, at).join("\n").trim_end().to_string();
    vec![(WHOLE_PART.to_string(), body)]
}

/// The key of the day of the first import in the front matter of an imported note (IMP-076): it is no part of the note's value.
pub const IMPORTED_KEY: &str = "imported";

/// The ids of the two parts of an imported note.
pub const FRONT: &str = "front";
pub const BODY: &str = "body";

/// An imported note has no anchor lines: the body is one part (a mail's own `# ` lines are text of it).
pub fn import_is_start(_: &str) -> bool {
    false
}

/// A note read as `\n` text without its check line.
pub struct Read<'a> {
    /// the front matter lines with their `---`
    pub front: Vec<&'a str>,
    pub rest: Vec<&'a str>,
    pub spans: Vec<(usize, usize)>,
    /// index in `rest` of the title line (0 when there is none)
    pub at: usize,
}

pub fn read(text: &str) -> Read<'_> {
    let lines: Vec<&str> = text.split('\n').collect();
    let n = crate::markdown::front_matter_lines(text).min(lines.len());
    let (front, rest) = lines.split_at(n);
    let spans = blocks::spans(rest, &import_is_start);
    let at = title_at(rest, &spans).unwrap_or(0);
    Read { front: front.to_vec(), rest: rest.to_vec(), spans, at }
}

/// The front matter as it is hashed: without the day of the first import.
pub fn front_text(front: &[&str]) -> String {
    front.iter().filter(|l| !l.starts_with(&format!("{IMPORTED_KEY}:"))).copied().collect::<Vec<_>>().join("\n").trim().to_string()
}

pub fn body_text(r: &Read) -> String {
    blocks::outside(&r.rest, &r.spans, r.at).join("\n").trim_end().to_string()
}

/// The parts of an imported note's text (the check line is not in it): `(id, hashed text)`.
pub fn import_parts(text: &str) -> Vec<(String, String)> {
    let r = read(text);
    vec![(FRONT.to_string(), front_text(&r.front)), (BODY.to_string(), body_text(&r))]
}
