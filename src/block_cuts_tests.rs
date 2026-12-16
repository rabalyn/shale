//! Tests of the cut rule of the blocks (EDIT-230): it cuts where the scan that looks ahead (what `format::cuts` was before
//! the rule was moved here) cuts, never inside what is carried over, and can be resumed at any of its cuts. The generator of
//! random Markdown at the top is the one the tests of the block table use too (`note_blocks_tests`).

use crate::block_cuts::{CutScan, Lookahead, State};
use crate::markdown::{self, FenceMark};
use std::ops::Range;

/// A small seeded generator (xorshift64*): the same notes and edits on every machine.
pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub(crate) fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// A number below `n` (`n` > 0).
    pub(crate) fn below(&mut self, n: usize) -> usize {
        (self.next() >> 11) as usize % n
    }

    /// True in `percent` of the calls.
    pub(crate) fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    pub(crate) fn pick<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.below(of.len())]
    }
}

const WORDS: &[&str] = &["alpha", "Größe", "naïve", "日本語", "😀", "emoji 🎉🎉", "text", "[[Link]]", "`code`", "**bold**", "#tag", "x", "Überschrift", "%", "$5", "<b>"];

fn words(r: &mut Rng) -> String {
    (0..1 + r.below(8)).map(|_| *r.pick(WORDS)).collect::<Vec<_>>().join(" ")
}

fn lines(r: &mut Rng, n: usize) -> String {
    (0..n).map(|_| words(r)).collect::<Vec<_>>().join("\n")
}

/// One piece of a note: lines with no blank line between them (but a code block, a formula, a comment or a wrapper holds blank lines).
/// `strays`: also pieces that open something and never close it.
fn piece(r: &mut Rng, strays: bool) -> String {
    let mark = *r.pick(&["`", "~"]);
    let fence = mark.repeat(3 + r.below(3));
    let n = r.below(if strays { 17 } else { 14 });
    match n {
        0 => format!("{} {}", "#".repeat(1 + r.below(4)), words(r)),
        1 | 2 => {
            let n = 1 + r.below(4);
            lines(r, n)
        }
        3 => format!("- {}\n- [ ] {}\n  - {}", words(r), words(r), words(r)),
        4 => format!("> {}\n> {}", words(r), words(r)),
        5 => format!("{fence}rust\nfn main() {{\n\n    let x = 1;\n\n}}\n{fence}"),
        6 => "| a | b |\n|---|---|\n| 1 | 2 |\n| ä | 😀 |".to_string(),
        7 => format!("$$\n{}\n\n{}\n$$", words(r), words(r)),
        8 => format!("%%\n{}\n\n{}\n%%", words(r), words(r)),
        9 => format!("<!--\n{}\n\n{}\n-->", words(r), words(r)),
        10 => format!("<div align=\"center\">\n\n{}\n\n</div>", words(r)),
        11 => "---".to_string(),
        12 => format!("inline $x^2$ and $$y$$ and %%c%% {}", words(r)),
        13 => format!("````\n{fence}\n````"),
        14 => format!("{}\n$$\n{}", words(r), words(r)),
        15 => format!("{} %% {}", words(r), words(r)),
        _ => format!("<div align=\"left\">\n{}", words(r)),
    }
}

/// A note of `pieces` pieces of Markdown with a front matter now and then, blank lines between the pieces, a trailing newline or none
/// and Windows line ends now and then. `strays` lets a piece open something it never closes.
pub(crate) fn random_note(r: &mut Rng, pieces: usize, strays: bool) -> String {
    let mut text = String::new();
    if r.chance(30) {
        let extra = match r.below(40) {
            0 => "\nexcalidraw-plugin: parsed",
            1 if strays => "\ncode: |\n  ```\n  x",
            _ => "",
        };
        text.push_str(&format!("---\ntitle: T\ntags: [a, b]{extra}\n---\n"));
        if r.chance(80) {
            text.push('\n');
        }
    }
    for i in 0..pieces {
        if i > 0 {
            text.push_str(if r.chance(15) { "\n\n\n" } else { "\n\n" });
        }
        text.push_str(&piece(r, strays));
    }
    if r.chance(60) {
        text.push('\n');
    }
    if r.chance(10) {
        text = text.replace('\n', "\r\n");
    }
    text
}

