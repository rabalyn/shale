//! Data usage and caches (USE, raba/shale#51): what Shale keeps on disk ("Saved", read-only)
//! and the caches it may throw away, each with one clear and one prune routine, retention
//! settings and a daily cleanup.
//!
//! - [`scan`]: counts the vault and the person's data outside it (background job).
//! - [`files`]: helpers for caches that are plain files.
//! - [`cleanup`]: when each cache was last cleared or pruned, and when the next cleanup is due.
//! - [`dialog`]: the Data usage dialog and the retention fields of Settings.
//!
//! The clear and prune routines of a cache live in the module that owns it (`social::images`,
//! `social::post_index`, `mail_store`, `tagwords`); [`clear`] and [`prune`] only pick the one.

pub mod cleanup;
pub mod dialog;
pub mod files;
pub mod scan;
#[cfg(test)]
mod sources;

use crate::busy::{Busy, Cancel, Key, Task};
use crate::config::CacheRetention;
use crate::mail::store::MailStore;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// One cache (USE-010…USE-017), in the order the dialog lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheId {
    SocialPictures,
    WebPictures,
    PostIndex,
    MailIndex,
    MailBackups,
    MailBroken,
    TagWords,
    UndoHistories,
    DebugLog,
    TypstPackages,
    /// the ticket notes of the Zammad accounts with their retention (USE-029, ZAM-046)
    ZammadTickets,
    /// the sync state of the Zammad accounts on this computer (USE-030, ZAM-031)
    ZammadState,
    /// the copies of the system fonts that the Mermaid layout helper measured text with (USE-035, MERM-021)
    MermaidFonts,
}

impl CacheId {
    pub const ALL: [CacheId; 13] = [
        CacheId::SocialPictures,
        CacheId::WebPictures,
        CacheId::PostIndex,
        CacheId::MailIndex,
        CacheId::MailBackups,
        CacheId::MailBroken,
        CacheId::TagWords,
        CacheId::UndoHistories,
        CacheId::DebugLog,
        CacheId::TypstPackages,
        CacheId::ZammadTickets,
        CacheId::ZammadState,
        CacheId::MermaidFonts,
    ];

    pub fn name(self) -> &'static str {
        match self {
            CacheId::SocialPictures => "Social pictures",
            CacheId::WebPictures => "Pictures from the web",
            CacheId::PostIndex => "Social post index",
            CacheId::MailIndex => "Mail index",
            CacheId::MailBackups => "Mail index backups",
            CacheId::MailBroken => "Damaged mail index copies",
            CacheId::TagWords => "Tag words",
            CacheId::UndoHistories => "Undo histories",
            CacheId::DebugLog => "Input debug log",
            CacheId::TypstPackages => "Typst templates",
            CacheId::ZammadTickets => "Zammad tickets",
            CacheId::ZammadState => "Zammad sync state",
            CacheId::MermaidFonts => "Mermaid fonts",
        }
    }

    /// The label of the button (the mail index is built again, not just emptied).
    pub fn clear_label(self) -> &'static str {
        match self {
            CacheId::MailIndex => "Rebuild",
            CacheId::ZammadTickets => "Clean up now",
            _ => "Clear",
        }
    }

    /// What Clear does, shown before a clear that is slow or cannot be undone (USE-008); None:
    /// the cache is cleared at once.
    pub fn confirm_text(self) -> Option<&'static str> {
        match self {
            CacheId::MailIndex => Some(
                "The mail index is built again from the message files. This can take a while for a big mailbox; meanwhile mail does not sync. No message file is touched. Read and flagged marks come back with the next sync; local sent copies you chose to keep here may be listed again.",
            ),
            CacheId::MailBroken => Some("The damaged copies of the mail index are deleted. They cannot be made again; Shale never needs them, they were kept in case you want to look into them."),
            CacheId::UndoHistories => Some("The undo history of every note of this vault is deleted, with the damaged copies of history files. u has nothing to undo afterwards, in the open notes too. They cannot be made again."),
            CacheId::MermaidFonts => Some("The copies of the fonts that Mermaid diagrams were measured with are deleted. They are made again from the fonts of your system when a diagram is drawn next."),
            CacheId::TypstPackages => Some("The Typst template packages that were downloaded are deleted. A template is downloaded again when you press Install in the PDF dialog."),
            CacheId::ZammadTickets => Some("The retention runs now: ticket notes older than the limit are moved to the vault's trash or anonymized, as the setting says, and nothing younger is touched. Git history and backups keep the older copies. Nothing happens while the retention is off or not confirmed."),
            CacheId::ZammadState => Some("What this computer remembers of the Zammad syncs is deleted: the next run of every account is a first run that asks Zammad for all the tickets of its queries again (a note that is the same is not rewritten). The tickets that the retention deleted stay retired."),
            _ => None,
        }
    }

    /// The task of a clear or prune of this cache: one at a time per cache (USE-007, JOB-005).
    /// The rebuild of the mail index is the task of the mail view (JOB-016, `MAIL_REBUILD`), with Cancel.
    pub fn key(self) -> crate::busy::Key {
        match self {
            CacheId::MailIndex => crate::mail::ui::MAIL_REBUILD,
            _ => crate::busy::Key::new("data-usage-clear").with(&(self as u64).to_string()),
        }
    }

    /// What a clear or prune of this cache does, as the text of its task (JOB-004).
    pub fn working_text(self, kind: Kind) -> String {
        match (self, kind) {
            (CacheId::MailIndex, Kind::Clear) => "Rebuilding the mail index…".to_string(),
            (_, Kind::Clear) => format!("Clearing the {}…", self.name().to_lowercase()),
            (_, Kind::Prune) => format!("Cleaning up the {}…", self.name().to_lowercase()),
        }
    }

    /// The caches with no retention setting: they mirror current data (USE-020).
    pub fn kept_current(self) -> bool {
        matches!(self, CacheId::MailIndex | CacheId::TagWords | CacheId::TypstPackages | CacheId::ZammadState | CacheId::MermaidFonts)
    }

    /// The caches whose Clear is the prune: Clear never removes more than the retention allows (the notes of the person, USE-029).
    pub fn clear_is_prune(self) -> bool {
        self == CacheId::ZammadTickets
    }
}

