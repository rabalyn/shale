use super::*;
use crate::fake_server::{account, filled, FakeNetbox, Fault, URL};
use serde_json::json;
use shale_source_protocol::validate::Validate;

fn read(net: &FakeNetbox, url: &str) -> Result<LinkCardAnswer, String> {
    let answer = run(net, &account(&net.base, json!({})), url)?;
    answer.validate().expect("the answer passes the protocol's checks");
    Ok(answer)
}

fn card_of(net: &FakeNetbox, path: &str) -> LinkCard {
    match read(net, &format!("{}/{path}/", net.base)).unwrap() {
        LinkCardAnswer::Card(card) => card,
        other => panic!("no card: {other:?}"),
    }
}

fn pairs(card: &LinkCard) -> Vec<(&str, &str)> {
    card.fields.iter().map(|f| (f.key.as_str(), f.text.as_str())).collect()
}

// spec: NBX-007
#[test]
fn nbx_007_a_device_card_has_its_fields_and_no_comment() {
    let net = filled(URL);
    let card = card_of(&net, "dcim/devices/1");
    assert_eq!((card.title.as_str(), card.kind.as_str(), card.state.as_str(), card.changed.as_str()), ("core-sw1", "Device", "Active", "2026-12-14T10:00:00Z"));
    assert_eq!(card.tags, ["prod"]);
    assert_eq!(
        pairs(&card),
        [
            ("role", "Switch"),
            ("type", "X440"),
            ("manufacturer", "Acme"),
            ("site", "Berlin"),
            ("location", "Room 1"),
            ("rack", "R1"),
            ("position", "12"),
            ("platform", "EOS"),
            ("serial", "SN1"),
            ("asset_tag", "A-1"),
            ("primary_ip4", "10.0.0.1/24"),
            ("tenant", "Ops"),
            ("description", "Core switch"),
            ("cf_x", "1")
        ]
    );
    assert_eq!(net.urls(), [format!("{URL}/api/dcim/devices/1/?fields={},custom_fields", KINDS[0].card_fields)]);
}

// spec: NBX-007, NBX-012
#[test]
fn nbx_007_a_location_card_has_its_fields_and_leaves_out_what_is_empty() {
    let net = filled(URL);
    let card = card_of(&net, "dcim/locations/7");
    assert_eq!((card.title.as_str(), card.kind.as_str(), card.state.as_str()), ("core-room", "Location", "Active"));
    // (no devices: a count of nothing is not shown)
    assert_eq!(pairs(&card), [("site", "Berlin"), ("parent", "core-floor"), ("facility", "F-1"), ("tenant", "Ops"), ("description", "The core of it"), ("rack_count", "2")]);
    assert_eq!(card.tags, ["prod"]);
    let mut bare = FakeNetbox::new(URL);
    bare.put("dcim/locations", json!({"id": 1, "name": "Room", "site": {"name": "Bonn"}, "parent": null, "facility": "", "tenant": null, "rack_count": 0, "device_count": 3}));
    assert_eq!(pairs(&card_of(&bare, "dcim/locations/1")), [("site", "Bonn"), ("device_count", "3")]);
}

// spec: NBX-007
#[test]
fn nbx_007_each_type_gives_a_card_with_one_request() {
    let net = filled(URL);
    for (id, kind) in (1..).zip(KINDS.iter()) {
        let card = card_of(&net, &format!("{}/{id}", kind.path));
        assert_eq!(card.kind, kind.label);
        assert!(!card.title.is_empty() && !card.fields.is_empty(), "{}", kind.label);
    }
    assert_eq!(net.urls().len(), KINDS.len());
}

// spec: NBX-007
#[test]
fn nbx_007_the_values_of_addresses_prefixes_vlans_and_virtual_machines() {
    let net = filled(URL);
    let ip = card_of(&net, "ipam/ip-addresses/3");
    assert!(pairs(&ip).contains(&("assigned_object", "eth0 on core-sw1")) && pairs(&ip).contains(&("vrf", "blue")) && pairs(&ip).contains(&("dns_name", "core.example")));
    let prefix = card_of(&net, "ipam/prefixes/4");
    assert!(pairs(&prefix).contains(&("site", "Berlin")) && pairs(&prefix).contains(&("vlan", "core (100)")));
    assert!(pairs(&card_of(&net, "ipam/vlans/5")).contains(&("vlan", "100")));
    let vm = card_of(&net, "virtualization/virtual-machines/2");
    assert!(pairs(&vm).contains(&("cpu", "4")));
}

