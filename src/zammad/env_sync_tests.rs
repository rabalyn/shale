//! The sync against the real Zammad (phase H of #834, ZAM-089): the seed writing the notes, an
//! incremental run, a new article, a change of state, title, tag and owner, a ticket out of its query, a
//! ticket older than six months and a throttled run. A child of `env_tests.rs`: it uses its server, its
//! tokens and its scratch tickets, and takes turns with the other tests (`Env::start`).
//!
//! The vault of each test is a temporary folder; the state of the sync is a file of the test's own
//! folder, so a test never touches the settings or the keyring of the person who runs it (DEV-047).

use super::*;
use crate::vault_state::VaultSettings;
use crate::zammad::state::AccountState;
use crate::zammad::sync::{Run, RunResult};

/// A vault in a temporary folder and an account for it: the sync of these tests writes real notes from real tickets.
struct SyncVault {
    dir: test_dir::TestDir,
    account: crate::zammad::account::ZammadAccount,
}

impl SyncVault {
    /// An account that syncs the tickets `query` finds.
    fn new(query: &str) -> SyncVault {
        let dir = test_dir::TestDir::new("zammad-env-sync");
        std::fs::create_dir_all(dir.path().join("vault")).unwrap();
        let account = crate::zammad::account::ZammadAccount { name: "Env".into(), url: server(), queries: vec![query::Query { name: "q".into(), text: query.into(), paused: false }], ..Default::default() };
        SyncVault { dir, account }
    }

    fn root(&self) -> std::path::PathBuf {
        self.dir.path().join("vault")
    }

    fn state_file(&self) -> std::path::PathBuf {
        self.dir.path().join("state.json")
    }

    fn run(&self, client: &Client) -> RunResult {
        let (root, state) = (self.root(), self.state_file());
        let cancel = crate::busy::Cancel::default();
        crate::zammad::sync::run(&Run { account: &self.account, client, root: &root, settings: &VaultSettings::default(), state_path: &state, confirmed: true, cancel: &cancel, horizon: None }, |_, _| {})
    }

    /// The notes, in the month folders below the folder of the tickets (`data/` holds the files).
    fn notes(&self) -> Vec<std::path::PathBuf> {
        fn walk(dir: &std::path::Path, top: bool, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    if !(top && e.file_name() == "data") {
                        walk(&p, false, out);
                    }
                } else if p.extension().is_some_and(|e| e == "md") {
                    out.push(p);
                }
            }
        }
        let mut v = Vec::new();
        walk(&self.root().join("addons/Zammad-Tickets"), true, &mut v);
        v.sort();
        v
    }

    /// The text of the note of a ticket.
    fn note(&self, id: u64) -> String {
        let want = format!("zammad-id: {id}\n");
        for p in self.notes() {
            let text = std::fs::read_to_string(&p).unwrap();
            if text.contains(&want) {
                return text;
            }
        }
        panic!("no note of ticket {id} in {:?}", self.notes());
    }

    /// The folder of the files of a ticket, `data/<YYYY>/<MM>/<number> <title> files`, as a vault path (None when there is none).
    fn files_rel(&self, number: &str) -> Option<String> {
        let data = self.root().join("addons/Zammad-Tickets/data");
        let start = format!("{number} ");
        for year in std::fs::read_dir(&data).into_iter().flatten().flatten() {
            for month in std::fs::read_dir(year.path()).into_iter().flatten().flatten() {
                for dir in std::fs::read_dir(month.path()).into_iter().flatten().flatten() {
                    let name = dir.file_name().to_string_lossy().into_owned();
                    if dir.path().is_dir() && name.starts_with(&start) && name.ends_with(" files") {
                        return Some(format!("addons/Zammad-Tickets/data/{}/{}/{name}", year.file_name().to_string_lossy(), month.file_name().to_string_lossy()));
                    }
                }
            }
        }
        None
    }

    fn files_of(&self, number: &str) -> Vec<String> {
        let Some(rel) = self.files_rel(number) else { return Vec::new() };
        let mut v: Vec<String> = std::fs::read_dir(self.root().join(rel)).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }
}

