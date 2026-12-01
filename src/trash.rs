//! The trash of a vault (VAULT-017, VAULT-053 to VAULT-056): what is in `.trash/<date>/`, and the
//! automatic emptying of the days that are older than the vault setting `trash_empty_days`.
//! Moving to the trash and restoring one item are in `vault.rs` ([`crate::vault::move_to_trash`],
//! [`crate::vault::Vault::restore`]); the Trash view is in `app/trash_ui.rs`.

use crate::calendar::time::{civil_from_days, days_from_civil, days_in_month};
use crate::fsutil;
use crate::vault::{trash_origin, TRASH_DIR};
use std::fs;
use std::path::{Path, PathBuf};

/// Days a date folder of the trash is kept by default (VAULT-055).
pub const DEFAULT_KEEP_DAYS: u32 = 30;

/// The most items the Trash view lists; a trash with more shows the newest of them.
pub const MAX_LISTED: usize = 5000;

/// The day number (see `calendar::time`) of a date folder name `YYYY-MM-DD`; None for any other name
/// or a date that does not exist.
pub fn day_number(name: &str) -> Option<i64> {
    let b = name.as_bytes();
    if b.len() != 10 || !b.iter().enumerate().all(|(i, x)| if i == 4 || i == 7 { *x == b'-' } else { x.is_ascii_digit() }) {
        return None;
    }
    let (y, m, d) = (name[..4].parse::<i32>().ok()?, name[5..7].parse::<u32>().ok()?, name[8..].parse::<u32>().ok()?);
    ((1..=12).contains(&m) && d >= 1 && d <= days_in_month(y, m)).then(|| days_from_civil(y, m, d))
}

/// The name of the date folder of day number `day`.
pub fn day_name(day: i64) -> String {
    let (y, m, d) = civil_from_days(day);
    format!("{y:04}-{m:02}-{d:02}")
}

/// One thing in the dated trash: a file, a link, or a folder that is empty. A folder that was moved
/// to the trash is listed by what is in it (each file restores to its own place, which brings the folder back).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Where it is, relative to the vault: `.trash/<date>/<path>`.
    pub rel: PathBuf,
    /// Where it came from, relative to the vault: `<path>`.
    pub orig: PathBuf,
    /// The day it was moved to the trash (day number).
    pub day: i64,
    /// An empty folder.
    pub is_dir: bool,
}

/// The date folders of the trash, newest first. A trash that is a link, or a date folder that is one, is not looked into
/// (SEC-047); anything else in `.trash/` (an old entry directly in it) is not a date folder.
fn day_folders(root: &Path) -> Vec<(i64, PathBuf)> {
    let trash = root.join(TRASH_DIR);
    if fsutil::ensure_no_links(root, &trash).is_err() {
        return Vec::new();
    }
    let Ok(rd) = fs::read_dir(&trash) else { return Vec::new() };
    let mut days: Vec<(i64, PathBuf)> = rd.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink())).filter_map(|e| Some((day_number(e.file_name().to_str()?)?, e.path()))).collect();
    days.sort_by_key(|(d, _)| std::cmp::Reverse(*d));
    days
}

/// What is in the dated trash of the vault at `root`, newest day first and by path within a day, at most
/// [`MAX_LISTED`] items. Links are listed as items and never followed (VAULT-008).
pub fn list(root: &Path) -> Vec<Item> {
    fn collect(root: &Path, dir: &Path, day: i64, out: &mut Vec<Item>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name().to_string_lossy().to_lowercase());
        for e in entries {
            if out.len() >= MAX_LISTED {
                return;
            }
            let path = e.path();
            let Ok(rel) = path.strip_prefix(root).map(Path::to_path_buf) else { continue };
            let Ok(t) = e.file_type() else { continue };
            let is_dir = t.is_dir() && !t.is_symlink();
            if is_dir {
                let before = out.len();
                collect(root, &path, day, out);
                if out.len() == before && fs::read_dir(&path).is_ok_and(|mut r| r.next().is_none()) {
                    out.extend(trash_origin(&rel).map(|orig| Item { rel, orig, day, is_dir: true }));
                }
            } else {
                out.extend(trash_origin(&rel).map(|orig| Item { rel, orig, day, is_dir: false }));
            }
        }
    }
    let mut out = Vec::new();
    for (day, dir) in day_folders(root) {
        collect(root, &dir, day, &mut out);
        if out.len() >= MAX_LISTED {
            break;
        }
    }
    out
}

