use super::cursor::{At, MAX_FIELD_OFFSET, MAX_PAGE, STREAMS};
use super::*;
use crate::fake_server::{account, all_types, FakeNetbox, Fault, URL};
use serde_json::json;
use shale_source_protocol::validate::Validate;
use std::collections::BTreeSet;

/// Only these types chosen.
fn only(paths: &[&str]) -> Value {
    Value::Object(KINDS.iter().map(|k| (k.setting.to_string(), Value::Bool(paths.contains(&k.path)))).collect())
}

/// Every type chosen, and these custom fields.
fn with_fields(names: &[&str]) -> Value {
    let mut values = all_types();
    values["custom_fields"] = names.iter().map(|n| json!({"name": n})).collect::<Vec<_>>().into();
    values
}

/// One page as the host asks for it.
fn page(net: &FakeNetbox, values: &Value, query: &str, cursor: &str) -> LinkSearchAnswer {
    let answer = super::super::run(net, &account(&net.base, values.clone()), query, 20, Some(cursor)).unwrap();
    answer.validate().expect("the answer passes the protocol's checks");
    answer
}

fn titles(answer: &LinkSearchAnswer) -> Vec<&str> {
    answer.hits.iter().map(|h| h.title.as_str()).collect()
}

/// The addresses asked since the `from`th, sorted (four are on their way at once), without the server's `/api/`.
fn asked_since(net: &FakeNetbox, from: usize) -> Vec<String> {
    let mut urls: Vec<String> = net.urls()[from..].iter().map(|u| u.strip_prefix(&format!("{URL}/api/")).unwrap().to_string()).collect();
    urls.sort();
    urls
}

/// The words of the list requests, look-ups left out, each once.
fn words_asked(net: &FakeNetbox) -> BTreeSet<String> {
    let lists = net.urls().into_iter().filter(|u| !u.ends_with("&fields=id,name"));
    lists.map(|u| u.split_once("?q=").unwrap().1.split('&').next().unwrap().to_string()).collect()
}

fn lookup(word: &str) -> String {
    format!("dcim/sites/?q={word}&limit=20&fields=id,name")
}

fn list(path: &str, word: &str, sites: &str) -> String {
    let kind = KINDS.iter().find(|k| k.path == path).unwrap();
    let url = if path == "virtualization/virtual-machines" { "" } else { ",display_url" };
    format!("{path}/?q={word}&limit=25{sites}&fields={}{url}", kind.card_fields)
}

fn site(net: &mut FakeNetbox, id: u64, name: &str) {
    net.put("dcim/sites", json!({"id": id, "name": name, "display": name}));
}

fn room(net: &mut FakeNetbox, id: u64, name: &str, (site, site_name): (u64, &str)) {
    net.put("dcim/locations", json!({"id": id, "name": name, "site": {"id": site, "name": site_name}}));
}

/// 200 rooms named 224 in a site that is not asked for, then the one in site A1.
fn many_rooms() -> FakeNetbox {
    let mut net = FakeNetbox::new(URL);
    site(&mut net, 1, "A1");
    site(&mut net, 2, "B7");
    for id in 1..=200 {
        room(&mut net, id, "224", (2, "B7"));
    }
    room(&mut net, 999, "224", (1, "A1"));
    net
}

// spec: NBX-017
#[test]
fn nbx_017_each_word_is_asked_of_each_type_and_inside_the_sites_of_the_others() {
    let mut net = FakeNetbox::new(URL);
    site(&mut net, 7, "berlin");
    let chosen = only(&["dcim/devices", "virtualization/virtual-machines", "ipam/ip-addresses"]);
    page(&net, &chosen, "ab berlin", "");
    let mut expected = vec![lookup("berlin"), lookup("ab")];
    for path in ["dcim/devices", "virtualization/virtual-machines"] {
        // (only `berlin` names a site: `ab` is asked inside it, and no address knows a site)
        expected.push(list(path, "ab", "&site_id=7"));
    }
    for path in ["dcim/devices", "virtualization/virtual-machines", "ipam/ip-addresses"] {
        expected.extend([list(path, "berlin", ""), list(path, "ab", "")]);
    }
    expected.sort();
    assert_eq!(asked_since(&net, 0), expected);
}

