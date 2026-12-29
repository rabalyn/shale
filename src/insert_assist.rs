//! The two lists that insert a block while typing (EDIT-169, EDIT-170, #785), parts of
//! [`crate::link_assist::LinkAssist`] like the tag list: the callout types after `[!` in a quote, and the
//! `!` menu of insert actions at the start of a line. Both are [`crate::tag_assist::Source`]s.

use crate::callout::custom;
use crate::markdown;
use crate::tag_assist::{front_matter_line, Candidate, Source};
use crate::theme;
use eframe::egui;

/// How many entries a list shows at most.
const MAX_ITEMS: usize = 14;

/// The words of each built-in type: the name first, then its aliases (EDIT-158).
const BUILT_IN: &[&[&str]] = &[
    &["note"],
    &["abstract", "summary", "tldr"],
    &["info"],
    &["todo"],
    &["tip", "hint", "important"],
    &["success", "check", "done"],
    &["question", "help", "faq"],
    &["warning", "caution", "attention"],
    &["failure", "fail", "missing"],
    &["danger", "error"],
    &["bug"],
    &["example"],
    &["quote", "cite"],
    &["carousel"],
];

/// Is the byte `at` of `text` (the start of a line is fine) in a place that takes no list: the front matter,
/// a fenced code block or a block of display math?
fn in_literal_place(text: &str, at: usize) -> bool {
    let line_start = text[..at].rfind('\n').map_or(0, |p| p + 1);
    if front_matter_line(text, line_start) {
        return true;
    }
    if markdown::fenced_code_lines(&text[..at]).last().copied().unwrap_or(false) {
        return true;
    }
    // a `$$` line opens a block of display math, the next one closes it
    text[..line_start].lines().filter(|l| l.trim() == "$$").count() % 2 == 1
}

/// The callout type being typed at byte `cursor`: (byte where the word starts, the word so far), for a line that is
/// a quote (`>`, also nested, blanks allowed between the marks) whose text starts with `[!` (EDIT-169). `None`
/// anywhere else, in the front matter and in code, and when the word holds more than letters, digits, `-` and `_`.
pub fn callout_query(text: &str, cursor: usize) -> Option<(usize, String)> {
    let before = text.get(..cursor)?;
    let line_start = before.rfind('\n').map_or(0, |p| p + 1);
    let line = &before[line_start..];
    let mut rest = line.trim_start();
    let mut marks = 0;
    while let Some(r) = rest.strip_prefix('>') {
        marks += 1;
        rest = r.trim_start();
    }
    let word = rest.strip_prefix("[!").filter(|_| marks > 0)?;
    if !word.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_')) || word.chars().count() > 40 {
        return None;
    }
    if in_literal_place(text, line_start) {
        return None;
    }
    Some((cursor - word.len(), word.to_string()))
}

/// The length of what a line starts with before its text: blanks, quote marks (`> `, also nested), list markers (`- `,
/// `* `, `+ `, `1. `, `1) `) and the box of a task (`[ ] `, `[x] ` after a list marker). A mark counts only with a blank after it.
fn marks_len(line: &str) -> usize {
    let blank = |c: char| matches!(c, ' ' | '\t');
    let mut at = 0;
    loop {
        let rest = &line[at..];
        let blanks = rest.len() - rest.trim_start_matches(blank).len();
        let after = &rest[blanks..];
        let mut chars = after.chars();
        let list = match chars.next() {
            Some('>') => false,
            Some('-' | '*' | '+') => true,
            Some(c) if c.is_ascii_digit() => {
                let digits = after.len() - after.trim_start_matches(|c: char| c.is_ascii_digit()).len();
                if !matches!(after[digits..].chars().next(), Some('.' | ')')) || !after[digits + 1..].starts_with(blank) {
                    return at + blanks;
                }
                at += blanks + digits + 1;
                at += list_box(&line[at..], blank);
                continue;
            }
            _ => return at + blanks,
        };
        if !after[1..].starts_with(blank) {
            return at + blanks;
        }
        at += blanks + 1;
        if list {
            at += list_box(&line[at..], blank);
        }
    }
}

/// The length of the box of a task (blanks, `[`, one character, `]`) at the start of `rest`, or 0.
fn list_box(rest: &str, blank: impl Fn(char) -> bool) -> usize {
    let blanks = rest.len() - rest.trim_start_matches(&blank).len();
    let mut chars = rest[blanks..].char_indices();
    match (chars.next(), chars.next(), chars.next(), chars.next()) {
        (Some((_, '[')), Some((_, _)), Some((_, ']')), Some((_, c))) if blank(c) => blanks + rest[blanks..].chars().take(3).map(char::len_utf8).sum::<usize>(),
        _ => 0,
    }
}

