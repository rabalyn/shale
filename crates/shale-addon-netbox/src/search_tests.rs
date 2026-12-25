use super::*;
use crate::fake_server::{account, all_types, filled, login, FakeNetbox, Fault, URL};
use crate::kinds::KINDS;
use serde_json::json;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{HttpRequest, HttpResponse};

fn searched(net: &FakeNetbox, values: serde_json::Value, query: &str) -> Result<LinkSearchAnswer, String> {
    let answer = run(net, &account(&net.base, values), query, 20, None)?;
    answer.validate().expect("the answer passes the protocol's checks");
    Ok(answer)
}

fn titles(answer: &LinkSearchAnswer) -> Vec<&str> {
    answer.hits.iter().map(|h| h.title.as_str()).collect()
}

// spec: NBX-004
#[test]
fn nbx_004_each_chosen_type_is_asked_once_with_five_rows_and_fields() {
    let net = filled(URL);
    let answer = searched(&net, all_types(), " core ").unwrap();
    assert_eq!(answer.hits.len(), KINDS.len());
    let mut urls = net.urls();
    urls.sort();
    let mut expected: Vec<String> = KINDS.iter().map(|k| format!("{URL}/api/{}/?q=core&limit=5&fields={}", k.path, k.search_fields)).collect();
    expected.sort();
    assert_eq!(urls, expected);
    let kinds: Vec<&str> = answer.hits.iter().map(|h| h.kind.as_str()).collect();
    for k in &KINDS {
        assert!(kinds.contains(&k.label), "{}", k.label);
    }
}

// spec: NBX-005, NBX-004
#[test]
fn nbx_005_names_that_begin_with_the_text_come_first_then_those_that_hold_it_then_the_rest() {
    let mut net = FakeNetbox::new(URL);
    net.put("dcim/devices", json!({"id": 1, "name": "other", "description": "ab"}));
    net.put("dcim/devices", json!({"id": 2, "name": "x-AB"}));
    net.put("dcim/sites", json!({"id": 3, "name": "Abbey"}));
    net.put("dcim/devices", json!({"id": 4, "name": "ab-1"}));
    let answer = searched(&net, json!({}), "ab").unwrap();
    assert_eq!(titles(&answer), ["ab-1", "Abbey", "x-AB", "other"]);
    let account = account(URL, json!({}));
    assert_eq!(titles(&run(&net, &account, "ab", 2, None).unwrap()), ["ab-1", "Abbey"]);
}

// spec: NBX-004
#[test]
fn nbx_004_at_most_five_rows_of_a_type_and_twenty_in_all_are_kept() {
    let mut net = FakeNetbox::new(URL);
    for k in &KINDS {
        for id in 1..=8 {
            net.put(k.path, json!({"id": id, "name": "n", "address": "n", "prefix": "n", "cid": "n"}));
        }
    }
    assert_eq!(searched(&net, all_types(), "n").unwrap().hits.len(), 20);
    assert_eq!(searched(&net, json!({"search_virtual_machines": false, "search_ip_addresses": false, "search_prefixes": false, "search_vlans": false, "search_sites": false, "search_locations": false}), "n").unwrap().hits.len(), 5);
}

// spec: NBX-004
#[test]
fn nbx_004_no_more_than_four_requests_are_on_their_way_at_once() {
    let mut net = filled(URL);
    net.hold = true;
    searched(&net, all_types(), "core").unwrap();
    // (the number itself: compared with the constant, a raised limit would pass)
    assert!(net.urls().len() > 4, "more than four wait: {}", net.urls().len());
    assert_eq!(net.most_at_once(), 4);
}

// spec: NBX-004
#[test]
fn nbx_004_nothing_is_asked_without_a_text_or_a_type() {
    let net = filled(URL);
    let none: serde_json::Map<String, serde_json::Value> = KINDS.iter().map(|k| (k.setting.to_string(), json!(false))).collect();
    assert!(searched(&net, json!({}), "  ").unwrap().hits.is_empty());
    assert!(searched(&net, serde_json::Value::Object(none), "core").unwrap().hits.is_empty());
    assert!(net.urls().is_empty());
}

// spec: NBX-003
#[test]
fn nbx_003_the_host_is_asked_with_get_only_and_no_header_of_a_login() {
    for token in ["nbt_key.secret", "0123456789abcdef"] {
        let mut net = filled(URL);
        net.token = token;
        searched(&net, all_types(), "\"a&b=c ?#\"").unwrap();
        for request in net.log.lock().unwrap().iter() {
            let HttpRequest { method, headers, body, follow, account, url, .. } = request;
            assert_eq!((method.as_str(), body, *follow, account.as_str()), ("GET", &None, false, "home"));
            assert_eq!(headers.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(), ["Accept"]);
            assert!(url.contains("?q=a%26b%3Dc%20%3F%23&"), "{url}");
        }
        let expected = if token.starts_with("nbt_") { format!("Bearer {token}") } else { format!("Token {token}") };
        assert_eq!(login(token), expected);
        assert!(net.logins.lock().unwrap().iter().all(|l| *l == expected));
    }
}

