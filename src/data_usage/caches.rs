//! The registry of caches (EXT-045, ADR-0056 decision 14.2): each cache of the data usage is an entry
//! under a key `<addon-id>/<name>` that says how it is called, where its data lives and how it is
//! measured, cleared and pruned, and [`CacheId`] is the handle the rest of the app passes around.
//! The built-in caches are registered by [`builtin`] in the order the dialog lists them, under the
//! addon id `shale`; a cache of an extension (EXT-016: it reports an id, a label and its bytes and
//! clears on request) is a registration of the same kind and edits no `enum` or `match`.
//!
//! One registry holds every cache, the ones of a source (mail, social, Typst, Mermaid, the
//! pictures of notes) and the three of Shale's own data (tag words, undo histories, the input debug
//! log): the dialog, the scheduled cleanup and the settings treat them alike. What stays closed:
//! the retention fields of a cache (`dialog::fields`, the `caches` settings table is a struct of the
//! core), so a cache of an extension has no retention setting yet and is cleared on request only
//! (it is `kept_current`).
//!
//! The stored form of a [`CacheId`] (the keys of `cache-cleanup.json`) is the bare name for a
//! built-in cache (`"mail_index"`, as before the registry) and the whole key for any other.

use super::{files, CacheStats, Freed, Kind, Places};
use crate::busy::Cancel;
use crate::config::CacheRetention;
use crate::mail::store::MailStore;
use crate::registry::{Error, Key, Live, Registry};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::path::PathBuf;

/// What a clear needs besides the places: the open mail store and the token that Cancel sets (the
/// rebuild of the mail index, USE-012).
pub type MailCtx<'a> = Option<(&'a MailStore, &'a Cancel)>;

/// What measures and clears a cache that an add-on reports (EXT-016, EXT-091): its size is what the add-on said last, and
/// Clear asks the add-on. Both run on a worker, never on the UI thread.
pub trait AddonCache: Send + Sync {
    /// The size the add-on reported last.
    fn stats(&self) -> Result<CacheStats, String>;
    /// Asks the add-on to clear the cache; what it freed.
    fn clear(&self) -> Result<Freed, String>;
}

/// What the data usage knows about a cache.
#[derive(Clone)]
pub struct CacheDesc {
    /// the key, `<addon-id>/<name>`
    pub key: Key,
    /// the name shown in the dialog
    pub name: &'static str,
    /// the label of the button (the mail index is built again, not just emptied)
    pub clear_label: &'static str,
    /// what Clear does, shown before a clear that is slow or cannot be undone (USE-008); None: cleared at once
    pub confirm_text: Option<&'static str>,
    /// the cache has no retention setting: it mirrors current data (USE-020)
    pub kept_current: bool,
    /// Clear is the prune: it never removes more than the retention allows (the notes of the person, USE-029)
    pub clear_is_prune: bool,
    /// the task of a clear when it is not the generic one of the cache (the mail rebuild is the task of the mail view, JOB-016)
    pub task: Option<fn() -> crate::busy::Key>,
    /// where the data lives, for the dialog
    pub location: fn(&Places) -> PathBuf,
    /// size, entries and age (a background job)
    pub stats: fn(&Places) -> Result<CacheStats, String>,
    /// empty the cache
    pub clear: fn(&Places, MailCtx) -> Result<Freed, String>,
    /// remove what the retention settings no longer allow
    pub prune: fn(&Places, &CacheRetention, i64) -> Result<Freed, String>,
    /// the cache of an add-on: `stats` and `clear` above are not used, this is asked instead (EXT-016, EXT-091)
    pub addon: Option<&'static dyn AddonCache>,
    /// the add-on says the cache has a retention (`usage` with `retention`, EXT-102): its settings are the table `caches.addons.<key>`
    /// (USE-029), its prune is a `usage/prune` that the window sends (`AddonsApp::prune`), and Clear is that prune
    pub retention: bool,
}

