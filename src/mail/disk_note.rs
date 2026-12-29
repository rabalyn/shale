//! A note file from disk that holds comments or the person's own versions, before it is attached to a mail (MAIL-253, #1491, MAIL-127, OWN-020). Pure, no UI.
//!
//! "Choose files…" and the typed path attach the bytes of a file as they are. For a `.md` file that holds comments (`%%…%%`, `<!-- … -->`) or the person's
//! own versions the compose window asks first and shows those parts, and one click decides: **the whole note** (the very bytes that were read), or **the
//! copy without them** (`own::output::strip_for_export`, then `markdown::comments::strip`, written back in the file's own encoding with the same byte order
//! mark). The copy is offered only when Shale can take the parts out **for sure** (see [`offer`]); otherwise the person may attach the whole note or nothing.
//! The file on disk is never written, and both choices come from the one read of the bytes, never from a second one.
//!
//! These types hold the person's private text. They have no derived `Debug` that prints it, and nothing here puts it in a log, an event or an error.

use crate::encoding::Charset;
use crate::mail::compose::{Att, PrivateChoice};
use crate::markdown::comments;
use crate::markdown::private_count::{self, Doubt, Kind, Part, PrivateCount};
use crate::own::output;
use crate::vault::{self, NoteForm};
use std::sync::Arc;

/// A part longer than this many characters is shown cut, with words saying how much more there is.
pub const SHOWN_CHARS: usize = 20_000;
/// At most this many parts of a note are listed in the window; the rest is said in a line.
pub const SHOWN_PARTS: usize = 100;

/// What a file from disk comes to.
pub enum Judged {
    /// Attach it as it is, without a question.
    Attach(Att),
    /// Ask first.
    Ask(Box<Question>),
}

/// The open question about one note: nothing is attached until it is answered.
pub struct Question {
    /// the note as it was read, with no choice yet
    whole: Att,
    /// the parts that are certain, in the order of their first line
    pub parts: Vec<Part>,
    /// the first place that is in doubt, if any
    pub doubt: Option<Doubt>,
    pub offer: Offer,
    /// why the last try to attach it failed (the total size limit), said in the window
    pub error: Option<String>,
}

/// What can be attached.
pub enum Offer {
    /// the copy without the parts (its `choice` says how many of each it leaves out)
    Stripped(Att),
    /// only the whole note, and why
    Whole(Why),
}

/// Why no copy without the parts is offered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// a mark that Shale cannot read clearly (the doubt is said with its line)
    Doubt,
    /// the text cannot be read; the reason names no part of it
    Unreadable(String),
    /// the checks that the copy is exactly the note without the parts did not all hold
    Unsure,
}

impl std::fmt::Debug for Question {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Question").field("name", &self.whole.name).field("bytes", &self.whole.data.len()).field("parts", &self.parts).field("doubt", &self.doubt).field("stripped", &self.stripped().is_some()).finish()
    }
}

impl Question {
    /// The file name.
    pub fn name(&self) -> &str {
        &self.whole.name
    }

    /// The whole note: the very bytes that were read (the same `Arc`), marked as chosen.
    pub fn whole(&self) -> Att {
        Att { choice: Some(PrivateChoice::Whole), ..self.whole.clone() }
    }

    /// The copy without the parts, when it is offered.
    pub fn stripped(&self) -> Option<Att> {
        match &self.offer {
            Offer::Stripped(att) => Some(att.clone()),
            Offer::Whole(_) => None,
        }
    }

    /// "It holds 2 comments and 1 version of your own." for the parts that are certain; `None` when there are none.
    pub fn summary(&self) -> Option<String> {
        let n = |k| self.parts.iter().filter(|p| p.kind == k).count();
        private_count::phrase(n(Kind::Comment), n(Kind::Version)).map(|l| format!("It holds {l}."))
    }

    /// The sentence about the doubt, with its line; never the text.
    pub fn doubt_words(&self) -> Option<String> {
        PrivateCount { doubt: self.doubt, ..PrivateCount::default() }.words()
    }

