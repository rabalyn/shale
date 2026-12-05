//! The tests of the sync against the pretend server and a temporary vault (ZAM-013 to ZAM-040, ZAM-045, ZAM-050).

use super::*;
use crate::secret::Secret;
use crate::vault_state::VaultSettings;
use crate::zammad::client::encode;
use crate::zammad::fake_server::{FakeZammad, TOKEN};
use crate::zammad::query::Query;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The links to the contact notes of the pretend server's two users (made in the month of their `created_at`).
const JULIA: &str = "[[addons/Zammad-Kontakte/2026/10/Julia Agent|Julia Agent]]";
const MAX: &str = "[[addons/Zammad-Kontakte/2026/10/Max Mustermann|Max Mustermann]]";

struct Rig {
    fake: FakeZammad,
    client: Client,
    base: test_dir::TestDir,
    account: ZammadAccount,
    /// the vault's settings (the addons folder is the default one)
    settings: VaultSettings,
    /// counts the changes made with `touch`, so that each gives the ticket a time of its own
    ticks: std::cell::Cell<u32>,
}

impl Rig {
    /// A pretend Zammad with `n` tickets (1 to n, every third tagged `vpn`, each with one customer article) and an account with one query for all.
    fn new(n: u64) -> Rig {
        let fake = FakeZammad::start();
        {
            let mut g = fake.state.lock().unwrap();
            for id in 1..=n {
                g.add_ticket(id, &format!("Ticket {id} about printers"), if id % 2 == 0 { "closed" } else { "open" }, "2026-11-28T08:00:00.000Z", if id % 3 == 0 { &["vpn"] } else { &[] });
                g.tickets[id as usize - 1]["owner_id"] = json!(7);
                g.tickets[id as usize - 1]["customer_id"] = json!(5);
                g.tickets[id as usize - 1]["created_at"] = json!("2026-11-01T10:00:00.000Z");
                g.add_article(
                    id,
                    json!({"id": id * 100, "ticket_id": id, "type": "email", "sender": "Customer", "internal": false, "from": "Max Mustermann <max@kunde.example>", "to": "support@example.com",
                    "subject": format!("Ticket {id}"), "content_type": "text/plain", "body": format!("Hello from ticket {id}"), "created_at": "2026-11-01T10:00:00.000Z", "created_by": "max", "attachments": []}),
                );
            }
            g.users.insert(7, json!({"id": 7, "firstname": "Julia", "lastname": "Agent", "login": "julia", "created_at": "2026-10-05T09:00:00.000Z"}));
            g.users.insert(5, json!({"id": 5, "firstname": "Max", "lastname": "Mustermann", "login": "max@kunde.example", "email": "max@kunde.example", "created_at": "2026-10-05T09:00:00.000Z"}));
        }
        let client = Client::new(&fake.address(), Secret::new(TOKEN)).unwrap().with_pause(|_| {});
        let account = ZammadAccount { name: "Work".into(), url: fake.address(), queries: vec![Query { name: "all".into(), text: "*".into(), paused: false }], ..ZammadAccount::default() };
        let base = test_dir::TestDir::new("zammad-sync");
        std::fs::create_dir_all(base.path().join("vault")).unwrap();
        Rig { fake, client, base, account, settings: VaultSettings::default(), ticks: std::cell::Cell::new(0) }
    }

    fn root(&self) -> PathBuf {
        self.base.path().join("vault")
    }

    fn state(&self) -> PathBuf {
        self.base.path().join("state.json")
    }

    fn run_with(&self, confirmed: bool, cancel: &Cancel, progress: impl FnMut(usize, usize)) -> RunResult {
        let root = self.root();
        let state = self.state();
        run(&Run { account: &self.account, client: &self.client, root: &root, settings: &self.settings, state_path: &state, confirmed, cancel, horizon: None }, progress)
    }

    fn run(&self) -> RunResult {
        self.run_with(true, &Cancel::default(), |_, _| {})
    }

    /// The text of the note of a ticket.
    fn note(&self, id: u64) -> String {
        let p = index(&self.root().join("addons/Zammad-Tickets"), "Work").remove(&id).unwrap_or_else(|| panic!("no note for ticket {id}"));
        std::fs::read_to_string(p).unwrap()
    }

    /// Every file below the folder of the notes (the notes in their month folders, and the files of the tickets).
    fn files(&self) -> Vec<PathBuf> {
        fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                if e.path().is_dir() {
                    walk(&e.path(), out);
                } else {
                    out.push(e.path());
                }
            }
        }
        let mut v = Vec::new();
        walk(&self.root().join("addons/Zammad-Tickets"), &mut v);
        v.sort();
        v
    }

    fn touch(&self, id: u64, f: impl FnOnce(&mut serde_json::Value)) {
        let mut g = self.fake.state.lock().unwrap();
        let t = g.tickets.iter_mut().find(|t| t["id"] == id).unwrap();
        f(t);
        t["updated_at"] = json!(format!("2026-11-28T09:{:02}:00.000Z", self.ticks.replace(self.ticks.get() + 1)));
    }

    fn requests_since(&self, from: usize) -> Vec<String> {
        self.fake.requests().into_iter().skip(from).collect()
    }
}

// spec: ZAM-013
#[test]
fn zam_013_an_account_without_a_runnable_query_syncs_nothing_and_says_so() {
    let mut rig = Rig::new(2);
    rig.account.queries = vec![Query { name: "off".into(), text: "*".into(), paused: true }];
    let r = rig.run();
    assert_eq!(r.stopped.as_deref(), Some(query::NO_QUERIES));
    assert!(rig.files().is_empty() && rig.fake.requests().is_empty(), "nothing was asked for");
    assert!(r.failed_run() && !r.clean);
}

// spec: ZAM-031, ZAM-050, ZAM-045
#[test]
fn zam_031_the_seed_writes_one_note_per_ticket_named_number_and_title_and_makes_the_folder() {
    let rig = Rig::new(7);
    assert!(!rig.root().join("addons/Zammad-Tickets").exists());
    let mut steps = Vec::new();
    let r = rig.run_with(true, &Cancel::default(), |d, t| steps.push((d, t)));
    assert_eq!((r.new, r.changed, r.unchanged, r.failed), (7, 0, 0, 0), "{r:?}");
    assert!(r.clean && r.stopped.is_none() && r.errors.is_empty());
    assert_eq!(rig.files().len(), 7, "one note each and no other file");
    assert_eq!(rig.files()[0].file_name().unwrap(), "10001 Ticket 1 about printers.md");
    assert!(rig.files()[0].ends_with("addons/Zammad-Tickets/2026/11/10001 Ticket 1 about printers.md"), "the creation month of the ticket, not the day of the sync (ZAM-050): {:?}", rig.files()[0]);
    assert_eq!((steps.first(), steps.last()), (Some(&(0, 7)), Some(&(7, 7))), "progress counts the tickets of the run");
    let n = rig.note(3);
    assert!(n.contains("zammad-id: 3\n") && n.contains(&format!("owner: \"{JULIA}\"\n")) && n.contains(&format!("customer: \"{MAX}\"\n")) && n.contains("tags: [zammad/vpn]\n") && n.contains("zammad-queries: [all]\n"), "{n}");
    assert!(n.contains("\n# Ticket 3 about printers\n\n## 1. Max Mustermann, 2026-11-01 ") && n.contains("Hello from ticket 3\n\n## My notes\n"), "{n}");
    assert!(r.line().starts_with("7 new, 0 changed, 0 unchanged"), "{}", r.line());
    // the state: the query is seeded and its point is the server's start time
    let st = AccountState::load(&rig.state());
    assert_eq!(st.queries["all"], QueryState { seeded: true, last_id: 0, last_ok: crate::zammad::client::parse_http_date("Sat, 28 Nov 2026 17:28:00 GMT").unwrap() });
}