// spec: NBX-006
#[test]
fn nbx_006_a_netbox_below_a_path_and_one_without_display_url_give_pages_of_the_account() {
    for version in ["4.5.2", "4.0.9"] {
        let base = "https://host.example/netbox";
        let mut net = filled(base);
        net.version = version;
        let answer = searched(&net, json!({}), "core-sw1").unwrap();
        assert_eq!(answer.hits[0].url, "https://host.example/netbox/dcim/devices/1/", "{version}");
    }
}

// spec: NBX-006
#[test]
fn nbx_006_a_display_url_of_another_place_is_not_taken() {
    for said in [json!("https://evil.example/dcim/devices/1/"), json!("javascript:alert(1)"), json!("https://netbox.example/dcim/devices/1/\u{202E}"), json!(5), json!(null)] {
        let mut net = FakeNetbox::new(URL);
        net.put("dcim/devices", json!({"id": 1, "name": "a", "display_url": said}));
        assert_eq!(searched(&net, json!({}), "a").unwrap().hits[0].url, format!("{URL}/dcim/devices/1/"), "{said}");
    }
}

// spec: NBX-005
#[test]
fn nbx_005_rooms_of_one_name_are_told_apart_by_site_and_parent() {
    let mut net = FakeNetbox::new(URL);
    for (id, site, parent) in [(1, "Berlin", json!({"name": "Floor 1"})), (2, "Berlin", json!({"name": "Floor 2"})), (3, "Bonn", json!(null))] {
        net.put("dcim/locations", json!({"id": id, "name": "Room 12", "status": {"label": "Active"}, "site": {"name": site}, "parent": parent}));
    }
    let answer = searched(&net, json!({}), "room").unwrap();
    let rows: Vec<(&str, &str, &str)> = answer.hits.iter().map(|h| (h.title.as_str(), h.kind.as_str(), h.detail.as_str())).collect();
    assert_eq!(rows, [("Room 12", "Location", "Active · Berlin · Floor 1"), ("Room 12", "Location", "Active · Berlin · Floor 2"), ("Room 12", "Location", "Active · Bonn")]);
    assert_eq!(answer.hits[0].url, format!("{URL}/dcim/locations/1/"));
}

// spec: NBX-008, NBX-012
#[test]
fn nbx_008_a_token_that_may_not_view_locations_still_gets_the_other_types() {
    let mut net = filled(URL);
    net.faults.insert("dcim/locations/", Fault::Status(403));
    for paged in [None, Some("")] {
        let before = net.urls().len();
        let answer = run(&net, &account(URL, json!({})), "core", 20, paged).unwrap();
        assert!(net.urls()[before..].iter().any(|u| u.starts_with(&format!("{URL}/api/dcim/locations/?q=core&"))), "locations are asked");
        assert_eq!(answer.hits.len(), 6, "{paged:?}: {:?}", titles(&answer));
        assert!(answer.hits.iter().all(|h| h.kind != "Location"));
        // nothing was listed of it, so it is not asked for again
        assert_eq!((answer.next, answer.capped), (None, false));
    }
}

// spec: NBX-005
#[test]
fn nbx_005_hostile_rows_cost_only_themselves() {
    let mut net = FakeNetbox::new(URL);
    for row in [json!({"id": 0, "name": "x"}), json!({"id": "7", "name": "x"}), json!({"id": -1, "name": "x"}), json!({"name": "x"}), json!({"id": 9, "name": "x\u{0000}y".repeat(1000), "status": {"label": 4}, "site": "s".repeat(5000)})] {
        net.put("dcim/devices", row);
    }
    let answer = searched(&net, json!({}), "x").unwrap();
    assert_eq!(answer.hits.len(), 1);
    assert_eq!(answer.hits[0].title.chars().count(), 200);
    assert_eq!(answer.hits[0].detail.chars().count(), 200);
}

// spec: NBX-008
#[test]
fn nbx_008_one_type_that_fails_leaves_the_others() {
    for fault in [Fault::Status(403), Fault::Status(404), Fault::Status(429), Fault::Status(503), Fault::Body("<html>"), Fault::Body("{\"results\": ["), Fault::Body("{\"results\": 5}"), Fault::Host("connection reset")] {
        let mut net = filled(URL);
        net.faults.insert("dcim/devices/", fault);
        let answer = searched(&net, json!({}), "core").unwrap();
        assert!(!answer.hits.is_empty() && answer.hits.iter().all(|h| h.kind != "Device"));
    }
}