    /// Why only the whole note is offered, `None` when the copy is.
    pub fn reason(&self) -> Option<String> {
        match &self.offer {
            Offer::Stripped(_) => None,
            Offer::Whole(Why::Doubt | Why::Unsure) => Some("Shale cannot take these parts out for sure, so only the whole note can be attached.".to_string()),
            Offer::Whole(Why::Unreadable(why)) => Some(format!("Shale cannot read this note as text ({why}), so it cannot tell what it holds. It can only be attached as it is.")),
        }
    }

    /// The parts that the window lists, and how many more there are.
    pub fn listed(&self) -> (&[Part], usize) {
        let n = self.parts.len().min(SHOWN_PARTS);
        (&self.parts[..n], self.parts.len() - n)
    }
}

/// "Comment, line 12", "Your version, lines 20 to 31".
pub fn part_label(p: &Part) -> String {
    let what = match p.kind {
        Kind::Comment => "Comment",
        Kind::Version => "Your version",
    };
    // (the numbers the editor shows, EDIT-334)
    let shown = |line: usize| crate::markdown::line_numbers::shown(p.front, line - 1);
    match (shown(p.first), shown(p.last)) {
        (None, _) => format!("{what}, in the properties"),
        (Some(first), Some(last)) if first != last => format!("{what}, lines {first} to {last}"),
        (Some(first), _) => format!("{what}, line {first}"),
    }
}

/// The text of a part as the window shows it: cut after [`SHOWN_CHARS`] characters, and how many characters were left out.
pub fn shown_text(p: &Part) -> (&str, usize) {
    match p.text.char_indices().nth(SHOWN_CHARS) {
        Some((at, _)) => (&p.text[..at], p.text[at..].chars().count()),
        None => (&p.text, 0),
    }
}

/// How the bytes of a note are written: what [`encode`] puts back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Enc {
    /// as the vault reads a note: UTF-8, with or without a mark, or a single-byte set
    Vault(Option<NoteForm>),
    /// UTF-16, with or without a byte order mark
    Utf16 { le: bool, mark: bool },
}

/// The text of the bytes of a note and how they are written. The vault's reading first ([`vault::decode_note`]); when that fails, UTF-16 with or without a mark, exactly
/// (`Charset::decode_utf16`: no change of line ends), the mark taken off and remembered. Else the reason, which names no part of the text.
fn read(bytes: &[u8]) -> Result<(String, Enc), String> {
    match vault::decode_note(bytes.to_vec()) {
        Ok((text, form)) => Ok((text, Enc::Vault(form))),
        Err(why) => match Charset::detect(bytes) {
            Some(set @ (Charset::Utf16Le | Charset::Utf16Be)) => {
                let le = set == Charset::Utf16Le;
                let bom: &[u8] = if le { &[0xff, 0xfe] } else { &[0xfe, 0xff] };
                let mark = bytes.starts_with(bom);
                let body = if mark { &bytes[2..] } else { bytes };
                match Charset::decode_utf16(body, le) {
                    Some(text) if !text.contains('\0') => Ok((text, Enc::Utf16 { le, mark })),
                    _ => Err(why),
                }
            }
            _ => Err(why),
        },
    }
}

/// The bytes of `text` in the way `enc` says; `None` when the encoding cannot hold it.
fn encode(text: &str, enc: Enc) -> Option<Vec<u8>> {
    match enc {
        Enc::Vault(form) => vault::encode_note(text, form).ok().map(std::borrow::Cow::into_owned),
        Enc::Utf16 { le, mark } => Some(Charset::encode_utf16(text, le, mark)),
    }
}

/// What a file from disk, read once, comes to (MAIL-253). Only a name that ends in `.md` is looked at; a note with no comment, no version and no doubt (the check
/// line alone included) is attached without a question; anything else is a question that holds the parts and what can be attached.
pub fn judge(att: Att) -> Judged {
    if !crate::mail::compose_ui::is_note_name(&att.name) {
        return Judged::Attach(att);
    }
    let (text, enc) = match read(&att.data) {
        Ok(r) => r,
        Err(why) => return Judged::Ask(Box::new(Question { whole: att, parts: vec![], doubt: None, offer: Offer::Whole(Why::Unreadable(why)), error: None })),
    };
    let found = private_count::parts(&text);
    if found.items.is_empty() && found.doubt.is_none() {
        return Judged::Attach(att);
    }
    let offer = offer(&att, &text, enc, &found);
    Judged::Ask(Box::new(Question { whole: att, parts: found.items, doubt: found.doubt, offer, error: None }))
}

