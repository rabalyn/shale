//! The real helper `shale-source-immich` against the real Immich 4.0 of `tests/immich-env/` (DEV-224, IMM-001 to IMM-010, EXT-449 to EXT-452). The
//! pictures are the files of `tests/immich-env/fixtures/`, uploaded by `seed_immich.py`.

mod note;

use super::proxy::{Length, Proxy};
use super::{field, server, tokens, turn, Rig, Row};
use crate::extension::link_fetch::{Failed, ServerWhy};
use crate::link_card::{sentence, Why};
use crate::link_file::Download;
use crate::media::remake::{Choice, Location, Size, Told};
use exif::{Context, In, Reader, Tag};
use shale_source_protocol::LinkNoCard;
use std::path::Path;

const UPSTREAM: &str = "127.0.0.1:18135";
const BASE: &str = "http://127.0.0.1:18135";
const DESCRIPTION: &str = "the lantern zeppelinfest on the meadow";
/// Where the pictures with a location say they were taken.
const LATITUDE: f64 = 51.4769;

fn key(name: &str) -> String {
    tokens("immich-env").get(name).unwrap_or_else(|| panic!("the seed wrote no {name}")).clone()
}

fn rig_at(url: &str, secret: &str) -> Rig {
    Rig::new("immich", url, "api_key", secret, &[("search_content", true)])
}

fn rig(name: &str) -> Rig {
    rig_at(BASE, &key(name))
}

fn fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/immich-env/fixtures").join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The id the server gave the uploaded file `name`.
fn asset(name: &str) -> String {
    key(&format!("ID_{name}"))
}

/// What a row with a download gives, for the file `name` at the server `base`.
fn download(rig: &Rig, base: &str, name: &str) -> Download {
    Download { account: rig.account.clone(), url: format!("{base}/photos/{}", asset(name)), title: name.to_string() }
}

fn found<'a>(rows: &'a [Row], name: &str) -> &'a Row {
    let id = asset(name);
    rows.iter().find(|r| r.url.ends_with(&id)).unwrap_or_else(|| panic!("{name} is not in {rows:?}"))
}

// spec: IMM-002, IMM-010
#[test]
#[ignore = "needs tests/immich-env/immich-env.sh up"]
fn imm_010_the_check_names_the_version_the_permissions_and_what_is_missing() {
    let _turn = turn();
    let said = rig("IMMICH_FULL").check().expect("the key is good");
    assert!(said.starts_with("Immich 4.0."), "{said}");
    assert!(said.contains("The key has asset.read, asset.view, asset.download."), "{said}");
    assert!(!said.contains("Missing"), "{said}");
    // (the stack has machine learning switched off: said once, by the check)
    assert_eq!(said.matches("smart search switched off").count(), 1, "{said}");
    let said = rig("IMMICH_READ_ONLY").check().expect("the key is good");
    assert!(said.contains("Missing asset.view: the reduced copies that the server makes cannot be downloaded"), "{said}");
    assert!(said.contains("Missing asset.download: originals cannot be downloaded"), "{said}");
    assert!(said.contains("Without album.read the card names no albums."), "{said}");
}

// spec: IMM-014
#[test]
#[ignore = "needs tests/immich-env/immich-env.sh up"]
fn imm_014_several_words_find_pictures_by_name_and_description_together() {
    let _turn = turn();
    let mut rig = rig("IMMICH_FULL");
    let (rows, hint) = rig.search("zeppelinfest tower");
    assert_eq!((hint, rows.len()), (None, 1), "{rows:?}");
    found(&rows, "lantern-tower.jpg");
    let (rows, _) = rig.search("meadow lantern");
    assert_eq!(rows.len(), 2, "{rows:?}");
    found(&rows, "lantern-tower.jpg");
    found(&rows, "lantern-meadow.png");
    // (typed without the accents of its description)
    let (rows, _) = rig.search("river creme");
    assert_eq!(rows.len(), 1, "{rows:?}");
    found(&rows, "lantern-river.webp");
    let (rows, _) = rig.search("harbour zeppelinfest");
    assert!(rows.is_empty(), "{rows:?}");
}

