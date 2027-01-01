//! The sync of the Zammad add-on end to end (ZAM-013 to ZAM-053, EXT-094 to EXT-105): the add-on runs in process behind the real host,
//! and its notes are compared with the golden files of the notes that the built-in Zammad wrote for the same server data (`reference.rs`).

use super::kit::{note_of, same_server, seed, touch, without_dates, Rig, Seed, ACCOUNT, CONTACTS};
use super::reference::Reference;
use crate::addons::layout_note::write::Change;
use crate::extension::app::scheduler::Outcome as Ran;
use crate::extension::app::testkit::{wait_for, waker};
use crate::extension::services::propose::Outcome;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::time::Instant;

/// The bytes of the log that two tickets have: 5000 of them, as the media index (IMP-102) looks only at files from 4096 bytes on.
fn log_bytes() -> Vec<u8> {
    "log bytes\n".repeat(500).into_bytes()
}

/// The attachments of the first article of tickets 1 and 2 (ZAM-053): a text and a picture, one over the cap of 1 MB, and a file of
/// ticket 2 that has the bytes of the text of ticket 1.
fn attachments(articles: &mut HashMap<u64, Vec<Value>>, files: &mut HashMap<(u64, u64, u64), Vec<u8>>) {
    articles.get_mut(&1).unwrap()[0]["attachments"] = json!([
        {"id": 1, "filename": "vpn client.log", "size": 5000, "preferences": {"Mime-Type": "text/plain"}},
        {"id": 2, "filename": "shot.png", "size": 4, "preferences": {"Mime-Type": "image/png", "Content-ID": "<x>"}},
        {"id": 3, "filename": "big.csv", "size": 2_000_000}]);
    articles.get_mut(&2).unwrap()[0]["attachments"] = json!([{"id": 1, "filename": "same log.txt", "size": 5000, "preferences": {"Mime-Type": "text/plain"}}]);
    files.insert((1, 100, 1), log_bytes());
    files.insert((1, 100, 2), b"PNGX".to_vec());
    files.insert((2, 200, 1), log_bytes());
}

/// The outcomes of a run that are tickets (the main family, named `default`).
fn tickets_of(written: &[Outcome]) -> Vec<&Outcome> {
    written.iter().filter(|o| matches!(o, Outcome::Layout { family, .. } if family == "default")).collect()
}

/// The outcomes of a run that are contacts.
fn contacts_of(written: &[Outcome]) -> Vec<&Outcome> {
    written.iter().filter(|o| matches!(o, Outcome::Layout { family, .. } if family == "contact")).collect()
}

// spec: ZAM-031, ZAM-035, ZAM-050, EXT-097, EXT-105, EXT-109, EXT-099
#[test]
fn zam_031_a_big_first_sync_asks_then_the_seed_writes_the_notes_of_today_byte_for_byte_and_the_account_shows_the_counts() {
    let Some(mut rig) = Rig::new("seed") else { return };
    let mut golden = Reference::new("seed");
    rig.server(|z| seed(z, 7));
    rig.set_account(|a| {
        a.values.insert("ask_above".into(), json!(3));
    });
    // the first run counts the tickets, asks and writes nothing
    let asked = rig.run(false);
    assert!(matches!(&asked.outcome, Ran::NeedsConfirm(n) if n.count == 7), "{:?}", asked.outcome);
    assert!(rig.files().is_empty() && rig.written.is_empty(), "nothing is written before the yes");
    // a no ends it
    rig.answer(false);
    assert!(rig.files().is_empty());
    // a yes runs it again with `confirmed` and the seed is written
    rig.run(false);
    rig.answer(true);
    let done = rig.finish();
    assert_eq!(done.outcome, Ran::Done);
    let counts = done.counts.expect("a run says what it did (ZAM-035)");
    assert_eq!((counts.new, counts.changed, counts.unchanged, counts.failed), (7, 0, 0, 0), "{counts:?}");
    assert!(rig.result_line().unwrap().contains("7 new, 0 changed, 0 unchanged"), "the counts of the run are shown on the account");
    golden.run();
    let (ours, theirs) = (same_server(rig.all_notes(), &rig.base), same_server(golden.notes(), &golden.base()));
    assert_eq!(ours.len(), 7);
    assert!(ours.keys().next().unwrap().ends_with("addons/Zammad-Tickets/2026/11/10001 Ticket 1 about printers.md"), "the creation month of the ticket, below the account's folder: {:?}", ours.keys().next());
    assert_eq!(ours, theirs, "the same names and the same bytes as the notes of today");
    assert!(rig.written.iter().all(|o| matches!(o, Outcome::Layout { change: Change::New, .. })) && rig.written.len() == 7 + 2, "the seven tickets and the two people they name");
}

