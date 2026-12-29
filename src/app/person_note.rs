//! Person notes of the address books (#1204): a note made in an own address book has no date prefix and has `created:`
//! (PPL-023), and a note moved into one becomes a person note (PPL-024). The flow that makes a person from a missing link is
//! [`super::person_link`].

use super::ShaleApp;
use crate::git::TreeGuard;
use crate::import::people;
use crate::vault::{kind_of, rel_to_string, title_of, FileKind};
use crate::vault_state::BookKind;
use std::path::{Path, PathBuf};

/// What a move into an address book makes of the note (PPL-024): the path it gets, without its date prefix, and the day of the
/// prefix as `created:` (None: the name had no prefix).
pub(super) struct PersonMove {
    pub to: PathBuf,
    pub created: Option<String>,
}

impl ShaleApp {
    /// The address books of kind `own` that a note may be written into, as (name, folder) with the folder trimmed (PPL-001,
    /// PPL-026): a Zammad book is never written (PPL-003, ZAM-060), and a folder that is no safe book folder is left out.
    pub(crate) fn own_books(&self) -> Vec<(String, String)> {
        let trim = |f: &str| f.trim().trim_matches('/').to_string();
        self.vdata.settings.books().into_iter().filter(|b| b.kind == BookKind::Own).map(|b| (b.name, trim(&b.folder))).filter(|(_, f)| crate::vault_state::safe_book_folder(f)).collect()
    }

    /// Is `folder` an own address book or a folder below one (PPL-023)?
    pub(crate) fn in_own_book(&self, folder: &Path) -> bool {
        let folders: Vec<String> = self.own_books().into_iter().map(|(_, f)| f).collect();
        people::in_books(&folder.join("_"), &folders)
    }

    /// `name` (may have folders) for a note made in `folder`: the name as typed when the note goes into an own address book, so the
    /// folder sorts by name (PPL-023), else with the date prefix of CFG-043 ([`ShaleApp::with_date_prefix`]).
    pub(super) fn with_date_prefix_in(&self, folder: &Path, name: &str) -> String {
        let place = name.trim().rsplit_once('/').map_or_else(|| folder.to_path_buf(), |(dir, _)| PathBuf::from(dir));
        if self.in_own_book(&place) {
            return name.trim().to_string();
        }
        self.with_date_prefix(name)
    }

    /// A note just made in an own address book gets `created:` with the time it was made (PPL-023, VAULT-045), so the date a
    /// prefix would have held is kept; a note made elsewhere, a drawing and a note that has `created:` are left as they are.
    pub(super) fn stamp_book_note(&mut self, tree: &TreeGuard, rel: &Path) {
        if kind_of(rel) != FileKind::Note || !self.in_own_book(rel.parent().unwrap_or(Path::new(""))) {
            return;
        }
        let now = crate::note_props::format_timestamp(crate::time::now());
        let Some(v) = self.vault.as_mut() else { return };
        let done = v.edit_note(tree, rel, |text| {
            let has = crate::markdown::front_matter_values(text).iter().any(|(k, _)| k.eq_ignore_ascii_case("created"));
            (!has).then(|| crate::note_props::set_property(text, "created", &now))
        });
        if let Err(e) = done {
            let (name, why) = (rel_to_string(rel), e.to_string());
            self.toast(crate::i18n::tr_args("person-created-failed", &[("name", name.as_str()), ("why", why.as_str())]));
        }
    }

    /// Does moving the note `rel` into the folder `into` make it a person note (PPL-024)? Only a note that comes from outside
    /// the address books and goes into an own one does; a note that is in a book already (a move inside it, or out of a Zammad
    /// book) is moved as before. `Ok(None)`: an ordinary move. `Err`: the name without its prefix is taken in `into`, which the
    /// move says as it does for any name that exists.
    pub(super) fn person_move(&self, rel: &Path, into: &Path) -> Result<Option<PersonMove>, String> {
        let v = self.vault.as_ref().ok_or("no vault")?;
        let is_note = v.file(rel).is_some_and(|f| f.kind == FileKind::Note);
        let all: Vec<String> = self.vdata.settings.book_folders();
        if !is_note || !self.in_own_book(into) || people::in_books(rel, &all) {
            return Ok(None);
        }
        let name = rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let to = into.join(format!("{}.md", title_of(&name)));
        if to != into.join(&name) && v.abs(&to).exists() {
            let folder = if into.as_os_str().is_empty() { crate::i18n::tr("link-make-root") } else { rel_to_string(into) };
            let taken = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            return Err(crate::i18n::tr_args("person-move-taken", &[("folder", folder.as_str()), ("name", taken.as_str())]));
        }
        Ok(Some(PersonMove { to, created: crate::note_props::prefix_created(rel) }))
    }

    /// The note `to` was just moved into an own address book: it becomes a person note, with the keys of the contact card empty
    /// and `created:` from its old date prefix when it has none (PPL-024, [`people::as_person`]). One undo step of the note when it is open. The caller holds the
    /// lock on the vault's files (`tree`): the move and the person note are one hold (SYNC-145).
    pub(super) fn make_person_note(&mut self, tree: &crate::git::TreeGuard, to: &Path, created: Option<&str>) {
        let shown = self.notes.get(to).map(|d| d.text.clone()).or_else(|| self.vault.as_ref().and_then(|v| v.notes.get(to).map(|n| n.text.clone())));
        let Some(shown) = shown else { return };
        let created = created.map(str::to_string);
        if let Err(why) = self.edit_note_text_held(tree, to, &shown, |text| Some(people::as_person(text, created.as_deref()))) {
            self.toast(why);
        }
    }
}