// spec: IMM-003, IMM-004, IMM-006
#[test]
#[ignore = "needs tests/immich-env/immich-env.sh up"]
fn imm_003_a_search_finds_by_file_name_and_description_and_not_in_the_trash() {
    let _turn = turn();
    let mut rig = rig("IMMICH_FULL");
    let (rows, hint) = rig.search("lantern-harbour");
    assert_eq!(hint, None, "{rows:?}");
    let row = found(&rows, "lantern-harbour.jpg");
    assert_eq!(row.label, "lantern-harbour");
    assert_eq!(row.url, format!("{BASE}/photos/{}", asset("lantern-harbour.jpg")));
    assert!(row.download.is_some(), "a picture can be downloaded");
    let (rows, hint) = rig.search("zeppelinfest");
    assert_eq!((rows.len(), hint), (1, None), "{rows:?}");
    assert_eq!(rows[0].label, DESCRIPTION);
    assert!(rows[0].detail.contains("lantern-tower"), "{rows:?}");
    let (rows, hint) = rig.search("lantern-discarded");
    assert!(rows.is_empty(), "{rows:?}");
    assert_eq!(hint, Some(crate::i18n::tr("link-search-none")));
}

// spec: IMM-013, EXT-461
#[test]
#[ignore = "needs tests/immich-env/immich-env.sh up"]
fn imm_013_more_pictures_than_a_page_of_one_search_are_all_reached_by_asking_for_the_next_one() {
    let _turn = turn();
    let mut rig = rig("IMMICH_FULL");
    let (first, _) = rig.search("beacon");
    assert_eq!(first.len(), 8, "one page of the search by name");
    let (rows, pages) = rig.search_all("beacon");
    let listed: std::collections::BTreeSet<&str> = rows.iter().map(|r| r.url.as_str()).collect();
    assert_eq!((rows.len(), listed.len(), pages), (11, 11, 2), "{rows:?}");
}

// spec: IMM-004, IMM-005
#[test]
#[ignore = "needs tests/immich-env/immich-env.sh up"]
fn imm_005_a_video_is_marked_and_can_only_be_linked() {
    let _turn = turn();
    let mut rig = rig("IMMICH_FULL");
    let (rows, _) = rig.search("lantern-clip");
    let row = found(&rows, "lantern-clip.mp4");
    assert!(row.detail.contains("Video"), "{row:?}");
    assert!(row.download.is_none(), "{row:?}");
}

// spec: IMM-012, EXT-457, EXT-458
#[test]
#[ignore = "needs tests/immich-env/immich-env.sh up"]
fn imm_012_the_small_picture_of_a_found_picture_comes_and_can_be_decoded() {
    let _turn = turn();
    for (key, shown) in [("IMMICH_FULL", true), ("IMMICH_READ_ONLY", false)] {
        let mut rig = rig(key);
        for name in ["lantern-harbour.jpg", "lantern-clip.mp4"] {
            let text = name.split('.').next().unwrap_or(name);
            let (rows, _) = rig.search(text);
            let url = found(&rows, name).url.clone();
            let size = rig.small_picture(text, &url);
            assert_eq!(size.is_some(), shown, "{key} {name}");
            assert!(size.is_none_or(|[w, h]| w > 0 && h > 0 && w.max(h) <= 512), "{key} {name}: {size:?}");
        }
    }
}

// spec: IMM-006, IMM-007
#[test]
#[ignore = "needs tests/immich-env/immich-env.sh up"]
fn imm_007_the_card_shows_the_fields_and_never_the_coordinates() {
    let _turn = turn();
    let mut rig = rig("IMMICH_FULL");
    let url = |name: &str| format!("{BASE}/photos/{}", asset(name));
    let card = rig.card(&url("lantern-harbour.jpg")).expect("a card");
    for (label, value) in [("File name", "lantern-harbour.jpg"), ("Taken", "2024"), ("Place", "United Kingdom"), ("Camera", "LW Cam 1"), ("Lens", "LW 35mm F2"), ("Size", "4400")] {
        assert!(field(&card, label).contains(value), "{label}: {:?}", field(&card, label));
    }
    for shown in &card.fields {
        assert!(!shown.text.contains("51.4") && !shown.text.contains("0.0005"), "coordinates in {shown:?}");
    }
    let card = rig.card(&url("lantern-tower.jpg")).expect("a card");
    assert_eq!(field(&card, "Description"), DESCRIPTION);
    let card = rig.card(&url("lantern-square.jpg")).expect("a card");
    assert!(field(&card, "Albums").contains("Lantern Walk"), "{:?}", card.fields);
}

