//! What of a message stays with the writer (CHAT-505, CHAT-570, #1480): the comments `%%…%%` and `<!-- … -->`, and the person's own versions
//! (OWN-020). Pure text, no UI. The one answer for the converter (`markdown`), for the links that become files and for the box (the line under
//! the buttons, Send and the send key). **When Shale cannot tell what is private, nothing is sent** ([`Doubt`]): the old pairing of its own
//! `%%` regex let a stray mark shift the pairs and printed the comment below it.

use super::markdown::split_code;
use crate::markdown::comments;
use crate::own::output;
use std::borrow::Cow;
use std::ops::Range;

/// What of a text stays with the writer.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// the private parts, sorted, not overlapping, in bytes of the text
    pub ranges: Vec<Range<usize>>,
    /// how many the person would count: their own versions and their comments
    pub count: usize,
}

/// The mark that Shale cannot read clearly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    /// a `%%` with no clear partner
    Percent,
    /// a `<!--` that is not closed, or holds another `<!--`
    Arrow,
    /// the marker of the person's own version, with no partner
    Version,
    /// a mark that is left after the private parts were taken out (two readings of code or of a comment disagree)
    Left,
}

/// Why Shale cannot tell what is private: the line (1-based) when it knows one, and the sign.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Doubt {
    pub line: Option<usize>,
    pub sign: Sign,
}

impl Doubt {
    /// One plain sentence for the person, **never the text of the comment**.
    pub fn words(&self) -> String {
        let at = self.line.map(|n| format!(" in line {n}")).unwrap_or_default();
        match self.sign {
            Sign::Percent => format!("Not sent: the “%%”{at} has no clear partner, so Shale cannot tell what is private. Close the comment with a second “%%”, or write the sign in code (`%%`)."),
            Sign::Arrow => format!("Not sent: the “<!--”{at} is not closed or holds another “<!--”, so Shale cannot tell what is private. Close the comment with “-->”, or write the sign in code (`<!--`)."),
            Sign::Version => format!("Not sent: the marker of your own version{at} has no partner, so Shale cannot tell what is private. Add the other marker, or take the line out."),
            Sign::Left => "Not sent: a “%%” or a “<!--” of this message does not close cleanly, so Shale cannot tell what is private. Close the comment, or write the sign in code.".into(),
        }
    }
}

/// The quiet line under the box that says how many private parts stay: `None` when there are none.
pub fn kept_line(count: usize) -> Option<String> {
    match count {
        0 => None,
        1 => Some("1 private part stays here and is not sent.".into()),
        n => Some(format!("{n} private parts stay here and are not sent.")),
    }
}

/// Everything of `text` that stays with the writer, or the doubt that makes Shale send nothing of it.
///
/// 1. The person's own versions (OWN-020): when the text has markers, a marker with no partner is a doubt, else the lines of the blocks and the check line are private.
/// 2. The comments, by the scan of EDIT-154 in its form for a message (`comments::in_message`), read in the text with those lines written as spaces.
/// 3. A guard: when a **prose** run of what is left (code is cut as the converter cuts it) still holds `%%` or `<!--`, the scan and the converter
///    disagree about it (a comment that only forms when another is taken out, `<!%%x%%-- secret -->`, or a code span over lines): a doubt with no line.
pub fn find(text: &str) -> Result<Found, Doubt> {
    if !text.contains("%%") && !text.contains("<!--") {
        return Ok(Found::default());
    }
    let (mut ranges, versions) = own_versions(text)?;
    let scanned = masked(text, &ranges);
    let marked = comments::in_message(&scanned).map_err(|(line, sign)| Doubt { line: Some(line), sign: if sign == "%%" { Sign::Percent } else { Sign::Arrow } })?;
    let count = versions + marked.len();
    ranges.extend(marked);
    let ranges = merged(ranges);
    let left = taken_out(text, &ranges);
    if split_code(&left).iter().any(|(code, part)| !code && (part.contains("%%") || part.contains("<!--"))) {
        return Err(Doubt { line: None, sign: Sign::Left });
    }
    Ok(Found { ranges, count })
}

/// The lines of the person's own versions and the check line as byte ranges (each with its line break), and how many versions there are.
fn own_versions(text: &str) -> Result<(Vec<Range<usize>>, usize), Doubt> {
    if !output::mentions_marker(text) {
        return Ok((vec![], 0));
    }
    let unpaired = |line: usize| Doubt { line: Some(line), sign: Sign::Version };
    let lines: Vec<&str> = text.split('\n').collect();
    output::pairs(&lines).map_err(|e| unpaired(e.line))?;
    let (_, versions) = output::strip_for_export(text).map_err(|e| unpaired(e.line))?;
    let private = output::private_lines(text);
    let (mut ranges, mut at): (Vec<Range<usize>>, usize) = (vec![], 0);
    for (i, line) in text.split_inclusive('\n').enumerate() {
        if private.get(i).copied().unwrap_or(false) {
            match ranges.last_mut() {
                Some(r) if r.end == at => r.end = at + line.len(),
                _ => ranges.push(at..at + line.len()),
            }
        }
        at += line.len();
    }
    Ok((ranges, versions))
}