/// What a cache must be by itself and next to the others: a name and a label for its button, and a name that is not another's.
fn fits(others: &[(&Key, &CacheDesc)], cache: &CacheDesc) -> Result<(), Error> {
    if cache.name.is_empty() || cache.clear_label.is_empty() {
        return Err(Error::Refused(format!("{} needs a name and a label for its button.", cache.key)));
    }
    if let Some((k, _)) = others.iter().find(|(_, o)| o.name == cache.name) {
        return Err(Error::Refused(format!("{} has the name of {k}.", cache.key)));
    }
    Ok(())
}

/// Add a cache to a registry; a key that is there or a name that is empty or there is refused.
pub fn register(reg: &mut Registry<CacheDesc>, cache: CacheDesc) -> Result<(), Error> {
    fits(&reg.iter().collect::<Vec<_>>(), &cache)?;
    let key = cache.key.clone();
    reg.register(key, cache)?;
    Ok(())
}

/// The descriptor of a cache that an add-on reports (EXT-016): kept current (no retention setting, EXT-045), cleared by
/// the add-on on request.
///
/// A cache that reports a `retention` (EXT-102, USE-029) is not kept current: it has the settings of `caches.addons.<key>`, its prune
/// is the retention the add-on carries out through the host (`usage/prune`), and Clear is the same routine ("Clean up now", after asking).
pub fn addon_cache(key: Key, name: &'static str, handle: &'static dyn AddonCache, retention: bool) -> CacheDesc {
    CacheDesc {
        key,
        name,
        clear_label: if retention { "Clean up now" } else { "Clear" },
        confirm_text: retention.then_some("The retention runs now: items older than the limit are moved to the vault's trash or anonymized, as the setting says, and nothing younger is touched. Git history and backups keep the older copies. Nothing happens while the retention is off or not confirmed."),
        kept_current: !retention,
        clear_is_prune: retention,
        task: None,
        location: |_| PathBuf::from("kept by the add-on"),
        stats: |_| Ok(Default::default()),
        clear: |_, _| Ok(Freed::default()),
        prune: no_prune,
        addon: Some(handle),
        retention,
    }
}

/// Register the cache of an add-on while the app runs (EXT-091): the same checks against the caches that are registered now.
/// The [`CacheId`] it returns is the place the cache has for good, even after [`unregister_live`].
pub fn register_live(cache: CacheDesc) -> Result<CacheId, Error> {
    let key = cache.key.clone();
    let probe = cache.clone();
    // (a cache that comes back with the same name and handle is the entry it had: nothing leaks)
    let same = |a: &CacheDesc, b: &CacheDesc| a.name == b.name && a.addon.is_some() && matches!((a.addon, b.addon), (Some(x), Some(y)) if std::ptr::addr_eq(x, y));
    caches().register(key, cache, |active| fits(active, &probe), same).map(|i| CacheId(i as u16))
}

/// Take the cache of `key` out of the lists (its add-on was switched off or removed, EXT-091); `cache-cleanup.json` keeps what
/// it recorded for it (EXT-050).
pub fn unregister_live(key: &Key) -> bool {
    caches().unregister(key)
}

fn no_prune(_: &Places, _: &CacheRetention, _: i64) -> Result<Freed, String> {
    Ok(Freed::default())
}

fn in_vault(places: &Places, f: impl FnOnce(&std::path::Path) -> Result<Freed, String>) -> Result<Freed, String> {
    match &places.vault {
        Some(v) => f(v),
        None => Ok(Freed::default()),
    }
}