/// The latitude the file says, in degrees, and whether any GPS field is there.
fn location_of(bytes: &[u8]) -> (Option<f64>, bool) {
    let Ok(read) = Reader::new().read_from_container(&mut std::io::Cursor::new(bytes)) else { return (None, false) };
    let latitude = read.get_field(Tag::GPSLatitude, In::PRIMARY).and_then(|f| match &f.value {
        exif::Value::Rational(r) if r.len() == 3 => Some(r[0].to_f64() + r[1].to_f64() / 60.0 + r[2].to_f64() / 3600.0),
        _ => None,
    });
    let any = read.fields().any(|f| f.tag.context() == Context::Gps);
    (latitude, any)
}

fn holds(bytes: &[u8], text: &str) -> bool {
    bytes.windows(text.len()).any(|w| w == text.as_bytes())
}

fn assert_location(bytes: &[u8], location: Location, what: &str) {
    match location {
        Location::Keep => {
            let latitude = location_of(bytes).0.unwrap_or_else(|| panic!("{what}: no location"));
            assert!((latitude - LATITUDE).abs() < 0.001, "{what}: {latitude}");
        }
        Location::Remove => {
            assert_eq!(location_of(bytes), (None, false), "{what}");
            // (and nowhere in XMP, where the fixtures have it too)
            assert!(!holds(bytes, "GPSLatitude") && !holds(bytes, "ns.adobe.com/xap"), "{what}: XMP is left");
        }
    }
}

/// What stays in every picture that Shale writes anew: the camera and when the picture was taken (EXT-451).
fn assert_camera(bytes: &[u8], what: &str) {
    let read = Reader::new().read_from_container(&mut std::io::Cursor::new(bytes)).unwrap_or_else(|e| panic!("{what}: {e}"));
    for tag in [Tag::Make, Tag::Model, Tag::DateTimeOriginal, Tag::ExposureTime] {
        assert!(read.get_field(tag, In::PRIMARY).is_some(), "{what}: {tag} is gone");
    }
}

// spec: IMM-008, EXT-441, EXT-449, EXT-451
#[test]
#[ignore = "needs tests/immich-env/immich-env.sh up"]
fn imm_008_every_size_and_location_of_a_jpeg_through_the_real_download() {
    let _turn = turn();
    let original = fixture("lantern-harbour.jpg");
    assert_location(&original, Location::Keep, "the fixture");
    for size in Size::ALL {
        for location in Location::ALL {
            let what = format!("{size:?} {location:?}");
            let mut rig = rig("IMMICH_FULL");
            let file = download(&rig, BASE, "lantern-harbour.jpg");
            let fetched = rig.fetch(&file, Choice { size, location }).unwrap_or_else(|e| panic!("{what}: {e:?}"));
            assert_eq!((fetched.ending, fetched.server), ("jpg", None), "{what}");
            let told = if location == Location::Keep { Told::Kept } else { Told::Removed };
            assert_eq!(fetched.made.location, told, "{what}");
            let (path, bytes) = rig.save(fetched, &file.title);
            assert!(path.file_name().is_some_and(|n| n.to_string_lossy().ends_with(".jpg")), "{what}: {path:?}");
            let picture = crate::limits::decode_image(&bytes).unwrap_or_else(|| panic!("{what}: the file does not open"));
            let long = size.long_side().unwrap_or(4400);
            assert_eq!((picture.width(), picture.height()), (long, long / 4), "{what}");
            assert_location(&bytes, location, &what);
            assert_camera(&bytes, &what);
            if (size, location) == (Size::Original, Location::Keep) {
                assert!(bytes == original, "the bytes as they came");
            }
        }
    }
}

