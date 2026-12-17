//! The hook of the sync for the person's own text (OWN-025, #1396): a note that both devices changed, in different parts, conflicts in git only at its last line, the check
//! line. [`resolved`] merges the two versions by `own::merge::note` so that no conflict copy is made for it; it is the whole of the sync's part, the merge itself is pure.

/// The merged note for a conflicted path, or None when it is not settled (the sync then writes the copy as before): the bytes are no text, or `own::merge::note` does not
/// settle them (a foreign, damaged or missing line on a side, text changed in the same place).
pub(super) fn resolved(path: &str, base: Option<&[u8]>, ours: &[u8], theirs: &[u8]) -> Option<Vec<u8>> {
    if !path.to_ascii_lowercase().ends_with(".md") {
        return None;
    }
    let base = match base {
        Some(b) => Some(std::str::from_utf8(b).ok()?),
        None => None,
    };
    crate::own::merge::note(base, std::str::from_utf8(ours).ok()?, std::str::from_utf8(theirs).ok()?).map(String::into_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: OWN-025
    #[test]
    fn own_025_only_a_note_of_utf8_text_is_merged() {
        let note = "a\n\nb\n";
        assert_eq!(resolved("x.png", None, note.as_bytes(), note.as_bytes()), None);
        assert_eq!(resolved("x.md", None, &[0xff, 0xfe], note.as_bytes()), None);
        assert_eq!(resolved("x.md", Some(&[0xff]), note.as_bytes(), note.as_bytes()), None);
    }
}
