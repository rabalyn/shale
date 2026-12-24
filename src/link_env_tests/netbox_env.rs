//! The real helper `shale-source-netbox` against the real NetBox 4.7 of `tests/netbox-env/` (DEV-223, NBX-001 to NBX-009). Every value that is
//! asserted here is one that `tests/netbox-env/seed_netbox.py` writes.

use super::{field, server, tokens, turn, Rig, Row};
use crate::link_card::{sentence, Why};
use shale_source_protocol::LinkNoCard;
use std::io::{Read, Write};
use std::net::TcpStream;

const BASE: &str = "http://127.0.0.1:18120";

/// A type that the add-on lists, and the seeded object of it that is looked for.
struct Seeded {
    setting: &'static str,
    plural: &'static str,
    /// the label of the type, the start of a row's detail
    kind: &'static str,
    path: &'static str,
    query: &'static str,
    title: &'static str,
    fields: &'static [(&'static str, &'static str)],
}

const SEEDED: [Seeded; 11] = [
    Seeded {
        setting: "search_devices",
        plural: "devices",
        kind: "Device",
        path: "dcim/devices",
        query: "lantern-router",
        title: "lantern-router-01",
        fields: &[
            ("Role", "lantern-router"),
            ("Type", "LW-R640"),
            ("Manufacturer", "Lantern Works"),
            ("Site", "lantern-site-berlin"),
            ("Location", "lantern-hall-a"),
            ("Rack", "lantern-rack-01"),
            ("Position", "10"),
            ("Platform", "LanternOS 9"),
            ("Serial number", "LW-SN-0001"),
            ("Asset tag", "LW-AT-0001"),
            ("Primary IPv4", "192.0.2.10"),
            ("Primary IPv6", "2001:db8:0:1::10"),
            ("Cluster", "lantern-cluster-01"),
            ("Tenant", "Lantern Labs"),
            ("Description", "lantern router of hall A"),
        ],
    },
    Seeded {
        setting: "search_virtual_machines",
        plural: "virtual machines",
        kind: "Virtual machine",
        path: "virtualization/virtual-machines",
        query: "lantern-vm",
        title: "lantern-vm-01",
        fields: &[
            ("Role", "lantern-router"),
            ("Site", "lantern-site-berlin"),
            ("Cluster", "lantern-cluster-01"),
            ("Platform", "LanternOS 9"),
            ("Serial number", "LW-VM-0001"),
            ("Primary IPv4", "192.0.2.20"),
            ("Primary IPv6", "2001:db8:0:1::20"),
            ("vCPUs", "4"),
            ("Memory", "8192 MB"),
            ("Disk", "102400 MB"),
            ("Tenant", "Lantern Labs"),
            ("Description", "lantern virtual machine"),
        ],
    },
    Seeded {
        setting: "search_ip_addresses",
        plural: "IP addresses",
        kind: "IP address",
        path: "ipam/ip-addresses",
        query: "lantern-router-01.example.org",
        title: "192.0.2.10/24",
        fields: &[
            ("Role", "VIP"),
            ("VRF", "lantern-vrf"),
            ("DNS name", "lantern-router-01.example.org"),
            ("Assigned to", "eth0 on lantern-router-01"),
            ("Tenant", "Lantern Labs"),
            ("Description", "lantern address of lantern-router-01.example.org"),
        ],
    },
    Seeded {
        setting: "search_prefixes",
        plural: "prefixes",
        kind: "Prefix",
        path: "ipam/prefixes",
        query: "lantern net v4",
        title: "192.0.2.0/24",
        fields: &[("Role", "lantern-net"), ("Site", "lantern-site-berlin"), ("VRF", "lantern-vrf"), ("VLAN", "110"), ("Tenant", "Lantern Labs"), ("Description", "lantern net v4")],
    },
    Seeded {
        setting: "search_vlans",
        plural: "VLANs",
        kind: "VLAN",
        path: "ipam/vlans",
        query: "lantern-users",
        title: "lantern-users",
        fields: &[("Role", "lantern-net"), ("Site", "lantern-site-berlin"), ("Tenant", "Lantern Labs"), ("Description", "lantern users")],
    },
    Seeded { setting: "search_sites", plural: "sites", kind: "Site", path: "dcim/sites", query: "lantern-site", title: "lantern-site-berlin", fields: &[("Tenant", "Lantern Labs"), ("Description", "lantern site in the invented city")] },
    Seeded {
        setting: "search_locations",
        plural: "locations",
        kind: "Location",
        path: "dcim/locations",
        query: "lantern-hall",
        title: "lantern-hall-a",
        fields: &[("Site", "lantern-site-berlin"), ("Parent location", "lantern-floor-1"), ("Facility", "LW-FAC-A"), ("Tenant", "Lantern Labs"), ("Description", "lantern hall on the first floor"), ("Racks", "1"), ("Devices", "1")],
    },
    Seeded {
        setting: "search_racks",
        plural: "racks",
        kind: "Rack",
        path: "dcim/racks",
        query: "lantern-rack",
        title: "lantern-rack-01",
        fields: &[
            ("Role", "lantern-compute"),
            ("Type", "LW-42U"),
            ("Site", "lantern-site-berlin"),
            ("Location", "lantern-hall-a"),
            ("Serial number", "LW-RACK-SN-001"),
            ("Asset tag", "LW-RACK-001"),
            ("Tenant", "Lantern Labs"),
            ("Description", "lantern rack of hall A"),
        ],
    },
    Seeded {
        setting: "search_circuits",
        plural: "circuits",
        kind: "Circuit",
        path: "circuits/circuits",
        query: "lantern-circuit",
        title: "lantern-circuit-01",
        fields: &[("Type", "lantern-fibre"), ("Provider", "Lantern Carrier"), ("Tenant", "Lantern Labs"), ("Description", "lantern circuit to the invented carrier")],
    },
    Seeded {
        setting: "search_clusters",
        plural: "clusters",
        kind: "Cluster",
        path: "virtualization/clusters",
        query: "lantern-cluster",
        title: "lantern-cluster-01",
        fields: &[("Type", "lantern-hypervisor"), ("Site", "lantern-site-berlin"), ("Tenant", "Lantern Labs"), ("Description", "lantern cluster of the lab")],
    },
    Seeded { setting: "search_tenants", plural: "tenants", kind: "Tenant", path: "tenancy/tenants", query: "Lantern Labs", title: "Lantern Labs", fields: &[("Description", "lantern tenant of the invented lab")] },
];

