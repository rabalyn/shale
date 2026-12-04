//! The tests of the decision half of the retention (ZAM-046 to ZAM-049, ZAM-119, ZAM-120, EXT-102, EXT-109): which notes are due, what
//! the add-on asks the host to do with them (`vault/retire` with `trash`, or `replace` with the anonymized owned parts and the pairs),
//! and the pseudonyms. That the host trashes, moves a shared file and merges has its own tests; the add-on has no path into the vault.

use super::*;
use crate::account::AccountConfig;
use crate::clock::parse_iso_utc;
use crate::fake_host::FakeHost;
use crate::state::Accounts;
use serde_json::json;
use shale_source_protocol::{ListedNote, RetireMode};

fn found() -> BTreeSet<String> {
    BTreeSet::new()
}

fn now() -> i64 {
    parse_iso_utc("2026-11-28T18:00:00Z").unwrap()
}

const VAULT: &str = "9f2c4a1b07";

/// A fake host with the account `Work` served, an old and a recent note, and the ticket of the old one in Zammad.
fn rig() -> (FakeHost, test_dir::TestDir) {
    let dir = test_dir::TestDir::new("zammad-retention");
    let settings = AccountConfig { url: "http://127.0.0.1:3000".into(), ..AccountConfig::default() };
    Accounts::remember(dir.path(), "Work", &settings, VAULT).unwrap();
    let mut host = FakeHost::new();
    host.add_note("Work", 7, "2026-01-01T00:00:00.000Z", &["all"]);
    host.add_note("Work", 8, "2026-11-01T00:00:00.000Z", &["all"]);
    host.zammad.add_ticket(7, "Ticket 7 about printers", "closed", "2026-01-01T00:00:00.000Z", &[]);
    let t = &mut host.zammad.tickets[0];
    t["owner_id"] = json!(7);
    t["customer_id"] = json!(5);
    t["created_at"] = json!("2026-01-01T10:00:00.000Z");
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
    (host, dir)
}

// spec: EXT-102
#[test]
fn ext_102_the_cache_row_of_an_account_has_the_retention_flag_and_the_id_names_the_account() {
    let (_host, dir) = rig();
    let rows = usage(dir.path());
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].id.as_str(), rows[0].retention), ("tickets:Work", true));
    assert_eq!(account_of_cache("tickets:Work"), Some("Work"));
    assert_eq!((account_of_cache("tickets:"), account_of_cache("other:Work"), account_of_cache("Work")), (None, None, None));
    assert!(usage(test_dir::TestDir::new("zammad-retention-none").path()).is_empty(), "no account served, no row");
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
fn zam_047_delete_asks_the_host_to_trash_the_old_note_and_retires_its_id_here() {
    let (mut host, dir) = rig();
    let done = prune(&mut host, dir.path(), "tickets:Work", 6, &PruneAction::Delete, now()).unwrap();
    assert_eq!(done, Pruned { retired: 1, first_error: None });
    assert_eq!(host.retired.len(), 1, "only the old note");
    let r = &host.retired[0];
    assert_eq!((r.account.as_str(), r.id.as_str(), &r.mode), ("Work", "7", &RetireMode::Trash));
    assert!(r.text.is_none() && r.replace_pairs.is_empty(), "trash carries nothing else");
    assert_eq!(host.notes.len(), 1, "the host trashed the note, so it is no longer listed");
    let retired = Retired::load(&retired_path(&path_of(dir.path(), "Work", VAULT)));
    assert_eq!(retired.ids.into_iter().collect::<Vec<_>>(), [7], "no run fetches it again (ZAM-049)");
    assert!(host.zammad.requests().is_empty(), "a delete reads nothing from Zammad");
    // the same again finds nothing due
    assert_eq!(prune(&mut host, dir.path(), "tickets:Work", 6, &PruneAction::Delete, now()).unwrap().retired, 0);
}

// spec: ZAM-046
#[test]
fn zam_046_nothing_older_than_the_limit_asks_nothing_and_an_unknown_cache_account_or_action_is_refused() {
    let (mut host, dir) = rig();
    let done = prune(&mut host, dir.path(), "tickets:Work", 120, &PruneAction::Delete, now()).unwrap();
    assert_eq!((done.retired, host.retired.len()), (0, 0));
    assert!(prune(&mut host, dir.path(), "tickets:Nobody", 6, &PruneAction::Delete, now()).unwrap_err().contains("has not served"));
    assert!(prune(&mut host, dir.path(), "nothing", 6, &PruneAction::Delete, now()).unwrap_err().contains("not a cache"));
    assert!(prune(&mut host, dir.path(), "tickets:Work", 6, &PruneAction::Other("shred".into()), now()).unwrap_err().contains("shred"));
    assert!(host.retired.is_empty());
}

