use super::*;
use crate::fake_server::{account, record, URL};
use serde_json::json;

fn device() -> &'static Kind {
    &KINDS[0]
}

// spec: NBX-002
#[test]
fn nbx_002_an_address_may_have_a_path_and_loses_what_does_not_belong_to_it() {
    for (typed, api) in [
        ("https://netbox.example", "https://netbox.example/api/status/"),
        (" HTTPS://NetBox.Example:443/netbox/?a=1#x ", "https://netbox.example/netbox/api/status/"),
        ("https://netbox.example:8443//a/b/", "https://netbox.example:8443/a/b/api/status/"),
        ("http://localhost:8000", "http://localhost:8000/api/status/"),
        ("http://[::1]:8000", "http://[::1]:8000/api/status/"),
    ] {
        assert_eq!(Base::parse(typed).unwrap().api("status/"), api, "{typed}");
    }
}

// spec: NBX-002
#[test]
fn nbx_002_an_address_that_is_not_safe_is_refused() {
    let long = format!("https://netbox.example/{}", "a".repeat(2000));
    for bad in [
        "",
        "netbox.example",
        "http://netbox.example",
        "ftp://netbox.example",
        "https://user:pw@netbox.example",
        "https://netbox.example/a/../b",
        "https://netbox.example/%2e%2e",
        "https://netbox.example\\@evil.example",
        "https://netbox.example:99999",
        "https:///path",
        long.as_str(),
    ] {
        assert!(Base::parse(bad).is_err(), "{bad:.80}");
    }
}

// spec: NBX-006
#[test]
fn nbx_006_only_an_address_of_this_server_and_path_is_below_it() {
    let base = Base::parse("https://netbox.example/netbox").unwrap();
    assert_eq!(base.below("https://NETBOX.example:443/netbox/dcim/devices/1/?tab=x"), Some("/dcim/devices/1/"));
    for other in [
        "https://evil.example/netbox/dcim/devices/1/",
        "http://netbox.example/netbox/x",
        "https://netbox.example/netboxes/x",
        "https://netbox.example/dcim/devices/1/",
        "https://netbox.example/netbox/../x",
        "https://netbox.example@evil.example/netbox/x",
    ] {
        assert_eq!(base.below(other), None, "{other}");
    }
    assert_eq!(base.page(device(), 7), "https://netbox.example/netbox/dcim/devices/7/");
}

// spec: NBX-004
#[test]
fn nbx_004_an_account_saved_before_locations_searches_them() {
    // every checkbox of an earlier version as it was saved, devices switched off
    let saved: serde_json::Map<String, serde_json::Value> = crate::kinds::KINDS.iter().filter(|k| k.path != "dcim/locations").map(|k| (k.setting.to_string(), json!(k.on_by_default && k.path != "dcim/devices"))).collect();
    let chosen: Vec<&str> = account(URL, serde_json::Value::Object(saved)).kinds.iter().map(|k| k.plural).collect();
    assert_eq!(chosen, ["virtual machines", "IP addresses", "prefixes", "VLANs", "sites", "locations"]);
}

// spec: NBX-004
#[test]
fn nbx_004_the_first_five_types_sites_and_locations_are_searched_unless_the_account_says_otherwise() {
    let chosen = |values| account(URL, values).kinds.iter().map(|k| k.plural).collect::<Vec<_>>();
    assert_eq!(chosen(json!({})), ["devices", "virtual machines", "IP addresses", "prefixes", "VLANs", "sites", "locations"]);
    assert_eq!(chosen(json!({"search_devices": false, "search_tenants": true})), ["virtual machines", "IP addresses", "prefixes", "VLANs", "sites", "locations", "tenants"]);
    assert!(AccountConfig::from_record("x", &record("no address", json!({}))).is_err());
}