/// Size, number of entries and the oldest entry of a cache.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheStats {
    pub bytes: u64,
    pub entries: u64,
    /// seconds since 1970
    pub oldest: Option<i64>,
    /// entries that the retention would touch now (the Zammad tickets, USE-029); 0 for the others
    pub due: u64,
}

/// What a clear or prune took away. For the mail index rebuild `entries` is the number of
/// messages indexed again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Freed {
    pub bytes: u64,
    pub entries: u64,
}

/// Where the caches and the saved data are. The real app uses the user's folders; an app built
/// for tests gets temporary ones, so a test never clears a real cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Places {
    pub pictures: PathBuf,
    /// `<cache folder>/web-pictures`: the images of notes that were fetched from the web (EDIT-176, USE-027)
    pub web_pictures: PathBuf,
    /// None: the post index lives in memory (tests)
    pub post_index: Option<PathBuf>,
    pub mail_root: PathBuf,
    pub debug_log: PathBuf,
    pub calendars: PathBuf,
    pub calendar_trash: PathBuf,
    pub recovery: PathBuf,
    /// `<data folder>/shale/history`: the file histories of the vaults without `.git` (USE-025)
    pub history: PathBuf,
    /// `<data folder>/shale/cache-cleanup.json` (USE-024)
    pub cleanup_file: PathBuf,
    /// `<data folder>/shale/typst-packages`: the packages of the Typst templates that were installed on request (USE-028, TYP-010)
    pub typst_packages: PathBuf,
    /// `<data folder>/shale/zammad`: the sync state of the Zammad accounts and the ids of the tickets the retention deleted (USE-029, USE-030)
    pub zammad_state: PathBuf,
    /// `<cache folder>/shale/mermaid`: the cache home of the Mermaid layout helper, whose `mmdr/font-cache` holds the fonts it measured text with (USE-035)
    pub mermaid: PathBuf,
    /// the Zammad accounts and their retention, for the open vault (USE-029); set by the window
    pub zammad: ZammadPlaces,
    /// the open vault
    pub vault: Option<PathBuf>,
    /// the source folders of the open vault, vault-relative ([`crate::source_folders::source_folders`], ADDON-019): "Saved" lists each by its folder; set by the window
    pub addons: Vec<String>,
    /// the outside links of the open vault, for the count of the media they name (USE-026)
    pub linked: crate::media::linked::Links,
    /// `<data folder>/shale/matrix`: the accounts of the Matrix client and their stores (CHAT-427)
    #[cfg(feature = "matrix")]
    pub matrix_root: PathBuf,
}

