//! The tests of the decision half of the retention (ZAM-046 to ZAM-049, ZAM-119, ZAM-120, EXT-102, EXT-109): which notes are due, what
//! the add-on asks the host to do with them (`vault/retire` with `trash`, or `replace` with the anonymized owned keys and the pairs),
//! that it never needs Zammad for that, and the pseudonyms. That the host trashes, moves a shared file and merges has its own tests;
//! the add-on has no path into the vault.

use super::*;
use crate::account::AccountConfig;
use crate::clock::{parse_iso_utc, Zone};
use crate::fake_host::FakeHost;
use crate::fake_server::FakeZammad;
use crate::query::Query;
use crate::state::{AccountState, PeopleStore};
use crate::sync::{self, Run};
use serde_json::json;
use shale_source_protocol::{KeyValue, LayoutKey, ListedNote, RetireMode};

fn found() -> BTreeSet<String> {
    BTreeSet::new()
}

fn now() -> i64 {
    parse_iso_utc("2026-11-28T18:00:00Z").unwrap()
}

const VAULT: &str = "9f2c4a1b07";

fn settings() -> AccountConfig {
    AccountConfig { url: "http://127.0.0.1:3000".into(), queries: vec![Query { name: "all".into(), text: "*".into(), paused: false }], ..AccountConfig::default() }
}

fn job<'a>(settings: &'a AccountConfig, action: &'a PruneAction) -> Prune<'a> {
    Prune { account: "Work", vault: VAULT, settings, months: 6, action, now: now(), contacts: false }
}

/// An account whose tickets were synced: ticket 7 is old (with a customer, an owner, two articles with names, addresses and phone
/// numbers), ticket 8 is recent. The notes are in the fake host and what the add-on keeps of the people is in its data folder.
fn synced() -> (FakeHost, test_dir::TestDir) {
    let dir = test_dir::TestDir::new("zammad-retention");
    let mut host = FakeHost::new();
    host.zammad.add_ticket(7, "Ticket 7 about printers", "closed", "2026-01-01T00:00:00.000Z", &[]);
    host.zammad.add_ticket(8, "Ticket 8 about printers", "open", "2026-11-01T00:00:00.000Z", &[]);
    for id in [7, 8] {
        let t = &mut host.zammad.tickets[if id == 7 { 0 } else { 1 }];
        t["owner_id"] = json!(7);
        t["customer_id"] = json!(5);
        t["created_at"] = json!("2026-01-01T10:00:00.000Z");
    }
    host.zammad.users.insert(7, json!({"id": 7, "firstname": "Julia", "lastname": "Agent", "login": "julia"}));
    host.zammad.users.insert(5, json!({"id": 5, "firstname": "Max", "lastname": "Mustermann", "login": "max@kunde.example"}));
    host.zammad.add_article(
        7,
        json!({"id": 700, "ticket_id": 7, "type": "email", "sender": "Customer", "internal": false, "from": "Max Mustermann <max@kunde.example>", "to": "support@example.com", "cc": "Lisa Lang <lisa@kunde.example>",
        "subject": "VPN", "content_type": "text/plain", "body": "Hallo, ich bin Max Mustermann, erreichbar unter +49 170 1234567 oder max@kunde.example.", "created_at": "2026-01-01T10:00:00.000Z", "created_by": "max",
        "attachments": [{"id": 2, "filename": "scan.pdf", "size": 3}]}),
    );
    host.zammad.add_article(
        7,
        json!({"id": 701, "ticket_id": 7, "type": "note", "sender": "Agent", "internal": true, "from": "Julia Agent via Support <support@example.com>", "content_type": "text/html",
        "body": "<p>Call 0170 7654321 <a href=\"tel:01701234567\">now</a></p>", "created_at": "2026-01-02T10:00:00.000Z", "created_by": "julia", "attachments": []}),
    );
    host.zammad.add_article(
        8,
        json!({"id": 800, "ticket_id": 8, "type": "email", "sender": "Customer", "from": "Max Mustermann <max@kunde.example>", "content_type": "text/plain", "body": "hi", "created_at": "2026-11-01T10:00:00.000Z", "attachments": []}),
    );
    let s = settings();
    let state_path = path_of(dir.path(), "Work", VAULT);
    let zone = Zone::utc();
    let r = sync::run(&mut host, &Run { account: "Work", settings: &s, state_path: &state_path, zone: &zone, confirmed: true, manual: false, now: now(), contacts: false, pending: &[] });
    assert_eq!((r.new, r.failed), (2, 0), "{r:?}");
    (host, dir)
}