// spec: NBX-017
#[test]
fn nbx_017_the_longest_three_words_are_asked_and_without_two_letters_the_first_one() {
    let chosen = only(&["tenancy/tenants"]);
    for (query, asked) in [("aa cccc x bb ddd", &["cccc", "ddd", "aa"][..]), ("b a", &["b"]), ("x yz", &["yz"])] {
        let net = FakeNetbox::new(URL);
        page(&net, &chosen, query, "");
        assert_eq!(words_asked(&net), asked.iter().map(|w| w.to_string()).collect(), "{query}");
        assert_eq!(net.urls().len(), asked.len(), "{query}: tenants know no site, so none is looked up");
    }
}

// spec: NBX-017, NBX-004
#[test]
fn nbx_017_one_word_or_one_quoted_piece_is_asked_as_one() {
    let net = FakeNetbox::new(URL);
    let chosen = only(&["dcim/sites"]);
    page(&net, &chosen, "\"core sw\"", "");
    page(&net, &chosen, " core core ", "");
    let kind = &KINDS[5];
    let one = |q: &str| format!("dcim/sites/?q={q}&limit=20&fields={}", kind.search_fields);
    assert_eq!(asked_since(&net, 0), [one("core%20sw"), one("core")]);
}

// spec: NBX-017
#[test]
fn nbx_017_the_words_of_a_hit_may_stand_in_different_fields() {
    let mut net = FakeNetbox::new(URL);
    let device = |id: u64, name: &str, role: &str| json!({"id": id, "name": name, "status": {"label": "Active"}, "role": {"name": role}, "tags": [{"name": "blue"}], "last_updated": "2026-01-01T00:00:00Z"});
    net.put("dcim/devices", device(1, "node-224", "Switch"));
    net.put("dcim/devices", device(2, "node-224", "Router"));
    net.put("dcim/devices", device(3, "node-9", "Switch"));
    net.put("dcim/locations", json!({"id": 4, "name": "224"}));
    let chosen = only(&["dcim/devices", "dcim/locations"]);
    let found = |query: &str| {
        let hits = page(&net, &chosen, query, "").hits;
        let mut ids: Vec<String> = hits.iter().map(|h| h.url.trim_start_matches(URL).to_string()).collect();
        ids.sort();
        ids
    };
    // the role, the status and a tag, and the name of the type
    assert_eq!(found("switch 224"), ["/dcim/devices/1/"]);
    assert_eq!(found("224 active blue"), ["/dcim/devices/1/", "/dcim/devices/2/"]);
    assert_eq!(found("224 location"), ["/dcim/locations/4/"]);
    // (not the last change, and not a word that is nowhere)
    assert!(found("224 2026").is_empty());
    assert!(found("224 nowhere").is_empty());
}

// spec: NBX-017
#[test]
fn nbx_017_quoted_words_are_one_piece() {
    let mut net = FakeNetbox::new(URL);
    for (id, parent) in [(1, "Floor 1"), (2, "Floor 2"), (3, "Floor, 1st")] {
        net.put("dcim/locations", json!({"id": id, "name": "224", "parent": {"name": parent}}));
    }
    let answer = page(&net, &only(&["dcim/locations"]), "224 \"floor 1\"", "");
    assert_eq!(answer.hits.iter().map(|h| h.url.as_str()).collect::<Vec<_>>(), [format!("{URL}/dcim/locations/1/")]);
    assert!(words_asked(&net).contains("floor%201"), "{:?}", words_asked(&net));
}

// spec: NBX-017
#[test]
fn nbx_017_a_site_name_and_a_room_name_find_the_room_of_that_site_on_the_first_page() {
    let net = many_rooms();
    let answer = page(&net, &only(&["dcim/locations"]), "A1 224", "");
    assert_eq!(answer.hits.iter().map(|h| h.url.as_str()).collect::<Vec<_>>(), [format!("{URL}/dcim/locations/999/")]);
}

// spec: EXT-520, NBX-017
#[test]
fn ext_520_a_word_with_a_bar_is_sent_whole_and_finds_the_room() {
    let mut net = FakeNetbox::new(URL);
    site(&mut net, 1, "site-a");
    room(&mut net, 2, "A1|22/224", (1, "site-a"));
    let answer = page(&net, &only(&["dcim/locations"]), "site-a A1|22", "");
    assert_eq!(titles(&answer), ["A1|22/224"]);
    assert_eq!(words_asked(&net), ["A1%7C22".to_string(), "site-a".to_string()].into());
}

