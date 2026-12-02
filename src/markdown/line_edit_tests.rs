//! Tests of EDIT-194: the lines a typed key changed, and what stays as it is.

use super::line_edit::Span;
use super::{find_links, find_tags, find_tasks, Task};

/// A tiny deterministic generator, for the differential tests.
pub(crate) struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// Pieces a random note is made of: prose, and everything that makes a place of the index or of a block.
const PIECES: &[&str] = &[
    "word ",
    "more words ",
    "ä ö ",
    "x",
    " ",
    "\n",
    "\n",
    "\n\n",
    "# Head\n",
    "## Sub\n",
    "- item\n",
    "  - child\n",
    "- [ ] task 📅 2026-01-31\n",
    "[[Link]]",
    "![[pic.png|20]]",
    "[a](b.md)",
    "#tag ",
    "```\n",
    "~~~\n",
    "`code`",
    "%%",
    "<!--",
    "-->",
    "> quote\n",
    "> [!note] Title\n",
    "---\n",
    "--\n",
    "| a | b |\n",
    "1. one\n",
    "<img src=\"p.png\">",
    "[",
    "]",
    "#",
    "(",
    "\r\n",
];

pub(crate) fn random_text(rng: &mut Rng, pieces: usize) -> String {
    (0..pieces).map(|_| PIECES[rng.next(PIECES.len())]).collect()
}

/// A random edit of `text`: a few characters typed, pasted or deleted at a random place on a character boundary.
pub(crate) fn random_edit(rng: &mut Rng, text: &str) -> String {
    let mut at = rng.next(text.len() + 1);
    while !text.is_char_boundary(at) {
        at += 1;
    }
    let mut out = text.to_string();
    let mut end = (at + rng.next(4)).min(text.len());
    while !text.is_char_boundary(end) {
        end += 1;
    }
    let typed = ["x", "ab", "é", " ", "\n", "-", "[", "# ", "word ", "", "`", "%"][rng.next(12)];
    out.replace_range(at..end, typed);
    out
}

fn tasks_key(tasks: &[Task]) -> Vec<(usize, usize, bool, String)> {
    tasks.iter().map(|t| (t.line, t.check_offset, t.done, t.text.clone())).collect()
}

// spec: EDIT-194
#[test]
fn edit_194_the_span_is_the_whole_lines_that_differ() {
    assert_eq!(Span::between("a\nb\nc", "a\nb\nc"), None);
    let s = Span::between("one\ntwo\nthree", "one\ntwxo\nthree").unwrap();
    assert_eq!((s.start, s.old_end, s.new_end), (4, 7, 8), "the line of the typed key, without its newline");
    let s = Span::between("a\nb", "a\n\nb").unwrap();
    assert_eq!(s.regions("a\nb", "a\n\nb"), ("b", "\nb"), "a newline typed in front of a line: that line and the new one");
    let s = Span::between("abc", "abcd").unwrap();
    assert_eq!((s.start, s.old_end, s.new_end), (0, 3, 4), "appended to the last line");
    let s = Span::between("aaa\nbbb", "aa\nbbb").unwrap();
    assert_eq!(s.regions("aaa\nbbb", "aa\nbbb"), ("aaa", "aa"), "repeated characters: the end of the common prefix is not the end of the line");
    let s = Span::between("é", "éé").unwrap();
    assert_eq!((s.start, s.old_end, s.new_end), (0, 2, 4));
    assert_eq!(s.shift(0), None);
    let s = Span::between("a\nb\nc", "a\nbb\nc").unwrap();
    assert_eq!((s.shift(0), s.shift(1), s.shift(2), s.shift(4), s.shift(5)), (Some(0), Some(1), None, Some(5), Some(6)));
    assert_eq!(s.delta(), 1);
    assert_eq!(s.lines_delta("a\nb\nc", "a\nbb\nc"), 0);
    assert_eq!(Span::between("a\nb", "a\nb\nc").unwrap().lines_delta("a\nb", "a\nb\nc"), 1);
}

// spec: EDIT-194
#[test]
fn edit_194_a_long_text_is_compared_in_blocks_and_the_span_is_still_exact() {
    let line = "some words of a line of prose\n";
    let old = line.repeat(5000);
    let at = old.len() / 2;
    let mut new = old.clone();
    new.insert(at + 3, 'x');
    let s = Span::between(&old, &new).unwrap();
    assert_eq!((s.start, s.old_end - s.start, s.new_end - s.start), (at - (at % line.len()), line.len() - 1, line.len()));
}

// spec: EDIT-194
#[test]
fn edit_194_what_the_index_reads_is_not_plain() {
    let plain = |old: &str, new: &str| Span::between(old, new).unwrap().plain_for_index(old, new);
    assert!(plain("title\nsome prose\nmore", "title\nsome prosex\nmore"), "a letter in prose");
    assert!(plain("title\nsome prose\nmore", "title\nsome\nprose\nmore"), "a newline in prose");
    for typed in ["[", "]", "#", "`", "~", "%", "<", ">"] {
        let new = format!("title\nsome {typed}prose\nmore");
        assert!(!plain("title\nsome prose\nmore", &new), "{typed} is read by the index");
    }
    assert!(!plain("title\nsome [[A]] prose\nx", "title\nsome [[A]] prosex\nx"), "a line that has a link is parsed again");
    assert!(!plain("first\nx", "firsty\nx"), "the first line may become a front matter");
    assert!(!plain("---\ntitle: a\n---\nbody", "---\ntitle: ab\n---\nbody"), "the front matter");
    assert!(plain("---\ntitle: a\n---\nbody", "---\ntitle: a\n---\nbodyx"), "the body after it");
    assert!(!plain("---\ntitle: a\nbody", "---\ntitle: a\n---body\nbody"), "a `-` where a front matter may be closed");
}