/// Zammad is gone (or the token is): nothing of it can be asked any more.
fn without_zammad(host: &mut FakeHost) {
    host.zammad = FakeZammad::new();
}

// spec: EXT-102, EXT-058
#[test]
fn ext_102_the_cache_row_has_the_retention_flag_and_the_bytes_of_what_the_add_on_keeps() {
    let (_host, dir) = synced();
    let rows = usage(dir.path());
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].id.as_str(), rows[0].retention), ("tickets", true));
    assert!(rows[0].bytes > 0);
    assert_eq!(usage(test_dir::TestDir::new("zammad-retention-none").path())[0].bytes, 0, "nothing kept, the row is still there: the cleanup runs per account");
}

// spec: ZAM-046
#[test]
fn zam_046_a_note_is_due_when_its_ticket_is_older_than_the_limit_and_an_anonymized_one_is_not_anonymized_again() {
    let cutoff = parse_iso_utc("2026-06-01T00:00:00Z").unwrap();
    let c = |updated: Option<&str>, anonymized: bool| Candidate { id: 1, updated: updated.and_then(parse_iso_utc), anonymized };
    for action in [PruneAction::Delete, PruneAction::Anonymize] {
        assert!(c(Some("2026-05-31T23:59:59Z"), false).due(cutoff, &action));
        assert!(!c(Some("2026-06-01T00:00:00Z"), false).due(cutoff, &action), "the limit itself is kept");
        assert!(!c(None, false).due(cutoff, &action), "a note without a readable date is never touched");
    }
    assert!(c(Some("2026-01-01T00:00:00Z"), true).due(cutoff, &PruneAction::Delete), "an anonymized note can still be deleted");
    assert!(!c(Some("2026-01-01T00:00:00Z"), true).due(cutoff, &PruneAction::Anonymize));
}

// spec: ZAM-047, EXT-102
#[test]
fn zam_047_delete_asks_the_host_to_trash_the_old_note_retires_its_id_and_drops_what_is_kept_of_its_people() {
    let (mut host, dir) = synced();
    without_zammad(&mut host);
    let s = settings();
    let done = prune(&mut host, dir.path(), &job(&s, &PruneAction::Delete)).unwrap();
    assert_eq!(done, Pruned { retired: 1, first_error: None });
    assert_eq!(host.retired.len(), 1, "only the old note");
    let r = &host.retired[0];
    assert_eq!((r.account.as_str(), r.id.as_str(), &r.mode), ("Work", "7", &RetireMode::Trash));
    assert!(r.text.is_none() && r.replace_pairs.is_empty(), "trash carries nothing else");
    assert_eq!(host.notes.len(), 1, "the host trashed the note, so it is no longer listed");
    let state = path_of(dir.path(), "Work", VAULT);
    assert_eq!(Retired::load(&retired_path(&state)).ids.into_iter().collect::<Vec<_>>(), [7], "no run fetches it again (ZAM-049)");
    assert_eq!(PeopleStore::load(&people_path(&state)).tickets.keys().collect::<Vec<_>>(), ["8"], "the people of a retired ticket go with it");
    assert!(host.zammad.requests().is_empty(), "a delete reads nothing from Zammad");
    // the same again finds nothing due
    assert_eq!(prune(&mut host, dir.path(), &job(&s, &PruneAction::Delete)).unwrap().retired, 0);
}

// spec: ZAM-046
#[test]
fn zam_046_nothing_older_than_the_limit_asks_nothing_and_an_unsupported_action_is_refused() {
    let (mut host, dir) = synced();
    let s = settings();
    let long = Prune { months: 120, ..job(&s, &PruneAction::Delete) };
    let done = prune(&mut host, dir.path(), &long).unwrap();
    assert_eq!((done.retired, host.retired.len()), (0, 0));
    assert!(prune(&mut host, dir.path(), &job(&s, &PruneAction::Other("shred".into()))).unwrap_err().contains("shred"));
    assert!(host.retired.is_empty());
}