impl Places {
    /// The places in one folder (tests, screenshots).
    pub fn in_folder(root: &std::path::Path) -> Places {
        Places {
            pictures: root.join("social"),
            web_pictures: root.join("web-pictures"),
            post_index: Some(root.join("social-posts.db")),
            mail_root: root.join("mail"),
            debug_log: root.join("input-debug.log"),
            calendars: root.join("calendars"),
            calendar_trash: root.join("calendar-trash"),
            recovery: root.join("recovery"),
            history: root.join("history"),
            cleanup_file: root.join("cache-cleanup.json"),
            typst_packages: root.join("typst-packages"),
            zammad_state: root.join("zammad"),
            mermaid: root.join("mermaid"),
            zammad: ZammadPlaces::default(),
            vault: None,
            addons: vec![],
            linked: Default::default(),
            #[cfg(feature = "matrix")]
            matrix_root: root.join("matrix"),
        }
    }

    /// Where the cache lives, for the dialog.
    pub fn location(&self, id: CacheId) -> String {
        let p = match id {
            CacheId::SocialPictures => self.pictures.clone(),
            CacheId::WebPictures => self.web_pictures.clone(),
            CacheId::PostIndex => self.post_index.clone().unwrap_or_else(|| PathBuf::from("(in memory)")),
            CacheId::MailIndex => self.mail_root.join("index.sqlite"),
            CacheId::MailBackups => self.mail_root.join("index.backup-<date>.sqlite"),
            CacheId::MailBroken => self.mail_root.join("index.sqlite.broken-<date>"),
            CacheId::TagWords => self.vault.as_ref().map(|v| crate::import::tagwords::file_in(v)).unwrap_or_else(|| PathBuf::from("(no vault open)")),
            CacheId::UndoHistories => self.vault.as_ref().map(|v| crate::device_local::local_dir(v).join("undo")).unwrap_or_else(|| PathBuf::from("(no vault open)")),
            CacheId::DebugLog => self.debug_log.clone(),
            CacheId::TypstPackages => self.typst_packages.clone(),
            CacheId::ZammadTickets => {
                let mut folders: Vec<&str> = self.zammad.accounts.iter().map(|a| a.folder.as_str()).collect();
                folders.dedup();
                match (&self.vault, folders.is_empty()) {
                    (Some(v), false) => PathBuf::from(folders.iter().map(|f| v.join(f).display().to_string()).collect::<Vec<_>>().join(", ")),
                    (None, _) => PathBuf::from("(no vault open)"),
                    (_, true) => PathBuf::from("(no Zammad account)"),
                }
            }
            CacheId::ZammadState => self.zammad_state.clone(),
            CacheId::MermaidFonts => crate::mermaid::fonts::font_cache(&self.mermaid),
        };
        p.display().to_string()
    }
}

/// The Zammad accounts of the open vault and the retention numbers that the count of the tickets needs (USE-029).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ZammadPlaces {
    pub accounts: Vec<crate::zammad::retention::Place>,
    /// the retention months of the settings, on or not yet confirmed (for the count of what it would touch)
    pub months: Option<u32>,
    pub action: crate::config::ZammadAction,
}

fn file_entry(path: &std::path::Path) -> Vec<files::FileEntry> {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) else { return vec![] };
    files::entries(dir, |n| n == name)
}

/// Size, entries and age of a cache (a background job).
/// What the job of the dialog does on its worker: the size of every cache, one after the other (DEV-031).
pub(crate) fn measure_all(places: &Places) -> Vec<(CacheId, Result<CacheStats, String>)> {
    let _flow = tracing::info_span!("flow.data_usage_stats", peer = "app").entered();
    CacheId::ALL.iter().map(|id| (*id, tracing::info_span!("flow.data_usage_stats.measure", peer = "disk").in_scope(|| stats(*id, places)))).collect()
}

