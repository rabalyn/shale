//! The tests of what a sync keeps (ZAM-031, ZAM-047, ZAM-048, ZAM-085, ZAM-125, EXT-103, EXT-109, EXT-485): the three documents, over the
//! pretend host.

use super::*;
use shale_addon_sdk::testing::FakeHost;
use shale_source_protocol::methods;
use serde_json::json;

const VAULT: &str = "9f2c4a1b07";

fn load<T: Document>(host: &mut FakeHost) -> Stored<T> {
    Stored::load(host, "Work", VAULT).unwrap()
}

/// The `set` and `remove` keys of every write since `from`.
fn writes(host: &FakeHost, from: usize) -> Vec<(Vec<String>, Vec<String>)> {
    let keys = |v: &Value| v.as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default();
    host.calls[from..]
        .iter()
        .filter(|(m, p)| m == methods::DEVICE_STATE && p["op"] == "write")
        .map(|(_, p)| (keys(&p["set"]), p["remove"].as_array().map(|a| a.iter().filter_map(|k| k.as_str().map(str::to_string)).collect()).unwrap_or_default()))
        .collect()
}

fn people(n: usize) -> PeopleStore {
    PeopleStore { tickets: (0..n).map(|i| (i.to_string(), TicketPeople { title: format!("t{i}"), ..TicketPeople::default() })).collect() }
}

// spec: ZAM-031
#[test]
fn zam_031_the_cursor_and_the_sync_points_are_saved_and_read_back_and_a_missing_document_is_a_seed() {
    let mut host = FakeHost::new();
    let mut s = load::<AccountState>(&mut host);
    assert_eq!(s.value, AccountState::default(), "no document: nothing is seeded");
    s.value.queries.insert("vpn".into(), QueryState { seeded: false, last_id: 120, ..QueryState::default() });
    s.value.queries.insert("all".into(), QueryState { seeded: true, last_ok: 1_795_000_000, ..QueryState::default() });
    s.save(&mut host).unwrap();
    assert_eq!(load::<AccountState>(&mut host).value, s.value);
}

// spec: ZAM-125
#[test]
fn zam_125_the_text_and_the_reach_of_a_query_are_saved_and_an_old_state_has_none() {
    let mut host = FakeHost::new();
    let mut s = load::<AccountState>(&mut host);
    s.value.queries.insert("all".into(), QueryState { seeded: true, last_ok: 7, text: Some("tags:vpn".into()), from: 1_790_000_000, ..QueryState::default() });
    s.save(&mut host).unwrap();
    assert_eq!(load::<AccountState>(&mut host).value, s.value, "the text and the reach are kept");
    // the state of the versions before: no text, no reach
    let old = json!({"queries": {"all": {"seeded": true, "last_id": 0, "last_ok": 7}}});
    host.documents.insert((Some("Work".into()), Some(VAULT.into()), CURSORS.into()), [("state".to_string(), old)].into());
    let old = &load::<AccountState>(&mut host).value.queries["all"];
    assert_eq!((old.text.as_deref(), old.from, old.last_ok), (None, 0, 7));
}

// spec: ZAM-047
#[test]
fn zam_047_the_retired_ids_are_saved_and_read_back() {
    let mut host = FakeHost::new();
    let mut r = load::<Retired>(&mut host);
    assert!(r.value.ids.is_empty());
    r.value.ids.extend([9, 3]);
    r.save(&mut host).unwrap();
    assert_eq!(load::<Retired>(&mut host).value, r.value);
    r.value.ids.remove(&3);
    r.save(&mut host).unwrap();
    assert_eq!(load::<Retired>(&mut host).value.ids, [9].into());
}

// spec: ZAM-048
#[test]
fn zam_048_the_people_of_the_tickets_are_saved_and_read_back_and_a_ticket_longer_than_one_entry_comes_back_whole() {
    let mut host = FakeHost::new();
    let mut p = load::<PeopleStore>(&mut host);
    p.value = people(3);
    p.value.tickets.get_mut("1").unwrap().names = vec!["n".repeat(600 * 1024)];
    p.save(&mut host).unwrap();
    assert_eq!(load::<PeopleStore>(&mut host).value, p.value);
    let mut again = load::<PeopleStore>(&mut host);
    again.value.tickets.remove("1");
    again.save(&mut host).unwrap();
    let kept = &host.documents[&(Some("Work".into()), Some(VAULT.into()), PEOPLE.into())];
    assert_eq!(kept.len(), 2, "the parts of the ticket that went are gone: {:?}", kept.keys());
}