// spec: ZAM-048, ZAM-049, EXT-102
#[test]
fn zam_048_anonymize_works_offline_from_what_the_sync_kept_of_the_people_and_asks_for_the_keys_and_the_pairs() {
    let (mut host, dir) = synced();
    without_zammad(&mut host);
    let s = settings();
    let done = prune(&mut host, dir.path(), &job(&s, &PruneAction::Anonymize)).unwrap();
    assert_eq!(done, Pruned { retired: 1, first_error: None });
    assert!(host.zammad.requests().is_empty(), "Zammad is not asked: the sync kept what the retention needs");
    let r = &host.retired[0];
    assert_eq!((r.id.as_str(), &r.mode), ("7", &RetireMode::Replace));
    let salt = host.state["salt"].as_str().unwrap().to_string();
    assert_eq!(salt.len(), 32, "made once and kept by the host in the vault's state (EXT-103)");
    let ps = |v: &str| pseudonym(&salt, v);
    let p = r.text.as_ref().unwrap();
    let key = |k: &str| p.keys.iter().find(|x| x.key == k).map(|x| &x.value);
    assert_eq!(key("owner"), Some(&KeyValue::Text(ps("Julia Agent"))));
    assert_eq!(key("customer"), Some(&KeyValue::Text(ps("Max Mustermann"))));
    assert_eq!(key("people"), Some(&KeyValue::List(vec![ps("Max Mustermann"), ps("Julia Agent")])));
    assert_eq!(key("title"), Some(&KeyValue::Text("Ticket 7 about printers".into())));
    assert_eq!(key(ANONYMIZED), Some(&KeyValue::Text("2026-11-28".into())), "the mark: the sync never touches the note again");
    for kept in ["zammad-id", "zammad-account", "zammad-queries", "zammad-updated-at", "number", "state", "created"] {
        assert!(key(kept).is_none(), "{kept} is the note's own: a key that is not named keeps its value");
    }
    assert!(p.name.is_empty() && p.month.is_empty() && p.files.is_empty() && p.too_big.is_empty() && p.late_keys.is_empty());
    assert!(p.sections.is_empty(), "the texts of the articles are not kept: the pairs go over the whole note");
    // the pairs: the names, the links to them, the addresses and the phone numbers as they are written, longest first
    let from: Vec<&str> = r.replace_pairs.iter().map(|p| p[0].as_str()).collect();
    for want in ["Max Mustermann", "[[Max Mustermann]]", "Julia Agent", "Lisa Lang", "Support", "max@kunde.example", "lisa@kunde.example", "support@example.com", "+49 170 1234567", "0170 7654321"] {
        assert!(from.contains(&want), "{want} in {from:?}");
    }
    assert!(!from.contains(&"01701234567"), "an address of a link in HTML is no phone number in its text");
    assert!(r.replace_pairs.contains(&["Max Mustermann".into(), ps("Max Mustermann")]) && r.replace_pairs.contains(&["+49 170 1234567".into(), ps("491701234567")]), "{:?}", r.replace_pairs);
    assert!(r.replace_pairs.windows(2).all(|w| w[0][0].chars().count() >= w[1][0].chars().count()), "longest first: {from:?}");
    // what is kept of the ticket's people goes; the note now says it is anonymized: a second run asks for nothing, the pseudonyms stay
    let state = path_of(dir.path(), "Work", VAULT);
    assert_eq!(PeopleStore::load(&people_path(&state)).tickets.keys().collect::<Vec<_>>(), ["8"]);
    assert!(host.note(7).is_some());
    assert_eq!(prune(&mut host, dir.path(), &job(&s, &PruneAction::Anonymize)).unwrap().retired, 0);
    assert_eq!(host.state["salt"].as_str().unwrap(), salt);
    assert!(host.retired.len() == 1 && !Retired::load(&retired_path(&state)).ids.contains(&7), "an anonymized ticket is not retired: the sync still knows it");
}

