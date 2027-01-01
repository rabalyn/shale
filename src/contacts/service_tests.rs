//! The matching of the contacts of an add-on's address books as a host service (EXT-115, ZAM-065, ZAM-067): when it starts (after a run that
//! ended, 1 s after an own note changed), where (the computer that syncs), what it waits for (no run, no retention, the writes of the
//! run) and what it writes (the keys of the matching on the contact note only). The add-ons are the caller's `Candidate`s, so these tests
//! need no add-on process; the engine's own cases are `matching_tests.rs`.

use super::*;
use crate::extension::app::scheduler::{Done, Outcome};
use crate::vault_state::{AddressBook, BookKind};
use shale_source_protocol::NeedsConfirm;
use std::sync::Arc;
use test_dir::TestDir;

const CONTACT: &str =
    "---\ntype: person\nsource: zammad\nzammad-account: Work\nzammad-user-id: 77\nname: Max Mustermann\nemail: max@kunde.example\norg-user-id: P-4711\nsomething-of-the-person: stays\n---\n\n# Max Mustermann\n\n## My notes\nMeine Notiz.\n";
const BOOK: &str = "addons/Zammad-Kontakte/2026/10";

struct Rig {
    dir: TestDir,
    vault: Vault,
    settings: VaultSettings,
    matching: Matching,
    busy: Busy,
}

impl Rig {
    fn new(tag: &str) -> Rig {
        let dir = TestDir::new(tag);
        std::fs::create_dir_all(dir.join(BOOK)).unwrap();
        std::fs::create_dir_all(dir.join("People")).unwrap();
        std::fs::write(dir.join(BOOK).join("Max Mustermann.md"), CONTACT).unwrap();
        let mut vault = Vault::open(&dir).unwrap();
        vault.rescan();
        let settings = VaultSettings { address_books: vec![AddressBook { name: "Mine".into(), folder: "People".into(), kind: BookKind::Own, id_property: "personalnummer".into() }], ..VaultSettings::default() };
        Rig { dir, vault, settings, matching: Matching::default(), busy: Busy::default() }
    }

    fn contact(&self) -> String {
        std::fs::read_to_string(self.dir.join(BOOK).join("Max Mustermann.md")).unwrap()
    }

    fn own(&mut self, name: &str, text: &str) {
        std::fs::write(self.dir.join("People").join(name), text).unwrap();
        self.vault.rescan();
    }

    fn tick(&mut self, candidates: &[Candidate]) -> Tick {
        let waker: Waker = Arc::new(|| {});
        self.matching.tick(Some(&self.vault), &self.settings, &self.busy, &waker, candidates)
    }

