use super::*;
use crate::fake_server::{account, filled, id, FakeImmich, Fault, URL};
use serde_json::json;
use shale_source_protocol::validate::Validate;

fn url() -> String {
    format!("{URL}/photos/{}", id(1))
}

fn card_of(f: &FakeImmich, account: &AccountConfig, url: &str) -> LinkCard {
    match run(f, account, url).unwrap() {
        LinkCardAnswer::Card(card) => card,
        LinkCardAnswer::Reason(reason) => panic!("no card: {reason:?}"),
    }
}

fn reason(f: &FakeImmich) -> LinkNoCard {
    match run(f, &account(URL, json!({})), &url()).unwrap() {
        LinkCardAnswer::Reason(reason) => reason,
        LinkCardAnswer::Card(card) => panic!("a card: {}", card.title),
    }
}

fn field<'a>(card: &'a LinkCard, key: &str) -> &'a str {
    card.fields.iter().find(|f| f.key == key).map_or("", |f| f.text.as_str())
}

// spec: IMM-007
#[test]
fn imm_007_the_card_takes_one_request_for_the_picture_and_one_for_its_albums() {
    let f = filled(URL);
    let card = card_of(&f, &account(URL, json!({})), &url());
    assert_eq!(f.asked(), [format!("assets/{}", id(1)), format!("albums?assetId={}", id(1))]);
    let fields: Vec<(&str, &str)> = card.fields.iter().map(|f| (f.label.as_str(), f.text.as_str())).collect();
    assert_eq!(
        fields,
        [
            ("File name", "beach.heic"),
            ("Taken", "2026-05-04 14:03"),
            ("Place", "Harbor, North, Norland"),
            ("Camera", "Acme Phone 9"),
            ("Lens", "Wide 24"),
            ("Exposure", "1/250 s · f/2.8 · ISO 100 · 35 mm"),
            ("Size", "4032 × 3024 pixels"),
            ("File size", "3.4 MB"),
            ("Albums", "Summer"),
            ("People", "Ada"),
            ("Description", "Evening at the beach"),
        ]
    );
    assert_eq!((card.title.as_str(), card.kind.as_str(), card.tags.as_slice()), ("Evening at the beach", "Picture", ["Trips/Sea".to_string()].as_slice()));
    assert_eq!(card.picture, Some(url()));
    card.validate().unwrap();
}

// spec: IMM-007
#[test]
fn imm_007_no_coordinate_is_on_the_card() {
    let card = card_of(&filled(URL), &account(URL, json!({})), &url());
    let written = serde_json::to_string(&card).unwrap();
    for secret in ["53.1", "9.65", "123456", "654321", "latitude", "longitude", "Hidden Person"] {
        assert!(!written.contains(secret), "{secret}: {written}");
    }
}

// spec: IMM-007
#[test]
fn imm_007_a_key_without_the_albums_is_asked_for_them_once() {
    let mut f = filled(URL);
    f.permissions = vec!["asset.read"];
    let kept = account(URL, json!({}));
    for _ in 0..3 {
        assert_eq!(field(&card_of(&f, &kept, &url()), "albums"), "");
    }
    assert_eq!(f.count(&format!("albums?assetId={}", id(1))), 1);
    f.permissions.push("album.read");
    f.faults.insert("albums".into(), Fault::Status(500));
    let other = account(URL, json!({}));
    assert_eq!(field(&card_of(&f, &other, &url()), "albums"), "");
    f.faults.clear();
    assert_eq!(field(&card_of(&f, &other, &url()), "albums"), "Summer");
}

// spec: IMM-006
#[test]
fn imm_006_only_a_picture_page_of_this_server_is_asked() {
    let f = filled(URL);
    let account = account(URL, json!({}));
    for bad in [format!("{URL}/albums/{}", id(1)), format!("{URL}/photos/abc"), format!("{URL}/photos/{}/x", id(1)), format!("https://evil.example/photos/{}", id(1)), format!("{URL}/photos/../api")] {
        assert_eq!(run(&f, &account, &bad).unwrap_err(), "This address is not a page of a picture of this Immich.", "{bad}");
    }
    assert!(f.asked().is_empty());
    assert_eq!(card_of(&f, &account, &format!("{}?at=1#x", url())).title, "Evening at the beach");
}

// spec: IMM-002
#[test]
fn imm_002_a_server_below_a_path_is_asked_below_it() {
    let base = "https://photos.example/immich";
    let f = filled(base);
    let card = card_of(&f, &account(base, json!({})), &format!("{base}/photos/{}", id(1)));
    assert_eq!(card.picture, Some(format!("{base}/photos/{}", id(1))));
    assert!(f.log.lock().unwrap().iter().all(|r| r.url.starts_with("https://photos.example/immich/api/")));
}

// spec: IMM-010
#[test]
fn imm_010_why_there_is_no_card_is_said() {
    let mut f = filled(URL);
    f.assets.clear();
    assert_eq!(reason(&f), LinkNoCard::Gone);
    let path = format!("assets/{}", id(1));
    for (fault, expected) in [
        (Fault::Status(404), LinkNoCard::Gone),
        (Fault::Status(401), LinkNoCard::RefusedKey),
        (Fault::Message(403, "Missing required permission: asset.read"), LinkNoCard::Forbidden),
        (Fault::Message(400, "Missing required permission: asset.read"), LinkNoCard::Forbidden),
        (Fault::Status(500), LinkNoCard::Offline),
        (Fault::Status(429), LinkNoCard::Offline),
        (Fault::Host("no route"), LinkNoCard::Offline),
    ] {
        f.faults.insert(path.clone(), fault);
        assert_eq!(reason(&f), expected);
    }
    for body in ["<html>", "[1]", "{\"id\":\"00000000-0000-4000-8000-000000000002\"}"] {
        f.faults.insert(path.clone(), Fault::Body(body));
        assert_eq!(run(&f, &account(URL, json!({})), &url()).unwrap_err(), "This address answers, but not as an Immich.", "{body}");
    }
}
