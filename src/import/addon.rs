//! Where an imported mail, event or saved post goes (ADR-0058, #890): below its source folder in
//! the addons folder, in the dated layout (IMP-003, IMP-004, SOC-012, ADDON-009 to ADDON-013).
//!
//! ```text
//! addons/Mail[/<free>]/<YYYY>/<MM>/<YYYY-MM-DD Subject>.md
//! addons/Mail/data/<YYYY>/<MM>/<YYYY-MM-DD Subject> files/<attachment>
//! ```
//!
//! The month is the item's own (a mail's `Date`, an event's start, a post's date), in local time.
//! The Import dialog's folder box is the **free subfolder** below the source folder
//! ([`free_of`]); the date levels always follow it. Every path is checked each time it is used
//! (ADDON-006): a refusal names the setting and writes nothing.

use super::{Item, Options, Source};
use crate::addons::layout::{self, Month};
use crate::addons::path::addon_path;
use crate::source_folders::Source as Addon;
use crate::vault::Vault;
use std::io;
use std::path::{Path, PathBuf};

/// The addon an item is written into: mails and events go to the mail import folder, saved posts
/// to the social import folder; every other item is the person's own and goes where they chose.
pub fn of_source(source: &Source) -> Option<Addon> {
    match source {
        Source::Email { .. } | Source::Event { .. } => Some(Addon::MailImport),
        Source::Social { .. } => Some(Addon::SocialImport),
        _ => None,
    }
}

/// The addon the Import dialog's folder box is about: the one that **every** ticked item goes to (every item, when none is ticked).
/// With a mix (or only own items) the box is the vault folder of the own items, as before.
pub fn of_items(items: &[Item]) -> Option<Addon> {
    // with nothing ticked (all imported before) the items as they are decide, so ticking one does not change the box
    let ticked = items.iter().any(|i| i.include);
    let mut kinds = items.iter().filter(|i| i.include || !ticked).map(|i| of_source(&i.source));
    let first = kinds.next()??;
    kinds.all(|k| k == Some(first)).then_some(first)
}

/// The month of an item (ADDON-010): a mail's date, an event's start, a post's date, in local time;
/// an item with no date goes into the month of now, which its note then keeps.
pub fn month_of_item(source: &Source) -> Month {
    // no date of its own: the month it is first written in (kept by its note from then on, ADDON-010)
    let undated = || layout::kept_month(None, crate::time::now());
    match source {
        Source::Email { mail, .. } => mail.date.map(layout::month_of).unwrap_or_else(undated),
        Source::Event { event, .. } => {
            let (y, m, _) = super::event_ymd(event);
            (y, m)
        }
        Source::Social { saved, .. } => saved.thread.first().map(|p| p.created_at).filter(|t| *t != 0).map(layout::month_of).unwrap_or_else(undated),
        _ => unreachable!("only a mail, an event and a post go below a source folder"),
    }
}

/// The vault-relative source folder of `addon` (`addons/Mail`), checked as text and on the resolved
/// path (ADDON-006); a refusal names the setting.
pub fn source_dir(root: &Path, o: &Options, addon: Addon) -> Result<PathBuf, String> {
    addon_path(root, &o.addons_folder, addon.setting_name(), addon.default_folder()).map(|p| p.into_path_buf()).map_err(|e| e.to_string())
}

/// The free subfolder the dialog's folder box holds for `addon` in `o`.
fn free_of_options(o: &Options, addon: Addon) -> &str {
    match addon {
        Addon::SocialImport => &o.social_free,
        _ => &o.mail_free,
    }
}

/// Where one item goes: its note, and the folder of its files (made when the first file is saved).
#[derive(Debug, PartialEq, Eq)]
pub struct Target {
    /// vault-relative path of the note, a free name
    pub note: PathBuf,
    /// vault-relative folder of the item's files, `<source>/data/<YYYY>/<MM>/<note name> files`
    pub files: PathBuf,
}

/// The note and the files folder of an item imported into `addon` with the title `title`
/// (`YYYY-MM-DD Subject`) in `month` (ADDON-009, ADDON-013). `longest_file` is the length of the
/// longest file name that goes in the files folder, for the Windows limit (ADDON-026). Checks the
/// source folder and the free subfolder on the resolved path; writes nothing.
pub fn target(vault: &Vault, o: &Options, addon: Addon, month: Month, title: &str, longest_file: usize) -> Result<Target, String> {
    target_within(layout::platform_limit(), vault, o, addon, month, title, longest_file)
}