// spec: VAULT-070, VAULT-069, ZAM-037
#[test]
fn vault_070_a_second_sync_of_an_unchanged_ticket_writes_nothing_and_keeps_the_dates_the_note_was_made_with() {
    let Some(mut rig) = Rig::new("no-restamp") else { return };
    rig.server(|z| seed(z, 3));
    assert_eq!(rig.sync().outcome, Ran::Done);
    let stamped = rig.all_notes();
    assert!(stamped.values().all(|t| t.contains("\ncreated: ") && t.contains("\nmodified: ")), "a new note has both dates: {stamped:?}");
    let times = |rig: &Rig| rig.files().iter().map(|f| std::fs::metadata(rig.root.join(f)).and_then(|m| m.modified()).unwrap()).collect::<Vec<_>>();
    let before = times(&rig);
    let again = rig.sync().counts.unwrap();
    assert_eq!((again.new, again.changed, again.failed), (0, 0, 0), "{again:?}");
    assert!(rig.written.is_empty(), "nothing is proposed again: {:?}", rig.written);
    assert_eq!(rig.all_notes(), stamped, "the notes are the bytes they were");
    assert_eq!(times(&rig), before, "and no file was written");
}

// spec: ZAM-034, ZAM-037, ZAM-038, ZAM-039, EXT-097, EXT-098
#[test]
fn zam_037_a_changed_ticket_updates_its_note_and_the_persons_text_and_keys_stay_and_an_edit_of_an_owned_part_is_kept_as_a_copy() {
    let Some(mut rig) = Rig::new("update") else { return };
    let mut golden = Reference::new("update");
    rig.server(|z| seed(z, 3));
    assert_eq!(rig.sync().outcome, Ran::Done);
    golden.run();
    // a run without a change writes nothing
    let again = rig.sync().counts.unwrap();
    assert_eq!((again.new, again.changed, again.failed), (0, 0, 0), "{again:?}");
    assert!(rig.written.is_empty(), "the notes are not proposed again: {:?}", rig.written);
    // the person writes under My notes and adds a key of their own: not an edit of an owned part
    let edit = |text: String| crate::own::line::typed_at_end(&text.replacen("zammad-hash", "rating: 5\nzammad-hash", 1), "Meine Notiz.\n");
    let (path, text) = note_of(&rig.all_notes(), 1);
    rig.write(&path, &edit(text));
    rig.server(|z| touch(z, 1, 1, "closed"));
    let r = rig.sync().counts.unwrap();
    golden.run();
    assert_eq!((r.changed, r.failed), (1, 0), "{r:?}");
    assert!(matches!(&tickets_of(&rig.written)[..], [Outcome::Layout { change: Change::Changed, conflicts: 0, .. }]), "{:?}", rig.written);
    assert!(contacts_of(&rig.written).iter().all(|o| matches!(o, Outcome::Layout { change: Change::Unchanged, .. })), "the people of the ticket are proposed again and have not changed: {:?}", rig.written);
    let now = rig.note(1);
    assert!(now.contains("rating: 5\n") && now.contains("## My notes\nMeine Notiz.\n\n<!-- shale: check 1 ") && now.contains("state: closed\n"), "{now}");
    assert_eq!(same_server(rig.all_notes(), &rig.base), same_server(golden.notes(), &golden.base()), "the update is the one of today");
    assert_eq!(rig.files().len(), 3, "no copy");
    // the person corrects a word in an article: an owned part. The ticket changes at the source, the article does not: the source says nothing new
    // about the article, so the person's word stays, nothing is copied and no block is made (OWN-009 a; the block of an article that the source changed is
    // in `addons/layout_note/owned_tests.rs`)
    let fix = |text: String| text.replace("Hello from ticket 1", "Hello, I changed this");
    rig.write(&path, &fix(rig.note(1)));
    rig.server(|z| touch(z, 1, 2, "open"));
    rig.sync();
    assert!(matches!(&tickets_of(&rig.written)[..], [Outcome::Layout { conflicts: 0, .. }]), "{:?}", rig.written);
    assert_eq!(rig.files().len(), 3, "no copy");
    let fresh = rig.note(1);
    assert!(fresh.contains("Hello, I changed this") && fresh.contains("state: open\n") && fresh.contains("rating: 5\n") && fresh.contains("## My notes\nMeine Notiz.\n"), "{fresh}");
}