/// What [`empty_old`] did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Emptied {
    /// The date folders that were removed, with everything in them.
    pub days: Vec<String>,
    /// The first folder that could not be removed, and why; the others were still tried.
    pub error: Option<String>,
    /// Where the buttons were drawn, by name (the tests click them)
    pub rects: Vec<(String, eframe::egui::Rect)>,
}

/// Remove the date folders of the trash that are `keep_days` or more days before `today` (a day number) with
/// everything in them, for good (VAULT-055). `keep_days` 0 is off: nothing is removed. A date folder of today or of a
/// later day, an old entry directly in `.trash/` and anything that is not a date folder stay. A link is removed
/// as a link and never followed.
pub fn empty_old(root: &Path, keep_days: u32, today: i64) -> Emptied {
    let mut done = Emptied::default();
    if keep_days == 0 {
        return done;
    }
    for (day, dir) in day_folders(root) {
        if today - day < i64::from(keep_days) {
            continue;
        }
        match fs::remove_dir_all(&dir) {
            Ok(()) => done.days.push(day_name(day)),
            Err(e) => {
                done.error.get_or_insert_with(|| format!("{}: {e}", dir.display()));
            }
        }
    }
    done
}

/// How many days are left until the date folder of `day` is emptied: None when the setting is off, 0 on the day itself.
pub fn days_left(day: i64, keep_days: u32, today: i64) -> Option<i64> {
    (keep_days > 0).then(|| (day + i64::from(keep_days) - today).max(0))
}

/// The Trash view's state (VAULT-053).
#[derive(Default)]
pub struct View {
    pub items: Vec<Item>,
    /// A message of the last restore that did not work, or of the list.
    pub error: Option<String>,
    /// Where the buttons were drawn, by name (the tests click them)
    pub rects: Vec<(String, eframe::egui::Rect)>,
}

