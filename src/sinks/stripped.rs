//! A note on its way to a sink (OWN-020, #1396, #1460): the check line, the markers of the person's versions and what is between them, and the comments (`%%…%%`, `<!-- … -->`,
//! EDIT-154) never leave the vault. [`gate`] is the one place that makes the text a sink may read, applied once to a note's original text; the sink's plan is made of
//! what is sent, so the **hash that a push compares with the one of the last push is the hash of the gated text**: a note whose line changed (an update of its parts that left
//! its text as it was) is no new version of the page, and neither the person's versions nor a comment are ever part of what was sent. After the gate the strict scan
//! ([`marked`] text) finds no comment in the text and none that is open.

/// What a sink may read of a note.
#[derive(Debug, PartialEq, Eq)]
pub struct Gated {
    /// The text without the check line, the person's versions and the comments (their line breaks stay).
    pub text: String,
    /// How many of the person's versions were left out.
    pub left: usize,
}

/// The characters tried, in turn, as the mark of [`marked`]: private use area, which a note has no reason to hold.
const MARKS: [char; 8] = ['\u{E000}', '\u{E001}', '\u{E002}', '\u{E003}', '\u{E004}', '\u{E005}', '\u{E006}', '\u{E007}'];

/// A mark character that `text` does not hold, or none.
fn free_mark(text: &str) -> Option<char> {
    MARKS.into_iter().find(|m| !text.contains(*m))
}

/// `text` as the scan of the comments is to read it for a sink (#1460): the scan leaves Shale's own markers (`<!-- shale… -->`, `<!-- dataflow:… -->`) as text, but a sink
/// has no use for any HTML comment except a thesis marker (a line that, trimmed, is exactly one of the five of `pdf::blocks::Marker`, see `export_prep::is_thesis_marker`, which the tree builder drops with its
/// warning). So `mark`, a character that is not white space and not in `text`, is put right after every `<!--` whose text starts with `shale`, `/shale` or `dataflow:` (blanks
/// skipped, case ignored) unless its line is such a marker: the scan then sees an ordinary comment, and [`unmarked`] takes the marks away again where they are left (in
/// code). Byte offsets shift, line numbers do not. One scan with today's rules and the stricter one of #1461 reads this text alike.
fn marked(text: &str, mark: char) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        if !line.contains("<!--") || crate::markdown::export_prep::is_thesis_marker(line.trim()) {
            out.push_str(line);
            continue;
        }
        let mut rest = line;
        while let Some(at) = rest.find("<!--") {
            let (head, tail) = rest.split_at(at + 4);
            out.push_str(head);
            // (`<!-- /shale: mine -->`, the closing marker of a version, is read as a marker by the scan of #1461)
            let low = tail.trim_start().to_ascii_lowercase();
            let inner = low.strip_prefix('/').map_or(low.as_str(), str::trim_start);
            if inner.starts_with("shale") || inner.starts_with("dataflow:") {
                out.push(mark);
            }
            rest = tail;
        }
        out.push_str(rest);
    }
    out
}

/// `text` without the `mark`s that [`marked`] put in.
fn unmarked(text: &str, mark: char) -> String {
    text.chars().filter(|c| *c != mark).collect()
}

/// The text as [`marked`] makes it for the scan, and its mark: for the tests of the postcondition of [`gate`] (no comment is left, none is open).
#[cfg(test)]
pub(crate) fn scan_view(text: &str) -> Option<(String, char)> {
    let mark = free_mark(text)?;
    Some((marked(text, mark), mark))
}