/// Two scratch tickets, found by the search index (a new ticket takes a moment to be indexed).
fn scratch_pair<'a>(env: &'a Env, name: &str) -> (Scratch<'a>, Scratch<'a>) {
    let (a, b) = (env.scratch(&format!("{name} a")), env.scratch(&format!("{name} b")));
    wait_until("the scratch tickets in the index", || (env.agent().count(&format!("title:{SCRATCH_PREFIX}*")).ok()? >= 2).then_some(()));
    (a, b)
}

const SCRATCH_QUERY: &str = "title:env-scratch*";

// spec: ZAM-089, ZAM-031, ZAM-050, ZAM-051, ZAM-053, ZAM-055
#[test]
#[ignore = "needs tests/zammad-env/zammad-env.sh up"]
fn zam_089_the_seed_run_writes_one_note_per_ticket_with_front_matter_headings_attachments_and_tags() {
    let env = Env::start();
    let v = SyncVault::new(ALL);
    let total = env.agent().count(ALL).unwrap() as u32;
    let r = v.run(&env.agent());
    assert_eq!((r.new, r.changed, r.failed), (total, 0, 0), "{r:?}");
    assert!(r.clean && r.stopped.is_none() && r.errors.is_empty() && r.lacked.is_empty(), "{r:?}");
    assert_eq!(v.notes().len() as u32, total, "one note per ticket");
    // the VPN ticket: the front matter, the headings, the tags and its files
    let vpn = env.by_title(TITLE_VPN);
    let n = v.note(vpn.id);
    assert!(n.starts_with(&format!("---\ntype: zammad-ticket\nzammad-account: Env\nzammad-id: {}\nzammad-url: {}/#ticket/zoom/{}\nnumber: \"{}\"\ntitle: {TITLE_VPN}\n", vpn.id, server(), vpn.id, vpn.number)), "{n}");
    assert!(n.contains("\ntags: [zammad/vpn, zammad/zertifikat]\n") && n.contains("\ncustomer: \"[[addons/Zammad-Kontakte/") && n.contains("|Max Mustermann]]\"\n") && n.contains("\ngroup: ") && n.contains("\nzammad-queries: [q]\n"), "{n}");
    assert!(n.contains(&format!("\n# {TITLE_VPN}\n\n## 1. ")) && n.contains("```zammad-article\nid: ") && n.ends_with("\n## My notes\n"), "{n}");
    let articles = env.agent().articles(vpn.id).unwrap();
    assert!(n.contains(&format!("articles: {}\n", articles.len())) && n.matches("\n```zammad-article\n").count() == articles.len(), "one section per article");
    let files = v.files_of(&vpn.number);
    let log = files.iter().find(|f| f.ends_with("-vpn-client.log.download")).unwrap_or_else(|| panic!("the log is saved: {files:?}"));
    let rel = v.files_rel(&vpn.number).unwrap();
    assert!(std::fs::read_to_string(v.root().join(&rel).join(log)).unwrap().contains("TLS handshake failed"));
    assert!(n.contains(&format!("- [[{rel}/{log}]]")), "{n}");
    // the note and its files are in the month of the ticket's creation (ZAM-050, ZAM-053), the same one
    let (y, m) = crate::zammad::note::month_of_created(vpn.raw["created_at"].as_str().unwrap()).unwrap();
    let month = format!("{y:04}/{m:02}");
    assert!(month.len() == 7 && rel.starts_with(&format!("addons/Zammad-Tickets/data/{month}/")), "{rel} {month}");
    let root = v.root().join("addons/Zammad-Tickets");
    assert!(v.notes().iter().all(|p| p.strip_prefix(&root).unwrap().components().count() == 3), "every note is in <YYYY>/<MM>/");
    assert!(v.notes().iter().any(|p| p.starts_with(root.join(&month))), "the note of the ticket is in its month");
    // the 1.2 MB CSV is under the cap of 25 MB and saved
    let big = env.by_title(TITLE_BIG);
    assert!(v.files_of(&big.number).iter().any(|f| f.ends_with("-monitoring-export.csv")), "{:?}", v.files_of(&big.number));
    // a second run asks for nothing again and writes nothing
    let before: Vec<String> = v.notes().iter().map(|p| std::fs::read_to_string(p).unwrap()).collect();
    let again = v.run(&env.agent());
    assert_eq!((again.new, again.changed, again.files), (0, 0, 0), "{again:?}");
    assert_eq!(v.notes().iter().map(|p| std::fs::read_to_string(p).unwrap()).collect::<Vec<_>>(), before);
}

