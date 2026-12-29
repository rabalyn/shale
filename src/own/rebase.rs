//! A rewrite by the host that is no edit (OWN-013): a link rewrite of a rename, the move of a folder, a property the host sets. The part keeps
//! matching when it matched before.

use super::canon::value;
use super::line::Entry;

/// The entries after a rewrite of a note. `old` and `new` are the parts (id and hashed text) before and after. A part that matched its value
/// before and is in `new` gets the value of its new text, and **keeps the value the source gave** (#1408): its source value is the one it had, or, when it had none, the value
/// it matched before the rewrite (that was what the source gave), unless the rewrite brought the text back to it (then there is nothing to remember). A part whose text value did
/// not change keeps its entry as it is. A part that did not match keeps its entry whole (value and source value), so its edit stays an edit; a part that is not in `new` any
/// more loses its entry; a part that is new and has no entry gets none (it is of unknown state). Blocks are no parts and are never in these lists.
pub fn rebase(entries: &[Entry], old: &[(String, String)], new: &[(String, String)]) -> Vec<Entry> {
    new.iter()
        .filter_map(|(id, text)| {
            let e = entries.iter().find(|e| &e.id == id)?;
            let matched = old.iter().find(|(o, _)| o == id).is_some_and(|(_, t)| value(t) == e.value);
            let now = value(text);
            if !matched || now == e.value {
                return Some(e.clone());
            }
            let source = e.source.clone().unwrap_or_else(|| e.value.clone());
            Some(Entry { id: id.clone(), source: (source != now).then_some(source), value: now })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(id: &str, t: &str) -> (String, String) {
        (id.to_string(), t.to_string())
    }

    // spec: OWN-013
    #[test]
    fn own_013_a_link_rewrite_keeps_a_matching_part_matching_and_an_edit_an_edit() {
        let old = [p("a", "see [[Old]]"), p("b", "see [[Old]], my words"), p("c", "x")];
        let entries = vec![Entry::new("a", value("see [[Old]]")), Entry::new("b", value("see [[Old]]")), Entry::new("c", value("x"))];
        let new = [p("a", "see [[New]]"), p("b", "see [[New]], my words"), p("d", "fresh")];
        let out = rebase(&entries, &old, &new);
        assert_eq!(out.len(), 2, "c is gone, d has no value");
        assert_eq!(out[0], Entry { source: Some(value("see [[Old]]")), ..Entry::new("a", value("see [[New]]")) }, "the value follows the text and the source value stays");
        assert_eq!(out[1], entries[1], "an edited part stays an edit, whole");
        assert_eq!(rebase(&entries, &old, &old), entries[..3].to_vec());
    }

    // spec: OWN-013
    #[test]
    fn own_013_two_renames_keep_the_first_source_value_and_renamed_back_drops_it() {
        let (t0, t1, t2) = ("see [[A]]", "see [[B]]", "see [[C]]");
        let first = rebase(&[Entry::new("a", value(t0))], &[p("a", t0)], &[p("a", t1)]);
        assert_eq!(first, vec![Entry { source: Some(value(t0)), ..Entry::new("a", value(t1)) }]);
        let second = rebase(&first, &[p("a", t1)], &[p("a", t2)]);
        assert_eq!(second, vec![Entry { source: Some(value(t0)), ..Entry::new("a", value(t2)) }], "the source still gave the first text");
        let back = rebase(&second, &[p("a", t2)], &[p("a", t0)]);
        assert_eq!(back, vec![Entry::new("a", value(t0))], "renamed back: nothing to remember");
        // a rewrite that does not change the text value changes no entry
        assert_eq!(rebase(&second, &[p("a", t2)], &[p("a", t2)]), second);
        // an edited part keeps its source value too, and a rewrite of it keeps both
        let edited = rebase(&first, &[p("a", "see [[B]], my words")], &[p("a", "see [[C]], my words")]);
        assert_eq!(edited, first);
    }
}
