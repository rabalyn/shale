//! The Trash tab and the automatic emptying in the whole window (headless): VAULT-056, VAULT-057, VAULT-058,
//! VAULT-059, VAULT-060.

use super::drops_tests::W;
use super::View;
use crate::time;
use crate::trash::{day_name, Confirm};
use std::path::{Path, PathBuf};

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

/// The Trash tab is the active tab and the list is read.
fn open_tab(w: &mut W) {
    w.app.actions.push(super::Action::OpenTrash);
    w.frames(4);
    assert_eq!(w.app.tabbar.tabs[w.app.tabbar.active].view, View::Trash, "the Trash is a tab");
}

/// Click the button the tab drew under `name`.
fn click(w: &mut W, name: &str) {
    let rect = w.app.trash_view.rects.iter().find(|r| r.0 == name).unwrap_or_else(|| panic!("no button {name}: {:?}", w.app.trash_view.rects.iter().map(|r| &r.0).collect::<Vec<_>>())).1;
    w.hl.click(&mut w.app, rect.center(), eframe::egui::PointerButton::Primary);
    w.app.finish_move_job();
    w.frames(3);
}

// spec: VAULT-056, VAULT-057
#[test]
fn vault_056_the_trash_tab_lists_the_items_and_restore_puts_one_back() {
    // the default is 30 days: the old day goes by itself, the others are listed
    let mut w = window("trash-view", &[]);
    w.until("the old day is emptied", |a| !a.vault.as_ref().unwrap().root.join(".trash").join(day_name(time::today() - 40)).exists());
    open_tab(&mut w);
    assert!(w.app.modal.is_none(), "no dialog: the tab shows it");
    let shown: Vec<String> = w.app.trash_view.items.iter().map(|i| i.orig.to_string_lossy().replace('\\', "/")).collect();
    assert_eq!(shown, ["Today note.md", "Sub/Recent note.md"], "newest day first");
    assert!(w.hl.text.iter().any(|(t, _)| t.contains("moved to the trash 3 days ago, emptied in 27 days")), "{:?}", w.hl.text);
    assert!(w.hl.text.iter().any(|(t, _)| t.contains("Days older than 30 days are emptied for good")), "{:?}", w.hl.text);
    let button = w.app.trash_view.rects.iter().find(|r| r.0 == "restore-trash-1").expect("a Restore button for the second item").1;
    w.hl.click(&mut w.app, button.center(), eframe::egui::PointerButton::Primary);
    w.app.finish_move_job();
    w.frames(3);
    assert_eq!(std::fs::read_to_string(root(&w).join("Sub").join("Recent note.md")).unwrap(), "# Recent\n", "back at its old path");
    assert_eq!(w.app.trash_view.items.len(), 1, "and gone from the list");
    assert!(w.app.vault.as_ref().unwrap().file(&PathBuf::from("Sub").join("Recent note.md")).is_some(), "the vault knows it again");
}

