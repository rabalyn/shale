//! How much of a note file stays private to its writer and would go along with the file's bytes (#1482, CHAT-525, MAIL-127): the comments
//! (`%%…%%`, `<!-- … -->`) and the person's own versions (OWN-020). Pure text, no UI.
//!
//! A note sent as a file goes out **as its bytes on disk**; nothing is taken out here (CHAT-524). This module counts, so that Shale can say it
//! before the file is sent, and lists the parts ([`parts`], MAIL-253) for the question before a note from disk is attached to a mail; the count is
//! made from the same scan as the parts. The words hold numbers and a line number and **never the text of the note**; only [`Part`] holds text, for
//! that one window.

use super::comments;
use crate::own::output;
use std::ops::Range;

/// What makes the count uncertain: the line (1-based, in the file) and what stands there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Doubt {
    pub line: usize,
    /// the lines of the front matter, so that the words name the number the editor shows (EDIT-334)
    pub front: usize,
    pub sign: Sign,
}

/// The mark that Shale cannot read clearly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    /// a `%%` with no clear partner
    Percent,
    /// a `<!--` that is not closed or holds another one
    Arrow,
    /// the marker of the person's own version, with no partner
    Version,
}

/// The comments and the own versions of a file's text, counted in the bytes that are sent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrivateCount {
    pub comments: usize,
    pub versions: usize,
    /// the first place where the count may be wrong
    pub doubt: Option<Doubt>,
}

/// What a scan of `text` found, before it is turned into a count or into parts: the one place that reads the comments and the versions (MAIL-253, #1491).
struct Scan {
    /// the versions, as (opening line, closing line), 0-based
    versions: Vec<(usize, usize)>,
    /// the comments, as byte ranges of [`Scan::scanned`]
    comments: Vec<Range<usize>>,
    /// `text` with the lines of the versions and the check line written as empty lines, when there are any (the line numbers stay those of the file)
    blanked: Option<String>,
    doubt: Option<Doubt>,
}

impl Scan {
    /// The text the comments are ranges of.
    fn scanned<'a>(&'a self, text: &'a str) -> &'a str {
        self.blanked.as_deref().unwrap_or(text)
    }
}

/// The lines of the own versions (and the check line) are written as empty lines before the comments are scanned, so a comment inside a version counts
/// as part of the version and the line numbers stay those of the file. A marker without a partner blanks nothing and is the doubt (its line).
fn scan(text: &str) -> Scan {
    let front = super::front_matter_lines(text);
    let mut out = Scan { versions: vec![], comments: vec![], blanked: None, doubt: None };
    if output::mentions_marker(text) {
        let lines: Vec<&str> = text.split('\n').collect();
        match output::pairs(&lines) {
            Ok(spans) => {
                out.versions = spans;
                let private = output::private_lines(text);
                out.blanked = Some(lines.iter().enumerate().map(|(i, l)| if private.get(i).copied().unwrap_or(false) { "" } else { *l }).collect::<Vec<_>>().join("\n"));
            }
            Err(e) => out.doubt = Some(Doubt { line: e.line, sign: Sign::Version, front }),
        }
    }
    let (comments, doubt) = comments::found(out.scanned(text));
    out.comments = comments;
    if let Some((line, sign)) = doubt {
        let sign = if sign == "%%" { Sign::Percent } else { Sign::Arrow };
        // the earlier line is the first place to look at
        if out.doubt.is_none_or(|d| line < d.line) {
            out.doubt = Some(Doubt { line, sign, front });
        }
    }
    out
}

/// Count the comments and the person's own versions of `text` (derived from the scan that [`parts`] shows, so the two cannot disagree).
pub fn count(text: &str) -> PrivateCount {
    let s = scan(text);
    PrivateCount { comments: s.comments.len(), versions: s.versions.len(), doubt: s.doubt }
}

/// What kind of part of a note stays with its writer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Comment,
    Version,
}