// spec: ZAM-089, ZAM-053
#[test]
#[ignore = "needs tests/zammad-env/zammad-env.sh up"]
fn zam_089_a_file_over_the_cap_is_not_downloaded_and_the_note_links_back_to_the_ticket() {
    let env = Env::start();
    let mut v = SyncVault::new(&format!("title:\"{TITLE_BIG}\""));
    v.account.max_file_mb = 1;
    let r = v.run(&env.agent());
    assert_eq!((r.new, r.too_big), (1, 1), "{r:?}");
    let big = env.by_title(TITLE_BIG);
    let n = v.note(big.id);
    assert!(n.contains("- Not downloaded: monitoring-export.csv, 1.2 MB, [open in Zammad]("), "{n}");
    assert!(!v.files_of(&big.number).iter().any(|f| f.ends_with("monitoring-export.csv")), "{:?}", v.files_of(&big.number));
}

// spec: ZAM-089, ZAM-058
#[test]
#[ignore = "needs tests/zammad-env/zammad-env.sh up"]
fn zam_089_a_picture_pasted_between_two_paragraphs_stands_between_them_in_the_note_and_is_not_listed_below() {
    let env = Env::start();
    let v = SyncVault::new(&format!("title:\"{TITLE_PICTURE}\""));
    let r = v.run(&env.agent());
    assert_eq!((r.new, r.failed), (1, 0), "{r:?}");
    let t = env.by_title(TITLE_PICTURE);
    let n = v.note(t.id);
    let rel = v.files_rel(&t.number).expect("the picture is saved");
    // the first article: the first paragraph, an embed of a file of the ticket, the second paragraph
    let first = n.split("\n## 2. ").next().unwrap();
    let at = first.find("Zum 01.05. beginnt eine neue Kollegin in der Buchhaltung.").expect("the first paragraph");
    let rest = &first[at..];
    let embed = rest.find(&format!("![[{rel}/")).unwrap_or_else(|| panic!("the picture is in the text: {rest}"));
    let second = rest.find("Bitte AD-Konto, Mail und DATEV-Zugang anlegen.").expect("the second paragraph");
    assert!(embed < second, "the picture stands between the paragraphs: {rest}");
    assert!(rest[..embed].ends_with("\n\n") && rest[embed..second].contains("]]\n\n"), "in a paragraph of its own: {rest}");
    // the file is not listed below the text again: its embed is there once
    let name = rest[embed + 3..].split("]]").next().unwrap();
    assert_eq!(first.matches(&format!("![[{name}]]")).count(), 1, "{first}");
}

// spec: ZAM-089, ZAM-032, ZAM-034, ZAM-037
#[test]
#[ignore = "needs tests/zammad-env/zammad-env.sh up"]
fn zam_089_an_incremental_run_rewrites_only_the_changed_note_and_a_new_article_is_appended_with_the_others_byte_identical() {
    let env = Env::start();
    let (a, b) = scratch_pair(&env, "incremental");
    let v = SyncVault::new(SCRATCH_QUERY);
    let r = v.run(&env.agent());
    assert_eq!((r.new, r.failed, r.clean), (2, 0, true), "{r:?}");
    let (note_a, note_b) = (v.note(a.id), v.note(b.id));
    // nothing changed: nothing is fetched or written
    let r = v.run(&env.agent());
    assert_eq!((r.new, r.changed, r.unchanged), (0, 0, 2), "{r:?}");
    // a new article on b only
    env.admin("POST", "/api/v1/ticket_articles", Some(json!({"ticket_id": b.id, "subject": "Nachtrag", "body": "Ein Nachtrag zum Ticket.", "type": "note", "internal": true, "content_type": "text/plain"})));
    let r = v.run(&env.agent());
    assert_eq!((r.new, r.changed, r.unchanged), (0, 1, 1), "{r:?}");
    assert_eq!(v.note(a.id), note_a, "the other note is the same bytes");
    let after = v.note(b.id);
    let first = note_b.split("\n\n## My notes").next().unwrap();
    assert!(after.contains(first.split("\n\n## 1. ").nth(1).unwrap()), "the first article is untouched");
    assert!(after.contains("\n\n## 2. ") && after.contains("Ein Nachtrag zum Ticket.\n\n## My notes\n") && after.contains("articles: 2\n"), "{after}");
}