/// The account with the token `name` of the seed that searches the types `on`.
fn rig_at(url: &str, token: &str, on: &[&str]) -> Rig {
    let values: Vec<(&str, bool)> = SEEDED.iter().map(|s| (s.setting, on.contains(&s.setting))).collect();
    Rig::new("netbox", url, "token", token, &values)
}

fn rig(name: &str, on: &[&str]) -> Rig {
    let tokens = tokens("netbox-env");
    let token = tokens.get(name).unwrap_or_else(|| panic!("the seed wrote no {name}"));
    rig_at(BASE, token, on)
}

fn all() -> Vec<&'static str> {
    SEEDED.iter().map(|s| s.setting).collect()
}

/// The status line and headers of the answer to a `GET` of the page `path`, no redirect followed.
fn page(path: &str) -> String {
    let at = BASE.trim_start_matches("http://");
    let mut stream = TcpStream::connect(at).expect("NetBox listens");
    write!(stream, "GET {path} HTTP/1.1\r\nHost: {at}\r\nConnection: close\r\n\r\n").expect("the request is sent");
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).expect("the answer arrives");
    let text = String::from_utf8_lossy(&answer);
    text.split("\r\n\r\n").next().unwrap_or_default().to_string()
}

/// NBX-006: the link is a page the server serves (it asks to sign in first) and its object is there for the token.
fn assert_link_is_served(url: &str, path: &str) {
    let below = url.strip_prefix(BASE).unwrap_or_else(|| panic!("{url} is not on the account's server"));
    assert!(below.starts_with(&format!("/{path}/")), "{url}");
    let head = page(below);
    let served = head.starts_with("HTTP/1.1 200") || (head.starts_with("HTTP/1.1 302") && head.to_ascii_lowercase().contains("/login/"));
    assert!(served, "{url} is not served: {head}");
    let bearer = format!("Authorization: Bearer {}", tokens("netbox-env")["NETBOX_VIEWER_V2"]);
    let (status, _) = server("GET", &format!("{BASE}/api{below}"), &[&bearer], "");
    assert_eq!(status, 200, "{url}: the object is not there");
}

fn only<'a>(rows: &'a [Row], title: &str) -> &'a Row {
    rows.iter().find(|r| r.label == title).unwrap_or_else(|| panic!("no row {title} in {rows:?}"))
}

