//! What the move finds (ADDON-020, ADDON-021, ADR-0058 §5.1): the notes of the sources that are outside
//! the addons folder, the folder, the month and the files each goes with. Pure: it reads the index
//! of the vault and the settings, and touches the disk only to tell whether an old folder is there
//! and for the date of a note that has none.
//!
//! A note is found **by the settings** (the notes of a source's old folder: the web clipper's clip
//! folder) and **by type** (`chat-*`, `social-post`, an `email` or `event` with the mark `imported`,
//! IMP-076) wherever it lies. Never found: anything in the person's own folders (the people folder,
//! `z_media/`, ADDON-015), anything already below the addons folder, hidden folders, and Zammad
//! (ADDON-029). A mail or event without the mark, or in the Import dialog's folder, is the person's own.

use super::Inputs;
use crate::addons::layout::{self, Month};
use crate::gitsync::ignore::clean_folder;
use crate::source_folders::Source;
use crate::vault::{kind_of, rel_to_string, FileKind, Vault};
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

/// The sources whose files the move takes: the released ones. Zammad ships in its final layout and is never
/// moved (ADDON-029).
pub fn is_moved(source: Source) -> bool {
    !matches!(source, Source::ZammadTickets | Source::ZammadContacts)
}

/// The addons the move takes (`Source::ALL` without Zammad).
pub fn moved_sources() -> impl Iterator<Item = Source> {
    Source::ALL.into_iter().filter(|s| is_moved(*s))
}

/// A file of a note that goes with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileMove {
    pub from: PathBuf,
    /// Another note embeds it as well: it is copied and the original stays (ADR-0058 §5.1).
    pub copy: bool,
}

/// One note to move.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub from: PathBuf,
    pub source: Source,
    /// The folder of the notes' dated folders, relative to the addons folder (`Chat/ada.test/Development`).
    pub notes_value: String,
    /// The source folder below which `data/` is, relative to the addons folder (`Chat`).
    pub data_value: String,
    pub month: Month,
    pub files: Vec<FileMove>,
}

/// An old folder of a source: where it is, and what its setting becomes (ADDON-021).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Old {
    pub source: Source,
    /// The vault-relative folder outside the addons folder that exists.
    pub folder: String,
    /// The setting's value after the move: the last name of the folder, relative to the addons folder.
    pub value: String,
}

/// What is to be moved.
#[derive(Debug, Default)]
pub struct Plan {
    pub items: Vec<Item>,
    /// The old folders the settings name that exist, by source (the setting is rewritten when nothing of it is left).
    pub olds: Vec<Old>,
}

impl Plan {
    /// Nothing to move.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

fn below(path: &str, dir: &str) -> bool {
    path == dir || path.strip_prefix(dir).is_some_and(|rest| rest.starts_with('/'))
}

/// The setting's `value` as an old folder: vault-relative, outside the addons folder, and there on disk.
fn old_folder(root: &Path, addons: &str, source: Source, value: &str) -> Option<Old> {
    let folder = clean_folder(value)?;
    if below(&folder, addons) || !root.join(&folder).is_dir() {
        return None;
    }
    let last = folder.rsplit('/').next().unwrap_or(&folder).to_string();
    Some(Old { source, folder, value: last })
}

fn front<'a>(fm: &'a [(String, Vec<String>)], key: &str) -> Option<&'a str> {
    fm.iter().find(|(k, _)| k == key).and_then(|(_, v)| v.first()).map(|s| s.trim()).filter(|s| !s.is_empty())
}

/// `2026-11-27 10:00` → (2026, 11).
fn month_in(text: &str) -> Option<Month> {
    let b = text.as_bytes();
    let ok = b.len() >= 7 && b[..4].iter().all(u8::is_ascii_digit) && b[4] == b'-' && b[5..7].iter().all(u8::is_ascii_digit);
    let (y, m) = (text.get(..4)?.parse::<i32>().ok()?, text.get(5..7)?.parse::<u32>().ok()?);
    (ok && (1..=12).contains(&m)).then_some((y, m))
}

/// The month of a note (ADDON-010): its own date as the front matter says, else the date its name starts with, else the month of
/// its file (the month Shale first wrote it).
fn month_of_note(root: &Path, rel: &Path, fm: &[(String, Vec<String>)]) -> Month {
    let own = ["date", "start", "month"].iter().find_map(|k| front(fm, k).and_then(month_in));
    let named = || rel.file_name().and_then(|n| n.to_str()).and_then(month_in);
    let written = || {
        let secs = std::fs::metadata(root.join(rel)).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64);
        layout::kept_month(None, secs.unwrap_or_else(crate::calendar::time::now))
    };
    own.or_else(named).unwrap_or_else(written)
}

fn is_date_level(name: &str) -> bool {
    name.len() == 7 && name.as_bytes()[4] == b'-' && month_in(name).is_some()
}