// spec: ZAM-089, ZAM-037, ZAM-055, ZAM-040
#[test]
#[ignore = "needs tests/zammad-env/zammad-env.sh up"]
fn zam_089_a_state_title_tag_and_owner_change_in_zammad_reaches_the_note() {
    let env = Env::start();
    let (a, _b) = scratch_pair(&env, "fields");
    let v = SyncVault::new(SCRATCH_QUERY);
    v.run(&env.agent());
    let note = v.note(a.id);
    assert!(note.contains("state: ") && !note.contains("\nowner: Julia Agent\n") && !note.contains("zammad/env-tag"), "{note}");
    let names_before = v.notes().iter().map(|p| p.file_name().unwrap().to_owned()).collect::<Vec<_>>();
    let agent_id = env.agent().me().unwrap().id;
    env.admin("PUT", &format!("/api/v1/tickets/{}", a.id), Some(json!({"title": format!("{} (neu betitelt)", a.title), "state": "closed", "owner_id": agent_id})));
    env.admin("POST", "/api/v1/tags/add", Some(json!({"item": "env tag", "object": "Ticket", "o_id": a.id})));
    let r = v.run(&env.agent());
    assert_eq!((r.changed, r.failed), (1, 0), "{r:?}");
    let now = v.note(a.id);
    assert!(now.contains("\nstate: closed\n") && now.contains("\nowner: \"[[addons/Zammad-Kontakte/") && now.contains("|Julia Agent]]\"\n") && now.contains("\ntags: [zammad/env-tag]\n"), "{now}");
    assert!(now.contains(&format!("\ntitle: {} (neu betitelt)\n", a.title)) && now.contains(&format!("\n# {} (neu betitelt)\n", a.title)), "{now}");
    assert!(now.contains("\nclosed: "), "the closing time follows: {now}");
    assert_eq!(v.notes().iter().map(|p| p.file_name().unwrap().to_owned()).collect::<Vec<_>>(), names_before, "the file name is frozen at creation");
    // and back: the owner is gone and the tag too
    env.admin("PUT", &format!("/api/v1/tickets/{}", a.id), Some(json!({"state": "open", "owner_id": 1})));
    env.admin("DELETE", "/api/v1/tags/remove", Some(json!({"item": "env tag", "object": "Ticket", "o_id": a.id})));
    assert_eq!(v.run(&env.agent()).changed, 1);
    let back = v.note(a.id);
    assert!(back.contains("\nstate: open\n") && !back.contains("\nowner: ") && !back.contains("zammad/"), "{back}");
}

// spec: ZAM-089, ZAM-017, ZAM-042
#[test]
#[ignore = "needs tests/zammad-env/zammad-env.sh up"]
fn zam_089_a_ticket_that_left_its_query_is_kept_and_not_marked_and_not_deleted() {
    let env = Env::start();
    let (a, b) = scratch_pair(&env, "leaves");
    let v = SyncVault::new(SCRATCH_QUERY);
    v.run(&env.agent());
    let kept = v.note(a.id);
    // a is renamed so that the query no longer finds it (the tag would do too)
    env.admin("PUT", &format!("/api/v1/tickets/{}", a.id), Some(json!({"title": "Umbenannt, ohne das Wort der Abfrage"})));
    wait_until("the index to forget the ticket for the query", || (!ids(&env.agent().search_all(SCRATCH_QUERY, 50).ok()?.tickets).contains(&a.id)).then_some(()));
    let r = v.run(&env.agent());
    assert_eq!((r.new, r.changed, r.failed, r.vanished), (0, 0, 0, 0), "{r:?}");
    assert_eq!(v.note(a.id), kept, "the note stays as it was: kept, not marked as removed");
    assert!(!kept.contains("zammad-removed") && v.note(b.id).contains("zammad-id"), "and the other one is there too");
    assert_eq!(v.notes().len(), 2);
}

