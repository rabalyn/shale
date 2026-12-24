use crate::account::AccountConfig;
use crate::fake_server::{account, all_types, FakeNetbox, Fault, URL};
use crate::search::run;
use serde_json::{json, Value};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::LinkSearchAnswer;

/// These types chosen and these custom fields.
fn values(paths: &[&str], fields: &[&str]) -> Value {
    let mut all = all_types();
    for kind in crate::kinds::KINDS.iter() {
        all[kind.setting] = paths.contains(&kind.path).into();
    }
    all["custom_fields"] = fields.iter().map(|n| json!({"name": n})).collect::<Vec<_>>().into();
    all
}

fn rooms(fields: &[&str]) -> AccountConfig {
    account(URL, values(&["dcim/locations"], fields))
}

/// The page of `query` after `cursor`.
fn page(net: &FakeNetbox, account: &AccountConfig, query: &str, cursor: &str) -> LinkSearchAnswer {
    let answer = run(net, account, query, 20, Some(cursor)).unwrap();
    answer.validate().expect("the answer passes the protocol's checks");
    answer
}

/// Every page of `query`: the titles, and how many pages there were.
fn every_page(net: &FakeNetbox, account: &AccountConfig, query: &str) -> (Vec<String>, usize) {
    let (mut titles, mut cursor) = (Vec::new(), String::new());
    for pages in 1..=200 {
        let before = net.urls().len();
        let answer = page(net, account, query, &cursor);
        assert!(net.urls().len() - before <= 24, "{} requests", net.urls().len() - before);
        titles.extend(answer.hits.into_iter().map(|h| h.title));
        match answer.next {
            Some(next) => cursor = next,
            None => return (titles, pages),
        }
    }
    panic!("the pages do not end");
}

fn titles(answer: &LinkSearchAnswer) -> Vec<&str> {
    answer.hits.iter().map(|h| h.title.as_str()).collect()
}

/// The addresses asked since the `from`th, without the server's `/api/`.
fn asked_since(net: &FakeNetbox, from: usize) -> Vec<String> {
    net.urls()[from..].iter().map(|u| u.strip_prefix(&format!("{URL}/api/")).unwrap().to_string()).collect()
}

/// The filters of custom fields among the requests since the `from`th, as `name[__ic]=value`, the probes' random words as `?`.
fn filters(net: &FakeNetbox, from: usize) -> Vec<String> {
    let all = asked_since(net, from);
    let mut found: Vec<String> = all.iter().flat_map(|u| u.split(['?', '&'])).filter_map(|p| p.strip_prefix("cf_")).map(str::to_string).collect();
    for filter in &mut found {
        if let Some((name, value)) = filter.split_once('=') {
            if value.starts_with("zq") {
                *filter = format!("{name}=?");
            }
        }
    }
    found.sort();
    found
}

fn room(net: &mut FakeNetbox, id: u64, name: &str, custom: Value) {
    net.put("dcim/locations", json!({"id": id, "name": name, "display": name, "custom_fields": custom}));
}

/// Two rooms with a text field of each filter logic, a choice and an object field.
fn lab() -> FakeNetbox {
    let mut net = FakeNetbox::new(URL);
    net.define("wing", "text", "loose", &["dcim.location"]);
    net.define("code", "text", "exact", &["dcim.location"]);
    net.define("secret", "text", "disabled", &["dcim.location"]);
    net.define_with("grade", "select", "loose", &["dcim.location"], json!({"choice_set": {"id": 4}}));
    net.define_with("owner", "object", "loose", &["dcim.location"], json!({"related_object_type": "tenancy.tenant"}));
    net.put("extras/custom-field-choice-sets", json!({"id": 4, "extra_choices": [["g1", "Gold grade"], ["s2", "Silver grade"]], "base_choices": null}));
    net.put("tenancy/tenants", json!({"id": 31, "name": "Walnut Works", "display": "Walnut Works"}));
    room(&mut net, 1, "224", json!({"wing": "north", "code": "AB-77", "secret": "hush", "grade": {"value": "g1", "label": "Gold grade"}, "owner": {"id": 31, "display": "Walnut Works", "name": "Walnut Works"}}));
    room(&mut net, 2, "225", json!({"wing": "south", "code": "CD-88", "secret": null, "grade": {"value": "s2", "label": "Silver grade"}, "owner": null}));
    net
}