/// [`target`] with the path limit as a parameter, so the Windows rule is tested on every system.
pub fn target_within(limit: Option<usize>, vault: &Vault, o: &Options, addon: Addon, month: Month, title: &str, longest_file: usize) -> Result<Target, String> {
    let root = vault.root.as_path();
    let source = source_dir(root, o, addon)?;
    let free = free_of_options(o, addon).trim();
    if !free.is_empty() {
        // the free subfolder is checked on the resolved path with the source folder
        addon_path(root, &o.addons_folder, addon.setting_name(), &format!("{}/{free}", addon.default_folder())).map_err(|e| e.to_string())?;
    }
    let notes = layout::notes_dir(&source, Some(free), month).map_err(|r| format!("{}: {r}", addon.setting_name()))?;
    let data = layout::data_dir(&source, month);
    let (prefix, rest) = split_date(title);
    // on Windows only the title part is shortened, when the note or its longest file would pass the limit
    let fitted = layout::fit_name(limit, &root.join(&notes), &root.join(&data), longest_file, prefix, rest, ".md");
    let fitted = fitted.strip_suffix(".md").unwrap_or(&fitted);
    let note = vault.new_note_path_max(&notes, fitted, crate::fsutil::MADE_NAME_MAX);
    let name = note.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut files = layout::item_files_dir(&source, month, &name);
    if root.join(&files).exists() {
        let numbered = layout::free_name(&root.join(&data), &layout::files_dir_name(&name), true);
        files = data.join(numbered);
    }
    Ok(Target { note, files })
}

/// Where an item goes that was imported before (ADDON-012): its **existing** note, which the import
/// replaces, and the files folder of that note, `<source>/data/<YYYY>/<MM>/<note name> files`, whose
/// files of the same name are replaced too. The note stays where it is, also when the person moved
/// it within the source folder. The source folder is checked like for a new note (ADDON-006).
pub fn target_over(vault: &Vault, o: &Options, addon: Addon, month: Month, existing: &Path) -> Result<Target, String> {
    let source = source_dir(&vault.root, o, addon)?;
    let name = existing.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Ok(Target { note: existing.to_path_buf(), files: layout::item_files_dir(&source, month, &name) })
}

/// `2026-12-01 Subject` → (`2026-12-01 `, `Subject`); a title without a date has no prefix.
fn split_date(title: &str) -> (&str, &str) {
    let b = title.as_bytes();
    let dated = b.len() > 11 && b[..10].iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() }) && b[10] == b' ';
    if dated {
        title.split_at(11)
    } else {
        ("", title)
    }
}

/// Whether `dir` holds a file called `name`, case ignored.
fn name_taken(dir: &Path, name: &str) -> bool {
    dir.join(name).exists() || std::fs::read_dir(dir).into_iter().flatten().flatten().any(|e| e.file_name().to_string_lossy().to_lowercase() == name.to_lowercase())
}

/// Save `data` as a file called `name` in the vault-relative folder `dir` (made when needed): a
/// portable name, a taken name gets a number and nothing is overwritten (ADDON-013, DATA-013),
/// never through a link (SEC-047), never a note (SEC-041). With `replace` (a re-import, ADDON-012) a
/// file of that name is replaced instead of numbered, (the caller keeps a copy of what differs in the trash first, [`keep_before_replacing`]). The file comes from a server (a mail, a calendar, a
/// post), so a type that does not open at once gets the harmless suffix and the file is marked as downloaded
/// (SEC-091). Returns the vault-relative path.
pub fn save(root: &Path, dir: &Path, name: &str, data: &[u8], replace: bool) -> io::Result<PathBuf> {
    let abs = files_folder(root, dir)?;
    let portable = portable_of(name);
    if replace {
        // (what is there and differs went to the trash before the item began, `keep_before_replacing`, #1376)
        crate::fsutil::write_atomic_in(root, &abs.join(&portable), data)?;
        let _ = crate::opener::mark_downloaded(&abs.join(&portable), None);
        return Ok(dir.join(&portable));
    }
    for _ in 0..10_000 {
        // two names that differ in case are one file on Windows and macOS: they are numbered here on every system, so a vault gives the same names everywhere
        let free = layout::free_name_with(&portable, false, |n| name_taken(&abs, n));
        match crate::fsutil::create_new(&abs.join(&free), data) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            r => {
                r?;
                let _ = crate::opener::mark_downloaded(&abs.join(&free), None);
                return Ok(dir.join(free));
            }
        }
    }
    Err(io::Error::other("no free name for the file"))
}