/// A NetBox where every list gives the same fault.
struct Broken(Fault);

impl Net for Broken {
    fn http(&self, request: &HttpRequest) -> Result<HttpResponse, shale_source_protocol::framing::RpcError> {
        let mut net = FakeNetbox::new(URL);
        for k in &KINDS {
            net.faults.insert(Box::leak(format!("{}/", k.path).into_boxed_str()), self.0.clone());
        }
        net.http(request)
    }
}

// spec: NBX-008
#[test]
fn nbx_008_when_nothing_can_be_searched_the_reason_is_told() {
    let account = account(URL, json!({}));
    for (fault, words) in [
        (Fault::Status(401), "NetBox refused the token."),
        (Fault::Status(403), "This token may not view devices, virtual machines, IP addresses, prefixes, VLANs, sites, locations."),
        (Fault::Status(404), "This address answers, but not as a NetBox."),
        (Fault::Status(429), "NetBox asks to slow down. Try again in a moment."),
        (Fault::Status(502), "NetBox answered with an error (502)."),
        (Fault::Status(302), "This address answers, but not as a NetBox."),
        (Fault::Body("[1]"), "This address answers, but not as a NetBox."),
        (Fault::Host("SSL certificate problem"), "The certificate of the NetBox server is not trusted."),
        (Fault::Host("timed out"), "NetBox cannot be reached."),
    ] {
        assert_eq!(run(&Broken(fault), &account, "core", 20, None).unwrap_err(), words);
    }
}

// spec: NBX-008
#[test]
fn nbx_008_a_refused_token_ends_the_search_and_a_missing_permission_does_not_hide_another_error() {
    let mut net = filled(URL);
    net.faults.insert("ipam/vlans/", Fault::Status(401));
    assert_eq!(searched(&net, json!({}), "core").unwrap_err(), "NetBox refused the token.");
    let mut net = filled(URL);
    net.faults.insert("dcim/devices/", Fault::Status(403));
    net.faults.insert("dcim/sites/", Fault::Status(500));
    let only = json!({"search_virtual_machines": false, "search_ip_addresses": false, "search_prefixes": false, "search_vlans": false, "search_locations": false});
    assert_eq!(searched(&net, only, "core").unwrap_err(), "NetBox answered with an error (500).");
}

// spec: NBX-008, NBX-004
#[test]
fn nbx_008_a_token_netbox_does_not_take_is_told_from_a_missing_permission_with_one_more_request() {
    let mut net = filled(URL);
    net.bad_token = true;
    assert_eq!(searched(&net, json!({}), "core").unwrap_err(), "NetBox refused the token.");
    assert_eq!(net.urls().len(), 8, "seven types and the status");
    assert_eq!(net.urls().last(), Some(&format!("{URL}/api/status/")));

    let only = json!({"search_virtual_machines": false, "search_ip_addresses": false, "search_prefixes": false, "search_vlans": false, "search_locations": false});
    let mut net = filled(URL);
    net.faults.insert("dcim/devices/", Fault::Status(403));
    net.faults.insert("dcim/sites/", Fault::Status(403));
    assert_eq!(searched(&net, only.clone(), "core").unwrap_err(), "This token may not view devices, sites.");
    assert_eq!(net.urls().len(), 3);

    let mut net = filled(URL);
    net.faults.insert("dcim/devices/", Fault::Status(403));
    assert_eq!(titles(&searched(&net, only, "core").unwrap()), ["core-site"]);
    assert_eq!(net.urls().len(), 2, "no status is asked when a type answers");
}

// spec: NBX-005
#[test]
fn nbx_005_a_vlan_row_begins_with_its_id() {
    let net = filled(URL);
    let answer = searched(&net, json!({}), "core-vlan").unwrap();
    let vlan = answer.hits.iter().find(|h| h.kind == "VLAN").expect("the VLAN");
    assert_eq!(vlan.detail, "VLAN 100 · Active · Berlin");
}

// spec: NBX-002
#[test]
fn nbx_002_several_instances_each_get_their_own_requests() {
    let (first, second) = (filled("https://one.example"), filled("https://two.example/netbox"));
    for net in [&first, &second] {
        let answer = searched(net, json!({}), "core").unwrap();
        assert!(answer.hits.iter().all(|h| h.url.starts_with(&format!("{}/", net.base))));
        assert!(net.urls().iter().all(|u| u.starts_with(&format!("{}/api/", net.base))));
    }
}

