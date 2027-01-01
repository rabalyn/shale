//! The sources of templates, the groups of the menus, the person's copies of shipped templates, "Restore
//! original", "a newer original exists" and the copy that stays when its source is gone (TPL-011, TPL-020
//! to TPL-025), without a window.

use super::model::{Kind, NOTES_DIR};
use super::source::*;
use std::cell::RefCell;
use std::path::{Path, PathBuf};

/// A source of shipped templates the test can change: key, group and text.
struct Fake {
    items: RefCell<Vec<(String, String, String)>>,
}

impl Fake {
    fn new(items: &[(&str, &str, &str)]) -> Fake {
        Fake { items: RefCell::new(items.iter().map(|(k, g, t)| (k.to_string(), g.to_string(), t.to_string())).collect()) }
    }
}

impl Shipped for Fake {
    fn offered(&self) -> Vec<Offered> {
        self.items.borrow().iter().filter_map(|(k, g, t)| Some(Offered { key: k.clone(), name: super::model::Template::parse(k, t).ok()?.name, group: g.clone() })).collect()
    }

    fn text(&self, key: &str) -> Option<String> {
        self.items.borrow().iter().find(|(k, _, _)| k == key).map(|(_, _, t)| t.clone())
    }
}

const HELLO: &str = "---\ntemplate:\n  name: Hello\n---\nHello {{title}}\n";

fn vault(tag: &str) -> test_dir::TestDir {
    test_dir::TestDir::new(&format!("templates-source-{tag}"))
}