fn assert_card_of(seeded: &Seeded) {
    let mut rig = rig("NETBOX_VIEWER_V2", &[seeded.setting]);
    let (rows, hint) = rig.search(seeded.query);
    assert_eq!(hint, None, "{}: {rows:?}", seeded.plural);
    let row = only(&rows, seeded.title);
    assert!(row.detail.starts_with(seeded.kind), "{row:?}");
    assert!(row.download.is_none(), "an object has no file: {row:?}");
    assert_link_is_served(&row.url, seeded.path);
    let card = rig.card(&row.url).unwrap_or_else(|why| panic!("{}: {why:?}", seeded.plural));
    assert!(card.title.contains(seeded.title), "{}", card.title);
    assert_eq!(card.kind, seeded.kind);
    for (label, value) in seeded.fields {
        assert!(field(&card, label).contains(value), "{}: {label} is {:?}, not {value}", seeded.plural, field(&card, label));
    }
    if !matches!(seeded.setting, "search_sites" | "search_tenants" | "search_vlans") {
        assert!(card.tags.iter().any(|t| t == "lantern-core"), "{}: {:?}", seeded.plural, card.tags);
    }
}

// spec: NBX-004, NBX-006, NBX-007
#[test]
#[ignore = "needs tests/netbox-env/netbox-env.sh up"]
fn nbx_007_every_type_is_found_links_to_a_page_and_shows_the_seeded_values() {
    let _turn = turn();
    for seeded in &SEEDED {
        assert_card_of(seeded);
    }
}

// spec: NBX-005
#[test]
#[ignore = "needs tests/netbox-env/netbox-env.sh up"]
fn nbx_005_two_vlans_of_one_name_are_told_apart_by_their_ids() {
    let _turn = turn();
    let mut rig = rig("NETBOX_VIEWER_V2", &["search_vlans"]);
    let (rows, _) = rig.search("lantern-users");
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_ne!(rows[0].url, rows[1].url);
    for vid in ["VLAN 110", "VLAN 210"] {
        let row = rows.iter().find(|r| r.detail.contains(vid)).unwrap_or_else(|| panic!("no row for {vid}: {rows:?}"));
        let card = rig.card(&row.url).expect("a card");
        assert_eq!(field(&card, "VLAN"), vid.trim_start_matches("VLAN "), "{vid}");
    }
}

// spec: NBX-005, NBX-012
#[test]
#[ignore = "needs tests/netbox-env/netbox-env.sh up"]
fn nbx_005_two_rooms_of_one_name_are_told_apart_by_status_and_parent() {
    let _turn = turn();
    let mut rig = rig("NETBOX_VIEWER_V2", &["search_locations"]);
    let (rows, _) = rig.search("lantern-room-12");
    assert_eq!(rows.len(), 2, "{rows:?}");
    for detail in ["Location · Planned · lantern-site-berlin · lantern-floor-1", "Location · Active · lantern-site-berlin · lantern-hall-a"] {
        assert!(rows.iter().any(|r| r.detail == detail), "no {detail}: {rows:?}");
    }
}

// spec: NBX-012
#[test]
#[ignore = "needs tests/netbox-env/netbox-env.sh up"]
fn nbx_012_netbox_finds_a_location_by_its_facility_and_not_by_its_site() {
    let _turn = turn();
    let mut rig = rig("NETBOX_VIEWER_V2", &["search_locations"]);
    only(&rig.search("LW-FAC-A").0, "lantern-hall-a");
    let (rows, _) = rig.search("lantern-site-berlin");
    assert!(rows.is_empty(), "{rows:?}");
}

// spec: NBX-004
#[test]
#[ignore = "needs tests/netbox-env/netbox-env.sh up"]
fn nbx_004_an_ipv6_address_is_found_by_its_name() {
    let _turn = turn();
    let mut rig = rig("NETBOX_VIEWER_V2", &["search_ip_addresses"]);
    let (rows, _) = rig.search("lantern-vm-01-v6.example.org");
    let row = only(&rows, "2001:db8:0:1::20/64");
    assert!(row.detail.contains("eth0 on lantern-vm-01"), "{row:?}");
}

// spec: NBX-003, NBX-009, EXT-443
#[test]
#[ignore = "needs tests/netbox-env/netbox-env.sh up"]
fn nbx_009_the_check_accepts_both_kinds_of_token_and_names_the_version_and_the_types() {
    let _turn = turn();
    for name in ["NETBOX_VIEWER_V2", "NETBOX_VIEWER_V1"] {
        let mut rig = rig(name, &all());
        let said = rig.check().unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(said.starts_with("NetBox 4.7"), "{name}: {said}");
        let plurals: Vec<&str> = SEEDED.iter().map(|s| s.plural).collect();
        assert!(said.contains(&format!("May view: {}.", plurals.join(", "))), "{name}: {said}");
        assert!(!said.contains("May not view"), "{name}: {said}");
        let (rows, hint) = rig.search("lantern-router");
        assert_eq!(hint, None, "{name}");
        only(&rows, "lantern-router-01");
    }
}

