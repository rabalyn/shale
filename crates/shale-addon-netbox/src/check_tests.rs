use super::*;
use crate::fake_server::{account, filled, FakeNetbox, Fault, URL};
use serde_json::json;

fn checked(net: &FakeNetbox) -> Result<Vec<String>, String> {
    let answer = run(net, &account(URL, json!({})))?;
    Ok(serde_json::from_value(answer["lines"].clone()).expect("lines"))
}

// spec: NBX-009
#[test]
fn nbx_009_the_version_and_the_types_that_may_be_viewed_are_told() {
    let net = filled(URL);
    assert_eq!(checked(&net).unwrap(), ["NetBox 4.5.2.", "May view: devices, virtual machines, IP addresses, prefixes, VLANs, sites, locations."]);
    assert_eq!(net.urls().len(), 8, "the status and one row of each chosen type");
    assert!(net.urls().contains(&format!("{URL}/api/dcim/devices/?limit=1&fields=id")));
}

// spec: NBX-009
#[test]
fn nbx_009_a_missing_permission_and_an_old_version_are_named() {
    let mut net = filled(URL);
    net.version = "4.0.11";
    net.faults.insert("ipam/vlans/", Fault::Status(403));
    net.faults.insert("dcim/sites/", Fault::Status(500));
    assert_eq!(
        checked(&net).unwrap(),
        ["NetBox 4.0.11 (older than 4.1, not tested).", "May view: devices, virtual machines, IP addresses, prefixes, locations.", "May not view: VLANs.", "Not checked, sites: NetBox answered with an error (500)."]
    );
}

// spec: NBX-009
#[test]
fn nbx_009_a_version_that_is_none_is_said_to_be_untested() {
    for version in ["", "latest", "4"] {
        assert_eq!(older(version), None, "{version}");
    }
    assert_eq!((older("3.7.8"), older("4.1-beta1"), older("10.0.0")), (Some(true), Some(false), Some(false)));
    assert_eq!(version_line(&json!({})), "NetBox did not tell its version (not tested).");
}

// spec: NBX-008
#[test]
fn nbx_008_a_token_netbox_does_not_take_fails_the_check_with_one_request() {
    let mut net = filled(URL);
    net.bad_token = true;
    assert_eq!(checked(&net).unwrap_err(), "NetBox refused the token.");
    assert_eq!(net.urls(), [format!("{URL}/api/status/")]);
}

// spec: NBX-008
#[test]
fn nbx_008_a_check_that_cannot_log_in_or_reach_the_server_fails() {
    for (path, fault, words) in [
        ("status/", Fault::Status(401), "NetBox refused the token."),
        ("status/", Fault::Body("<html>"), "This address answers, but not as a NetBox."),
        ("status/", Fault::Status(403), "NetBox refused the token."),
        ("dcim/sites/", Fault::Status(401), "NetBox refused the token."),
    ] {
        let mut net = filled(URL);
        net.faults.insert(path, fault);
        assert_eq!(checked(&net).unwrap_err(), words);
    }
}

/// The lines about custom fields of a check of these types and fields.
fn custom_lines(net: &FakeNetbox, types: &[&str], fields: &[&str]) -> Vec<String> {
    let mut values = json!({"custom_fields": fields.iter().map(|n| json!({"name": n})).collect::<Vec<_>>()});
    for kind in crate::kinds::KINDS.iter() {
        values[kind.setting] = types.contains(&kind.path).into();
    }
    let answer = run(net, &account(URL, values)).unwrap();
    let lines: Vec<String> = serde_json::from_value(answer["lines"].clone()).expect("lines");
    // (the version and "May view" come first)
    lines[2..].to_vec()
}

