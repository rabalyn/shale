//! The holding window of the chat archive (CHAT-443, #828): archive notes of chats (`type: chat-*`)
//! and the `z_media/` files they link are left out of the snapshots of the file history and of the
//! sync commits until they have been unchanged for a while (24 hours by default). A deleted message
//! (CHAT-440) then very often never reached any history, and nothing has to be rewritten.
//!
//! The files stay where they are: they are only not staged yet, so a sync never deletes or moves
//! them, and the next one after the window commits them like any other file. Excluded by path in
//! the commit step, never through `.gitignore`.

use crate::media::MediaFolder;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// What is held, and since when a file counts as young.
#[derive(Clone, Debug)]
pub struct Holding {
    /// The folders of the chat archive, relative to the vault: the one below the addons folder (`addons/Chat`) and, until
    /// the move of the vault has run (ADDON-020), the old one the setting names (`Chat`).
    pub folders: Vec<PathBuf>,
    /// The addons folder, vault-relative (`addons`; empty when the setting is no folder name): files below it that a note links
    /// are held with it (ADDON-019).
    pub addons: String,
    /// A note younger than this is held; zero: nothing is held.
    pub window: Duration,
    /// The clock (a test sets it).
    pub now: SystemTime,
}

impl Holding {
    /// The window of the settings (`chat_hold_hours`) at this moment.
    pub fn new(folders: Vec<PathBuf>, addons: String, hours: u32) -> Holding {
        Holding { folders, addons, window: Duration::from_secs(u64::from(hours) * 3600), now: SystemTime::now() }
    }

    /// The holding window of the settings (the chat archive's folder and `chat_hold_hours`); a folder that is no folder of the
    /// vault holds nothing. The window's sync and `shale sync now` (CLI-034) both ask this.
    pub fn of_config(vdata: &crate::vault_state::VaultData, cfg: &crate::config::Config) -> Option<Holding> {
        // the setting is always below the addons folder and names no old vault folder (ADDON-039)
        let folders: Vec<PathBuf> = crate::addons::source_path(&vdata.root, &vdata.settings, crate::source_folders::Source::Chat, &cfg.chat_archive_folder).ok().map(|p| p.into_path_buf()).into_iter().collect();
        let addons = crate::addons::path::check_addons_name(&vdata.settings.addons_folder).ok().map(|p| crate::vault::rel_to_string(p.as_path())).unwrap_or_default();
        (!folders.is_empty()).then(|| Holding::new(folders, addons, cfg.chat_hold_hours))
    }
}

/// The files that are not committed now: the young archive notes of the chat folder and the files
/// of the media folder they link. Vault-relative, in the order they were found.
pub fn held(vault: &Path, h: &Holding) -> Vec<PathBuf> {
    let mut out = vec![];
    if h.window.is_zero() {
        return out;
    }
    let media = crate::media::MediaFolder::load(vault);
    let mut notes = vec![];
    for folder in &h.folders {
        notes_below(&vault.join(folder), folder, &mut notes);
    }
    for rel in notes {
        let abs = vault.join(&rel);
        let young = match std::fs::metadata(&abs).and_then(|m| m.modified()) {
            Ok(t) => h.now.duration_since(t).map_or(true, |age| age < h.window),
            Err(_) => false,
        };
        if !young {
            continue;
        }
        let Ok(text) = crate::fsutil::read_to_string(&abs) else { continue };
        if !crate::note_rules::is_note(&text) {
            continue;
        }
        for file in media_links(&text, &media, &h.addons) {
            if vault.join(&file).is_file() && !out.contains(&file) {
                out.push(file);
            }
        }
        out.push(rel);
    }
    out
}

/// Every note of the vault, for a look that acts on what it does **not** find (CHAT-586): `unlisted` gets the folders that cannot be listed and the drives inside the vault that are away.
pub(crate) fn notes_of_vault(root: &Path, out: &mut Vec<PathBuf>, unlisted: &mut Vec<PathBuf>) {
    notes_below_checked(root, Path::new(""), out, unlisted);
    for folder in super::drives::not_seen(root) {
        if !unlisted.contains(&folder) {
            unlisted.push(folder);
        }
    }
}

/// The Markdown files below `dir` (not the hidden ones), as paths below `rel`.
pub(crate) fn notes_below(dir: &Path, rel: &Path, out: &mut Vec<PathBuf>) {
    notes_below_checked(dir, rel, out, &mut vec![]);
}