// spec: EDIT-194
#[test]
fn edit_194_what_a_block_is_made_of_is_not_plain() {
    let text = "intro\n# Heading\nsome prose\n  - item\nmore prose\n";
    let plain = |new: &str| Span::between(text, new).unwrap().plain_for_blocks(text, new, |l| l == 1 || l == 3);
    assert!(plain("intro\n# Heading\nsome prosex\n  - item\nmore prose\n"));
    assert!(!plain("intro\n# Headingx\nsome prose\n  - item\nmore prose\n"), "the header of a block: its title");
    assert!(!plain("intro\n# Heading\nsome prose\n  - itemx\nmore prose\n"), "the header of a block: its title");
    assert!(!plain("intro\n# Heading\nsome prose\n\n  - item\nmore prose\n"), "a newline");
    assert!(!plain("intro\n# Heading\n- some prose\n  - item\nmore prose\n"), "a list item is made");
    assert!(!plain("intro\n# Heading\n> some prose\n  - item\nmore prose\n"), "a quote is made");
    assert!(!plain("intro\n# Heading\n```some prose\n  - item\nmore prose\n"), "a fence is made");
    assert!(!plain("intro\n# Heading\n some prose\n  - item\nmore prose\n"), "the indentation changes");
    assert!(!plain("intro\n# Heading\n\n  - item\nmore prose\n"), "a line gets blank");
    assert!(!plain("introx\n# Heading\nsome prose\n  - item\nmore prose\n"), "the first line");
}

// spec: EDIT-194
#[test]
fn edit_194_a_plain_change_leaves_the_index_of_random_notes_as_a_new_parse_finds_it() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let (mut plain, mut other) = (0, 0);
    for _ in 0..4000 {
        let pieces = 3 + rng.next(30);
        let old = random_text(&mut rng, pieces);
        let new = random_edit(&mut rng, &old);
        let Some(span) = Span::between(&old, &new) else { continue };
        let (o, n) = span.regions(&old, &new);
        assert_eq!((&old[..span.start], &old[span.old_end..]), (&new[..span.start], &new[span.new_end..]), "the text outside the lines is the same");
        assert!(o.len() <= old.len() && n.len() <= new.len());
        if !span.plain_for_index(&old, &new) {
            other += 1;
            continue;
        }
        plain += 1;
        let lines = span.lines_delta(&old, &new);
        let links: Vec<_> = find_links(&old)
            .into_iter()
            .map(|mut l| {
                l.range = span.shift_range(&l.range).unwrap_or_else(|| panic!("a link in the changed lines: {old:?} -> {new:?}"));
                l.target_range = span.shift_range(&l.target_range).unwrap();
                l
            })
            .collect();
        assert_eq!(links, find_links(&new), "{old:?} -> {new:?}");
        let tasks: Vec<_> = find_tasks(&old)
            .into_iter()
            .map(|mut t| {
                if t.check_offset >= span.old_end {
                    t.line = (t.line as isize + lines) as usize;
                }
                t.check_offset = span.shift(t.check_offset).unwrap_or_else(|| panic!("a task in the changed lines: {old:?} -> {new:?}"));
                t
            })
            .collect();
        assert_eq!(tasks_key(&tasks), tasks_key(&find_tasks(&new)), "{old:?} -> {new:?}");
        let names = |t: &str| find_tags(t).into_iter().map(|x| x.1).collect::<Vec<_>>();
        assert_eq!(names(&old), names(&new), "{old:?} -> {new:?}");
        assert_eq!(super::frontmatter_tags(&old), super::frontmatter_tags(&new));
        assert_eq!(crate::thread::Meta::parse(&old).is_some(), crate::thread::Meta::parse(&new).is_some());
        assert_eq!(super::aliases(&old), super::aliases(&new));
        assert_eq!(super::title_property(&old), super::title_property(&new));
    }
    assert!(plain > 300 && other > 300, "the generator makes both kinds of edit: {plain} plain, {other} not");
}

// spec: EDIT-194
#[test]
fn edit_194_a_plain_change_leaves_the_blocks_and_callouts_of_random_notes_as_a_new_parse_finds_them() {
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    let (mut plain, mut other) = (0, 0);
    for _ in 0..6000 {
        let pieces = 3 + rng.next(30);
        let old = random_text(&mut rng, pieces);
        let new = random_edit(&mut rng, &old);
        let Some(span) = Span::between(&old, &new) else { continue };
        let blocks = crate::fold::find_blocks(&old);
        let callouts = crate::callout::editor::find(&old);
        if !span.plain_for_blocks(&old, &new, |l| blocks.iter().any(|b| b.header == l) || callouts.iter().any(|c| c.lines.start == l)) {
            other += 1;
            continue;
        }
        plain += 1;
        assert_eq!(blocks, crate::fold::find_blocks(&new), "{old:?} -> {new:?}");
        assert_eq!(callouts, crate::callout::editor::find(&new), "{old:?} -> {new:?}");
        assert_eq!(crate::fold::is_mail(&old), crate::fold::is_mail(&new));
    }
    assert!(plain > 100 && other > 300, "the generator makes both kinds of edit: {plain} plain, {other} not");
}