/// The hashes of the vault's media files, which an import checks before it writes a file (IMP-099, ADR-0063 §2).
fn media_hashes(base: CacheDesc) -> CacheDesc {
    use crate::media::dedup;
    CacheDesc {
        name: "Media index",
        kept_current: true,
        location: |p| p.vault.as_ref().map(|v| dedup::file_in(v)).unwrap_or_else(|| PathBuf::from("(no vault open)")),
        stats: |p| Ok(p.vault.as_ref().map(|v| files::stats(&super::file_entry(&dedup::file_in(v)))).unwrap_or_default()),
        clear: |p, _| {
            in_vault(p, |v| {
                let freed = files::remove(&super::file_entry(&dedup::file_in(v)));
                dedup::reset(v);
                freed
            })
        },
        ..base
    }
}

/// Which person has which of the 12 automatic colours (PPL-008, ADR-0070): deleting it loses only the stickiness of the colours.
fn person_colours(base: CacheDesc) -> CacheDesc {
    use crate::people::colour::auto::file_in;
    CacheDesc {
        name: "Person colours",
        kept_current: true,
        location: |p| p.vault.as_ref().map(|v| file_in(v)).unwrap_or_else(|| PathBuf::from("(no vault open)")),
        stats: |p| Ok(p.vault.as_ref().map(|v| files::stats(&super::file_entry(&file_in(v)))).unwrap_or_default()),
        clear: |p, _| in_vault(p, |v| files::remove(&super::file_entry(&file_in(v)))),
        ..base
    }
}

/// A built-in cache that does nothing yet: each cache of [`builtin`] names what it changes.
fn base(name: &str) -> CacheDesc {
    CacheDesc {
        key: Key::core(name).expect("a built-in key is valid"),
        name: "",
        clear_label: "Clear",
        confirm_text: None,
        kept_current: false,
        clear_is_prune: false,
        task: None,
        location: |_| PathBuf::new(),
        stats: |_| Ok(Default::default()),
        clear: |_, _| Ok(Freed::default()),
        prune: no_prune,
        addon: None,
        retention: false,
    }
}

