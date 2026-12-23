//! The made-up answers of the NetBox and the Immich add-on for `shale --screenshot` (DEV-007): what a search and a card give, shaped and
//! worded as the helpers write them (`crates/shale-addon-netbox`, `crates/shale-addon-immich`). Only the answers are made up: they go
//! through the checks of a real answer ([`super::link_source`]) and the real code draws them. A window has this only after a demo view of
//! a screenshot run set it (`AddonsApp::link_demo`); then no search and no card is sent to an add-on, and nothing is downloaded.

use serde_json::Value;
use shale_source_protocol::{LinkCard, LinkCardAnswer, LinkField, LinkHit, LinkNoCard, LinkSearchAnswer};

/// The marker of a window whose link sources are made up.
pub struct LinkDemo;

/// An add-on the demo switches on, with the account it gets.
pub struct MadeUp {
    pub addon: &'static str,
    pub name: &'static str,
    pub server: &'static str,
}

pub const ACCOUNTS: [MadeUp; 2] = [MadeUp { addon: "netbox", name: "Network", server: "https://netbox.example.com" }, MadeUp { addon: "immich", name: "Photos", server: "https://photos.example.com" }];

/// The text each add-on has hits for; any other one finds nothing.
const NETBOX_TEXT: &str = "core";
const IMMICH_TEXT: &str = "lake";

/// The objects that have a card (the notes of `docs/screenshots/fixtures/link-sources-vault` link to them).
const NETBOX_CARD: &str = "https://netbox.example.com/dcim/devices/12/";
const IMMICH_CARD: &str = "https://photos.example.com/photos/5f0c2a7e-3b1d-4c96-9a41-7d2e8b6f0a13";

fn hit(title: &str, detail: &str, kind: &str, url: String, file: bool) -> LinkHit {
    LinkHit { title: title.to_string(), detail: detail.to_string(), kind: kind.to_string(), url, file }
}

fn netbox_hits() -> Vec<LinkHit> {
    let [netbox, _] = &ACCOUNTS;
    let page = |path: &str| format!("{}/{path}/", netbox.server);
    vec![
        hit("core-sw-01", "Active · Main building", "Device", NETBOX_CARD.to_string(), false),
        hit("core-sw-02", "Active · Main building", "Device", page("dcim/devices/13"), false),
        hit("core-dns-01", "Active · Main building", "Virtual machine", page("virtualization/virtual-machines/7"), false),
        hit("core-servers", "VLAN 100 · Active · Main building", "VLAN", page("ipam/vlans/3"), false),
        hit("192.0.2.0/24", "Active · Main building", "Prefix", page("ipam/prefixes/5"), false),
    ]
}

fn immich_hits() -> Vec<LinkHit> {
    let [_, immich] = &ACCOUNTS;
    let page = |id: &str| format!("{}/photos/{id}", immich.server);
    vec![
        hit("lake-jetty", "2026-08-15 · Lakeside", "Picture", page("0b7e4d19-8c25-4f3a-b6d0-1a9c5e2f7b48"), true),
        hit("lake-swim", "2026-08-15 · Lakeside", "Video", page("c3a91f52-6d08-4b7e-8f14-2e5b9a0d6c73"), false),
        hit("Sunrise over the lake", "IMG_2041.jpg · 2026-08-15 · Lakeside", "Picture", IMMICH_CARD.to_string(), true),
        hit("Boat trip with Kim", "IMG_2057.jpg · 2026-08-16 · Lakeside", "Picture", page("9d4f6a20-1e73-45c8-a2b9-8c0f3d7e5a16"), true),
        hit("IMG_2063", "2026-08-16 · Lakeside", "Picture", page("7a2c8e04-5b9f-4d61-93e7-4f1a6c0b8d25"), true),
    ]
}

/// The answer of `link/search` of `addon` for `query`.
pub fn search(addon: &str, query: &str) -> Value {
    let query = query.trim();
    let hits = match addon {
        "netbox" if query.eq_ignore_ascii_case(NETBOX_TEXT) => netbox_hits(),
        "immich" if query.eq_ignore_ascii_case(IMMICH_TEXT) => immich_hits(),
        _ => Vec::new(),
    };
    // (texts and switches: it cannot fail to be written; a null would be refused)
    serde_json::to_value(LinkSearchAnswer { hits }).unwrap_or_default()
}

fn fields(rows: &[(&str, &str, &str)]) -> Vec<LinkField> {
    rows.iter().map(|(key, label, text)| LinkField { key: key.to_string(), label: label.to_string(), text: text.to_string() }).collect()
}

fn netbox_card() -> LinkCard {
    let rows = [
        ("role", "Role", "Core switch"),
        ("type", "Type", "EX-48T"),
        ("manufacturer", "Manufacturer", "Example Networks"),
        ("site", "Site", "Main building"),
        ("location", "Location", "Server room"),
        ("rack", "Rack", "R1"),
        ("position", "Position", "40"),
        ("serial", "Serial number", "EXSN0012345"),
        ("primary_ip4", "Primary IPv4", "192.0.2.11/24"),
        ("primary_ip6", "Primary IPv6", "2001:db8:0:100::11/64"),
        ("tenant", "Tenant", "IT operations"),
        ("description", "Description", "Core switch of the server room"),
    ];
    let tags = vec!["core".to_string(), "monitored".to_string()];
    LinkCard { title: "core-sw-01".into(), kind: "Device".into(), state: "Active".into(), fields: fields(&rows), tags, changed: "2026-11-12T08:30:00Z".into(), picture: None }
}

fn immich_card() -> LinkCard {
    let rows = [
        ("name", "File name", "IMG_2041.jpg"),
        ("taken", "Taken", "2026-08-15 06:12"),
        ("place", "Place", "Lakeside, Lake District, Exampleland"),
        ("camera", "Camera", "Example Camera X2"),
        ("lens", "Lens", "Example 24-70 mm f/2.8"),
        ("exposure", "Exposure", "1/250 s · f/2.8 · ISO 100 · 35 mm"),
        ("size", "Size", "6000 × 4000 pixels"),
        ("bytes", "File size", "8.4 MB"),
        ("albums", "Albums", "Weekend at the lake"),
        ("description", "Description", "Sunrise over the lake"),
    ];
    LinkCard { title: "Sunrise over the lake".into(), kind: "Picture".into(), state: String::new(), fields: fields(&rows), tags: Vec::new(), changed: String::new(), picture: Some(IMMICH_CARD.to_string()) }
}

/// The answer of `link/card` of `addon` for the address `url`.
pub fn card(addon: &str, url: &str) -> Value {
    let answer = match addon {
        "netbox" if url == NETBOX_CARD => LinkCardAnswer::Card(netbox_card()),
        "immich" if url == IMMICH_CARD => LinkCardAnswer::Card(immich_card()),
        _ => LinkCardAnswer::Reason(LinkNoCard::Gone),
    };
    serde_json::to_value(answer).unwrap_or_default()
}

#[cfg(test)]
#[path = "link_demo_tests.rs"]
mod tests;
