//! Follow in the window (FRG-203): what the button shows and asks, and the notes of the vault that make the item "followed" (the note is the state).

use super::follow::*;
use super::*;
use crate::vault::NoteIndex;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

fn key(kind: ItemKind, id: &str) -> ItemKey {
    ItemKey { r: ForgeRef::new("a1", "o/n", kind), id: id.into() }
}

// spec: FRG-203
#[test]
fn frg_203_a_click_and_only_a_click_asks_for_the_note_once_and_the_button_says_where_it_stands() {
    let mut f = FollowState::default();
    let issue = key(ItemKind::Issue, "1062");
    assert_eq!(f.look(&issue, false, true), Look::NoVault, "no vault is open: off, with the reason");
    assert_eq!(f.click(&issue), None, "and a click asks nothing");
    f.vault_open = true;
    assert_eq!(f.look(&issue, false, true), Look::Follow { kept_up_to_date: true });
    assert_eq!(f.look(&issue, false, false), Look::Follow { kept_up_to_date: false }, "a repository that is not in the list: the hover text says the note is not kept up to date");
    assert!(!f.is_pending(&issue), "looking asks nothing");
    assert_eq!(f.click(&issue), Some(ForgeCommand::Follow { key: issue.clone(), update: false }), "a click makes a request, and never an update");
    assert_eq!((f.click(&issue), f.look(&issue, false, true), f.is_pending(&issue)), (None, Look::Busy, true), "a double click is one request");
    let words = f.finished(&issue, &Ok("o/n#1062".into()));
    assert!(words.contains("o/n#1062"), "{words}");
    assert_eq!((f.look(&issue, false, true), f.is_pending(&issue)), (Look::Handed, false), "the host has the note; it is written when the folder is allowed");
    // a note that failed says why and nothing was written to the forge; the button is free again
    let other = key(ItemKind::Pull, "7");
    f.click(&other);
    let words = f.finished(&other, &Err("The forge answered with status 500.".into()));
    assert!(words.contains("status 500") && words.contains("Nothing was written to the forge"), "{words}");
    assert_eq!(f.look(&other, false, true), Look::Follow { kept_up_to_date: true });
    assert_eq!(f.click(&other), Some(ForgeCommand::Follow { key: other.clone(), update: false }), "and may be pressed again");
}

// spec: FRG-203
#[test]
fn frg_203_the_name_of_a_note_is_the_repository_and_the_number_with_a_bang_for_a_gitlab_merge_request() {
    assert_eq!(forge_id(&key(ItemKind::Issue, "7"), true), "o/n#7");
    assert_eq!(forge_id(&key(ItemKind::Pull, "7"), false), "o/n#7");
    assert_eq!(forge_id(&key(ItemKind::Pull, "7"), true), "o/n!7");
}

fn note(text: &str) -> Arc<NoteIndex> {
    Arc::new(NoteIndex { text: text.into(), ..NoteIndex::default() })
}

// spec: FRG-203
#[test]
fn frg_203_the_note_is_the_state_and_a_note_is_found_by_its_account_and_name_in_its_front_matter_and_never_a_copy() {
    let followed = |account: &str, id: &str| format!("---\nforge-account: {account}\nforge-id: {id}\nforge-state: open\n---\n# Title\n\n## My notes\n");
    let mut notes: HashMap<PathBuf, Arc<NoteIndex>> = HashMap::new();
    notes.insert(PathBuf::from("Forges/b.md"), note(&followed("a1", "o/n#1")));
    notes.insert(PathBuf::from("Forges/a.md"), note(&followed("a1", "o/n#1")));
    notes.insert(PathBuf::from("Forges/other.md"), note(&followed("a2", "o/n#1")));
    notes.insert(PathBuf::from("Forges/bang.md"), note(&followed("a1", "o/n!7")));
    notes.insert(PathBuf::from("Forges/a (my edit 2026-11-21 1424).md"), note(&followed("a1", "o/n#2")));
    notes.insert(PathBuf::from("Plain/body.md"), note("# A note\n\nforge-id: o/n#3 in the text\n"));
    notes.insert(PathBuf::from("Plain/later.md"), note("---\ntitle: x\n---\nforge-account: a1\nforge-id: o/n#4\n"));
    let found = scan_notes(&notes);
    assert_eq!(found.len(), 3, "{found:?}");
    assert_eq!(found[&("a1".to_string(), "o/n#1".to_string())], PathBuf::from("Forges/a.md"), "of two notes of one item the first path is the note, whatever the order of the map");
    assert_eq!(found[&("a2".to_string(), "o/n#1".to_string())], PathBuf::from("Forges/other.md"), "another account is another note");
    assert!(found.contains_key(&("a1".to_string(), "o/n!7".to_string())));
    // the button of an item that has a note opens it, and a vault with none leaves it as it was
    let mut f = FollowState { vault_open: true, ..FollowState::default() };
    f.set_notes(found);
    assert_eq!(f.look(&key(ItemKind::Issue, "1"), false, true), Look::Open(PathBuf::from("Forges/a.md")));
    assert_eq!(f.look(&key(ItemKind::Pull, "7"), true, true), Look::Open(PathBuf::from("Forges/bang.md")));
    assert_eq!(f.look(&key(ItemKind::Issue, "2"), false, true), Look::Follow { kept_up_to_date: true }, "a copy is no note");
    f.set_notes(HashMap::new());
    assert_eq!(f.look(&key(ItemKind::Issue, "1"), false, true), Look::Follow { kept_up_to_date: true }, "a note that was removed ends it: no state is kept");
}