// spec: NBX-017
#[test]
fn nbx_017_a_netbox_that_ignores_the_site_filter_shows_no_room_of_another_site() {
    let mut net = many_rooms();
    net.ignores_site_id = true;
    let chosen = only(&["dcim/locations"]);
    let (mut cursor, mut found) = (String::new(), false);
    for _ in 0..50 {
        let answer = page(&net, &chosen, "A1 224", &cursor);
        assert!(answer.hits.iter().all(|h| h.url.ends_with("/dcim/locations/999/")), "{:?}", answer.hits);
        found |= !answer.hits.is_empty();
        match answer.next {
            Some(next) => cursor = next,
            None => return assert!(found, "the room of A1 is reached"),
        }
    }
    panic!("the pages never end");
}

// spec: NBX-017
#[test]
fn nbx_017_a_search_inside_sites_keeps_only_rows_of_those_sites() {
    let mut net = FakeNetbox::new(URL);
    site(&mut net, 1, "A1");
    site(&mut net, 2, "B7");
    // its card holds both words, so the search by name may show it; it is not in the site, whatever NetBox answers
    net.put("dcim/locations", json!({"id": 5, "name": "224", "description": "beside A1", "site": {"id": 2, "name": "B7"}}));
    room(&mut net, 9, "224", (1, "A1"));
    net.ignores_site_id = true;
    // a cursor in which only the search for `224` inside the sites of `A1` is left
    let place = KINDS.iter().position(|k| k.path == "dcim/locations").unwrap();
    let answer = page(&net, &only(&["dcim/locations"]), "A1 224", &format!("2;{}", 1u128 << number_of(true, 0, place)));
    let found: Vec<&str> = answer.hits.iter().map(|h| h.url.trim_start_matches(URL)).collect();
    assert_eq!(found, ["/dcim/locations/9/"]);
}

// spec: NBX-017
#[test]
fn nbx_017_names_with_all_words_come_first_then_those_with_one() {
    let mut net = FakeNetbox::new(URL);
    for (id, name, description) in [(1, "other", "ab cd"), (2, "x-ab", "cd"), (3, "ab-cd", "")] {
        net.put("dcim/devices", json!({"id": id, "name": name, "description": description}));
    }
    assert_eq!(titles(&page(&net, &only(&["dcim/devices"]), "ab cd", "")), ["ab-cd", "x-ab", "other"]);
}

// spec: NBX-017
#[test]
fn nbx_017_a_word_that_stands_only_in_a_field_not_read_counts_when_netbox_answers_it() {
    let mut net = FakeNetbox::new(URL);
    net.put("dcim/devices", json!({"id": 1, "name": "one", "comments": "alpha and bravo"}));
    net.put("dcim/devices", json!({"id": 2, "name": "two", "comments": "alpha only"}));
    assert_eq!(titles(&page(&net, &only(&["dcim/devices"]), "alpha bravo", "")), ["one"]);
    // the limit: the answer for `bravo` does not bring the object with this page's rows, so its comment is not seen
    let mut net = FakeNetbox::new(URL);
    for id in 1..=30 {
        net.put("dcim/devices", json!({"id": id, "name": "n", "comments": "bravo"}));
    }
    net.put("dcim/devices", json!({"id": 99, "name": "far", "comments": "alpha bravo"}));
    assert!(page(&net, &only(&["dcim/devices"]), "alpha bravo", "").hits.is_empty());
}

/// Every type chosen; the three words name a site each; every type has 30 objects in site 1 that hold all words.
fn three_sites() -> FakeNetbox {
    let mut net = FakeNetbox::new(URL);
    for (id, name) in [(1, "alpha"), (2, "bravo"), (3, "charlie")] {
        site(&mut net, id, name);
    }
    for (n, kind) in KINDS.iter().enumerate() {
        for id in 1..=30 {
            let id = 100 * (n as u64 + 1) + id;
            let name = format!("n{id}");
            net.put(kind.path, json!({"id": id, "name": name, "address": name, "prefix": name, "cid": name, "site": {"id": 1, "name": "alpha"}, "description": "alpha bravo charlie"}));
        }
    }
    net
}

const THREE: &str = "alpha bravo charlie";