/// The registry with the caches built into Shale, in the order of the dialog.
pub fn builtin() -> Registry<CacheDesc> {
    use super::{empty_log, file_entry, mb};
    use crate::image_cache::cache_files;
    let all = [
        CacheDesc {
            name: "Social pictures",
            location: |p| p.pictures.clone(),
            stats: |p| Ok(files::stats(&cache_files(&p.pictures))),
            clear: |p, _| files::remove(&cache_files(&p.pictures)),
            prune: |p, r, now| files::remove(&files::over_limits(&cache_files(&p.pictures), now, r.picture_days, mb(r.picture_mb), None)),
            ..base("social_pictures")
        },
        CacheDesc {
            name: "Pictures from the web",
            location: |p| p.web_pictures.clone(),
            stats: |p| Ok(files::stats(&cache_files(&p.web_pictures))),
            clear: |p, _| files::remove(&cache_files(&p.web_pictures)),
            prune: |p, r, now| files::remove(&files::over_limits(&cache_files(&p.web_pictures), now, r.web_picture_days, mb(r.web_picture_mb), None)),
            ..base("web_pictures")
        },
        CacheDesc {
            name: "Social post index",
            location: |p| p.post_index.clone().unwrap_or_else(|| PathBuf::from("(in memory)")),
            stats: |p| match &p.post_index {
                Some(f) => crate::social::post_index::stats_file(f),
                None => Ok(Default::default()),
            },
            clear: |p, _| match &p.post_index {
                Some(f) => crate::social::post_index::clear_file(f),
                None => Ok(Freed::default()),
            },
            prune: |p, r, now| match &p.post_index {
                Some(f) => crate::social::post_index::prune_file(f, r.post_days, r.posts_per_account, now),
                None => Ok(Freed::default()),
            },
            ..base("post_index")
        },
        CacheDesc {
            name: "Mail index",
            clear_label: "Rebuild",
            confirm_text: Some(
                "The mail index is built again from the message files. This can take a while for a big mailbox; meanwhile mail does not sync. No message file is touched. Read and flagged marks come back with the next sync; local sent copies you chose to keep here may be listed again.",
            ),
            kept_current: true,
            task: Some(|| crate::mail::ui::MAIL_REBUILD),
            location: |p| p.mail_root.join("index.sqlite"),
            stats: |p| {
                let base = p.mail_root.join("index.sqlite");
                let bytes = ["", "-wal", "-shm"].iter().filter_map(|e| std::fs::metadata(format!("{}{e}", base.display())).ok()).map(|m| m.len()).sum();
                let entries = if base.exists() { crate::mail::db::open_reader(&base).ok().and_then(|c| c.query_row("SELECT COUNT(*) FROM messages", [], |r| r.get::<_, i64>(0)).ok()).unwrap_or(0) as u64 } else { 0 };
                Ok(CacheStats { bytes, entries, oldest: None, due: 0 })
            },
            clear: |p, mail| {
                let (store, cancel) = mail.ok_or("the mail store is not open")?;
                let before = (CacheId::MAIL_INDEX.descriptor().stats)(p)?.bytes;
                let n = store.rebuild_index(cancel).map_err(|e| e.0)?.ok_or(super::REBUILD_CANCELLED)?;
                let after = (CacheId::MAIL_INDEX.descriptor().stats)(p)?.bytes;
                Ok(Freed { bytes: before.saturating_sub(after), entries: n as u64 })
            },
            ..base("mail_index")
        },
        CacheDesc {
            name: "Mail index backups",
            location: |p| p.mail_root.join("index.backup-<date>.sqlite"),
            stats: |p| Ok(files::stats(&crate::mail::store::backup_files(&p.mail_root))),
            clear: |p, _| files::remove(&crate::mail::store::backup_files(&p.mail_root)),
            prune: |p, r, now| files::remove(&files::over_limits(&crate::mail::store::backup_files(&p.mail_root), now, None, None, r.mail_backups.map(u64::from))),
            ..base("mail_backups")
        },
        CacheDesc {
            name: "Damaged mail index copies",
            confirm_text: Some("The damaged copies of the mail index are deleted. They cannot be made again; Shale never needs them, they were kept in case you want to look into them."),
            location: |p| p.mail_root.join("index.sqlite.broken-<date>"),
            stats: |p| Ok(files::stats(&crate::mail::store::broken_files(&p.mail_root))),
            clear: |p, _| files::remove(&crate::mail::store::broken_files(&p.mail_root)),
            prune: |p, r, now| files::remove(&files::over_limits(&crate::mail::store::broken_files(&p.mail_root), now, r.broken_days, None, None)),
            ..base("mail_broken")
        },
        CacheDesc {
            name: "Tag words",
            kept_current: true,
            location: |p| p.vault.as_ref().map(|v| crate::import::tagwords::file_in(v)).unwrap_or_else(|| PathBuf::from("(no vault open)")),
            stats: |p| {
                Ok(match &p.vault {
                    Some(v) => files::stats(&file_entry(&crate::import::tagwords::file_in(v))),
                    None => Default::default(),
                })
            },
            clear: |p, _| in_vault(p, |v| files::remove(&file_entry(&crate::import::tagwords::file_in(v)))),
            ..base("tag_words")
        },
        CacheDesc {
            name: "Undo histories",
            confirm_text: Some("The undo history of every note of this vault is deleted, with the damaged copies of history files. u has nothing to undo afterwards, in the open notes too. They cannot be made again."),
            location: |p| p.vault.as_ref().map(|v| crate::device_local::local_dir(v).join("undo")).unwrap_or_else(|| PathBuf::from("(no vault open)")),
            stats: |p| {
                Ok(match &p.vault {
                    Some(v) => crate::undo::stats_of_files(v),
                    None => Default::default(),
                })
            },
            clear: |p, _| in_vault(p, crate::undo::clear_files),
            prune: |p, r, now| in_vault(p, |v| crate::undo::prune_files(v, now.max(0) as u64, r.undo_days)),
            ..base("undo_histories")
        },
        CacheDesc {
            name: "Input debug log",
            location: |p| p.debug_log.clone(),
            stats: |p| Ok(files::stats(&file_entry(&p.debug_log))),
            clear: |p, _| empty_log(&p.debug_log),
            prune: |p, r, _| match (file_entry(&p.debug_log).first(), mb(r.debug_log_mb)) {
                (Some(f), Some(limit)) if f.bytes > limit => empty_log(&p.debug_log),
                _ => Ok(Freed::default()),
            },
            ..base("debug_log")
        },
        CacheDesc {
            name: "Typst templates",
            confirm_text: Some("The Typst template packages that were downloaded are deleted. A template is downloaded again when you press Install in the PDF dialog."),
            kept_current: true,
            location: |p| p.typst_packages.clone(),
            stats: |p| Ok(files::tree_stats(&p.typst_packages)),
            clear: |p, _| files::tree_clear(&p.typst_packages),
            ..base("typst_packages")
        },
        // the copies of the system fonts that the Mermaid layout helper measured text with (USE-035, MERM-021)
        CacheDesc {
            name: "Mermaid fonts",
            confirm_text: Some("The copies of the fonts that Mermaid diagrams were measured with are deleted. They are made again from the fonts of your system when a diagram is drawn next."),
            kept_current: true,
            location: |p| crate::mermaid::fonts::font_cache(&p.mermaid),
            stats: |p| Ok(files::tree_stats(&crate::mermaid::fonts::font_cache(&p.mermaid))),
            clear: |p, _| files::tree_clear(&crate::mermaid::fonts::font_cache(&p.mermaid)),
            ..base("mermaid_fonts")
        },
        media_hashes(base("media_hashes")),
        // the reports of crashes of the window (CRASH-003, #1451): the 10 newest are kept by the writer, so there is no retention setting
        CacheDesc {
            name: "Crash reports",
            confirm_text: Some("The reports of crashes of Shale are deleted. They cannot be made again. Shale never needs them: they are kept so that you can look at them or send them to the Shale project."),
            kept_current: true,
            location: |p| p.crashes.clone(),
            stats: |p| Ok(files::tree_stats(&p.crashes)),
            clear: |p, _| files::tree_clear(&p.crashes),
            ..base("crash_reports")
        },
        person_colours(base("person_colours")),
    ];
    let mut reg = Registry::new();
    for cache in all {
        register(&mut reg, cache).expect("the built-in caches do not clash");
    }
    reg
}