// spec: ZAM-034
#[test]
fn zam_034_a_run_without_a_change_rewrites_nothing_and_does_not_fetch_a_ticket_again() {
    let rig = Rig::new(4);
    rig.run();
    let before: Vec<String> = (1..=4).map(|i| rig.note(i)).collect();
    let mark = rig.fake.requests().len();
    let r = rig.run();
    assert_eq!((r.new, r.changed, r.unchanged), (0, 0, 4), "{r:?}");
    assert_eq!((1..=4).map(|i| rig.note(i)).collect::<Vec<_>>(), before);
    let asked = rig.requests_since(mark);
    assert!(asked.iter().all(|r| r.contains("tickets/search") || r.contains("/users/")), "only the search, and the contacts read once more (ZAM-062): {asked:?}");
}

// spec: ZAM-032
#[test]
fn zam_032_an_incremental_run_asks_the_range_query_from_the_last_start_minus_the_margin() {
    let rig = Rig::new(3);
    rig.run();
    let mark = rig.fake.requests().len();
    rig.fake.state.lock().unwrap().date = "Sun, 29 Nov 2026 08:00:00 GMT".into();
    rig.run();
    let want = query::since("*", crate::zammad::client::parse_http_date("Sat, 28 Nov 2026 17:28:00 GMT").unwrap() - 86_400);
    let asked = rig.requests_since(mark);
    assert!(asked[0].contains(&encode(&want)), "{asked:?} for {want}");
    assert!(want.ends_with("updated_at:[2026-11-27T17:28:00Z TO *]"), "{want}");
    // the next run is from the start of this one: the server's clock of that answer
    let st = AccountState::load(&rig.state());
    assert_eq!(st.queries["all"].last_ok, crate::zammad::client::parse_http_date("Sun, 29 Nov 2026 08:00:00 GMT").unwrap());
}

// spec: ZAM-037, ZAM-040
#[test]
fn zam_037_an_incremental_run_rewrites_only_the_changed_note_and_a_state_title_tag_and_owner_change_reaches_it() {
    let rig = Rig::new(4);
    rig.run();
    let others: Vec<String> = [1, 3, 4].iter().map(|i| rig.note(*i)).collect();
    let name_before = index(&rig.root().join("addons/Zammad-Tickets"), "Work")[&2].clone();
    rig.touch(2, |t| {
        t["state"] = json!("open");
        t["title"] = json!("Ticket 2 about printers, now urgent");
        t["owner_id"] = json!(5);
    });
    rig.fake.state.lock().unwrap().tags.insert(2, vec!["urgent".into(), "vpn".into()]);
    let mark = rig.fake.requests().len();
    let r = rig.run();
    assert_eq!((r.new, r.changed, r.unchanged), (0, 1, 3), "{r:?}");
    let n = rig.note(2);
    assert!(n.contains("state: open\n") && n.contains("title: \"Ticket 2 about printers, now urgent\"\n") && n.contains(&format!("owner: \"{MAX}\"\n")) && n.contains("tags: [zammad/urgent, zammad/vpn]\n"), "{n}");
    assert!(n.contains("\n# Ticket 2 about printers, now urgent\n"), "{n}");
    assert_eq!([1, 3, 4].iter().map(|i| rig.note(*i)).collect::<Vec<_>>(), others, "the other notes are the same bytes");
    assert_eq!(index(&rig.root().join("addons/Zammad-Tickets"), "Work")[&2], name_before, "the title part of the file name is frozen (ZAM-050)");
    let asked = rig.requests_since(mark);
    assert!(asked.iter().filter(|r| r.contains("ticket_articles")).count() == 1 && asked.iter().all(|r| !r.contains("ticket_articles/by_ticket/1")), "only the changed ticket was fetched: {asked:?}");
}

// spec: ZAM-037
#[test]
fn zam_037_a_new_article_is_appended_and_the_older_ones_stay_byte_identical() {
    let rig = Rig::new(2);
    rig.run();
    let before = rig.note(1);
    rig.fake.state.lock().unwrap().add_article(
        1,
        json!({"id": 150, "ticket_id": 1, "type": "note", "sender": "Agent", "internal": true, "from": "Julia Agent via Support <support@example.com>",
        "content_type": "text/html", "body": "<p>Neu gestartet.</p><blockquote type=\"cite\"><p>Alt</p></blockquote>", "created_at": "2026-11-26T12:00:00.000Z", "created_by": "julia", "attachments": []}),
    );
    rig.touch(1, |t| t["article_count"] = json!(2));
    let r = rig.run();
    assert_eq!((r.changed, r.unchanged), (1, 1), "{r:?}");
    let after = rig.note(1);
    let first_section = before.split("\n\n## My notes").next().unwrap().split("\n\n## 1. ").nth(1).unwrap();
    assert!(after.contains(&format!("## 1. {first_section}")), "the first article is the same bytes");
    assert!(after.contains("## 2. Julia Agent via Support, 2026-11-2") && after.contains(", internal note\n\n```zammad-article\nid: 150\n") && after.contains("Neu gestartet.\n\n> Alt\n\n## My notes\n"), "{after}");
    assert!(after.contains("articles: 2\n"));
}

// spec: ZAM-016
#[test]
fn zam_016_a_ticket_found_by_two_queries_is_one_note_that_names_both() {
    let mut rig = Rig::new(6);
    rig.account.queries = vec![Query { name: "vpn".into(), text: "tags:vpn".into(), paused: false }, Query { name: "all".into(), text: "*".into(), paused: false }];
    let r = rig.run();
    assert_eq!(r.new, 6, "{r:?}");
    assert_eq!(rig.files().len(), 6);
    assert!(rig.note(3).contains("zammad-queries: [vpn, all]\n") && rig.note(1).contains("zammad-queries: [all]\n"));
    assert_eq!(rig.fake.requests().iter().filter(|r| r.contains("ticket_articles/by_ticket/3")).count(), 1, "fetched once");
}

// spec: ZAM-016, ZAM-017
#[test]
fn zam_017_a_query_that_is_paused_adds_nothing_and_a_new_query_seeds_while_the_old_one_runs_incrementally() {
    let mut rig = Rig::new(6);
    rig.account.queries = vec![Query { name: "vpn".into(), text: "tags:vpn".into(), paused: false }];
    assert_eq!(rig.run().new, 2);
    rig.account.queries = vec![Query { name: "vpn".into(), text: "tags:vpn".into(), paused: true }, Query { name: "closed".into(), text: "state.name:closed".into(), paused: false }];
    let r = rig.run();
    assert_eq!((r.new, r.changed), (2, 1), "tickets 2 and 4 are new, 6 is known and gets the name of the query; the vpn notes are not asked for: {r:?}");
    assert_eq!(rig.files().len(), 4);
    assert!(rig.note(6).contains("zammad-queries: [vpn, closed]\n"), "{}", rig.note(6));
    rig.account.queries = vec![Query { name: "vpn".into(), text: "tags:vpn".into(), paused: false }, Query { name: "closed".into(), text: "state.name:closed".into(), paused: false }];
    let r = rig.run();
    assert_eq!((r.new, r.changed, r.unchanged), (0, 0, 4), "both queries run incrementally now and find the four tickets as they were: {r:?}");
}

// spec: ZAM-031
#[test]
fn zam_031_a_seed_over_the_limit_asks_first_and_runs_when_the_person_says_yes() {
    let mut rig = Rig::new(8);
    rig.account.ask_above = 5;
    let r = rig.run_with(false, &Cancel::default(), |_, _| {});
    assert_eq!(r.ask, Some(8));
    assert!(rig.files().is_empty() && !r.clean && !r.failed_run(), "nothing was written and it is no failure");
    assert!(rig.fake.requests().iter().all(|q| q.contains("only_total_count")), "only the count was asked for");
    let r = rig.run_with(true, &Cancel::default(), |_, _| {});
    assert_eq!((r.ask, r.new), (None, 8));
    // a limit of 0 never asks, and a seed that is done is never asked about again
    rig.account.ask_above = 0;
    assert_eq!(rig.run_with(false, &Cancel::default(), |_, _| {}).ask, None);
    rig.account.ask_above = 5;
    assert_eq!(rig.run_with(false, &Cancel::default(), |_, _| {}).ask, None, "the seed is done");
}

