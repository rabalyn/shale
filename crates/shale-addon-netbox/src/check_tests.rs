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