// spec: ZAM-048
#[test]
fn zam_048_the_sync_keeps_the_people_of_each_ticket_it_fetched_and_a_changed_ticket_replaces_its_entry() {
    let (mut host, dir) = synced();
    let state = path_of(dir.path(), "Work", VAULT);
    let store = PeopleStore::load(&people_path(&state));
    assert_eq!(store.tickets.keys().collect::<Vec<_>>(), ["7", "8"]);
    let k = &store.tickets["7"];
    assert_eq!((k.title.as_str(), k.owner.as_str(), k.customer.as_str()), ("Ticket 7 about printers", "Julia Agent", "Max Mustermann"));
    assert_eq!(k.names, ["Julia Agent", "Lisa Lang", "Max Mustermann", "Support"]);
    assert_eq!(k.addresses, ["lisa@kunde.example", "max@kunde.example", "support@example.com"]);
    assert_eq!(k.phones, ["+49 170 1234567", "0170 7654321"]);
    // a ticket that changes in Zammad: a new person writes, the entry follows
    host.zammad.add_article(8, json!({"id": 801, "ticket_id": 8, "type": "email", "sender": "Customer", "from": "Erika Muster <erika@x.example>", "content_type": "text/plain", "body": "Rueckruf 030 1234567", "created_at": "2026-11-02T10:00:00.000Z", "attachments": []}));
    host.zammad.tickets[1]["updated_at"] = json!("2026-11-28T09:00:00.000Z");
    let s = settings();
    let zone = Zone::utc();
    sync::run(&mut host, &Run { account: "Work", settings: &s, state_path: &state, zone: &zone, confirmed: true, manual: false, now: now(), contacts: false, pending: &[] });
    let store = PeopleStore::load(&people_path(&state));
    assert_eq!(store.tickets["8"].names, ["Erika Muster", "Julia Agent", "Max Mustermann"]);
    assert_eq!(store.tickets["8"].phones, ["030 1234567"]);
    assert_eq!(store.tickets["7"], k.clone(), "the ticket that did not change keeps its entry");
    assert!(AccountState::load(&state).queries["all"].seeded);
}

// spec: ZAM-048
#[test]
fn zam_048_a_ticket_synced_before_the_add_on_kept_its_people_is_asked_for_in_zammad_once() {
    let (mut host, dir) = synced();
    let state = path_of(dir.path(), "Work", VAULT);
    PeopleStore::default().save(&people_path(&state)).unwrap();
    let s = settings();
    let done = prune(&mut host, dir.path(), &job(&s, &PruneAction::Anonymize)).unwrap();
    assert_eq!(done.retired, 1, "{done:?}");
    let r = &host.retired[0];
    assert!(r.replace_pairs.iter().any(|p| p[0] == "Max Mustermann") && r.replace_pairs.iter().any(|p| p[0] == "0170 7654321"), "{:?}", r.replace_pairs);
    assert!(host.zammad.requests().iter().any(|q| q.contains("tickets/7")), "{:?}", host.zammad.requests());
    // and when Zammad no longer has it, or there is no address to ask: no person's text is guessed at, the note is left as it is
    let (mut host, dir) = synced();
    PeopleStore::default().save(&people_path(&path_of(dir.path(), "Work", VAULT))).unwrap();
    host.zammad.removed.insert(7);
    let done = prune(&mut host, dir.path(), &job(&s, &PruneAction::Anonymize)).unwrap();
    assert_eq!(done.retired, 0);
    assert!(done.first_error.as_deref().is_some_and(|e| e.starts_with("Ticket 7:") && e.contains("could not be read in Zammad")), "{done:?}");
    assert!(host.retired.is_empty());
    let none = AccountConfig::default();
    let done = prune(&mut host, dir.path(), &job(&none, &PruneAction::Anonymize)).unwrap();
    assert!(done.first_error.as_deref().is_some_and(|e| e.contains("cannot be asked")), "{done:?}");
    // a delete does not need Zammad: the same ticket is trashed
    assert_eq!(prune(&mut host, dir.path(), &job(&s, &PruneAction::Delete)).unwrap().retired, 1);
}

fn article(from: &str, to: &str, cc: &str, body: &str) -> Article {
    Article {
        id: 1,
        sender: String::new(),
        kind: String::new(),
        from: from.into(),
        to: to.into(),
        cc: cc.into(),
        subject: String::new(),
        created_by: String::new(),
        created_by_id: None,
        internal: false,
        content_type: "text/plain".into(),
        body: body.into(),
        created_at: String::new(),
        attachments: vec![],
    }
}

// spec: ZAM-048
#[test]
fn zam_048_what_the_scan_keeps_follows_what_the_sync_could_read_and_never_a_text_of_an_article() {
    let ticket = Ticket { id: 7, number: "10007".into(), title: "Drucker".into(), state: "open".into(), updated_at: String::new(), raw: json!({"id": 7}) };
    let articles = vec![article("Max Mustermann <max@kunde.example>", "", "", "Ruf 0170 1234567 an Max Mustermann")];
    let first = scan_people(&ticket, &articles, &Some(Some("Julia Agent".into())), &Some(Some("Max Mustermann".into())), None);
    assert_eq!((first.owner.as_str(), first.customer.as_str()), ("Julia Agent", "Max Mustermann"));
    assert_eq!((first.phones.as_slice(), first.addresses.as_slice()), (["0170 1234567".to_string()].as_slice(), ["max@kunde.example".to_string()].as_slice()));
    // a name the token could not read keeps what the entry had; no person is an empty name
    let kept = scan_people(&ticket, &articles, &None, &Some(None), Some(&first));
    assert_eq!((kept.owner.as_str(), kept.customer.as_str()), ("Julia Agent", ""));
    assert!(!serde_json::to_string(&first).unwrap().contains("Ruf "), "no body text is kept, only what is to be replaced");
}