pub fn stats(id: CacheId, places: &Places) -> Result<CacheStats, String> {
    Ok(match id {
        CacheId::SocialPictures => files::stats(&crate::social::images::cache_files(&places.pictures)),
        CacheId::WebPictures => files::stats(&crate::social::images::cache_files(&places.web_pictures)),
        CacheId::PostIndex => match &places.post_index {
            Some(p) => crate::social::post_index::stats_file(p)?,
            None => CacheStats::default(),
        },
        CacheId::MailIndex => {
            let base = places.mail_root.join("index.sqlite");
            let bytes = ["", "-wal", "-shm"].iter().filter_map(|e| std::fs::metadata(format!("{}{e}", base.display())).ok()).map(|m| m.len()).sum();
            let entries = if base.exists() { crate::mail::db::open_reader(&base).ok().and_then(|c| c.query_row("SELECT COUNT(*) FROM messages", [], |r| r.get::<_, i64>(0)).ok()).unwrap_or(0) as u64 } else { 0 };
            CacheStats { bytes, entries, oldest: None, due: 0 }
        }
        CacheId::MailBackups => files::stats(&crate::mail::store::backup_files(&places.mail_root)),
        CacheId::MailBroken => files::stats(&crate::mail::store::broken_files(&places.mail_root)),
        CacheId::TagWords => match &places.vault {
            Some(v) => files::stats(&file_entry(&crate::import::tagwords::file_in(v))),
            None => CacheStats::default(),
        },
        CacheId::UndoHistories => match &places.vault {
            Some(v) => crate::undo::stats_of_files(v),
            None => CacheStats::default(),
        },
        CacheId::DebugLog => files::stats(&file_entry(&places.debug_log)),
        CacheId::TypstPackages => files::tree_stats(&places.typst_packages),
        CacheId::ZammadTickets => match &places.vault {
            Some(v) => {
                let s = crate::zammad::retention::survey(v, &places.zammad.accounts, places.zammad.months.map(|m| (m, places.zammad.action)), crate::calendar::time::now());
                CacheStats { bytes: s.bytes, entries: s.entries, oldest: s.oldest, due: s.due }
            }
            None => CacheStats::default(),
        },
        CacheId::ZammadState => files::stats(&zammad_state_files(&places.zammad_state)),
        CacheId::MermaidFonts => files::tree_stats(&crate::mermaid::fonts::font_cache(&places.mermaid)),
    })
}

/// The sync state files of the Zammad accounts (not the retired ids next to them, which are saved data, USE-030).
fn zammad_state_files(dir: &std::path::Path) -> Vec<files::FileEntry> {
    files::entries(dir, |n| n.ends_with(".json") && !n.ends_with(crate::zammad::retention::RETIRED_END))
}

/// Empty a cache (USE-010…USE-017). The mail index needs its open store (it is rebuilt by
/// the store's writer); the window resets what it holds in memory when the result arrives.
pub fn clear(id: CacheId, places: &Places, mail: Option<(&MailStore, &Cancel)>) -> Result<Freed, String> {
    let _flow = tracing::info_span!("flow.data_usage_clear", peer = "app").entered();
    let _step = tracing::info_span!("flow.data_usage_clear.remove_files", peer = "disk").entered();
    match id {
        CacheId::SocialPictures => files::remove(&crate::social::images::cache_files(&places.pictures)),
        CacheId::WebPictures => files::remove(&crate::social::images::cache_files(&places.web_pictures)),
        CacheId::PostIndex => match &places.post_index {
            Some(p) => crate::social::post_index::clear_file(p),
            None => Ok(Freed::default()),
        },
        CacheId::MailIndex => {
            let (store, cancel) = mail.ok_or("the mail store is not open")?;
            let before = stats(id, places)?.bytes;
            let n = store.rebuild_index(cancel).map_err(|e| e.0)?.ok_or(REBUILD_CANCELLED)?;
            let after = stats(id, places)?.bytes;
            Ok(Freed { bytes: before.saturating_sub(after), entries: n as u64 })
        }
        CacheId::MailBackups => files::remove(&crate::mail::store::backup_files(&places.mail_root)),
        CacheId::MailBroken => files::remove(&crate::mail::store::broken_files(&places.mail_root)),
        CacheId::TagWords => match &places.vault {
            Some(v) => files::remove(&file_entry(&crate::import::tagwords::file_in(v))),
            None => Ok(Freed::default()),
        },
        CacheId::UndoHistories => match &places.vault {
            Some(v) => crate::undo::clear_files(v),
            None => Ok(Freed::default()),
        },
        CacheId::DebugLog => empty_log(&places.debug_log),
        CacheId::TypstPackages => files::tree_clear(&places.typst_packages),
        // (the ticket notes are never cleared: `start` runs the retention for their Clear, USE-029)
        CacheId::ZammadTickets => Ok(Freed::default()),
        CacheId::ZammadState => files::remove(&zammad_state_files(&places.zammad_state)),
        CacheId::MermaidFonts => files::tree_clear(&crate::mermaid::fonts::font_cache(&places.mermaid)),
    }
}

/// What a rebuild of the mail index that Cancel stopped reports (USE-012).
pub const REBUILD_CANCELLED: &str = "the rebuild was stopped; the folders it had not reached keep their messages as they were, and another rebuild goes on with them";

/// Empty the debug log in place: a recording that is on goes on appending to it (USE-016).
fn empty_log(path: &std::path::Path) -> Result<Freed, String> {
    let Some(f) = file_entry(path).into_iter().next().filter(|f| f.bytes > 0) else { return Ok(Freed::default()) };
    crate::fsutil::open_private_log(path, false).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Freed { bytes: f.bytes, entries: 1 })
}