// spec: ZAM-085, EXT-103
#[test]
fn zam_085_the_state_is_kept_per_account_and_vault_and_names_no_path() {
    let mut host = FakeHost::new();
    let mut a = load::<Retired>(&mut host);
    a.value.ids.insert(1);
    a.save(&mut host).unwrap();
    assert!(Stored::<Retired>::load(&mut host, "Work", "other").unwrap().value.ids.is_empty());
    assert!(Stored::<Retired>::load(&mut host, "Home", VAULT).unwrap().value.ids.is_empty());
    for (_, params) in host.calls.iter().filter(|(m, _)| m == methods::DEVICE_STATE) {
        assert_eq!((params["account"].as_str().is_some(), params["vault"].as_str().is_some()), (true, true), "{params}");
        assert!(params.get("path").is_none());
    }
}

// spec: EXT-485
#[test]
fn ext_485_a_save_writes_only_what_changed() {
    let mut host = FakeHost::new();
    let mut p = load::<PeopleStore>(&mut host);
    p.value = people(3);
    p.save(&mut host).unwrap();
    let from = host.calls.len();
    p.save(&mut host).unwrap();
    assert!(writes(&host, from).is_empty(), "nothing changed, nothing is written");
    p.value.tickets.get_mut("2").unwrap().title = "new".into();
    p.value.tickets.remove("0");
    p.save(&mut host).unwrap();
    assert_eq!(writes(&host, from), [(vec!["2".to_string()], vec!["0".to_string()])]);
}

// spec: EXT-485
#[test]
fn ext_485_a_large_save_comes_in_writes_below_a_line_with_the_parts_before_their_heads() {
    let mut host = FakeHost::new();
    let mut p = load::<PeopleStore>(&mut host);
    p.value = people(25_000);
    p.value.tickets.get_mut("7").unwrap().names = vec!["n".repeat(900 * 1024)];
    let from = host.calls.len();
    p.save(&mut host).unwrap();
    for (m, params) in &host.calls[from..] {
        assert!(m != methods::DEVICE_STATE || params.to_string().len() < shale_source_protocol::framing::MAX_LINE);
    }
    let all = writes(&host, from);
    assert!(all.len() > 2 && all.iter().all(|(set, remove)| set.len() + remove.len() <= MAX_STATE_CHANGES));
    let keys: Vec<&String> = all.iter().flat_map(|(set, _)| set).collect();
    let head = keys.iter().position(|k| *k == "7").unwrap();
    assert!(keys.iter().enumerate().filter(|(_, k)| k.starts_with("7#")).all(|(i, _)| i < head), "a stop never leaves a head without its parts");
    assert_eq!(load::<PeopleStore>(&mut host).value, p.value);
}

// spec: ZAM-047, EXT-488, EXT-288
#[test]
fn zam_047_a_document_that_cannot_be_understood_is_an_error_and_never_read_as_empty() {
    let mut host = FakeHost::new();
    host.documents.insert((Some("Work".into()), Some(VAULT.into()), RETIRED.into()), [("not a number".to_string(), json!(true))].into());
    let from = host.calls.len();
    let why = Stored::<Retired>::load(&mut host, "Work", VAULT).err().expect("an error");
    assert!(why.contains("the retired tickets"), "{why}");
    assert!(writes(&host, from).is_empty());
}

// spec: ZAM-047, EXT-485
#[test]
fn zam_047_a_save_that_fails_says_so_and_the_next_one_writes_the_same_again() {
    let mut host = FakeHost::new();
    let mut r = load::<Retired>(&mut host);
    r.value.ids.insert(4);
    host.refused_documents = vec![RETIRED.into()];
    let why = r.save(&mut host).unwrap_err();
    assert!(why.contains("could not save the retired tickets"), "{why}");
    host.refused_documents.clear();
    r.save(&mut host).unwrap();
    assert_eq!(load::<Retired>(&mut host).value.ids, [4].into());
}