// spec: ZAM-030, ZAM-031
#[test]
fn zam_031_a_seed_that_is_cancelled_keeps_a_cursor_and_the_next_run_goes_on_after_it() {
    let rig = Rig::new(10);
    let cancel = Cancel::default();
    let seen = AtomicUsize::new(0);
    let r = rig.run_with(true, &cancel, |done, _| {
        seen.store(done, Ordering::SeqCst);
        if done == 4 {
            cancel.cancel();
        }
    });
    assert!(r.cancelled && !r.clean && r.stopped.is_none(), "{r:?}");
    assert_eq!(r.new, 4, "every note that was written is complete");
    let st = AccountState::load(&rig.state());
    assert_eq!(st.queries["all"], QueryState { seeded: false, last_id: 4, last_ok: 0 });
    let mark = rig.fake.requests().len();
    let r = rig.run();
    assert_eq!((r.new, r.unchanged), (6, 0), "the rest, not the first four again: {r:?}");
    assert!(rig.requests_since(mark).iter().all(|q| !q.contains("by_ticket/1 ") && !q.contains("by_ticket/4")), "{:?}", rig.requests_since(mark));
    assert_eq!(rig.files().len(), 10);
    assert!(AccountState::load(&rig.state()).queries["all"].seeded);
}

// spec: ZAM-030
#[test]
fn zam_030_a_run_that_is_stopped_before_its_first_ticket_writes_nothing() {
    let rig = Rig::new(3);
    let cancel = Cancel::default();
    cancel.cancel();
    let r = rig.run_with(true, &cancel, |_, _| {});
    assert!(r.cancelled && rig.files().is_empty());
    assert!(!AccountState::load(&rig.state()).queries.get("all").is_some_and(|q| q.seeded), "a stopped seed is not recorded as done");
}

// spec: ZAM-032, ZAM-006
#[test]
fn zam_032_a_run_that_fails_records_no_sync_point_and_a_throttling_server_is_no_partial_run() {
    let rig = Rig::new(3);
    rig.fake.state.lock().unwrap().throttle = 1000;
    let r = rig.run();
    assert!(!r.clean && r.failed == 1 && r.new == 0 && r.failed_run(), "{r:?}");
    assert!(r.errors[0].contains("429") || r.errors[0].contains("Too many"), "{:?}", r.errors);
    assert!(!AccountState::load(&rig.state()).queries.contains_key("all"), "no point recorded");
    rig.fake.state.lock().unwrap().throttle = 0;
    assert_eq!(rig.run().new, 3, "the next run is the seed again");
    // an incremental run that fails keeps its last point
    let before = AccountState::load(&rig.state());
    rig.fake.state.lock().unwrap().fail_503 = 1000;
    let r = rig.run();
    assert!(!r.clean && r.failed == 1);
    assert_eq!(AccountState::load(&rig.state()), before);
}

// spec: ZAM-032
#[test]
fn zam_032_a_ticket_that_fails_freezes_the_points_of_its_queries_and_the_others_are_written() {
    let rig = Rig::new(4);
    // a ticket whose articles come back as something that is no list
    rig.fake.state.lock().unwrap().articles.insert(2, vec![json!({"body": "an article without an id"})]);
    let r = rig.run();
    assert_eq!((r.new, r.failed), (3, 1), "{r:?}");
    assert!(!r.clean && r.errors[0].starts_with("Ticket 10002:"), "{:?}", r.errors);
    let st = AccountState::load(&rig.state());
    assert_eq!(st.queries["all"], QueryState { seeded: false, last_id: 1, last_ok: 0 }, "the cursor stops before the ticket that failed");
    rig.fake.state.lock().unwrap().articles.remove(&2);
    let r = rig.run();
    assert_eq!((r.new, r.unchanged, r.clean), (1, 2, true), "after the failed one: 2 is new, 3 and 4 are as the notes have them: {r:?}");
}

// spec: ZAM-008
#[test]
fn zam_008_a_token_that_lacks_a_right_is_named_and_the_note_is_written_without_what_it_could_not_read() {
    let rig = Rig::new(2);
    {
        let mut g = rig.fake.state.lock().unwrap();
        g.forbid_tags = true;
        g.forbid_users = true;
        g.forbid_attachments = true;
        g.articles.get_mut(&1).unwrap()[0]["attachments"] = json!([{"id": 9, "filename": "a.log", "size": 3}]);
    }
    let r = rig.run();
    assert_eq!((r.new, r.failed), (2, 0), "{r:?}");
    let mut lacked = r.lacked.clone();
    lacked.sort();
    assert_eq!(lacked, ["attachments", "tags", "users"]);
    assert!(r.line().ends_with("The token could not read: tags, users, attachments") || r.line().contains("The token could not read:"), "{}", r.line());
    let n = rig.note(1);
    assert!(!n.contains("tags:") && !n.contains("owner:") && n.contains("Hello from ticket 1"), "{n}");
    assert!(r.clean, "a missing right is no failed run");
}

// spec: ZAM-053
#[test]
fn zam_053_attachments_are_saved_linked_and_a_big_one_is_a_link_back_and_a_second_run_downloads_nothing() {
    let mut rig = Rig::new(1);
    rig.account.max_file_mb = 1;
    {
        let mut g = rig.fake.state.lock().unwrap();
        g.articles.get_mut(&1).unwrap()[0]["attachments"] = json!([
            {"id": 1, "filename": "vpn client.log", "size": 9, "preferences": {"Mime-Type": "text/plain"}},
            {"id": 2, "filename": "shot.png", "size": 4, "preferences": {"Mime-Type": "image/png", "Content-ID": "<x>"}},
            {"id": 3, "filename": "big.csv", "size": 2_000_000}]);
        g.attachments.insert((1, 100, 1), b"log bytes".to_vec());
        g.attachments.insert((1, 100, 2), b"\x89PNG".to_vec());
    }
    let r = rig.run();
    assert_eq!((r.files, r.too_big, r.logos), (2, 1, 0), "{r:?}");
    let n = rig.note(1);
    assert!(n.contains("attachments: [vpn client.log, shot.png, big.csv]\n"), "{n}");
    assert!(n.contains("- [[addons/Zammad-Tickets/data/2026/11/10001 Ticket 1 about printers files/100-1-vpn client.log]]\n- ![[addons/Zammad-Tickets/data/2026/11/10001 Ticket 1 about printers files/100-2-shot.png]]\n- Not downloaded: big.csv, 2.0 MB, [open in Zammad]("), "{n}");
    assert_eq!(std::fs::read(rig.root().join("addons/Zammad-Tickets/data/2026/11/10001 Ticket 1 about printers files/100-1-vpn client.log")).unwrap(), b"log bytes");
    assert!(!rig.root().join("addons/Zammad-Tickets/data/2026/11/10001 Ticket 1 about printers files/100-3-big.csv").exists());
    // the ticket changes: the article is the same, its files are not looked at again
    rig.touch(1, |t| t["state"] = json!("closed"));
    let mark = rig.fake.requests().len();
    let r = rig.run();
    assert_eq!((r.changed, r.files), (1, 0), "{r:?}");
    assert!(rig.requests_since(mark).iter().all(|q| !q.contains("ticket_attachment")), "{:?}", rig.requests_since(mark));
    assert!(rig.note(1).contains("state: closed\n") && rig.note(1).contains("- [[addons/Zammad-Tickets/data/2026/11/10001 Ticket 1 about printers files/100-1-vpn client.log]]"));
}

