//! A note on its way to a sink (OWN-020, #1396): the check line, the markers of the person's versions and what is between them never leave the vault. The sink's plan is made of
//! what is sent, so the **hash that a push compares with the one of the last push is the hash of the stripped text**: a note whose line changed (an update of its parts that left
//! its text as it was) is no new version of the page, and the person's versions are never part of what was sent.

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
}