/// Every page from the first one on: the addresses of each, and the last answer. Panics where the pages do not end.
fn pages(net: &FakeNetbox, values: serde_json::Value) -> (Vec<Vec<String>>, LinkSearchAnswer) {
    let account = account(&net.base, values);
    let (mut cursor, mut all) = (String::new(), Vec::new());
    for _ in 0..50 {
        let before = net.urls().len();
        let answer = run(net, &account, "n", 20, Some(&cursor)).unwrap();
        answer.validate().expect("the answer passes the protocol's checks");
        assert!(net.urls().len() - before <= KINDS.len(), "at most one request for a type");
        all.push(answer.hits.iter().map(|h| h.url.clone()).collect());
        match &answer.next {
            Some(next) => cursor = next.clone(),
            None => return (all, answer),
        }
    }
    panic!("the pages never end");
}

fn objects(net: &mut FakeNetbox, path: &str, ids: std::ops::RangeInclusive<u32>) {
    for id in ids {
        // (every third name begins with the text, so that the pages take unevenly from the types)
        let name = if id % 3 == 0 { "n" } else { "x-n" };
        net.put(path, json!({"id": id, "name": name, "address": name, "prefix": name, "cid": name, "description": "n"}));
    }
}

// spec: NBX-011
#[test]
fn nbx_011_paging_to_the_end_lists_every_hit_of_every_type() {
    let mut net = FakeNetbox::new(URL);
    for (n, k) in KINDS.iter().enumerate() {
        // (the last types have the fewest: what a page cuts off them is all they have)
        objects(&mut net, k.path, 1..=(3 + 4 * (KINDS.len() - 1 - n) as u32));
    }
    let (pages, last) = pages(&net, all_types());
    assert!(pages.iter().all(|p| p.len() <= 20), "{pages:?}");
    let listed: Vec<String> = pages.concat();
    let every: std::collections::BTreeSet<&String> = listed.iter().collect();
    let total: usize = (0..KINDS.len()).map(|n| 3 + 4 * n).sum();
    assert_eq!((every.len(), listed.len()), (total, total), "each once");
    assert!(!last.capped);
}

// spec: NBX-011
#[test]
fn nbx_011_a_type_that_is_done_is_not_asked_again_and_the_rest_goes_on_with_offset() {
    let mut net = FakeNetbox::new(URL);
    objects(&mut net, "dcim/devices", 1..=30);
    let account = account(URL, json!({}));
    let first = run(&net, &account, "n", 20, Some("")).unwrap();
    // (every chosen type is asked for five on the first page; only devices have more)
    assert_eq!(first.hits.len(), 5);
    let next = first.next.clone().unwrap();
    let before = net.urls().len();
    let second = run(&net, &account, "n", 20, Some(&next)).unwrap();
    let asked = net.urls()[before..].to_vec();
    assert_eq!(asked, [format!("{URL}/api/dcim/devices/?q=n&limit=20&offset=5&fields={}", KINDS[0].search_fields)]);
    assert_eq!(second.hits.len(), 20);
    let third = run(&net, &account, "n", 20, second.next.as_deref()).unwrap();
    assert_eq!((third.hits.len(), third.next), (5, None));
}

// spec: NBX-011
#[test]
fn nbx_011_a_type_that_failed_keeps_its_place_and_a_count_without_rows_says_that_no_more_is_given() {
    let mut net = FakeNetbox::new(URL);
    objects(&mut net, "dcim/devices", 1..=2);
    objects(&mut net, "dcim/sites", 1..=2);
    net.faults.insert("dcim/sites/", Fault::Status(500));
    let first = run(&net, &account(URL, json!({})), "n", 20, Some("")).unwrap();
    let kept = format!("{}:0", KINDS.iter().position(|k| k.path == "dcim/sites").unwrap());
    assert_eq!(first.next, Some(kept.clone()));
    net.faults.clear();
    assert_eq!(run(&net, &account(URL, json!({})), "n", 20, Some(&kept)).unwrap().hits.len(), 2);
    net.faults.insert("dcim/devices/", Fault::Body(r#"{"count": 900, "next": "x", "results": []}"#));
    let capped = run(&net, &account(URL, json!({})), "n", 20, Some("0:5")).unwrap();
    assert_eq!((capped.hits.len(), capped.next, capped.capped), (0, None, true));
}

// spec: NBX-011
#[test]
fn nbx_011_a_cursor_that_is_not_one_of_the_add_on_is_refused_and_nothing_is_asked() {
    let net = filled(URL);
    let account = account(URL, all_types());
    for bad in ["x", "0", "0:", "0:-1", "0:+1", "11:0", "1:0;0:0", "0:0;0:0", "0:0;", "0:99999999999", "s3cret:1"] {
        let e = run(&net, &account, "n", 20, Some(bad)).unwrap_err();
        assert!(!e.contains(bad) || bad.len() < 3, "{e}");
    }
    assert!(net.urls().is_empty());
}