// spec: ZAM-089, ZAM-040
#[test]
#[ignore = "needs tests/zammad-env/zammad-env.sh up"]
fn zam_089_a_ticket_older_than_six_months_that_gets_a_new_article_is_found_and_updated() {
    let env = Env::start();
    let v = SyncVault::new(&format!("title:\"{TITLE_OLD}\""));
    let r = v.run(&env.agent());
    assert_eq!((r.new, r.failed), (1, 0), "{r:?}");
    let old = env.by_title(TITLE_OLD);
    let note = v.note(old.id);
    let created = parse_iso_utc(note.lines().find_map(|l| l.strip_prefix("created: ")).expect("a created date")).unwrap();
    assert!(now() - created > 250 * 86_400, "the ticket is 9 months old: {}", iso_utc(created));
    let articles_before = note.matches("\n```zammad-article\n").count();
    let marker = format!("Neue Rückmeldung {}", now());
    env.admin("POST", "/api/v1/ticket_articles", Some(json!({"ticket_id": old.id, "subject": "Rückmeldung", "body": marker, "type": "note", "internal": true, "content_type": "text/plain"})));
    let r = v.run(&env.agent());
    assert_eq!((r.new, r.changed), (0, 1), "{r:?}");
    let after = v.note(old.id);
    assert_eq!(after.matches("\n```zammad-article\n").count(), articles_before + 1);
    assert!(after.contains(&format!("{marker}\n\n## My notes\n")), "{after}");
}

// spec: ZAM-089, ZAM-006, ZAM-032
#[test]
#[ignore = "needs tests/zammad-env/zammad-env.sh up"]
fn zam_089_a_throttled_run_goes_through_and_a_run_that_is_refused_for_good_records_no_partial_run() {
    let env = Env::start();
    // one refusal: waited out, the run is complete
    let proxy = Throttle::start(1, None);
    let through = Client::new(&format!("http://127.0.0.1:{}", proxy.port), Secret::new(&env.tokens.agent)).unwrap().with_pause(|_| {});
    let v = SyncVault::new(&format!("title:\"{TITLE_OLD}\""));
    let r = v.run(&through);
    assert_eq!((r.new, r.failed, r.clean), (1, 0, true), "{r:?}");
    assert_eq!(proxy.refused.load(Ordering::SeqCst), 1);
    // refused for good: nothing is written and no sync point is kept
    let proxy = Throttle::start(usize::MAX, Some("1"));
    let refused = Client::new(&format!("http://127.0.0.1:{}", proxy.port), Secret::new(&env.tokens.agent)).unwrap().with_pause(|_| {});
    let v = SyncVault::new(&format!("title:\"{TITLE_OLD}\""));
    let r = v.run(&refused);
    assert!(!r.clean && r.failed == 1 && r.new == 0 && r.failed_run(), "{r:?}");
    assert!(r.errors[0].contains("429"), "{:?}", r.errors);
    assert!(v.notes().is_empty());
    assert!(AccountState::load(&v.state_file()).queries.is_empty(), "no partial run was recorded");
}