// spec: NBX-018
#[test]
fn nbx_018_a_page_asks_at_most_24_requests_and_every_hit_is_reached() {
    let net = three_sites();
    let chosen = Value::Object(all_types().as_object().unwrap().clone());
    let (mut cursor, mut listed, mut pages) = (String::new(), BTreeSet::new(), 0);
    loop {
        let before = net.urls().len();
        let answer = page(&net, &chosen, THREE, &cursor);
        let asked = asked_since(&net, before);
        assert!(asked.len() <= 24, "{}", asked.len());
        if pages == 0 {
            // the three look-ups, then the 21 streams inside sites; those by name wait
            assert_eq!(asked.len(), 24);
            assert_eq!(asked.iter().filter(|u| u.contains("&site_id=")).count(), 21);
        }
        let urls: BTreeSet<&String> = answer.hits.iter().map(|h| &h.url).collect();
        assert_eq!(urls.len(), answer.hits.len(), "no row twice in a page");
        listed.extend(urls.into_iter().cloned());
        pages += 1;
        assert!(pages < 2000, "the pages never end");
        match answer.next {
            Some(next) => cursor = next,
            None => break,
        }
    }
    assert_eq!(listed.len(), 30 * KINDS.len());
}

// spec: NBX-018
#[test]
fn nbx_018_no_more_than_four_requests_are_on_their_way_at_once() {
    let mut net = three_sites();
    net.hold = true;
    page(&net, &all_types(), THREE, "");
    // (the number itself: compared with the constant, a raised limit would pass)
    assert!(net.urls().len() > 4, "more than four wait: {}", net.urls().len());
    assert_eq!(net.most_at_once(), 4);
}

// spec: NBX-018
#[test]
fn nbx_018_a_page_may_be_empty_and_still_go_on_without_asking_a_second_round() {
    let mut net = FakeNetbox::new(URL);
    for id in 1..=60 {
        net.put("dcim/devices", json!({"id": id, "name": "n", "description": "ab"}));
    }
    net.put("dcim/devices", json!({"id": 99, "name": "n", "description": "ab cd"}));
    let answer = page(&net, &only(&["dcim/devices"]), "ab cd", "");
    // (the answer for `cd` brings the one hit; with the limit of rows the others are dropped)
    assert_eq!(answer.hits.len(), 1);
    let mut net = FakeNetbox::new(URL);
    for id in 1..=60 {
        net.put("dcim/devices", json!({"id": id, "name": "n", "description": "ab"}));
    }
    let answer = page(&net, &only(&["dcim/devices"]), "ab cd", "");
    assert!(answer.hits.is_empty() && answer.next.is_some(), "{:?}", answer.next);
    assert_eq!(net.urls().len(), 4, "two look-ups and two streams, once");
}

// spec: NBX-017, NBX-018
#[test]
fn nbx_017_look_ups_that_fail_on_a_later_page_lose_no_hit_and_the_pages_end() {
    let net = three_sites();
    let chosen = all_types();
    let first = page(&net, &chosen, THREE, "");
    let mut listed: BTreeSet<String> = first.hits.iter().map(|h| h.url.clone()).collect();
    let mut next = first.next;
    *net.lookup_fault.lock().unwrap() = Some(("", Fault::Status(503)));
    let before = net.urls().len();
    for _ in 0..2000 {
        let Some(cursor) = next else { break };
        let answer = page(&net, &chosen, THREE, &cursor);
        listed.extend(answer.hits.iter().map(|h| h.url.clone()));
        next = answer.next;
    }
    assert_eq!(next, None, "the pages never end");
    assert_eq!(listed.len(), 30 * KINDS.len());
    assert!(asked_since(&net, before).iter().all(|u| !u.contains("&site_id=")));
}

// spec: NBX-017
#[test]
fn nbx_017_a_search_inside_sites_ends_when_any_look_up_it_needs_fails() {
    let net = three_sites();
    *net.lookup_fault.lock().unwrap() = Some(("bravo", Fault::Status(503)));
    page(&net, &all_types(), THREE, "");
    // (`alpha` and `charlie` need the sites of `bravo`; `bravo` itself needs only theirs)
    let inside: Vec<String> = asked_since(&net, 0).into_iter().filter(|u| u.contains("&site_id=")).collect();
    assert_eq!(inside.len(), 7, "{inside:?}");
    assert!(inside.iter().all(|u| u.contains("?q=bravo&")), "{inside:?}");
}

