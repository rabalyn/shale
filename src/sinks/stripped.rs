//! A note on its way to a sink (OWN-020, #1396, #1460): the check line, the markers of the person's versions and what is between them, and the comments (`%%…%%`, `<!-- … -->`,
//! EDIT-154) never leave the vault. [`gate`] is the one place that makes the text a sink may read, applied once to a note's original text; the sink's plan is made of
//! what is sent, so the **hash that a push compares with the one of the last push is the hash of the gated text**: a note whose line changed (an update of its parts that left
//! its text as it was) is no new version of the page, and neither the person's versions nor a comment are ever part of what was sent.

/// What a sink may read of a note.
#[derive(Debug, PartialEq, Eq)]
pub struct Gated {
    /// The text without the check line, the person's versions and the comments (their line breaks stay).
    pub text: String,
    /// How many of the person's versions were left out.
    pub left: usize,
    /// Whether a comment was taken out (a note without one may be sent as its file).
    pub comments: bool,
}

/// The note with the lines of its versions made empty, so that a line number of it is the line of the original note: a comment inside a version of the person is theirs and is never asked about.
fn without_versions(text: &str) -> String {
    let mut lines: Vec<&str> = text.split('\n').collect();
    if crate::own::output::mentions_marker(text) {
        for (open, close) in crate::own::output::pairs(&lines).unwrap_or_default() {
            lines[open..=close].iter_mut().for_each(|l| *l = "");
        }
    }
    lines.join("\n")
}

/// The text of a note that a sink may read: first the check line and the person's versions (OWN-020), then the comments (EDIT-154). `Err` with the words for the person when the
/// note is not to be sent: a marker of a version has no partner (Shale cannot tell what is private) or a comment is never closed (the rest of the note may be meant as private).
pub fn gate(text: &str) -> Result<Gated, String> {
    let (own, left) = if crate::own::output::mentions_marker(text) {
        match crate::own::output::strip_for_export(text) {
            Ok(x) => x,
            Err(e) => return Err(format!("line {} has a marker of your version without its partner, so Shale cannot tell what is private", e.line)),
        }
    } else {
        (text.to_string(), 0)
    };
    if let Some((line, sign)) = crate::markdown::comments::unclosed(&without_versions(text)) {
        return Err(format!("the comment that starts with {sign} in line {line} is never closed, so Shale cannot tell what is private: close it, or put the sign in code"));
    }
    let plain = crate::markdown::comments::strip(&own);
    let comments = plain != own;
    Ok(Gated { text: plain.into_owned(), left, comments })
}

/// The bytes of a note that a sink in the file form is sent, with how many of the person's versions were left out; `Ok(None)` when the note holds neither a line nor a block (the
/// file is sent as it is, by its path and its own hash). `Err` with the words for the person when a marker has no partner: **the note is not sent** (OWN-020).
pub fn bytes(text: &str) -> Result<Option<(Vec<u8>, usize)>, String> {
    if !crate::own::output::mentions_marker(text) {
        return Ok(None);
    }
    match crate::own::output::strip_for_export(text) {
        Ok((own, left)) => Ok((own != text).then(|| (own.into_bytes(), left))),
        Err(e) => Err(format!("line {} has a marker of your version without its partner, so Shale cannot tell what is private", e.line)),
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
        assert_eq!(bytes(plain), Ok(None));
        let with = format!("{plain}\n<!-- shale: mine -->\nmy version\n<!-- /shale: mine -->\n\n<!-- shale: check 1 sha256-64 a=0123456789abcdef -->\n");
        let (b, left) = bytes(&with).unwrap().unwrap();
        assert_eq!((String::from_utf8(b).unwrap().as_str(), left), (plain, 1));
        // only the line changed: the same bytes as the note without it, so a push sees no new version
        let other = with.replace("0123456789abcdef", "fedcba9876543210");
        assert_eq!(bytes(&with).unwrap().unwrap().0, bytes(&other).unwrap().unwrap().0);
        assert!(bytes("a\n<!-- shale: mine -->\nSECRET\n").is_err(), "a marker without a partner: nothing is sent");
        assert_eq!(words(2).as_deref(), Some("2 of your versions were not sent"));
    }

    // spec: EXT-159
    #[test]
    fn ext_159_the_gate_takes_out_versions_and_comments_and_refuses_what_it_cannot_judge() {
        let plain = "# T\n\na  b\n";
        let note = "# T\n\na %%SECRET%% b\n\n<!-- shale: mine -->\nmine %%IN VERSION\n<!-- /shale: mine -->\n\n<!-- shale: check 1 sha256-64 a=0123456789abcdef -->\n";
        let g = gate(note).unwrap();
        assert_eq!((g.text.trim_end(), g.left, g.comments), (plain.trim_end(), 1, true), "{g:?}");
        assert!(!g.text.contains("SECRET") && !g.text.contains("VERSION"));
        // a comment alone on its lines leaves their breaks
        assert_eq!(gate("a\n<!-- X\nY -->\nb\n").unwrap().text, "a\n\n\nb\n");
        // a note without any is the same text and says no comment was taken out
        assert_eq!(gate(plain).unwrap(), Gated { text: plain.into(), left: 0, comments: false });
        // the line is the line of the original, also after a block of the person's
        let after = "a\n<!-- shale: mine -->\nx\ny\n<!-- /shale: mine -->\nz %% never closed\n";
        let why = gate(after).unwrap_err();
        assert!(why.contains("line 6") && why.contains("%%"), "{why}");
        let why = gate("a\n\nb <!-- never\n").unwrap_err();
        assert!(why.contains("line 3") && why.contains("<!--"), "{why}");
        // a comment that is only open inside a version of the person is theirs
        assert!(gate("a\n<!-- shale: mine -->\n%% open\n<!-- /shale: mine -->\nb\n").is_ok());
        // a note whose only comment is in a version
        assert!(!gate("a\n<!-- shale: mine -->\n%%x%%\n<!-- /shale: mine -->\n").unwrap().comments);
        assert!(gate("a `%%` b\n```\n%% x\n```\n").is_ok(), "signs in code are text");
    }
}
