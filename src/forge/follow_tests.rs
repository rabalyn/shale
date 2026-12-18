//! Follow in the window (FRG-203): what the button shows and asks, and the notes of the vault that make the item "followed" (the note is the state).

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
    assert_eq!(f.click(&issue, false), None, "and a click asks nothing");
    f.vault_open = true;
    assert_eq!(f.look(&issue, false, true), Look::Follow { kept_up_to_date: true });
    assert_eq!(f.look(&issue, false, false), Look::Follow { kept_up_to_date: false }, "a repository that is not in the list: the hover text says the note is not kept up to date");
    assert!(!f.is_pending(&issue), "looking asks nothing");
    assert_eq!(f.click(&issue, false), Some(ForgeCommand::Follow { key: issue.clone(), update: false, vault: None }), "a click makes a request, and never an update");
    assert_eq!((f.click(&issue, false), f.look(&issue, false, true), f.is_pending(&issue)), (None, Look::Busy, true), "a double click is one request");
    let words = f.finished(&issue, false, &Ok("o/n#1062".into())).expect("a click tells the person");
    assert!(words.contains("o/n#1062"), "{words}");
    assert_eq!((f.look(&issue, false, true), f.is_pending(&issue)), (Look::Handed, false), "the host has the note; it is written when the folder is allowed");
    // a note that failed says why and nothing was written to the forge; the button is free again
    let other = key(ItemKind::Pull, "7");
    f.click(&other, false);
    let words = f.finished(&other, false, &Err("The forge answered with status 500.".into())).expect("a click tells the person");
    assert!(words.contains("status 500") && words.contains("Nothing was written to the forge"), "{words}");
    assert_eq!(f.look(&other, false, true), Look::Follow { kept_up_to_date: true });
    assert_eq!(f.click(&other, false), Some(ForgeCommand::Follow { key: other.clone(), update: false, vault: None }), "and may be pressed again");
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
    let followed = |account: &str, id: &str| format!("---\nforge-account: {account}\nforge-id: {id}\nforge-state: open\nforge-updated: 2026-12-14T15:40:17Z\n---\n# Title\n\n## My notes\n");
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
    assert_eq!(found[&("a1".to_string(), "o/n#1".to_string())].path, PathBuf::from("Forges/a.md"), "of two notes of one item the first path is the note, whatever the order of the map");
    assert_eq!(found[&("a2".to_string(), "o/n#1".to_string())].path, PathBuf::from("Forges/other.md"), "another account is another note");
    assert!(found.contains_key(&("a1".to_string(), "o/n!7".to_string())));
    // the button of an item that has a note opens it, and a vault with none leaves it as it was
    let mut f = FollowState { vault_open: true, ..FollowState::default() };
    f.set_notes(found.clone());
    assert_eq!(found[&("a1".to_string(), "o/n#1".to_string())].updated.as_deref(), Some("2026-12-14T15:40:17Z"), "the time of the note is kept for the comparison");
    assert_eq!(f.look(&key(ItemKind::Issue, "1"), false, true), Look::Open(PathBuf::from("Forges/a.md")));
    assert_eq!(f.look(&key(ItemKind::Pull, "7"), true, true), Look::Open(PathBuf::from("Forges/bang.md")));
    assert_eq!(f.look(&key(ItemKind::Issue, "2"), false, true), Look::Follow { kept_up_to_date: true }, "a copy is no note");
    f.set_notes(HashMap::new());
    assert_eq!(f.look(&key(ItemKind::Issue, "1"), false, true), Look::Follow { kept_up_to_date: true }, "a note that was removed ends it: no state is kept");
}

/// A followed note as the scan found it: its path and the time in its front matter.
fn found(path: &str, updated: Option<&str>) -> FoundNote {
    FoundNote { path: PathBuf::from(path), updated: updated.map(str::to_string) }
}

fn notes_of(list: &[(&str, &str, Option<&str>)]) -> HashMap<(String, String), FoundNote> {
    list.iter().map(|(account, id, updated)| ((account.to_string(), id.to_string()), found(&format!("Forges/{}.md", id.replace(['/', '#', '!'], "-")), *updated))).collect()
}

const OLD: &str = "2026-12-01T10:00:00Z";
const NEW: &str = "2026-12-14T15:40:17Z";