// spec: ZAM-089, ZAM-047, ZAM-048, ZAM-049
#[test]
#[ignore = "needs tests/zammad-env/zammad-env.sh up"]
fn zam_047_the_retention_trashes_the_seeded_old_tickets_and_no_run_fetches_them_again_and_anonymize_keeps_the_ticket_without_its_people() {
    use crate::config::{CacheRetention, ZammadAction};
    use crate::zammad::retention;
    let env = Env::start();
    let v = SyncVault::new(ALL);
    let r = v.run(&env.agent());
    assert!(r.new >= 10 && r.failed == 0, "{r:?}");
    let place = retention::Place { account: "Env".into(), folder: "addons/Zammad-Tickets".into(), contacts: "addons/Zammad-Kontakte".into() };
    let before = retention::notes(&v.root(), &place);
    let oldest = before.iter().filter_map(|n| n.updated).min().expect("the tickets have an update date");
    // a clock a year and a day after the oldest update: the oldest ticket is older than 12 months, and the retention takes what is
    let at = oldest + 366 * 86_400;
    let cutoff = retention::months_before(at, 12);
    let due: Vec<u64> = before.iter().filter(|n| n.updated.is_some_and(|u| u < cutoff)).map(|n| n.id).collect();
    assert!(!due.is_empty(), "the oldest ticket is due");
    let state_dir = v.dir.path().join("state");
    let state = crate::zammad::state::path_of(&state_dir, "Env", &v.root());
    // anonymize first: the customer's name leaves the note and the note stays
    let anon = CacheRetention { zammad_months: Some(12), zammad_confirmed: true, zammad_action: ZammadAction::Anonymize, ..Default::default() };
    let victim = before.iter().find(|n| due.contains(&n.id)).unwrap();
    let text_before = std::fs::read_to_string(&victim.path).unwrap();
    let customer = text_before.lines().find_map(|l| l.strip_prefix("customer: ")).map(|c| c.trim_matches('"').to_string());
    let freed = retention::run(&v.root(), std::slice::from_ref(&place), &state_dir, &anon, at).unwrap();
    assert_eq!(freed.entries as usize, due.len());
    let text = std::fs::read_to_string(&victim.path).unwrap();
    assert!(text.contains("zammad-anonymized: ") && text.contains("Person-") && text.contains(&format!("number: \"{}\"", victim.number)), "{text}");
    if let Some(c) = customer.filter(|c| c.len() >= 3) {
        assert!(!text.contains(&c), "{c} is still in the note");
    }
    // the sync leaves an anonymized note alone
    let r = v.run(&env.agent());
    assert_eq!(std::fs::read_to_string(&victim.path).unwrap(), text, "{r:?}");
    // delete: the notes go to the trash, their ids are retired, a run with the horizon does not bring them back
    let del = CacheRetention { zammad_action: ZammadAction::Delete, ..anon.clone() };
    retention::run(&v.root(), std::slice::from_ref(&place), &state_dir, &del, at).unwrap();
    let after = retention::notes(&v.root(), &place);
    assert_eq!(after.len(), before.len() - due.len());
    assert!(after.iter().all(|n| n.updated.is_some_and(|u| u >= cutoff)), "only the young remain");
    let retired = retention::Retired::load(&retention::retired_path(&state));
    assert_eq!(retired.ids.len(), due.len());
    if state.exists() {
        std::fs::remove_file(&state).unwrap();
    }
    let (root, cancel) = (v.root(), crate::busy::Cancel::default());
    let r = crate::zammad::sync::run(&Run { account: &v.account, client: &env.agent(), root: &root, settings: &VaultSettings::default(), state_path: &state, confirmed: true, cancel: &cancel, horizon: Some(cutoff) }, |_, _| {});
    assert!(r.skipped as usize >= due.len() && r.new == 0, "{r:?}");
    assert_eq!(retention::notes(&v.root(), &place).len(), after.len());
}