// spec: ZAM-053, ZAM-054, ZAM-121, EXT-101
#[test]
fn zam_053_the_host_fetches_the_files_of_a_new_section_only_stores_a_file_the_vault_has_once_and_links_a_big_one_back() {
    let Some(mut rig) = Rig::new("files") else { return };
    let mut golden = Reference::new("files");
    rig.server(|z| seed(z, 2));
    rig.set_account(|a| {
        a.values.insert("max_file_mb".into(), json!(1));
    });
    rig.server(|z| attachments(&mut z.articles, &mut z.attachments));
    assert_eq!(rig.sync().outcome, Ran::Done);
    golden.run();
    let n = rig.note(1);
    assert!(n.contains("attachments: [vpn client.log, shot.png, big.csv]\n"), "{n}");
    assert!(
        n.contains("> - [[addons/Zammad-Tickets/data/2026/11/10001 Ticket 1 about printers files/100-1-vpn client.log]]\n> - ![[addons/Zammad-Tickets/data/2026/11/10001 Ticket 1 about printers files/100-2-shot.png]]\n> - Not downloaded: big.csv, 2.0 MB, [open in Zammad]("),
        "{n}"
    );
    let log = rig.root.join("addons/Zammad-Tickets/data/2026/11/10001 Ticket 1 about printers files/100-1-vpn client.log");
    assert_eq!(std::fs::read(log).unwrap(), log_bytes());
    assert!(!rig.root.join("addons/Zammad-Tickets/data/2026/11/10001 Ticket 1 about printers files/100-3-big.csv").exists(), "a file over the cap is not downloaded");
    // the same bytes in another ticket are linked, not stored again (ZAM-121): one file of these bytes, here as in the notes of today
    let of_bytes = |files: Vec<String>, read: &dyn Fn(&str) -> Vec<u8>| files.into_iter().filter(|f| read(f) == log_bytes()).count();
    assert_eq!(of_bytes(rig.files(), &|f| std::fs::read(rig.root.join(f)).unwrap()), 1, "{:?}", rig.files());
    assert_eq!(rig.files(), golden.files(), "the same files as today's sync stores");
    for f in rig.files().iter().filter(|f| !f.ends_with(".md")) {
        assert_eq!(std::fs::read(rig.root.join(f)).unwrap(), golden.read(f), "{f}");
    }
    assert_eq!(same_server(rig.all_notes(), &rig.base), same_server(golden.notes(), &golden.base()), "the notes with their links are those of today");
    // the ticket changes: its article is the same, so the host does not ask for its files again
    let mark = rig.server(|z| z.requests.len());
    rig.server(|z| touch(z, 1, 1, "closed"));
    let r = rig.sync().counts.unwrap();
    assert_eq!((r.changed, r.files), (1, 2), "{r:?}: the add-on lists the files of the articles it proposes; the host asks only for those of a new or changed section");
    let asked = rig.server(|z| z.requests[mark..].to_vec());
    assert!(asked.iter().all(|q| !q.contains("ticket_attachment")), "{asked:?}");
    assert!(rig.note(1).contains("state: closed\n") && rig.note(1).contains("- [[addons/Zammad-Tickets/data/2026/11/10001 Ticket 1 about printers files/100-1-vpn client.log]]"));
}

// spec: ZAM-045, EXT-099, ADDON-006, EXT-104
#[test]
fn zam_045_the_notes_of_an_account_go_below_its_own_folder_and_a_folder_that_leaves_the_addons_folder_stops_the_run() {
    let Some(mut rig) = Rig::new("folder") else { return };
    rig.server(|z| seed(z, 2));
    rig.set_account(|a| a.folder = "Support/Tickets".into());
    assert_eq!(rig.sync().outcome, Ran::Done);
    let files = crate::addon_zammad::kit::files_below(&rig.root, &rig.root.join("addons"));
    let (contacts, tickets): (Vec<&String>, Vec<&String>) = files.iter().partition(|f| f.starts_with("addons/Zammad-Kontakte/"));
    assert_eq!((tickets.len(), contacts.len()), (2, 2), "{files:?}");
    assert!(tickets.iter().all(|f| f.starts_with("addons/Support/Tickets/2026/11/")), "below the account's own folder, not the add-on's: {files:?}");
    // a folder that escapes is told when the run is asked for, on the resolved path, and nothing is written
    for bad in ["../outside", "/abs", "a/../../b"] {
        rig.set_account(|a| a.folder = bad.into());
        let why = rig.try_start().unwrap_err();
        assert!(why.contains("Account folder"), "{bad}: {why}");
    }
    assert!(!rig.root.join("outside").exists() && !rig.root.parent().unwrap().join("outside").exists());
    // an account that names no folder has the add-on's own
    rig.set_account(|a| a.folder = String::new());
    rig.server(|z| touch(z, 1, 1, "closed"));
    rig.sync();
    assert!(crate::addon_zammad::kit::files_below(&rig.root, &rig.root.join("addons/Zammad")).iter().any(|f| f.contains("Ticket 1")), "the add-on's own folder");
}

