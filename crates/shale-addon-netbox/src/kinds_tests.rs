use super::*;
use serde_json::json;

fn kind(path: &str) -> &'static Kind {
    KINDS.iter().find(|k| k.path == path).expect("a type")
}

// spec: NBX-007
#[test]
fn nbx_007_every_kind_of_value_is_read_as_text() {
    for (value, text) in [
        (json!("a"), "a"),
        (json!(12.0), "12"),
        (json!(1.5), "1.5"),
        (json!({"value": "active", "label": "Active"}), "Active"),
        (json!({"name": "", "display": "d"}), "d"),
        (json!(null), ""),
        (json!(true), ""),
        (json!([1]), ""),
        (json!({"name": 5}), ""),
    ] {
        assert_eq!(named(&value), text, "{value}");
    }
}

// spec: NBX-005
#[test]
fn nbx_005_an_object_is_named_by_its_name_else_display_else_number() {
    let devices = kind("dcim/devices");
    assert_eq!(devices.title(&json!({"name": "sw1", "display": "x"}), 1), "sw1");
    assert_eq!(devices.title(&json!({"name": null, "display": "Acme X (1)"}), 1), "Acme X (1)");
    assert_eq!(devices.title(&json!({"name": "\u{0007}"}), 3), "Device 3");
    assert_eq!(kind("ipam/ip-addresses").title(&json!({"address": "10.0.0.1/24", "display": "other"}), 1), "10.0.0.1/24");
}

// spec: NBX-005
#[test]
fn nbx_005_a_row_tells_status_and_site_or_what_an_address_is_on() {
    let k = kind("dcim/devices");
    assert_eq!(k.detail(&json!({"status": {"label": "Active"}, "site": {"name": "Berlin"}})), "Active · Berlin");
    assert_eq!(k.detail(&json!({"scope_type": "dcim.site", "scope": {"name": "Berlin"}})), "Berlin");
    assert_eq!(k.detail(&json!({"scope_type": "dcim.region", "scope": {"name": "EU"}})), "");
    assert_eq!(k.detail(&json!({"status": {"label": "Active"}, "assigned_object": {"name": "eth0", "virtual_machine": {"name": "vm1"}}})), "eth0 on vm1");
    assert_eq!(k.detail(&json!({"assigned_object": {"name": "eth0"}})), "eth0");
    let room = kind("dcim/locations");
    assert_eq!(room.detail(&json!({"status": {"label": "Planned"}, "site": {"name": "Berlin"}, "parent": {"name": "Floor 2"}})), "Planned · Berlin · Floor 2");
    assert_eq!(room.detail(&json!({"status": {"label": "Active"}, "site": {"name": "Berlin"}, "parent": null})), "Active · Berlin");
    let vlans = kind("ipam/vlans");
    assert_eq!(vlans.detail(&json!({"vid": 100, "status": {"label": "Active"}})), "VLAN 100 · Active");
    assert_eq!(vlans.detail(&json!({"vid": 7})), "VLAN 7");
}

// spec: NBX-007
#[test]
fn nbx_007_every_field_a_card_shows_is_asked_for() {
    for k in &KINDS {
        for f in k.fields {
            let read = match f.key {
                "manufacturer" | "type" => "type",
                "cpu" => "vcpus",
                // the VLAN field of a VLAN itself is its ID
                "vlan" if k.path == "ipam/vlans" => "vid",
                other => other,
            };
            assert!(k.card_fields.split(',').any(|c| c.ends_with(read)), "{} does not ask for {read}", k.path);
        }
        assert!(k.search_fields.split(',').any(|c| c == k.name_key), "{}", k.path);
    }
}