// spec: NBX-017
#[test]
fn nbx_017_netbox_itself_has_to_find_a_word_and_a_word_not_asked_is_only_looked_for_on_the_card() {
    let mut net = FakeNetbox::new(URL);
    site(&mut net, 1, "A1");
    let device = json!({"id": 1, "name": "node", "role": {"name": "Switch"}, "site": {"id": 1, "name": "A1"}});
    net.put("dcim/devices", device);
    let chosen = only(&["dcim/devices"]);
    // `q` searches neither the role nor the site
    assert!(page(&net, &chosen, "switch A1", "").hits.is_empty());
    assert_eq!(page(&net, &chosen, "node switch A1", "").hits.len(), 1);
    // a fourth word is not asked, so a comment that holds it is not seen
    net.put("dcim/devices", json!({"id": 2, "name": "alpha bravo charlie", "comments": "delta"}));
    assert!(page(&net, &chosen, "alpha bravo charlie delta", "").hits.is_empty());
}

// spec: NBX-018
#[test]
fn nbx_018_the_longest_cursor_fits_and_reads_back() {
    let mut cursor = all_streams(&account(URL, all_types()), MAX_ASKED);
    assert_eq!(cursor.streams().count(), 54);
    for stream in cursor.streams().skip(30).collect::<Vec<_>>() {
        cursor.advance(stream, MAX_OFFSET);
    }
    assert_eq!(cursor.begun.len(), MAX_REQUESTS);
    let text = cursor.written(5).unwrap();
    assert!(text.len() <= shale_source_protocol::MAX_LINK_CURSOR, "{}", text.len());
    assert_eq!(Cursor::read(&text, 5, MAX_ASKED), Ok(cursor));
}

// spec: NBX-019
#[test]
fn nbx_019_the_longest_cursor_with_custom_fields_fits_and_reads_back() {
    let mut cursor = all_streams(&account(URL, with_fields(&["a", "b", "c", "d", "e"])), MAX_ASKED);
    // (four types are not searched inside sites)
    let all = STREAMS - MAX_ASKED * 4;
    assert_eq!(cursor.streams().count(), all);
    // the last streams have the longest numbers
    for stream in cursor.streams().skip(all - MAX_REQUESTS).collect::<Vec<_>>() {
        cursor.begun.insert(stream.number, At { rows: MAX_FIELD_OFFSET, page: MAX_PAGE });
    }
    // (more words than a query of the host can hold)
    let text = cursor.written(9999).unwrap();
    assert!(text.len() <= shale_source_protocol::MAX_LINK_CURSOR, "{}: {text}", text.len());
    assert_eq!(Cursor::read(&text, 9999, MAX_ASKED), Ok(cursor));
}

// spec: NBX-018
#[test]
fn nbx_018_a_cursor_that_does_not_fit_is_refused_and_nothing_is_asked() {
    let net = three_sites();
    let account = account(URL, all_types());
    let name = 1u128 << number_of(false, 0, 0);
    let address_in_site = 1u128 << number_of(true, 0, 2);
    let third_word = 1u128 << number_of(false, 2, 0);
    let stream = number_of(false, 0, 0);
    let many: String = (stream..stream + 25).map(|n| format!(";{n}:1")).collect();
    let all_names = ((1u128 << 25) - 1) << stream;
    let bad = [
        "x".to_string(),
        "0:0".into(),
        "2".into(),
        "2;".into(),
        "2;0".into(),
        format!("3;{name}"),
        format!("2;0.{}", 1u128 << (STREAMS - 128)),
        format!("2;{name}.0"),
        // a page of ids is only of a stream of a custom field
        format!("2;{name};{stream}:1:1"),
        format!("2;{}", "9".repeat(40)),
        format!("2;{address_in_site}"),
        format!("2;{third_word}"),
        format!("2;{name};"),
        format!("2;{name};{stream}:0"),
        format!("2;{name};{stream}:{}", MAX_OFFSET + 1),
        format!("2;{name};{}:1", stream + 1),
        format!("2;{name};{stream}:1;{stream}:2"),
        format!("2;{name};999:1"),
        format!("2;{name};{stream}:-1"),
    ];
    for bad in &bad {
        assert_eq!(super::super::run(&net, &account, "alpha bravo", 20, Some(bad)).unwrap_err(), BAD_CURSOR, "{bad}");
    }
    // more offsets than a page has requests
    assert_eq!(super::super::run(&net, &account, THREE, 20, Some(&format!("3;{all_names}{many}"))).unwrap_err(), BAD_CURSOR);
    // the cursor of several words is none of one word
    assert_eq!(super::super::run(&net, &account, "alpha", 20, Some(&format!("2;{name}"))).unwrap_err(), BAD_CURSOR);
    assert!(net.urls().is_empty());
}

