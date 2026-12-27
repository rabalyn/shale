//! What the personal-data check knows of the vault, kept from one sync to the next (SYNC-244, #1665): the names and addresses of the known contacts and the files that notes
//! link. Both come from one opening of the vault. **No verdict is kept**: every file is judged again each time, by its content now, the rules now and the approvals now; only
//! this list is reused, and only while everything it was made from is shown to be the same. In memory only, never written anywhere; a new build of Shale starts with none.
//!
//! What it was made from, and how each part is shown to be unchanged:
//! - the folders, links and files of the vault and the stamp of every note ([`crate::vault::print_of_disk`]: a walk that reads no file);
//! - the content of a note whose stamp is too fresh to vouch for it (changed within [`SETTLED`]) or that could not be read: read again and compared;
//! - the folders of the rules, the address book folders of the settings and the limit of the list.
//!
//! Only on Unix, where a stamp has the change time that no program can set back. Elsewhere the vault is opened every time.

use super::guard::Links;
use crate::personal_data::Known;
use crate::vault::{FileStamp, Vault};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

/// A stamp older than this vouches for the content of its file (the coarsest clock of a file system in use is 2 s).
const SETTLED: Duration = Duration::from_secs(2);

/// What a sync judges files with.
pub(super) struct Index {
    pub(super) known: Known,
    pub(super) links: Links,
}

/// What the list depends on besides the files.
#[derive(Clone, PartialEq, Eq)]
struct Rules {
    vault: PathBuf,
    folders: Vec<String>,
    books: Vec<String>,
    limit: usize,
}

struct Memo {
    rules: Rules,
    print: Vec<u8>,
    index: Arc<Index>,
    /// the notes whose content is compared before the list is used again, with the digest of the text that was used; None: it could not be read
    unsure: Vec<(PathBuf, Option<Vec<u8>>)>,
}

static MEMOS: Mutex<Vec<Memo>> = Mutex::new(Vec::new());

#[cfg(test)]
thread_local! {
    /// How often the vault was opened on this thread, how many notes those openings read, and how many notes were read to compare them.
    pub(crate) static WORK: std::cell::Cell<(usize, usize, usize)> = const { std::cell::Cell::new((0, 0, 0)) };
}

#[cfg(test)]
fn count(opens: usize, read: usize, compared: usize) {
    WORK.with(|w| {
        let (o, r, c) = w.get();
        w.set((o + opens, r + read, c + compared));
    });
}

/// The list for this vault and these folders of the rules: the one of before when nothing it was made from changed, else made from one opening of the vault. None when the vault
/// cannot be opened.
pub(super) fn index(vault: &Path, folders: &[String]) -> Option<Arc<Index>> {
    let settings = crate::vault_state::VaultData::load(vault).0.settings;
    let rules = Rules { vault: vault.to_path_buf(), folders: folders.to_vec(), books: settings.book_folders(), limit: crate::personal_data::KnownSource::limit() };
    let kept = {
        let mut memos = MEMOS.lock().unwrap_or_else(PoisonError::into_inner);
        memos.iter().position(|m| m.rules.vault == rules.vault).map(|at| memos.swap_remove(at))
    };
    if let Some(memo) = kept.filter(|m| m.rules == rules).and_then(still_good) {
        let index = Arc::clone(&memo.index);
        keep(memo);
        return Some(index);
    }
    // (taken before the vault is read: what is written from here on is younger than this)
    let since = SystemTime::now().checked_sub(SETTLED)?;
    let opened = Vault::open(vault).ok()?;
    #[cfg(test)]
    count(1, opened.notes.len(), 0);
    let index = Arc::new(Index { known: Known::of_vault(&opened, &settings), links: Links::of(&opened, folders) });
    if let Some(print) = opened.print_of_index().filter(|_| cfg!(unix)) {
        let unsure = opened
            .notes
            .iter()
            .filter_map(|(p, n)| if n.unreadable.is_some() { Some((p.clone(), None)) } else { n.mtime.is_some_and(|s| s.changed_since(since)).then(|| (p.clone(), Some(crate::digest::sha256(n.text.as_bytes())))) })
            .collect();
        keep(Memo { rules, print, index: Arc::clone(&index), unsure });
    }
    Some(index)
}

/// The vault of a snapshot, kept open (SYNC-246): a save changes a note every time, so [`index`] would read the whole vault for every snapshot.
struct Live {
    rules: Rules,
    vault: Vault,
    generation: u64,
    index: Arc<Index>,
}

static LIVE: Mutex<Vec<Live>> = Mutex::new(Vec::new());

/// The index for a snapshot: the first call opens the vault, every later one reads only the notes whose stamp changed. Weaker than [`index`] where a stamp does not
/// vouch for a file: a change it misses is still found by the check before the push, which stops it.
pub(super) fn current(vault: &Path, folders: &[String]) -> Option<Arc<Index>> {
    let settings = crate::vault_state::VaultData::load(vault).0.settings;
    let rules = Rules { vault: vault.to_path_buf(), folders: folders.to_vec(), books: settings.book_folders(), limit: crate::personal_data::KnownSource::limit() };
    let build = |v: &Vault| Arc::new(Index { known: Known::of_vault(v, &settings), links: Links::of(v, folders) });
    let kept = {
        let mut live = LIVE.lock().unwrap_or_else(PoisonError::into_inner);
        live.iter().position(|l| l.rules.vault == rules.vault).map(|at| live.swap_remove(at))
    };
    let live = match kept.filter(|l| l.rules == rules) {
        Some(mut live) => {
            let _read = live.vault.rescan().len();
            #[cfg(test)]
            count(0, _read, 0);
            if live.vault.generation != live.generation {
                live.index = build(&live.vault);
                live.generation = live.vault.generation;
            }
            live
        }
        None => {
            let opened = Vault::open(vault).ok()?;
            #[cfg(test)]
            count(1, opened.notes.len(), 0);
            Live { rules, index: build(&opened), generation: opened.generation, vault: opened }
        }
    };
    let index = Arc::clone(&live.index);
    let mut all = LIVE.lock().unwrap_or_else(PoisonError::into_inner);
    // only the vault of the last snapshot stays open (the tests run many side by side)
    if !cfg!(test) {
        all.clear();
    }
    all.push(live);
    Some(index)
}

fn keep(memo: Memo) {
    let mut memos = MEMOS.lock().unwrap_or_else(PoisonError::into_inner);
    // only the vault judged last is remembered (the tests run many side by side)
    if !cfg!(test) {
        memos.clear();
    }
    memos.retain(|m| m.rules.vault != memo.rules.vault);
    memos.push(memo);
}

/// The memo, when the vault is the one it was made from. A note whose stamp has settled by now and whose content is the same needs no further comparing.
fn still_good(mut memo: Memo) -> Option<Memo> {
    if crate::vault::print_of_disk(&memo.rules.vault)? != memo.print {
        return None;
    }
    let since = SystemTime::now().checked_sub(SETTLED)?;
    let mut unsure = Vec::new();
    for (rel, used) in std::mem::take(&mut memo.unsure) {
        let abs = memo.rules.vault.join(&rel);
        let stamp = FileStamp::of(&abs)?;
        #[cfg(test)]
        count(0, 0, 1);
        let now = crate::vault::scan_note_file(&abs).ok().map(|(text, _)| crate::digest::sha256(text.as_bytes()));
        if now != used {
            return None;
        }
        if used.is_none() || stamp.changed_since(since) {
            unsure.push((rel, used));
        }
    }
    memo.unsure = unsure;
    Some(memo)
}
