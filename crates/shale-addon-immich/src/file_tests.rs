use super::*;
use crate::fake_server::{account, asset, id, FakeImmich, Fault, URL};
use base64::Engine as _;
use serde_json::json;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::MAX_LINK_PICTURE;

fn url(n: u32) -> String {
    format!("{URL}/photos/{}", id(n))
}

fn one(name: &str, mime: &str, kind: &str) -> FakeImmich {
    let mut f = FakeImmich::new(URL);
    f.assets.push(asset(1, name, mime, kind));
    f
}

fn ask(f: &FakeImmich, variant: LinkVariant) -> Result<LinkFileAnswer, String> {
    run(f, &account(URL, json!({})), &url(1), &variant).map_err(|e| e.message)
}

fn last(f: &FakeImmich) -> String {
    f.asked().last().cloned().unwrap_or_default()
}

// spec: IMM-009
#[test]
fn imm_009_every_variant_goes_into_the_spool_under_the_name_of_the_original() {
    let f = one("a/b.jpg", "image/jpeg", "IMAGE");
    for (variant, tail) in [(LinkVariant::Thumb, "thumbnail?size=thumbnail"), (LinkVariant::Preview, "thumbnail?size=preview"), (LinkVariant::Full, "thumbnail?size=preview"), (LinkVariant::Original, "original")] {
        let answer = ask(&f, variant).unwrap();
        assert_eq!(answer.name, "a-b.jpg");
        answer.validate().unwrap();
        assert_eq!(last(&f), format!("assets/{}/{tail}", id(1)));
        assert!(f.log.lock().unwrap().last().unwrap().to_blob);
    }
}

// spec: IMM-009
#[test]
fn imm_009_a_small_picture_of_a_known_name_takes_one_request() {
    let f = one("a.jpg", "image/jpeg", "IMAGE");
    let account = account(URL, json!({}));
    run(&f, &account, &url(1), &LinkVariant::Thumb).unwrap();
    assert_eq!(f.asked().len(), 2);
    run(&f, &account, &url(1), &LinkVariant::Preview).unwrap();
    assert_eq!(f.asked().len(), 3);
}

// spec: IMM-008
#[test]
fn imm_008_full_size_is_asked_only_of_a_file_that_immich_converts() {
    for (name, mime) in [("a.heic", "image/heic"), ("a.dng", "image/x-adobe-dng"), ("a.tiff", "image/tiff")] {
        let f = one(name, mime, "IMAGE");
        ask(&f, LinkVariant::Full).unwrap();
        assert_eq!(last(&f), format!("assets/{}/thumbnail?size=fullsize", id(1)), "{name}");
    }
    for (name, mime) in [("a.jpg", "image/jpeg"), ("a.png", "image/png"), ("a.webp", "image/webp"), ("a.gif", "image/gif"), ("a.avif", "image/avif"), ("a.bmp", "image/bmp"), ("a", ""), ("a.new", "image/x-new")] {
        let f = one(name, mime, "IMAGE");
        ask(&f, LinkVariant::Full).unwrap();
        assert_eq!(last(&f), format!("assets/{}/thumbnail?size=preview", id(1)), "{name}");
        assert!(f.asked().iter().all(|a| !a.contains("fullsize") && !a.ends_with("original")));
    }
}

// spec: IMM-005, IMM-008
#[test]
fn imm_005_a_video_is_not_downloaded() {
    let f = one("a.mp4", "video/mp4", "VIDEO");
    for variant in [LinkVariant::Full, LinkVariant::Original] {
        assert_eq!(ask(&f, variant).unwrap_err(), "Only a picture can be downloaded; a video is only linked.");
    }
    assert!(f.asked().iter().all(|a| *a == format!("assets/{}", id(1))));
    assert!(ask(&f, LinkVariant::Preview).is_ok());
}

// spec: IMM-010
#[test]
fn imm_010_a_missing_file_permission_and_picture_are_said() {
    let mut f = one("a.jpg", "image/jpeg", "IMAGE");
    f.permissions = vec!["asset.read"];
    assert_eq!(ask(&f, LinkVariant::Original).unwrap_err(), "This key lacks the permission asset.download.");
    assert_eq!(ask(&f, LinkVariant::Thumb).unwrap_err(), "This key lacks the permission asset.view.");
    let path = format!("assets/{}/original", id(1));
    for (fault, words) in [
        (Fault::Status(400), "Immich did not find it, or hides it from this key."),
        (Fault::Status(404), "Immich did not find it, or hides it from this key."),
        (Fault::Status(401), "Immich refused the key."),
        (Fault::Status(502), "Immich answered with an error (502)."),
        (Fault::Host("the answer is bigger than 9 bytes"), "The file is too big to be downloaded here."),
        (Fault::Host("connection reset"), "Immich cannot be reached."),
    ] {
        f.faults.insert(path.clone(), fault);
        assert_eq!(ask(&f, LinkVariant::Original).unwrap_err(), words);
    }
    f.assets.clear();
    assert_eq!(ask(&f, LinkVariant::Full).unwrap_err(), "Immich did not find it, or hides it from this key.");
}

// spec: IMM-006
#[test]
fn imm_006_a_file_of_another_address_is_not_asked() {
    let f = one("a.jpg", "image/jpeg", "IMAGE");
    let other = format!("https://evil.example/photos/{}", id(1));
    assert!(run(&f, &account(URL, json!({})), &other, &LinkVariant::Original).is_err());
    assert!(f.asked().is_empty());
}