// spec: NBX-008, NBX-009
#[test]
#[ignore = "needs tests/netbox-env/netbox-env.sh up"]
fn nbx_009_a_type_the_token_may_not_view_is_left_out_and_named_by_the_check() {
    let _turn = turn();
    let chosen = ["search_devices", "search_virtual_machines", "search_sites", "search_locations", "search_vlans"];
    let mut partial = rig("NETBOX_PARTIAL", &chosen);
    let said = partial.check().expect("the token is good");
    assert!(said.contains("May view: devices, sites."), "{said}");
    assert!(said.contains("May not view: virtual machines, VLANs, locations."), "{said}");
    let (rows, _) = partial.search("lantern");
    assert!(!rows.is_empty(), "the types it may view are searched");
    for row in &rows {
        assert!(row.detail.starts_with("Device") || row.detail.starts_with("Site"), "{row:?}");
    }
    let vlan = rig("NETBOX_VIEWER_V2", &["search_vlans"]).search("lantern-users").0.swap_remove(0);
    let why = partial.card(&vlan.url).expect_err("the token may not view VLANs");
    assert_eq!(why, Why::Reason(LinkNoCard::Forbidden));
    assert_eq!(sentence(&why, "NetBox"), "This key is not allowed to read this.");
}

// spec: NBX-011, EXT-461
#[test]
#[ignore = "needs tests/netbox-env/netbox-env.sh up"]
fn nbx_011_more_objects_than_a_page_holds_are_all_reached_by_asking_for_the_next_one() {
    let _turn = turn();
    let mut rig = rig("NETBOX_VIEWER_V2", &["search_ip_addresses"]);
    let (first, _) = rig.search("beacon");
    assert_eq!(first.len(), 20, "one page");
    let (rows, pages) = rig.search_all("beacon");
    let listed: std::collections::BTreeSet<&str> = rows.iter().map(|r| r.url.as_str()).collect();
    assert_eq!((rows.len(), listed.len(), pages), (25, 25, 2), "{rows:?}");
}

/// A token that the server does not accept, at a server that is there.
fn assert_refused(token: &str, url: &str) {
    let mut rig = rig_at(BASE, token, &["search_devices"]);
    assert_eq!(rig.check(), Err("NetBox refused the token.".to_string()));
    let (rows, hint) = rig.search("lantern-router");
    assert!(rows.is_empty(), "{rows:?}");
    assert_eq!(hint, Some(crate::i18n::tr("link-search-failed")));
    let why = rig.card(url).expect_err("no card");
    assert_eq!(why, Why::Reason(LinkNoCard::RefusedKey));
    let said = sentence(&why, "NetBox");
    assert!(said.contains("refused the key"), "{said}");
}

// spec: NBX-008
#[test]
#[ignore = "needs tests/netbox-env/netbox-env.sh up"]
fn nbx_008_a_token_that_is_unknown_or_expired_is_refused_in_words() {
    let _turn = turn();
    let url = rig("NETBOX_VIEWER_V2", &["search_devices"]).search("lantern-router").0.swap_remove(0).url;
    assert_refused("nbt_AAAAAAAAAAAA.0000000000000000000000000000000000000000", &url);
    assert_refused(&tokens("netbox-env")["NETBOX_EXPIRED"], &url);
}

// spec: NBX-008
#[test]
#[ignore = "needs tests/netbox-env/netbox-env.sh up"]
fn nbx_008_a_server_that_is_gone_is_said_as_such() {
    let _turn = turn();
    let closed = crate::http_curl::tests::closed_port();
    let url = format!("http://127.0.0.1:{}", closed.port);
    let mut rig = rig_at(&url, &tokens("netbox-env")["NETBOX_VIEWER_V2"], &["search_devices"]);
    assert_eq!(rig.check(), Err("NetBox cannot be reached.".to_string()));
    let (rows, hint) = rig.search("lantern-router");
    assert!(rows.is_empty(), "{rows:?}");
    assert_eq!(hint, Some(crate::i18n::tr("link-search-failed")));
    let why = rig.card(&format!("{url}/dcim/devices/1/")).expect_err("no card");
    assert_eq!(why, Why::Reason(LinkNoCard::Offline));
    assert_eq!(sentence(&why, "NetBox"), "The server cannot be reached.");
}