// spec: NBX-019
#[test]
fn nbx_019_without_custom_fields_the_requests_are_those_of_before() {
    let net = lab();
    let plain = account(URL, values(&["dcim/locations"], &[]));
    page(&net, &plain, "north", "");
    page(&net, &plain, "north 224", "");
    let asked = asked_since(&net, 0);
    assert_eq!(asked[0], "dcim/locations/?q=north&limit=20&fields=id,display,display_url,name,status,site,parent".to_string(), "{asked:?}");
    assert!(asked.iter().all(|u| !u.contains("custom") && !u.contains("cf_")), "{asked:?}");
}

// spec: NBX-019
#[test]
fn nbx_019_a_word_finds_an_object_by_a_custom_field_and_the_row_says_which() {
    let net = lab();
    let found = page(&net, &rooms(&["wing"]), "north", "");
    assert_eq!(titles(&found), ["224"]);
    assert!(found.hits[0].detail.starts_with("Wing: north"), "{}", found.hits[0].detail);
    assert_eq!(found.next, None);
    // a row whose name holds the word says nothing of its fields
    let by_name = page(&net, &rooms(&["wing"]), "224", "");
    assert!(!by_name.hits[0].detail.contains("Wing"), "{}", by_name.hits[0].detail);
}

// spec: NBX-019
#[test]
fn nbx_019_the_words_are_compared_with_the_fields_of_the_account() {
    let net = lab();
    assert_eq!(titles(&page(&net, &rooms(&["wing"]), "north 224", "")), ["224"]);
    assert!(page(&net, &rooms(&["code"]), "north 224", "").hits.is_empty(), "`wing` is not set");
    // no word is in the name: each field holds one of them, and `secret` is not searched but compared with
    assert_eq!(titles(&page(&net, &rooms(&["wing", "secret"]), "north hush", "")), ["224"]);
}

// spec: NBX-019
#[test]
fn nbx_019_each_filter_logic_is_asked_in_the_form_that_finds_parts() {
    let net = lab();
    let account = rooms(&["wing", "code", "secret"]);
    assert_eq!(titles(&page(&net, &account, "b-7", "")), ["224"]);
    assert_eq!(filters(&net, 0), ["code__ic=b-7", "wing=b-7"], "a filter that is switched off is not asked");
    assert_eq!(titles(&page(&net, &account, "out", "")), ["225"]);
}

// spec: NBX-019
#[test]
fn nbx_019_a_choice_is_found_by_its_label_with_the_permission_and_by_its_value_without() {
    let net = lab();
    let account = rooms(&["grade"]);
    assert_eq!(titles(&page(&net, &account, "gold", "")), ["224"]);
    assert_eq!(filters(&net, 0), ["grade=g1"]);
    let before = net.urls().len();
    assert!(page(&net, &account, "bronze", "").hits.is_empty());
    assert_eq!(filters(&net, before), Vec::<String>::new(), "no value holds it, so nothing is asked");
    let mut closed = lab();
    closed.faults.insert("extras/custom-field-choice-sets/", Fault::Status(403));
    let account = rooms(&["grade"]);
    assert!(page(&closed, &account, "gold", "").hits.is_empty());
    assert_eq!(titles(&page(&closed, &account, "g1", "")), ["224"]);
    assert_eq!(filters(&closed, 0), ["grade__ic=g1", "grade__ic=gold"]);
}

// spec: NBX-019
#[test]
fn nbx_019_an_object_field_is_asked_with_the_ids_the_word_finds() {
    let mut net = lab();
    // NetBox finds the word in another text of this tenant; no row would say it
    net.put("tenancy/tenants", json!({"id": 32, "name": "Birch", "display": "Birch", "description": "walnut desks"}));
    let found = page(&net, &rooms(&["owner"]), "walnut", "");
    assert_eq!(titles(&found), ["224"]);
    assert!(found.hits[0].detail.starts_with("Owner: Walnut Works"), "{}", found.hits[0].detail);
    assert_eq!(filters(&net, 0), ["owner=31"]);
    assert!(asked_since(&net, 0).contains(&"tenancy/tenants/?q=walnut&limit=20&fields=id,display,name".to_string()));
}