const SHA1: &str = "a9993e364706816aba3e25717850c26c9cd0d89d";

fn said(f: &FakeImmich, variant: LinkVariant) -> (Option<String>, Option<u64>) {
    let answer = ask(f, variant).unwrap();
    answer.validate().unwrap();
    (answer.sha1, answer.size)
}

fn sized(name: &str) -> FakeImmich {
    let mut f = one(name, "image/jpeg", "IMAGE");
    f.assets[0]["exifInfo"]["fileSizeInByte"] = json!(3);
    f
}

// spec: IMM-008, IMM-009
#[test]
fn imm_009_only_the_original_says_its_sha1_and_size() {
    let f = sized("a.jpg");
    assert_eq!(said(&f, LinkVariant::Original), (Some(SHA1.to_string()), Some(3)));
    for variant in [LinkVariant::Thumb, LinkVariant::Preview, LinkVariant::Full] {
        assert_eq!(said(&f, variant.clone()), (None, None), "{variant:?}");
    }
}

// spec: IMM-009
#[test]
fn imm_009_a_file_of_an_external_library_gives_no_sha1() {
    let mut f = sized("a.jpg");
    f.assets[0]["libraryId"] = json!(id(9));
    assert_eq!(said(&f, LinkVariant::Original), (None, Some(3)));
}

// spec: IMM-009
#[test]
fn imm_009_a_hidden_or_malformed_checksum_or_size_is_left_out() {
    // missing, no base64, 19 and 21 bytes, not a text
    for checksum in [json!(null), json!("not base64!"), json!("qZk+NkcGgWq6PiVxeFDCbJzQ2A=="), json!("qZk+NkcGgWq6PiVxeFDCbJzQ2J0A"), json!(7)] {
        let mut f = sized("a.jpg");
        f.assets[0]["checksum"] = checksum.clone();
        assert_eq!(said(&f, LinkVariant::Original), (None, Some(3)), "{checksum}");
    }
    for size in [json!(null), json!(0), json!(-3), json!("3")] {
        let mut f = sized("a.jpg");
        f.assets[0]["exifInfo"]["fileSizeInByte"] = size.clone();
        assert_eq!(said(&f, LinkVariant::Original), (Some(SHA1.to_string()), None), "{size}");
    }
}

// spec: IMM-008
#[test]
fn imm_008_the_original_is_never_asked_as_edited() {
    let f = sized("a.jpg");
    for variant in [LinkVariant::Thumb, LinkVariant::Preview, LinkVariant::Full, LinkVariant::Original] {
        ask(&f, variant).unwrap();
    }
    assert!(f.asked().iter().all(|a| !a.contains("edited")), "{:?}", f.asked());
    assert_eq!(last(&f), format!("assets/{}/original", id(1)));
}

fn small(f: &FakeImmich) -> Result<String, RpcError> {
    picture(f, &account(URL, json!({})), &url(1)).map(|answer| answer.data_base64)
}

// spec: IMM-012
#[test]
fn imm_012_a_small_picture_takes_one_get_of_the_thumbnail_and_never_a_blob() {
    for (name, mime, kind) in [("a.jpg", "image/jpeg", "IMAGE"), ("a.mp4", "video/mp4", "VIDEO")] {
        let f = one(name, mime, kind);
        let data = small(&f).unwrap();
        assert_eq!(data, base64::engine::general_purpose::STANDARD.encode(b"a small picture"));
        assert_eq!(f.asked(), [format!("assets/{}/thumbnail?size=thumbnail", id(1))], "{name}");
        let log = f.log.lock().unwrap();
        assert!(!log[0].to_blob && !log[0].follow && log[0].method == "GET");
    }
}

// spec: IMM-012
#[test]
fn imm_012_a_key_without_the_view_permission_gets_the_forbidden_code() {
    let mut f = one("a.jpg", "image/jpeg", "IMAGE");
    f.permissions = vec!["asset.read"];
    let refused = small(&f).unwrap_err();
    assert_eq!(refused.code, LINK_FILE_FORBIDDEN);
    assert_eq!(refused.message, "This key lacks the permission asset.view.");
}

// spec: IMM-012
#[test]
fn imm_012_an_empty_or_oversized_body_or_an_unknown_asset_is_refused() {
    let mut f = one("a.jpg", "image/jpeg", "IMAGE");
    // (base64 goes in steps of three bytes; the host checks the exact size)
    for body in [Vec::new(), vec![0; MAX_LINK_PICTURE + 3]] {
        f.small = body;
        assert_eq!(small(&f).unwrap_err().code, INTERNAL_ERROR);
    }
    f.small = vec![0; MAX_LINK_PICTURE];
    assert!(small(&f).is_ok());
    f.assets.clear();
    assert!(small(&f).is_err());
}

// spec: IMM-012
#[test]
fn imm_012_an_address_of_another_server_asks_nothing() {
    let f = one("a.jpg", "image/jpeg", "IMAGE");
    let account = account(URL, json!({}));
    for bad in [format!("https://other.example/photos/{}", id(1)), format!("{URL}/albums/{}", id(1)), format!("{URL}/photos/../api-keys/me")] {
        assert!(picture(&f, &account, &bad).is_err(), "{bad}");
    }
    assert!(f.asked().is_empty());
}
