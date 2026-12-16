//! The hook of the sync for the person's own text (OWN-025, #1396): a note that both devices changed, in different parts, conflicts in git only at its last line, the check
//! line. [`resolved`] merges the two versions by `own::merge::note` so that no conflict copy is made for it; it is the whole of the sync's part, the merge itself is pure.

/// The merged note for a conflicted path, or None when it is not settled (the sync then writes the copy as before): the bytes are no text, or `own::merge::note` does not
/// settle them (a foreign, damaged or missing line on a side, text changed in the same place).
pub(super) fn resolved(path: &str, base: Option<&[u8]>, ours: &[u8], theirs: &[u8]) -> Option<Vec<u8>> {
    if !path.to_ascii_lowercase().ends_with(".md") {
        return None;
    }
    // the byte order mark is no part of the text that is merged: the merged note has it when our side has it, whatever the other side and the base have (#1479)
    let base = match base {
        Some(b) => Some(crate::vault::split_mark(b)?.1),
        None => None,
    };
    let (marked, ours) = crate::vault::split_mark(ours)?;
    let merged = crate::own::merge::note(base, ours, crate::vault::split_mark(theirs)?.1)?;
    crate::vault::encode_note(&merged, marked.then_some(crate::vault::NoteForm::Utf8Mark)).ok().map(std::borrow::Cow::into_owned)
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
    /// A note of four parts with the check line, as the merge tests of `own::merge` build it.
    fn doc(texts: &[&str]) -> String {
        use crate::own::{
            canon::value,
            line::{attach, Entry},
        };
        let parts: Vec<String> = texts.iter().enumerate().map(|(i, t)| format!("p{i} {t}")).collect();
        let entries: Vec<Entry> = parts.iter().enumerate().map(|(i, p)| Entry { id: format!("p{i}"), value: value(p) }).collect();
        attach(&format!("{}\n", parts.join("\n\n")), &entries)
    }

    // spec: OWN-025, DATA-026
    #[test]
    fn data_026_the_merged_note_has_the_byte_order_mark_when_our_side_has_it_whatever_the_other_side_and_the_base_have() {
        let base = doc(&["a", "b", "c", "d"]);
        let ours = base.replace("p0 a", "p0 a2");
        let theirs = base.replace("p3 d", "p3 d, mine");
        let plain = resolved("x.md", Some(base.as_bytes()), ours.as_bytes(), theirs.as_bytes()).expect("different parts are merged");
        assert!(!plain.starts_with("\u{feff}".as_bytes()), "no mark on any side: none");
        let marked = |s: &str| format!("\u{feff}{s}").into_bytes();
        // the break: in `resolved` read the sides with `std::str::from_utf8` again: a side with the mark makes the text of its first line differ (or the mark is lost)
        for (b, o, t, mark) in [(false, true, true, true), (true, true, true, true), (false, true, false, true), (false, false, true, false), (true, false, false, false), (true, false, true, false)] {
            let side = |text: &str, with: bool| if with { marked(text) } else { text.as_bytes().to_vec() };
            let merged = resolved("x.md", Some(&side(&base, b)), &side(&ours, o), &side(&theirs, t)).unwrap_or_else(|| panic!("merged: base {b} ours {o} theirs {t}"));
            assert_eq!(merged.starts_with("\u{feff}".as_bytes()), mark, "base {b} ours {o} theirs {t}");
            assert_eq!(merged.windows(3).filter(|w| *w == "\u{feff}".as_bytes()).count(), usize::from(mark), "one mark at most");
            let rest = if mark { &merged[3..] } else { &merged[..] };
            assert_eq!(rest, &plain[..], "the text is the same merge, base {b} ours {o} theirs {t}");
        }
        // no ancestor: both added the note
        assert_eq!(resolved("x.md", None, &marked(&base), base.as_bytes()), Some(marked(&base)));
    }

    // spec: OWN-025, DATA-008, #1487
    #[test]
    fn data_008_a_merge_that_would_write_a_nul_is_not_settled_and_the_sync_writes_the_copy() {
        let base = doc(&["a", "b", "c", "d"]);
        let ours = base.replace("p0 a", "p0 a\0");
        let theirs = base.replace("p3 d", "p3 d, mine");
        // the break: in `vault::encode_note` take out `check_note_text(text)?`: the merged bytes hold a NUL and are written as the note
        assert_eq!(resolved("x.md", Some(base.as_bytes()), ours.as_bytes(), theirs.as_bytes()), None);
        // the same merge without the NUL is settled, so the answer above is the NUL's
        assert!(resolved("x.md", Some(base.as_bytes()), base.replace("p0 a", "p0 a2").as_bytes(), theirs.as_bytes()).is_some());
    }
}
