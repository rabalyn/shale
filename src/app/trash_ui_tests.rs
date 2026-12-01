//! The Trash view and the automatic emptying in the whole window (headless): VAULT-056, VAULT-057, VAULT-058.

use super::drops_tests::W;
use super::Modal;
use crate::calendar::time;
use crate::trash::day_name;
use std::path::PathBuf;

/// The trash of the made-up vault: an old day, a recent one and today's.
fn files(extra: &[(&'static str, &'static str)]) -> Vec<(String, &'static str)> {
    let today = time::today();
    let mut out: Vec<(String, &'static str)> =
        vec![(format!(".trash/{}/Old note.md", day_name(today - 40)), "# Old\n"), (format!(".trash/{}/Sub/Recent note.md", day_name(today - 3)), "# Recent\n"), (format!(".trash/{}/Today note.md", day_name(today)), "# Today\n")];
    out.extend(extra.iter().map(|(n, t)| (n.to_string(), *t)));
    out
}

fn window(tag: &str, extra: &[(&'static str, &'static str)]) -> W {
    let owned = files(extra);
    let borrowed: Vec<(&str, &str)> = owned.iter().map(|(n, t)| (n.as_str(), *t)).collect();
    W::with_files(tag, &borrowed)
}

fn root(w: &W) -> PathBuf {
    w.app.vault.as_ref().unwrap().root.clone()
}

// spec: VAULT-056, VAULT-057
#[test]
fn vault_056_the_trash_view_lists_the_items_and_restore_puts_one_back() {
    // the default is 30 days: the old day goes by itself, the others are listed
    let mut w = window("trash-view", &[]);
    w.until("the old day is emptied", |a| !a.vault.as_ref().unwrap().root.join(".trash").join(day_name(time::today() - 40)).exists());
    w.app.actions.push(super::Action::OpenTrash);
    w.frames(4);
    assert!(matches!(w.app.modal, Some(Modal::Trash)));
    let shown: Vec<String> = w.app.trash_view.items.iter().map(|i| i.orig.to_string_lossy().replace('\\', "/")).collect();
    assert_eq!(shown, ["Today note.md", "Sub/Recent note.md"], "newest day first");
    assert!(w.hl.text.iter().any(|(t, _)| t.contains("moved to the trash 3 days ago, emptied in 27 days")), "{:?}", w.hl.text);
    assert!(w.hl.text.iter().any(|(t, _)| t.contains("Days older than 30 days are emptied for good")), "{:?}", w.hl.text);
    let button = w.app.trash_view.rects.iter().find(|r| r.0 == "restore-trash-1").expect("a Restore button for the second item").1;
    w.hl.click(&mut w.app, button.center(), eframe::egui::PointerButton::Primary);
    assert_eq!(std::fs::read_to_string(root(&w).join("Sub").join("Recent note.md")).unwrap(), "# Recent\n", "back at its old path");
    assert_eq!(w.app.trash_view.items.len(), 1, "and gone from the list");
    assert!(w.app.vault.as_ref().unwrap().file(&PathBuf::from("Sub").join("Recent note.md")).is_some(), "the vault knows it again");
}

// spec: VAULT-057
#[test]
fn vault_057_restore_to_a_taken_path_says_so_in_the_view_and_changes_nothing() {
    let mut w = window("trash-taken", &[("Today note.md", "# A new one\n")]);
    w.app.actions.push(super::Action::OpenTrash);
    w.frames(4);
    let button = w.app.trash_view.rects.iter().find(|r| r.0 == "restore-trash-0").expect("a Restore button").1;
    w.hl.click(&mut w.app, button.center(), eframe::egui::PointerButton::Primary);
    assert_eq!(std::fs::read_to_string(root(&w).join("Today note.md")).unwrap(), "# A new one\n", "the file in the way is not replaced");
    let e = w.app.trash_view.error.clone().expect("a message");
    assert!(e.contains("already there"), "{e}");
    assert_eq!(w.app.trash_view.items.len(), 2, "the item is still in the trash");
    assert!(w.hl.text.iter().any(|(t, _)| t.contains("already there")), "the view shows it: {:?}", w.hl.text);
}

// spec: VAULT-058, CFG-092
#[test]
fn vault_058_with_the_setting_off_the_window_empties_nothing() {
    let mut w = window("trash-auto-off", &[(".shale/settings.json", "{\"trash_empty_days\":0}\n")]);
    w.frames(30);
    assert!(w.app.trash_auto.job.is_none(), "no job was started");
    let old = root(&w).join(".trash").join(day_name(time::today() - 40)).join("Old note.md");
    assert!(old.exists(), "a day of any age stays");
}

// spec: VAULT-058, CFG-092
#[test]
fn vault_058_a_changed_number_of_days_empties_by_that_number() {
    let mut w = window("trash-auto-days", &[(".shale/settings.json", "{\"trash_empty_days\":2}\n")]);
    w.until("the days older than 2 are emptied", |a| !a.vault.as_ref().unwrap().root.join(".trash").join(day_name(time::today() - 3)).exists());
    assert!(root(&w).join(".trash").join(day_name(time::today())).join("Today note.md").exists());
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains("older than 2 days")), "{:?}", w.app.toasts);
}