/// The `!` being typed at byte `cursor`: (byte of the `!`, the letters after it), when nothing but blank space, quote
/// marks and list markers (also the box of a task) come before the `!` on its line (EDIT-170). `Done!`, `a!`, `wow!!`,
/// `see !` and the `!` of `![[` or `![x](y)` are no query, and nor is a `!` in the front matter, a code block or display math.
pub fn bang_query(text: &str, cursor: usize) -> Option<(usize, String)> {
    let before = text.get(..cursor)?;
    let line_start = before.rfind('\n').map_or(0, |p| p + 1);
    let line = &before[line_start..];
    let word = line[marks_len(line)..].strip_prefix('!')?;
    if !word.chars().all(char::is_alphanumeric) || word.chars().count() > 20 {
        return None;
    }
    if in_literal_place(text, line_start) {
        return None;
    }
    Some((cursor - word.len() - 1, word.to_string()))
}

/// The best score of `query` over `words`, with the word that gave it (the first on a tie).
fn best<'a>(query: &str, words: impl IntoIterator<Item = &'a str>) -> Option<(i32, &'a str)> {
    words.into_iter().filter_map(|w| markdown::fuzzy_score(query, w).map(|s| (s, w))).fold(None, |b: Option<(i32, &str)>, x| if b.is_none_or(|b| x.0 > b.0) { Some(x) } else { b })
}

/// The callout types after `[!` in a quote (EDIT-169): the built-in ones with their aliases, the carousel and the
/// vault's custom types. Picking writes the word and the `]`.
pub(crate) struct CalloutTypes;

impl Source for CalloutTypes {
    fn area(&self) -> &'static str {
        "callout-types"
    }

    fn query(&self, text: &str, cursor: usize) -> Option<(usize, String)> {
        callout_query(text, cursor)
    }

    fn load(&self) -> Vec<Candidate> {
        // `insert` holds the words, the name first, joined by a space: `rank` picks the one to write
        let built_in = BUILT_IN.iter().map(|w| Candidate { insert: w.join(" "), label: w[0].to_string(), detail: w[1..].join(", "), back: 0 });
        let own =
            custom::all().into_iter().map(|r| Candidate { insert: r.words.join(" "), label: r.words[0].clone(), detail: if r.words.len() > 1 { format!("{} (custom)", r.words[1..].join(", ")) } else { "custom".to_string() }, back: 0 });
        // the attendee list with the vault's words, the one Shale writes first (EDIT-472)
        let words = crate::callout::attendees::words();
        let attendees = Candidate { insert: words.join(" "), label: words[0].clone(), detail: words[1..].iter().cloned().chain(["attendee list".to_string()]).collect::<Vec<_>>().join(", "), back: 0 };
        built_in.chain([attendees]).chain(own).collect()
    }

    fn rank(&self, query: &str, all: &[Candidate]) -> Vec<Candidate> {
        let mut hits: Vec<(i32, usize, Candidate)> = all
            .iter()
            .enumerate()
            .filter_map(|(i, c)| {
                let (score, word) = best(query, c.insert.split(' '))?;
                // a name the query is in full is offered still: `[!info` + Enter writes `]`
                Some((score, i, Candidate { insert: format!("{word}]"), ..c.clone() }))
            })
            .collect();
        hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        hits.into_iter().take(MAX_ITEMS).map(|h| h.2).collect()
    }

    fn colour(&self) -> egui::Color32 {
        theme::palette().text
    }
}

/// What the `!` menu offers: the label, what is said beside it, the text that replaces the `!…`, how many characters
/// the cursor goes back from its end, and the words the query is matched against besides the label.
const ACTIONS: &[(&str, &str, &str, usize, &str)] = &[
    ("Image carousel", "a carousel callout with a picture", "> [!carousel]\n> ![[]]", 2, "carousel images pictures gallery slides"),
    ("Callout", "pick a type", "> [!", 0, "callout admonition note info warning tip quote"),
    ("Embed a file", "![[file]], opens the file picker", "[!", 0, "embed file picture image pdf media"),
    ("Attendee list", "who is present", "> [!attendees]\n> - [ ] ", 0, "attendees presence attendance"),
    (GROUP_ACTION, "a link to a group, or its people", "", 0, "contact group team people"),
];

/// The entry of the `!` menu that writes nothing but asks for a contact group (EDIT-484).
pub(crate) const GROUP_ACTION: &str = "Contact group…";

/// The `!` menu of insert actions (EDIT-170).
pub(crate) struct Bang;