// spec: EXT-020, EXT-033, EXT-120
#[test]
fn ext_033_the_first_proposal_without_a_grant_is_held_and_asked_about_and_allow_writes_what_was_held() {
    use crate::extension::app::consent::allow;
    let Some(mut rig) = Rig::new("consent") else { return };
    rig.grants.clear();
    rig.server(|z| seed(z, 2));
    assert_eq!(rig.sync().outcome, Ran::Done);
    // nothing is written, and the question names the add-on and every folder it will write, below the addons folder: the account's and the
    // contacts' family folder (EXT-120)
    assert!(rig.files().is_empty() && rig.written.is_empty(), "held for want of a grant: {:?}", rig.written);
    let asks = rig.app.consent_asks(&rig.grants, &rig.addons);
    assert_eq!(asks.len(), 1, "{asks:?}");
    let folders = ["addons/Zammad-Kontakte".to_string(), "addons/Zammad-Tickets".to_string()];
    assert_eq!((asks[0].id.as_str(), asks[0].name.as_str(), asks[0].folders.as_slice()), ("zammad", "Zammad", folders.as_slice()));
    assert!(asks[0].text().contains("Zammad") && asks[0].text().contains("addons/Zammad-Tickets") && asks[0].text().contains("addons/Zammad-Kontakte"), "{}", asks[0].text());
    // Not now: it is not asked again in this run, and still nothing is written
    rig.app.decline_consent("zammad");
    assert!(rig.app.consent_asks(&rig.grants, &rig.addons).is_empty());
    rig.written = rig.app.settle_proposals(&mut rig.vault, &rig.grants).into_iter().map(|(_, o)| o).collect();
    assert!(rig.files().is_empty());
    // Allow: the grant is stored for the vault and the notes that were held are written on the next frame
    assert!(allow(&mut rig.grants, "zammad", &asks[0].folders) && !allow(&mut rig.grants, "zammad", &asks[0].folders), "a grant that is there is not made again");
    rig.written = rig.app.settle_proposals(&mut rig.vault, &rig.grants).into_iter().map(|(_, o)| o).collect();
    assert_eq!(rig.files().len(), 2, "{:?}", rig.files());
    assert!(rig.app.consent_asks(&rig.grants, &rig.addons).is_empty(), "a grant ends the question");
}

// spec: EXT-058, EXT-105
#[test]
fn ext_058_the_task_of_a_run_leaves_the_busy_list_with_the_run_and_not_after_the_silence() {
    let Some(mut rig) = Rig::new("task-ends") else { return };
    let busy = crate::busy::Busy::default();
    rig.app.set_busy(busy.clone());
    let enabled = rig.enabled.clone();
    rig.server(|z| seed(z, 2));
    // the add-on is wired (a frame has run) before the runs, as in the window
    rig.app.pump(&enabled);
    // (the add-on has no message that ends a task: its last `progress` stays in the list for 120 s unless the host ends it)
    for _ in 0..2 {
        rig.try_start().unwrap();
        let mut done = Vec::new();
        wait_for("the sync to end", || {
            // a frame starts what waits: the pump above asked the add-on for its caches, and a sync waits until that is answered (EXT-412)
            rig.app.schedule(&rig.addons, &enabled, Some(&rig.root), "me", &waker(), Instant::now());
            done.extend(rig.app.poll_syncs());
            !done.is_empty()
        });
        assert_eq!(done[0].outcome, Ran::Done);
        rig.app.settle_proposals(&mut rig.vault, &rig.grants);
    }
    for _ in 0..3 {
        rig.app.pump(&enabled);
    }
    let left: Vec<String> = busy.list().into_iter().map(|t| t.label).collect();
    assert!(left.is_empty(), "a run that ended is not a busy task, however old its last progress is: {left:?}");
}

// spec: ZAM-010, EXT-104
#[test]
fn zam_010_removing_the_account_tells_the_add_on_to_drop_its_state_and_the_notes_stay() {
    let Some(mut rig) = Rig::new("remove") else { return };
    rig.server(|z| seed(z, 2));
    assert_eq!(rig.sync().outcome, Ran::Done);
    let state_files = |rig: &Rig| -> Vec<String> {
        let kept = std::fs::read_dir(rig.data.join("shale").join("addon-state").join("zammad")).into_iter().flatten().flatten();
        // (the folder of the account and its lock file stay: its documents go)
        let mine = kept.filter(|e| e.file_name().to_string_lossy().starts_with("Work"));
        mine.flat_map(|e| std::fs::read_dir(e.path()).into_iter().flatten().flatten()).map(|f| f.file_name().to_string_lossy().into_owned()).filter(|n| n != ".lock").collect()
    };
    assert!(!state_files(&rig).is_empty(), "Shale keeps the state of the account for the add-on");
    let notes_before = rig.files();
    let (enabled, mut addons) = (rig.enabled.clone(), std::mem::take(&mut rig.addons));
    assert!(rig.app.remove_account(&mut addons, "zammad", ACCOUNT, &enabled, &waker()));
    wait_for("the add-on to drop its state", || state_files(&rig).is_empty());
    assert_eq!(rig.files(), notes_before, "the notes stay in the vault (ZAM-010)");
}