/// The pieces of the generated texts of the comment tests (#1461): the marks of comments and of what stands in their way, in any order,
/// with blank lines, fences, backticks, formulas, wrappers, Shale's own markers, words and multi-byte text.
const SOUP: &[&str] = &[
    "%%",
    "<!--",
    "-->",
    "<!-- shale: x -->",
    "\n```\n",
    "`",
    "\n\n",
    "$$",
    "\n<div align=\"center\">\n",
    "\n</div>\n",
    "word",
    "Größe",
    "日本語",
    "😀",
    "\n",
    "  ",
    "- ",
    "> ",
    "%% a %%",
    "<!-- c -->",
    "``",
    "<!-- shale: mine -->",
    "<!-- shale-table cols=1 -->",
    "<!-- shale is slow -->",
];

/// A text of `tokens` pieces of [`SOUP`], each followed by a space now and then. `percent`: false leaves out every piece with a `%%` in it.
pub(crate) fn soup(r: &mut Rng, tokens: usize, percent: bool) -> String {
    let pool: Vec<&str> = SOUP.iter().copied().filter(|t| percent || !t.contains("%%")).collect();
    let mut out = String::new();
    for _ in 0..tokens {
        out.push_str(r.pick(&pool));
        if r.chance(50) {
            out.push(' ');
        }
    }
    out
}

/// The notes of the tests that no comment mark pairs across the notes of an export (#1461, EDIT-316): the same in every export that takes comments out. `E` holds a `%%` with no
/// partner; the first host embeds it and has comments of its own below; the second host has an embed inside a comment, and `E2` has a comment of its own.
pub(crate) mod cross_note {
    pub const E: &str = "embedword 50 %% x\n";
    pub const E2: &str = "%%x%% embedtwo\n";
    pub const HOST_ONE: &str = "hostfirst\n\n![[E]]\n\n%%SECRET%%\n\n%%moreprivate%%\n";
    pub const HOST_TWO: &str = "%%\n![[E2]]\nSECRET\n%%\n\nhostsecond\n";

    /// What each export's output (`first`: of the first host, `second`: of the second; each says whether a word is in it) must and must not hold.
    pub fn check(what: &str, first: &dyn Fn(&str) -> bool, second: &dyn Fn(&str) -> bool) {
        assert!(first("hostfirst") && first("embedword"), "{what}: the words of the host and of the embedded note are in the first output");
        assert!(!first("SECRET") && !first("moreprivate"), "{what}: the comments of the host are out of the first output");
        assert!(second("hostsecond"), "{what}: the words of the second host are in the second output");
        assert!(!second("SECRET") && !second("embedtwo"), "{what}: the comment that holds an embed is out of the second output, and so is the embed");
    }
}

const FRAGMENTS: &[&str] = &["\n", "\n\n", "`", "```", "~~~", "$$", "$$\n", "%%", "<!--", "-->", "</div>", "<div align=\"left\">\n", "- ", "| a |", "---\n", "x", "ä", "😀", " ", "\n---\n", "\r\n", "[[a", "]]"];

fn on_boundary(text: &str, mut at: usize) -> usize {
    while !text.is_char_boundary(at) {
        at += 1;
    }
    at
}

/// The text after one random edit and what it did: `at`, the bytes replaced there and the bytes put there. An insertion of a fragment or a
/// piece, a deletion, or a replacement, anywhere (start and end too).
pub(crate) fn random_edit(r: &mut Rng, text: &str) -> (String, usize, usize, usize) {
    let at = on_boundary(text, r.below(text.len() + 1));
    let width = if r.chance(70) { r.below(6) } else { r.below(300) };
    let to = on_boundary(text, (at + width).min(text.len()));
    let put = match r.below(5) {
        0 => String::new(),
        1 => piece(r, true),
        2 => format!("\n\n{}\n\n", piece(r, true)),
        _ => (*r.pick(FRAGMENTS)).to_string(),
    };
    (format!("{}{}{}", &text[..at], put, &text[to..]), at, to - at, put.len())
}

