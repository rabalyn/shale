//! Adding, listing, reading what is damaged, the lock, the order and taking back.

use super::*;
use crate::fsutil;
use serde_json::{json, Value};
use std::path::PathBuf;
use test_dir::TestDir;

pub(super) const OWNER: &str = "lists";
pub(super) const ACCOUNT: &str = "anna";

pub(super) fn temp(tag: &str) -> (TestDir, Store) {
    let dir = TestDir::new(&format!("waiting-{tag}"));
    let store = Store::new(dir.join("waiting"));
    (dir, store)
}

pub(super) fn new(target: &str, wanted: &str) -> NewChange {
    NewChange { owner: OWNER.into(), account: ACCOUNT.into(), target: target.into(), field: "amount".into(), kind: "set".into(), label: "Milk".into(), seen: json!("1 l"), wanted: json!(wanted) }
}

pub(super) fn add(store: &Store, target: &str, wanted: &str) -> Change {
    store.add(new(target, wanted), 100).unwrap()
}

/// The lock, once it is free: a child process that another test is starting may hold a copy of a
/// lock file that was closed here.
pub(super) fn sender(store: &Store) -> Sender {
    let mut held = None;
    fsutil::eventually(|| {
        held = store.sender().ok();
        held.is_some()
    });
    held.expect("the lock is free")
}

pub(super) fn listing(store: &Store) -> Listing {
    store.list(OWNER, ACCOUNT).unwrap()
}

/// The folder of the account that the tests use.
pub(super) fn folder(store: &Store, dir: &TestDir) -> PathBuf {
    let [o, a] = files::parts(OWNER, ACCOUNT).unwrap();
    assert!(store.list(OWNER, ACCOUNT).is_ok());
    dir.join("waiting").join(o).join(a)
}

pub(super) fn file(store: &Store, dir: &TestDir, number: u64) -> PathBuf {
    folder(store, dir).join(format!("{number}.json"))
}

fn sendable(store: &Store) -> Vec<u64> {
    match sender(store).next_to_send(OWNER, ACCOUNT).unwrap() {
        Next::Send(changes) => changes.iter().map(|c| c.number).collect(),
        Next::Blocked(files) => panic!("blocked by {files:?}"),
    }
}

// spec: EXT-584
#[test]
fn ext_584_a_change_is_a_new_file_of_the_owner_that_reads_back_as_given() {
    let (dir, store) = temp("add");
    let change = add(&store, "item-1", "2 l");
    let path = file(&store, &dir, change.number);
    assert_eq!(serde_json::from_slice::<Change>(&fsutil::read(&path).unwrap()).unwrap(), change);
    assert_eq!(listing(&store).changes, vec![change]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(path.parent().unwrap()), 0o700);
    }
}

// spec: EXT-584
#[test]
fn ext_584_where_a_folder_cannot_be_the_add_fails_and_nothing_is_replaced() {
    let (dir, store) = temp("blocked-folder");
    fsutil::create_new(&dir.join("waiting"), b"mine").unwrap();
    assert!(matches!(store.add(new("item-1", "2 l"), 1), Err(Error::NotAFolder(p)) if p == dir.join("waiting")));
    assert!(store.sender().is_err());
    assert_eq!(fsutil::read(dir.join("waiting")).unwrap(), b"mine");

    let (dir, store) = temp("blocked-owner");
    let [o, _] = files::parts(OWNER, ACCOUNT).unwrap();
    std::fs::create_dir(dir.join("waiting")).unwrap();
    fsutil::create_new(&dir.join("waiting").join(&o), b"mine").unwrap();
    assert!(matches!(store.add(new("item-1", "2 l"), 1), Err(Error::NotAFolder(_))));
    assert!(matches!(store.list(OWNER, ACCOUNT), Err(Error::NotAFolder(_))), "never read as nothing there");
}

// spec: EXT-585
#[test]
fn ext_585_the_file_holds_the_named_fields_and_no_others() {
    let (dir, store) = temp("fields");
    let change = add(&store, "item-1", "2 l");
    let value: Value = serde_json::from_slice(&fsutil::read(file(&store, &dir, 1)).unwrap()).unwrap();
    let mut keys: Vec<&str> = value.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["account", "created", "field", "id", "kind", "label", "number", "owner", "seen", "state", "target", "version", "wanted"]);
    assert_eq!((change.version, change.number, change.created, change.id.len()), (1, 1, 100, 32));
    assert_ne!(add(&store, "item-1", "3 l").id, change.id);
}