/// The index of the test: the time of each item, by the name of its note, and its kind.
fn index_of(times: &[(&str, ItemKind, &str)]) -> impl Fn(&Followed) -> Option<(ItemKind, i64)> {
    let table: HashMap<String, (ItemKind, i64)> = times.iter().map(|(id, kind, t)| (id.to_string(), (*kind, crate::forge::parse_time(t).expect("a time")))).collect();
    move |f: &Followed| table.get(&f.forge_id).copied()
}

fn open_with(list: &[(&str, &str, Option<&str>)]) -> FollowState {
    let mut f = FollowState { vault_open: true, ..FollowState::default() };
    f.set_notes(notes_of(list));
    f
}

// spec: FRG-203
#[test]
fn frg_203_a_note_that_is_older_than_the_index_is_asked_for_once_and_one_after_the_other_and_a_note_that_is_not_asks_nothing() {
    let mut f = open_with(&[("a1", "o/n#1", Some(OLD)), ("a1", "o/n#2", Some(NEW)), ("a1", "o/n!3", Some(OLD)), ("a1", "o/n#4", Some(OLD)), ("a1", "o/n#5", None), ("a1", "o/n#6", Some("not a time")), ("a2", "o/m#1", Some(OLD))]);
    let index = index_of(&[("o/n#1", ItemKind::Issue, NEW), ("o/n#2", ItemKind::Pull, NEW), ("o/n!3", ItemKind::Pull, NEW), ("o/n#5", ItemKind::Issue, OLD), ("o/n#6", ItemKind::Pull, OLD), ("o/m#1", ItemKind::Issue, OLD)]);
    f.compare(&index);
    // newer in the index: !3 (a merge request is a pull request), #1, and #5 and #6 whose time is missing or cannot be read (they count as old); the same time (#2, o/m#1) and an
    // item the index does not have (#4) ask nothing
    assert_eq!(f.queued(), 4);
    let Some(ForgeCommand::Follow { key: first, update, .. }) = f.next_update() else { panic!("the first update") };
    assert!(update && first.r.kind == ItemKind::Pull && first.id == "3" && first.r.repo == "o/n", "{first:?}");
    // one after the other: nothing more while the first is on its way
    assert!(f.next_update().is_none() && f.is_pending(&first));
    // a second comparison for the same event (a run and a vault opening together) adds nobody twice
    f.compare(&index);
    assert_eq!(f.queued(), 3, "the one on its way is not queued again, the others are not twice");
    // an update shows no message
    assert_eq!(f.finished(&first, true, &Ok("o/n!3".into())), None);
    let mut asked = vec![];
    while let Some(ForgeCommand::Follow { key, update, .. }) = f.next_update() {
        assert!(update);
        asked.push(format!("{}#{}", key.r.repo, key.id));
        assert_eq!(f.finished(&key, true, &Ok(String::new())), None);
    }
    assert_eq!(asked, ["o/n#1", "o/n#5", "o/n#6"], "in the order of the names of the notes");
    assert!(f.next_update().is_none() && f.queued() == 0);
}

// spec: FRG-203
#[test]
fn frg_203_a_failed_update_is_tried_again_at_the_next_comparison_and_never_at_once_and_says_nothing() {
    let mut f = open_with(&[("a1", "o/n#1", Some(OLD))]);
    let index = index_of(&[("o/n#1", ItemKind::Issue, NEW)]);
    f.compare(&index);
    let Some(ForgeCommand::Follow { key, update: true, .. }) = f.next_update() else { panic!("an update") };
    assert_eq!(f.finished(&key, true, &Err("The forge answered with status 500.".into())), None, "no message: it goes to the log");
    assert!(!f.is_pending(&key));
    for _ in 0..50 {
        assert!(f.next_update().is_none(), "not at once: nothing asks again until the next event");
    }
    assert!(!f.check_due());
    f.run_ended();
    assert!(f.check_due());
    f.compare(&index);
    assert!(!f.check_due(), "the reason is spent");
    assert!(matches!(f.next_update(), Some(ForgeCommand::Follow { update: true, .. })), "the next run asks again");
}

