//! A contact group picked where an attendee list takes a person (EDIT-481): its people are put in, without those who are there
//! already. What goes into the block is the people groups' (`insert::for_box`); where it goes is the box's (`callout::attendees`).

use super::at_names::in_box;
use super::LinkAssist;
use crate::vault::Vault;
use std::path::Path;

impl LinkAssist {
    /// The block of the people of `group` for the list at line `line` of `text` (the note `note`), without the line `skip`, and what
    /// has to be said about the pick. No block: nothing is to be written.
    pub(super) fn group_pick(&self, vault: &Vault, (note, text): (&Path, &str), group: &Path, (line, skip): (usize, Option<usize>)) -> (Option<String>, Option<String>) {
        let name = group.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let present = in_box(vault, note, text, line, skip);
        let Some(found) = crate::people::groups::insert::for_box(vault, &self.books, group, Some(note), &present) else {
            return (None, Some(crate::i18n::tr("link-at-changed")));
        };
        let mut said = Vec::new();
        if found.block.is_none() && found.already.is_empty() && found.missing.is_empty() {
            said.push(crate::i18n::tr_args("attendees-group-empty", &[("name", name.as_str())]));
        }
        if !found.missing.is_empty() {
            said.push(crate::i18n::tr_args("group-insert-missing", &[("n", found.missing.len().to_string().as_str()), ("names", found.missing.join(", ").as_str())]));
        }
        if !found.already.is_empty() {
            said.push(crate::i18n::tr_args("attendees-group-already", &[("names", found.already.join(", ").as_str())]));
        }
        (found.block, (!said.is_empty()).then(|| said.join(" ")))
    }
}
