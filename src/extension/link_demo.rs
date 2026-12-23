//! The made-up answers of the NetBox and the Immich add-on for `shale --screenshot` (DEV-007): what a search and a card give, shaped and
//! worded as the helpers write them (`crates/shale-addon-netbox`, `crates/shale-addon-immich`). Only the answers are made up: they go
//! through the checks of a real answer ([`super::link_source`]) and the real code draws them. A window has this only after a demo view of
//! a screenshot run set it (`AddonsApp::link_demo`); then no search, no card and no small picture is sent to an add-on, and nothing is
//! downloaded.

use image::{Rgba, RgbaImage};
use serde_json::Value;
use shale_source_protocol::{LinkCard, LinkCardAnswer, LinkField, LinkHit, LinkNoCard, LinkPictureAnswer, LinkSearchAnswer};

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
    LinkHit { title: title.to_string(), detail: detail.to_string(), kind: kind.to_string(), url, file, picture: false }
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
    let hits = vec![
        hit("lake-jetty", "2026-08-15 · Lakeside", "Picture", page("0b7e4d19-8c25-4f3a-b6d0-1a9c5e2f7b48"), true),
        hit("lake-swim", "2026-08-15 · Lakeside", "Video", page("c3a91f52-6d08-4b7e-8f14-2e5b9a0d6c73"), false),
        hit("Sunrise over the lake", "IMG_2041.jpg · 2026-08-15 · Lakeside", "Picture", IMMICH_CARD.to_string(), true),
        hit("Boat trip with Kim", "IMG_2057.jpg · 2026-08-16 · Lakeside", "Picture", page("9d4f6a20-1e73-45c8-a2b9-8c0f3d7e5a16"), true),
        hit("IMG_2063", "2026-08-16 · Lakeside", "Picture", page("7a2c8e04-5b9f-4d61-93e7-4f1a6c0b8d25"), true),
    ];
    hits.into_iter().map(|h| LinkHit { picture: true, ..h }).collect()
}

/// The size of a made-up small picture.
const PICTURE_SIZE: (u32, u32) = (240, 160);

/// A small landscape in flat colours (sky, sun, hills, water) that differ by `seed`.
fn landscape(seed: u32) -> RgbaImage {
    let (width, height) = PICTURE_SIZE;
    let shade = |c: [u8; 3]| Rgba([c[0].wrapping_add((seed % 60) as u8), c[1].wrapping_add((seed / 60 % 40) as u8), c[2], 255]);
    let sun = (60 + seed % 120, 40u32);
    RgbaImage::from_fn(width, height, |x, y| {
        let ridge = 80 + (x + seed % 97) % 80;
        let ridge = ridge.min(2 * 80 + 80 - ridge);
        if y >= 110 {
            shade([40, 90, 150])
        } else if y >= ridge {
            shade([50, 100, 60])
        } else if x.abs_diff(sun.0).pow(2) + y.abs_diff(sun.1).pow(2) <= 18 * 18 {
            shade([190, 170, 90])
        } else {
            shade([140, 180, 210])
        }
    })
}

/// The answer of `link/picture` of `addon` for the address `url`: a PNG drawn here, checked and decoded like a real one.
pub fn picture(addon: &str, url: &str) -> Value {
    let seed = addon.bytes().chain(url.bytes()).fold(0u32, |n, b| n.wrapping_mul(31).wrapping_add(u32::from(b)));
    let mut png = std::io::Cursor::new(Vec::new());
    // (writing to memory: it cannot fail; an empty answer would be refused)
    let _ = landscape(seed).write_to(&mut png, image::ImageFormat::Png);
    serde_json::to_value(LinkPictureAnswer { data_base64: crate::encoding::base64_encode(png.get_ref()) }).unwrap_or_default()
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
    serde_json::to_value(LinkSearchAnswer { hits, ..Default::default() }).unwrap_or_default()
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