fn mb(n: Option<u32>) -> Option<u64> {
    n.map(|n| u64::from(n) * 1024 * 1024)
}

/// Remove what the retention settings no longer allow (USE-022).
pub fn prune(id: CacheId, places: &Places, r: &CacheRetention, now: i64) -> Result<Freed, String> {
    let _flow = tracing::info_span!("flow.data_usage_prune", peer = "app").entered();
    let _step = tracing::info_span!("flow.data_usage_prune.remove_files", peer = "disk").entered();
    match id {
        CacheId::SocialPictures => {
            let all = crate::social::images::cache_files(&places.pictures);
            files::remove(&files::over_limits(&all, now, r.picture_days, mb(r.picture_mb), None))
        }
        CacheId::WebPictures => {
            let all = crate::social::images::cache_files(&places.web_pictures);
            files::remove(&files::over_limits(&all, now, r.web_picture_days, mb(r.web_picture_mb), None))
        }
        CacheId::PostIndex => match &places.post_index {
            Some(p) => crate::social::post_index::prune_file(p, r.post_days, r.posts_per_account, now),
            None => Ok(Freed::default()),
        },
        CacheId::MailBackups => {
            let all = crate::mail::store::backup_files(&places.mail_root);
            files::remove(&files::over_limits(&all, now, None, None, r.mail_backups.map(u64::from)))
        }
        CacheId::MailBroken => {
            let all = crate::mail::store::broken_files(&places.mail_root);
            files::remove(&files::over_limits(&all, now, r.broken_days, None, None))
        }
        CacheId::UndoHistories => match &places.vault {
            Some(v) => crate::undo::prune_files(v, now.max(0) as u64, r.undo_days),
            None => Ok(Freed::default()),
        },
        CacheId::DebugLog => match (file_entry(&places.debug_log).first(), mb(r.debug_log_mb)) {
            (Some(f), Some(limit)) if f.bytes > limit => empty_log(&places.debug_log),
            _ => Ok(Freed::default()),
        },
        CacheId::ZammadTickets => match &places.vault {
            Some(v) => crate::zammad::retention::run(v, &places.zammad.accounts, &places.zammad_state, r, now),
            None => Ok(Freed::default()),
        },
        CacheId::MailIndex | CacheId::TagWords | CacheId::TypstPackages | CacheId::ZammadState | CacheId::MermaidFonts => Ok(Freed::default()),
    }
}

/// Made-up cache files for `--screenshot … --view data-usage` (the places are temporary there).
pub fn seed_demo(p: &Places) -> std::io::Result<()> {
    std::fs::create_dir_all(&p.pictures)?;
    for i in 0..24u64 {
        crate::fsutil::write_atomic(&p.pictures.join(format!("{:016x}.png", i * 7919 + 1)), &vec![0; 40_000 + (i as usize) * 3_000])?;
    }
    std::fs::create_dir_all(&p.mail_root)?;
    for d in ["2026-11-13", "2026-11-14", "2026-11-15"] {
        crate::fsutil::write_atomic(&p.mail_root.join(format!("index.backup-{d}.sqlite")), &vec![0; 900_000])?;
    }
    if let Some(d) = p.debug_log.parent() {
        std::fs::create_dir_all(d)?;
    }
    crate::fsutil::write_atomic(&p.debug_log, &vec![b'k'; 120_000])?;
    seed_demo_zammad(p)
}

/// Made-up tickets of the demo account "Support" (no real person or company): five ticket notes in its folder of the
/// open vault, two of them last updated more than a year before the clock of the pictures, files in the attachment
/// folders of two, and a sync state of this computer, so the rows of the Zammad tickets and the sync state show real numbers
/// (#907). Nothing happens without an account in `p.zammad` and a vault.
fn seed_demo_zammad(p: &Places) -> std::io::Result<()> {
    let (Some(vault), Some(place)) = (&p.vault, p.zammad.accounts.first()) else { return Ok(()) };
    let tickets = [
        (1, "20250001", "2025-02-03", "Printer on the second floor is offline", "2025-02-10"),
        (2, "20250002", "2025-06-12", "Shared calendar does not show new rooms", "2025-06-30"),
        (3, "20260001", "2026-02-20", "New laptop for the team", "2026-03-05"),
        (4, "20260002", "2026-09-08", "Guest wifi password expired", "2026-09-09"),
        (5, "20260003", "2026-11-10", "Badge reader at the entrance is slow", "2026-11-13"),
    ];
    for (id, number, created, title, updated) in tickets {
        let (year, month) = (&created[..4], &created[5..7]);
        let note = format!("---\ntype: zammad-ticket\nzammad-id: {id}\nnumber: \"{number}\"\nzammad-account: {}\ntitle: \"{title}\"\ncreated: {created}T09:00:00Z\nzammad-updated-at: {updated}T16:30:00Z\n---\n\n# {title}\n\nMade-up ticket for the screenshots.\n", place.account);
        let dir = vault.join(&place.folder);
        let note_file = dir.join(year).join(month).join(format!("{number} {title}.md"));
        std::fs::create_dir_all(note_file.parent().unwrap_or(&dir))?;
        crate::fsutil::write_atomic(&note_file, note.as_bytes())?;
        if id <= 2 {
            let files = dir.join("data").join(year).join(month).join(format!("{number} files"));
            std::fs::create_dir_all(&files)?;
            crate::fsutil::write_atomic(&files.join("1-1-screenshot.png"), &vec![0; 150_000 * id as usize])?;
        }
    }
    let state = crate::zammad::state::path_of(&p.zammad_state, &place.account, vault);
    if let Some(dir) = state.parent() {
        std::fs::create_dir_all(dir)?;
    }
    crate::zammad::state::AccountState::default().save(&state).map_err(std::io::Error::other)
}

