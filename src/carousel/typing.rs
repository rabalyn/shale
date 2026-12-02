//! Enter and vim-lite's `o` on a line of a carousel (EDIT-206): the carousel goes on as a list does
//! (`lists::continue_list`). After a slide, Enter starts the next one, `> ![[`, which is where the
//! list of embeds opens; on an empty slide it ends the carousel; after the title it starts the
//! first slide. Pure text in, text out, like the list code.

use super::{head, quote_content, slide};
use crate::markdown;

/// What a quote line of a carousel is, apart from the title.
#[derive(PartialEq)]
enum Part {
    /// a finished slide (`![[a.png|Caption]]`)
    Slide,
    /// no slide yet: nothing, or `![[` or `![[]]`, as the list of embeds and the toolbar button leave it
    Empty,
}

fn part(content: &str, line: usize) -> Option<Part> {
    if matches!(content, "" | "![[" | "![[]]") {
        return Some(Part::Empty);
    }
    slide(content, line).map(|_| Part::Slide)
}

/// Enter (or `o`) with the cursor `cursor` (a byte) at the end of a line of a carousel: the new text
/// and the cursor in it, or none when the line is not a line of a carousel, the cursor is not at its
/// end, or the carousel goes on below (Enter is then the plain break of any quote line).
pub fn continue_slide(text: &str, cursor: usize) -> Option<(String, usize)> {
    let fenced = markdown::fenced_code_lines(text);
    let lines = markdown::lines_with_offsets(text);
    let i = lines.iter().position(|(from, l)| (*from..=*from + l.len()).contains(&cursor))?;
    let (from, line) = lines[i];
    let content = quote_content(line)?;
    if fenced[i] || cursor != from + line.len() {
        return None;
    }
    let title = head(content).is_some();
    let kind = if title { None } else { Some(part(content, i)?) };
    if !title && !under_a_title(&lines, &fenced, i) {
        return None;
    }
    let next_is_quoted = lines.get(i + 1).is_some_and(|l| quote_content(l.1).is_some());
    let start = format!("{}> ![[", &line[..line.find('>')?]);
    match kind {
        // the end of the carousel: the line goes, the cursor is on the line it leaves, below the carousel
        Some(Part::Empty) if !next_is_quoted => Some((format!("{}{}", &text[..from], &text[cursor..]), from)),
        Some(Part::Empty) => None,
        // after the title only when no slide follows (else Enter is a plain break)
        None if next_is_quoted => None,
        _ => {
            let new = format!("{}\n{start}{}", &text[..cursor], &text[cursor..]);
            Some((new, cursor + 1 + start.len()))
        }
    }
}

/// Whether the quote lines above line `i` are slides (or the start of one) down to a `[!carousel]` line.
fn under_a_title(lines: &[(usize, &str)], fenced: &[bool], i: usize) -> bool {
    for j in (0..i).rev() {
        let Some(content) = quote_content(lines[j].1).filter(|_| !fenced[j]) else { return false };
        if head(content).is_some() {
            return true;
        }
        if part(content, j).is_none() {
            return false;
        }
    }
    false
}