/// The choices for a note that holds parts: the copy without them only when every check holds (MAIL-253).
fn offer(att: &Att, text: &str, enc: Enc, found: &private_count::Parts) -> Offer {
    if found.doubt.is_some() {
        return Offer::Whole(Why::Doubt);
    }
    let n = |k| found.items.iter().filter(|p| p.kind == k).count();
    match strip(att, text, enc, n(Kind::Comment), n(Kind::Version)) {
        Some(att) => Offer::Stripped(att),
        None => Offer::Whole(Why::Unsure),
    }
}

/// The copy of `att` (the note `text`, written as `enc`) without its `comments` and `versions`, written back in the same encoding; `None` unless all of these hold:
/// writing the original text again gives the original bytes; the number of versions taken out and of comments found after the versions are gone are the numbers
/// shown; the copy has no comment, no version, no doubt and no marker; and reading the bytes of the copy gives exactly the text of the copy.
fn strip(att: &Att, text: &str, enc: Enc, comments: usize, versions: usize) -> Option<Att> {
    if encode(text, enc)? != **att.data {
        return None;
    }
    let (without_versions, taken) = output::strip_for_export(text).ok()?;
    if taken != versions || private_count::count(&without_versions).comments != comments {
        return None;
    }
    let stripped = comments::strip(&without_versions).into_owned();
    if output::mentions_marker(&stripped) || private_count::count(&stripped) != PrivateCount::default() {
        return None;
    }
    let bytes = encode(&stripped, enc)?;
    match read(&bytes) {
        Ok((back, _)) if back == stripped => {}
        _ => return None,
    }
    Some(Att { name: att.name.clone(), mime: att.mime.clone(), data: Arc::new(bytes), file: String::new(), choice: Some(PrivateChoice::Stripped { comments, versions }) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mail::compose::att_from_file;

    const SECRET: &str = "SECRET";

    /// Line 2 a comment, lines 4 to 7 an own version that holds a comment, line 9 an HTML comment.
    fn note() -> String {
        format!("# T\nhello %%{SECRET}1%%\n\n<!-- shale: mine -->\nV1 %%{SECRET}2%%\nV2\n<!-- /shale: mine -->\nend\n<!-- {SECRET}3 -->\n")
    }

    fn ask(bytes: Vec<u8>) -> Box<Question> {
        match judge(att_from_file("Plan.md", bytes)) {
            Judged::Ask(q) => q,
            Judged::Attach(_) => panic!("a question was expected"),
        }
    }

    fn attaches(name: &str, bytes: Vec<u8>) -> bool {
        matches!(judge(att_from_file(name, bytes)), Judged::Attach(_))
    }

    // spec: MAIL-253, #1491
    // Take out `out.blanked = Some(…)` in `private_count::scan`: the comment inside the version is counted and listed too (3 comments, not 2), and its line is wrong.
    // spec: EDIT-334
    #[test]
    fn edit_334_the_parts_and_the_doubt_name_the_lines_the_editor_shows() {
        let q = ask(b"---\na: x\n---\ntext\n%% one %%\n%%\ntwo\n%%\n".to_vec());
        let labels: Vec<String> = q.parts.iter().map(part_label).collect();
        assert_eq!(labels, ["Comment, line 2", "Comment, lines 3 to 5"]);
        let q = ask(b"---\na: x\n---\ntext\n<!-- never closed\n".to_vec());
        let words = q.doubt_words().unwrap();
        assert!(words.starts_with("Line 2 has"), "{words}");
    }

    // spec: MAIL-253
    #[test]
    fn mail_253_parts_have_a_kind_lines_and_their_text_and_a_comment_in_a_version_belongs_to_it() {
        for text in [note(), note().replace('\n', "\r\n")] {
            let q = ask(text.clone().into_bytes());
            let seen: Vec<(Kind, usize, usize)> = q.parts.iter().map(|p| (p.kind, p.first, p.last)).collect();
            assert_eq!(seen, vec![(Kind::Comment, 2, 2), (Kind::Version, 4, 7), (Kind::Comment, 9, 9)], "{text:?}");
            assert_eq!(q.parts[0].text, format!("%%{SECRET}1%%"));
            assert_eq!(q.parts[1].text, format!("V1 %%{SECRET}2%%\nV2"), "no carriage return is shown, the comment is part of the version");
            assert_eq!(q.parts[2].text, format!("<!-- {SECRET}3 -->"));
            assert_eq!(q.summary().as_deref(), Some("It holds 2 comments and 1 version of your own."));
            assert_eq!(part_label(&q.parts[0]), "Comment, line 2");
            assert_eq!(part_label(&q.parts[1]), "Your version, lines 4 to 7");
            // the count says the same as the parts
            let c = private_count::count(&text);
            assert_eq!((c.comments, c.versions), (2, 1));
        }
    }

    // spec: MAIL-253, #1491
    // Put `text.as_bytes()` in place of `encode(&stripped, enc)?` in `strip`: every encoding but plain UTF-8 fails (mark lost, UTF-16 and Windows-1252 turned into UTF-8).
    #[test]
    fn mail_253_the_copy_without_the_parts_is_in_the_encoding_and_with_the_mark_of_the_file() {
        let body = format!("# Größe\nÄpfel, Übermut, Café, naïve, déjà vu, “quotes” – 5 €\nhello %%{SECRET}1%%\n\n<!-- shale: mine -->\n{SECRET}2 äöü\n<!-- /shale: mine -->\nend ß <!-- {SECRET}3 -->\n");
        let mark = [0xef, 0xbb, 0xbf];
        let files: Vec<(&str, Vec<u8>)> = vec![
            ("utf-8", body.clone().into_bytes()),
            ("utf-8 with a mark", [&mark[..], body.as_bytes()].concat()),
            ("windows-1252", Charset::Windows1252.encode_single(&body).unwrap()),
            ("utf-16 le with a mark", Charset::encode_utf16(&body, true, true)),
            ("utf-16 be with a mark", Charset::encode_utf16(&body, false, true)),
            ("utf-16 le", Charset::encode_utf16(&body, true, false)),
            ("utf-16 be", Charset::encode_utf16(&body, false, false)),
        ];
        for (what, bytes) in files {
            let (_, enc) = read(&bytes).unwrap_or_else(|e| panic!("{what}: {e}"));
            let q = ask(bytes.clone());
            let copy = q.stripped().unwrap_or_else(|| panic!("{what}: a copy is offered ({:?})", q.reason()));
            assert_eq!(copy.choice, Some(PrivateChoice::Stripped { comments: 2, versions: 1 }), "{what}");
            let (text, back) = read(&copy.data).unwrap_or_else(|e| panic!("{what}: {e}"));
            assert_eq!(back, enc, "{what}: the same encoding and the same mark");
            assert!(text.starts_with("# Größe\nÄpfel, Übermut, Café, naïve, déjà vu, “quotes” – 5 €\nhello "), "{what}: {text:?}");
            assert!(text.contains("end ß") && !text.contains(SECRET) && !text.contains("shale"), "{what}: {text:?}");
            assert_eq!(copy.data.starts_with(&mark), bytes.starts_with(&mark), "{what}");
            assert_eq!(copy.data.starts_with(&[0xff, 0xfe]), bytes.starts_with(&[0xff, 0xfe]), "{what}");
            assert_eq!(copy.data.starts_with(&[0xfe, 0xff]), bytes.starts_with(&[0xfe, 0xff]), "{what}");
            assert_eq!(copy.data.iter().filter(|b| **b == 0).count() > 0, bytes.iter().filter(|b| **b == 0).count() > 0, "{what}: UTF-16 stays UTF-16");
            assert!(copy.file.is_empty());
        }
    }

    // spec: MAIL-253, #1491
    // Make `Question::whole` read the bytes again or copy them (`Arc::new(self.whole.data.to_vec())`): the pointer differs.
    #[test]
    fn mail_253_the_whole_note_is_the_very_bytes_that_were_read() {
        let att = att_from_file("Plan.md", note().into_bytes());
        let data = att.data.clone();
        let Judged::Ask(q) = judge(att) else { panic!("a question was expected") };
        let whole = q.whole();
        assert!(Arc::ptr_eq(&whole.data, &data));
        assert_eq!((whole.name.as_str(), whole.choice), ("Plan.md", Some(PrivateChoice::Whole)));
        assert_eq!(whole.data.as_slice(), note().as_bytes());
        assert_ne!(q.stripped().unwrap().data.as_slice(), note().as_bytes());
    }

    // spec: MAIL-253, #1491
    // Take out `if found.doubt.is_some() { return Offer::Whole(Why::Doubt); }` in `offer` AND the `private_count::count(&stripped) != PrivateCount::default()` test in `strip`
    // (the two guards hold each other up): a copy is offered for a note with a mark in doubt.
    #[test]
    fn mail_253_a_mark_in_doubt_offers_the_whole_note_only_and_names_its_line() {
        let cases: Vec<(&str, usize)> = vec![
            ("a\n<!-- shale: mine -->\n%%x%%\nb\n", 2),
            ("x\ny\n<!-- /shale: mine -->\n", 3),
            ("ok\n%%c%% and\nb <!-- tail\nc\n", 3),
            ("50 %% x\n%%c%%", 1),
            ("ok\n%% a <!-- b %% tail -->", 2),
            ("a\nb %% c", 2),
            ("<!-- a <!-- b -->\n", 1),
        ];
        for (text, line) in cases {
            let q = ask(text.as_bytes().to_vec());
            assert!(q.stripped().is_none() && matches!(q.offer, Offer::Whole(Why::Doubt)), "{text:?}");
            let d = q.doubt.unwrap_or_else(|| panic!("{text:?}: the doubt is kept"));
            assert!((1..=line.max(2)).contains(&d.line), "{text:?}: {d:?}");
            let words = q.doubt_words().unwrap();
            assert!(words.starts_with(&format!("Line {} ", d.line)), "{words}");
            assert_eq!(q.reason().as_deref(), Some("Shale cannot take these parts out for sure, so only the whole note can be attached."));
            assert!(Arc::ptr_eq(&q.whole().data, &q.whole.data));
        }
        // a doubt with parts that are certain keeps them
        let q = ask("a %%one%% b\nc %% d".as_bytes().to_vec());
        assert!(!q.parts.is_empty() && q.doubt.is_some() && q.stripped().is_none());
    }

    // spec: MAIL-253, #1491
    // Take out the `Err(why) => return Judged::Ask(…)` arm in `judge` (let the note be attached): the damaged and the NUL notes are attached without a question.
    #[test]
    fn mail_253_a_note_nothing_reads_is_a_question_with_no_parts_and_only_the_whole_note() {
        let damaged = ["Größe, Übergröße, Äpfel %%SECRET%% ".as_bytes(), &[0xff][..], " und mehr".as_bytes()].concat();
        let nul = b"a\0b %%SECRET%%\n".to_vec();
        let utf32 = vec![0xff, 0xfe, 0, 0, b'a', 0, 0, 0];
        for (what, bytes) in [("damaged UTF-8", damaged), ("a stray NUL", nul), ("UTF-32", utf32)] {
            let q = ask(bytes.clone());
            assert!(q.parts.is_empty() && q.doubt.is_none() && q.stripped().is_none(), "{what}");
            let Offer::Whole(Why::Unreadable(why)) = &q.offer else { panic!("{what}: not unreadable") };
            assert!(!why.contains(SECRET), "{what}: {why}");
            let reason = q.reason().unwrap();
            assert!(reason.starts_with("Shale cannot read this note as text (") && !reason.contains(SECRET), "{what}: {reason}");
            assert_eq!(q.whole().data.as_slice(), bytes.as_slice(), "{what}");
        }
    }

    // spec: MAIL-253, #1491
    // Take out the `found.items.is_empty() && found.doubt.is_none()` shortcut in `judge`: the plain note and the check line are asked about; take out the `is_note_name` test: the text file is.
    #[test]
    fn mail_253_a_plain_note_a_check_line_only_and_a_file_that_is_no_note_are_attached_without_a_question() {
        assert!(attaches("Plan.md", b"# Plan\n100 % sure\n`%%code%%`\n".to_vec()));
        assert!(attaches("Plan.md", b"# Plan\n<!-- shale: check 1 sha256-64 x=0123456789abcdef -->\nend\n".to_vec()));
        assert!(attaches("Plan.md", Vec::new()));
        // an Excalidraw drawing has no comments by the scan of the notes
        assert!(attaches("Draw.md", b"---\nexcalidraw-plugin: parsed\n---\n%%\n# Text Elements\n%%\n".to_vec()));
        // not a note by its name
        assert!(attaches("plan.txt", note().into_bytes()));
        assert!(attaches("plan.md.bak", note().into_bytes()));
        assert!(attaches("picture.png", note().into_bytes()));
        assert!(!attaches("PLAN.MD", note().into_bytes()), "any case of .md");
    }

    // spec: MAIL-253, #1491
    // Replace the manual `Debug for Question` by `#[derive(Debug)]` (and `Part` too): the bytes and the text of the parts are printed.
    #[test]
    fn mail_253_the_question_prints_no_text_of_the_note() {
        let q = ask(note().into_bytes());
        let said = format!("{q:?} {:?} {:?}", q.parts, q.reason());
        assert!(!said.contains(SECRET) && !said.contains("hello"), "{said}");
        let unreadable = ask(b"a\0b %%SECRET%%\n".to_vec());
        assert!(!format!("{unreadable:?}").contains(SECRET));
    }

    // spec: MAIL-253, #1491
    // Make `shown_text` return the whole text of the part (`(&p.text, 0)`): the part of 25,000 characters is not cut.
    #[test]
    fn mail_253_a_long_part_is_cut_and_says_how_much_more_there_is() {
        let long = "ä".repeat(25_000);
        let q = ask(format!("%%{long}%%\n").into_bytes());
        let (shown, more) = shown_text(&q.parts[0]);
        assert_eq!(shown.chars().count(), SHOWN_CHARS);
        assert_eq!(more, 25_000 + 4 - SHOWN_CHARS);
        let short = ask(b"%%a%%\n".to_vec());
        assert_eq!(shown_text(&short.parts[0]), ("%%a%%", 0));
        // many parts: the first ones are listed and the rest is counted
        let many = ask("%%a%%\n".repeat(SHOWN_PARTS + 7).into_bytes());
        let (listed, rest) = many.listed();
        assert_eq!((listed.len(), rest), (SHOWN_PARTS, 7));
    }

    // spec: MAIL-253, #1491
    // Take out the `encode(text, enc)? != **att.data` test in `strip`: the copy is offered for a text that is not written back the way it was read; take out the two counts: a note whose counts differ gets one.
    #[test]
    fn mail_253_the_copy_is_refused_when_a_check_does_not_hold() {
        let bytes = note().into_bytes();
        let att = att_from_file("Plan.md", bytes.clone());
        let (text, enc) = read(&bytes).unwrap();
        assert!(strip(&att, &text, enc, 2, 1).is_some());
        assert!(strip(&att, &text, enc, 3, 1).is_none(), "more comments shown than found after the versions are gone");
        assert!(strip(&att, &text, enc, 1, 1).is_none(), "fewer comments shown");
        assert!(strip(&att, &text, enc, 2, 2).is_none(), "another number of versions");
        // the text is not written back as the bytes were: a mark that the bytes do not have
        assert!(strip(&att, &text, Enc::Vault(Some(NoteForm::Utf8Mark)), 2, 1).is_none());
        // a text that is not the bytes
        assert!(strip(&att, &format!("{text}x"), enc, 2, 1).is_none());
    }
}