/// A clear or a prune.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Clear,
    Prune,
}

/// What the rebuild of the mail index needs besides the store (USE-012, JOB-016): the token that
/// Cancel sets, and the task of the window's registry that is listed while the job runs.
pub struct Rebuild {
    pub store: Arc<MailStore>,
    pub cancel: Cancel,
    pub task: crate::busy::Task,
}

/// A clear or prune that ended; the window applies what it means for what it holds in memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finished {
    pub id: CacheId,
    pub kind: Kind,
    pub result: Result<Freed, String>,
}

/// "1.4 MB"
pub fn human_bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{n} bytes")
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

/// "3 days", "5 hours", "just now"
pub fn human_age(secs: i64) -> String {
    let (n, unit) = match secs.max(0) {
        s if s < 60 => return "just now".into(),
        s if s < 3_600 => (s / 60, "minute"),
        s if s < 86_400 => (s / 3_600, "hour"),
        s => (s / 86_400, "day"),
    };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

/// The cleanup waits this long after the start (USE-023).
pub const START_DELAY: Duration = Duration::from_secs(60);
/// ... and runs this often.
pub const EVERY: Duration = Duration::from_secs(24 * 3_600);
/// A changed retention setting prunes its cache this long after the last change.
pub const SETTLE: Duration = Duration::from_secs(2);

/// What a cache-statistics job sends back: every cache's numbers, or why the job died.
type StatsResult = Result<Vec<(CacheId, Result<CacheStats, String>)>, String>;
/// A running clear or prune: what it does, where its result arrives, and the task that lists it.
struct ClearJob {
    kind: Kind,
    rx: Receiver<Result<Result<Freed, String>, String>>,
    _task: Option<Task>,
}

/// The task of counting the files that Shale keeps (USE-005).
fn count_files() -> Key {
    Key::new("data-usage-count").with("files")
}
/// The task of measuring the caches (USE-005).
fn count_caches() -> Key {
    Key::new("data-usage-count").with("caches")
}
/// The counting and the scheduled prune are listed in the busy indicator only when they take this
/// long: they happen on their own and are usually over in a moment (JOB-023).
pub const LISTED_AFTER: Duration = Duration::from_secs(2);

/// The sub-state of the window: the dialog's numbers, the running jobs, the schedule.
pub struct DataUsage {
    pub places: Places,
    /// what the last count found (None: still counting)
    pub saved: Option<Result<scan::Saved, String>>,
    saved_job: Option<(Receiver<Result<scan::Saved, String>>, Task)>,
    pub stats: HashMap<CacheId, Result<CacheStats, String>>,
    stats_job: Option<(Receiver<StatsResult>, Task)>,
    jobs: HashMap<CacheId, ClearJob>,
    pub record: cleanup::Record,
    /// a cache asked about before it is cleared (USE-008)
    pub confirm: Option<CacheId>,
    /// changed retention settings: prune that cache after [`SETTLE`]
    changed: HashMap<CacheId, Instant>,
    started: Instant,
    /// when the scheduled cleanup ran in this run of Shale
    last_cleanup: Option<Instant>,
    /// a problem loading the record file, to tell once
    pub problem: Option<String>,
    /// the registry that lists the jobs (the window's, set by `ShaleApp`)
    pub busy: Busy,
    /// the Matrix accounts whose media cache is being emptied (CHAT-426): the task is listed until the client answers
    #[cfg(feature = "matrix")]
    matrix_clearing: HashMap<String, Task>,
}

impl DataUsage {
    pub fn new(places: Places) -> DataUsage {
        let loaded = cleanup::load(&places.cleanup_file);
        DataUsage {
            places,
            saved: None,
            saved_job: None,
            stats: HashMap::new(),
            stats_job: None,
            jobs: HashMap::new(),
            record: loaded.value,
            confirm: None,
            changed: HashMap::new(),
            started: Instant::now(),
            last_cleanup: None,
            problem: loaded.problem,
            busy: Busy::default(),
            #[cfg(feature = "matrix")]
            matrix_clearing: HashMap::new(),
        }
    }

    /// The task of emptying the media cache of a Matrix account: one at a time per account (CHAT-426).
    #[cfg(feature = "matrix")]
    pub fn matrix_key(account: &str) -> Key {
        Key::new("data-usage-clear").with("matrix-media").with(account)
    }

    /// Begin emptying the media cache of an account: false when that is under way already. The caller sends the
    /// client its command; [`matrix_cleared`](Self::matrix_cleared) takes the answer.
    #[cfg(feature = "matrix")]
    pub fn matrix_clear_start(&mut self, account: &str) -> bool {
        match self.busy.begin(Self::matrix_key(account), "Clearing the Matrix media cache…") {
            Some(task) => {
                self.matrix_clearing.insert(account.to_string(), task);
                true
            }
            None => false,
        }
    }

    /// The client answered: the task ends, the numbers are counted again and the message says what happened.
    #[cfg(feature = "matrix")]
    pub fn matrix_cleared(&mut self, account: &str, result: Result<u64, String>, notify: impl Fn() + Send + Clone + 'static) -> String {
        self.matrix_clearing.remove(account);
        let who = self.saved.as_ref().and_then(|s| s.as_ref().ok()).and_then(|s| s.matrix.iter().find(|m| m.account == account)).map_or_else(|| account.to_string(), |m| m.user_id.clone());
        self.refresh(notify);
        match result {
            Ok(freed) => format!("Matrix media cache of {who} cleared: {} freed.", human_bytes(freed)),
            Err(e) => format!("Matrix media cache of {who}: could not clear it: {e}"),
        }
    }

    /// Count again: the vault and the data outside it, and the caches (USE-005).
    pub fn refresh(&mut self, notify: impl Fn() + Send + Clone + 'static) {
        let places = self.places.clone();
        self.saved = None;
        // the count that is superseded ends its task before the new one begins
        self.saved_job = None;
        self.saved_job = self.busy.begin_listed_after(count_files(), "Counting what Shale keeps on this computer…", LISTED_AFTER).map(|task| (crate::jobs::spawn(move || scan::saved(&places), notify.clone()), task));
        self.refresh_stats(notify);
    }

    fn refresh_stats(&mut self, notify: impl Fn() + Send + 'static) {
        let places = self.places.clone();
        self.stats_job = None;
        self.stats_job = self.busy.begin_listed_after(count_caches(), "Measuring the caches…", LISTED_AFTER).map(|task| (crate::jobs::spawn(move || measure_all(&places), notify), task));
    }

    /// Whether a clear or prune of this cache runs (its button is disabled, USE-007).
    pub fn running(&self, id: CacheId) -> bool {
        self.jobs.contains_key(&id)
    }

    pub fn any_running(&self) -> bool {
        !self.jobs.is_empty() || self.saved_job.is_some() || self.stats_job.is_some()
    }

    /// Start a clear or prune of one cache in the background; false if one already runs.
    pub fn start(&mut self, id: CacheId, kind: Kind, retention: &CacheRetention, mail: Option<Rebuild>, notify: impl FnOnce() + Send + 'static) -> bool {
        if self.running(id) {
            return false;
        }
        // a clear was asked for by the person and is listed at once; a prune is the cleanup that
        // runs on its own, and is listed when it takes long
        let listed_after = if kind == Kind::Clear { Duration::ZERO } else { LISTED_AFTER };
        // (a rebuild of the mail index brings its own task, which the job holds)
        let task = if mail.is_some() {
            None
        } else {
            match self.busy.begin_listed_after(id.key(), id.working_text(kind), listed_after) {
                Some(t) => Some(t),
                None => return false,
            }
        };
        let places = self.places.clone();
        let r = retention.clone();
        let now = crate::calendar::time::now();
        let rx = crate::jobs::spawn(
            move || {
                // the registry's task (JOB-016) is listed until the job has ended, before its result can be taken in
                let held = mail.map(|Rebuild { store, cancel, task }| (store, cancel, task));
                match kind {
                    Kind::Clear if id.clear_is_prune() => prune(id, &places, &r, now),
                    Kind::Clear => clear(id, &places, held.as_ref().map(|(store, cancel, _)| (&**store, cancel))),
                    Kind::Prune => prune(id, &places, &r, now),
                }
            },
            notify,
        );
        self.jobs.insert(id, ClearJob { kind, rx, _task: task });
        true
    }

    /// A retention setting of this cache changed: prune it once the typing settles (USE-023).
    pub fn setting_changed(&mut self, id: CacheId) {
        self.changed.insert(id, Instant::now());
    }

    /// The caches whose scheduled cleanup or settled setting change is due now.
    pub fn due(&mut self, now: Instant, wall: i64) -> Vec<CacheId> {
        let mut out: Vec<CacheId> = self.changed.iter().filter(|(_, t)| now.duration_since(**t) >= SETTLE).map(|(id, _)| *id).collect();
        self.changed.retain(|id, _| !out.contains(id));
        let scheduled = match self.last_cleanup {
            Some(t) => now.duration_since(t) >= EVERY,
            None => now.duration_since(self.started) >= START_DELAY && self.record.due(wall),
        };
        if scheduled {
            self.last_cleanup = Some(now);
            self.record.last_run = Some(wall);
            out.extend(CacheId::ALL.iter().filter(|id| !id.kept_current()));
        }
        out.sort();
        out.dedup();
        out
    }

    /// Collect what ended: the counts, and the clears and prunes (recorded, USE-024). A clear
    /// or prune that ended counts the caches again.
    pub fn poll(&mut self, notify: impl Fn() + Send + 'static) -> Vec<Finished> {
        if let Some((rx, _)) = &self.saved_job {
            if let Ok(r) = rx.try_recv() {
                self.saved = Some(r);
                self.saved_job = None;
            }
        }
        if let Some((rx, _)) = &self.stats_job {
            if let Ok(r) = rx.try_recv() {
                match r {
                    Ok(v) => self.stats.extend(v),
                    Err(e) => self.stats = CacheId::ALL.iter().map(|id| (*id, Err(e.clone()))).collect(),
                }
                self.stats_job = None;
            }
        }
        let mut done = vec![];
        self.jobs.retain(|id, job| match job.rx.try_recv() {
            Ok(r) => {
                done.push(Finished { id: *id, kind: job.kind, result: r.and_then(|r| r) });
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => false,
        });
        if !done.is_empty() {
            let wall = crate::calendar::time::now();
            for f in &done {
                self.record.note(f, wall);
            }
            if let Err(e) = self.record.save(&self.places.cleanup_file) {
                self.problem = Some(format!("Could not save when the caches were cleaned ({}): {e}", self.places.cleanup_file.display()));
            }
            self.refresh_stats(notify);
        }
        done
    }

    /// The total size of the caches counted last (for the Settings section).
    pub fn total(&self) -> Option<u64> {
        if self.stats.is_empty() {
            return None;
        }
        Some(self.stats.values().filter_map(|s| s.as_ref().ok()).map(|s| s.bytes).sum())
    }
}

/// The message for a clear or prune that ended (shown once, JOB-002).
pub fn finished_text(f: &Finished) -> String {
    let name = f.id.name();
    match (&f.result, f.kind, f.id) {
        (Err(e), Kind::Clear, CacheId::MailIndex) if e == REBUILD_CANCELLED => format!("Mail index: {e}."),
        (Err(e), Kind::Clear, CacheId::ZammadTickets) => format!("{name}: the retention failed: {e}"),
        (Err(e), Kind::Clear, _) => format!("{name}: could not {}: {e}", f.id.clear_label().to_lowercase()),
        (Err(e), Kind::Prune, _) => format!("{name}: the cleanup failed: {e}"),
        (Ok(fr), Kind::Clear, CacheId::MailIndex) => format!("Mail index rebuilt from the message files: {} message(s).", fr.entries),
        (Ok(fr), _, CacheId::ZammadTickets) => format!("{name}: the retention handled {} ticket{} ({}).", fr.entries, if fr.entries == 1 { "" } else { "s" }, human_bytes(fr.bytes)),
        (Ok(fr), Kind::Clear, _) => format!("{name} cleared: {} freed.", human_bytes(fr.bytes)),
        (Ok(fr), Kind::Prune, _) => format!("{name}: cleanup removed {} entr{} ({}).", fr.entries, if fr.entries == 1 { "y" } else { "ies" }, human_bytes(fr.bytes)),
    }
}

#[cfg(test)]
mod usage_gap_tests;
#[cfg(test)]
mod usage_tests;