/// One comment or one own version of a note: where it is (1-based lines of the file, the first and the last) and its text. **The text is the person's
/// private text**: `Debug` shows the counts only, and nothing here goes into a log, an event or a title (MAIL-253).
#[derive(Clone, PartialEq, Eq)]
pub struct Part {
    pub kind: Kind,
    pub first: usize,
    pub last: usize,
    /// the lines of the note's front matter (EDIT-334)
    pub front: usize,
    pub text: String,
}

impl std::fmt::Debug for Part {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Part").field("kind", &self.kind).field("first", &self.first).field("last", &self.last).field("chars", &self.text.chars().count()).finish()
    }
}

/// The parts of a note and the first place that is in doubt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parts {
    /// in the order of their first line
    pub items: Vec<Part>,
    pub doubt: Option<Doubt>,
}

/// The comments and the own versions of `text` as parts, from the same scan as [`count`]. A comment is taken from the text with the own versions blanked, so its line
/// numbers are those of the file. A line ending of the text shown is `\n` (a `\r` is left out).
pub fn parts(text: &str) -> Parts {
    let s = scan(text);
    let front = super::front_matter_lines(text);
    let scanned = s.scanned(text);
    let line_of = |at: usize| scanned[..at].matches('\n').count() + 1;
    let shown = |t: &str| t.replace('\r', "");
    let lines: Vec<&str> = text.split('\n').collect();
    let mut items: Vec<Part> = s.comments.iter().map(|r| Part { kind: Kind::Comment, first: line_of(r.start), last: line_of(r.end), front, text: shown(&scanned[r.clone()]) }).collect();
    items.extend(s.versions.iter().map(|&(open, close)| Part { kind: Kind::Version, first: open + 1, last: close + 1, front, text: shown(&lines[open + 1..close].join("\n")) }));
    items.sort_by_key(|p| (p.first, p.kind == Kind::Version));
    Parts { items, doubt: s.doubt }
}

/// "2 comments and 1 version of your own": the numbers of a count in words, `None` when both are 0.
pub fn phrase(comments: usize, versions: usize) -> Option<String> {
    let mut items = vec![];
    if comments > 0 {
        items.push(format!("{comments} {}", if comments == 1 { "comment" } else { "comments" }));
    }
    if versions > 0 {
        items.push(format!("{versions} {} of your own", if versions == 1 { "version" } else { "versions" }));
    }
    (!items.is_empty()).then(|| items.join(" and "))
}