/// Why a text cannot be made free of comments.
enum Refusal {
    /// A comment that starts with this sign is never closed.
    Open(&'static str),
    /// A comment holds a `<!--` that its own end does not close: it ends at the first `-->` (or `%%`), so what follows is visible text of what the person meant as private.
    Holds,
    /// Every mark character is in the text.
    NoMark,
}

/// The start of the first comment of `text` (as `find` reads it) that holds a `<!--` with no `-->` behind it inside the same comment
/// ([`comments::opener_left`], which says why): `%% a <!-- b %% PRIVATE -->` leaves ` PRIVATE -->` as text. A marker of the program does not count as an exception: `<!-- a`,
/// a thesis marker line, `PRIVATE -->` is such a comment too. `comments::notices` says the same of an export, which is only warned (#1461); a sink does not send what it
/// cannot tell (#1460), and a chat message sends nothing of it either (`comments::in_message`, #1485).
fn holds_opener(text: &str) -> Option<usize> {
    crate::markdown::comments::find(text).into_iter().find(|r| crate::markdown::comments::opener_left(&text[r.clone()]).is_some()).map(|r| r.start)
}

/// `text` without any comment: [`marked`], then rounds of `unclosed` (a sign that never closes refuses) and `strip`, **marking again after each strip**, until nothing changes.
/// A round may expose what an earlier one hid (a backtick inside one comment makes the next look like code, and is gone after the strip), and it may join text into a new
/// marker-like comment (`<!%%x%%-- shale -->` is `<!-- shale -->` once `%%x%%` is out), which only a new mark makes an ordinary comment. A sign that is marked gets no second
/// mark (the text after `<!--` then starts with the mark, not with `shale`), so marking is idempotent. It ends: a round that takes a comment out removes at least its four
/// characters (`%%%%`) and adds at most one mark for the one `<!--` that can form across the join, a round that takes nothing out adds none and so changes nothing.
/// Each round also refuses a comment that holds a `<!--` with no `-->` behind it inside the same comment ([`holds_opener`]; a join can form one). Afterwards the strict scan
/// finds no comment, none open and none that holds another in the result.
fn strict(text: &str) -> Result<String, Refusal> {
    let mark = free_mark(text).ok_or(Refusal::NoMark)?;
    let mut cur = marked(text, mark);
    loop {
        if let Some((_, sign)) = crate::markdown::comments::unclosed(&cur) {
            return Err(Refusal::Open(sign));
        }
        if holds_opener(&cur).is_some() {
            return Err(Refusal::Holds);
        }
        let next = marked(&crate::markdown::comments::strip(&cur), mark);
        if next == cur {
            return Ok(unmarked(&cur, mark));
        }
        cur = next;
    }
}

/// One front-matter value without its comments, or none when a sign in it never closes (the caller leaves the value out and says which key): the same rule as [`gate`]
/// for the body, since `find` does not look into the front matter.
pub fn value(text: &str) -> Option<String> {
    strict(text).ok().map(|v| v.trim().to_string())
}

/// The note with the lines that are private to the person (their versions, the check line whole or cut) made empty, so that a line number of it is the line of the original
/// note: a comment inside a version is theirs and is never asked about.
fn kept_lines(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let private = if crate::own::output::mentions_marker(text) { crate::own::output::private_lines(text) } else { vec![false; lines.len()] };
    lines.iter().zip(private).map(|(l, p)| if p || crate::own::line::is_cut(l) { "" } else { *l }).collect::<Vec<_>>().join("\n")
}

/// The note as it was stored, for the line of a footnote that [`super::footnotes`] names: the person's versions and the check line emptied ([`kept_lines`]) and the
/// comments taken out (`comments::strip`), every line staying where it was, and no byte order mark (the gate reads none, and a mark moves no line).
pub(super) fn comment_free_lines(text: &str) -> String {
    crate::markdown::comments::strip(&kept_lines(without_bom(text))).into_owned()
}

/// The line, 1 based, of the original note that `find_line` names in the note's text as the scan reads it (marked, the person's versions and check lines emptied): none when
/// the original has none (a glued check line shifts the lines, a join may form it only in a later round).
fn line_in_original(text: &str, find_line: impl Fn(&str) -> Option<usize>) -> Option<usize> {
    let kept = kept_lines(text);
    let mark = free_mark(&kept)?;
    find_line(&marked(&kept, mark))
}

/// `text` without one leading byte order mark: `front_matter_lines` compares the first line with `---`, so with the mark a note has no front matter for the readers, and its
/// properties, their YAML comments too, would be page text. The gate reads, and every line number of its words counts, the text without it; nothing is changed in the vault.
fn without_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

/// Whether the front matter of `text` is the one of a drawing of the Excalidraw plugin (`excalidraw-plugin`): `comments::find` reads no comment in such a file, whose own `%%`
/// lines belong to the drawing, so the gate cannot tell what is private in it. The test of `find`, kept here because the scan is not changed for #1460.
fn is_excalidraw(text: &str) -> bool {
    let front = crate::markdown::front_matter_lines(text);
    crate::markdown::lines_with_offsets(text).iter().take(front).any(|(_, l)| l.trim_start().starts_with("excalidraw-plugin"))
}

/// The line, 1 based, of the first line of the front matter of `text` that holds `%%` or `<!--`: the file form sends the front matter as it is, without rewriting any YAML, so
/// such a note is not sent in that form.
fn front_matter_sign(text: &str) -> Option<usize> {
    let front = crate::markdown::front_matter_lines(text);
    text.split('\n').take(front).position(|l| l.contains("%%") || l.contains("<!--")).map(|p| p + 1)
}

/// The words for a note whose front matter holds a comment sign, for the file form.
fn front_matter_words(line: usize) -> String {
    format!("line {line} of its properties has %% or <!--, which Shale cannot take out of a note it sends as its file: write the comment in the text of the note, or send the note in the block form")
}

/// The text of a note that a sink may read in the tree form: [`gate_text`], and the YAML comments of its front matter (`title: x # private`) cut off as the tree reads its
/// values (`markdown::without_yaml_comments`): the tree is made of this text, and a tree that is not valid sends it whole as one protected block, so no comment of the
/// properties may be in it (XWIKI-190). The file form ([`gate_file`]) sends the front matter as it is.
pub fn gate(text: &str) -> Result<Gated, String> {
    gate_text(text).map(|g| Gated { text: crate::markdown::without_yaml_comments(&g.text), left: g.left })
}

/// The text of a note without what is private: first the check line and the person's versions (OWN-020), then the comments (EDIT-154), all of them (see [`marked`]). `Err` with
/// the words for the person when the note is not to be sent: it is a drawing of the Excalidraw plugin, a marker of a version has no partner (Shale cannot tell what is private) or
/// a comment is never closed (the rest of the note may be meant as private).
fn gate_text(text: &str) -> Result<Gated, String> {
    let text = without_bom(text);
    if is_excalidraw(text) {
        return Err("it is a drawing of the Excalidraw plugin, not a note: its text is the drawing's data".to_string());
    }
    let (own, left) = if crate::own::output::mentions_marker(text) {
        match crate::own::output::strip_for_export(text) {
            Ok(x) => x,
            Err(e) => return Err(format!("line {} has a marker of your version without its partner, so Shale cannot tell what is private", e.line)),
        }
    } else {
        (text.to_string(), 0)
    };
    match strict(&own) {
        // a link to a calendar event is nothing for the other side: its words go (CAL-056)
        Ok(text) => Ok(Gated { text: crate::event_link::drop_links(&text).into_owned(), left }),
        Err(Refusal::Open(sign)) => {
            let at = line_in_original(text, |t| crate::markdown::comments::unclosed(t).map(|(line, _)| line)).map(|l| format!(" in line {l}")).unwrap_or_default();
            Err(format!("the comment that starts with {sign}{at} is never closed, so Shale cannot tell what is private: close it, or put the sign in code"))
        }
        Err(Refusal::Holds) => {
            let at = line_in_original(text, |t| holds_opener(t).map(|at| t[..at].matches('\n').count() + 1)).map(|l| format!(" in line {l}")).unwrap_or_default();
            Err(format!("the comment that starts{at} holds a “<!--” that nothing closes inside it, so Shale cannot tell where its private text ends: close each “<!--” with “-->”, or put the sign in code"))
        }
        Err(Refusal::NoMark) => Err("the note uses every character that Shale needs to tell its comments from code, so it cannot tell what is private".to_string()),
    }
}

/// [`gate_text`] for a sink that is sent a note as its file (`note_form = "markdown"`): the front matter goes out as it is, so a note whose properties hold `%%` or `<!--` is refused
/// with the line (no YAML is rewritten).
pub fn gate_file(text: &str) -> Result<Gated, String> {
    let text = without_bom(text);
    let gated = gate_text(text)?;
    match front_matter_sign(text) {
        Some(line) => Err(front_matter_words(line)),
        None => Ok(gated),
    }
}

/// What a plan says of the versions left out of a note.
pub fn words(left: usize) -> Option<String> {
    crate::markdown::export_prep::left_out_words(left, "sent")
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: OWN-020
    #[test]
    fn own_020_a_note_with_a_line_or_a_block_is_sent_without_them_and_one_without_is_sent_as_it_is() {
        let plain = "# T\n\ntext\n";
        assert_eq!(gate(plain).unwrap().text, plain, "a note without any is the same text");
        let with = format!("{plain}\n<!-- shale: mine -->\nmy version\n<!-- /shale: mine -->\n\n<!-- shale: check 1 sha256-64 a=0123456789abcdef -->\n");
        let g = gate(&with).unwrap();
        assert_eq!((g.text.as_str(), g.left), (plain, 1));
        // only the line changed: the same text as the note without it, so a push sees no new version
        let other = with.replace("0123456789abcdef", "fedcba9876543210");
        assert_eq!(gate(&with).unwrap().text, gate(&other).unwrap().text);
        assert!(gate("a\n<!-- shale: mine -->\nSECRET\n").is_err(), "a marker without a partner: nothing is sent");
        assert_eq!(words(2).as_deref(), Some("2 of your versions were not sent"));
    }

    // spec: EXT-159
    #[test]
    fn ext_159_the_gate_takes_out_versions_and_comments_and_refuses_what_it_cannot_judge() {
        let plain = "# T\n\na  b\n";
        let note = "# T\n\na %%SECRET%% b\n\n<!-- shale: mine -->\nmine %%IN VERSION\n<!-- /shale: mine -->\n\n<!-- shale: check 1 sha256-64 a=0123456789abcdef -->\n";
        let g = gate(note).unwrap();
        assert_eq!((g.text.trim_end(), g.left), (plain.trim_end(), 1), "{g:?}");
        assert!(!g.text.contains("SECRET") && !g.text.contains("VERSION"));
        // a comment alone on its lines leaves their breaks
        assert_eq!(gate("a\n<!-- X\nY -->\nb\n").unwrap().text, "a\n\n\nb\n");
        // a note without any is the same text and says no comment was taken out
        assert_eq!(gate(plain).unwrap(), Gated { text: plain.into(), left: 0 });
        // the line is the line of the original, also after a block of the person's
        let after = "a\n<!-- shale: mine -->\nx\ny\n<!-- /shale: mine -->\nz %% never closed\n";
        let why = gate(after).unwrap_err();
        assert!(why.contains("line 6") && why.contains("%%"), "{why}");
        let why = gate("a\n\nb <!-- never\n").unwrap_err();
        assert!(why.contains("line 3") && why.contains("<!--"), "{why}");
        // a comment that is only open inside a version of the person is theirs
        assert!(gate("a\n<!-- shale: mine -->\n%% open\n<!-- /shale: mine -->\nb\n").is_ok());
        // a note whose only comment is in a version
        assert_eq!(gate("a\n<!-- shale: mine -->\n%%x%%\n<!-- /shale: mine -->\n").unwrap().left, 1);
        assert!(gate("a `%%` b\n```\n%% x\n```\n").is_ok(), "signs in code are text");
    }
}