/// The room's folder of an old chat note below its old chat folder `old`: the parents below it without the
/// `YYYY-MM` level of the first layout (`ada.test/Development`); None when it is not below it or has no parents.
fn room_of_old(old: &str, rel: &Path) -> Option<String> {
    let parent = rel.parent()?.strip_prefix(old).ok()?;
    let mut parts: Vec<String> = parent.components().filter_map(|c| if let Component::Normal(n) = c { Some(n.to_string_lossy().into_owned()) } else { None }).collect();
    if parts.last().is_some_and(|l| is_date_level(l)) {
        parts.pop();
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// What the note is, if it is one of a moved source.
struct Found {
    source: Source,
    notes_value: String,
    data_value: String,
}

/// The values of the settings after the move, per source.
struct Values {
    chat: String,
    clips: String,
}

fn classify(olds: &[Old], values: &Values, rel: &Path, fm: &[(String, Vec<String>)]) -> Option<Found> {
    let old_of = |s: Source| olds.iter().find(|o| o.source == s);
    let kind = front(fm, "type")?;
    if kind.starts_with("chat-") {
        let room = old_of(Source::Chat).and_then(|o| room_of_old(&o.folder, rel)).unwrap_or_else(|| {
            let part = |k: &str, fallback: &str| front(fm, k).map(|v| v.trim_start_matches('@').to_string()).filter(|v| !v.is_empty()).unwrap_or_else(|| fallback.to_string());
            let dir = crate::chat::archive::room_dir(Path::new(""), &part("account", "account"), &part("room", "room"));
            rel_to_string(&dir)
        });
        return Some(Found { source: Source::Chat, notes_value: format!("{}/{room}", values.chat), data_value: values.chat.clone() });
    }
    if kind == "social-post" {
        let folder = Source::SocialImport.default_folder().to_string();
        return Some(Found { source: Source::SocialImport, notes_value: folder.clone(), data_value: folder });
    }
    let imported = front(fm, crate::source_folders::IMPORTED_KEY).is_some();
    if imported && (kind == "email" || kind == "event") {
        let folder = Source::MailImport.default_folder().to_string();
        return Some(Found { source: Source::MailImport, notes_value: folder.clone(), data_value: folder });
    }
    if kind == "web-clip" {
        let clip = old_of(Source::Clips)?;
        if below(&rel_to_string(rel), &clip.folder) {
            return Some(Found { source: Source::Clips, notes_value: values.clips.clone(), data_value: values.clips.clone() });
        }
    }
    None
}

/// Find what the move has to do in the vault, now.
pub fn make(vault: &Vault, inputs: &Inputs) -> Plan {
    let root = vault.root.as_path();
    let Ok(addons) = crate::addons::path::check_addons_name(&inputs.settings.addons_folder) else { return Plan::default() };
    let addons = rel_to_string(addons.as_path());
    let mut olds: Vec<Old> = Vec::new();
    let mut want = |source: Source, value: &str| {
        if let Some(o) = old_folder(root, &addons, source, value).filter(|o| !crate::addons::is_own_folder(&inputs.settings, &o.folder)) {
            olds.push(o);
        }
    };
    for source in moved_sources() {
        // the setting that names the old folder of the source; the mail import has none (the dialog's folder is the person's own)
        match source {
            Source::Chat => want(source, &inputs.chat),
            Source::Clips => inputs.clips.iter().for_each(|c| want(source, c)),
            // the posts of an old vault: the folder named by the last saved post (or `Social`); it takes its posts by their type
            Source::SocialImport => want(source, if inputs.social.trim().is_empty() { crate::source_folders::SOCIAL_FOLDER } else { &inputs.social }),
            _ => {}
        }
    }
    let new_value = |source: Source, value: &str| olds.iter().find(|o| o.source == source).map(|o| o.value.clone()).unwrap_or_else(|| if value.trim().is_empty() { source.default_folder().to_string() } else { value.trim().to_string() });
    let values = Values { chat: new_value(Source::Chat, &inputs.chat), clips: new_value(Source::Clips, inputs.clips.as_deref().unwrap_or("")) };

    // who links to which file
    let mut linkers: HashMap<&Path, HashSet<&Path>> = HashMap::new();
    let notes = vault.notes.iter().map(|(p, n)| (p, &**n)).chain(vault.drawings.iter());
    for (src, n) in notes {
        for r in n.resolved.iter().flatten() {
            if kind_of(r) == FileKind::Other {
                linkers.entry(r.as_path()).or_default().insert(src.as_path());
            }
        }
    }

    let mut paths: Vec<&PathBuf> = vault.notes.keys().collect();
    paths.sort();
    let mut items: Vec<Item> = Vec::new();
    // the old attachments of a source are in the media folder the vault chose (VAULT-053) or in the old default `z_media/`
    let media = crate::media::MediaFolder::load(root);
    for rel in paths {
        let text = rel_to_string(rel);
        if rel.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.')) || below(&text, &addons) {
            continue;
        }
        let parent = rel.parent().map(rel_to_string).unwrap_or_default();
        if crate::addons::is_own_folder(&inputs.settings, &parent) {
            continue;
        }
        let Some(n) = vault.notes.get(rel) else { continue };
        if n.unreadable.is_some() || !n.text.starts_with("---") {
            continue;
        }
        let fm = crate::markdown::front_matter_values(&n.text);
        let Some(found) = classify(&olds, &values, rel, &fm) else { continue };
        let stem = rel.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let own_files = rel.parent().map(|p| p.join(format!("{stem} files")));
        let source_old = olds.iter().find(|o| o.source == found.source).map(|o| o.folder.as_str());
        let mut files: Vec<FileMove> = Vec::new();
        for target in n.resolved.iter().flatten() {
            let f = rel_to_string(target);
            if kind_of(target) != FileKind::Other || below(&f, &addons) || files.iter().any(|m| m.from == *target) {
                continue;
            }
            let in_media = media.holds_link(&f);
            let parent = target.parent().map(rel_to_string).unwrap_or_default();
            if !in_media && crate::addons::is_own_folder(&inputs.settings, &parent) {
                continue;
            }
            let in_scope = in_media || source_old.is_some_and(|o| below(&f, o)) || own_files.as_ref().is_some_and(|d| target.starts_with(d));
            if !in_scope {
                continue;
            }
            let copy = linkers.get(target.as_path()).is_some_and(|l| l.iter().any(|s| *s != rel.as_path()));
            files.push(FileMove { from: target.clone(), copy });
        }
        items.push(Item { from: rel.clone(), source: found.source, notes_value: found.notes_value, data_value: found.data_value, month: month_of_note(root, rel, &fm), files });
    }
    Plan { items, olds }
}