impl PrivateCount {
    /// The words for the person, `None` when there is nothing to say. Numbers and a line, **never the text of the note**.
    pub fn words(&self) -> Option<String> {
        let list = phrase(self.comments, self.versions);
        let mut words = String::new();
        if let Some(list) = list {
            let pronoun = if self.comments + self.versions == 1 { "It is" } else { "They are" };
            words = format!("This note holds {list}. {pronoun} sent with the file.");
        }
        if let Some(d) = self.doubt {
            if !words.is_empty() {
                words.push(' ');
            }
            // (the number the editor shows, EDIT-334)
            let at = super::line_numbers::shown(d.front, d.line - 1).map_or_else(|| "A line of the properties".to_string(), |n| format!("Line {n}"));
            words.push_str(&match d.sign {
                Sign::Percent => format!("{at} has a “%%” without a clear partner: look at it before you send."),
                Sign::Arrow => format!("{at} has a “<!--” that is not closed or holds another “<!--”: look at it before you send."),
                Sign::Version => format!("{at} has the marker of a version of your own without a partner: look at it before you send."),
            });
        }
        (!words.is_empty()).then_some(words)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "SECRET";

    // spec: EDIT-154, CHAT-525, MAIL-127
    #[test]
    fn chat_525_both_kinds_of_comment_are_counted_over_lines_too() {
        let text = format!("a %%{SECRET}%% b\n<!-- {SECRET} -->\n%%\n{SECRET}\nmore\n%%\n<!--\n{SECRET}\n-->\nend");
        let c = count(&text);
        assert_eq!((c.comments, c.versions, c.doubt), (4, 0, None));
        assert_eq!(c.words().unwrap(), "This note holds 4 comments. They are sent with the file.");
    }

    // spec: CHAT-525, MAIL-127
    #[test]
    fn chat_525_code_front_matter_and_markers_of_the_program_are_no_comments() {
        let text = "---\ntitle: %%x%%\n---\n`%%a%%` and `<!-- b -->`\n```\n%%c%%\n<!-- d -->\n```\n<!-- shale-list -->\n<!-- shale: bibliography -->\n<!-- dataflow:begin x -->\nplain 100 % text\n";
        assert_eq!(count(text), PrivateCount::default());
        assert_eq!(count(text).words(), None);
        assert_eq!(count("").words(), None);
    }

    // spec: CHAT-525, OWN-020
    #[test]
    fn chat_525_a_version_counts_once_whatever_it_holds_and_a_comment_around_it_counts_too() {
        let text = format!("before\n<!-- shale: mine -->\n%%{SECRET}%% and <!-- {SECRET} -->\n<!-- /shale: mine -->\nafter %%x%%");
        let c = count(&text);
        assert_eq!((c.comments, c.versions, c.doubt), (1, 1, None));
        assert_eq!(c.words().unwrap(), "This note holds 1 comment and 1 version of your own. They are sent with the file.");
        // two versions, none outside
        let two = "<!-- shale: mine -->\na\n<!-- /shale: mine -->\n<!-- shale: mine -->\nb\n<!-- /shale: mine -->\n";
        assert_eq!((count(two).comments, count(two).versions), (0, 2));
        // a `%%` in a version never pairs with one outside it
        let apart = "<!-- shale: mine -->\n50 %% x\n<!-- /shale: mine -->\nok %%c%%";
        assert_eq!((count(apart).comments, count(apart).versions, count(apart).doubt), (1, 1, None));
        // the check line is no version and no comment
        let checked = "a\n<!-- shale: check 1 sha256-64 x=0123456789abcdef -->\nb";
        assert_eq!(count(checked), PrivateCount::default());
    }

    // spec: CHAT-525
    #[test]
    fn chat_525_the_words_are_singular_or_plural_and_never_hold_the_text() {
        let one = |comments, versions| PrivateCount { comments, versions, doubt: None }.words().unwrap();
        assert_eq!(one(1, 0), "This note holds 1 comment. It is sent with the file.");
        assert_eq!(one(0, 1), "This note holds 1 version of your own. It is sent with the file.");
        assert_eq!(one(2, 0), "This note holds 2 comments. They are sent with the file.");
        assert_eq!(one(0, 3), "This note holds 3 versions of your own. They are sent with the file.");
        assert_eq!(one(2, 1), "This note holds 2 comments and 1 version of your own. They are sent with the file.");
        assert_eq!(one(1, 1), "This note holds 1 comment and 1 version of your own. They are sent with the file.");
        let all = format!("%%{SECRET}%%\n<!-- shale: mine -->\n{SECRET}\n<!-- /shale: mine -->\n%% {SECRET}\n");
        assert!(!count(&all).words().unwrap().contains(SECRET));
    }

    // spec: CHAT-525
    #[test]
    fn chat_525_a_mark_without_a_clear_partner_names_its_line_and_never_the_text() {
        let text = format!("ok\n%%{SECRET}%%\nb <!-- {SECRET}\nc");
        let c = count(&text);
        assert_eq!(c.comments, 1);
        assert_eq!(c.doubt, Some(Doubt { line: 3, sign: Sign::Arrow, front: 0 }));
        let words = c.words().unwrap();
        assert!(words.starts_with("This note holds 1 comment. It is sent with the file. Line 3 has a “<!--”"), "{words}");
        assert!(!words.contains(SECRET));
        // a stray `%%` after a closed one, with nothing else
        let stray = count("50 %% x\n%%SECRET%%");
        let d = stray.doubt.expect("the pairs shift: a doubt");
        assert!(d.sign == Sign::Percent && (1..=2).contains(&d.line), "{stray:?}");
        let words = stray.words().unwrap();
        assert!(words.contains(&format!("Line {} has a “%%” without a clear partner: look at it before you send.", d.line)) && !words.contains(SECRET), "{words}");
        // a `%%` comment that holds a `<!--` nothing closes inside it (#1485): what follows is text, and the line is said
        let early = count("ok\n%% a <!-- b %% SECRET -->");
        assert_eq!((early.comments, early.doubt), (1, Some(Doubt { line: 2, sign: Sign::Arrow, front: 0 })));
        // a lone `%%` that no closer follows, with no comment at all: the doubt alone
        assert_eq!(count("a\nb %% c").words().unwrap(), "Line 2 has a “%%” without a clear partner: look at it before you send.");
    }

    // spec: CHAT-525, OWN-020
    #[test]
    fn chat_525_a_marker_of_a_version_without_its_partner_names_its_line_and_blanks_nothing() {
        let text = format!("a\n<!-- shale: mine -->\n%%{SECRET}%%\nb");
        let c = count(&text);
        assert_eq!((c.versions, c.comments), (0, 1), "nothing is blanked, so the comment is counted");
        assert_eq!(c.doubt, Some(Doubt { line: 2, sign: Sign::Version, front: 0 }));
        let words = c.words().unwrap();
        assert!(words.contains("Line 2 has the marker of a version of your own without a partner") && !words.contains(SECRET), "{words}");
        let closing = count("x\ny\n<!-- /shale: mine -->\n");
        assert_eq!(closing.doubt, Some(Doubt { line: 3, sign: Sign::Version, front: 0 }));
    }

    // spec: CHAT-525
    #[test]
    fn chat_525_an_excalidraw_file_has_no_comment_and_the_scan_is_not_switched_off_by_the_editor() {
        assert_eq!(count("---\nexcalidraw-plugin: parsed\n---\n%%\n# Text Elements\n%%\n"), PrivateCount::default());
        let _off = comments::Off::set(true);
        assert_eq!(count("a %%b%% c").comments, 1);
    }
    // spec: MAIL-253, #1491
    // Make `count` scan the text on its own again (not through `scan`) with a different rule for one kind: this fails for the text where they differ.
    #[test]
    fn mail_253_the_count_and_the_parts_come_from_one_scan_and_cannot_disagree() {
        let texts = [
            format!("a %%{SECRET}%% b\n<!-- {SECRET} -->\n%%\n{SECRET}\nmore\n%%\n<!--\n{SECRET}\n-->\nend"),
            format!("before\n<!-- shale: mine -->\n%%{SECRET}%% and <!-- {SECRET} -->\n<!-- /shale: mine -->\nafter %%x%%"),
            format!("a\n<!-- shale: mine -->\n%%{SECRET}%%\nb"),
            "ok\n%%c%%\nb <!-- tail\nc".to_string(),
            "50 %% x\n%%c%%".to_string(),
            "a\n<!-- shale: check 1 sha256-64 x=0123456789abcdef -->\nb".to_string(),
            "---\nexcalidraw-plugin: parsed\n---\n%%\n# Text Elements\n%%\n".to_string(),
            String::new(),
        ];
        for text in &texts {
            let (c, p) = (count(text), parts(text));
            let n = |k| p.items.iter().filter(|i| i.kind == k).count();
            assert_eq!((c.comments, c.versions, c.doubt), (n(Kind::Comment), n(Kind::Version), p.doubt), "{text:?}");
            assert!(p.items.iter().all(|i| 1 <= i.first && i.first <= i.last), "{text:?}: {p:?}");
        }
        // the lines are those of the file, also behind a version, and the text of a part is never in a Debug
        let text = format!("a\n<!-- shale: mine -->\nx\ny\n<!-- /shale: mine -->\n%%{SECRET}%%\n");
        let p = parts(&text);
        assert_eq!(p.items.iter().map(|i| (i.kind, i.first, i.last)).collect::<Vec<_>>(), vec![(Kind::Version, 2, 5), (Kind::Comment, 6, 6)]);
        assert!(!format!("{p:?}").contains(SECRET));
    }
}
