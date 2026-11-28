//! The parts of a note's text that `block:`, `section:` and `task:` look in (QUERY-041): a note is
//! cut into lines, and a line belongs to one block and one section. Nothing here reads the vault: it
//! is the text of one note in, line ranges out.

use std::ops::Range;

use crate::markdown;

/// The first line of a note's text that is not its front matter (the `---` block at the top).
pub fn body_start(lines: &[&str]) -> usize {
    if lines.first().is_none_or(|l| l.trim_end() != "---") {
        return 0;
    }
    lines.iter().skip(1).position(|l| matches!(l.trim_end(), "---" | "...")).map_or(0, |p| p + 2)
}

/// Is the line a heading: one to six `#`, then a space (or the end)?
pub fn is_heading(line: &str) -> bool {
    let hashes = line.trim_start().chars().take_while(|c| *c == '#').count();
    (1..=6).contains(&hashes) && line.trim_start()[hashes..].chars().next().is_none_or(char::is_whitespace)
}

/// The start of a list item: the marker (`-`, `*`, `+`, `1.`, `1)`) and the space after it.
fn item_start(line: &str) -> Option<usize> {
    let rest = line.trim_start();
    let lead = line.len() - rest.len();
    let marker = match rest.chars().next()? {
        '-' | '*' | '+' => 1,
        c if c.is_ascii_digit() => {
            let digits = rest.chars().take_while(char::is_ascii_digit).count();
            match rest[digits..].chars().next() {
                Some('.' | ')') => digits + 1,
                _ => return None,
            }
        }
        _ => return None,
    };
    let after = &rest[marker..];
    (after.is_empty() || after.starts_with(char::is_whitespace)).then(|| lead + marker + after.len().min(1))
}

/// The blocks of the lines (the line ranges): a paragraph is the lines up to a blank line, a list
/// item starts a block of its own, and so does a heading. Blank lines belong to no block. The
/// front matter is no block.
pub fn blocks(lines: &[&str]) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let from = body_start(lines);
    for (i, line) in lines.iter().enumerate().skip(from) {
        let blank = line.trim().is_empty();
        let new_block = !blank && (is_heading(line) || item_start(line).is_some());
        if blank || new_block {
            if let Some(s) = start.take() {
                out.push(s..i);
            }
        }
        if !blank {
            if is_heading(line) {
                out.push(i..i + 1);
            } else if start.is_none() {
                start = Some(i);
            }
        }
    }
    if let Some(s) = start {
        out.push(s..lines.len());
    }
    out
}

/// The sections of the lines: the text before the first heading, and each heading with what
/// follows it up to the next heading (the heading's own line included). Front matter is left out.
pub fn sections(lines: &[&str]) -> Vec<Range<usize>> {
    let from = body_start(lines);
    let mut out = Vec::new();
    let mut start = from;
    for (i, line) in lines.iter().enumerate().skip(from) {
        if is_heading(line) {
            if i > start {
                out.push(start..i);
            }
            start = i;
        }
    }
    if lines.len() > start {
        out.push(start..lines.len());
    }
    out
}

/// A task line: whether it is done, and the byte where its text starts. Done is what TASK-007 says:
/// the mark `x` or `X`, a custom mark with the done stamp, or `-` (cancelled, listed with the done
/// ones); `[ ]`, `[/]` (in progress) and any other custom mark are open.
pub fn task_of(line: &str) -> Option<(Mark, usize)> {
    let rest = line.trim_start().trim_start_matches('>').trim_start();
    let after = item_start(rest)?;
    let boxed = &rest[after..];
    let mut chars = boxed.chars();
    if chars.next()? != '[' {
        return None;
    }
    let mark = chars.next()?;
    if chars.next()? != ']' {
        return None;
    }
    let tail = chars.as_str();
    if !tail.is_empty() && !tail.starts_with(char::is_whitespace) {
        return None;
    }
    let mark = u8::try_from(mark).ok()?;
    // (the one definition of done is TASK-007's: `x`, or a custom mark with the stamp)
    let done = match markdown::check_state(mark)? {
        true => true,
        false => mark != b' ' && (markdown::done_stamp(tail).is_some() || markdown::task_kind(mark) == markdown::TaskKind::Cancelled),
    };
    Some((if done { Mark::Done } else { Mark::Open }, line.len() - tail.len()))
}

/// Whether a task line is open or done (a cancelled task counts as done, TASK-007).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Open,
    Done,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<&str> {
        text.lines().collect()
    }

    // spec: QUERY-041
    #[test]
    fn query_041_blocks_are_paragraphs_list_items_and_headings() {
        let text = "---\ntitle: x\n---\n# Head\nfirst para\nstill first\n\n- item one\n  continues\n- item two\n\nlast";
        let l = lines(text);
        assert_eq!(blocks(&l), vec![3..4, 4..6, 7..9, 9..10, 11..12]);
    }

    // spec: QUERY-041
    #[test]
    fn query_041_sections_run_from_a_heading_to_the_next_one() {
        let l = lines("intro\n# A\ntext\n## B\nmore\n# C");
        assert_eq!(sections(&l), vec![0..1, 1..3, 3..5, 5..6]);
        let l = lines("---\na: 1\n---\n# A\nx");
        assert_eq!(sections(&l), vec![3..5], "the front matter is no section");
        assert!(sections(&[]).is_empty());
    }

    // spec: QUERY-041
    #[test]
    fn query_041_a_task_line_has_its_mark_and_its_text() {
        let text = |l: &str| task_of(l).map(|(m, at)| (m, l[at..].trim().to_string()));
        assert_eq!(text("- [ ] buy milk"), Some((Mark::Open, "buy milk".into())));
        assert_eq!(text("  * [x] done thing"), Some((Mark::Done, "done thing".into())));
        assert_eq!(text("1. [X] numbered"), Some((Mark::Done, "numbered".into())));
        assert_eq!(text("- [/] half"), Some((Mark::Open, "half".into())), "in progress is open");
        assert_eq!(text("- [-] gone"), Some((Mark::Done, "gone".into())), "cancelled is listed with done");
        assert_eq!(text("- [?] ask ✅ 2026-11-26"), Some((Mark::Done, "ask ✅ 2026-11-26".into())), "a custom mark with the stamp is done");
        assert_eq!(text("- [?] ask"), Some((Mark::Open, "ask".into())));
        assert_eq!(text("- [1] Smith"), None, "a digit is no mark");
        assert_eq!(text("> - [ ] quoted"), Some((Mark::Open, "quoted".into())));
        assert_eq!(text("- [ ]"), Some((Mark::Open, String::new())));
        assert_eq!(text("- [ ]x"), None, "the box needs a space after it");
        assert_eq!(text("- plain item"), None);
        assert_eq!(text("[ ] no marker"), None);
        assert_eq!(text("text - [ ] not at the start"), None);
    }
}