/// The registered caches: the built-in ones first, in the order of the dialog, then the ones of add-ons that are registered
/// while the app runs (EXT-091).
pub fn caches() -> &'static Live<CacheDesc> {
    crate::registry::live::live_static!(CacheDesc, builtin)
}

/// A registered cache (USE-010…USE-017), in the order the dialog lists them.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CacheId(u16);

impl std::fmt::Debug for CacheId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CacheId({})", self.registry_key())
    }
}

impl CacheId {
    // the built-in caches, in the order `builtin` registers them (checked by a test)
    pub const SOCIAL_PICTURES: CacheId = CacheId(0);
    pub const WEB_PICTURES: CacheId = CacheId(1);
    pub const POST_INDEX: CacheId = CacheId(2);
    pub const MAIL_INDEX: CacheId = CacheId(3);
    pub const MAIL_BACKUPS: CacheId = CacheId(4);
    pub const MAIL_BROKEN: CacheId = CacheId(5);
    pub const TAG_WORDS: CacheId = CacheId(6);
    pub const UNDO_HISTORIES: CacheId = CacheId(7);
    pub const DEBUG_LOG: CacheId = CacheId(8);
    pub const TYPST_PACKAGES: CacheId = CacheId(9);
    pub const MERMAID_FONTS: CacheId = CacheId(10);
    pub const MEDIA_HASHES: CacheId = CacheId(11);
    pub const CRASH_REPORTS: CacheId = CacheId(12);
    pub const PERSON_COLOURS: CacheId = CacheId(13);