fn with_fields() -> FakeNetbox {
    let mut net = FakeNetbox::new(URL);
    net.define("wing", "text", "loose", &["dcim.location"]);
    net.define("secret", "text", "disabled", &["dcim.location", "dcim.rack"]);
    net.define("when", "date", "loose", &["dcim.location"]);
    net.define("seat", "integer", "loose", &["dcim.rack"]);
    net.define_with("grade", "select", "loose", &["dcim.location"], json!({"choice_set": {"id": 4}}));
    net.define_with("owner", "object", "loose", &["dcim.location"], json!({"related_object_type": "dcim.interface"}));
    net.put("extras/custom-field-choice-sets", json!({"id": 4, "extra_choices": [["g1", "Gold"]], "base_choices": null}));
    let custom = json!({"wing": "north", "secret": "x", "when": null, "grade": null, "owner": null});
    net.put("dcim/locations", json!({"id": 1, "name": "224", "custom_fields": custom}));
    net.put("dcim/racks", json!({"id": 2, "name": "r", "custom_fields": {"secret": "x", "seat": 3}}));
    net
}

// spec: NBX-020
#[test]
fn nbx_020_the_check_says_where_each_field_is_searched_or_why_not() {
    let net = with_fields();
    let lines = custom_lines(&net, &["dcim/locations", "dcim/racks"], &["wing", "secret", "when", "seat", "nothing"]);
    assert_eq!(
        lines,
        [
            "Field wing: searched in locations.",
            "Field secret: Not in locations, racks: its filter is switched off.",
            "Field when: Not in locations: its kind cannot be searched.",
            "Field seat: searched in racks (whole numbers).",
            "Field nothing: not searched: NetBox has no field of this name.",
            "Fields that could be set: grade.",
        ]
    );
}

// spec: NBX-020
#[test]
fn nbx_020_the_check_names_a_wrong_name_and_a_sixth_field_and_an_unknown_related_type() {
    let net = with_fields();
    let lines = custom_lines(&net, &["dcim/locations"], &["no-dash", "owner", "b", "c", "d", "e", "f"]);
    assert_eq!(lines[0], "Not a custom field name: no-dash.");
    assert_eq!(lines[1], "Only 5 custom fields are searched, not: f.");
    assert_eq!(lines[2], "Field owner: Not in locations: it points to dcim.interface, which cannot be looked up.");
    assert!(lines.len() <= 12, "{lines:?}");
}

// spec: NBX-020
#[test]
fn nbx_020_the_check_without_the_permissions_says_what_it_could_prove() {
    let mut net = with_fields();
    net.faults.insert("extras/custom-fields/", Fault::Status(403));
    let lines = custom_lines(&net, &["dcim/locations", "dcim/racks"], &["wing", "secret", "nothing"]);
    assert_eq!(
        lines,
        [
            "Field wing: searched in locations.",
            "Field secret: Not in locations, racks: its filter is switched off, or it needs the permission extras.view_customfield.",
            "Field nothing: not searched: no chosen type was found to have it.",
            "Without the permission extras.view_customfield, object fields and whole numbers are not searched.",
        ]
    );
    let mut net = with_fields();
    net.faults.insert("extras/custom-field-choice-sets/", Fault::Status(403));
    let lines = custom_lines(&net, &["dcim/locations"], &["grade"]);
    assert_eq!(lines[0], "Field grade: searched in locations.");
    assert_eq!(lines.last().unwrap(), "Choice fields are searched by their stored value; to search the labels, the key needs extras.view_customfieldchoiceset.");
}

// spec: NBX-020
#[test]
fn nbx_020_the_check_stops_after_sixty_requests_and_says_so() {
    let mut net = FakeNetbox::new(URL);
    let fields = ["f1", "f2", "f3", "f4", "f5"];
    let custom: serde_json::Map<String, serde_json::Value> = fields.iter().map(|f| (f.to_string(), json!("x"))).collect();
    let models: Vec<&str> = crate::kinds::KINDS.iter().map(|k| k.model).collect();
    fields.iter().for_each(|f| net.define(f, "text", "loose", &models));
    crate::kinds::KINDS.iter().for_each(|k| net.put(k.path, json!({"id": 1, "name": "one", "custom_fields": custom})));
    net.faults.insert("extras/custom-fields/", Fault::Status(403));
    let types: Vec<&str> = crate::kinds::KINDS.iter().map(|k| k.path).collect();
    let lines = custom_lines(&net, &types, &fields);
    assert_eq!(lines.last().unwrap(), "Not all of the custom fields could be checked (at most 60 requests).");
    // the status, one row of each type and at most 60 about the fields
    assert_eq!(net.urls().len(), 1 + 11 + 60);
}