/// The cuts of `text` by the rule (what the block table and `format::cuts` read), bytes.
pub(crate) fn rule_cuts(text: &str, min: usize) -> Vec<usize> {
    let mut cuts = vec![0];
    let (mut scan, mut offset, mut ahead) = (CutScan::new(min, text.len()), 0, Lookahead::new(text));
    for line in text.split('\n') {
        if scan.step(offset, line, false, &mut ahead) {
            cuts.push(offset);
        }
        offset += line.len() + 1;
    }
    cuts
}

/// The cuts as `format::cuts` made them before the rule was moved here: the ranges of formulas, wrappers and comments of the whole
/// text are found first (looking ahead), then the lines are read. Without links.
fn looking_ahead_cuts(text: &str, min: usize) -> Vec<usize> {
    let mut cuts = vec![0];
    let mut inside: Vec<Range<usize>> = Vec::new();
    if text.contains("$$") {
        inside.extend(markdown::find_math(text).into_iter().filter(|m| m.lines.len() > 1).map(|m| m.range));
    }
    if text.contains("<div") {
        let lines = markdown::lines_with_offsets(text);
        inside.extend(markdown::align_blocks(text).into_iter().map(|w| lines[w.open].0..lines[w.close].0 + lines[w.close].1.len()));
    }
    inside.extend(markdown::comments::find(text).into_iter().filter(|r| text[r.clone()].contains('\n')));
    inside.sort_by_key(|r| r.start);
    let (mut next, mut reach) = (0, 0);
    let (mut in_front, mut after_blank) = (false, false);
    let mut in_code: Option<FenceMark> = None;
    let (mut offset, mut last) = (0, 0);
    for (li, line) in text.split('\n').enumerate() {
        let plain = line.strip_suffix('\r').unwrap_or(line);
        while next < inside.len() && inside[next].start < offset {
            reach = reach.max(inside[next].end);
            next += 1;
        }
        if li > 0 && after_blank && !in_front && in_code.is_none() && offset < text.len() && offset - last >= min && plain.trim() != "---" && reach <= offset {
            cuts.push(offset);
            last = offset;
        }
        let opens = FenceMark::open(plain);
        let fence = in_code.map_or(opens.is_some(), |mark| mark.closes(plain));
        if li == 0 && plain.trim() == "---" {
            in_front = true;
        } else if in_front {
            if fence {
                return vec![0];
            }
            in_front = plain.trim() != "---";
        } else if fence {
            in_code = if in_code.is_some() { None } else { opens };
        }
        after_blank = plain.trim().is_empty();
        offset += line.len() + 1;
    }
    cuts
}

// spec: EDIT-230
#[test]
fn edit_230_the_rule_cuts_where_the_scan_that_looks_ahead_cut_for_every_text_that_closes_what_it_opens() {
    let mut r = Rng::new(230);
    let mut with_cuts = 0;
    for _ in 0..400 {
        let n = r.below(30);
        let text = random_note(&mut r, n, false);
        for min in [0, 1, 40, 300, 2_000] {
            let (rule, ahead) = (rule_cuts(&text, min), looking_ahead_cuts(&text, min));
            assert_eq!(rule, ahead, "min {min}, text {text:?}");
            with_cuts += usize::from(rule.len() > 3);
        }
    }
    assert!(with_cuts > 300, "the generated notes are cut into several blocks: {with_cuts}");
}

// spec: EDIT-230
#[test]
fn edit_230_the_rule_cuts_where_the_scan_that_looks_ahead_cut_for_every_text_even_when_something_is_never_closed() {
    let mut r = Rng::new(231);
    let mut text = random_note(&mut r, 20, true);
    let mut texts_with_cuts = 0;
    for round in 0..1_500 {
        for min in [0, 40] {
            let mine = rule_cuts(&text, min);
            assert_eq!(mine, looking_ahead_cuts(&text, min), "round {round}, min {min}, {text:?}");
            texts_with_cuts += usize::from(mine.len() > 2);
        }
        text = if round % 20 == 19 { random_note(&mut r, 20, true) } else { random_edit(&mut r, &text).0 };
    }
    assert!(texts_with_cuts > 1_000, "{texts_with_cuts}");
}