impl View {
    /// Read the list again.
    pub fn refresh(&mut self, root: &Path) {
        self.items = list(root);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::time;
    use crate::vault::Vault;
    use test_dir::TestDir;

    fn put(root: &Path, rel: &str, text: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    /// `.trash/<day>/<rest>` as the code builds it.
    fn trashed(day: &str, rest: &str) -> PathBuf {
        Path::new(TRASH_DIR).join(day).join(rest)
    }

    // spec: VAULT-053
    #[test]
    fn vault_053_the_list_has_the_newest_day_first_and_only_what_the_dated_trash_holds() {
        let d = TestDir::new("trash-list");
        let outside = TestDir::new("trash-list-outside");
        put(&outside, "Behind.md", "x\n");
        put(&d, ".trash/2026-11-14/a/Note.md", "x\n");
        put(&d, ".trash/2026-11-10/Old.md", "x\n");
        fs::create_dir_all(d.join(".trash/2026-11-14/Empty folder")).unwrap();
        put(&d, ".trash/Direct.md", "x\n");
        put(&d, ".trash/not-a-date/x.md", "x\n");
        put(&d, ".trash/2026-13-45/y.md", "x\n");
        crate::fsutil::must_link(&outside.join("Behind.md"), &d.join(".trash/2026-11-14/Link.md"));
        crate::fsutil::must_link(&outside, &d.join(".trash/2026-11-14/Linked folder"));
        let shown: Vec<(PathBuf, PathBuf, bool)> = list(&d).into_iter().map(|i| (i.rel, i.orig, i.is_dir)).collect();
        let (new, old) = ("2026-11-14", "2026-11-10");
        assert_eq!(
            shown,
            [
                (trashed(new, "a/Note.md"), Path::new("a").join("Note.md"), false),
                (trashed(new, "Empty folder"), PathBuf::from("Empty folder"), true),
                (trashed(new, "Link.md"), PathBuf::from("Link.md"), false),
                (trashed(new, "Linked folder"), PathBuf::from("Linked folder"), false),
                (trashed(old, "Old.md"), PathBuf::from("Old.md"), false),
            ],
            "newest day first, then by name; an old entry directly in .trash and a folder that is no date are not listed; a link is an item and is not followed"
        );
        assert_eq!(list(&d)[0].day, day_number(new).unwrap());
    }

    // spec: VAULT-053
    #[test]
    fn vault_053_a_trash_folder_that_is_a_link_is_not_looked_into() {
        let d = TestDir::new("trash-link");
        let outside = TestDir::new("trash-link-outside");
        put(&outside, "2000-01-01/Elsewhere.md", "x\n");
        crate::fsutil::must_link(&outside, &d.join(".trash"));
        assert!(list(&d).is_empty());
        assert_eq!(empty_old(&d, 30, time::today()), Emptied::default());
        assert!(outside.join("2000-01-01/Elsewhere.md").exists(), "nothing behind the link was removed");
    }

    // spec: VAULT-053
    #[test]
    fn vault_053_the_days_left_count_down_to_the_day_it_is_emptied() {
        let day = day_number("2026-11-15").unwrap();
        assert_eq!(days_left(day, 30, day), Some(30));
        assert_eq!(days_left(day, 30, day + 29), Some(1));
        assert_eq!(days_left(day, 30, day + 30), Some(0));
        assert_eq!(days_left(day, 30, day + 99), Some(0), "late is not negative");
        assert_eq!(days_left(day, 0, day), None, "off: never");
        assert_eq!(day_number("2026-02-29"), None, "no such day");
        assert_eq!(day_name(day), "2026-11-15");
    }

    // spec: VAULT-054
    #[test]
    fn vault_054_restore_puts_an_item_back_at_its_old_path_and_the_links_to_it_work_again() {
        let d = TestDir::new("trash-restore");
        put(&d, "Notes/Plan.md", "# Plan\n");
        put(&d, "Index.md", "See [[Plan]]\n");
        let mut v = Vault::open(&d).unwrap();
        let plan = Path::new("Notes").join("Plan.md");
        assert_eq!(v.backlinks(&plan).len(), 1);
        v.trash(&plan).unwrap();
        assert!(v.resolve("Plan", Some(Path::new("Index.md"))).is_none(), "while it is in the trash the link finds nothing");
        let items = list(&d);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].orig, plan);
        assert_eq!(v.restore(&items[0].rel).unwrap(), plan);
        assert_eq!(fs::read_to_string(d.join(&plan)).unwrap(), "# Plan\n");
        assert_eq!(v.resolve("Plan", Some(Path::new("Index.md"))), Some(plan.clone()), "the link finds it again");
        assert_eq!(v.backlinks(&plan).len(), 1);
        assert!(list(&d).is_empty(), "nothing is left in the trash, and no empty folder of it");
        assert!(!d.join(TRASH_DIR).join(items[0].rel.components().nth(1).unwrap()).exists(), "the day folder is gone with its last item");
    }