// spec: ZAM-089, ZAM-061, ZAM-062, ZAM-056, ZAM-067
#[test]
#[ignore = "needs tests/zammad-env/zammad-env.sh up"]
fn zam_089_the_people_of_the_tickets_get_contact_notes_and_a_change_and_a_deactivation_in_zammad_reach_them() {
    let env = Env::start();
    let (a, _b) = scratch_pair(&env, "contacts");
    let v = SyncVault::new(SCRATCH_QUERY);
    // the own address book: a note of the same person, which no run may touch
    let own = v.root().join("Adressbuch");
    std::fs::create_dir_all(&own).unwrap();
    let own_text = "---\ntype: person\nemail: max.mustermann@kunde.de\n---\n\n# Max Mustermann\n\nMein Eintrag.\n";
    std::fs::write(own.join("Max Mustermann.md"), own_text).unwrap();
    let r = v.run(&env.agent());
    assert!(r.failed == 0 && r.errors.is_empty() && r.contacts >= 1 && r.new_book, "{r:?}");
    let book = v.root().join("addons/Zammad-Kontakte");
    let mut found = Vec::new();
    crate::zammad::sync::notes_below(&book, true, 0, &mut found);
    let texts: Vec<String> = found.iter().map(|p| std::fs::read_to_string(p).unwrap()).collect();
    let max = texts.iter().find(|t| t.contains("\nemail: max.mustermann@kunde.de\n")).expect("a contact note of the scratch tickets' customer");
    for want in ["type: person\n", "source: zammad\n", "zammad-account: Env\n", "name: Max Mustermann\n", "department: Einkauf\n", "organization: Kunde GmbH\n", "zammad-role: customer\n", "zammad-active: true\n"] {
        assert!(max.contains(want), "{want:?} missing:\n{max}");
    }
    // the ticket note links to it
    let note = v.note(a.id);
    assert!(note.contains("\ncustomer: \"[[addons/Zammad-Kontakte/") && note.contains("|Max Mustermann]]\"\n"), "{note}");
    assert_eq!(std::fs::read_to_string(own.join("Max Mustermann.md")).unwrap(), own_text, "the own address book is not written (ZAM-067)");
    // a change in Zammad: a phone number reaches the note without any change of a ticket
    let id = max.lines().find_map(|l| l.strip_prefix("zammad-user-id: ")).unwrap().to_string();
    let original = env.agent().user(id.parse().unwrap()).unwrap()["phone"].as_str().unwrap_or("").to_string();
    env.admin("PUT", &format!("/api/v1/users/{id}"), Some(json!({"phone": "+49 30 5550100"})));
    let r = v.run(&env.agent());
    assert!(r.contacts >= 1 && r.failed == 0, "{r:?}");
    let mut found = Vec::new();
    crate::zammad::sync::notes_below(&book, true, 0, &mut found);
    assert!(found.iter().any(|p| std::fs::read_to_string(p).unwrap().contains("\nphone: +49 30 5550100\n")), "the change is in the note");
    // and back, so that the shared stack is as it was
    env.admin("PUT", &format!("/api/v1/users/{id}"), Some(json!({"phone": original})));
    assert_eq!(std::fs::read_to_string(own.join("Max Mustermann.md")).unwrap(), own_text);
}

/// The contact note of the customer called `name` in the contacts book of the vault (the seeded names are unique).
fn contact_of(v: &SyncVault, name: &str) -> (std::path::PathBuf, String) {
    let mut found = Vec::new();
    crate::zammad::sync::notes_below(&v.root().join("addons/Zammad-Kontakte"), true, 0, &mut found);
    found
        .into_iter()
        .map(|p| {
            let t = std::fs::read_to_string(&p).unwrap();
            (p, t)
        })
        .find(|(_, t)| t.contains(&format!("\nname: {name}\n")))
        .unwrap_or_else(|| panic!("no contact note of {name}"))
}

/// The own address book as (path, bytes), in path order.
fn own_snapshot(root: &std::path::Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut files = Vec::new();
    crate::zammad::sync::notes_below(&root.join("Adressbuch"), false, 0, &mut files);
    files.into_iter().map(|p| (p.clone(), std::fs::read(&p).unwrap())).collect()
}

