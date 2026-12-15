//! The layout of an addon's folder (ADDON-009, ADDON-010, ADDON-013, ADDON-026, ADR-0058 §3):
//!
//! ```text
//! <source>[/<free>]/<YYYY>/<MM>/<note>.md
//! <source>/data/<YYYY>/<MM>/<item> files/
//! ```
//!
//! `<source>` is the vault-relative folder of a source (below the addons folder). Everything here
//! builds paths and names; it touches the disk only to number a taken name ([`free_name`]). The
//! month is the item's own, in local time, never the import day ([`month_of`]); an item with no
//! date of its own is kept in the month it was first written ([`kept_month`]), which the source
//! stores.

use super::path::{check_relative, Refusal};
use std::path::{Path, PathBuf};

/// A year and a month, `(2026, 12)`.
pub type Month = (i32, u32);

/// The name of the folder next to the dated notes that holds their files.
pub const DATA_DIR: &str = "data";

/// The month of the UTC instant `utc` (seconds since 1970) in this computer's time zone
/// (ADDON-010): 00:30 on the 1st at local time is that month, whatever the zone is.
pub fn month_of(utc: i64) -> Month {
    let (days, _) = crate::time::utc_to_local(utc);
    let (y, m, _) = crate::time::civil_from_days(days);
    (y, m)
}

/// The month of now, in this computer's time zone.
pub fn current_month() -> Month {
    month_of(crate::time::now())
}

/// The month an item with no date of its own goes to (ADDON-010): the one it was first written
/// in (`stored`, kept by the source), else the month of `now_utc`, which the source then stores.
/// A stored month that is no month is not trusted.
pub fn kept_month(stored: Option<Month>, now_utc: i64) -> Month {
    stored.filter(|(_, m)| (1..=12).contains(m)).unwrap_or_else(|| month_of(now_utc))
}

/// `2026/12`: the two date levels.
fn month_dirs((y, m): Month) -> PathBuf {
    PathBuf::from(format!("{y:04}")).join(format!("{m:02}"))
}

/// The folder of a source's notes of one month: `<source>[/<free>]/<YYYY>/<MM>` (ADDON-009,
/// ADDON-013). `free` is the free subfolder the Import dialog may add below the source folder; it
/// is checked like any folder name, and cannot be `data` (that is where the files go). The date
/// levels always follow it.
pub fn notes_dir(source: &Path, free: Option<&str>, month: Month) -> Result<PathBuf, Refusal> {
    let mut dir = source.to_path_buf();
    if let Some(free) = free.map(str::trim).filter(|f| !f.is_empty()) {
        let free = check_relative(free)?;
        if free.as_path().components().next().is_some_and(|c| c.as_os_str().eq_ignore_ascii_case(DATA_DIR)) {
            return Err(Refusal::Reserved(DATA_DIR));
        }
        dir.push(free.as_path());
    }
    Ok(dir.join(month_dirs(month)))
}

/// The folder of a source's files of one month: `<source>/data/<YYYY>/<MM>` (ADDON-009).
pub fn data_dir(source: &Path, month: Month) -> PathBuf {
    source.join(DATA_DIR).join(month_dirs(month))
}

/// The name of the folder that holds the files of the note `note_name` (`2026-12-01 Hello.md`):
/// `2026-12-01 Hello files`.
pub fn files_dir_name(note_name: &str) -> String {
    let stem = note_name.strip_suffix(".md").unwrap_or(note_name);
    format!("{stem} files")
}

/// The folder of the files of one item: `<source>/data/<YYYY>/<MM>/<item> files` (ADDON-009).
pub fn item_files_dir(source: &Path, month: Month, note_name: &str) -> PathBuf {
    data_dir(source, month).join(files_dir_name(note_name))
}

/// `name`, or `name 2`, `name 3` … when `dir` already holds it (ADDON-013, DATA-013): nothing is
/// overwritten. The one numbering of the vault ([`crate::vault_check::free_name`]).
pub fn free_name(dir: &Path, name: &str, is_dir: bool) -> String {
    crate::vault_check::free_name(name, is_dir, |n| dir.join(n).exists())
}

/// [`free_name`] for a name taken by another rule than "the file exists" (a name used in this run, a name that differs only in case): the one numbering of the vault.
pub fn free_name_with(name: &str, is_dir: bool, taken: impl Fn(&str) -> bool) -> String {
    crate::vault_check::free_name(name, is_dir, taken)
}

/// The longest path Windows takes without the `\\?\` prefix, its terminating NUL included.
pub const WINDOWS_PATH_LIMIT: usize = 260;

/// The path limit of this system: Windows has one, the others none that Shale works around.
pub fn platform_limit() -> Option<usize> {
    cfg!(windows).then_some(WINDOWS_PATH_LIMIT)
}

/// The length of a path text in UTF-16 units, what Windows counts.
fn units(s: &str) -> usize {
    s.encode_utf16().count()
}

/// The name of a note, `prefix + title + suffix` (`2026-12-01 ` + title + `.md`, or `123 ` +
/// title + `.md`), with **only the title part shortened** when the note's path, or the path of
/// the longest file in its files folder, would pass `limit` (ADDON-026): the number or date part
/// stays, and the full title stays inside the note. `limit` is `None` where there is none
/// ([`platform_limit`]), so the name is returned as it is; it is a parameter so the rule is tested
/// on every system. The title is cut at a character, never leaves a trailing space or dot, and
/// keeps at least one character (a path that still does not fit is then the caller's to refuse).
///
/// `note_dir` and `files_dir` are the absolute folders of the note and of the folder that holds
/// its files (without the item's own `<item> files` folder, which is made from the same name);
/// `longest_file` is the length of the longest file name in it, in UTF-16 units.
pub fn fit_name(limit: Option<usize>, note_dir: &Path, files_dir: &Path, longest_file: usize, prefix: &str, title: &str, suffix: &str) -> String {
    let whole = format!("{prefix}{title}{suffix}");
    let Some(limit) = limit else { return whole };
    let max = limit.saturating_sub(1);
    let sep = 1;
    // the note: dir/prefix+title+suffix
    let note_fixed = units(&note_dir.to_string_lossy()) + sep + units(prefix) + units(suffix);
    // its files: dir/prefix+title+" files"/file
    let files_fixed = units(&files_dir.to_string_lossy()) + sep + units(prefix) + units(" files") + sep + longest_file;
    let budget = max.saturating_sub(note_fixed.max(files_fixed)).max(1);
    if units(title) <= budget {
        return whole;
    }
    let mut cut = String::new();
    for c in title.chars() {
        if units(&cut) + c.len_utf16() > budget {
            break;
        }
        cut.push(c);
    }
    let cut = cut.trim_end_matches([' ', '.']);
    let cut = if cut.is_empty() { title.chars().next().map(|c| &title[..c.len_utf8()]).unwrap_or("") } else { cut };
    format!("{prefix}{cut}{suffix}")
}