// spec: NBX-019
#[test]
fn nbx_019_every_hit_of_an_object_field_is_reached_over_many_related_objects() {
    let mut net = FakeNetbox::new(URL);
    net.define_with("owner", "object", "loose", &["dcim.location"], json!({"related_object_type": "tenancy.tenant"}));
    for id in 1..=45 {
        net.put("tenancy/tenants", json!({"id": id, "name": format!("walnut {id}"), "display": format!("walnut {id}")}));
    }
    room(&mut net, 1, "attic", json!({"owner": {"id": 45, "display": "walnut 45", "name": "walnut 45"}}));
    let (found, pages) = every_page(&net, &rooms(&["owner"]), "walnut");
    assert_eq!(found, ["attic"]);
    assert!(pages <= 4, "{pages}");
}

// spec: NBX-019
#[test]
fn nbx_019_a_whole_number_is_asked_as_it_is_and_no_other_word() {
    let mut net = FakeNetbox::new(URL);
    net.define("seat", "integer", "loose", &["dcim.location"]);
    room(&mut net, 1, "attic", json!({"seat": 224}));
    let account = rooms(&["seat"]);
    assert_eq!(titles(&page(&net, &account, "224", "")), ["attic"]);
    assert_eq!(filters(&net, 0), ["seat=224"]);
    let before = net.urls().len();
    page(&net, &account, "attic", "");
    assert_eq!(filters(&net, before), Vec::<String>::new());
}

// spec: NBX-019
#[test]
fn nbx_019_a_number_that_netbox_writes_otherwise_is_not_asked() {
    let mut net = FakeNetbox::new(URL);
    net.define("seat", "integer", "loose", &["dcim.location"]);
    room(&mut net, 1, "attic", json!({"seat": 7}));
    let account = rooms(&["seat"]);
    for word in ["007", "+7"] {
        assert!(page(&net, &account, word, "").hits.is_empty(), "{word}");
    }
    assert_eq!(filters(&net, 0), Vec::<String>::new());
    let definitions = asked_since(&net, 0).into_iter().filter(|u| u.starts_with("extras/custom-fields/")).count();
    assert_eq!(definitions, 1, "what is learned of the field stays");
    assert_eq!(titles(&page(&net, &account, "7", "")), ["attic"]);
}

/// The lab for a token that may not view the definitions.
fn unnamed() -> FakeNetbox {
    let mut net = lab();
    net.faults.insert("extras/custom-fields/", Fault::Status(403));
    net
}

// spec: NBX-020
#[test]
fn nbx_020_without_the_definitions_a_form_is_probed_with_a_random_word() {
    let net = unnamed();
    let account = rooms(&["wing", "code", "secret", "owner"]);
    assert_eq!(titles(&page(&net, &account, "nort", "")), ["224"]);
    // `__ic` is proven for `code`; for the others it is ignored or not taken, and the plain form is probed; then only proven forms
    let expected = ["code__ic=?", "code__ic=nort", "owner=?", "owner__ic=?", "secret=?", "secret__ic=?", "wing=?", "wing=nort", "wing__ic=?"];
    assert_eq!(filters(&net, 0), expected);
    let before = net.urls().len();
    assert_eq!(titles(&page(&net, &account, "sout", "")), ["225"]);
    assert_eq!(filters(&net, before), ["code__ic=sout", "wing=sout"], "what is learned is kept");
}

// spec: NBX-020
#[test]
fn nbx_020_a_type_without_an_object_is_neither_probed_nor_remembered() {
    let mut net = unnamed();
    let account = account(URL, values(&["dcim/racks"], &["wing"]));
    assert_eq!(page(&net, &account, "north", "").next, None);
    assert_eq!(filters(&net, 0), Vec::<String>::new());
    let objects = asked_since(&net, 0).into_iter().filter(|u| u.starts_with("dcim/racks/?limit=1&")).count();
    assert_eq!(objects, 1, "one request says that the type has no object");
    net.put("dcim/racks", json!({"id": 9, "name": "maple", "custom_fields": {"wing": "north"}}));
    net.define("wing", "text", "loose", &["dcim.location", "dcim.rack"]);
    assert_eq!(titles(&page(&net, &account, "north", "")), ["maple"]);
}

// spec: NBX-020
#[test]
fn nbx_020_rows_that_do_not_hold_the_word_end_the_stream_and_the_field_is_learned_anew() {
    let net = unnamed();
    let account = rooms(&["wing"]);
    page(&net, &account, "north", "");
    // the filter is switched off after it was proven
    net.ignores_fields.store(true, std::sync::atomic::Ordering::SeqCst);
    let found = page(&net, &account, "qqq", "");
    assert!(found.hits.is_empty(), "{:?}", titles(&found));
    assert_eq!(found.next, None);
    let before = net.urls().len();
    page(&net, &account, "qqq", "");
    assert!(filters(&net, before).contains(&"wing__ic=?".to_string()), "probed again: {:?}", filters(&net, before));
}