/// The server's checksum of the asset `name` as hex.
fn checksum(name: &str) -> String {
    let header = format!("x-api-key: {}", key("IMMICH_FULL"));
    let (status, body) = server("GET", &format!("{BASE}/api/assets/{}", asset(name)), &[&header], "");
    assert_eq!(status, 200, "{name}");
    let said: serde_json::Value = serde_json::from_slice(&body).expect("JSON");
    let sha1 = crate::encoding::base64_decode(said["checksum"].as_str().expect("a checksum").as_bytes());
    sha1.iter().map(|b| format!("{b:02x}")).collect()
}

// spec: IMM-009, EXT-452
#[test]
#[ignore = "needs tests/immich-env/immich-env.sh up"]
fn imm_009_the_downloaded_originals_have_the_checksum_of_the_server() {
    let _turn = turn();
    let mut rig = rig("IMMICH_FULL");
    for name in ["lantern-harbour.jpg", "lantern-orchard.heic", "lantern-meadow.png", "lantern-river.webp", "lantern-spin.gif"] {
        let file = download(&rig, BASE, name);
        let fetched = rig.fetch(&file, Choice { size: Size::Original, location: Location::Keep }).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(crate::digest::transfer_sha1_hex(&fetched.made.bytes), checksum(name), "{name}");
        assert!(fetched.made.bytes == fixture(name), "{name}: the bytes as they were uploaded");
    }
}

// spec: IMM-008, EXT-452
#[test]
#[ignore = "needs tests/immich-env/immich-env.sh up"]
fn imm_008_a_heic_is_saved_as_it_came_or_from_the_servers_picture_and_else_refused() {
    let _turn = turn();
    for size in Size::ALL {
        for location in Location::ALL {
            let what = format!("{size:?} {location:?}");
            let mut rig = rig("IMMICH_FULL");
            let file = download(&rig, BASE, "lantern-orchard.heic");
            let got = rig.fetch(&file, Choice { size, location });
            match (size.long_side(), location) {
                (None, Location::Keep) => {
                    let fetched = got.unwrap_or_else(|e| panic!("{what}: {e:?}"));
                    assert_eq!((fetched.ending, fetched.server), ("heic", None), "{what}");
                    let (_, bytes) = rig.save(fetched, &file.title);
                    assert!(bytes == fixture("lantern-orchard.heic"), "{what}");
                }
                (Some(long), Location::Remove) => {
                    let fetched = got.unwrap_or_else(|e| panic!("{what}: {e:?}"));
                    assert_eq!(fetched.server, Some(ServerWhy::CannotOpen), "{what}");
                    let (_, bytes) = rig.save(fetched, &file.title);
                    let picture = crate::limits::decode_image(&bytes).unwrap_or_else(|| panic!("{what}: the file does not open"));
                    // (never larger than asked, nor than the server's picture, which is smaller than the original's 2400 px)
                    let side = picture.width().max(picture.height());
                    assert!(side <= long.min(2400) && side >= long.min(1440), "{what}: {side}");
                    assert_location(&bytes, location, &what);
                }
                _ => {
                    assert!(matches!(got, Err(Failed::Refused(_))), "{what}: {:?}", got.err());
                    assert!(rig.files_written().is_empty(), "{what}: {:?}", rig.files_written());
                }
            }
        }
    }
}

// spec: IMM-008
#[test]
#[ignore = "needs tests/immich-env/immich-env.sh up"]
fn imm_008_a_key_without_asset_download_gets_only_a_reduced_picture_without_location() {
    let _turn = turn();
    for size in Size::ALL {
        for location in Location::ALL {
            let what = format!("{size:?} {location:?}");
            let mut rig = rig("IMMICH_VIEW");
            let file = download(&rig, BASE, "lantern-harbour.jpg");
            let got = rig.fetch(&file, Choice { size, location });
            if let (Some(long), Location::Remove) = (size.long_side(), location) {
                let fetched = got.unwrap_or_else(|e| panic!("{what}: {e:?}"));
                assert_eq!(fetched.server, Some(ServerWhy::Forbidden), "{what}");
                let (_, bytes) = rig.save(fetched, &file.title);
                let picture = crate::limits::decode_image(&bytes).unwrap_or_else(|| panic!("{what}: the file does not open"));
                assert!(picture.width() <= long, "{what}: {}", picture.width());
                assert_location(&bytes, location, &what);
            } else {
                assert!(matches!(got, Err(Failed::Forbidden)), "{what}: {:?}", got.err());
                assert!(rig.files_written().is_empty(), "{what}");
            }
        }
    }
    // without asset.view there is no picture of the server either
    let mut rig = rig("IMMICH_READ_ONLY");
    let file = download(&rig, BASE, "lantern-harbour.jpg");
    let got = rig.fetch(&file, Choice { size: Size::Px1024, location: Location::Remove });
    assert!(matches!(got, Err(Failed::Forbidden)), "{:?}", got.err());
    assert!(rig.files_written().is_empty());
}