// spec: ZAM-047
#[test]
fn zam_047_an_error_of_the_host_for_one_note_is_kept_and_the_others_are_still_tried() {
    let (mut host, dir) = synced();
    host.add_note("Work", 9, "2026-02-01T00:00:00.000Z", &["all"]);
    host.refuse.insert("vault/retire".into(), shale_source_protocol::framing::RpcError::new(shale_source_protocol::framing::INTERNAL_ERROR, "the trash is full"));
    let s = settings();
    let done = prune(&mut host, dir.path(), &job(&s, &PruneAction::Delete)).unwrap();
    assert_eq!(done.retired, 0);
    assert_eq!(done.first_error.as_deref(), Some("Ticket 7: the trash is full"), "the first error, after every note was tried");
    assert!(Retired::load(&retired_path(&path_of(dir.path(), "Work", VAULT))).ids.is_empty(), "what the host did not do is not retired");
    assert_eq!(PeopleStore::load(&people_path(&path_of(dir.path(), "Work", VAULT))).tickets.len(), 2, "and the people stay");
}

// spec: ZAM-048
#[test]
fn zam_048_a_pseudonym_is_stable_for_one_salt_ignores_case_and_spaces_and_differs_between_salts_and_values() {
    let p = pseudonym("salt-a", "Max Mustermann");
    assert_eq!(p, pseudonym("salt-a", "Max Mustermann"));
    assert_eq!(p, pseudonym("salt-a", "  max mustermann "));
    assert_ne!(p, pseudonym("salt-b", "Max Mustermann"));
    assert_ne!(p, pseudonym("salt-a", "Erika Muster"));
    assert!(p.starts_with("Person-") && p.len() == "Person-".len() + 6 && p["Person-".len()..].chars().all(|c| c.is_ascii_hexdigit()));
}

// spec: ZAM-048
#[test]
fn zam_048_an_address_is_replaced_bare_in_angle_brackets_and_quoted_and_a_lone_at_sign_stays() {
    let p = pseudonym("s", "max@kunde.example");
    let mut f = found();
    assert_eq!(replace_addresses("mail max@kunde.example now", "s", &mut f), format!("mail {p} now"));
    assert_eq!(replace_addresses("Max <max@kunde.example>", "s", &mut f), format!("Max <{p}>"));
    assert_eq!(replace_addresses("from: \"Max Mustermann <Max@Kunde.example>\"", "s", &mut f), format!("from: \"Max Mustermann <{p}>\""), "the case of the address does not matter");
    assert_eq!(replace_addresses("a. user.name+tag@sub.host.example, ok", "s", &mut found()).matches("Person-").count(), 1);
    assert_eq!(f.into_iter().collect::<Vec<_>>(), ["Max@Kunde.example", "max@kunde.example"], "what was replaced is kept for the pairs");
    // nothing to replace: an @ with no host, a handle without a dot, a trailing dot of a sentence
    assert_eq!(replace_addresses("meet @ noon, @alice and a@b", "s", &mut found()), "meet @ noon, @alice and a@b");
    assert_eq!(replace_addresses("write max@kunde.example.", "s", &mut found()), format!("write {p}."));
}

// spec: ZAM-048
#[test]
fn zam_048_a_phone_number_is_replaced_in_its_formats_and_a_date_a_ticket_number_and_a_short_number_stay() {
    for number in ["+49 170 1234567", "0170 1234567", "+49-30-123 456 78", "0049 30 1234567"] {
        let line = format!("Call {number} today");
        let mut f = found();
        let out = replace_phones(&line, "s", &mut f);
        assert!(out.starts_with("Call Person-") && out.ends_with(" today"), "{number}: {out}");
        assert_eq!(f.into_iter().collect::<Vec<_>>(), [number.to_string()], "the number as it was written");
    }
    for stays in ["on 2026-11-20 at 10:15", "ticket 20260001 is open", "room 0815, floor 3", "version 1.2.3456789", "12345678 items"] {
        assert_eq!(replace_phones(stays, "s", &mut found()), stays);
    }
    // the same number is the same pseudonym, however it is spaced
    assert_eq!(replace_phones("+49 170 1234567", "s", &mut found()), replace_phones("+49 170 1234567", "s", &mut found()));
    assert_eq!(replace_phones("+49 170 1234567", "s", &mut found()), pseudonym("s", "491701234567"));
}