// spec: EXT-585
#[test]
fn ext_585_a_change_is_at_most_64_kib_and_a_bigger_one_leaves_no_file() {
    let (dir, store) = temp("size");
    add(&store, "item-1", "");
    let base = fsutil::read(file(&store, &dir, 1)).unwrap().len();
    let fits = "x".repeat(MAX_CHANGE - base);
    assert_eq!(store.add(new("item-1", &fits), 100).unwrap().number, 2);
    assert_eq!(fsutil::read(file(&store, &dir, 2)).unwrap().len(), MAX_CHANGE);
    assert_eq!(store.add(new("item-1", &format!("{fits}x")), 100), Err(Error::TooBig));
    assert_eq!(store.add(new("item-1", &"x".repeat(4 * MAX_CHANGE)), 100), Err(Error::TooBig));
    assert_eq!(listing(&store).changes.len(), 2);
}

// spec: EXT-585
#[test]
fn ext_585_the_thousand_and_first_change_is_refused_and_none_makes_room() {
    let (dir, store) = temp("full");
    add(&store, "item-1", "2 l");
    let folder = folder(&store, &dir);
    for i in 2..MAX_CHANGES {
        fsutil::create_new_scratch(&folder.join(format!("{i}.json")), b"").unwrap();
    }
    assert_eq!(add(&store, "item-1", "3 l").number, MAX_CHANGES as u64);
    assert_eq!(store.add(new("item-1", "4 l"), 100), Err(Error::Full));
    assert_eq!(std::fs::read_dir(&folder).unwrap().filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|x| x == "json")).count(), MAX_CHANGES);
}

// spec: EXT-585
#[test]
fn ext_585_empty_and_endless_names_are_refused() {
    let (dir, store) = temp("names");
    for bad in [NewChange { owner: String::new(), ..new("t", "w") }, NewChange { account: "a".repeat(2000), ..new("t", "w") }, new("", "w")] {
        assert_eq!(store.add(bad, 1), Err(Error::Invalid));
    }
    assert!(!dir.join("waiting").exists());
}