// spec: EDIT-230
#[test]
fn edit_230_nothing_that_is_carried_over_is_cut_and_a_closer_cuts_again() {
    let cut_lines = |text: &str| rule_cuts(text, 0).iter().skip(1).map(|c| text[..*c].matches('\n').count()).collect::<Vec<_>>();
    // front matter, a fence, a formula, a comment and a wrapper: no cut in them, a cut after them
    assert_eq!(cut_lines("---\na: 1\n\nb: 2\n---\n\nx"), [6]);
    assert_eq!(cut_lines("a\n\n```\nb\n\nc\n```\n\nd"), [2, 8]);
    assert_eq!(cut_lines("a\n\n$$\nb\n\nc\n$$\n\nd"), [2, 8]);
    assert_eq!(cut_lines("a\n\n%%\nb\n\nc\n%%\n\nd"), [2, 8]);
    assert_eq!(cut_lines("a\n\n<!--\nb\n\nc\n-->\n\nd"), [2, 8]);
    assert_eq!(cut_lines("a\n\n<div align=\"center\">\n\nb\n\n</div>\n\nd"), [2, 8]);
    // never before a `---` line, and a line that is only blank is a place for a cut after it
    assert_eq!(cut_lines("a\n\n---\n\nb"), [4]);
    // an opener that is never closed is text: the note is cut as if it was not there, and its closer, typed later, joins what is between
    assert_eq!(cut_lines("a\n\n$$\nb\n\nc\n\nd"), [2, 5, 7]);
    assert_eq!(cut_lines("a\n\n$$\nb\n\nc\n$$\n\nd"), [2, 8]);
    assert_eq!(cut_lines("a\n\n%%\nb\n\nc"), [2, 5]);
    // and the scan of the comments goes on behind a comment that is never closed (#1461, EDIT-316): the later one is a comment, nothing is cut inside it
    assert_eq!(cut_lines("a\n\n%%\nb\n\nc\n\n<!--\nd\n\ne\n-->\n\nf"), [2, 5, 7, 13]);
    assert_eq!(cut_lines("a\n\n<div align=\"left\">\nb\n\n<div align=\"left\">\nc\n\n</div>\n\nd"), [2, 5, 10]);
    // the line after the opening `$$` cannot close it, and a `$$` with a label closes
    assert_eq!(cut_lines("a\n\n$$\n$$\n\nb"), [2, 5]);
    assert_eq!(cut_lines("a\n\n$$\nx\n$$ {#eq:one}\n\nb"), [2, 6]);
    // a note whose front matter has a fence is not cut at all, and an Excalidraw drawing's `%%` are no comments
    assert!(cut_lines("---\n```\n---\n\na\n\nb").is_empty());
    assert_eq!(cut_lines("---\nexcalidraw-plugin: parsed\n---\n\n%%\nx\n\ny\n%%\n\nz"), [4, 7, 10]);
    // Windows line ends are read as the others are
    assert_eq!(cut_lines("a\r\n\r\nb\r\n\r\nc"), [2, 4]);
    // the minimum length of a block, and no cut at the very end
    assert_eq!(rule_cuts("aa\n\nbb\n\ncc\n\n", 4), vec![0, 4, 8]);
    assert_eq!(rule_cuts("a\n\n", 0), vec![0]);
}