// spec: ZAM-048, ZAM-087
#[test]
fn zam_048_a_phone_number_in_html_is_replaced_in_its_text_and_never_inside_a_tag() {
    let mut f = found();
    let html = "<a href=\"tel:0170 1234567\" title=\"+49 170 1234567\">0170 1234567</a> and <b>0170 1234567";
    let out = replace_phones_in(html, &BodyKind::Html, "s", &mut f);
    let p = pseudonym("s", "01701234567");
    assert_eq!(out, format!("<a href=\"tel:0170 1234567\" title=\"+49 170 1234567\">{p}</a> and <b>{p}"));
    assert_eq!(replace_phones_in("a <b", &BodyKind::Html, "s", &mut f), "a <b", "an unclosed tag is left as it is");
    assert_eq!(replace_phones_in("<b>0170 1234567", &BodyKind::Text, "s", &mut f), format!("<b>{p}"), "a plain text has no tags");
}

// spec: ZAM-048
#[test]
fn zam_048_the_known_names_come_from_the_people_and_the_article_headers_and_a_ticket_without_people_has_none() {
    assert!(known_names(&[], &[]).is_empty());
    let article = |from: &str, to: &str, cc: &str| Article {
        id: 1,
        sender: String::new(),
        kind: String::new(),
        from: from.into(),
        to: to.into(),
        cc: cc.into(),
        subject: String::new(),
        created_by: String::new(),
        created_by_id: None,
        internal: false,
        content_type: String::new(),
        body: String::new(),
        created_at: String::new(),
        attachments: vec![],
    };
    let a = article("\"Erika Muster via Support <e@x.example>\"", "support@example.com", "\"Tom Cc <t@x.example>\", plain@x.example");
    let people = ["Julia Agent".to_string(), "Max Mustermann".to_string(), "Ed".to_string(), "max@x.example".to_string()];
    let names: Vec<String> = known_names(&people, &[a]).into_iter().collect();
    assert_eq!(names, ["Erika Muster", "Julia Agent", "Max Mustermann", "Support", "Tom Cc"], "a name under three letters and a bare address are no names");
}

// spec: ZAM-048, ZAM-087
#[test]
fn zam_048_a_name_is_replaced_longest_first_so_a_long_name_is_not_cut_by_a_short_one_inside_it() {
    let mut anon = Anon { salt: "s", names: vec!["Max Mustermann".into(), "Max".into()], addresses: BTreeSet::new(), phones: BTreeSet::new() };
    assert_eq!(anon.text("Max Mustermann and Max"), format!("{} and {}", pseudonym("s", "Max Mustermann"), pseudonym("s", "Max")));
    let pairs = anon.pairs();
    assert_eq!(pairs[0][0], "[[Max Mustermann]]", "a link first, then the name, then the shorter name");
    assert!(pairs.iter().position(|p| p[0] == "Max Mustermann").unwrap() < pairs.iter().position(|p| p[0] == "Max").unwrap());
}

// spec: EXT-102
#[test]
fn ext_102_a_note_the_host_lists_without_a_date_or_an_id_is_no_candidate() {
    let mut host = FakeHost::new();
    host.add_note("Work", 1, "2026-01-01T00:00:00.000Z", &[]);
    host.add_note("Work", 2, "not a date", &[]);
    host.notes.push(ListedNote { keys: vec![], created: None, modified: None });
    let c = candidates(&mut host, "Work").unwrap();
    assert_eq!(c.iter().map(|c| (c.id, c.updated.is_some(), c.anonymized)).collect::<Vec<_>>(), [(1, true, false), (2, false, false)]);
}