impl Source for Bang {
    fn area(&self) -> &'static str {
        "bang-menu"
    }

    fn query(&self, text: &str, cursor: usize) -> Option<(usize, String)> {
        bang_query(text, cursor)
    }

    fn load(&self) -> Vec<Candidate> {
        let head = format!("[!{}]", crate::callout::attendees::write_word());
        ACTIONS.iter().map(|(label, detail, insert, back, _)| Candidate { insert: insert.replacen("[!attendees]", &head, 1), label: (*label).to_string(), detail: (*detail).to_string(), back: *back }).collect()
    }

    fn rank(&self, query: &str, all: &[Candidate]) -> Vec<Candidate> {
        let mut hits: Vec<(i32, usize, &Candidate)> = all
            .iter()
            .enumerate()
            .filter_map(|(i, c)| {
                let words = ACTIONS.get(i).map_or("", |a| a.4);
                let score = best(query, c.label.split(' ').chain(words.split(' '))).map(|b| b.0)?;
                Some((score, i, c))
            })
            .collect();
        hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        hits.into_iter().map(|h| h.2.clone()).collect()
    }

    fn colour(&self) -> egui::Color32 {
        theme::palette().text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bang(text: &str) -> Option<(usize, String)> {
        bang_query(text, text.len())
    }

    fn callout(text: &str) -> Option<(usize, String)> {
        callout_query(text, text.len())
    }

    // spec: EDIT-170
    #[test]
    fn edit_170_only_blank_space_may_come_before_the_bang() {
        assert_eq!(bang("!"), Some((0, String::new())));
        assert_eq!(bang("!car"), Some((0, "car".into())));
        assert_eq!(bang("a\n  !ca"), Some((4, "ca".into())));
        assert_eq!(bang("a\n\t!"), Some((3, String::new())));
        for no in ["Done!", "a!", "wow!!", "!!", "(a)!", "see !", "-!", ">!", "1!", "- a !", "> a !", "1.!", "- [ ]!", "![", "![[", "!a b", "!a.", "!é!"] {
            assert_eq!(bang(no), None, "{no:?}");
        }
        // after a list marker, a task box and quote marks, which are text of their own line
        assert_eq!(bang("- !"), Some((2, String::new())));
        assert_eq!(bang("* !c"), Some((2, "c".into())));
        assert_eq!(bang("  + !"), Some((4, String::new())));
        assert_eq!(bang("1. !"), Some((3, String::new())));
        assert_eq!(bang("12) !ca"), Some((4, "ca".into())));
        assert_eq!(bang("- [ ] !"), Some((6, String::new())));
        assert_eq!(bang("- [x] !"), Some((6, String::new())));
        assert_eq!(bang("- [-] !"), Some((6, String::new())));
        assert_eq!(bang("> !"), Some((2, String::new())));
        assert_eq!(bang("> > !"), Some((4, String::new())));
        assert_eq!(bang(">  > !"), Some((5, String::new())));
        assert_eq!(bang("> - !"), Some((4, String::new())));
        assert_eq!(bang("- > !"), Some((4, String::new())));
        assert_eq!(bang("> - [ ] !"), Some((8, String::new())));
        assert_eq!(bang("a\n\t- !"), Some((5, String::new())));
        assert_eq!(bang_query("!car more", 4), Some((0, "car".into())), "the cursor decides");
    }

    // spec: EDIT-170
    #[test]
    fn edit_170_no_query_in_code_math_and_front_matter() {
        assert_eq!(bang("```\n!"), None);
        assert_eq!(bang("~~~\ncode\n!"), None);
        assert_eq!(bang("```\nx\n```\n!"), Some((10, String::new())));
        assert_eq!(bang("---\ntitle: a\n!"), None);
        assert_eq!(bang("---\ntitle: a\n---\n!"), Some((17, String::new())));
        assert_eq!(bang("$$\nx\n!"), None);
        assert_eq!(bang("$$\nx\n$$\n!"), Some((8, String::new())));
    }

    // spec: EDIT-169
    #[test]
    fn edit_169_a_bracket_and_a_bang_after_the_quote_marks_are_a_callout_query() {
        assert_eq!(callout("> [!"), Some((4, String::new())));
        assert_eq!(callout("> [!inf"), Some((4, "inf".into())));
        assert_eq!(callout(">> [!x"), Some((5, "x".into())));
        assert_eq!(callout("> > [!x-y_1"), Some((6, "x-y_1".into())));
        assert_eq!(callout("  >[!x"), Some((5, "x".into())));
        for no in ["[!", "text [!", "> text [!", "> [!a]", "> [!a b", "> [!a.png", "> ![", "```\n> [!", "---\na: b\n> [!"] {
            assert_eq!(callout(no), None, "{no:?}");
        }
    }

    // spec: EDIT-169
    #[test]
    fn edit_169_the_types_are_ranked_by_what_is_typed_and_the_word_typed_is_written() {
        let all = CalloutTypes.load();
        let first = |q: &str| CalloutTypes.rank(q, &all).into_iter().map(|c| c.insert).next();
        assert_eq!(CalloutTypes.rank("", &all).len(), BUILT_IN.len(), "everything without a query");
        assert_eq!(first("car").as_deref(), Some("carousel]"));
        assert_eq!(first("tld").as_deref(), Some("tldr]"));
        assert_eq!(first("INF").as_deref(), Some("info]"));
        assert!(CalloutTypes.rank("zzzz", &all).is_empty());
    }
}