/// Max (5, a customer) and Julia (7, an agent and admin) as `users/{id}?expand=true` gives them: every field of a contact note, the
/// organisation as a record, and a custom attribute with the organisation's user ID. Both servers (the add-on's and today's) get them.
fn full_users(s: &mut dyn Seed) {
    s.user(
        5,
        json!({"id": 5, "firstname": "Max", "lastname": "Mustermann", "login": "max@kunde.example", "email": "max@kunde.example", "phone": "+49 30 1234567", "mobile": "0170 1234567", "department": "Einkauf",
            "organization": {"id": 3, "name": "Kunde GmbH"}, "vip": true, "active": true, "roles": ["Customer"], "created_at": "2026-10-14T08:00:00.000Z", "updated_at": "2026-11-01T10:00:00.000Z", "staff_id": "A-17"}),
    );
    s.user(
        7,
        json!({"id": 7, "firstname": "Julia", "lastname": "Agent", "login": "julia", "email": "julia@example.com", "department": "Support", "vip": false, "active": true, "roles": ["Agent", "Admin"],
            "created_at": "2026-09-03T08:00:00.000Z", "updated_at": "2026-11-01T10:00:00.000Z", "staff_id": 4711}),
    );
}

/// The vault path and the text of the contact note of the person called `name` among `notes`.
fn contact_of(notes: &std::collections::BTreeMap<String, String>, name: &str) -> (String, String) {
    notes.iter().find(|(p, _)| p.ends_with(&format!("/{name}.md"))).map(|(p, t)| (p.clone(), t.clone())).unwrap_or_else(|| panic!("no contact note for {name}: {:?}", notes.keys()))
}