    /// Every registered cache, in the order of the dialog.
    pub fn all() -> Vec<CacheId> {
        caches().active().into_iter().map(|i| CacheId(i as u16)).collect()
    }

    /// The cache of a key; none for a cache that is not registered (an add-on that is not running or not installed).
    pub fn of_key(key: &Key) -> Option<CacheId> {
        caches().position(key).map(|i| CacheId(i as u16))
    }

    pub fn descriptor(self) -> &'static CacheDesc {
        caches().at(self.0 as usize).map(|(_, c)| c).expect("a CacheId is made from the registry, whose places stay")
    }

    /// The key in the registry, `<addon-id>/<name>`.
    pub fn registry_key(self) -> &'static Key {
        &self.descriptor().key
    }

    pub fn name(self) -> &'static str {
        self.descriptor().name
    }

    /// The label of the button (the mail index is built again, not just emptied).
    pub fn clear_label(self) -> &'static str {
        self.descriptor().clear_label
    }

    /// What Clear does, shown before a clear that is slow or cannot be undone (USE-008); None:
    /// the cache is cleared at once.
    pub fn confirm_text(self) -> Option<&'static str> {
        self.descriptor().confirm_text
    }

    /// The task of a clear or prune of this cache: one at a time per cache (USE-007, JOB-005).
    /// The rebuild of the mail index is the task of the mail view (JOB-016, `MAIL_REBUILD`), with Cancel.
    pub fn key(self) -> crate::busy::Key {
        match self.descriptor().task {
            Some(task) => task(),
            None => crate::busy::Key::new("data-usage-clear").with(self.registry_key().as_str()),
        }
    }

    /// What a clear or prune of this cache does, as the text of its task (JOB-004).
    pub fn working_text(self, kind: Kind) -> String {
        match (self, kind) {
            (CacheId::MAIL_INDEX, Kind::Clear) => "Rebuilding the mail index…".to_string(),
            (_, Kind::Clear) => format!("Clearing the {}…", self.name().to_lowercase()),
            (_, Kind::Prune) => format!("Cleaning up the {}…", self.name().to_lowercase()),
        }
    }

    /// The cache of an add-on that reports a retention (EXT-102, USE-029): its settings are the table `caches.addons.<key>`, which is
    /// [`CacheId::retention_key`].
    pub fn has_retention(self) -> bool {
        self.descriptor().retention
    }

    /// The key of the table of this cache's retention in `caches.addons` (`<add-on id>/<cache id>`); none for a cache without one.
    pub fn retention_key(self) -> Option<&'static str> {
        self.has_retention().then(|| self.registry_key().as_str())
    }

    /// The caches with no retention setting: they mirror current data (USE-020).
    pub fn kept_current(self) -> bool {
        self.descriptor().kept_current
    }

    /// The caches whose Clear is the prune: Clear never removes more than the retention allows (the notes of the person, USE-029).
    pub fn clear_is_prune(self) -> bool {
        self.descriptor().clear_is_prune
    }

    /// The text that is stored: the name of a built-in cache, the key of another.
    pub(super) fn stored(self) -> &'static str {
        let key = self.registry_key();
        if key.is_core() {
            key.name()
        } else {
            key.as_str()
        }
    }

    /// The cache a stored text names (a bare name is a built-in one).
    pub(super) fn from_stored(text: &str) -> Option<CacheId> {
        let key = if text.contains('/') { Key::parse(text).ok()? } else { Key::core(text).ok()? };
        CacheId::of_key(&key)
    }
}

impl Serialize for CacheId {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.stored())
    }
}

impl<'de> Deserialize<'de> for CacheId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<CacheId, D::Error> {
        let text = String::deserialize(d)?;
        CacheId::from_stored(&text).ok_or_else(|| serde::de::Error::custom(format!("unknown cache `{text}`")))
    }
}
