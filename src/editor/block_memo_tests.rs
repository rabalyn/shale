//! What the editor keeps per block of the note's table (EDIT-280, EDIT-281, EDIT-282): the values put together from the blocks are those the
//! parsers find in the whole note, after any edit, and a key reads again the blocks it changed, however long the note is.

use super::block_memo::Derived;
use crate::markdown::{self, HeadingState};
use crate::note_blocks::{Metrics, NoteBlocks};

/// xorshift: the same pieces and edits everywhere.
struct Rng(u64);

impl Rng {
    fn next(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// Pieces that open and close things across lines: front matter, fences, formulas, comments, footnotes, links, headings, tables.
const PIECES: &[&str] = &[
    "word ",
    "text with [[Alpha]] and [[Missing|alias]]\n",
    "![[picture.png]]\n",
    "see https://example.org/x and [w](https://b.org/y)\n",
    "![i](https://c.org/p.png)\n",
    "note[^a] and [^b]\n",
    "[^a]: defined here\n",
    "[^b]: defined\n  continued\n",
    "# Heading\n",
    "## Sub heading\n",
    "### Third\n",
    "\n",
    "\n\n",
    "```\n",
    "```rust\n",
    "[[In code]] [^c]: code\n",
    "$$\n",
    "x^2\n",
    "%%\n",
    "<!--\n",
    "-->\n",
    "---\n",
    "| a | b |\n|---|---|\n| 1 | 2 |\n",
    "> [!note]\n> quote [[Beta]]\n",
    "- [ ] task #tag\n",
    "> [!carousel] Pictures\n> ![[a.png]]\n> ![[b.png]]\n",
    "> [!carousel]\n> ![[c.png|300]]\n\n",
    "```mermaid\ngraph TD\nA-->B\n```\n",
    "> ```mermaid\n> graph LR\n> ```\n",
    "```shale-query\ntag: x\n```\n",
    "![[tasks.base]]\n",
    "---\n| x | y |\n|:-:|--:|\n",
    "<!-- shale-table -->\n| h |\n|---|\n| c |\n",
    "> quote\n> > deeper\n",
    "ä😀 ",
    "\n",
];

fn random_note(rng: &mut Rng, pieces: usize) -> String {
    (0..pieces).map(|_| PIECES[rng.next(PIECES.len())]).collect()
}

/// A random edit of `text`: a few chars replaced, inserted or removed at a char boundary.
fn random_edit(rng: &mut Rng, text: &str) -> String {
    let at = (0..=rng.next(text.len() + 1)).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(0);
    let end = (at..=(at + rng.next(40)).min(text.len())).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(at);
    let mut out = String::from(&text[..at]);
    if rng.next(4) > 0 {
        out.push_str(PIECES[rng.next(PIECES.len())]);
    }
    out.push_str(&text[end..]);
    out
}

/// What `derived` says of the whole note, and what the parsers say of the text.
fn check(derived: &mut Derived, blocks: &NoteBlocks, text: &str, label: &str) {
    let sum = derived.summary(blocks, text);
    assert_eq!(*sum.defined, markdown::find_footnotes(text).defined(), "footnotes {label}");
    assert_eq!(*sum.tables, crate::table::find_tables(text), "tables {label}");
    assert_eq!(*sum.queries, crate::query_block::find(text), "query blocks {label}");
    assert_eq!(*sum.diagrams, crate::mermaid::blocks::find(text), "diagrams {label}");
    assert_eq!(sum.quote, super::quote_ui::deepest(text), "quote levels {label}");
    let all = derived.links(blocks, text, 0..text.len(), 7, &|t| t.len() % 2 == 0);
    let want: Vec<_> = markdown::find_links(text).into_iter().map(|l| (l.clone(), l.target.len() % 2 == 0)).collect();
    if all != want {
        let short = |v: &[(markdown::LinkSpan, bool)]| v.iter().map(|(l, ok)| (l.range.clone(), l.target.clone(), *ok)).collect::<Vec<_>>();
        let mut starts = Vec::new();
        blocks.each_block(|h| starts.push(h.byte..h.byte + h.bytes));
        let only = |a: &[(markdown::LinkSpan, bool)], b: &[(markdown::LinkSpan, bool)]| short(a).into_iter().filter(|x| !short(b).contains(x)).collect::<Vec<_>>();
        panic!("links {label}: only by blocks {:?}, only by the whole note {:?}, blocks {starts:?}", only(&all, &want), only(&want, &all));
    }
    assert_eq!(derived.web_links(blocks, text, 0..text.len()), crate::lists::find_web_links(text), "web links {label}");
    assert_eq!(*sum.carousels, crate::carousel::scan(text), "carousels {label}");
    let mut found = [false; 7];
    markdown::find_headings(text).into_iter().for_each(|(_, level, _)| found[level] = true);
    assert_eq!(sum.levels, found, "heading levels {label}");
    let mut starts = Vec::new();
    blocks.each_block(|h| starts.push((h.index, h.byte)));
    for (index, byte) in starts {
        let want = HeadingState::after(markdown::find_headings(&text[..byte]).into_iter().map(|(_, level, _)| level));
        assert_eq!(derived.heading_state(blocks, text, index), want, "heading state before block {index} {label}");
    }
}

// spec: EDIT-281, EDIT-284, EDIT-285, EDIT-290
#[test]
fn edit_281_the_values_put_together_from_the_blocks_are_those_of_the_whole_note_after_random_edits() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for round in 0..120 {
        let pieces = 10 + rng.next(60);
        let mut text = random_note(&mut rng, pieces);
        let mut blocks = NoteBlocks::new(&text, 60, Metrics::default());
        let mut derived = Derived::default();
        check(&mut derived, &blocks, &text, &format!("round {round} start {text:?}"));
        for step in 0..12 {
            let new = random_edit(&mut rng, &text);
            blocks.edit(&text, &new);
            text = new;
            check(&mut derived, &blocks, &text, &format!("round {round} step {step} {text:?}"));
        }
    }
}

/// A note of `lines` lines: paragraphs of four lines, a heading every forty, a link, a web link and a footnote in each line.
fn long_note(lines: usize) -> String {
    let mut s = String::new();
    for i in 0..lines {
        if i % 40 == 0 {
            s.push_str(&format!("# Heading {i}\n\n"));
        }
        s.push_str(&format!("Line {i} with [[Note {}]] and https://example.org/{i} and a note[^{i}]\n", i % 7));
        if i % 4 == 3 {
            s.push('\n');
        }
    }
    s.push_str("\n[^0]: defined\n");
    s
}

/// The values made (links, web links, the facts of blocks) by one key in the middle of a note of `lines` lines, and by asking again.
fn work_of_a_key(lines: usize) -> ([usize; 3], [usize; 3], [usize; 3]) {
    let text = long_note(lines);
    let mut blocks = NoteBlocks::new(&text, 2000, Metrics::default());
    let mut derived = Derived::default();
    let ask = |d: &mut Derived, b: &NoteBlocks, t: &str| {
        let at = b.at_byte(t.len() / 2);
        d.summary(b, t);
        d.links(b, t, at.byte..at.byte + at.bytes, 1, &|_| true);
        d.web_links(b, t, at.byte..at.byte + at.bytes);
        d.heading_state(b, t, at.index);
    };
    ask(&mut derived, &blocks, &text);
    let opened = derived.made();
    ask(&mut derived, &blocks, &text);
    let again = derived.made();
    let at = text.len() / 2;
    let at = (0..=at).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(0);
    let mut typed = text.clone();
    typed.insert(at, 'x');
    blocks.edit(&text, &typed);
    ask(&mut derived, &blocks, &typed);
    let key = derived.made();
    let sub = |a: [usize; 3], b: [usize; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    (sub(again, opened), sub(key, again), opened)
}

// spec: EDIT-281, EDIT-282
#[test]
fn edit_281_a_key_reads_again_the_blocks_it_changed_in_a_note_of_a_thousand_lines_and_of_a_hundred_thousand_and_asking_again_reads_nothing() {
    let (idle_small, key_small, _) = work_of_a_key(1_000);
    let (idle_big, key_big, opened_big) = work_of_a_key(100_000);
    assert_eq!(idle_small, [0; 3], "asking again for the same note reads nothing");
    assert_eq!(idle_big, [0; 3]);
    assert_eq!(key_small, key_big, "a key reads the same blocks in a short note and in a very long one");
    assert!(key_big.iter().all(|n| *n <= 2), "a key reads at most the block it is in and its neighbour: {key_big:?}");
    assert!(opened_big[2] > 100, "the footnotes are read once per block when the note opens: {opened_big:?}");
}

// spec: EDIT-290
#[test]
fn edit_290_chars_bytes_and_line_ranges_from_the_block_table_are_those_of_the_whole_text() {
    let mut rng = Rng(0x7f4a_7c15_9e37_79b9);
    let text = random_note(&mut rng, 900);
    let mut ed = super::NoteEditor::new(eframe::egui::Id::unique("chars-at"));
    ed.win.follow_text(std::path::Path::new("A.md"), &text);
    assert!(ed.win.blocks().block_count() > 3, "the note has several blocks");
    let chars = text.chars().count();
    for ch in (0..=chars + 3).step_by(7) {
        assert_eq!(ed.byte_of_char(&text, ch), markdown::char_to_byte(&text, ch), "char {ch}");
    }
    let lines = text.matches('\n').count() + 1;
    for start in (0..=lines + 2).step_by(3) {
        for len in [0, 1, 4, 30] {
            let r = start..start + len;
            assert_eq!(ed.bytes_of_lines(&text, &r), crate::table::byte_range(&text, &r), "lines {r:?}");
        }
    }
}

// spec: EDIT-284
#[test]
fn edit_284_the_line_of_a_byte_from_the_block_table_is_the_line_of_the_whole_text() {
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    let text = random_note(&mut rng, 900);
    let mut ed = super::NoteEditor::new(eframe::egui::Id::unique("line-at"));
    ed.win.follow_text(std::path::Path::new("A.md"), &text);
    assert!(ed.win.blocks().block_count() > 3, "the note has several blocks");
    for byte in (0..=text.len() + 3).filter(|b| text.is_char_boundary((*b).min(text.len()))) {
        assert_eq!(ed.line_at(&text, byte), markdown::line_index::line_of(&text, byte), "byte {byte}");
    }
}