// spec: NBX-006
#[test]
fn nbx_006_only_the_page_of_an_object_of_this_netbox_is_read() {
    let base = account("https://host.example/netbox", json!({})).base;
    let found = |url: &str| object_of(&base, url).map(|(k, id)| (k.path, id));
    assert_eq!(found("https://host.example/netbox/dcim/devices/12/"), Some(("dcim/devices", 12)));
    assert_eq!(found("https://host.example/netbox/ipam/ip-addresses/5?tab=x#y"), Some(("ipam/ip-addresses", 5)));
    for bad in [
        "https://host.example/dcim/devices/1/",
        "https://other.example/netbox/dcim/devices/1/",
        "https://host.example/netbox/dcim/devices/",
        "https://host.example/netbox/dcim/devices/0/",
        "https://host.example/netbox/dcim/devices/01/",
        "https://host.example/netbox/dcim/devices/+1/",
        "https://host.example/netbox/dcim/devices/1/edit/",
        "https://host.example/netbox/dcim/devices/1//",
        "https://host.example/netbox/dcim//devices/1/",
        "https://host.example/netbox/dcim/devices/../sites/1/",
        "https://host.example/netbox/users/users/1/",
        "https://host.example/netbox/dcim/devices/99999999999999999999/",
        "https://host.example/netbox/api/dcim/devices/1/",
    ] {
        assert_eq!(found(bad), None, "{bad}");
    }
    let net = filled(URL);
    assert!(read(&net, "https://other.example/dcim/devices/1/").is_err());
    assert!(net.urls().is_empty(), "nothing is asked for an address of another place");
}

// spec: NBX-008
#[test]
fn nbx_008_a_card_that_cannot_be_had_names_the_reason() {
    for (fault, reason) in [
        (Fault::Status(401), LinkNoCard::RefusedKey),
        (Fault::Status(403), LinkNoCard::Forbidden),
        (Fault::Status(404), LinkNoCard::Gone),
        (Fault::Status(429), LinkNoCard::Offline),
        (Fault::Status(500), LinkNoCard::Offline),
        (Fault::Host("timed out"), LinkNoCard::Offline),
    ] {
        let mut net = filled(URL);
        net.faults.insert("dcim/devices/1/", fault);
        assert_eq!(read(&net, &format!("{URL}/dcim/devices/1/")).unwrap(), LinkCardAnswer::Reason(reason));
    }
    assert_eq!(read(&filled(URL), &format!("{URL}/dcim/devices/44/")).unwrap(), LinkCardAnswer::Reason(LinkNoCard::Gone));
}

// spec: NBX-008
#[test]
fn nbx_008_a_403_asks_the_status_once_to_tell_the_token_from_the_permission() {
    let url = format!("{URL}/dcim/devices/1/");
    let mut net = filled(URL);
    net.bad_token = true;
    assert_eq!(read(&net, &url).unwrap(), LinkCardAnswer::Reason(LinkNoCard::RefusedKey));
    assert_eq!(net.urls().len(), 2);
    assert_eq!(net.urls()[1], format!("{URL}/api/status/"));

    let mut net = filled(URL);
    net.faults.insert("dcim/devices/1/", Fault::Status(403));
    assert_eq!(read(&net, &url).unwrap(), LinkCardAnswer::Reason(LinkNoCard::Forbidden));
    assert_eq!(net.urls().len(), 2);

    // an object a constraint hides is not found
    let net = filled(URL);
    assert_eq!(read(&net, &format!("{URL}/dcim/devices/44/")).unwrap(), LinkCardAnswer::Reason(LinkNoCard::Gone));
    assert_eq!(net.urls().len(), 1);
}

// spec: NBX-007
#[test]
fn nbx_007_memory_is_in_megabytes_and_the_disk_only_since_netbox_4_1() {
    for (version, disk) in [("4.5.2", "100 MB"), ("4.1.0", "100 MB"), ("4.0.9", "100")] {
        let mut net = filled(URL);
        net.version = version;
        let card = card_of(&net, "virtualization/virtual-machines/2");
        assert!(pairs(&card).contains(&("memory", "8192 MB")), "{version}");
        assert!(pairs(&card).contains(&("disk", disk)), "{version}: {:?}", pairs(&card));
    }
}

// spec: NBX-008
#[test]
fn nbx_008_an_answer_that_is_not_the_object_is_an_error() {
    for body in ["<html>", "{\"id\": 1", "[]", "{}", "{\"id\": 2, \"name\": \"x\"}"] {
        let mut net = filled(URL);
        net.faults.insert("dcim/devices/1/", Fault::Body(body));
        assert_eq!(read(&net, &format!("{URL}/dcim/devices/1/")).unwrap_err(), "This address answers, but not as a NetBox.", "{body}");
    }
}