// spec: NBX-017, NBX-008
#[test]
fn nbx_017_a_look_up_that_fails_gives_no_site_search_and_no_error() {
    for fault in [Fault::Status(403), Fault::Status(500), Fault::Body("<html>"), Fault::Body("{\"results\": [{\"id\": -1, \"name\": \"A1\"}, {\"name\": \"A1\"}, {\"id\": 5, \"name\": \"other\"}, 3, null]}")] {
        let mut net = many_rooms();
        room(&mut net, 1000, "224 A1", (1, "A1"));
        *net.lookup_fault.lock().unwrap() = Some(("", fault));
        let answer = page(&net, &only(&["dcim/locations"]), "A1 224", "");
        assert!(net.urls().iter().all(|u| !u.contains("site_id=")), "{:?}", net.urls());
        assert!(answer.hits.iter().any(|h| h.url.ends_with("/dcim/locations/1000/")));
    }
}

// spec: NBX-017, NBX-008
#[test]
fn nbx_017_one_type_that_fails_hides_no_other_and_a_forbidden_one_is_finished() {
    let chosen = only(&["dcim/devices", "tenancy/tenants"]);
    let mut net = FakeNetbox::new(URL);
    net.put("tenancy/tenants", json!({"id": 1, "name": "ab cd"}));
    for (fault, waits) in [(Fault::Status(500), true), (Fault::Status(403), false), (Fault::Body("[1]"), true)] {
        net.faults.insert("dcim/devices/", fault);
        let answer = page(&net, &chosen, "ab cd", "");
        assert_eq!(titles(&answer), ["ab cd"]);
        assert_eq!(answer.next.is_some(), waits, "{:?}", answer.next);
    }
    let values = account(URL, chosen.clone());
    for (fault, words) in [(Fault::Status(401), "NetBox refused the token."), (Fault::Status(502), "NetBox answered with an error (502).")] {
        net.faults.insert("dcim/devices/", fault.clone());
        net.faults.insert("tenancy/tenants/", fault);
        assert_eq!(super::super::run(&net, &values, "ab cd", 20, Some("")).unwrap_err(), words);
    }
    net.faults.insert("dcim/devices/", Fault::Status(403));
    net.faults.insert("tenancy/tenants/", Fault::Status(403));
    assert_eq!(super::super::run(&net, &values, "ab cd", 20, Some("")).unwrap_err(), "This token may not view devices, tenants.");
    net.bad_token = true;
    assert_eq!(super::super::run(&net, &values, "ab cd", 20, Some("")).unwrap_err(), "NetBox refused the token.");
}

// spec: NBX-018, NBX-008
#[test]
fn nbx_018_forbidden_types_in_the_first_streams_leave_the_waiting_ones() {
    let mut net = three_sites();
    for kind in KINDS.iter().filter(|k| k.in_site) {
        net.faults.insert(Box::leak(format!("{}/", kind.path).into_boxed_str()), Fault::Status(403));
    }
    // (the look-ups work: the sites may be viewed)
    let first = page(&net, &all_types(), THREE, "");
    assert!(first.hits.is_empty() && first.next.is_some());
    let second = page(&net, &all_types(), THREE, &first.next.unwrap());
    assert!(!second.hits.is_empty());
}

// spec: NBX-017
#[test]
fn nbx_017_hostile_rows_cost_only_themselves() {
    let mut net = FakeNetbox::new(URL);
    for row in [
        json!({"id": 0, "name": "ab cd"}),
        json!({"name": "ab cd"}),
        json!({"id": 2, "name": "ab cd", "tags": 5, "site": [1], "status": {"label": 4}}),
        json!({"id": 3, "name": "ab cd", "description": "x\u{0}".repeat(5000), "tags": [null, 5, {"name": 6}]}),
    ] {
        net.put("dcim/devices", row);
    }
    let answer = page(&net, &only(&["dcim/devices"]), "ab cd", "");
    assert_eq!(answer.hits.len(), 2);
}