// spec: EDIT-230
#[test]
fn edit_230_a_scan_resumed_at_a_cut_makes_the_cuts_that_follow_it() {
    let mut r = Rng::new(232);
    for _ in 0..300 {
        let n = r.below(30);
        let strays = r.chance(30);
        let text = random_note(&mut r, n, strays);
        for min in [0, 40, 300] {
            let mut scan = CutScan::new(min, text.len());
            let mut ahead = Lookahead::new(&text);
            let mut seen: Vec<(usize, State)> = Vec::new();
            let mut offset = 0;
            for line in text.split('\n') {
                let state = scan.state();
                if scan.step(offset, line, false, &mut ahead) {
                    seen.push((offset, state));
                }
                offset += line.len() + 1;
            }
            let all: Vec<usize> = seen.iter().map(|s| s.0).collect();
            for (k, &(at, state)) in seen.iter().enumerate() {
                let mut again = CutScan::resume(min, text.len(), at, state);
                let mut ahead = Lookahead::new(&text);
                let (mut offset, mut more) = (at, Vec::new());
                for line in text[at..].split('\n') {
                    if again.step(offset, line, false, &mut ahead) {
                        more.push(offset);
                    }
                    offset += line.len() + 1;
                }
                assert_eq!(more, all[k + 1..], "resumed at {at}, min {min}, text {text:?}");
            }
        }
    }
}

// spec: EDIT-316
#[test]
fn edit_316_the_cuts_and_the_comments_agree_for_every_generated_text_and_a_comment_opener_without_a_closer_cuts_nothing_off() {
    let mut r = Rng::new(3161);
    let (mut with_cuts, mut never_closed) = (0, 0);
    for round in 0..600 {
        let n = 5 + r.below(55);
        let mut text = soup(&mut r, n, true);
        if r.chance(20) {
            text = text.replace('\n', "\r\n");
        }
        never_closed += usize::from(markdown::comments::unclosed(&text).is_some());
        for min in [0, 1, 40] {
            let (rule, ahead) = (rule_cuts(&text, min), looking_ahead_cuts(&text, min));
            assert_eq!(rule, ahead, "round {round}, min {min}, text {text:?}");
            with_cuts += usize::from(rule.len() > 2);
        }
    }
    assert!(with_cuts > 150 && never_closed > 100, "{with_cuts} texts with cuts, {never_closed} with an opener that is never closed");
    // a closer typed behind an opener turns it into a comment: nothing is cut inside, and what is behind it is cut again
    let cut_lines = |text: &str| rule_cuts(text, 0).iter().skip(1).map(|c| text[..*c].matches('\n').count()).collect::<Vec<_>>();
    assert_eq!(cut_lines("a\n\n<!-- one\n\nb\n\n<!-- two\n\nc\n\nd\n"), [2, 4, 6, 8, 10]);
    assert_eq!(cut_lines("a\n\n<!-- one\n\nb\n\n<!-- two\n\nc\n\nd -->\n\ne"), [2, 12]);
    // a `%%` that is the last one is text, and a comment behind it is a comment
    assert_eq!(cut_lines("a\n\n%%\nb\n\n<!--\nc\n\nd\n-->\n\ne"), [2, 5, 11]);
}

// spec: EDIT-316
#[test]
fn edit_316_many_openers_without_a_closer_make_the_look_ahead_read_the_text_once() {
    let groups = 500;
    let text = "a\n\n<!-- b\n\n".repeat(groups);
    let (mut scan, mut ahead, mut offset) = (CutScan::new(0, text.len()), Lookahead::new(&text), 0);
    let mut cuts = 0;
    for line in text.split('\n') {
        cuts += usize::from(scan.step(offset, line, false, &mut ahead));
        offset += line.len() + 1;
    }
    let lines = text.matches('\n').count() + 1;
    assert_eq!(cuts, 2 * groups - 1, "every opener is text: a cut before each `a` and each opener");
    assert!(ahead.reads <= lines, "the text is read once for {groups} openers: {} lines read of {lines}", ahead.reads);
    // twice as many openers, twice the lines
    let twice = "a\n\n<!-- b\n\n".repeat(2 * groups);
    let (mut scan, mut again, mut offset) = (CutScan::new(0, twice.len()), Lookahead::new(&twice), 0);
    for line in twice.split('\n') {
        scan.step(offset, line, false, &mut again);
        offset += line.len() + 1;
    }
    assert!(again.reads <= twice.matches('\n').count() + 1 && again.reads <= 2 * ahead.reads + 8, "{} against {}", again.reads, ahead.reads);
}