// spec: NBX-007
#[test]
fn nbx_007_hostile_values_are_cut_and_cleaned_and_cost_only_their_field() {
    let mut net = FakeNetbox::new(URL);
    let tags: Vec<_> = (0..100).map(|i| json!({"name": format!("t{i}\u{0007}")})).collect();
    net.put("dcim/devices", json!({"id": 1, "name": "n\u{202E}".repeat(999), "status": 7, "role": [1], "serial": "s\r\n\u{0000}".repeat(999), "site": {"name": null}, "rack": "x", "description": "line\n".repeat(999), "tags": tags, "last_updated": "soon", "asset_tag": null}));
    let card = card_of(&net, "dcim/devices/1");
    assert_eq!((card.title.chars().count(), card.tags.len(), card.changed.as_str()), (200, 20, ""));
    assert_eq!(card.fields.iter().map(|f| f.key.as_str()).collect::<Vec<_>>(), ["rack", "serial", "description"]);
    assert!(card.fields.iter().all(|f| f.text.chars().count() <= 500));
}

/// A room with these custom fields.
fn custom_room(custom: serde_json::Value) -> FakeNetbox {
    let mut net = FakeNetbox::new(URL);
    net.put("dcim/locations", json!({"id": 7, "name": "224", "display": "224", "status": {"label": "Active"}, "custom_fields": custom}));
    net
}

// spec: NBX-007
#[test]
fn nbx_007_the_custom_fields_with_a_value_follow_the_known_ones() {
    let walnut = json!({"id": 3, "display": "Walnut Works", "url": "https://netbox.example/api/tenancy/tenants/3/", "name": "Walnut Works"});
    let gold = json!({"value": "g1", "label": "Gold grade"});
    let net = custom_room(json!({
        "a_wing": "north\u{202e}", "b_open": false, "c_seats": 12, "d_grade": gold, "e_grades": [gold, {"value": "s2", "label": "Silver grade"}],
        "f_owner": walnut, "g_owners": [walnut], "h_empty": null, "i_text": "", "j_nested": {"a": 1}, "k_list": [{"a": 1}], "l_json": [], "status_note": "kept"
    }));
    let card = card_of(&net, "dcim/locations/7");
    let custom: Vec<(&str, &str, &str)> = card.fields.iter().filter(|f| f.key.starts_with("cf_")).map(|f| (f.key.as_str(), f.label.as_str(), f.text.as_str())).collect();
    assert_eq!(
        custom,
        [
            ("cf_a_wing", "A wing", "north"),
            ("cf_b_open", "B open", "no"),
            ("cf_c_seats", "C seats", "12"),
            ("cf_d_grade", "D grade", "Gold grade"),
            ("cf_e_grades", "E grades", "Gold grade, Silver grade"),
            ("cf_f_owner", "F owner", "Walnut Works"),
            ("cf_g_owners", "G owners", "Walnut Works"),
            ("cf_status_note", "Status note", "kept"),
        ]
    );
    assert_eq!(net.urls().len(), 1, "no further request");
}

// spec: NBX-007
#[test]
fn nbx_007_a_card_shows_at_most_twenty_custom_fields() {
    let many: serde_json::Map<String, serde_json::Value> = (0..30).map(|i| (format!("f{i:02}"), json!("x"))).collect();
    let card = card_of(&custom_room(many.into()), "dcim/locations/7");
    assert_eq!(card.fields.iter().filter(|f| f.key.starts_with("cf_")).count(), 20);
}

// spec: NBX-007
#[test]
fn nbx_007_a_custom_field_takes_the_label_of_its_definition_and_json_is_left_out() {
    let mut net = custom_room(json!({"wing": "north", "raw": "[1]"}));
    net.define_with("wing", "text", "loose", &["dcim.location"], json!({"label": "Wing of the house"}));
    net.define("raw", "json", "loose", &["dcim.location"]);
    let record = json!({"custom_fields": [{"name": "wing"}, {"name": "raw"}]});
    let account = account(URL, record);
    let definitions = crate::facts::fetch(&net, &account, &crate::facts::Want::Definitions).unwrap();
    account.facts().learn(&crate::facts::Want::Definitions, definitions);
    let LinkCardAnswer::Card(card) = run(&net, &account, &format!("{URL}/dcim/locations/7/")).unwrap() else { panic!("a card") };
    assert_eq!(card.fields.iter().filter(|f| f.key.starts_with("cf_")).map(|f| f.label.as_str()).collect::<Vec<_>>(), ["Wing of the house"]);
}