// spec: NBX-017
#[test]
#[ignore = "needs tests/netbox-env/netbox-env.sh up"]
fn nbx_017_a_site_name_and_a_room_name_find_the_room_of_that_site() {
    let _turn = turn();
    let mut rig = rig("NETBOX_VIEWER_V2", &["search_locations"]);
    for city in ["kiel", "berlin"] {
        let (rows, hint) = rig.search(&format!("{city} room-224"));
        assert_eq!((rows.len(), hint), (1, None), "{city}: {rows:?}");
        assert!(rows[0].label == "lantern-room-224" && rows[0].detail.contains(city), "{rows:?}");
    }
}

/// The account of `token` that searches locations and these custom fields.
fn rooms_rig(token: &str, fields: &[&str]) -> Rig {
    let mut rig = rig(token, &["search_locations"]);
    let rows: Vec<serde_json::Value> = fields.iter().map(|n| serde_json::json!({"name": n})).collect();
    rig.addons[rig.id]["accounts"][0]["custom_fields"] = rows.into();
    rig.app.sync_accounts(&rig.addons, &[], &crate::vault_state::VaultSettings::default());
    rig.app.follow_link_searches(&rig.addons, &[], &rig.enabled, || {});
    rig
}

const FIELDS: [&str; 5] = ["lantern_wing", "lantern_code", "lantern_secret", "lantern_grade", "lantern_owner"];

/// The hall is found for each word, and the row says the field and its value.
fn assert_hall(rig: &mut Rig, found: &[(&str, &str)]) {
    for (word, said) in found {
        let (rows, hint) = rig.search_all_or_first(word);
        assert_eq!(hint, None, "{word}: {rows:?}");
        let row = only(&rows, "lantern-hall-a");
        assert!(row.detail.starts_with(&format!("Location · {said}")), "{word}: {row:?}");
    }
}

impl Rig {
    /// The rows of every page for `text`; the muted line of the first one when there is none.
    fn search_all_or_first(&mut self, text: &str) -> (Vec<Row>, Option<String>) {
        let (rows, hint) = self.search(text);
        if hint.is_some() {
            return (rows, hint);
        }
        (self.search_all(text).0, None)
    }
}

// spec: NBX-019, NBX-020
#[test]
#[ignore = "needs tests/netbox-env/netbox-env.sh up"]
fn nbx_019_a_room_is_found_by_each_kind_of_custom_field() {
    let _turn = turn();
    let mut rig = rooms_rig("NETBOX_CUSTOM", &FIELDS);
    assert_hall(&mut rig, &[("thwin", "Lantern wing: northwing"), ("77-a", "Lantern code: LW-77-AB"), ("gold", "Lantern grade: Gold grade"), ("labs", "Lantern owner: Lantern Labs")]);
    // the filter of a switched off field is ignored by NetBox and not asked: nothing is listed wrongly
    let (rows, _) = rig.search("hushhush");
    assert!(rows.is_empty(), "{rows:?}");
    let mut seats = rooms_rig("NETBOX_CUSTOM", &["lantern_seats"]);
    assert_hall(&mut seats, &[("4711", "Lantern seats: 4711")]);
}

// spec: NBX-019, NBX-020
#[test]
#[ignore = "needs tests/netbox-env/netbox-env.sh up"]
fn nbx_020_without_a_permission_only_what_is_proven_is_searched() {
    let _turn = turn();
    let mut plain = rooms_rig("NETBOX_CUSTOM_VALUES", &FIELDS);
    assert_hall(&mut plain, &[("g1", "Lantern grade: Gold grade")]);
    assert!(plain.search("gold").0.is_empty(), "the labels need the permission for choice sets");
    assert!(plain.check().expect("a good token").contains("stored value"));
    let mut bare = rooms_rig("NETBOX_VIEWER_V2", &FIELDS);
    assert_hall(&mut bare, &[("thwin", "Lantern wing: northwing"), ("77-a", "Lantern code: LW-77-AB"), ("g1", "Lantern grade: Gold grade")]);
    for word in ["gold", "labs", "hushhush", "zzz-nothing"] {
        let (rows, _) = bare.search(word);
        assert!(rows.is_empty(), "{word}: {rows:?}");
    }
    assert!(bare.check().expect("a good token").contains("extras.view_customfield"));
}