// spec: VAULT-057
#[test]
fn vault_057_restore_to_a_taken_path_says_so_in_the_view_and_changes_nothing() {
    let mut w = window("trash-taken", &[("Today note.md", "# A new one\n")]);
    open_tab(&mut w);
    let button = w.app.trash_view.rects.iter().find(|r| r.0 == "restore-trash-0").expect("a Restore button").1;
    w.hl.click(&mut w.app, button.center(), eframe::egui::PointerButton::Primary);
    w.app.finish_move_job();
    w.frames(3);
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

// spec: VAULT-056
#[test]
fn vault_056_the_trash_tab_is_reached_from_the_sidebar_and_reread_each_time_it_is_shown() {
    let mut w = window("trash-sidebar", &[(".shale/settings.json", "{\"trash_empty_days\":0}\n")]);
    assert!(crate::sidebar::Item::all().contains(&crate::sidebar::Item::Trash) && w.app.side.layout.ribbon.contains(&crate::sidebar::Item::Trash), "an icon in the ribbon, like Unlinked notes");
    w.app.actions.push(super::Action::ShowView(View::Trash));
    w.frames(4);
    assert_eq!(w.app.tab_title(&View::Trash), "Trash");
    let before = w.app.trash_view.items.len();
    // something is trashed while the tab is not shown: showing it again reads the trash again
    std::fs::write(root(&w).join("Late.md"), "x\n").unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    w.app.vault.as_mut().unwrap().trash(crate::git::TreeGuard::shared_test(), Path::new("Late.md")).unwrap();
    w.app.show_view(View::Empty, false);
    w.frames(2);
    w.app.actions.push(super::Action::ShowView(View::Trash));
    w.frames(4);
    assert_eq!(w.app.trash_view.items.len(), before + 1);
}

// spec: VAULT-059, VAULT-057
#[test]
fn vault_059_a_folder_trashed_whole_is_one_row_that_restores_whole() {
    let mut w = window("trash-whole", &[("Proj/one.md", "1\n"), ("Proj/deep/two.md", "2\n")]);
    w.app.vault.as_mut().unwrap().trash(crate::git::TreeGuard::shared_test(), Path::new("Proj")).unwrap();
    open_tab(&mut w);
    let folder = w.app.trash_view.items.iter().find(|i| i.whole.is_some()).expect("the folder is one item");
    assert_eq!(folder.orig, Path::new("Proj"));
    assert_eq!(folder.whole.as_ref().unwrap().count, 2);
    assert!(w.hl.text.iter().any(|(t, _)| t.contains("Proj/")), "{:?}", w.hl.text);
    assert!(w.hl.text.iter().any(|(t, _)| t.contains("2 items")), "{:?}", w.hl.text);
    let index = w.app.trash_view.items.iter().position(|i| i.whole.is_some()).unwrap();
    // open it: its files are rows with their own Restore
    click(&mut w, &format!("open-trash-{index}"));
    assert!(w.app.trash_view.rects.iter().any(|r| r.0 == format!("restore-trash-{index}-0")), "{:?}", w.app.trash_view.rects.iter().map(|r| &r.0).collect::<Vec<_>>());
    click(&mut w, &format!("restore-trash-{index}"));
    assert_eq!(std::fs::read_to_string(root(&w).join("Proj").join("deep").join("two.md")).unwrap(), "2\n", "the whole folder is back");
    assert_eq!(std::fs::read_to_string(root(&w).join("Proj").join("one.md")).unwrap(), "1\n");
    assert!(w.app.trash_view.items.iter().all(|i| i.whole.is_none()), "and gone from the list");
    assert!(!root(&w).join(".trash").join(day_name(time::today())).join(crate::trash::MANIFEST).exists(), "the manifest goes with its last folder");
}

// spec: VAULT-060
#[test]
fn vault_060_empty_trash_now_asks_with_the_count_and_size_and_cancel_changes_nothing() {
    let mut w = window("trash-empty-ask", &[(".shale/settings.json", "{\"trash_empty_days\":0}\n")]);
    open_tab(&mut w);
    click(&mut w, "empty-trash");
    w.until("the question is asked", |a| matches!(a.trash_view.confirm, Confirm::Asking(_)));
    w.frames(2);
    // three files of the made-up trash: "# Old\n" (6 bytes), "# Recent\n" (9) and "# Today\n" (8)
    assert!(w.hl.text.iter().any(|(t, _)| t.contains("Remove 3 items (23 bytes) from the trash for good")), "{:?}", w.hl.text);
    click(&mut w, "empty-trash-cancel");
    assert!(matches!(w.app.trash_view.confirm, Confirm::Idle));
    assert!(root(&w).join(".trash").join(day_name(time::today())).join("Today note.md").exists(), "Cancel removed nothing");
}

// spec: VAULT-060
#[test]
fn vault_060_delete_forever_empties_the_trash_and_leaves_what_is_not_a_day_folder() {
    let mut w = window("trash-empty-go", &[(".shale/settings.json", "{\"trash_empty_days\":0}\n"), (".trash/Direct.md", "old entry\n")]);
    open_tab(&mut w);
    click(&mut w, "empty-trash");
    w.until("the question is asked", |a| matches!(a.trash_view.confirm, Confirm::Asking(_)));
    w.frames(2);
    click(&mut w, "empty-trash-confirm");
    w.until("the trash is emptied", |a| a.trash_auto.manual.is_none() && a.trash_view.items.is_empty());
    assert!(!root(&w).join(".trash").join(day_name(time::today())).exists());
    assert!(!root(&w).join(".trash").join(day_name(time::today() - 3)).exists());
    assert!(root(&w).join(".trash").join("Direct.md").exists(), "an entry that is not in a day folder is not the trash of the list");
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains("Emptied the trash: 3 items")), "{:?}", w.app.toasts);
}