/// The numbering of the vault for a name that is taken by a rule of the caller (`save_again`).
pub(super) fn free_name_with(name: &str, taken: impl Fn(&str) -> bool) -> String {
    layout::free_name_with(name, false, taken)
}

/// The folder `dir` (vault-relative) of an item's files, made when needed: its path is checked first, never through a link (SEC-047).
pub(super) fn files_folder(root: &Path, dir: &Path) -> io::Result<PathBuf> {
    let abs = root.join(dir);
    crate::vault::write_path(root, &abs)?;
    std::fs::create_dir_all(&abs)?;
    Ok(abs)
}

/// The name a file called `name` is saved under (ADDON-013, DATA-013).
pub fn portable_of(name: &str) -> String {
    let clean = crate::media::outside_file_name(&crate::opener::remote_file_name(name));
    let safe = crate::markdown::link_safe_name(if clean.is_empty() { "file" } else { &clean });
    // room for a number: the whole name stays within the portable limit
    let portable = crate::fsutil::portable_name(&safe, crate::fsutil::MADE_NAME_MAX - 8);
    if portable.trim().is_empty() {
        "file".to_string()
    } else {
        portable
    }
}

/// Before a re-import replaces anything of an item (ADDON-012, #1376, ADR-0003): a copy of the note `note` (when `keep_note`) and of **every** file of `files` (name and
/// bytes as [`save`] gets them, saved in `dir`) that is there and differs goes to the trash. Only when all copies are made does the caller replace anything; the first
/// failure is the error, and nothing was replaced. A file that cannot be read counts as differing.
pub fn keep_before_replacing(root: &Path, note: &Path, dir: &Path, files: &[(String, &[u8])]) -> Result<(), String> {
    let mut copies: Vec<PathBuf> = Vec::new();
    for (name, data) in files {
        let rel = dir.join(portable_of(name));
        match crate::fsutil::read(root.join(&rel)) {
            Ok(old) if old.as_slice() == *data => {}
            Ok(_) => copies.push(rel),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{} could not be read ({e}), so nothing was replaced", rel_text(&rel))),
        }
    }
    // only "not there" lets the note go without a copy: a note that cannot be looked at is not replaced (#1376)
    match std::fs::symlink_metadata(root.join(note)) {
        Ok(_) => copies.push(note.to_path_buf()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("the note could not be looked at ({e}), so nothing was replaced")),
    }
    for rel in copies {
        let what = if rel == note { "the note".to_string() } else { rel_text(&rel) };
        crate::vault::copy_to_trash(root, &rel).map_err(|e| format!("a copy of {what} could not be kept in the trash ({e}), so nothing was replaced"))?;
    }
    Ok(())
}

fn rel_text(rel: &Path) -> String {
    crate::vault::rel_to_string(rel)
}

/// The length in UTF-16 units of the longest name among `names` (the files of one item), what
/// Windows counts for its limit.
pub fn longest(names: impl IntoIterator<Item = impl AsRef<str>>) -> usize {
    names.into_iter().map(|n| n.as_ref().encode_utf16().count()).max().unwrap_or(0)
}

/// The free subfolder for the dialog's folder box from a vault-relative `folder`: what lies below
/// the source folder `source` (`addons/Mail`), without the date levels (`2026/11`) or the `data`
/// folder, so a note's folder or a folder dropped on gives the box its place. A folder outside the
/// source folder is no free subfolder: empty.
pub fn free_of(source: &str, folder: &str) -> String {
    let Some(rest) = folder.trim_matches('/').strip_prefix(source.trim_matches('/')) else { return String::new() };
    let Some(rest) = rest.strip_prefix('/') else { return String::new() };
    let mut parts: Vec<&str> = rest.split('/').collect();
    // the date levels follow the free subfolder and are not part of it
    let is_year = |p: &str| p.len() == 4 && p.bytes().all(|c| c.is_ascii_digit());
    let is_month = |p: &str| p.len() == 2 && p.bytes().all(|c| c.is_ascii_digit());
    if parts.len() >= 2 && is_year(parts[parts.len() - 2]) && is_month(parts[parts.len() - 1]) {
        parts.truncate(parts.len() - 2);
    } else if parts.len() == 1 && is_year(parts[0]) {
        parts.clear();
    }
    if parts.first().is_some_and(|p| p.eq_ignore_ascii_case(layout::DATA_DIR)) {
        return String::new();
    }
    parts.join("/")
}