/// The download of the original through a proxy that cuts it off: nothing is written.
fn cut_off(length: Length) -> Failed {
    let proxy = Proxy::start(UPSTREAM, length);
    let mut rig = rig_at(&proxy.address(), &key("IMMICH_FULL"));
    let file = download(&rig, &proxy.address(), "lantern-harbour.jpg");
    let why = match rig.fetch(&file, Choice { size: Size::Original, location: Location::Keep }) {
        Ok(_) => panic!("{length:?}: half a file was accepted"),
        Err(why) => why,
    };
    assert_eq!(proxy.cuts(), 1, "{length:?}: the original was asked for and cut off");
    assert!(rig.files_written().is_empty(), "{length:?}: {:?}", rig.files_written());
    why
}

// spec: EXT-452, IMM-009
#[test]
#[ignore = "needs tests/immich-env/immich-env.sh up"]
fn ext_452_a_transfer_that_is_cut_off_is_refused_and_writes_nothing() {
    let _turn = turn();
    let why = cut_off(Length::Honest);
    assert!(matches!(why, Failed::NotFetched | Failed::Incomplete), "{why:?}");
    // (the transfer looks finished: only the checksum of the server says it is not)
    assert_eq!(cut_off(Length::Unsaid), Failed::Incomplete);
}

/// A key that the server does not accept.
fn assert_refused(secret: &str) {
    let mut rig = rig_at(BASE, secret);
    assert_eq!(rig.check(), Err("Immich refused the key.".to_string()));
    let (rows, hint) = rig.search("lantern-harbour");
    assert!(rows.is_empty(), "{rows:?}");
    assert_eq!(hint, Some(crate::i18n::tr("link-search-failed")));
    let why = rig.card(&format!("{BASE}/photos/{}", asset("lantern-harbour.jpg"))).expect_err("no card");
    assert_eq!(why, Why::Reason(LinkNoCard::RefusedKey));
    let said = sentence(&why, "Immich");
    assert!(said.contains("refused the key"), "{said}");
}

// spec: IMM-010
#[test]
#[ignore = "needs tests/immich-env/immich-env.sh up"]
fn imm_010_a_deleted_or_unknown_key_is_refused_in_words() {
    let _turn = turn();
    assert_refused(&key("IMMICH_DELETED"));
    assert_refused("shale-env-no-such-key");
}

// spec: IMM-010
#[test]
#[ignore = "needs tests/immich-env/immich-env.sh up"]
fn imm_010_a_server_that_is_gone_is_said_as_such() {
    let _turn = turn();
    let closed = crate::http_curl::tests::closed_port();
    let url = format!("http://127.0.0.1:{}", closed.port);
    let mut rig = rig_at(&url, &key("IMMICH_FULL"));
    assert_eq!(rig.check(), Err("Immich cannot be reached.".to_string()));
    let (rows, hint) = rig.search("lantern-harbour");
    assert!(rows.is_empty(), "{rows:?}");
    assert_eq!(hint, Some(crate::i18n::tr("link-search-failed")));
    let why = rig.card(&format!("{url}/photos/{}", asset("lantern-harbour.jpg"))).expect_err("no card");
    assert_eq!(why, Why::Reason(LinkNoCard::Offline));
    assert_eq!(sentence(&why, "Immich"), "The server cannot be reached.");
}