/// Every type with one object that has five text fields, for a token without the definitions.
fn everywhere() -> FakeNetbox {
    let mut net = FakeNetbox::new(URL);
    let models: Vec<&str> = crate::kinds::KINDS.iter().map(|k| k.model).collect();
    let names = ["f1", "f2", "f3", "f4", "f5"];
    names.iter().for_each(|n| net.define(n, "text", "loose", &models));
    for (i, kind) in crate::kinds::KINDS.iter().enumerate() {
        let custom = json!({"f1": "north one", "f2": "two", "f3": "three", "f4": "four", "f5": "five"});
        net.put(kind.path, json!({"id": i + 1, "name": format!("thing {i}"), "display": format!("thing {i}"), "cid": format!("thing {i}"), "custom_fields": custom}));
    }
    net.faults.insert("extras/custom-fields/", Fault::Status(403));
    net
}

// spec: NBX-019
#[test]
fn nbx_019_every_page_keeps_the_budget_and_the_pages_end() {
    let net = everywhere();
    let paths: Vec<&str> = crate::kinds::KINDS.iter().map(|k| k.path).collect();
    let account = account(URL, values(&paths, &["f1", "f2", "f3", "f4", "f5"]));
    // (11 type facts, 110 probes and 165 searches, 33 name streams and 33 site streams, at most 24 a page)
    let (found, pages) = every_page(&net, &account, "north two three");
    assert_eq!(found.iter().collect::<std::collections::BTreeSet<_>>().len(), 11, "{found:?}");
    assert!(pages <= 20, "{pages}");
}

// spec: NBX-019
#[test]
fn nbx_019_the_names_and_sites_are_asked_first_as_without_custom_fields() {
    let paths: Vec<&str> = crate::kinds::KINDS.iter().map(|k| k.path).collect();
    let first = |fields: &[&str]| {
        let net = everywhere();
        page(&net, &account(URL, values(&paths, fields)), "north two three", "");
        let mut names: Vec<String> = asked_since(&net, 0).into_iter().filter(|u| u.contains("?q=")).map(|u| u.split("&fields=").next().unwrap().to_string()).collect();
        names.sort();
        names
    };
    assert_eq!(first(&["f1", "f2"]), first(&[]));
}

// spec: NBX-020
#[test]
fn nbx_020_the_definitions_are_read_once_and_name_only_the_set_fields() {
    let net = lab();
    let account = rooms(&["wing", "no__name", "code"]);
    page(&net, &account, "north", "");
    page(&net, &account, "south", "");
    let asked: Vec<String> = asked_since(&net, 0).into_iter().filter(|u| u.starts_with("extras/custom-fields/")).collect();
    assert_eq!(asked, ["extras/custom-fields/?name=wing&name=code&limit=100&fields=name,label,type,filter_logic,object_types,related_object_type,choice_set"]);
}

// spec: NBX-019
#[test]
fn nbx_019_a_failure_about_custom_fields_leaves_the_other_hits_and_a_refused_token_ends_all() {
    let mut net = lab();
    net.faults.insert("extras/custom-fields/", Fault::Status(500));
    let found = page(&net, &rooms(&["wing"]), "224", "");
    assert_eq!(titles(&found), ["224"]);
    assert!(found.next.is_some(), "the fields are asked on the next page");
    net.faults.insert("extras/custom-fields/", Fault::Status(401));
    assert_eq!(run(&net, &rooms(&["wing"]), "224", 20, Some("")).unwrap_err(), "NetBox refused the token.");
}

// spec: NBX-019
#[test]
fn nbx_019_a_related_list_that_may_not_be_viewed_is_not_asked_again() {
    let mut net = lab();
    net.faults.insert("tenancy/tenants/", Fault::Status(403));
    let account = rooms(&["owner"]);
    let found = page(&net, &account, "walnut", "");
    assert!(found.hits.is_empty() && found.next.is_none());
    let before = net.urls().len();
    page(&net, &account, "walnut", "");
    assert!(asked_since(&net, before).iter().all(|u| !u.starts_with("tenancy/")));
}