// spec: ZAM-048, EXT-102
#[test]
fn zam_048_anonymize_asks_for_the_owned_parts_without_the_people_and_the_pairs_for_the_rest_of_the_note() {
    let (mut host, dir) = rig();
    let done = prune(&mut host, dir.path(), "tickets:Work", 6, &PruneAction::Anonymize, now()).unwrap();
    assert_eq!(done, Pruned { retired: 1, first_error: None });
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
    assert_eq!(key(ANONYMIZED), Some(&KeyValue::Text("2026-11-28".into())), "the mark: the sync never touches the note again");
    for kept in ["zammad-id", "zammad-account", "zammad-queries", "zammad-updated-at", "number", "state", "created"] {
        assert!(key(kept).is_none(), "{kept} is the note's own: a key that is not named keeps its value");
    }
    assert!(p.name.is_empty() && p.month.is_empty() && p.files.is_empty() && p.too_big.is_empty() && p.late_keys.is_empty());
    // the sections: headings, blocks and bodies without a name, an address or a number; no files, no `attachments` line
    let s = &p.sections[0];
    assert_eq!(s.id, "700");
    assert_eq!(s.heading, format!("{}, 2026-01-01 10:00, mail", ps("Max Mustermann")));
    assert_eq!(s.block[0], "id: 700");
    assert!(s.block.iter().all(|l| !l.starts_with("attachments:") && !l.contains("Mustermann") && !l.contains("@kunde") && !l.contains("Lisa Lang")), "{:?}", s.block);
    assert!(s.block.contains(&format!("from: {} <{}>", ps("Max Mustermann"), ps("max@kunde.example"))), "{:?}", s.block);
    assert!(s.block.contains(&format!("to: {}", ps("support@example.com"))), "{:?}", s.block);
    assert_eq!(s.body.text, format!("Hallo, ich bin {}, erreichbar unter {} oder {}.", ps("Max Mustermann"), ps("491701234567"), ps("max@kunde.example")));
    // an HTML body: the text is changed, a tag and its address stay as they were
    let html = &p.sections[1].body;
    assert_eq!(html.kind, shale_source_protocol::BodyKind::Html);
    assert_eq!(html.text, format!("<p>Call {} <a href=\"tel:01701234567\">now</a></p>", ps("01707654321")));
    // the pairs for the person's part and anything outside the owned sections, longest first
    let from: Vec<&str> = r.replace_pairs.iter().map(|p| p[0].as_str()).collect();
    for want in ["Max Mustermann", "[[Max Mustermann]]", "Julia Agent", "Lisa Lang", "max@kunde.example", "lisa@kunde.example", "support@example.com", "+49 170 1234567", "0170 7654321"] {
        assert!(from.contains(&want), "{want} in {from:?}");
    }
    assert!(r.replace_pairs.contains(&["Max Mustermann".into(), ps("Max Mustermann")]) && r.replace_pairs.contains(&["+49 170 1234567".into(), ps("491701234567")]), "{:?}", r.replace_pairs);
    assert!(r.replace_pairs.windows(2).all(|w| w[0][0].chars().count() >= w[1][0].chars().count()), "longest first: {from:?}");
    // the note now says it is anonymized: a second run asks for nothing, and the same person has the same pseudonym
    assert!(host.note(7).is_some());
    let again = prune(&mut host, dir.path(), "tickets:Work", 6, &PruneAction::Anonymize, now()).unwrap();
    assert_eq!(again.retired, 0);
    assert_eq!(host.state["salt"].as_str().unwrap(), salt);
    assert!(host.retired.len() == 1 && !Retired::load(&retired_path(&path_of(dir.path(), "Work", VAULT))).ids.contains(&7), "an anonymized ticket is not retired: the sync still knows it");
}

// spec: ZAM-048, ZAM-049
#[test]
fn zam_048_a_ticket_that_zammad_no_longer_has_cannot_be_anonymized_and_its_note_is_left_as_it_is() {
    let (mut host, dir) = rig();
    host.zammad.removed.insert(7);
    let done = prune(&mut host, dir.path(), "tickets:Work", 6, &PruneAction::Anonymize, now()).unwrap();
    assert_eq!(done.retired, 0);
    assert!(done.first_error.as_deref().is_some_and(|e| e.starts_with("Ticket 7:") && e.contains("could not be read in Zammad")), "{done:?}");
    assert!(host.retired.is_empty(), "no person's text is guessed at: nothing is asked of the host");
    // a delete does not need Zammad: the same ticket is trashed
    let done = prune(&mut host, dir.path(), "tickets:Work", 6, &PruneAction::Delete, now()).unwrap();
    assert_eq!(done.retired, 1);
}

// spec: ZAM-047
#[test]
fn zam_047_an_error_of_the_host_for_one_note_is_kept_and_the_others_are_still_retired() {
    let (mut host, dir) = rig();
    host.add_note("Work", 9, "2026-02-01T00:00:00.000Z", &["all"]);
    host.refuse.insert("vault/retire".into(), shale_source_protocol::framing::RpcError::new(shale_source_protocol::framing::INTERNAL_ERROR, "the trash is full"));
    let done = prune(&mut host, dir.path(), "tickets:Work", 6, &PruneAction::Delete, now()).unwrap();
    assert_eq!(done.retired, 0);
    assert_eq!(done.first_error.as_deref(), Some("Ticket 7: the trash is full"), "the first error, after every note was tried");
    assert!(Retired::load(&retired_path(&path_of(dir.path(), "Work", VAULT))).ids.is_empty(), "what the host did not do is not retired");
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
