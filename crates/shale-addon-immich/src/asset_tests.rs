use super::*;
use crate::fake_server::{asset, id};
use serde_json::json;

fn read(value: &Value) -> Asset {
    Asset::from_value(value).expect("an asset")
}

fn described(text: &str) -> Asset {
    let mut value = asset(1, "IMG_1.jpg", "image/jpeg", "IMAGE");
    value["exifInfo"]["description"] = json!(text);
    read(&value)
}

// spec: IMM-004
#[test]
fn imm_004_only_a_uuid_makes_an_asset() {
    for bad in [json!(null), json!(7), json!("../x"), json!("00000000-0000-4000-8000-00000000000g"), json!(format!("{}0", id(1)))] {
        assert!(Asset::from_value(&json!({"id": bad, "type": "IMAGE"})).is_none());
    }
    assert!(is_uuid(&id(1)) && is_uuid("ABCDEF01-2345-6789-abcd-ef0123456789"));
}

// spec: IMM-006
#[test]
fn imm_006_the_label_is_a_short_description_else_the_name_without_its_ending() {
    assert_eq!(described(" Evening ").label(), ("Evening".to_string(), true));
    assert_eq!(described(&"x".repeat(60)).label(), ("x".repeat(60), true));
    for long in ["x".repeat(61), "two\nlines".to_string(), "  ".to_string()] {
        assert_eq!(described(&long).label(), ("IMG_1".to_string(), false), "{long:?}");
    }
    assert_eq!(read(&asset(1, ".hidden", "", "IMAGE")).label().0, ".hidden");
    assert_eq!(read(&asset(1, "", "", "VIDEO")).label().0, "Video");
}

// spec: IMM-008
#[test]
fn imm_008_only_heic_tiff_and_raw_files_count_as_converted() {
    for (name, mime) in [("a.heic", "image/heic"), ("a.HEIF", ""), ("a.tif", "image/tiff"), ("a.dng", "image/x-adobe-dng"), ("a.nef", "image/x-nikon-nef"), ("a.cr3", "")] {
        assert!(read(&asset(1, name, mime, "IMAGE")).converted(), "{name} {mime}");
    }
    for (name, mime) in [
        ("a.jpg", "image/jpeg"),
        ("a.png", ""),
        ("a.webp", "image/webp"),
        ("a.gif", ""),
        ("a.avif", "image/avif"),
        ("a.bmp", "image/x-ms-bmp"),
        ("a.heic", "image/jpeg"),
        ("a.jpg", "image/heic"),
        ("a.xyz", ""),
        ("a", "application/octet-stream"),
    ] {
        assert!(!read(&asset(1, name, mime, "IMAGE")).converted(), "{name} {mime}");
    }
}

// spec: IMM-009
#[test]
fn imm_009_a_file_name_is_never_a_path_or_empty() {
    assert_eq!(read(&asset(1, "a/b\\c.jpg", "", "IMAGE")).file_name(), "a-b-c.jpg");
    for bad in ["", ".", "..", "\u{202E}"] {
        assert_eq!(read(&asset(1, bad, "", "IMAGE")).file_name(), "picture", "{bad:?}");
    }
    assert_eq!(read(&asset(1, &"n".repeat(900), "", "IMAGE")).file_name().chars().count(), MAX_LINK_LINE);
}

// spec: IMM-007
#[test]
fn imm_007_values_of_the_wrong_type_are_left_out() {
    let hostile = read(&json!({"id": id(1), "type": 5, "originalFileName": ["x"], "width": -1, "height": "3", "localDateTime": "yesterday!", "tags": "no", "people": [1, "x"],
        "exifInfo": {"make": 1, "fNumber": "2.8", "iso": -5, "focalLength": null, "exposureTime": {}, "fileSizeInByte": "many", "description": 3, "city": false}}));
    assert_eq!(hostile.media, Media::Other);
    let texts = [hostile.taken(), hostile.place(), hostile.camera(), hostile.lens(), hostile.exposure(), hostile.pixels(), hostile.bytes(), hostile.people(), hostile.description()];
    assert_eq!(texts, [(); 9].map(|()| String::new()));
    assert!(hostile.tags().is_empty());
}

// spec: IMM-007
#[test]
fn imm_007_times_sizes_and_cameras_are_readable() {
    assert_eq!(read(&asset(1, "a.jpg", "", "IMAGE")).taken(), "2026-05-04 14:03");
    assert_eq!(day_and_time("2026-05-04"), Some("2026-05-04".to_string()));
    assert_eq!(day_and_time("20260504T10:00"), None);
    assert_eq!([readable(12), readable(1_500), readable(3_400_000), readable(2_050_000_000)], ["12 bytes", "1.5 kB", "3.4 MB", "2.0 GB"]);
    let mut value = asset(1, "a.jpg", "", "IMAGE");
    value["exifInfo"] = json!({"make": "Acme", "model": "Acme One"});
    assert_eq!(read(&value).camera(), "Acme One");
}