/// Two tickets synced with contacts (ZAM-061): 7 is old, owned by Julia (7) for Max (5); 8 is recent, owned by Lena (9) for Max.
fn synced_with_contacts() -> (FakeHost, test_dir::TestDir) {
    let dir = test_dir::TestDir::new("zammad-retention-contacts");
    let mut host = FakeHost::new();
    for (id, updated, owner) in [(7, "2026-01-01T00:00:00.000Z", 7), (8, "2026-11-01T00:00:00.000Z", 9)] {
        host.zammad.add_ticket(id, &format!("Ticket {id}"), "open", updated, &[]);
        let t = host.zammad.tickets.iter_mut().find(|t| t["id"] == id).unwrap();
        t["owner_id"] = json!(owner);
        t["customer_id"] = json!(5);
        t["created_at"] = json!(updated);
        host.zammad.add_article(
            id,
            json!({"id": id * 100, "ticket_id": id, "type": "email", "sender": "Customer", "from": "Max Mustermann <max@kunde.example>", "content_type": "text/plain", "body": "hi", "created_at": updated, "created_by_id": 5, "attachments": []}),
        );
    }
    for (id, first, last) in [(5, "Max", "Mustermann"), (7, "Julia", "Agent"), (9, "Lena", "Neu")] {
        host.zammad.users.insert(id, json!({"id": id, "firstname": first, "lastname": last, "login": first.to_lowercase()}));
    }
    let s = settings();
    let state_path = path_of(dir.path(), "Work", VAULT);
    let zone = Zone::utc();
    let r = sync::run(&mut host, &Run { account: "Work", settings: &s, state_path: &state_path, zone: &zone, confirmed: true, manual: false, now: now(), contacts: true, pending: &[] });
    assert_eq!((r.new, r.contacts, r.failed), (2, 3, 0), "{r:?}");
    (host, dir)
}

fn contact_ids(host: &FakeHost) -> Vec<String> {
    let mut ids: Vec<String> = host.contact_notes.iter().filter_map(|n| n.keys.iter().find(|k| k.key == "zammad-user-id")).map(|k| crate::sync::text_of(&k.value)).collect();
    ids.sort();
    ids
}

// spec: ZAM-048, EXT-112
#[test]
fn zam_048_a_contact_that_no_younger_ticket_names_by_user_id_is_trashed_by_family_and_one_that_a_younger_ticket_names_stays() {
    let s = settings();
    for action in [PruneAction::Delete, PruneAction::Anonymize] {
        let (mut host, dir) = synced_with_contacts();
        without_zammad(&mut host);
        assert_eq!(contact_ids(&host), ["5", "7", "9"]);
        let state = path_of(dir.path(), "Work", VAULT);
        assert_eq!(PeopleStore::load(&people_path(&state)).tickets["7"].users, Some(vec![5, 7]), "the add-on keeps the users each ticket names");
        let done = prune(&mut host, dir.path(), &Prune { contacts: true, ..job(&s, &action) }).unwrap();
        assert_eq!(done, Pruned { retired: 2, first_error: None }, "{action:?}: the old ticket and Julia, whom only it named");
        let by_family: Vec<(Option<&str>, &str, &RetireMode)> = host.retired.iter().map(|r| (r.family.as_deref(), r.id.as_str(), &r.mode)).collect();
        let first = if action == PruneAction::Delete { RetireMode::Trash } else { RetireMode::Replace };
        assert_eq!(by_family, [(None, "7", &first), (Some("contact"), "7", &RetireMode::Trash)], "{action:?}: the contact is trashed with either action");
        assert_eq!(contact_ids(&host), ["5", "9"], "Max is named by the recent ticket, Lena too");
        assert!(host.retired[1].text.is_none() && host.retired[1].replace_pairs.is_empty());
        // the contact is not recorded as retired: the sync writes it again when a ticket names the person again
        assert_eq!(Retired::load(&retired_path(&state)).ids.into_iter().collect::<Vec<_>>(), if action == PruneAction::Delete { vec![7] } else { vec![] });
        // nothing is left to do: the second run asks for nothing more
        let again = host.retired.len();
        assert_eq!(prune(&mut host, dir.path(), &Prune { contacts: true, ..job(&s, &action) }).unwrap().retired, 0, "{action:?}");
        assert_eq!(host.retired.len(), again);
    }
    // a host without the families: the tickets are retired and no contact is asked for
    let (mut host, dir) = synced_with_contacts();
    let mark = host.calls.len();
    let done = prune(&mut host, dir.path(), &job(&s, &PruneAction::Delete)).unwrap();
    assert_eq!((done.retired, contact_ids(&host).len()), (1, 3));
    assert!(host.calls[mark..].iter().all(|(m, p)| m != "vault/list" || p.get("family").is_none()));
    // a ticket that was synced before the add-on kept its users names nobody it knows: no contact goes
    let (mut host, dir) = synced_with_contacts();
    let state = path_of(dir.path(), "Work", VAULT);
    let mut store = PeopleStore::load(&people_path(&state));
    store.tickets.get_mut("8").unwrap().users = None;
    store.save(&people_path(&state)).unwrap();
    let done = prune(&mut host, dir.path(), &Prune { contacts: true, ..job(&s, &PruneAction::Delete) }).unwrap();
    assert_eq!((done.retired, contact_ids(&host).len()), (1, 3), "{done:?}");
    // an anonymized ticket that is recent names no one any more
    let (mut host, dir) = synced_with_contacts();
    let marked = host.notes.iter_mut().find(|n| n.keys.iter().any(|k| k.key == "zammad-id" && k.value == KeyValue::Number(8.into()))).unwrap();
    marked.keys.push(LayoutKey { key: "zammad-anonymized".into(), value: KeyValue::Text("2026-11-02".into()) });
    let done = prune(&mut host, dir.path(), &Prune { contacts: true, ..job(&s, &PruneAction::Delete) }).unwrap();
    assert_eq!(contact_ids(&host), Vec::<String>::new(), "{done:?}: no ticket that is not anonymized names a person any more");
}