// spec: ZAM-038, ZAM-039
#[test]
fn zam_039_a_note_the_person_edited_in_a_part_the_sync_owns_is_written_anew_and_their_version_is_kept() {
    let rig = Rig::new(2);
    rig.run();
    let path = index(&rig.root().join("addons/Zammad-Tickets"), "Work")[&1].clone();
    // the person writes under My notes and adds a key: not an edit of an owned part
    let mut text = std::fs::read_to_string(&path).unwrap();
    text = text.replacen("zammad-hash", "rating: 5\nzammad-hash", 1) + "Meine Notiz.\n";
    std::fs::write(&path, &text).unwrap();
    rig.touch(1, |t| t["state"] = json!("closed"));
    let r = rig.run();
    assert_eq!((r.changed, r.conflicts), (1, 0), "{r:?}");
    let now = rig.note(1);
    assert!(now.contains("rating: 5\n") && now.ends_with("## My notes\nMeine Notiz.\n") && now.contains("state: closed\n"));
    assert_eq!(rig.files().len(), 2, "no copy");
    // the person corrects a word in an article: an owned part
    std::fs::write(&path, now.replace("Hello from ticket 1", "Hello, I changed this")).unwrap();
    rig.touch(1, |t| t["state"] = json!("open"));
    let r = rig.run();
    assert_eq!((r.changed, r.conflicts), (1, 1), "{r:?}");
    let files = rig.files();
    assert_eq!(files.len(), 3);
    let copy = files.iter().find(|f| f.file_name().unwrap().to_string_lossy().contains("(my edit ")).expect("a conflict copy");
    assert!(std::fs::read_to_string(copy).unwrap().contains("Hello, I changed this"), "their version is kept");
    let fresh = rig.note(1);
    assert!(fresh.contains("Hello from ticket 1") && !fresh.contains("I changed this") && fresh.contains("state: open\n") && fresh.contains("rating: 5\n"), "{fresh}");
    assert!(fresh.ends_with("## My notes\nMeine Notiz.\n"), "their own text still comes along");
}

// spec: ZAM-045, ZAM-050, ADDON-006, ADDON-013
#[test]
fn zam_045_a_folder_that_leaves_the_addons_folder_is_refused_and_a_name_that_is_taken_gets_a_number() {
    let mut rig = Rig::new(1);
    rig.account.folder = "../outside".into();
    let r = rig.run();
    assert!(r.stopped.as_deref().unwrap().starts_with("Zammad account folder: "), "the refusal names the setting: {r:?}");
    assert!(!rig.base.path().join("outside").exists() && !rig.root().join("addons").exists() && rig.fake.requests().is_empty(), "nothing is written, nothing asked for");
    rig.account.folder = "Tickets/Work".into();
    let dir = rig.root().join("addons/Tickets/Work/2026/11");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("10001 Ticket 1 about printers.md"), "a note of the person's own\n").unwrap();
    let r = rig.run();
    assert_eq!(r.new, 1, "{r:?}");
    assert_eq!(std::fs::read_to_string(dir.join("10001 Ticket 1 about printers.md")).unwrap(), "a note of the person's own\n", "never overwritten");
    assert!(dir.join("10001 Ticket 1 about printers 2.md").exists(), "the number of DATA-013");
}

use crate::test_links::link_dir;

// spec: ZAM-045, ADDON-001, ADDON-002, ADDON-006
#[test]
fn zam_045_the_account_folder_is_below_the_addons_folder_of_the_vault_and_is_checked_on_every_run() {
    let mut rig = Rig::new(1);
    rig.settings.addons_folder = "Extras/Auto".into();
    assert_eq!(rig.run().new, 1);
    assert!(rig.root().join("Extras/Auto/Zammad-Tickets/2026/11/10001 Ticket 1 about printers.md").is_file());
    assert!(!rig.root().join("addons").exists() && !rig.root().join("Zammad-Tickets").exists(), "no folder of the default name or at the root");
    // an addons folder that is no folder stops the run and says which setting
    rig.settings.addons_folder = "../out".into();
    let r = rig.run();
    assert!(r.stopped.as_deref().unwrap().starts_with("Addons folder: "), "{r:?}");
    // a link in the way that leads out of the addons folder: refused on use, nothing is written through it
    rig.settings.addons_folder = "addons".into();
    let outside = rig.base.path().join("elsewhere");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::create_dir_all(rig.root().join("addons")).unwrap();
    if link_dir(&outside, &rig.root().join("addons/Zammad-Tickets")) {
        let r = rig.run();
        assert!(r.stopped.as_deref().unwrap().starts_with("Zammad account folder: "), "{r:?}");
        assert!(std::fs::read_dir(&outside).unwrap().next().is_none(), "nothing was written outside");
    }
}

// spec: ZAM-050
#[test]
fn zam_050_a_note_that_the_person_renamed_or_moved_within_the_folder_is_still_the_note_of_its_ticket() {
    let rig = Rig::new(2);
    rig.run();
    let dir = rig.root().join("addons/Zammad-Tickets");
    let old = index(&dir, "Work")[&2].clone();
    assert_eq!(old.parent().unwrap(), dir.join("2026/11"), "the note is in the month of the ticket's creation (ZAM-050)");
    std::fs::rename(&old, dir.join("My own name for it.md")).unwrap();
    rig.touch(2, |t| t["state"] = json!("open"));
    let r = rig.run();
    assert_eq!((r.new, r.changed), (0, 1), "{r:?}");
    assert!(!old.exists() && std::fs::read_to_string(dir.join("My own name for it.md")).unwrap().contains("state: open\n"));
    // a note of another account or no ticket note at all is not looked at
    std::fs::write(dir.join("other.md"), "---\ntype: zammad-ticket\nzammad-account: Home\nzammad-id: 1\n---\n").unwrap();
    std::fs::write(dir.join("plain.md"), "# plain\n").unwrap();
    assert_eq!(index(&dir, "Work").len(), 2);
    assert_eq!(index(&dir, "Home").len(), 1);
}

// spec: ZAM-042, ZAM-035
#[test]
fn a_ticket_that_is_gone_when_its_articles_are_asked_for_is_counted_and_its_note_is_left_alone() {
    let rig = Rig::new(2);
    rig.run();
    let before = rig.note(1);
    rig.touch(1, |t| t["state"] = json!("closed"));
    rig.fake.state.lock().unwrap().articles_gone.insert(1);
    let r = rig.run();
    assert_eq!((r.vanished, r.changed, r.failed), (1, 0, 0), "{r:?}");
    assert_eq!(rig.note(1), before, "nothing is marked in this phase and nothing is deleted");
    assert!(r.line().contains("1 gone"));
}

// spec: ZAM-043
#[test]
fn a_merged_ticket_is_written_as_it_is_with_its_state() {
    let rig = Rig::new(2);
    rig.touch(2, |t| t["state"] = json!("merged"));
    rig.fake.state.lock().unwrap().links.insert(2, vec![("parent".into(), 1)]);
    rig.run();
    assert!(rig.note(2).contains("state: merged\n"));
}

// spec: ZAM-002
#[test]
fn a_refused_token_stops_the_run_with_the_words_of_the_check_and_writes_nothing() {
    let mut rig = Rig::new(2);
    rig.client = Client::new(&rig.fake.address(), Secret::new("wrong")).unwrap().with_pause(|_| {});
    let r = rig.run();
    assert!(r.stopped.as_deref().unwrap().contains("refused the token"), "{r:?}");
    assert!(rig.files().is_empty() && !r.clean);
    // a server that cannot be reached stops it too
    rig.client = Client::new(&format!("http://127.0.0.1:{}", crate::http_curl::tests::closed_port().port), Secret::new(TOKEN)).unwrap().with_pause(|_| {});
    assert!(rig.run().stopped.as_deref().unwrap().contains("cannot be reached"));
}

// spec: ZAM-009
#[test]
fn zam_009_what_a_run_reports_names_no_title_no_person_and_no_token() {
    let rig = Rig::new(3);
    {
        let mut g = rig.fake.state.lock().unwrap();
        g.tickets[1]["title"] = json!("Geheimer Kundentitel");
        g.articles.insert(2, vec![json!({"body": "an article without an id, from Max Mustermann"})]);
    }
    let r = rig.run();
    assert_eq!((r.new, r.failed), (2, 1), "{r:?}");
    let shown = format!("{r:?} {}", r.line());
    for secret in ["Geheimer Kundentitel", "Max Mustermann", "Julia Agent", "max@kunde.example", TOKEN] {
        assert!(!shown.contains(secret), "{secret} is in what a run reports: {shown}");
    }
    assert!(r.errors[0].starts_with("Ticket 10002:"), "the number says which: {:?}", r.errors);
    // and the client never shows its token (ZAM-003)
    assert!(!format!("{:?}", rig.client).contains(TOKEN));
}