// spec: FRG-203
#[test]
fn frg_203_a_click_and_an_update_of_the_same_item_are_one_request_and_a_deleted_note_is_not_made_by_the_answer() {
    let issue = key(ItemKind::Issue, "1");
    // an update is on its way: a click on the same item (the note was deleted meanwhile) does nothing, and the answer sets no mark
    let mut f = open_with(&[("a1", "o/n#1", Some(OLD))]);
    f.compare(index_of(&[("o/n#1", ItemKind::Issue, NEW)]));
    assert!(matches!(f.next_update(), Some(ForgeCommand::Follow { update: true, .. })));
    f.set_notes(HashMap::new());
    assert_eq!(f.look(&issue, false, true), Look::Busy);
    assert_eq!(f.click(&issue, false), None, "one request");
    assert_eq!(f.finished(&issue, true, &Ok("o/n#1".into())), None);
    assert_eq!(f.look(&issue, false, true), Look::Follow { kept_up_to_date: true }, "the person deleted the note, the update did not bring it back and set no mark: the button follows again");
    // a click is on its way: an update of the same item that was queued is not asked
    let mut g = open_with(&[("a1", "o/n#1", Some(OLD))]);
    g.compare(index_of(&[("o/n#1", ItemKind::Issue, NEW)]));
    g.set_notes(HashMap::new());
    assert!(g.click(&issue, false).is_some());
    assert!(g.next_update().is_none(), "one request, the click's");
    assert_eq!(g.queued(), 0);
}

// spec: FRG-203
#[test]
fn frg_203_another_vault_drops_what_belonged_to_the_old_one_and_a_late_answer_is_ignored_and_nothing_is_asked_without_a_vault() {
    use crate::vault::Vault;
    let (d1, d2) = (test_dir::TestDir::new("follow-vault-one"), test_dir::TestDir::new("follow-vault-two"));
    let (v1, v2) = (Vault::open(&d1).unwrap(), Vault::open(&d2).unwrap());
    let issue = key(ItemKind::Issue, "1");
    let mut f = FollowState { vault_open: true, ..FollowState::default() };
    f.vault_seen(Some(&v1));
    f.vault_seen(Some(&v1));
    f.set_notes(notes_of(&[("a1", "o/n#1", Some(OLD)), ("a1", "o/n#2", Some(OLD))]));
    f.compare(index_of(&[("o/n#1", ItemKind::Issue, NEW), ("o/n#2", ItemKind::Issue, NEW)]));
    assert!(f.next_update().is_some(), "one on its way, one queued");
    let click = key(ItemKind::Issue, "9");
    f.click(&click, false);
    f.finished(&click, false, &Ok("o/n#9".into()));
    assert_eq!(f.look(&click, false, true), Look::Handed);
    assert!(f.click(&issue, false).is_none(), "the update already in flight prevents a duplicate request");
    let clicked = key(ItemKind::Issue, "3");
    let asked = f.click(&clicked, false);
    assert!(matches!(asked, Some(ForgeCommand::Follow { vault: Some(root), .. }) if root == v1.root), "a click says which vault it was made in (EXT-324)");
    // the vault is another one: the marks, the requests, the queue and the notes go
    f.vault_seen(Some(&v2));
    assert!(f.vault_open, "the window's flag is the window's");
    assert_eq!((f.queued(), f.is_pending(&clicked), f.is_pending(&issue)), (0, false, false));
    assert_eq!(f.look(&click, false, true), Look::Follow { kept_up_to_date: true }, "no mark of the old vault");
    assert_eq!(f.look(&issue, false, true), Look::Follow { kept_up_to_date: true }, "no note of the old vault");
    assert_eq!(f.finished(&clicked, false, &Ok("o/n#3".into())), None, "the late answer is ignored: no words, no mark");
    let words = f.finished(&clicked, false, &Err("another vault was opened".into())).expect("a note that was not made is told also after the vault changed");
    assert!(words.contains("another vault was opened"), "{words}");
    assert_eq!(f.finished(&clicked, true, &Err("no".into())), None, "an update says nothing");
    assert_eq!(f.finished(&issue, true, &Ok(String::new())), None);
    assert_eq!(f.look(&clicked, false, true), Look::Follow { kept_up_to_date: true });
    assert!(f.next_update().is_none());
    // no vault: nothing is asked, and a comparison queues nothing
    f.set_notes(notes_of(&[("a1", "o/n#1", Some(OLD))]));
    f.vault_open = false;
    f.compare(index_of(&[("o/n#1", ItemKind::Issue, NEW)]));
    assert_eq!(f.queued(), 0);
    f.vault_seen(None);
    assert!(f.next_update().is_none());
}

