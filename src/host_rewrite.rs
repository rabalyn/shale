//! A rewrite by the host that is no edit (OWN-013, #1396): a link of a note is pointed at another file (a rename, a move of a folder, the migration of attachments) or a
//! neighbour's `previous` or `next` property is set. The note's check line is kept matching where it matched before the rewrite, so the rewrite neither turns an untouched
//! part into an edited one (which would later cost a block or a copy) nor hides a real edit (`own::rebase` decides). The note's kind is told by the ids in its line:
//! `note` a whole-note proposal, `front` and `body` an import, `m-…` a chat archive. A note of another kind (a layout note needs its layout to be split into parts) or
//! with no line is returned as the rewrite made it.

use crate::own::canon::{unix, uses_crlf, with_ends};
use crate::own::line::{self, attach, Entry, State};
use crate::own::rebase::rebase;

type Parts = fn(&str) -> Vec<(String, String)>;

/// Where a part starts and the parts of a note.
type Splitter = (fn(&str) -> bool, Parts);

/// The way to split a note of the kind the ids name: where a part starts and the parts.
fn kind(entries: &[Entry]) -> Option<Splitter> {
    let ids = |f: &dyn Fn(&str) -> bool| !entries.is_empty() && entries.iter().all(|e| f(&e.id));
    if ids(&|i| i == "note") {
        Some((crate::extension::services::whole::is_part_start, crate::extension::services::whole::parts))
    } else if ids(&|i| i == crate::import::own_text::FRONT || i == crate::import::own_text::BODY) {
        Some((crate::import::own_text::is_start, crate::import::own_text::parts))
    } else if ids(&|i| i.starts_with("m-")) {
        Some((crate::chat::archive::owned::is_part_start, crate::chat::archive::owned::parts))
    } else {
        None
    }
}

/// `new`, the text of the note `old` after a rewrite by the host, with the check line rebased onto it. `new` itself when the note has no line the rule can use or the rewrite
/// changed no part.
pub fn rewritten(old: &str, new: &str) -> String {
    if !new.contains("shale: check") {
        return new.to_string();
    }
    let (o, n) = (unix(old), unix(new));
    let State::Entries(entries) = line::take(&n, &|_| false).state else { return new.to_string() };
    let Some((is_start, parts)) = kind(&entries) else { return new.to_string() };
    let (to, tn) = (line::take(&o, &is_start), line::take(&n, &is_start));
    // the rewrite left the line alone: if it is not the same line, something else is going on and the note stays as it is
    let (State::Entries(before), State::Entries(after)) = (&to.state, &tn.state) else { return new.to_string() };
    if before != after {
        return new.to_string();
    }
    let rebased = rebase(after, &parts(&to.text), &parts(&tn.text));
    if rebased == *after {
        return new.to_string();
    }
    with_ends(&attach(&tn.text, &rebased), uses_crlf(new))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::own::canon::value;

    fn whole(link: &str) -> String {
        let body = format!("# T\n\nsee [[{link}]]");
        crate::own::line::attach(&format!("---\nsource: \"x\"\n---\n{body}\n"), &[Entry { id: "note".into(), value: value(&body) }])
    }

    // spec: OWN-013
    #[test]
    fn own_013_a_rewritten_link_moves_the_value_of_an_untouched_part_and_not_that_of_an_edited_one() {
        let (old, new) = (whole("Old"), whole("Old").replace("[[Old]]", "[[New]]"));
        let fixed = rewritten(&old, &new);
        assert_eq!(fixed, whole("New"), "the value follows the text");
        // an edited part: the value stays what Shale wrote, so it is still an edit
        let edited = old.replace("see", "my words, see");
        let after = rewritten(&edited, &edited.replace("[[Old]]", "[[New]]"));
        assert_eq!(after.lines().last(), old.lines().last(), "{after}");
    }

    // spec: OWN-013
    #[test]
    fn own_013_a_note_without_a_line_a_foreign_line_and_a_kind_that_is_not_known_come_back_as_the_rewrite_made_them() {
        let (old, new) = ("a [[Old]]\n", "a [[New]]\n");
        assert_eq!(rewritten(old, new), new);
        let other = "x\n<!-- shale: check 1 sha256-64 f:title=0000000000000000 -->\n";
        assert_eq!(rewritten(other, &other.replace('x', "y")), other.replace('x', "y"));
        let foreign = whole("Old").replace("check 1", "check 2");
        assert_eq!(rewritten(&foreign, &foreign.replace("Old", "New")), foreign.replace("Old", "New"));
    }
}