// spec: ZAM-050, ZAM-053
#[test]
fn zam_050_a_note_and_its_files_are_in_the_month_the_ticket_was_created_and_stay_there() {
    let rig = Rig::new(2);
    {
        let mut g = rig.fake.state.lock().unwrap();
        g.tickets[1]["created_at"] = json!("2025-03-15T12:00:00.000Z");
        g.articles.get_mut(&2).unwrap()[0]["attachments"] = json!([{"id": 1, "filename": "a.log", "size": 3, "preferences": {"Mime-Type": "text/plain"}}]);
        g.attachments.insert((2, 200, 1), b"abc".to_vec());
    }
    let r = rig.run();
    assert_eq!((r.new, r.files), (2, 1), "{r:?}");
    let root = rig.root().join("addons/Zammad-Tickets");
    assert!(root.join("2026/11/10001 Ticket 1 about printers.md").is_file() && root.join("2025/03/10002 Ticket 2 about printers.md").is_file());
    assert!(rig.note(2).contains("- [[addons/Zammad-Tickets/data/2025/03/10002 Ticket 2 about printers files/200-1-a.log]]"), "{}", rig.note(2));
    assert_eq!(std::fs::read(root.join("data/2025/03/10002 Ticket 2 about printers files/200-1-a.log")).unwrap(), b"abc");
    // the notes are found below the folder, the files of `data/` are no notes: a markdown file there is not looked at
    std::fs::write(root.join("data/2025/03/10002 Ticket 2 about printers files/other.md"), "---\ntype: zammad-ticket\nzammad-account: Work\nzammad-id: 9\n---\n").unwrap();
    assert_eq!(index(&root, "Work").len(), 2);
    // a new article and a change of the ticket do not move anything, whatever day the sync runs on
    rig.touch(2, |t| t["state"] = json!("open"));
    let r = rig.run();
    assert_eq!((r.new, r.changed), (0, 1), "{r:?}");
    assert!(root.join("2025/03/10002 Ticket 2 about printers.md").is_file() && !root.join("2026/11/10002 Ticket 2 about printers.md").exists());
    assert_eq!(rig.files().len(), 4, "two notes, the file and the stray one");
}

/// A pretend Zammad whose one ticket has an HTML article with these files: `shot.png` (Content-ID `shot@example`),
/// `plan.png` (inline, no Content-ID), `huge.png` (over the cap), `unused.png` (Content-ID) and `notes.txt`.
fn picture_rig(body: &str) -> Rig {
    let mut rig = Rig::new(1);
    rig.account.max_file_mb = 1;
    {
        let mut g = rig.fake.state.lock().unwrap();
        let a = &mut g.articles.get_mut(&1).unwrap()[0];
        a["content_type"] = json!("text/html");
        a["body"] = json!(body);
        a["attachments"] = json!([
            {"id": 1, "filename": "shot.png", "size": 4, "preferences": {"Mime-Type": "image/png", "Content-ID": "<shot@example>", "Content-Disposition": "inline"}},
            {"id": 2, "filename": "plan.png", "size": 5, "preferences": {"Mime-Type": "image/png", "Content-Disposition": "inline"}},
            {"id": 3, "filename": "huge.png", "size": 2_000_000, "preferences": {"Mime-Type": "image/png", "Content-ID": "<huge@example>"}},
            {"id": 4, "filename": "unused.png", "size": 6, "preferences": {"Mime-Type": "image/png", "Content-ID": "<unused@example>"}},
            {"id": 5, "filename": "notes.txt", "size": 2}]);
        g.attachments.insert((1, 100, 1), b"\x89PNG".to_vec());
        g.attachments.insert((1, 100, 2), b"\x89PNG2".to_vec());
        g.attachments.insert((1, 100, 4), b"\x89PNG3\x00".to_vec());
        g.attachments.insert((1, 100, 5), b"ab".to_vec());
    }
    rig
}

// spec: ZAM-058
#[test]
fn zam_058_a_picture_of_the_mail_stands_between_its_paragraphs_and_is_not_listed_below() {
    let body = r#"<p>Before</p><img src="cid:shot@example" alt="x"><p>Middle</p><img src="https://zammad.example/api/v1/ticket_attachment/1/100/2?view=inline"><p>After</p><img src="cid:huge@example">"#;
    let rig = picture_rig(body);
    let r = rig.run();
    assert_eq!((r.files, r.too_big, r.logos), (4, 1, 0), "{r:?}");
    let n = rig.note(1);
    let dir = "addons/Zammad-Tickets/data/2026/11/10001 Ticket 1 about printers files";
    let text = format!("Before\n\n![[{dir}/100-1-shot.png]]\n\nMiddle\n\n![[{dir}/100-2-plan.png]]\n\nAfter\n\nNot downloaded: huge.png, 2.0 MB, [open in Zammad](");
    assert!(n.contains(&text), "{n}");
    // the picture without an <img> and the other file are listed below, the ones in the text are not
    assert!(n.contains(&format!("\n\n- ![[{dir}/100-4-unused.png]]\n- [[{dir}/100-5-notes.txt]]\n")), "{n}");
    assert_eq!(n.matches("100-1-shot.png").count(), 1, "{n}");
    assert_eq!(n.matches("Not downloaded: huge.png").count(), 1, "the link back to Zammad stands once, in the text: {n}");
    // a change of the ticket keeps the note and downloads nothing
    rig.touch(1, |t| t["state"] = json!("closed"));
    let mark = rig.fake.requests().len();
    let r = rig.run();
    assert_eq!((r.changed, r.files), (1, 0), "{r:?}");
    assert!(rig.requests_since(mark).iter().all(|q| !q.contains("ticket_attachment")), "{:?}", rig.requests_since(mark));
    let after = rig.note(1);
    assert!(after.contains(&text) && after.contains("state: closed\n"), "{after}");
}

// spec: ZAM-058, ZAM-054
#[test]
fn zam_058_a_repeated_logo_is_left_out_with_its_img_and_a_picture_that_could_not_be_read_leaves_nothing() {
    let rig = picture_rig(r#"<p>Hello</p><img src="cid:shot@example"><img src="cid:unused@example"><img src="/api/v1/ticket_attachment/1/100/2"><p>Bye</p>"#);
    {
        // the same small picture twice: the second one is a repeated logo; the third one cannot be read
        let mut g = rig.fake.state.lock().unwrap();
        g.attachments.insert((1, 100, 4), b"\x89PNG".to_vec());
        g.attachments.remove(&(1, 100, 2));
    }
    let r = rig.run();
    assert_eq!((r.logos, r.files), (1, 2), "{r:?}");
    assert!(r.lacked.iter().any(|l| l == "attachments"), "{r:?}");
    let n = rig.note(1);
    assert!(n.contains("Hello\n\n![[addons/Zammad-Tickets/data/2026/11/10001 Ticket 1 about printers files/100-1-shot.png]]\n\nBye\n"), "{n}");
    assert!(!n.contains("100-4-unused.png") && !n.contains("100-2-plan.png"), "{n}");
}

// spec: ZAM-036, ZAM-122
#[test]
fn zam_036_no_code_of_the_sync_deletes_trashes_or_moves_a_note_a_folder_or_a_file() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("zammad");
    let mut scanned = 0;
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        // the tests, the pretend server and the real-server tests may clean up after themselves; the retention is the one code that
        // trashes or moves a file (ZAM-122), together with `addons/shared.rs`, which the next scan keeps to that one caller
        if !name.ends_with(".rs") || name.ends_with("_tests.rs") || name == "fake_server.rs" || name == "retention.rs" {
            continue;
        }
        let text = std::fs::read_to_string(e.path()).unwrap();
        let code = text.split("#[cfg(test)]").next().unwrap();
        for bad in ["remove_file", "remove_dir", "fs::rename", "rename_noreplace", "rename_replace", "trash", ".delete(", "fs::copy"] {
            assert!(!code.contains(bad), "{name} calls {bad}");
        }
        scanned += 1;
    }
    assert!(scanned >= 8, "the scan looked at the module's files: {scanned}");
}

