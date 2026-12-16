//! A rewrite by the host that is no edit (OWN-013): a link rewrite of a rename, the move of a folder, a property the host sets. The part keeps
//! matching when it matched before.

use super::canon::value;
use super::line::Entry;

/// The entries after a rewrite of a note. `old` and `new` are the parts (id and hashed text) before and after. A part that matched its value
/// before and is in `new` gets the value of its new text; a part that did not match keeps the value it had, so its edit stays an edit; a part
/// that is not in `new` any more loses its entry; a part that is new and has no entry gets none (it is of unknown state). Blocks are no parts
/// and are never in these lists.
pub fn rebase(entries: &[Entry], old: &[(String, String)], new: &[(String, String)]) -> Vec<Entry> {
    new.iter()
        .filter_map(|(id, text)| {
            let e = entries.iter().find(|e| &e.id == id)?;
            let matched = old.iter().find(|(o, _)| o == id).is_some_and(|(_, t)| value(t) == e.value);
            Some(Entry { id: id.clone(), value: if matched { value(text) } else { e.value.clone() } })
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
        let entries = vec![Entry { id: "a".into(), value: value("see [[Old]]") }, Entry { id: "b".into(), value: value("see [[Old]]") }, Entry { id: "c".into(), value: value("x") }];
        let new = [p("a", "see [[New]]"), p("b", "see [[New]], my words"), p("d", "fresh")];
        let out = rebase(&entries, &old, &new);
        assert_eq!(out.len(), 2, "c is gone, d has no value");
        assert_eq!(out[0], Entry { id: "a".into(), value: value("see [[New]]") });
        assert_eq!(out[1], entries[1], "an edited part stays an edit");
        assert_eq!(rebase(&entries, &old, &old), entries[..3].to_vec());
    }
}