/// [`notes_below`] that also says which folders could not be listed (a folder that is not there is none): `unlisted` gets their paths below the folder `rel` was taken from, the folder
/// of an entry that cannot be read too. The same notes are found as by [`notes_below`] (CHAT-578).
pub(crate) fn notes_below_checked(dir: &Path, rel: &Path, out: &mut Vec<PathBuf>, unlisted: &mut Vec<PathBuf>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(_) => return unlisted.push(rel.to_path_buf()),
    };
    let mut entries: Vec<_> = entries
        .filter_map(|e| {
            if e.is_err() {
                unlisted.push(rel.to_path_buf());
            }
            e.ok()
        })
        .collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(kind) = e.file_type() else { continue };
        if name.starts_with('.') || kind.is_symlink() {
            continue;
        }
        // (the name as the file system has it: one that is not UTF-8 is a real file, #1483)
        let child = rel.join(e.file_name());
        if kind.is_dir() {
            notes_below_checked(&e.path(), &child, out, unlisted);
        } else if name.to_lowercase().ends_with(".md") {
            out.push(child);
        }
    }
}

/// The files of the media folder (or of `z_media/`, the old default, VAULT-053) a text links (`![[z_media/…]]`,
/// `[[z_media/…|name]]`), vault paths, and the files of an addon's `data/` folder below the addons folder `addons`
/// (`[[addons/Chat/data/2026/12/<note> files/x.png]]`, ADDON-009).
pub fn media_links(text: &str, media: &MediaFolder, addons: &str) -> Vec<PathBuf> {
    let mut out = vec![];
    let mut rest = text;
    while let Some(i) = rest.find("[[") {
        let after = &rest[i + 2..];
        let Some(end) = after.find("]]") else { break };
        let target = crate::markdown::wiki_split(&after[..end]).0.split('#').next().unwrap_or("").trim();
        let plain = !target.split('/').any(|p| p == ".." || p.is_empty());
        let in_data = !addons.is_empty() && target.strip_prefix(addons).is_some_and(|r| r.starts_with('/') && r.split('/').skip(2).any(|p| p == "data"));
        if media.holds_link(target) || (plain && in_data) {
            let p = PathBuf::from(target);
            if !out.contains(&p) {
                out.push(p);
            }
        }
        rest = &after[end + 2..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const ARCHIVE: &str = "---\ntype: chat-archive\nnetwork: matrix\naccount: \"@ada:x\"\n---\n\n# Dev\n\n#### 09:12 · Ben\n\n![[z_media/2026/11/a.png]] ^m-1\n";

    fn vault(tag: &str) -> (PathBuf, test_dir::TestDir) {
        let d = test_dir::TestDir::new(tag);
        let v = d.join("vault");
        fs::create_dir_all(v.join("Chat/ada-x/Dev/2026-11")).unwrap();
        fs::create_dir_all(v.join("z_media/2026/11")).unwrap();
        fs::write(v.join("Chat/ada-x/Dev/2026-11/Dev 2026-11-27.md"), ARCHIVE).unwrap();
        fs::write(v.join("Chat/own.md"), "# my own note in the chat folder\n").unwrap();
        fs::write(v.join("z_media/2026/11/a.png"), b"png").unwrap();
        fs::write(v.join("z_media/2026/11/other.png"), b"png").unwrap();
        (v, d)
    }

    fn holding(hours: u32, later: Duration) -> Holding {
        Holding { folders: vec![PathBuf::from("Chat")], addons: "addons".into(), window: Duration::from_secs(u64::from(hours) * 3600), now: SystemTime::now() + later }
    }

    fn note() -> PathBuf {
        Path::new("Chat").join("ada-x").join("Dev").join("2026-11").join("Dev 2026-11-27.md")
    }

    // spec: VAULT-053, CHAT-443
    #[test]
    fn the_files_of_the_chosen_media_folder_are_held_too() {
        let (v, _d) = vault("hold-chosen-folder");
        fs::create_dir_all(v.join("Pics")).unwrap();
        fs::create_dir_all(v.join(".shale")).unwrap();
        fs::write(v.join(".shale/settings.json"), r#"{"media": {"folder": "Pics", "dated": false}}"#).unwrap();
        fs::write(v.join("Pics/p.png"), b"png").unwrap();
        let text = format!("{ARCHIVE}\n![[Pics/p.png]]\n");
        fs::write(v.join("Chat/ada-x/Dev/2026-11/Dev 2026-11-27.md"), text).unwrap();
        let held = held(&v, &holding(24, Duration::ZERO));
        assert_eq!(held, vec![PathBuf::from("z_media/2026/11/a.png"), PathBuf::from("Pics/p.png"), note()], "the old default and the chosen folder");
    }

    // spec: CHAT-443
    #[test]
    fn a_young_archive_note_and_the_files_it_links_are_held_and_nothing_else() {
        let (v, _d) = vault("hold-young");
        let held = held(&v, &holding(24, Duration::ZERO));
        assert_eq!(held, vec![PathBuf::from("z_media/2026/11/a.png"), note()], "the note's own link first; the note of a person and the other file stay");
    }

    // spec: CHAT-443, DATA-026
    #[test]
    fn data_026_a_young_archive_note_that_starts_with_a_byte_order_mark_and_its_media_file_are_held() {
        let (v, _d) = vault("hold-mark");
        fs::write(v.join(note()), format!("\u{feff}{ARCHIVE}")).unwrap();
        // the break: in `note_types::type_value` take out `crate::vault::without_mark`: `chat::archive::notes::kind_of` then finds no type behind the mark, `is_note` is false and the marked note is committed and synced (the only guard on this path)
        let held = held(&v, &holding(24, Duration::ZERO));
        assert_eq!(held, vec![PathBuf::from("z_media/2026/11/a.png"), note()]);
    }

    // spec: CHAT-443
    #[test]
    fn after_the_window_nothing_is_held_and_zero_hours_switch_it_off() {
        let (v, _d) = vault("hold-old");
        assert!(held(&v, &holding(24, Duration::from_secs(25 * 3600))).is_empty(), "unchanged for the window: committed like any note");
        assert_eq!(held(&v, &holding(24, Duration::from_secs(23 * 3600))).len(), 2, "not yet");
        assert!(held(&v, &holding(0, Duration::ZERO)).is_empty(), "0 hours: off");
        let still = holding(24, Duration::ZERO);
        assert!(held(&v, &Holding { folders: vec![PathBuf::from("Nowhere")], ..still }).is_empty(), "a folder that is not there holds nothing");
    }

    // spec: CHAT-443, ADDON-019
    #[test]
    fn a_young_note_below_the_addons_folder_and_the_files_in_its_data_folder_are_held() {
        let d = test_dir::TestDir::new("hold-addons");
        let v = d.join("vault");
        let (note, file) = (Path::new("addons/Chat/ada-x/Dev/2026/11/Dev 2026-11-27.md"), Path::new("addons/Chat/data/2026/11/Dev 2026-11-27 files/a.png"));
        for (p, text) in [(note, ARCHIVE.replace("z_media/2026/11/a.png", "addons/Chat/data/2026/11/Dev 2026-11-27 files/a.png")), (file, "png".to_string())] {
            fs::create_dir_all(v.join(p).parent().unwrap()).unwrap();
            fs::write(v.join(p), text).unwrap();
        }
        let h = Holding { folders: vec![PathBuf::from("addons/Chat"), PathBuf::from("Chat")], ..holding(24, Duration::ZERO) };
        assert_eq!(held(&v, &h), vec![file.to_path_buf(), note.to_path_buf()]);
    }

    // spec: CHAT-443
    #[test]
    fn links_to_the_media_folder_are_found_in_every_form_and_nothing_outside_it() {
        let t = "![[z_media/a.png]] [[z_media/2026/b.pdf|the paper]] ![[z_media/c.png#page=2]] [[Other note]] ![[../z_media/d.png]] [[z_media/]] ![[z_media/a.png]] [[z_media/x";
        let media = crate::media::MediaFolder::default();
        assert_eq!(media_links(t, &media, "addons"), vec![PathBuf::from("z_media/a.png"), PathBuf::from("z_media/2026/b.pdf"), PathBuf::from("z_media/c.png")]);
        // the files of an addon's data folder are links too, but only below the addons folder and only in `data/`
        let t = "![[addons/Chat/data/2026/12/Day files/a.png]] [[addons/Chat/2026/12/Day]] [[other/data/x.png]] [[addons/data]] ![[addons/Chat/data/../x.png]]";
        assert_eq!(media_links(t, &media, "addons"), vec![PathBuf::from("addons/Chat/data/2026/12/Day files/a.png")]);
        assert!(media_links(t, &media, "").is_empty(), "no usable addons folder: only the media folder counts");
    }
}