    /// Ticks until no matching runs; what the ticks said, together. The deadline only ends a test that hangs: the matching writes to the
    /// disk, which can stall for many seconds under load (DEV-130).
    fn settle(&mut self, candidates: &[Candidate]) -> Tick {
        let mut all = Tick::default();
        let deadline = Instant::now() + Duration::from_secs(300);
        while Instant::now() < deadline {
            let t = self.tick(candidates);
            all.toasts.extend(t.toasts);
            all.changed |= t.changed;
            if !self.matching.running("zammad") {
                return all;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the matching did not end");
    }
}

fn family() -> Family {
    Family { family: "contact".into(), folder: Ok(PathBuf::from("addons/Zammad-Kontakte")), identity: vec!["zammad-account".into(), "zammad-user-id".into()] }
}

fn candidate(here: bool, idle: bool) -> Candidate {
    Candidate { addon: "zammad".into(), families: vec![family()], here, idle }
}

fn ended(outcome: Outcome) -> Done {
    Done { addon: "zammad".into(), account: "Work".into(), outcome, counts: None }
}

const LINKED: &str = "own-contact: \"[[People/Max M|Max M]]\"\nown-contact-match: email\n";

// spec: EXT-115, ZAM-065
#[test]
fn ext_115_a_run_that_ended_matches_the_address_book_families_of_its_add_on_after_its_writes_and_a_cancelled_or_stopped_run_does_not() {
    let mut r = Rig::new("contacts-service-run");
    r.own("Max M.md", "---\ntype: person\nemail: max@kunde.example\n---\n\n# Max\n");
    // a run that was cancelled, failed, asks for a yes or ended for another add-on does not match
    r.matching.runs_ended(&[ended(Outcome::Cancelled), ended(Outcome::Failed("no network".into())), ended(Outcome::NeedsConfirm(NeedsConfirm { count: 5000, what: None }))]);
    r.settle(&[candidate(true, true)]);
    assert_eq!(r.contact(), CONTACT, "nothing was matched: no run ended well");
    // a run that ended well, but its writes are not in (or a run or retention goes): the matching waits and keeps the wish
    r.matching.runs_ended(&[ended(Outcome::Done)]);
    r.tick(&[candidate(true, false)]);
    assert!(!r.matching.running("zammad") && r.contact() == CONTACT, "the add-on is not idle: no matching");
    // the writes are in: the families are matched, also when no contact changed in the run (the notes were there before)
    let t = r.settle(&[candidate(true, true)]);
    assert!(t.changed && t.toasts.is_empty(), "{t:?}");
    assert!(r.contact().contains(LINKED), "{}", r.contact());
    assert!(r.contact().contains("something-of-the-person: stays\n") && r.contact().ends_with("## My notes\nMeine Notiz.\n"));
    // the wish is spent: nothing runs again; a run of an add-on that has no address-book family (no candidate) is no wish
    std::fs::write(r.dir.join(BOOK).join("Max Mustermann.md"), CONTACT).unwrap();
    r.matching.runs_ended(&[Done { addon: "other".into(), ..ended(Outcome::Done) }]);
    r.settle(&[candidate(true, true)]);
    assert_eq!(r.contact(), CONTACT, "nothing was due");
    // an add-on that is switched off meanwhile (no candidate) or that another computer syncs loses its wish
    r.matching.runs_ended(&[ended(Outcome::Done)]);
    r.tick(&[]);
    r.settle(&[candidate(true, true)]);
    r.matching.runs_ended(&[ended(Outcome::Done)]);
    r.tick(&[candidate(false, true)]);
    r.settle(&[candidate(true, true)]);
    assert_eq!(r.contact(), CONTACT, "the wish of a started add-on on this computer is the only one served");
}

// spec: EXT-115, ZAM-065, ZAM-044
#[test]
fn ext_115_a_change_of_an_own_note_matches_again_after_it_settled_and_on_the_computer_that_syncs_only() {
    let mut r = Rig::new("contacts-service-own");
    let here = [candidate(true, true)];
    assert!(!r.contact().contains("own-contact"));
    // the first look at the vault (no run ended): the own notes settle for REMATCH_AFTER, then the contacts are matched once
    r.tick(&here);
    assert!(!r.matching.running("zammad"), "the change must stay for a moment first");
    std::thread::sleep(REMATCH_AFTER + Duration::from_millis(100));
    r.settle(&here);
    assert!(!r.contact().contains("own-contact"), "no own note fits the contact");
    // the person writes an own note with the address: matched again, without a run
    r.own("Max M.md", "---\ntype: person\nemail: max@kunde.example\n---\n\n# Max\n");
    let t = r.tick(&here);
    assert!(!r.matching.running("zammad") && t.repaint_after == Some(REMATCH_AFTER), "typing in a note matches once, after it settled: {t:?}");
    assert!(!r.contact().contains("own-contact"));
    std::thread::sleep(REMATCH_AFTER + Duration::from_millis(100));
    let t = r.settle(&here);
    assert!(t.changed && r.contact().contains(LINKED), "{}", r.contact());
    assert_eq!(std::fs::read_to_string(r.dir.join("People/Max M.md")).unwrap(), "---\ntype: person\nemail: max@kunde.example\n---\n\n# Max\n", "the own note is not written");
    // a change of a note that is no own note, or of the contact itself, matches nothing again
    std::fs::write(r.dir.join("Other.md"), "x\n").unwrap();
    r.vault.rescan();
    r.tick(&here);
    std::thread::sleep(REMATCH_AFTER + Duration::from_millis(100));
    r.tick(&here);
    assert!(!r.matching.running("zammad"), "the own notes are what they were");
    // another computer syncs this vault: this one never writes the contact notes
    let before = r.contact();
    r.own("Max Privat.md", "max@kunde.example\n");
    let there = [candidate(false, true)];
    r.tick(&there);
    std::thread::sleep(REMATCH_AFTER + Duration::from_millis(100));
    r.tick(&there);
    assert!(!r.matching.running("zammad") && r.contact() == before);
    // no vault: nothing runs and nothing is kept
    let waker: Waker = Arc::new(|| {});
    assert_eq!(r.matching.tick(None, &r.settings, &r.busy, &waker, &here), Tick::default());
}

// spec: EXT-115, ZAM-065
#[test]
fn ext_115_an_own_note_that_changes_while_the_matching_runs_is_matched_when_it_ended() {
    let mut r = Rig::new("contacts-service-dirty");
    let here = [candidate(true, true)];
    r.tick(&here);
    std::thread::sleep(REMATCH_AFTER + Duration::from_millis(100));
    r.settle(&here);
    // a matching that is slow is going (it read the own notes before the change below); it ends when the test lets it, not after a time
    let (release, gate) = std::sync::mpsc::channel::<()>();
    let slow = r.busy.spawn_quiet(
        Key::new("contacts-match").with("zammad"),
        "slow",
        move || {
            let _ = gate.recv();
            Report::default()
        },
        || {},
    );
    r.matching.jobs.insert("zammad".into(), slow.unwrap());
    r.own("Max M.md", "---\ntype: person\nemail: max@kunde.example\n---\n\n# Max\n");
    r.tick(&here);
    std::thread::sleep(REMATCH_AFTER + Duration::from_millis(100));
    r.tick(&here);
    assert!(!r.contact().contains(LINKED), "the running matching did not see the note");
    release.send(()).unwrap();
    // when it ended, the change is matched without another change
    let t = r.settle(&here);
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while std::time::Instant::now() < end {
        if r.contact().contains(LINKED) {
            break;
        }
        r.settle(&here);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(r.contact().contains(LINKED) && t.toasts.is_empty(), "{}", r.contact());
}

// spec: EXT-115, ZAM-049
#[test]
fn ext_115_no_run_and_no_retention_of_the_add_on_overlaps_the_matching() {
    let mut r = Rig::new("contacts-service-overlap");
    r.own("Max M.md", "---\ntype: person\nemail: max@kunde.example\n---\n\n# Max\n");
    // a run or a retention is going (the candidate is not idle): a change of an own note is not followed and a run that ended waits
    let busy = [candidate(true, false)];
    r.tick(&busy);
    std::thread::sleep(REMATCH_AFTER + Duration::from_millis(100));
    r.matching.runs_ended(&[ended(Outcome::Done)]);
    for _ in 0..3 {
        r.tick(&busy);
        assert!(!r.matching.running("zammad"), "the add-on's writes and the matching never go together");
    }
    assert_eq!(r.contact(), CONTACT);
    // as soon as nothing of the add-on goes, the matching of the run that ended starts, and while it runs it says so (a run waits for it)
    let idle = [candidate(true, true)];
    r.tick(&idle);
    assert!(r.matching.running("zammad"), "it started at once");
    r.settle(&idle);
    assert!(r.contact().contains(LINKED) && !r.matching.running("zammad"));
}

// spec: ZAM-067, EXT-115, ZAM-065
#[test]
fn zam_067_ext_115_the_matching_never_writes_an_own_note_and_only_the_keys_of_the_matching_on_the_contact_note() {
    let mut r = Rig::new("contacts-service-readonly");
    r.own("Max M.md", "---\ntype: person\nemail: max@kunde.example\ntags: [person]\n---\n\n# Max\n\nMy own text.\n");
    r.own("Other.md", "# Other\n");
    std::fs::create_dir_all(r.dir.join("Elsewhere")).unwrap();
    std::fs::write(r.dir.join("Elsewhere/Max.md"), "max@kunde.example\n").unwrap();
    let own_before: Vec<(String, Vec<u8>)> = ["People/Max M.md", "People/Other.md", "Elsewhere/Max.md"].iter().map(|p| (p.to_string(), std::fs::read(r.dir.join(p)).unwrap())).collect();
    r.matching.runs_ended(&[ended(Outcome::Done)]);
    let t = r.settle(&[candidate(true, true)]);
    assert!(t.changed);
    let own_after: Vec<(String, Vec<u8>)> = own_before.iter().map(|(p, _)| (p.clone(), std::fs::read(r.dir.join(p)).unwrap())).collect();
    assert_eq!(own_after, own_before, "no own note was written, and a note outside the books was not even a candidate");
    // the contact differs from before by the two keys of the matching, in the front matter, and by nothing else
    let after = r.contact();
    assert_eq!(after.replace(LINKED, ""), CONTACT, "{after}");
    // the person's decision is kept: a link set by hand stays, although another own note fits
    std::fs::write(r.dir.join(BOOK).join("Max Mustermann.md"), CONTACT.replace("something-of-the-person", "own-contact: \"[[Elsewhere/Max|Max]]\"\nown-contact-match: manual\nsomething-of-the-person")).unwrap();
    let manual = r.contact();
    r.matching.runs_ended(&[ended(Outcome::Done)]);
    let t = r.settle(&[candidate(true, true)]);
    assert!(!t.changed && r.contact() == manual, "{}", r.contact());
    // a note below the folder that has no identity is no contact of the family and is not written
    std::fs::write(r.dir.join(BOOK).join("Stray.md"), "---\nname: Max Mustermann\nemail: max@kunde.example\n---\n").unwrap();
    r.matching.runs_ended(&[ended(Outcome::Done)]);
    r.settle(&[candidate(true, true)]);
    assert_eq!(std::fs::read_to_string(r.dir.join(BOOK).join("Stray.md")).unwrap(), "---\nname: Max Mustermann\nemail: max@kunde.example\n---\n");
}

// spec: EXT-115, ZAM-063
#[test]
fn ext_115_the_id_property_of_an_own_book_is_the_property_read_in_its_notes_and_the_org_user_id_of_the_contact_is_compared() {
    let mut r = Rig::new("contacts-service-id");
    std::fs::create_dir_all(r.dir.join("Kollegen")).unwrap();
    // the contact has the ID P-4711, an address that fits another note and a name that fits a third
    r.own("Hans Meier.md", "---\npersonalnummer: p-4711\n---\n\n# Hans Meier\n");
    r.own("Max M.md", "---\nemail: max@kunde.example\n---\n");
    r.own("Max Mustermann.md", "# Max\n");
    let run = |r: &mut Rig| {
        r.matching.runs_ended(&[ended(Outcome::Done)]);
        r.settle(&[candidate(true, true)]);
        r.contact()
    };
    assert!(run(&mut r).contains("own-contact: \"[[People/Hans Meier|Hans Meier]]\"\nown-contact-match: id\n"), "the property of the book, case ignored, decides first");
    // the book names no property: the step is skipped and the address decides
    r.settings.address_books[0].id_property = String::new();
    assert!(run(&mut r).contains(LINKED), "{}", r.contact());
    // the property is read in the notes of the book that names it and only there: a second own book with another property
    std::fs::write(r.dir.join("Kollegen/Hugo.md"), "---\nbadge: P-4711\n---\n# Hugo\n").unwrap();
    r.vault.rescan();
    r.settings.address_books.push(AddressBook { name: "Colleagues".into(), folder: "Kollegen".into(), kind: BookKind::Own, id_property: "badge".into() });
    assert!(run(&mut r).contains("own-contact: \"[[Kollegen/Hugo|Hugo]]\"\nown-contact-match: id\n"), "{}", r.contact());
    // a book of another kind has no property to read and is no own book
    r.settings.address_books.push(AddressBook { name: "Zammad contacts".into(), folder: "addons/Zammad-Kontakte".into(), kind: BookKind::Zammad, id_property: "personalnummer".into() });
    assert_eq!(engine::own_books(&r.settings).iter().map(|b| (b.folder.as_str(), b.id_property.as_str())).collect::<Vec<_>>(), [("People", ""), ("Kollegen", "badge")]);
}

// spec: EXT-115, ADDON-006
#[test]
fn ext_115_a_family_whose_folder_is_refused_is_not_matched_and_the_person_is_told_once() {
    let mut r = Rig::new("contacts-service-refused");
    r.own("Max M.md", "---\nemail: max@kunde.example\n---\n");
    let refused = Candidate { families: vec![Family { folder: Err("Address book folder: leaves the addons folder".into()), ..family() }, family()], ..candidate(true, true) };
    r.matching.runs_ended(&[ended(Outcome::Done)]);
    let t = r.settle(&[refused]);
    assert_eq!(t.toasts, ["Zammad: the matching with your address book: Address book folder: leaves the addons folder"]);
    assert!(r.contact().contains(LINKED), "the other family is matched as before");
}

// spec: ADDON-020, EXT-115, ADDON-041
#[test]
fn addon_020_no_matching_starts_while_the_source_folders_wait_for_the_answer_and_the_due_one_runs_afterwards() {
    let mut r = Rig::new("contacts-service-paused");
    r.own("Max M.md", "---\ntype: person\nemail: max@kunde.example\n---\n\n# Max\n");
    let here = [candidate(true, true)];
    // paused (the move of the source folders is unanswered or runs): a run that ended well wishes a matching, and none starts
    r.matching.set_paused(true);
    r.matching.runs_ended(&[ended(Outcome::Done)]);
    for _ in 0..3 {
        r.tick(&here);
        assert!(!r.matching.running("zammad"), "nothing is written while paused");
    }
    assert_eq!(r.contact(), CONTACT);
    // the wish is kept, and it is served when the pause is over
    r.matching.set_paused(false);
    let t = r.settle(&here);
    assert!(t.changed && r.contact().contains(LINKED), "{}", r.contact());
}

// spec: EXT-410, EXT-115
#[test]
fn ext_410_a_matching_that_was_started_in_one_vault_and_ends_after_another_was_opened_writes_the_first_vaults_contact_and_not_the_others() {
    let mut a = Rig::new("contacts-service-switch-a");
    let mut b = Rig::new("contacts-service-switch-b");
    // both vaults hold the same contact and an own note that fits it: a matching in either would write the keys of the matching
    for r in [&mut a, &mut b] {
        r.own("Max M.md", "---\ntype: person\nemail: max@kunde.example\n---\n\n# Max\n");
    }
    let tree = TreeLock::default();
    a.matching.set_tree(tree.clone());
    let held = tree.hold();
    a.matching.runs_ended(&[ended(Outcome::Done)]);
    let waker: Waker = Arc::new(|| {});
    a.tick(&[candidate(true, true)]);
    assert!(a.matching.running("zammad"), "started in the first vault, it waits for the vault's lock");
    // the other vault is opened while it waits, and the lock is let go there (the add-on is not idle in that vault, so no matching of its own starts there)
    let not_idle = [candidate(true, false)];
    a.matching.tick(Some(&b.vault), &b.settings, &a.busy, &waker, &not_idle);
    drop(held);
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while std::time::Instant::now() < end {
        a.matching.tick(Some(&b.vault), &b.settings, &a.busy, &waker, &not_idle);
        if !a.matching.running("zammad") {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!a.matching.running("zammad"), "the matching ended");
    assert!(a.contact().contains(LINKED), "the contact of the vault it was started in has the keys: {}", a.contact());
    assert_eq!(b.contact(), CONTACT, "the contact of the vault that was opened meanwhile is not touched");
}

// spec: DATA-034, EXT-115, ZAM-065
#[test]
fn data_034_the_service_hands_the_failed_texts_of_the_vault_to_the_matching() {
    let mut r = Rig::new("contacts-service-read-failed");
    r.own("Max M.md", "---\ntype: person\nemail: max@kunde.example\n---\n\n# Max\n");
    r.own("Anna.md", "---\ntype: person\nemail: anna@kunde.example\n---\n\n# Anna\n");
    let bad = format!("{CONTACT}{}\n", crate::vault::PANIC_MARKER);
    std::fs::write(r.dir.join(BOOK).join("Max Mustermann.md"), &bad).unwrap();
    let other = CONTACT.replace("Max Mustermann", "Anna").replace("max@kunde.example", "anna@kunde.example").replace("zammad-user-id: 77", "zammad-user-id: 78").replace("org-user-id: P-4711\n", "");
    std::fs::write(r.dir.join(BOOK).join("Anna.md"), other).unwrap();
    r.vault.rescan();
    assert!(r.vault.read_failed(&PathBuf::from(BOOK).join("Max Mustermann.md")));
    r.matching.runs_ended(&[ended(Outcome::Done)]);
    // the break: in `tick` hand `FailedTexts::default()` to `work` instead of `vault.failed_texts()`: the note is written and no message is told
    let t = r.settle(&[candidate(true, true)]);
    assert_eq!(r.contact(), bad, "byte for byte");
    assert!(t.changed, "the other note was written");
    assert!(std::fs::read_to_string(r.dir.join(BOOK).join("Anna.md")).unwrap().contains("own-contact: \"[[People/Anna|Anna]]\""));
    assert!(t.toasts.len() == 1 && t.toasts[0].contains("Max Mustermann.md") && t.toasts[0].contains("error in Shale"), "{t:?}");
}