fn write(root: &Path, id: &str, text: &str) {
    let file = root.join(NOTES_DIR).join(format!("{id}.md"));
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

fn sources(fake: Fake) -> Vec<Box<dyn Shipped>> {
    vec![Box::new(fake)]
}

fn ids(list: &List) -> Vec<(&str, &str)> {
    list.entries.iter().map(|e| (e.group.as_str(), e.id.as_str())).collect()
}

fn on_disk(root: &Path, key: &str) -> String {
    std::fs::read_to_string(root.join(copy_rel(key))).unwrap()
}

// spec: TPL-011
#[test]
fn tpl_011_the_menu_has_the_vault_first_then_the_sources_with_the_sub_folders_of_the_vault_and_by_kind() {
    let dir = vault("groups");
    let root = dir.to_path_buf();
    write(&root, "Idea", "i\n");
    write(&root, "Work/Weekly", "---\ntemplate:\n  name: Weekly review\n---\nw\n");
    write(&root, "Work/Snippet", "---\ntemplate:\n  kind: insert\n---\ns\n");
    write(&root, "Work/Deep/Daily", "---\ntemplate:\n  kind: capture\n  key: d\n---\nd\n");
    let shipped = sources(Fake::new(&[("one/b", "Alpha", HELLO), ("two/c", "Beta", HELLO)]));
    let list = List::build(&root, &shipped);
    // sorted by folder, then by name: the templates at the top come first, whatever their group
    assert_eq!(ids(&list), [("Alpha", "one/b"), ("Beta", "two/c"), ("Vault", "Idea"), ("Vault", "Work/Snippet"), ("Vault", "Work/Weekly"), ("Vault", "Work/Deep/Daily")], "{:?}", ids(&list));
    let weekly = list.entries.iter().find(|e| e.id == "Work/Weekly").unwrap();
    assert_eq!((weekly.name.as_str(), weekly.folders.as_slice()), ("Weekly review", ["Work".to_string()].as_slice()));
    let deep = list.entries.iter().find(|e| e.id == "Work/Deep/Daily").unwrap();
    assert_eq!(deep.folders, ["Work", "Deep"]);
    // the menu of a new note has the templates of kind new-note and capture, the insert menu those of insert and new-note
    let new: Vec<&str> = list.for_new_note().iter().map(|e| e.id.as_str()).collect();
    assert_eq!(new, ["one/b", "two/c", "Idea", "Work/Weekly", "Work/Deep/Daily"], "an insert-only template is not in it");
    let insert: Vec<&str> = list.for_insert().iter().map(|e| e.id.as_str()).collect();
    assert_eq!(insert, ["one/b", "two/c", "Idea", "Work/Snippet", "Work/Weekly"], "a capture-only template is not in it");
    // the groups: the vault's first even when a source has the earlier entry; a source in the order it was offered
    let entries = list.for_new_note();
    let grouped: Vec<(String, usize)> = groups(&entries).into_iter().map(|(g, e)| (g, e.len())).collect();
    assert_eq!(grouped, [("Vault".to_string(), 3), ("Alpha".to_string(), 1), ("Beta".to_string(), 1)]);
    assert!(list.entries.iter().all(|e| e.kinds.contains(&Kind::NewNote) || e.id.ends_with("Snippet") || e.id.ends_with("Daily")));
}

// spec: TPL-020, TPL-021
#[test]
fn tpl_020_a_shipped_template_is_offered_while_its_source_offers_it_and_gone_with_it() {
    let dir = vault("offered");
    let root = dir.to_path_buf();
    let fake = Fake::new(&[("add/hello", "Add-on", HELLO)]);
    let list = List::build(&root, &[Box::new(Fake::new(&[("add/hello", "Add-on", HELLO)])) as Box<dyn Shipped>]);
    let e = &list.entries[0];
    assert_eq!((e.id.as_str(), e.name.as_str(), e.group.as_str(), e.state), ("add/hello", "Hello", "Add-on", State::Original));
    // the source stops offering it (the add-on is disabled or removed): the menus have nothing of it
    fake.items.borrow_mut().clear();
    assert!(List::build(&root, &sources(fake)).entries.is_empty());
    // the program's own source offers nothing unless a set is shipped in it
    assert!(Builtin.offered().iter().all(|o| !o.key.is_empty()));
    assert!(resolve(&root, &[Box::new(Builtin) as Box<dyn Shipped>], "add/hello").is_err(), "nothing of a source that is not there");
}

// spec: TPL-022
#[test]
fn tpl_022_a_copy_takes_the_place_of_its_original_under_the_same_name_and_records_where_it_is_from() {
    let dir = vault("copy");
    let root = dir.to_path_buf();
    let shipped = sources(Fake::new(&[("add/hello", "Add-on", HELLO)]));
    let made = shipped[0].copy(crate::git::TreeGuard::shared_test(), &root, "add/hello").unwrap();
    assert_eq!(made, copy_rel("add/hello"));
    let text = on_disk(&root, "add/hello");
    let hash = crate::digest::sha256_hex(HELLO.as_bytes());
    assert!(text.starts_with(&format!("---\ntemplate-origin: add/hello\ntemplate-base: {hash}\ntemplate:\n")), "{text}");
    assert!(text.ends_with("Hello {{title}}\n"), "the original follows");
    let list = List::build(&root, &shipped);
    assert_eq!(list.entries.len(), 1, "the copy replaces the original in the menus: {:?}", ids(&list));
    let e = &list.entries[0];
    assert_eq!((e.id.as_str(), e.name.as_str(), e.group.as_str(), e.state), ("add/hello", "Hello", "Add-on", State::Copy { newer: false }));
    // the template to use is the copy, without the keys that belong to it
    let t = resolve(&root, &shipped, "add/hello").unwrap();
    assert_eq!((t.origin.as_deref(), t.base.as_deref()), (Some("add/hello"), Some(hash.as_str())));
    assert!(!t.text.contains("template-origin") && t.text.contains("Hello {{title}}"));
    // a copy that is there stays: the person's edit is not replaced
    std::fs::write(root.join(copy_rel("add/hello")), format!("{text}my edit\n")).unwrap();
    shipped[0].copy(crate::git::TreeGuard::shared_test(), &root, "add/hello").unwrap();
    assert!(on_disk(&root, "add/hello").ends_with("my edit\n"));
    // a template of the vault with the same name is a separate entry
    write(&root, "Mine/Hello", "mine\n");
    let list = List::build(&root, &shipped);
    assert_eq!(ids(&list), [("Add-on", "add/hello"), ("Vault", "Mine/Hello")]);
    // the original that was never edited resolves from the source
    let fresh = vault("copy-original");
    let t = resolve(fresh.as_ref(), &shipped, "add/hello").unwrap();
    assert_eq!((t.name.as_str(), t.origin.as_deref()), ("Hello", Some("add/hello")));
}

// spec: TPL-022
#[test]
fn tpl_022_a_key_that_could_leave_the_folder_makes_no_copy() {
    let dir = vault("keys");
    let root = dir.to_path_buf();
    for key in ["../escape", "a/../b", "plain", "a/.hidden", "a//b", "a/b c", "/abs/x"] {
        assert!(!valid_key(key), "{key}");
        let evil = Fake::new(&[(key, "G", HELLO)]);
        assert!(evil.copy(crate::git::TreeGuard::shared_test(), &root, key).is_err(), "{key}");
    }
    assert!(valid_key("xwiki/minutes") && valid_key("add-on_1/a.b"));
    assert!(!root.join("escape.md").exists() && !root.join(NOTES_DIR).exists(), "nothing was written");
}

// spec: TPL-023
#[test]
fn tpl_023_restore_original_puts_the_copy_in_the_trash_and_offers_the_original_again() {
    let dir = vault("restore");
    let root = dir.to_path_buf();
    let shipped = sources(Fake::new(&[("add/hello", "Add-on", HELLO)]));
    shipped[0].copy(crate::git::TreeGuard::shared_test(), &root, "add/hello").unwrap();
    let in_trash = shipped[0].restore(crate::git::TreeGuard::shared_test(), &root, "add/hello").unwrap();
    assert!(!root.join(copy_rel("add/hello")).exists(), "the copy is gone from the templates");
    assert!(root.join(&in_trash).is_file() && in_trash.starts_with(".trash"), "it is in the vault's trash: {}", in_trash.display());
    let list = List::build(&root, &shipped);
    assert_eq!(list.entries[0].state, State::Original);
    // nothing to restore, and a template that is the person's own is never put away
    assert!(shipped[0].restore(crate::git::TreeGuard::shared_test(), &root, "add/hello").is_err());
    write(&root, "add/hello", "mine, with no origin\n");
    assert!(shipped[0].restore(crate::git::TreeGuard::shared_test(), &root, "add/hello").is_err());
    assert!(root.join(copy_rel("add/hello")).exists(), "the person's own file stays");
}

// spec: TPL-024
#[test]
fn tpl_024_a_newer_original_is_found_when_its_hash_is_not_the_one_the_copy_was_made_from() {
    let dir = vault("newer");
    let root = dir.to_path_buf();
    let fake = Fake::new(&[("add/hello", "Add-on", HELLO)]);
    let copy = copy_rel("add/hello");
    fake.copy(crate::git::TreeGuard::shared_test(), &root, "add/hello").unwrap();
    let text = on_disk(&root, "add/hello");
    let shipped = sources(fake);
    assert_eq!(newer_original(&shipped, &copy, &text), None, "the original is the one it was made from");
    // the add-on is updated
    let updated = "---\ntemplate:\n  name: Hello\n---\nHello again {{title}}\n";
    let fake = Fake::new(&[("add/hello", "Add-on", updated)]);
    let shipped = sources(fake);
    let newer = newer_original(&shipped, &copy, &text).expect("a newer original exists");
    assert_eq!((newer.key.as_str(), newer.original.as_str(), newer.mine.as_str()), ("add/hello", updated, text.as_str()));
    assert_eq!(newer.hash, crate::digest::sha256_hex(updated.as_bytes()));
    assert_eq!(List::build(&root, &shipped).entries[0].state, State::Copy { newer: true });
    // the person keeps the copy: its base becomes the new hash, and nothing is said any more
    let kept = text.replace(&crate::digest::sha256_hex(HELLO.as_bytes()), &newer.hash);
    assert_eq!(newer_original(&shipped, &copy, &kept), None);
    // a note that is not a copy, a copy with no base and a note somewhere else say nothing
    assert_eq!(newer_original(&shipped, &copy, "plain\n"), None);
    assert_eq!(newer_original(&shipped, &copy, "---\ntemplate-origin: add/hello\n---\n"), None);
    assert_eq!(newer_original(&shipped, Path::new("Elsewhere.md"), &text), None);
}

// spec: TPL-025
#[test]
fn tpl_025_a_copy_stays_the_persons_own_template_when_its_source_is_gone() {
    let dir = vault("orphan");
    let root = dir.to_path_buf();
    let fake = Fake::new(&[("add/hello", "Add-on", HELLO)]);
    fake.copy(crate::git::TreeGuard::shared_test(), &root, "add/hello").unwrap();
    let text = on_disk(&root, "add/hello");
    // the add-on is disabled or removed
    let none = sources(Fake::new(&[]));
    let list = List::build(&root, &none);
    assert_eq!(list.entries.len(), 1);
    let e = &list.entries[0];
    assert_eq!((e.group.as_str(), e.state, e.name.as_str(), e.folders.as_slice()), (VAULT_GROUP, State::Own, "Hello", ["add".to_string()].as_slice()), "it is offered in the vault's group, with no restore");
    assert_eq!(copy_of(&none, &copy_rel("add/hello"), &text), None, "no Restore original");
    assert_eq!(newer_original(&none, &copy_rel("add/hello"), &text), None, "no newer original");
    assert!(resolve(&root, &none, "add/hello").is_ok(), "and it still makes notes");
    // an original that was never edited is gone with its source
    assert!(List::build(&vault("orphan-none"), &none).entries.is_empty());
}

// spec: TPL-022
#[test]
fn tpl_022_editing_a_template_opens_its_file_and_a_shipped_one_as_a_copy_made_then() {
    let dir = vault("edit");
    let root = dir.to_path_buf();
    let shipped = sources(Fake::new(&[("add/hello", "Add-on", HELLO)]));
    write(&root, "Mine", "m\n");
    assert_eq!(edit_path(Some(crate::git::TreeGuard::shared_test()), &root, &shipped, "Mine").unwrap(), PathBuf::from(NOTES_DIR).join("Mine.md"));
    assert!(!root.join(copy_rel("add/hello")).exists());
    assert_eq!(edit_path(Some(crate::git::TreeGuard::shared_test()), &root, &shipped, "add/hello").unwrap(), copy_rel("add/hello"));
    assert!(root.join(copy_rel("add/hello")).is_file(), "the copy was made");
    assert!(edit_path(Some(crate::git::TreeGuard::shared_test()), &root, &shipped, "nothing/here").is_err());
    assert!(edit_path(Some(crate::git::TreeGuard::shared_test()), &root, &shipped, "../Mine").is_err());
    assert_eq!(id_of(&copy_rel("add/hello")).as_deref(), Some("add/hello"));
    assert_eq!(id_of(Path::new("Other/add.md")), None);
}

fn registered() -> Box<dyn Shipped> {
    Box::new(Fake::new(&[("reg/one", "Registered", HELLO)]))
}

fn registered_other() -> Box<dyn Shipped> {
    Box::new(Fake::new(&[("reg/two", "Registered", HELLO)]))
}

// spec: TPL-066
#[test]
fn tpl_066_a_registered_source_is_listed_by_shipped_after_the_program_s_own_and_registering_a_name_again_replaces_it() {
    let own = shipped().len();
    assert!(shipped().iter().all(|s| s.text("reg/one").is_none()), "nothing is registered yet");
    register("reg-test", registered);
    let all = shipped();
    assert_eq!(all.len(), own + 1);
    assert_eq!(all.last().unwrap().text("reg/one").as_deref(), Some(HELLO), "after the program's own, in the order of registering");
    assert_eq!(all.last().unwrap().offered().len(), 1);
    register("reg-test", registered_other);
    let all = shipped();
    assert_eq!(all.len(), own + 1, "the same name is one source");
    assert!(all.last().unwrap().text("reg/one").is_none() && all.last().unwrap().text("reg/two").is_some());
    assert_eq!(shipped_generation(), 0, "a source without a generation adds none");
    unregister("reg-test");
    assert_eq!(shipped().len(), own);
}

// spec: DATA-064, TPL-022
#[test]
fn data_064_no_copy_of_a_template_is_made_on_a_drive_that_is_away() {
    // the break: `abs_checked_in` without `drives::refuse_write`
    let d = test_dir::TestDir::new("template-drive");
    crate::git::drives::testing::away_drive(&d, "templates");
    let fake = Fake::new(&[("add/hello", "Add-on", "---\ntemplate:\n  name: Hello\n---\nHello\n")]);
    let e = fake.copy(crate::git::TreeGuard::shared_test(), &d, "add/hello").unwrap_err();
    assert!(e.to_string().contains("is away now"), "{e}");
    assert_eq!(std::fs::read_dir(d.join("templates")).unwrap().count(), 0);
}
