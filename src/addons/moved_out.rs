//! A note taken out of the addons folder (ADDON-025, ADR-0058 §6): it stays private by its type, and Shale says so.
//!
//! The folder protects every note below it (the ignore rule, the push check, publishing and the personal-data check, ADDON-019);
//! outside it only the type does (`crate::publish_rules::rules::PRIVATE_TYPES`). A note dragged out keeps its type, so it is still
//! held by the push check and left out of "all notes" when publishing, and the person is told when it happens.

use std::path::{Path, PathBuf};

/// Whether the vault-relative `rel` is the addons folder `addons` or below it (compared as written, `/`).
fn below(addons: &str, rel: &Path) -> bool {
    let a = Path::new(addons);
    !addons.is_empty() && rel.starts_with(a)
}

/// The sentence that tells that notes of a source type stay private, or None. `from` and `to` are what a move or a rename took
/// (a note or a folder), `addons` the vault-relative addons folder, `notes` the moved notes at their new place with their
/// text. Nothing is said for a move inside the addons folder, a move into it, or notes of no private type.
pub fn notice(addons: &str, from: &Path, to: &Path, notes: &[(PathBuf, String)]) -> Option<String> {
    if !below(addons, from) || below(addons, to) {
        return None;
    }
    let mut types: Vec<String> = notes.iter().filter_map(|(_, text)| crate::publish_rules::rules::note_type(text)).filter(|t| crate::publish_rules::rules::PRIVATE_TYPES.contains(&t.as_str())).collect();
    types.sort();
    types.dedup();
    if types.is_empty() {
        return None;
    }
    Some(format!("Moved out of the {addons} folder: the notes of the type {} stay private (not synced or published without your check).", types.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(path: &str, ty: &str) -> (PathBuf, String) {
        (PathBuf::from(path), format!("---\ntype: {ty}\n---\nText\n"))
    }

    // spec: ADDON-025
    #[test]
    fn addon_025_a_note_taken_out_of_the_addons_folder_is_told_to_stay_private_by_its_type() {
        let said = notice("addons", Path::new("addons/Mail/2026/12/A.md"), Path::new("Notes/A.md"), &[note("Notes/A.md", "email")]).unwrap();
        assert!(said.contains("addons") && said.contains("email") && said.contains("private"), "{said}");
        // a folder with several types names each once
        let said = notice("addons", Path::new("addons/Mail"), Path::new("Mail"), &[note("Mail/a.md", "email"), note("Mail/b.md", "email"), note("Mail/c.md", "post")]).unwrap();
        assert!(said.contains("email, post"), "{said}");
    }

    // spec: ADDON-025
    #[test]
    fn addon_025_nothing_is_said_for_a_move_inside_a_move_into_or_a_note_of_no_private_type() {
        let own = [note("Notes/A.md", "meeting")];
        assert_eq!(notice("addons", Path::new("addons/Mail/A.md"), Path::new("addons/Archive/A.md"), &[note("addons/Archive/A.md", "email")]), None, "inside the folder");
        assert_eq!(notice("addons", Path::new("Notes/A.md"), Path::new("addons/Mail/A.md"), &[note("addons/Mail/A.md", "email")]), None, "into the folder");
        assert_eq!(notice("addons", Path::new("Elsewhere/A.md"), Path::new("Notes/A.md"), &[note("Notes/A.md", "email")]), None, "it was not in the folder");
        assert_eq!(notice("addons", Path::new("addons/Clips/A.md"), Path::new("Notes/A.md"), &own), None, "a type nobody holds back");
        assert_eq!(notice("", Path::new("addons/Clips/A.md"), Path::new("Notes/A.md"), &[note("Notes/A.md", "email")]), None, "no usable addons folder");
        // a folder that only shares the start of the name is not the addons folder
        assert_eq!(notice("addons", Path::new("addons-old/A.md"), Path::new("Notes/A.md"), &[note("Notes/A.md", "email")]), None);
    }
}
