//! The files a note shows that are not there (XWIKI-193): a folder of the vault that is away (a drive, a share), a file that cannot be read, a deleted
//! picture. The plan cannot send them, and a helper that is told nothing takes them for files the note no longer uses and may delete them on the target. So
//! the helper is told their names in the list of files that stay (EXT-200), and the result names each one.

use super::choose::Refused;
use crate::markdown;
use crate::vault::{self, FileKind, Vault};
use std::collections::BTreeSet;
use std::path::Path;

/// The targets of the links and embeds of `text`, the text of the note `rel` as a sink gets it, that name a file which the vault does not have.
pub(super) fn files(vault: &Vault, rel: &Path, text: &str) -> BTreeSet<String> {
    let links = markdown::find_links(text);
    let gone = links.iter().filter(|l| !l.is_outside() && names_a_file(&l.target) && vault.resolve(&l.target, Some(rel)).is_none());
    gone.map(|l| l.target.trim().to_string()).collect()
}

/// Whether a link target that leads nowhere is the name of a file a sink would send: it ends like a file (`.png`, `.mp4`, `.drawio`; up to ten letters or digits), so a link to a note that is
/// not written yet is none, `[[Version 1.2]]` too.
fn names_a_file(target: &str) -> bool {
    let path = Path::new(target.trim());
    let ending = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
    let like_a_file = (1..=10).contains(&ending.len()) && ending.chars().all(|c| c.is_ascii_alphanumeric()) && ending.chars().any(|c| c.is_ascii_alphabetic());
    like_a_file && !target.contains("://") && !target.contains('\0') && vault::kind_of(path) == FileKind::Other
}

/// `file`, which the note `note` shows, is not sent because of `why`, and stays on the target when it is there: said once for the note.
pub(super) fn hold(note: &str, file: String, why: &str, said: &mut Refused) {
    if said.held.insert(file.clone()) {
        said.words.push(format!("{note}: {file} is not sent: {why}"));
    }
}

/// Why a file that a note shows and the vault does not have is not sent.
pub(super) const NOT_THERE: &str = "it is not in the vault now";