// spec: ZAM-048, ZAM-049
#[test]
fn zam_049_a_ticket_older_than_the_horizon_or_retired_is_not_fetched_and_an_anonymized_note_is_left_alone() {
    let rig = Rig::new(3);
    let (root, state, cancel) = (rig.root(), rig.state(), Cancel::default());
    let go = |horizon: Option<i64>| {
        (std::fs::remove_file(&state).ok(), run(&Run { account: &rig.account, client: &rig.client, root: &root, settings: &VaultSettings::default(), state_path: &state, confirmed: true, cancel: &cancel, horizon }, |_, _| {})).1
    };
    // every ticket was updated 2026-11-28: a horizon after that skips them all
    let after = crate::zammad::client::parse_iso_utc("2026-11-29T00:00:00.000Z");
    let r = go(after);
    assert_eq!((r.new, r.skipped), (0, 3));
    assert!(r.line().contains("3 skipped"));
    // a horizon before that fetches them
    let r = go(crate::zammad::client::parse_iso_utc("2026-11-01T00:00:00.000Z"));
    assert_eq!((r.new, r.skipped), (3, 0));
    // a retired id is skipped
    let mut retired = crate::zammad::retention::Retired::default();
    retired.ids.insert(2);
    retired.save(&crate::zammad::retention::retired_path(&state)).unwrap();
    let r = go(None);
    assert_eq!((r.unchanged, r.skipped), (2, 1));
    // an anonymized note is never rewritten, even when Zammad has a newer ticket
    let p = index(&root.join("addons/Zammad-Tickets"), "Work").remove(&1).unwrap();
    let text = std::fs::read_to_string(&p).unwrap().replacen("zammad-queries:", "zammad-anonymized: 2026-12-01\nzammad-queries:", 1);
    std::fs::write(&p, &text).unwrap();
    rig.fake.state.lock().unwrap().tickets[0]["updated_at"] = json!("2026-11-29T09:00:00.000Z");
    let r = go(None);
    assert!(r.skipped >= 2 && r.changed == 0, "{r:?}");
    assert_eq!(std::fs::read_to_string(&p).unwrap(), text);
}

// spec: ZAM-050, ADDON-012
#[test]
fn addon_012_a_note_moved_to_a_subfolder_of_the_source_folder_is_updated_in_place_and_no_second_note_is_made() {
    let rig = Rig::new(2);
    rig.run();
    let dir = rig.root().join("addons/Zammad-Tickets");
    let old = index(&dir, "Work")[&1].clone();
    std::fs::create_dir_all(dir.join("Archive/Printers")).unwrap();
    let moved = dir.join("Archive/Printers/10001 Ticket 1 about printers.md");
    std::fs::rename(&old, &moved).unwrap();
    rig.touch(1, |t| t["state"] = json!("closed"));
    let r = rig.run();
    assert_eq!((r.new, r.changed), (0, 1), "{r:?}");
    assert!(std::fs::read_to_string(&moved).unwrap().contains("state: closed\n"), "updated where the person put it");
    assert!(!old.exists(), "never moved back, no second note");
    assert_eq!(index(&dir, "Work").len(), 2);
}

// spec: ZAM-053, ZAM-050
#[test]
fn zam_053_the_files_folder_is_named_like_the_note_and_a_renamed_note_keeps_it_for_a_later_attachment() {
    let rig = Rig::new(1);
    {
        let mut g = rig.fake.state.lock().unwrap();
        g.articles.get_mut(&1).unwrap()[0]["attachments"] = json!([{"id": 1, "filename": "a.log", "size": 1, "preferences": {"Mime-Type": "text/plain"}}]);
        g.attachments.insert((1, 100, 1), b"a".to_vec());
    }
    rig.run();
    let data = rig.root().join("addons/Zammad-Tickets/data/2026/11");
    let names = |d: &Path| -> Vec<String> { std::fs::read_dir(d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect() };
    assert_eq!(names(&data), ["10001 Ticket 1 about printers files"]);
    // the person renames the note; a new article with a file lands in the same files folder
    let dir = rig.root().join("addons/Zammad-Tickets");
    std::fs::rename(index(&dir, "Work")[&1].clone(), dir.join("My name for it.md")).unwrap();
    {
        let mut g = rig.fake.state.lock().unwrap();
        g.add_article(
            1,
            json!({"id": 150, "ticket_id": 1, "type": "note", "sender": "Agent", "internal": true, "from": "Julia", "content_type": "text/plain", "body": "Mit Datei", "created_at": "2026-11-26T12:00:00.000Z",
            "created_by": "julia", "attachments": [{"id": 7, "filename": "b.log", "size": 1, "preferences": {"Mime-Type": "text/plain"}}]}),
        );
        g.attachments.insert((1, 150, 7), b"b".to_vec());
    }
    rig.touch(1, |t| t["article_count"] = json!(2));
    let r = rig.run();
    assert_eq!((r.changed, r.files), (1, 1), "{r:?}");
    assert_eq!(names(&data), ["10001 Ticket 1 about printers files"], "no second files folder");
    let mut files = names(&data.join("10001 Ticket 1 about printers files"));
    files.sort();
    assert_eq!(files, ["100-1-a.log", "150-7-b.log"]);
}

// spec: ZAM-050, ADDON-013
#[test]
fn zam_050_a_title_with_characters_a_file_name_cannot_hold_is_made_portable_and_a_ticket_without_a_title_keeps_its_number() {
    let rig = Rig::new(2);
    {
        let mut g = rig.fake.state.lock().unwrap();
        g.tickets[0]["title"] = json!("Re: a/b? \"quoted\"");
        g.tickets[1]["title"] = json!("  ");
    }
    rig.run();
    let root = rig.root().join("addons/Zammad-Tickets/2026/11");
    let mut names: Vec<String> = std::fs::read_dir(&root).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, ["10001 Re- a-b- -quoted-.md", "10002.md"]);
}

// spec: SEC-047, SEC-056, SEC-079
#[test]
fn sec_056_a_linked_date_folder_below_the_account_folder_gets_neither_the_note_nor_the_attachment() {
    for linked in ["addons/Zammad-Tickets/2026", "addons/Zammad-Tickets/data/2026"] {
        let rig = Rig::new(1);
        {
            let mut g = rig.fake.state.lock().unwrap();
            g.articles.get_mut(&1).unwrap()[0]["attachments"] = json!([{"id": 1, "filename": "x.desktop", "size": 9}]);
            g.attachments.insert((1, 100, 1), b"[Desktop]".to_vec());
        }
        let outside = rig.base.path().join("elsewhere");
        std::fs::create_dir_all(&outside).unwrap();
        let link = rig.root().join(linked);
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        if !link_dir(&outside, &link) {
            continue;
        }
        let r = rig.run();
        assert_eq!(r.new, 0, "{linked}: {r:?}");
        assert!(std::fs::read_dir(&outside).unwrap().next().is_none(), "{linked}: nothing was written outside the vault");
    }
}

/// The link to the note of Lena Support, a third user of some tests below.
const LENA: &str = "[[addons/Zammad-Kontakte/2026/09/Lena Support|Lena Support]]";

impl Rig {
    /// The notes of the contacts book (in their month folders), in name order.
    fn contacts(&self) -> Vec<PathBuf> {
        let mut v = Vec::new();
        notes_below(&self.root().join("addons/Zammad-Kontakte"), true, 0, &mut v);
        v
    }

    /// The text of a contact note by its name below the month folder.
    fn contact(&self, month: &str, name: &str) -> String {
        let path = self.root().join("addons").join("Zammad-Kontakte").join("2026").join(month).join(format!("{name}.md"));
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("no contact note {}: {e}; there are {:?}", path.display(), self.contacts()))
    }
}