// spec: EXT-585
#[test]
fn ext_585_accounts_that_differ_in_case_or_are_forbidden_names_never_share_a_folder() {
    let (_dir, store) = temp("accounts");
    let long = "l".repeat(300);
    let longer = format!("{long}x");
    let names = ["anna", "Anna", "ANNA", "con", "NUL", "com1", "a.", "a ", "a", "a/b", "a\\b", "..", "a:b*?\"<>|", "trash", "lock", "_41", "A", "Ärger", long.as_str(), longer.as_str()];
    let mut folders = std::collections::HashSet::new();
    for name in names {
        let folder = files::folder_name(name);
        assert!(folder.len() <= 66 && folder.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_".contains(&b)), "{folder}");
        assert!(folders.insert(folder), "{name:?} shares a folder");
        store.add(NewChange { account: name.into(), ..new("t", name) }, 1).unwrap();
    }
    for name in names {
        let found = store.list(OWNER, name).unwrap();
        assert_eq!(found.changes.iter().map(|c| c.account.as_str()).collect::<Vec<_>>(), [name]);
        assert!(found.unreadable.is_empty());
    }
}

// spec: EXT-587
#[test]
fn ext_587_only_the_oldest_open_change_of_a_target_is_sent_whatever_the_clock_says() {
    let (_dir, store) = temp("order");
    let first = store.add(new("milk", "2 l"), 5000).unwrap();
    let second = store.add(new("milk", "3 l"), 10).unwrap();
    let other = store.add(new("eggs", "6"), -7).unwrap();
    assert_eq!(sendable(&store), [first.number, other.number]);
    let sender = sender(&store);
    assert_eq!(sender.begin(&second), Err(Error::NotOldest));
    let sending = sender.begin(&first).unwrap();
    let held = sender.outcome(&sending, Outcome::Lost).unwrap();
    assert_eq!(sender.next_to_send(OWNER, ACCOUNT).unwrap(), Next::Send(vec![other.clone()]));
    assert_eq!(sender.begin(&second), Err(Error::NotOldest));
    sender.discard(&held).unwrap();
    assert_eq!(sender.next_to_send(OWNER, ACCOUNT).unwrap(), Next::Send(vec![second, other]));
}

// spec: EXT-587
#[test]
fn ext_587_each_held_state_keeps_the_later_change_of_its_target_waiting() {
    for outcome in [Outcome::Refused(Reason::new(Refusal::Other, "no")), Outcome::Different(json!("9 l")), Outcome::Lost] {
        let (_dir, store) = temp("held");
        let first = add(&store, "milk", "2 l");
        let second = add(&store, "milk", "3 l");
        let sender = sender(&store);
        let sending = sender.begin(&first).unwrap();
        assert_eq!(sender.next_to_send(OWNER, ACCOUNT).unwrap(), Next::Send(vec![]));
        sender.outcome(&sending, outcome).unwrap();
        assert_eq!(sender.next_to_send(OWNER, ACCOUNT).unwrap(), Next::Send(vec![]));
        assert_eq!(sender.begin(&second), Err(Error::NotOldest));
    }
}

// spec: EXT-588
#[test]
fn ext_588_a_discarded_change_goes_to_the_trash_and_never_over_a_file_there() {
    let (dir, store) = temp("trash");
    let change = add(&store, "milk", "2 l");
    let bytes = fsutil::read(file(&store, &dir, 1)).unwrap();
    let [o, a] = files::parts(OWNER, ACCOUNT).unwrap();
    let trash = dir.join("waiting").join("trash").join(o).join(a);
    std::fs::create_dir_all(&trash).unwrap();
    fsutil::create_new(&trash.join("0-1.json"), b"older").unwrap();
    let to = sender(&store).discard(&change).unwrap();
    assert_eq!(to, trash.join("1-1.json"));
    assert_eq!(fsutil::read(&to).unwrap(), bytes);
    assert_eq!(fsutil::read(trash.join("0-1.json")).unwrap(), b"older");
    assert_eq!(listing(&store), Listing::default());
}

// spec: EXT-588
#[test]
fn ext_588_nothing_is_dropped_by_age_or_refusal_and_a_done_change_is_removed() {
    let (dir, store) = temp("kept");
    let old = store.add(new("milk", "2 l"), i64::MIN).unwrap();
    let done = add(&store, "eggs", "6");
    let sender = sender(&store);
    let sending = sender.begin(&old).unwrap();
    let refused = sender.outcome(&sending, Outcome::Refused(Reason::new(Refusal::NotAllowed, "token"))).unwrap();
    let sending = sender.begin(&done).unwrap();
    assert_eq!(sender.outcome(&sending, Outcome::Done).unwrap().state, State::Done);
    assert!(sender.recover(OWNER, ACCOUNT).unwrap().failed.is_empty());
    assert_eq!(listing(&store).changes, vec![refused]);
    assert!(!file(&store, &dir, done.number).exists());
}

// spec: EXT-590
#[test]
fn ext_590_every_file_that_cannot_be_read_is_named_kept_and_blocks_its_account_only() {
    let (dir, store) = temp("damaged");
    let good = add(&store, "milk", "2 l");
    store.add(NewChange { account: "ben".into(), ..new("milk", "2 l") }, 1).unwrap();
    let folder = folder(&store, &dir);
    let text = String::from_utf8(fsutil::read(file(&store, &dir, 1)).unwrap()).unwrap();
    let numbered = |n: u64| text.replacen("\"number\":1,", &format!("\"number\":{n},"), 1);
    let cases: [(&str, Vec<u8>, Why); 12] = [
        ("2.json", Vec::new(), Why::Damaged),
        ("3.json", numbered(3).into_bytes()[..40].to_vec(), Why::Damaged),
        ("4.json", vec![0xff, 0xfe, 0x00], Why::Damaged),
        ("5.json", numbered(5).replacen("\"version\":1,", "\"version\":2,", 1).into_bytes(), Why::Newer),
        ("6.json", numbered(6).replacen('{', "{\"later\":1,", 1).into_bytes(), Why::Newer),
        ("7.json", numbered(7).replacen("\"waiting\"", "\"later\"", 1).into_bytes(), Why::Newer),
        ("8.json", numbered(8).replacen("\"owner\":\"lists\"", "\"owner\":\"other\"", 1).into_bytes(), Why::WrongPlace),
        ("9.json", numbered(9).replacen("\"account\":\"anna\"", "\"account\":\"Anna\"", 1).into_bytes(), Why::WrongPlace),
        ("10.json", text.clone().into_bytes(), Why::WrongPlace),
        ("11.json", vec![b' '; 4 * MAX_CHANGE], Why::TooBig),
        ("012.json", numbered(12).into_bytes(), Why::BadName),
        ("1 (copy).json", text.clone().into_bytes(), Why::BadName),
    ];
    for (name, bytes, _) in &cases {
        fsutil::create_new(&folder.join(name), bytes).unwrap();
    }
    std::fs::create_dir(folder.join("13.json")).unwrap();
    let found = listing(&store);
    assert_eq!(found.changes, vec![good.clone()]);
    assert_eq!(found.unreadable.len(), cases.len() + 1);
    for (name, bytes, why) in &cases {
        assert!(found.unreadable.contains(&Unreadable { path: folder.join(name), why: why.clone() }), "{name}: {:?}", found.unreadable);
        assert_eq!(&fsutil::read(folder.join(name)).unwrap(), bytes, "{name} is left as it is");
    }
    assert!(found.unreadable.contains(&Unreadable { path: folder.join("13.json"), why: Why::NotAFile }));
    let sender = sender(&store);
    assert_eq!(sender.next_to_send(OWNER, ACCOUNT).unwrap(), Next::Blocked(found.unreadable.clone()));
    assert_eq!(sender.begin(&good), Err(Error::Blocked(found.unreadable.clone())));
    assert!(matches!(sender.next_to_send(OWNER, "ben").unwrap(), Next::Send(list) if list.len() == 1));
    assert!(add(&store, "milk", "3 l").number > 13, "adding goes on, with a free number");
    for unreadable in &found.unreadable {
        let to = sender.put_aside(OWNER, ACCOUNT, unreadable).unwrap();
        assert!(to.starts_with(dir.join("waiting").join("trash")) && to.exists() && !unreadable.path.exists());
    }
    assert_eq!(sender.begin(&good).unwrap().state, State::Sending);
}

// spec: EXT-590
#[test]
fn ext_590_a_file_that_can_be_read_is_not_put_aside_as_unreadable() {
    let (dir, store) = temp("aside");
    add(&store, "milk", "2 l");
    let claim = Unreadable { path: file(&store, &dir, 1), why: Why::Damaged };
    assert_eq!(sender(&store).put_aside(OWNER, ACCOUNT, &claim), Err(Error::Changed { kept: None }));
    assert!(claim.path.exists());
}

// spec: EXT-590
#[test]
fn ext_590_a_link_is_not_followed_and_not_changed() {
    let (dir, store) = temp("link");
    add(&store, "milk", "2 l");
    let target = dir.join("outside.json");
    fsutil::create_new(&target, b"outside").unwrap();
    let link = file(&store, &dir, 2);
    if !fsutil::try_link(&target, &link) {
        return;
    }
    assert_eq!(listing(&store).unreadable, vec![Unreadable { path: link.clone(), why: Why::Link }]);
    assert_eq!(add(&store, "milk", "3 l").number, 3);
    let to = sender(&store).put_aside(OWNER, ACCOUNT, &Unreadable { path: link, why: Why::Link }).unwrap();
    assert!(std::fs::symlink_metadata(to).unwrap().file_type().is_symlink());
    assert_eq!(fsutil::read(target).unwrap(), b"outside");

    let (dir, store) = temp("link-folder");
    let elsewhere = dir.join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    std::fs::create_dir(dir.join("waiting")).unwrap();
    let [o, _] = files::parts(OWNER, ACCOUNT).unwrap();
    fsutil::must_link(&elsewhere, &dir.join("waiting").join(o));
    assert!(matches!(store.add(new("milk", "2 l"), 1), Err(Error::NotAFolder(_))));
    assert_eq!(std::fs::read_dir(elsewhere).unwrap().count(), 0);
}

// spec: EXT-591
#[test]
fn ext_591_one_sends_while_another_adds_and_the_sender_finds_it() {
    let (dir, store) = temp("lock");
    let second = Store::new(dir.join("waiting"));
    let first = add(&store, "milk", "2 l");
    let sender: Sender = sender(&store);
    assert!(matches!(second.sender(), Err(Error::Busy)));
    let sending = sender.begin(&first).unwrap();
    let added = add(&second, "eggs", "6");
    assert_eq!(added.number, 2);
    assert_eq!(sender.next_to_send(OWNER, ACCOUNT).unwrap(), Next::Send(vec![added]));
    assert_eq!(listing(&second).changes[0], sending);
    drop(sender);
    assert!(fsutil::eventually(|| second.sender().is_ok()));
}

// spec: EXT-591
#[test]
fn ext_591_no_number_is_given_twice_after_a_change_is_done_or_discarded() {
    let (_dir, store) = temp("numbers");
    let first = add(&store, "milk", "2 l");
    let last = add(&store, "eggs", "6");
    let sender = sender(&store);
    let sending = sender.begin(&last).unwrap();
    sender.outcome(&sending, Outcome::Done).unwrap();
    assert_eq!(add(&store, "eggs", "7").number, 3);
    for change in listing(&store).changes {
        sender.discard(&change).unwrap();
    }
    assert_eq!(first.number, 1);
    assert_eq!(add(&store, "milk", "2 l").number, 4);
}

// spec: EXT-591
#[test]
fn ext_591_the_number_files_do_not_pile_up() {
    let (dir, store) = temp("claims");
    add(&store, "milk", "2 l");
    let folder = folder(&store, &dir);
    for n in 2..=200 {
        fsutil::create_new_scratch(&folder.join(format!("{n}.taken")), b"").unwrap();
    }
    assert_eq!(add(&store, "milk", "3 l").number, 201);
    let left = std::fs::read_dir(&folder).unwrap().filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|x| x == "taken")).count();
    assert_eq!(left as u64, files::KEPT_CLAIMS + 1);
}