/// Sorted, with the ranges that overlap or touch made one.
fn merged(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.sort_by_key(|r| r.start);
    let mut out: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for r in ranges {
        match out.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => out.push(r),
        }
    }
    out
}

/// `text` with the bytes of `ranges` written as spaces, line breaks kept: every offset stays where it is (the links are found by offset).
pub fn masked<'a>(text: &'a str, ranges: &[Range<usize>]) -> Cow<'a, str> {
    if ranges.is_empty() {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for r in ranges {
        out.push_str(&text[at..r.start]);
        out.extend(text[r.clone()].bytes().map(|b| if matches!(b, b'\n' | b'\r') { b as char } else { ' ' }));
        at = r.end;
    }
    out.push_str(&text[at..]);
    Cow::Owned(out)
}

/// `text` without the bytes of `ranges`, nothing in their place.
pub fn taken_out<'a>(text: &'a str, ranges: &[Range<usize>]) -> Cow<'a, str> {
    if ranges.is_empty() {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for r in ranges {
        out.push_str(&text[at..r.start]);
        at = r.end;
    }
    out.push_str(&text[at..]);
    Cow::Owned(out)
}

/// Whether `range` shares a byte with one of the sorted `ranges`.
pub fn touches(ranges: &[Range<usize>], range: &Range<usize>) -> bool {
    let i = ranges.partition_point(|r| r.end <= range.start);
    ranges.get(i).is_some_and(|r| r.start < range.end)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text as it is sent, or the doubt.
    fn left(text: &str) -> Result<String, Doubt> {
        find(text).map(|f| taken_out(text, &f.ranges).into_owned())
    }

    // spec: CHAT-570
    #[test]
    fn chat_570_a_stray_mark_is_a_doubt_with_a_line_and_nothing_of_the_text() {
        // the case of #1480: the pairs shift, `SECRET` would be sent
        let doubt = find("50 %% x\n%%SECRET%%").unwrap_err();
        assert!(doubt.line.is_some(), "{doubt:?}");
        let words = doubt.words();
        assert!(words.starts_with("Not sent: ") && words.contains("line ") && !words.contains("SECRET"), "{words}");
        // an opener no closer follows, either kind
        assert_eq!(find("a %% b").unwrap_err(), Doubt { line: Some(1), sign: Sign::Percent });
        assert_eq!(find("ok\nb <!-- SECRET").unwrap_err(), Doubt { line: Some(2), sign: Sign::Arrow });
        // a comment that holds another one
        assert_eq!(find("<!-- a <!-- b --> SECRET -->").unwrap_err().sign, Sign::Arrow);
        // each doubt has its words, never the text, and one without a line says none
        let none = Doubt { line: None, sign: Sign::Left }.words();
        assert!(none.starts_with("Not sent: ") && !none.contains("line "), "{none}");
        assert!(Doubt { line: Some(3), sign: Sign::Version }.words().contains("line 3"));
        assert!(Doubt { line: Some(3), sign: Sign::Arrow }.words().contains("line 3"));
    }

    // spec: CHAT-505, CHAT-570
    #[test]
    fn chat_570_a_comment_of_either_kind_is_taken_out_over_lines_too() {
        assert_eq!(left("keep %%drop this%% keep").unwrap(), "keep  keep");
        assert_eq!(left("a <!-- SECRET --> b").unwrap(), "a  b");
        assert_eq!(left("a\n<!--\nSECRET\nmore\n-->\nb").unwrap(), "a\n\nb");
        assert_eq!(left("a\n%%\nmultiline\nnote\n%%\nb").unwrap(), "a\n\nb");
        assert_eq!(find("x %%a%% y <!-- b --> z").unwrap().count, 2);
        // nothing private: nothing to find, and the text is as typed
        assert_eq!(find("plain words, 100 % sure").unwrap(), Found::default());
        // a message that starts like a note's front matter is scanned from its first line
        assert_eq!(left("---\n%%SECRET%%\n---\ntext").unwrap(), "---\n\n---\ntext");
        assert_eq!(left("---\nexcalidraw-plugin: parsed\n%%SECRET%%\n---\ntext").unwrap(), "---\nexcalidraw-plugin: parsed\n\n---\ntext");
    }

    // spec: CHAT-505, CHAT-570
    #[test]
    fn chat_570_no_html_comment_is_a_marker_of_the_program_in_a_message() {
        for marker in ["<!-- shale-list -->", "<!-- shale: bibliography -->", "<!-- dataflow:begin x -->", "<!-- shale-table cols=3 -->", "<!-- shale SECRET -->", "<!-- shale-list SECRETless -->"] {
            let text = format!("a\n{marker}\nb {marker} c");
            let out = left(&text).unwrap();
            assert_eq!(out, "a\n\nb  c", "{marker}");
        }
        // a marker inside a comment is no nested comment either
        assert_eq!(left("<!-- a <!-- shale-list --> b -->").unwrap_err().sign, Sign::Arrow);
    }

    // spec: CHAT-505, CHAT-570, OWN-020
    #[test]
    fn chat_570_the_versions_of_the_person_stay_and_a_marker_without_its_partner_is_a_doubt() {
        let text = "before\n<!-- shale: mine -->\nSECRET\n<!-- /shale: mine -->\nafter";
        let found = find(text).unwrap();
        assert_eq!(found.count, 1);
        assert_eq!(taken_out(text, &found.ranges), "before\nafter");
        assert_eq!(find("<!-- shale: mine -->\nSECRET\n").unwrap_err(), Doubt { line: Some(1), sign: Sign::Version });
        assert_eq!(find("SECRET\n<!-- /shale: mine -->\n").unwrap_err(), Doubt { line: Some(2), sign: Sign::Version });
        // the check line goes, and counts no version
        let checked = "a\n<!-- shale: check 1 sha256-64 x=0123456789abcdef -->\nb";
        let found = find(checked).unwrap();
        assert_eq!((found.count, taken_out(checked, &found.ranges).into_owned()), (0, "a\nb".to_string()));
        // a comment around a version is one private part, with no byte twice
        let both = "%%x\n<!-- shale: mine -->\nSECRET\n<!-- /shale: mine -->\ny%% z";
        let found = find(both).unwrap();
        assert_eq!(taken_out(both, &found.ranges), " z");
        // a `%%` in a version never pairs with one outside it
        let apart = "<!-- shale: mine -->\n50 %% x\n<!-- /shale: mine -->\nok %%SECRET%%";
        assert_eq!(left(apart).unwrap(), "ok ");
    }

    // spec: CHAT-570
    #[test]
    fn chat_570_a_comment_that_forms_only_when_another_is_taken_out_is_a_doubt() {
        let err = find("<!%%x%%-- SECRET -->").unwrap_err();
        assert_eq!(err, Doubt { line: None, sign: Sign::Left });
        assert!(find("a <!%%x%%-- b").is_err());
        // a code span over a line break: the scan reads code by line, the converter over lines, so here the converter sees prose with a `%%` in it
        assert_eq!(find("`p\n`q %% r` s `t`").unwrap_err(), Doubt { line: None, sign: Sign::Left });
    }

    // spec: CHAT-505, CHAT-570
    #[test]
    fn chat_570_code_keeps_its_signs_and_is_no_doubt() {
        for text in ["use `%%` for comments", "``%% x``", "```\n%% x\n<!-- y\n```", "~~~\n%% x\n~~~\ntext", "a `<!--` b"] {
            assert_eq!(find(text).unwrap(), Found::default(), "{text:?}");
        }
        assert_eq!(left("`%%` and %%SECRET%% and `<!-- x -->`").unwrap(), "`%%` and  and `<!-- x -->`");
    }

    // spec: CHAT-570
    #[test]
    fn chat_570_the_ranges_are_in_bytes_sorted_and_a_mask_keeps_every_offset() {
        let text = "é 日本 %%ü%% [[A]] <!-- ö -->\nlast";
        let found = find(text).unwrap();
        assert_eq!(found.ranges.len(), 2);
        let mask = masked(text, &found.ranges);
        assert_eq!(mask.len(), text.len());
        assert_eq!(mask.find("[[A]]"), text.find("[[A]]"));
        assert!(!mask.contains("%%") && !mask.contains("<!--") && mask.ends_with("\nlast"));
        assert!(touches(&found.ranges, &(text.find("%%").unwrap()..text.find("%%").unwrap() + 1)));
        let link = text.find("[[A]]").unwrap();
        assert!(!touches(&found.ranges, &(link..link + 5)));
        assert!(touches(&found.ranges, &(link..link + 8)), "a range that reaches into a comment touches it");
        assert_eq!(kept_line(0), None);
        assert_eq!(kept_line(1).as_deref(), Some("1 private part stays here and is not sent."));
        assert_eq!(kept_line(2).as_deref(), Some("2 private parts stay here and are not sent."));
    }
}