// spec: ZAM-061, ZAM-056, ZAM-060
#[test]
fn zam_061_the_people_of_the_tickets_get_one_note_each_and_the_ticket_notes_link_them_and_a_stranger_stays_text() {
    let rig = Rig::new(3);
    {
        let mut g = rig.fake.state.lock().unwrap();
        g.users.insert(9, json!({"id": 9, "firstname": "Lena", "lastname": "Support", "login": "lena", "email": "lena@example.com", "roles": ["Agent"], "created_at": "2026-09-15T12:00:00.000Z"}));
        g.users.get_mut(&5).unwrap()["phone"] = json!("+49 30 12345678");
        g.articles.get_mut(&1).unwrap()[0]["from"] = json!("Fremde Person <f@x.example>");
        g.articles.get_mut(&2).unwrap()[0]["from"] = json!("Lena Support via Support <support@example.com>");
        g.articles.get_mut(&2).unwrap()[0]["created_by_id"] = json!(9);
    }
    let r = rig.run();
    assert_eq!((r.new, r.failed, r.contacts, r.new_book), (3, 0, 3, true), "{r:?}");
    assert!(r.line().contains("3 contacts written"), "{}", r.line());
    assert_eq!(rig.contacts().len(), 3, "one note per user, however many tickets name them");
    assert_eq!(
        rig.contact("10", "Max Mustermann"),
        "---\ntype: person\nsource: zammad\nzammad-account: Work\nzammad-user-id: 5\nname: Max Mustermann\nemail: max@kunde.example\nemails: [max@kunde.example]\nphone: +49 30 12345678\n---\n\n# Max Mustermann\n\n## My notes\n"
    );
    assert!(rig.contact("10", "Julia Agent").contains("\nzammad-user-id: 7\nname: Julia Agent\n---\n"), "no address and no phone: left out");
    assert!(rig.contact("09", "Lena Support").contains("\nzammad-role: agent\n"), "the month of the user's creation");
    // the ticket notes: customer, owner and people are links to the notes; a person Zammad does not know stays text
    let n1 = rig.note(1);
    assert!(n1.contains(&format!("\nowner: \"{JULIA}\"\ncustomer: \"{MAX}\"\npeople: [\"{MAX}\", \"{JULIA}\", Fremde Person]\n")), "{n1}");
    let n2 = rig.note(2);
    assert!(n2.contains(&format!("\npeople: [\"{MAX}\", \"{JULIA}\", \"{LENA}\"]\n")), "the author of an article that Zammad knows, found by `created_by_id`: {n2}");
    // the ticket's own text is unchanged by it
    assert!(n1.contains("## 1. Fremde Person, 2026-11-01 "), "{n1}");
    // a second run without a change writes nothing new into the book
    let again = rig.run();
    assert_eq!((again.new, again.changed, again.contacts, again.new_book), (0, 0, 0, true), "{again:?}");
}

// spec: ZAM-060, ZAM-061
#[test]
fn zam_060_a_vault_with_a_zammad_book_gets_the_notes_in_its_folder_and_the_sync_adds_no_book() {
    let mut rig = Rig::new(1);
    rig.settings.address_books = vec![
        crate::vault_state::AddressBook { name: "Mine".into(), folder: "Leute".into(), kind: crate::vault_state::BookKind::Own, ..Default::default() },
        crate::vault_state::AddressBook { name: "Support".into(), folder: "Support/Kontakte/".into(), kind: crate::vault_state::BookKind::Zammad, ..Default::default() },
    ];
    let r = rig.run();
    assert_eq!((r.new, r.contacts, r.new_book), (1, 2, false), "{r:?}");
    assert!(rig.root().join("addons/Support/Kontakte/2026/10/Max Mustermann.md").is_file());
    assert!(!rig.root().join("addons/Zammad-Kontakte").exists() && !rig.root().join("Leute").exists());
    assert!(rig.note(1).contains("\ncustomer: \"[[addons/Support/Kontakte/2026/10/Max Mustermann|Max Mustermann]]\"\n"), "the link names the folder of the book");
}

// spec: ZAM-060, ADDON-006
#[test]
fn zam_060_a_contacts_folder_that_leaves_the_addons_folder_is_refused_and_the_tickets_are_still_written() {
    let mut rig = Rig::new(2);
    rig.settings.address_books = vec![crate::vault_state::AddressBook { name: "Support".into(), folder: "../outside".into(), kind: crate::vault_state::BookKind::Zammad, ..Default::default() }];
    let r = rig.run();
    assert_eq!((r.new, r.contacts, r.new_book), (2, 0, false), "{r:?}");
    assert!(r.errors[0].starts_with("Zammad address book folder: "), "the refusal names the setting: {:?}", r.errors);
    assert!(r.failed_run());
    assert!(!rig.base.path().join("outside").exists() && !rig.root().join("addons/Zammad-Kontakte").exists(), "nothing is written there");
    let n = rig.note(1);
    assert!(n.contains("\nowner: Julia Agent\ncustomer: Max Mustermann\n"), "the people stay names: {n}");
}

// spec: ZAM-062
#[test]
fn zam_062_a_change_in_zammad_that_moves_no_ticket_reaches_the_note_by_one_search_and_a_deactivated_user_stays() {
    let rig = Rig::new(2);
    rig.fake.state.lock().unwrap().users.get_mut(&7).unwrap()["active"] = json!(true);
    rig.run();
    assert!(rig.contact("10", "Julia Agent").contains("\nzammad-active: true\n"));
    // (the pretend server dates a change far ahead, so that it is after the point of the last pass, which is this computer's now)
    {
        let mut g = rig.fake.state.lock().unwrap();
        let max = g.users.get_mut(&5).unwrap();
        max["phone"] = json!("+49 30 999");
        max["department"] = json!("Einkauf");
        max["organization"] = json!("Kunde GmbH");
        max["updated_at"] = json!("2099-01-01T00:00:00.000Z");
        g.users.get_mut(&7).unwrap()["active"] = json!(false);
    }
    let before: Vec<String> = (1..=2).map(|i| rig.note(i)).collect();
    let mark = rig.fake.requests().len();
    let r = rig.run();
    assert_eq!((r.new, r.changed, r.unchanged, r.contacts), (0, 0, 2, 1), "no ticket changed, one contact did (Julia's change is not dated, so it is not asked for): {r:?}");
    let asked = rig.requests_since(mark);
    let users: Vec<&String> = asked.iter().filter(|q| q.contains("/users")).collect();
    assert_eq!(users.len(), 1, "one search for the changed users, no user one by one: {users:?}");
    assert!(users[0].contains("/users/search?query=") && users[0].contains("updated_at"), "{users:?}");
    let max = rig.contact("10", "Max Mustermann");
    assert!(max.contains("\nphone: +49 30 999\ndepartment: Einkauf\norganization: Kunde GmbH\n"), "{max}");
    assert!(rig.contact("10", "Julia Agent").contains("\nzammad-active: true\n"), "not asked for, so as it was");
    // a user whose change is dated is read: deactivated, the note stays
    rig.fake.state.lock().unwrap().users.get_mut(&7).unwrap()["updated_at"] = json!("2099-01-02T00:00:00.000Z");
    let r = rig.run();
    assert_eq!(r.contacts, 1, "both are asked for, only Julia's note changes: {r:?}");
    assert!(rig.contact("10", "Julia Agent").contains("\nzammad-active: false\n"), "deactivated: still there");
    assert_eq!(rig.contacts().len(), 2);
    assert_eq!((1..=2).map(|i| rig.note(i)).collect::<Vec<_>>(), before, "the ticket notes are as they were");
    // a token that may not read users changes nothing and takes no note away
    rig.fake.state.lock().unwrap().forbid_users = true;
    let again = rig.run();
    assert_eq!(again.contacts, 0, "{again:?}");
    assert_eq!(rig.contacts().len(), 2, "no note went");
}