// spec: ZAM-048, EXT-117
#[test]
fn zam_048_the_pairs_name_the_people_as_text_and_the_add_on_sends_no_link() {
    let (mut host, dir) = synced_with_contacts();
    without_zammad(&mut host);
    let s = settings();
    let done = prune(&mut host, dir.path(), &Prune { contacts: true, ..job(&s, &PruneAction::Anonymize) }).unwrap();
    assert_eq!(done.first_error, None);
    let r = &host.retired[0];
    assert_eq!((r.family.as_deref(), &r.mode), (None, &RetireMode::Replace));
    let text = r.text.as_ref().unwrap();
    let value = |k: &str| text.keys.iter().find(|x| x.key == k).map(|x| x.value.clone());
    assert!(matches!(value("owner"), Some(KeyValue::Text(t)) if t.starts_with("Person-")), "the owner is a pseudonym, as text");
    assert!(matches!(value("customer"), Some(KeyValue::Text(_))) && matches!(value("people"), Some(KeyValue::List(_))), "the people are text and a list of text, never a link");
    let sent = serde_json::to_string(r).unwrap();
    assert!(!sent.contains("\"type\":\"link\"") && !sent.contains("\"links\"") && !sent.contains("zammad-user-id") && !sent.contains("Zammad-Kontakte"), "no reference and no path of a contact note is sent: {sent}");
    let names: Vec<&str> = r.replace_pairs.iter().map(|p| p[0].as_str()).collect();
    assert!(names.contains(&"Julia Agent") && names.contains(&"Max Mustermann"), "the names are replaced as text: {names:?}");
    assert!(r.replace_pairs.iter().all(|p| !p[0].contains('|') && !p[0].contains("addons/")), "the host turns the links it wrote into their labels before the pairs apply (EXT-117)");
}

// spec: EXT-410
#[test]
fn ext_410_a_cancelled_retention_stops_at_the_next_note_and_keeps_what_it_retired_and_recorded() {
    let (mut host, dir) = synced();
    host.add_note("Work", 9, "2026-02-01T00:00:00.000Z", &["all"]);
    // the host leaves the vault after the first note was retired: `tasks/cancel` is there before the second
    host.cancel_after = Some(("vault/retire".into(), 1));
    let s = settings();
    let done = prune(&mut host, dir.path(), &job(&s, &PruneAction::Delete)).unwrap();
    assert_eq!(done, Pruned { retired: 1, first_error: Some(CANCELLED.to_string()) });
    assert_eq!(host.retired.len(), 1, "the second old note was not asked for");
    assert_eq!(host.retired[0].id, "7");
    let state = path_of(dir.path(), "Work", VAULT);
    assert_eq!(Retired::load(&retired_path(&state)).ids.into_iter().collect::<Vec<_>>(), [7], "what was retired stays recorded");
    assert_eq!(PeopleStore::load(&people_path(&state)).tickets.keys().collect::<Vec<_>>(), ["8"], "and the people of that ticket are gone, as after any run");
    // the next cleanup goes on with the note that was left
    host.cancel_after = None;
    host.cancelled = false;
    let again = prune(&mut host, dir.path(), &job(&s, &PruneAction::Delete)).unwrap();
    assert_eq!((again.retired, again.first_error), (1, None));
    assert_eq!(host.retired.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["7", "9"]);
}