// spec: ZAM-061, ZAM-063, EXT-111, EXT-112, EXT-099
#[test]
fn zam_061_the_people_of_the_tickets_get_one_note_each_in_the_book_folder() {
    let Some(mut rig) = Rig::new("people") else { return };
    let mut golden = Reference::new("people");
    rig.server(|z| {
        seed(z, 3);
        full_users(z);
    });
    rig.set_account(|a| {
        a.values.insert("user_id_field".into(), json!("staff_id"));
    });
    assert_eq!(rig.sync().outcome, Ran::Done);
    golden.run();
    let (ours, theirs) = (without_dates(rig.contacts()), golden.contacts());
    assert_eq!(
        ours.keys().map(String::as_str).collect::<Vec<_>>(),
        ["addons/Zammad-Kontakte/2026/09/Julia Agent.md", "addons/Zammad-Kontakte/2026/10/Max Mustermann.md"],
        "one note each, in the month the user was created in, below the book's folder"
    );
    assert_eq!(ours, theirs, "the same names and the same bytes as the contacts of today");
    let (_, max) = contact_of(&ours, "Max Mustermann");
    assert!(max.starts_with("---\ntype: person\nsource: zammad\nzammad-account: Work\nzammad-user-id: 5\nname: Max Mustermann\nemail: max@kunde.example\nemails: [max@kunde.example]\nphone: +49 30 1234567\n"), "{max}");
    assert!(max.contains("organization: Kunde GmbH\norg-user-id: A-17\nzammad-role: customer\nzammad-vip: true\nzammad-active: true\n---\n\n# Max Mustermann\n\n## My notes\n"), "{max}");
    assert!(contact_of(&ours, "Julia Agent").1.contains("org-user-id: \"4711\"\nzammad-role: admin\n"), "a number as it is written, the highest role");
    // the contacts were written before the tickets that name them (EXT-112), and the tickets link them
    let family = |o: &Outcome| match o {
        Outcome::Layout { family, change: Change::New, .. } => family.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(rig.written.iter().map(family).collect::<Vec<_>>(), ["contact", "contact", "default", "default", "default"]);
    assert_eq!(same_server(rig.all_notes(), &rig.base), same_server(golden.notes(), &golden.base()), "the tickets with their links are those of today");
    assert!(rig.note(1).contains("customer: \"[[addons/Zammad-Kontakte/2026/10/Max Mustermann|Max Mustermann]]\"\n"), "{}", rig.note(1));
    // a run that changes nothing writes nothing: no ticket moved, and no user changed since the last pass
    rig.sync();
    assert!(rig.written.is_empty(), "{:?}", rig.written);
}

// spec: ZAM-056, EXT-113
#[test]
fn zam_056_the_people_of_the_tickets_are_links_to_their_contact_notes_and_a_stranger_stays_text() {
    let Some(mut rig) = Rig::new("links") else { return };
    let mut golden = Reference::new("links");
    // ticket 1: a customer and an owner with contacts, an article of a robot and one of a stranger; ticket 2: the system user as owner
    let mails = |s: &mut dyn Seed| {
        seed(s, 2);
        s.user(8, json!({"id": 8, "name": "Robot", "login": "robot", "email": "no-reply@kunde.example"}));
        s.patch(1, &mut |t| t["customer_id"] = json!(8));
        s.patch(2, &mut |t| t["owner_id"] = json!(1));
        s.article(
            1,
            json!({"id": 150, "ticket_id": 1, "type": "email", "sender": "Customer", "internal": false, "from": "Ann Stranger <ann@example.org>", "content_type": "text/plain", "body": "hi",
                "created_at": "2026-11-02T10:00:00.000Z", "created_by": "ann", "created_by_id": 1, "attachments": []}),
        );
    };
    rig.server(|z| mails(z));
    assert_eq!(rig.sync().outcome, Ran::Done);
    golden.run();
    assert_eq!(same_server(rig.all_notes(), &rig.base), same_server(golden.notes(), &golden.base()), "the same links as today, and the same text for the people Zammad does not know");
    let (one, two) = (rig.note(1), rig.note(2));
    assert!(one.contains("customer: Robot\n") && one.contains("owner: \"[[addons/Zammad-Kontakte/"), "a robot is text, the owner a link: {one}");
    assert!(
        one.contains("people: [Robot, \"[[addons/Zammad-Kontakte/") && one.contains("|Julia Agent]]\", Max Mustermann, Ann Stranger]\n"),
        "a robot, a person with no contact (Max is named by no ticket here) and a stranger are text in `people`: {one}"
    );
    assert!(!two.contains("owner:"), "the system user is no person: {two}");
    assert_eq!(rig.contacts().len(), 2, "no contact for the robot");
    // two people with one name: each gets their own link by user id (the owner's decision of 2026-12-04); today's code kept the name as text
    let Some(mut twins) = Rig::new("twins") else { return };
    twins.server(|z| {
        seed(z, 1);
        z.user(9, json!({"id": 9, "firstname": "Julia", "lastname": "Agent", "login": "julia2", "email": "julia2@example.com"}));
        z.patch(1, &mut |t| t["customer_id"] = json!(9));
    });
    twins.sync();
    let note = twins.note(1);
    let own: Vec<&str> = note.lines().filter(|l| l.starts_with("owner:") || l.starts_with("customer:")).collect();
    assert!(own.iter().all(|l| l.contains("[[addons/Zammad-Kontakte/") && l.contains("|Julia Agent]]")), "{own:?}");
    assert_ne!(own[0], own[1], "two notes, two links: {own:?}");
    assert_eq!(twins.contacts().len(), 2, "Julia and her namesake: Max is named by no ticket here");
}

// spec: ZAM-062, ZAM-065, ZAM-061
#[test]
fn zam_062_a_change_in_zammad_reaches_the_contact_note_and_the_matching_keys_stay() {
    let Some(mut rig) = Rig::new("change") else { return };
    let mut golden = Reference::new("change");
    rig.server(|z| {
        seed(z, 2);
        full_users(z);
    });
    rig.sync();
    golden.run();
    // the person's text and keys in the note of Max, and the keys the matching with the own address book wrote
    let (path, text) = contact_of(&rig.contacts(), "Max Mustermann");
    let edit = |t: &str| crate::own::line::typed_at_end(&t.replacen("zammad-active: true\n", "zammad-active: true\nown-contact: \"[[People/Max M]]\"\nown-contact-match: id\nrating: 5\n", 1), "Meine Notiz.\n");
    rig.write(&path, &edit(&text));
    // Zammad changes Max and deactivates him; no ticket moves, so no ticket is read again
    let change = |s: &mut dyn Seed| {
        s.user(
            5,
            json!({"id": 5, "firstname": "Max", "lastname": "Mustermann", "login": "max@kunde.example", "email": "max.new@kunde.example", "phone": "+49 30 999", "department": "Verkauf", "organization": {"id": 3, "name": "Kunde GmbH"},
                "vip": true, "active": false, "roles": ["Customer"], "created_at": "2026-10-14T08:00:00.000Z", "updated_at": "2099-01-01T00:00:00.000Z", "staff_id": "A-18"}),
        )
    };
    rig.server(|z| change(z));
    let mark = rig.server(|z| z.requests.len());
    let r = rig.sync().counts.unwrap();
    golden.run();
    assert_eq!((r.new, r.changed, r.unchanged, r.failed), (0, 0, 2, 0), "{r:?}");
    assert!(matches!(&rig.written[..], [Outcome::Layout { family, change: Change::Changed, .. }] if family == "contact"), "one contact, nothing else: {:?}", rig.written);
    let asked = rig.server(|z| z.requests[mark..].to_vec());
    assert_eq!(asked.iter().filter(|q| q.contains("users/search")).count(), 1, "one search, never a request per contact: {asked:?}");
    let now = rig.contacts();
    let (_, changed) = contact_of(&now, "Max Mustermann");
    assert!(changed.contains("email: max.new@kunde.example\nemails: [max.new@kunde.example, max@kunde.example]\nphone: +49 30 999\n") && changed.contains("department: Verkauf\n") && changed.contains("zammad-active: false\n"), "{changed}");
    assert!(
        changed.contains("own-contact: \"[[People/Max M]]\"\nown-contact-match: id\nrating: 5\n") && crate::own::line::without_line(&changed).ends_with("## My notes\nMeine Notiz.\n"),
        "the keys of the matching, the person's keys and text stay: {changed}"
    );
    // (today's run also matches the contacts with the own address book at its end, which takes a link no own note supports away: that is the
    // host's service now, EXT-115, and its keys are the matching's)
    let without_matching =
        |notes: &BTreeMap<String, String>| -> BTreeMap<String, String> { notes.iter().map(|(p, t)| (p.clone(), t.lines().filter(|l| !l.starts_with("own-contact")).map(|l| format!("{l}\n")).collect::<String>())).collect() };
    assert_eq!(without_matching(&without_dates(now.clone())), without_matching(&golden.contacts()), "the same bytes as the update of today");
    assert!(contact_of(&now, "Julia Agent").1.contains("zammad-active: true\n"), "a user that did not change is left alone");
}

// spec: ZAM-067, EXT-114
#[test]
fn zam_067_a_run_never_writes_the_own_address_book_or_any_note_outside_the_addons_folder() {
    let Some(mut rig) = Rig::new("own") else { return };
    rig.server(|z| {
        seed(z, 3);
        full_users(z);
    });
    // the own address book, with a person who is also a Zammad contact, and a note of the vault's own
    rig.write_new("People/Max Mustermann.md", "---\ntype: person\nname: Max Mustermann\nemail: max@kunde.example\n---\n\n# Max Mustermann\n\nMy own note.\n");
    rig.write_new("Notes/Daily.md", "# Daily\n\nNothing to do with Zammad.\n");
    let outside = |rig: &Rig| -> BTreeMap<String, Vec<u8>> {
        let all = crate::addon_zammad::kit::files_below(&rig.root, &rig.root);
        all.into_iter().filter(|f| !f.starts_with("addons/") && !f.starts_with('.')).map(|f| (f.clone(), std::fs::read(rig.root.join(&f)).unwrap())).collect()
    };
    let before = outside(&rig);
    assert_eq!(before.keys().map(String::as_str).collect::<Vec<_>>(), ["Notes/Daily.md", "People/Max Mustermann.md"]);
    rig.sync();
    rig.server(|z| z.users.get_mut(&5).unwrap()["updated_at"] = json!("2099-01-01T00:00:00.000Z"));
    rig.server(|z| z.users.get_mut(&5).unwrap()["phone"] = json!("1"));
    rig.sync();
    assert_eq!(outside(&rig), before, "no run wrote, moved or touched a note outside the addons folder, and the own address book least of all");
    let written = crate::addon_zammad::kit::files_below(&rig.root, &rig.root.join("addons"));
    assert!(written.len() >= 5 && written.iter().all(|f| f.starts_with("addons/Zammad-Tickets/") || f.starts_with("addons/Zammad-Kontakte/")), "{written:?}");
    assert!(rig.contacts().values().all(|t| !t.contains("own-contact")), "the writer of the contacts names no key of the matching");
}

/// A book of the vault of kind `zammad`.
fn zammad_book(name: &str, folder: &str) -> crate::vault_state::AddressBook {
    crate::vault_state::AddressBook { name: name.into(), folder: folder.into(), kind: crate::vault_state::BookKind::Zammad, ..Default::default() }
}

// spec: ZAM-060, EXT-114, ADDON-006
#[test]
fn zam_060_the_contacts_are_written_in_the_book_folder_of_the_vault_and_the_add_on_adds_no_book_itself() {
    let Some(mut rig) = Rig::new("book") else { return };
    rig.server(|z| {
        seed(z, 2);
        full_users(z);
    });
    // the person's own book comes first and the book of the contacts has been renamed and moved: its folder is the folder of the family
    let books = vec![crate::vault_state::AddressBook { name: "Mine".into(), folder: "Leute".into(), kind: crate::vault_state::BookKind::Own, ..Default::default() }, zammad_book("Support", "Support/Kontakte/")];
    rig.set_books(books.clone());
    assert_eq!(rig.sync().outcome, Ran::Done);
    let contacts = rig.contacts_below("Support/Kontakte");
    assert_eq!(contacts.keys().map(String::as_str).collect::<Vec<_>>(), ["addons/Support/Kontakte/2026/09/Julia Agent.md", "addons/Support/Kontakte/2026/10/Max Mustermann.md"]);
    assert!(!rig.root.join("addons").join(CONTACTS).exists() && !rig.root.join("Leute").exists(), "nothing at the default folder and nothing in the own book");
    assert!(rig.note(1).contains("\ncustomer: \"[[addons/Support/Kontakte/2026/10/Max Mustermann|Max Mustermann]]\"\n"), "the link names the folder of the book: {}", rig.note(1));
    assert_eq!(rig.settings.address_books, books, "the add-on adds no book: that is the host's, once, after the first note of the family");
    // a folder that fails the check on use stops the contacts only; the tickets are written (ADDON-006)
    let Some(mut bad) = Rig::new("book-bad") else { return };
    bad.server(|z| seed(z, 2));
    bad.set_books(vec![zammad_book("Support", "../outside")]);
    bad.sync();
    assert_eq!(tickets_of(&bad.written).len(), 2, "the tickets are written: {:?}", bad.written);
    assert!(contacts_of(&bad.written).is_empty() && bad.written.iter().any(|o| matches!(o, Outcome::Refused { why, .. } if why.starts_with("Address book folder"))), "the contacts are refused naming the setting: {:?}", bad.written);
    assert!(!bad.root.join("outside").exists() && !bad.root.parent().unwrap().join("outside").exists(), "nothing is written there");
    assert!(bad.contacts().is_empty());
}

// spec: EXT-108, ZAM-060, ZAM-061, EXT-111, EXT-113
#[test]
fn ext_108_a_vault_with_the_contacts_of_the_built_in_zammad_gets_no_second_book_and_no_rewritten_contact() {
    let Some(mut rig) = Rig::new("moved") else { return };
    let mut golden = Reference::new("moved");
    rig.server(|z| {
        seed(z, 3);
        full_users(z);
    });
    // the vault of today: the notes of the built-in Zammad (the tickets with their links and the contacts), and its book in the settings
    golden.run();
    golden.copy_to(&rig.root, &rig.base);
    let book = zammad_book("Zammad contacts", CONTACTS);
    rig.set_books(vec![book.clone()]);
    let (tickets, contacts) = (rig.all_notes(), rig.contacts());
    assert_eq!(contacts.len(), 2);
    // the first run of the add-on finds every note by its identity keys and rewrites none: no second note. A note of the built-in Zammad has no check line (OWN-003): it is
    // made once, nothing else of the note changes (OWN-017: the text is what the source gives, so the parts are adopted, no copy), which is the one change a note may report
    let done = rig.sync();
    assert_eq!(done.outcome, Ran::Done);
    assert!(!rig.written.is_empty() && rig.written.iter().all(|o| matches!(o, Outcome::Layout { change: Change::Unchanged | Change::Changed, conflicts: 0, .. })), "{:?}", rig.written);
    let after = rig.all_notes();
    assert_eq!(after.keys().collect::<Vec<_>>(), tickets.keys().collect::<Vec<_>>(), "the same places, no second note");
    for (path, text) in &after {
        assert_eq!(&crate::own::line::without_line(text), &tickets[path], "{path}: the bytes of the note of today, and the line");
    }
    assert_eq!(rig.settings.address_books, vec![book.clone()], "no second book");
    // the second run changes nothing: not a byte, not a report
    let (notes, books) = (rig.all_notes(), rig.settings.address_books.clone());
    rig.sync();
    assert!(rig.written.iter().all(|o| matches!(o, Outcome::Layout { change: Change::Unchanged, .. })), "{:?}", rig.written);
    assert_eq!((rig.all_notes(), rig.settings.address_books.clone()), (notes, books), "the second run changes nothing");
    let _ = contacts;
}