// spec: ZAM-062
#[test]
fn zam_062_a_server_that_refuses_the_search_gets_the_contacts_one_by_one_at_most_once_a_day() {
    let rig = Rig::new(2);
    rig.fake.state.lock().unwrap().users_search_refused = true;
    rig.run();
    rig.fake.state.lock().unwrap().users.get_mut(&5).unwrap()["phone"] = json!("+49 30 999");
    // the next run: the search is refused, and the full pass ran a moment ago, so nothing is read one by one
    let mark = rig.fake.requests().len();
    let r = rig.run();
    let asked = rig.requests_since(mark);
    assert_eq!(r.contacts, 0, "{r:?}");
    assert!(asked.iter().all(|q| !q.contains("/users/5") && !q.contains("/users/7")), "{asked:?}");
    assert!(!rig.contact("10", "Max Mustermann").contains("phone"));
    // a day later it is read one by one, each contact once
    let mut st = AccountState::load(&rig.state());
    st.contacts_full -= 2 * 86_400;
    st.save(&rig.state()).unwrap();
    let mark = rig.fake.requests().len();
    let r = rig.run();
    let asked = rig.requests_since(mark);
    assert_eq!(r.contacts, 1, "{r:?}");
    assert_eq!(asked.iter().filter(|q| q.contains("/users/5") || q.contains("/users/7")).count(), 2, "{asked:?}");
    assert!(rig.contact("10", "Max Mustermann").contains("\nphone: +49 30 999\n"));
    // and the same day again: not again
    let mark = rig.fake.requests().len();
    rig.run();
    assert!(rig.requests_since(mark).iter().all(|q| !q.contains("/users/5") && !q.contains("/users/7")));
}

// spec: ZAM-062
#[test]
fn zam_062_the_system_user_and_a_robot_get_no_note_and_stay_text_in_the_ticket() {
    let rig = Rig::new(3);
    {
        let mut g = rig.fake.state.lock().unwrap();
        g.users.insert(11, json!({"id": 11, "firstname": "Mail", "lastname": "Robot", "login": "noreply@kunde.example", "email": "noreply@kunde.example", "created_at": "2026-10-05T09:00:00.000Z"}));
        g.tickets[2]["customer_id"] = json!(11);
        g.tickets[0]["owner_id"] = json!(1);
    }
    let r = rig.run();
    assert_eq!((r.new, r.failed, r.contacts), (3, 0, 2), "{r:?}");
    assert_eq!(rig.contacts().len(), 2, "Max and Julia only: {:?}", rig.contacts());
    assert!(rig.note(3).contains("\ncustomer: Mail Robot\n"), "{}", rig.note(3));
    assert!(!rig.note(1).contains("\nowner: "), "the system user is no owner worth a note");
    assert!(rig.fake.requests().iter().all(|q| !q.contains("/users/1?")), "the system user is not even asked for: {:?}", rig.fake.requests());
}

/// Every file below `dir` with its bytes, by path relative to `root`, in name order.
fn snapshot(dir: &Path, root: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            snapshot(&p, root, out);
        } else {
            out.push((p.strip_prefix(root).unwrap().to_path_buf(), std::fs::read(&p).unwrap()));
        }
    }
}

// spec: ZAM-067, ZAM-065
#[test]
fn zam_067_a_run_never_writes_the_own_address_book_or_any_note_outside_the_addons_folder() {
    let rig = Rig::new(3);
    // the person's own address book: the same people as in Zammad, with their own text
    let own = rig.root().join("Adressbuch");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(own.join("Max Mustermann.md"), "---\ntype: person\nemail: max@kunde.example\n---\n\n# Max Mustermann\n\nMeine Notiz zu Max.\n").unwrap();
    std::fs::write(own.join("Julia Agent.md"), "---\ntype: person\n---\n\n# Julia Agent\n").unwrap();
    std::fs::write(rig.root().join("Daily.md"), "# Daily\n\n[[Max Mustermann]]\n").unwrap();
    let outside = |rig: &Rig| {
        let root = rig.root();
        let mut v = Vec::new();
        snapshot(&root, &root, &mut v);
        v.retain(|(p, _)| !p.starts_with("addons"));
        v
    };
    let before = outside(&rig);
    assert_eq!(before.len(), 3, "{:?}", before.iter().map(|(p, _)| p).collect::<Vec<_>>());
    let mut runs = Vec::new();
    for _ in 0..2 {
        let r = rig.run();
        assert!(r.contacts > 0 || r.unchanged == 3, "{r:?}");
        runs.push(r);
    }
    assert_eq!(outside(&rig), before, "the own notes and everything else outside the addons folder are byte for byte as before");
    assert_eq!(rig.contacts().len(), 2, "the Zammad contacts are their own notes in the book");
    // the matching is written on the Zammad notes only (ZAM-065): Max by his address, Julia by her name (unique on both sides)
    let (max, julia) = (rig.contact("10", "Max Mustermann"), rig.contact("10", "Julia Agent"));
    assert!(max.contains("own-contact: \"[[Adressbuch/Max Mustermann|Max Mustermann]]\"\nown-contact-match: email\n"), "{max}");
    assert!(julia.contains("own-contact: \"[[Adressbuch/Julia Agent|Julia Agent]]\"\nown-contact-match: name\n"), "{julia}");
    assert_eq!((runs[0].matched, runs[1].matched), (2, 0), "the second run changes no link: {:?}", runs[1]);
    assert!(runs[0].line().contains("2 contacts matched with your address book") && !runs[1].line().contains("matched"));
}

// spec: ZAM-063, ZAM-065, ZAM-064
#[test]
fn zam_063_the_user_id_of_the_account_is_read_from_the_user_and_matches_before_the_address_and_an_own_note_that_changes_is_followed() {
    let mut rig = Rig::new(2);
    rig.account.user_id_field = "employee_id".into();
    rig.account.own_id_property = "personalnummer".into();
    rig.fake.state.lock().unwrap().users.get_mut(&5).unwrap()["employee_id"] = json!("P-4711");
    let own = rig.root().join("Adressbuch");
    std::fs::create_dir_all(&own).unwrap();
    // Hans has the ID of Max, another note has Max's name and address: the ID wins
    std::fs::write(own.join("Hans Meier.md"), "---\ntype: person\npersonalnummer: p-4711\n---\n\n# Hans Meier\n").unwrap();
    std::fs::write(own.join("Max Mustermann.md"), "# Max Mustermann\n\nmax@kunde.example\n").unwrap();
    let r = rig.run();
    assert_eq!(r.matched, 1, "{r:?}");
    let max = rig.contact("10", "Max Mustermann");
    assert!(max.contains("\norg-user-id: P-4711\n"), "{max}");
    assert!(max.contains("own-contact: \"[[Adressbuch/Hans Meier|Hans Meier]]\"\nown-contact-match: id\n"), "{max}");
    // the own note of Hans loses the ID (the person edits it): the next run finds the address, and the note of Hans is as the person left it
    std::fs::write(own.join("Hans Meier.md"), "---\ntype: person\n---\n\n# Hans Meier\n").unwrap();
    let r = rig.run();
    assert_eq!(r.matched, 1, "a run with nothing new in Zammad still follows the own notes: {r:?}");
    assert!(rig.contact("10", "Max Mustermann").contains("own-contact: \"[[Adressbuch/Max Mustermann|Max Mustermann]]\"\nown-contact-match: email\n"));
    // a second own note with the address: two notes fit, so nothing is linked and both are offered (ZAM-064)
    std::fs::write(own.join("Max Privat.md"), "max@kunde.example\n").unwrap();
    rig.run();
    let max = rig.contact("10", "Max Mustermann");
    assert!(!max.contains("own-contact:") && !max.contains("own-contact-match"), "{max}");
    assert!(max.contains("own-contact-possible:\n  - \"[[Adressbuch/Max Mustermann|Max Mustermann]]\"\n  - \"[[Adressbuch/Max Privat|Max Privat]]\"\n"), "{max}");
    // the person confirms one: a run keeps it
    let path = rig.contacts().into_iter().find(|p| p.ends_with("Max Mustermann.md")).unwrap();
    std::fs::write(&path, crate::contacts::matching::decide(&max, &crate::contacts::matching::Decision::Confirm("Adressbuch/Max Privat".into()))).unwrap();
    rig.run();
    assert!(rig.contact("10", "Max Mustermann").contains("own-contact: \"[[Adressbuch/Max Privat|Max Privat]]\"\nown-contact-match: manual\n"));
}