    // spec: VAULT-054
    #[test]
    fn vault_054_restore_when_the_path_is_taken_replaces_nothing_and_the_item_stays() {
        let d = TestDir::new("trash-taken");
        put(&d, "a/Note.md", "the old one\n");
        let mut v = Vault::open(&d).unwrap();
        let note = Path::new("a").join("Note.md");
        v.trash(&note).unwrap();
        put(&d, "a/Note.md", "the new one\n");
        v.rescan();
        let item = list(&d).remove(0);
        let e = v.restore(&item.rel).unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::AlreadyExists, "{e}");
        assert!(e.to_string().contains("already there"), "{e}");
        assert_eq!(fs::read_to_string(d.join(&note)).unwrap(), "the new one\n", "the file in the way is untouched");
        assert_eq!(fs::read_to_string(d.join(&item.rel)).unwrap(), "the old one\n", "the trashed copy is still in the trash");
        assert_eq!(list(&d), [item]);
    }

    // spec: VAULT-055
    #[test]
    fn vault_055_a_day_is_emptied_when_it_is_the_set_number_of_days_old_by_a_frozen_clock() {
        let d = TestDir::new("trash-empty");
        let _clock = time::pin_now(time::parse_fake_now("2026-11-15T10:00:00").unwrap());
        let today = time::today();
        for age in [0, 1, 29, 30, 31, 100] {
            put(&d, &format!(".trash/{}/Age {age}.md", day_name(today - age)), "x\n");
        }
        put(&d, ".trash/Direct.md", "x\n");
        put(&d, ".trash/not-a-date/x.md", "x\n");
        put(&d, &format!(".trash/{}/Future.md", day_name(today + 5)), "x\n");
        let done = empty_old(&d, 30, today);
        assert_eq!(done.days, [day_name(today - 30), day_name(today - 31), day_name(today - 100)], "the days that are 30 or more days old, newest first");
        assert_eq!(done.error, None);
        let left: Vec<String> = list(&d).iter().map(|i| i.orig.to_string_lossy().into_owned()).collect();
        assert_eq!(left, ["Future.md", "Age 0.md", "Age 1.md", "Age 29.md"], "today, newer and 29 days old stay, also a day ahead of the clock");
        assert!(d.join(".trash/Direct.md").exists() && d.join(".trash/not-a-date/x.md").exists(), "only date folders are emptied");
        // a shorter time, a day later: the clock moves on
        let _later = time::pin_now(time::now() + 86_400);
        let done = empty_old(&d, 1, time::today());
        assert_eq!(done.days, [day_name(today), day_name(today - 1), day_name(today - 29)], "everything up to yesterday, as the day has changed");
    }

    // spec: VAULT-055
    #[test]
    fn vault_055_with_the_setting_turned_off_nothing_is_emptied() {
        let d = TestDir::new("trash-off");
        put(&d, ".trash/2000-01-01/Old.md", "x\n");
        assert_eq!(empty_old(&d, 0, time::today()), Emptied::default());
        assert!(d.join(".trash/2000-01-01/Old.md").exists());
        assert_eq!(empty_old(&d, 30, time::today()).days, ["2000-01-01"], "and with a number of days it goes");
    }

    // spec: VAULT-055
    #[test]
    fn vault_055_emptying_a_day_never_follows_a_link_in_it() {
        let d = TestDir::new("trash-empty-link");
        let outside = TestDir::new("trash-empty-link-outside");
        put(&outside, "Behind.md", "x\n");
        put(&d, ".trash/2000-01-01/Old.md", "x\n");
        crate::fsutil::must_link(&outside, &d.join(".trash/2000-01-01/Linked folder"));
        assert_eq!(empty_old(&d, 30, time::today()).days, ["2000-01-01"]);
        assert!(!d.join(".trash/2000-01-01").exists());
        assert!(outside.join("Behind.md").exists(), "what the link pointed at is untouched");
    }

    // spec: CFG-091
    #[test]
    fn cfg_091_the_default_is_thirty_days_and_not_written_off_is_kept() {
        use crate::vault_state::VaultSettings;
        let s = VaultSettings::default();
        assert_eq!(s.trash_empty_days, 30);
        assert!(!serde_json::to_string(&s).unwrap().contains("trash_empty_days"), "the default is left out of the file");
        let off = VaultSettings { trash_empty_days: 0, ..Default::default() };
        let text = serde_json::to_string(&off).unwrap();
        assert!(text.contains("\"trash_empty_days\":0"), "{text}");
        assert_eq!(serde_json::from_str::<VaultSettings>(&text).unwrap().trash_empty_days, 0);
        assert_eq!(serde_json::from_str::<VaultSettings>("{}").unwrap().trash_empty_days, 30, "a file without it reads as the default");
        assert_eq!(serde_json::from_str::<VaultSettings>("{\"trash_empty_days\":7}").unwrap().trash_empty_days, 7);
    }
}