// spec: ZAM-089, ZAM-063, ZAM-064, ZAM-065, ZAM-067
#[test]
#[ignore = "needs tests/zammad-env/zammad-env.sh up"]
fn zam_089_the_contacts_are_matched_with_the_own_address_book_by_id_address_and_name_and_a_decision_stays() {
    let env = Env::start();
    // the seeded customers carry `org_user_number` (KD-1001 for Max, BA-3001 for Thomas Becker, ...)
    let mut v = SyncVault::new(ALL);
    v.account.user_id_field = "org_user_number".into();
    v.account.own_id_property = "personalnummer".into();
    let own = v.root().join("Adressbuch");
    let write = |rel: &str, text: &str| {
        std::fs::create_dir_all(own.join(rel).parent().unwrap()).unwrap();
        std::fs::write(own.join(rel), text).unwrap();
    };
    // (1) by the user ID: the own note has another name and no address
    write("Kollege Becker.md", "---\ntype: person\npersonalnummer: ba-3001\n---\n\n# Kollege Becker\n");
    // (2) by an address
    write("Sabine S.md", "---\ntype: person\n---\n\n# Sabine\n\nsabine.schulz@stadtwerke-musterstadt.de\n");
    write("Max Mustermann.md", "---\ntype: person\nemail: max.mustermann@kunde.de\n---\n\n# Max\n");
    // (3) by the unique full name
    write("Anna Fischer.md", "---\ntype: person\n---\n\n# Anna Fischer\n");
    // (4) an address that fits two own notes, and a name that two own notes have: possible matches, no link
    write("Meier 1.md", "h.meier@stadtwerke-musterstadt.de\n");
    write("Meier 2.md", "h.meier@stadtwerke-musterstadt.de\n");
    write("A/Erika Musterfrau.md", "# Erika\n");
    write("B/Erika Musterfrau.md", "# Erika\n");
    let own_before = own_snapshot(&v.root());
    let r = v.run(&env.agent());
    assert!(r.failed == 0 && r.errors.is_empty() && r.matched >= 6, "{r:?}");
    let becker = contact_of(&v, "Thomas Becker").1;
    assert!(becker.contains("\norg-user-id: BA-3001\n") && becker.contains("own-contact: \"[[Adressbuch/Kollege Becker|Kollege Becker]]\"\nown-contact-match: id\n"), "{becker}");
    assert!(contact_of(&v, "Sabine Schulz").1.contains("own-contact: \"[[Adressbuch/Sabine S|Sabine S]]\"\nown-contact-match: email\n"));
    assert!(contact_of(&v, "Max Mustermann").1.contains("own-contact: \"[[Adressbuch/Max Mustermann|Max Mustermann]]\"\nown-contact-match: email\n"));
    assert!(contact_of(&v, "Anna Fischer").1.contains("own-contact: \"[[Adressbuch/Anna Fischer|Anna Fischer]]\"\nown-contact-match: name\n"));
    let (hans_path, hans) = contact_of(&v, "Hans Meier");
    assert!(!hans.contains("own-contact:") && hans.contains("own-contact-possible:\n  - \"[[Adressbuch/Meier 1|Meier 1]]\"\n  - \"[[Adressbuch/Meier 2|Meier 2]]\"\n"), "{hans}");
    let (erika_path, erika) = contact_of(&v, "Erika Musterfrau");
    assert!(!erika.contains("own-contact:") && erika.contains("own-contact-possible:\n  - \"[[Adressbuch/A/Erika Musterfrau|"), "{erika}");
    // the person confirms one possible match (Erika) and rejects the other (Hans), as the window does
    std::fs::write(&erika_path, crate::zammad::matching::decide(&erika, &crate::zammad::matching::Decision::Confirm("Adressbuch/B/Erika Musterfrau".into()))).unwrap();
    std::fs::write(&hans_path, crate::zammad::matching::decide(&hans, &crate::zammad::matching::Decision::Reject)).unwrap();
    let (erika, hans) = (std::fs::read_to_string(&erika_path).unwrap(), std::fs::read_to_string(&hans_path).unwrap());
    assert!(erika.contains("own-contact: \"[[Adressbuch/B/Erika Musterfrau|Erika Musterfrau]]\"\nown-contact-match: manual\n") && hans.contains("own-contact: none\n"));
    // a run again changes neither decision, nor anything else; and no run wrote an own note (ZAM-067)
    let all_before: Vec<String> = ["Thomas Becker", "Sabine Schulz", "Max Mustermann", "Anna Fischer", "Hans Meier", "Erika Musterfrau"].iter().map(|n| contact_of(&v, n).1).collect();
    let r = v.run(&env.agent());
    assert!(r.failed == 0 && r.errors.is_empty() && r.matched == 0, "{r:?}");
    let all_after: Vec<String> = ["Thomas Becker", "Sabine Schulz", "Max Mustermann", "Anna Fischer", "Hans Meier", "Erika Musterfrau"].iter().map(|n| contact_of(&v, n).1).collect();
    assert_eq!(all_after, all_before);
    assert_eq!(own_snapshot(&v.root()), own_before, "the own address book is byte for byte as written");
}