// spec: EXT-591
#[test]
fn ext_591_adds_side_by_side_get_their_own_numbers() {
    let (_dir, store) = temp("side-by-side");
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..10 {
                    add(&store, "milk", "2 l");
                }
            });
        }
    });
    let numbers: std::collections::HashSet<u64> = listing(&store).changes.iter().map(|c| c.number).collect();
    assert_eq!(numbers.len(), 40);
}

// spec: EXT-592
#[test]
fn ext_592_taking_back_a_done_change_makes_the_opposite_one() {
    let (_dir, store) = temp("opposite");
    let change = add(&store, "milk", "2 l");
    assert_eq!(store.opposite(&change, "Milk back", 200), Err(Error::Step));
    let sender = sender(&store);
    let sending = sender.begin(&change).unwrap();
    let done = sender.outcome(&sending, Outcome::Done).unwrap();
    let TakenBack::Waits(back) = sender.take_back(&done, "Milk back", 200).unwrap() else { panic!("a new change") };
    assert_eq!((&back.seen, &back.wanted), (&change.wanted, &change.seen));
    assert_eq!((&back.target, &back.field, &back.kind, back.label.as_str(), back.created), (&change.target, &change.field, &change.kind, "Milk back", 200));
    assert_eq!(listing(&store).changes, vec![*back]);
}

// spec: EXT-592
#[test]
fn ext_592_taking_back_a_waiting_change_discards_it_and_an_unsettled_one_has_none() {
    let (_dir, store) = temp("take-back");
    let change = add(&store, "milk", "2 l");
    let sender = sender(&store);
    let sending = sender.begin(&change).unwrap();
    assert_eq!(sender.take_back(&sending, "back", 1), Err(Error::Step));
    let lost = sender.outcome(&sending, Outcome::Lost).unwrap();
    assert_eq!(sender.take_back(&lost, "back", 1), Err(Error::Step));
    sender.discard(&lost).unwrap();
    let waiting = add(&store, "milk", "2 l");
    let TakenBack::Discarded(to) = sender.take_back(&waiting, "back", 1).unwrap() else { panic!("discarded") };
    assert!(to.exists());
    assert_eq!(listing(&store), Listing::default());
}