// spec: FRG-203
#[test]
fn frg_203_the_mark_note_on_its_way_ends_when_the_note_is_seen_and_when_the_host_refuses_it() {
    use crate::vault::Vault;
    let d = test_dir::TestDir::new("follow-handed");
    let mut v = Vault::open(&d).unwrap();
    let issue = key(ItemKind::Issue, "1");
    let mut f = FollowState { vault_open: true, ..FollowState::default() };
    f.vault_seen(Some(&v));
    f.click(&issue, false);
    f.finished(&issue, false, &Ok("o/n#1".into()));
    assert_eq!(f.look(&issue, false, true), Look::Handed);
    // the note is written and seen: the button opens it; the note is deleted later: the mark is gone, so the button follows again
    v.notes.insert(PathBuf::from("Forges/n-1.md"), note("---\nforge-account: a1\nforge-id: o/n#1\nforge-updated: 2026-12-14T15:40:17Z\n---\n"));
    f.refresh(Some(&v), true);
    assert_eq!(f.look(&issue, false, true), Look::Open(PathBuf::from("Forges/n-1.md")));
    v.notes.clear();
    let v = Vault::open(&d).unwrap();
    f.refresh(Some(&v), true);
    assert_eq!(f.look(&issue, false, true), Look::Follow { kept_up_to_date: true }, "the button can follow again");
    // the host refused the proposal: the mark goes and the button asks again
    f.click(&issue, false);
    f.finished(&issue, false, &Ok("o/n#1".into()));
    assert_eq!(f.look(&issue, false, true), Look::Handed);
    f.refused("a1", "o/n#1");
    assert_eq!(f.look(&issue, false, true), Look::Follow { kept_up_to_date: true });
}

// spec: FRG-203
#[test]
fn frg_203_a_refusal_before_the_helper_replies_clears_the_click_for_its_account() {
    let mut f = FollowState { vault_open: true, ..FollowState::default() };
    let pull = key(ItemKind::Pull, "1");
    let other = ItemKey { r: ForgeRef::new("other", "o/n", ItemKind::Pull), id: "1".into() };
    assert!(f.click(&pull, true).is_some());
    assert!(f.click(&other, true).is_some());
    f.refused("a1", "o/n!1");

    let reply = Ok("o/n!1".to_string());
    assert_eq!(f.finished(&pull, false, &reply), None, "the host has already reported the refusal");
    assert_eq!(f.look(&pull, true, true), Look::Follow { kept_up_to_date: true });
    assert!(f.click(&pull, true).is_some(), "the click can be tried again");
    assert!(f.finished(&other, false, &reply).is_some());
    assert_eq!(f.look(&other, true, true), Look::Handed);
}

// spec: FRG-203
#[test]
fn frg_203_the_notes_are_read_from_their_front_matter_only_and_only_when_a_forge_view_is_on_screen_or_a_comparison_is_due() {
    use crate::vault::Vault;
    let d = test_dir::TestDir::new("follow-scan");
    let followed = "---\nforge-account: a1\nforge-id: o/n#1\nforge-updated: 2026-12-14T15:40:17Z\n---\n# Title\n\n## My notes\n";
    let mut v = Vault::open(&d).unwrap();
    v.notes.insert(PathBuf::from("a.md"), note(followed));
    // the identity keys below the front matter are text of the person, not a note of the family
    v.notes.insert(PathBuf::from("b.md"), note(&format!("---\ntitle: x\n---\n{}", followed.replace("---\n", ""))));
    let mut f = FollowState { vault_open: true, ..FollowState::default() };
    f.vault_seen(Some(&v));
    // a vault that just opened is looked at once; with no forge view and no due comparison, nothing else is read
    f.refresh(Some(&v), false);
    assert!(f.check_due(), "the vault held a note of the family: it is compared with the index once");
    assert_eq!(f.followed().iter().map(|n| n.forge_id.as_str()).collect::<Vec<_>>(), ["o/n#1"]);
    assert_eq!(f.followed()[0].updated, crate::forge::parse_time(NEW));
    f.compare(index_of(&[]));
    // a changed vault (a note saved) is not read again while nobody looks
    let mut v2 = Vault::open(&d).unwrap();
    v2.notes.insert(PathBuf::from("a.md"), note(followed));
    v2.notes.insert(PathBuf::from("c.md"), note(&followed.replace("o/n#1", "o/n#2")));
    f.refresh(Some(&v2), false);
    assert_eq!(f.followed().len(), 1, "not read: no forge view is on screen and no comparison is due");
    f.refresh(Some(&v2), true);
    assert_eq!(f.followed().len(), 2, "read when a forge view is on screen: {:?}", f.followed());
}
