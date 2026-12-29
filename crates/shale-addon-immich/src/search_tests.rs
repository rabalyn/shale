use super::*;
use crate::fake_server::{account, asset, filled, id, FakeImmich, Fault, URL};
use shale_source_protocol::validate::Validate;
use std::collections::BTreeSet;

fn described(n: u32, name: &str, text: &str) -> Value {
    let mut value = asset(n, name, "image/jpeg", "IMAGE");
    value["exifInfo"]["description"] = json!(text);
    value
}

/// Pictures that "core" finds by each of the three searches.
fn cores() -> FakeImmich {
    let mut f = FakeImmich::new(URL);
    let mut content = asset(1, "content.jpg", "image/jpeg", "IMAGE");
    content["smart"] = json!("core");
    f.assets.push(content);
    f.assets.push(described(2, "described.jpg", "the core of a long story that goes on and on until it is far too long to be a label"));
    f.assets.push(asset(3, "my-core.jpg", "image/jpeg", "IMAGE"));
    f.assets.push(described(4, "Core-first.jpg", "core too"));
    f
}

fn titles(f: &FakeImmich, limit: usize) -> Vec<String> {
    run(f, &account(URL, json!({})), "core", limit, None).unwrap().hits.into_iter().map(|h| h.title).collect()
}

// spec: IMM-003
#[test]
fn imm_003_three_searches_of_eight_hits_are_asked_and_none_for_no_text() {
    let f = cores();
    let account = account(URL, json!({}));
    assert!(run(&f, &account, "  ", 20, None).unwrap().hits.is_empty());
    assert!(f.asked().is_empty());
    run(&f, &account, " core ", 20, None).unwrap();
    let mut asked: Vec<(String, Value)> = f.log.lock().unwrap().iter().map(|r| (r.method.clone(), serde_json::from_str(r.body.as_deref().unwrap()).unwrap())).collect();
    asked.sort_by_key(|(_, body)| body.to_string());
    assert_eq!(
        asked,
        [
            ("POST".to_string(), json!({"description": "core", "size": 8, "withExif": true, "order": "desc"})),
            ("POST".to_string(), json!({"originalFileName": "core", "size": 8, "withExif": true, "order": "desc"})),
            ("POST".to_string(), json!({"query": "core", "size": 8, "withExif": true})),
        ]
    );
    assert_eq!((f.count("search/metadata"), f.count("search/smart")), (2, 1));
}

// spec: IMM-003
#[test]
fn imm_003_names_that_begin_with_the_text_come_first_and_no_picture_twice() {
    let f = cores();
    assert_eq!(titles(&f, 20), ["core too", "my-core", "described", "content"]);
    assert_eq!(titles(&f, 2), ["core too", "my-core"]);
}

// spec: IMM-003
#[test]
fn imm_003_content_is_not_searched_when_the_account_has_it_off() {
    let f = cores();
    run(&f, &account(URL, json!({"search_content": false})), "core", 20, None).unwrap();
    assert_eq!((f.count("search/metadata"), f.count("search/smart")), (2, 0));
}

// spec: IMM-003
#[test]
fn imm_003_a_server_without_smart_search_is_asked_once() {
    let mut f = cores();
    f.smart = false;
    let kept = account(URL, json!({}));
    for _ in 0..3 {
        assert_eq!(run(&f, &kept, "core", 20, None).unwrap().hits.len(), 3);
    }
    assert_eq!(f.count("search/smart"), 1);
    run(&f, &account(URL, json!({})), "core", 20, None).unwrap();
    assert_eq!(f.count("search/smart"), 2);
}

// spec: IMM-003, IMM-010
#[test]
fn imm_003_one_failed_search_does_not_hide_the_others() {
    let mut f = cores();
    f.faults.insert("search/smart".into(), Fault::Status(500));
    assert_eq!(titles(&f, 20), ["core too", "my-core", "described"]);
    f.faults.insert("search/metadata".into(), Fault::Status(503));
    assert_eq!(run(&f, &account(URL, json!({})), "core", 20, None).unwrap_err(), "Immich answered with an error (503).");
}

// spec: IMM-010, IMM-003
#[test]
fn imm_010_a_refused_key_and_a_missing_permission_are_said() {
    let mut f = cores();
    f.bad_key = true;
    assert_eq!(run(&f, &account(URL, json!({})), "core", 20, None).unwrap_err(), "Immich refused the key.");
    f.bad_key = false;
    f.permissions = vec!["asset.view"];
    assert_eq!(run(&f, &account(URL, json!({})), "core", 20, None).unwrap_err(), "This key lacks the permission asset.read.");
    f.faults.insert("search/metadata".into(), Fault::Message(400, "Missing required permission: asset.read"));
    f.faults.insert("search/smart".into(), Fault::Status(404));
    assert_eq!(run(&f, &account(URL, json!({})), "core", 20, None).unwrap_err(), "This key lacks the permission asset.read.");
    f.faults.insert("search/metadata".into(), Fault::Status(404));
    assert_eq!(run(&f, &account(URL, json!({})), "core", 20, None).unwrap_err(), "This address answers, but not as an Immich.");
    f.faults.insert("search/metadata".into(), Fault::Host("the certificate is not valid for secret-host"));
    f.faults.insert("search/smart".into(), Fault::Host("certificate"));
    assert_eq!(run(&f, &account(URL, json!({})), "core", 20, None).unwrap_err(), "The certificate of the Immich server is not trusted.");
}

// spec: IMM-004, IMM-003
#[test]
fn imm_004_a_row_names_the_day_and_the_city_and_a_video_is_only_linked() {
    let mut f = filled(URL);
    f.assets.push(asset(2, "beach.mp4", "video/mp4", "VIDEO"));
    f.assets.push(asset(3, "beach.mp3", "audio/mpeg", "AUDIO"));
    let mut gone = asset(4, "beach-old.jpg", "image/jpeg", "IMAGE");
    gone["isTrashed"] = json!(true);
    f.assets.push(gone);
    let hits = run(&f, &account(URL, json!({"search_content": false})), "beach", 20, None).unwrap().hits;
    let rows: Vec<(&str, &str, &str, bool)> = hits.iter().map(|h| (h.title.as_str(), h.detail.as_str(), h.kind.as_str(), h.file)).collect();
    assert_eq!(rows, [("Evening at the beach", "beach.heic · 2026-05-04 · Harbor", "Picture", true), ("beach", "2026-05-04 · Harbor", "Video", false)]);
    assert_eq!(hits[0].url, format!("{URL}/photos/{}", id(1)));
}

// spec: IMM-004
#[test]
fn imm_004_a_hostile_answer_gives_no_path_and_no_oversized_row() {
    let mut f = FakeImmich::new(URL);
    let account = account(URL, json!({"search_content": false}));
    let long = "n".repeat(4000);
    let items = json!({"assets": {"items": [{"id": "../../users", "type": "IMAGE"}, null, 5, asset(1, &long, "image/jpeg", "IMAGE")]}});
    f.faults.insert("search/metadata".into(), Fault::Body(Box::leak(items.to_string().into_boxed_str())));
    let answer = run(&f, &account, "n", 20, None).unwrap();
    assert_eq!(answer.hits.len(), 1);
    assert_eq!(answer.hits[0].title.chars().count(), MAX_LINK_LINE);
    shale_source_protocol::validate::Validate::validate(&answer).unwrap();
    for body in ["[]", "{\"assets\":{\"items\":7}}", "<html>"] {
        f.faults.insert("search/metadata".into(), Fault::Body(body));
        assert_eq!(run(&f, &account, "n", 20, None).unwrap_err(), "This address answers, but not as an Immich.", "{body}");
    }
}

// spec: IMM-012
#[test]
fn imm_012_a_picture_and_a_video_have_a_small_picture_but_only_a_picture_a_file() {
    let mut f = FakeImmich::new(URL);
    f.assets.push(asset(1, "beach.jpg", "image/jpeg", "IMAGE"));
    f.assets.push(asset(2, "beach.mp4", "video/mp4", "VIDEO"));
    let hits = run(&f, &account(URL, json!({"search_content": false})), "beach", 20, None).unwrap().hits;
    let rows: Vec<(&str, bool, bool)> = hits.iter().map(|h| (h.kind.as_str(), h.picture, h.file)).collect();
    assert_eq!(rows, [("Picture", true, true), ("Video", true, false)]);
}

/// Every page from the first one on: the addresses of each, and the last answer. Panics where the pages do not end.
fn pages(f: &FakeImmich, account: &AccountConfig) -> (Vec<Vec<String>>, LinkSearchAnswer) {
    let (mut cursor, mut all) = (String::new(), Vec::new());
    for _ in 0..50 {
        let before = f.asked().len();
        let answer = run(f, account, "core", 20, Some(&cursor)).unwrap();
        answer.validate().expect("the answer passes the protocol's checks");
        assert!(f.asked().len() - before <= 3, "at most 3 requests for one page");
        all.push(answer.hits.iter().map(|h| h.url.clone()).collect());
        match &answer.next {
            Some(next) => cursor = next.clone(),
            None => return (all, answer),
        }
    }
    panic!("the pages never end");
}

/// More than one page of every search: names, descriptions (some of the same pictures) and content, between them some that are no row.
fn many() -> (FakeImmich, BTreeSet<String>) {
    let mut f = FakeImmich::new(URL);
    let mut expected = BTreeSet::new();
    let mut put = |f: &mut FakeImmich, value: Value, shown: bool| {
        if shown {
            expected.insert(format!("{URL}/photos/{}", value["id"].as_str().unwrap()));
        }
        f.assets.push(value);
    };
    for n in 0..45 {
        // (after the first two pages every fifth is a sound and every seventh in the trash: neither is a row. Before, every search has a full page of rows, more
        // than one page of the list holds)
        let (sound, trashed, again) = (n >= 16 && n % 5 == 0, n >= 16 && n % 7 == 0, n >= 16 && n % 3 == 0);
        let (kind, shown) = if sound { ("AUDIO", false) } else { ("IMAGE", !trashed) };
        let mut value = asset(n, &format!("core-{n:02}.jpg"), "image/jpeg", kind);
        value["isTrashed"] = json!(trashed);
        if again {
            value["exifInfo"]["description"] = json!("core again");
        }
        put(&mut f, value, shown);
    }
    for n in 0..30 {
        put(&mut f, described(100 + n, &format!("told-{n:02}.jpg"), "the core of it"), true);
    }
    for n in 0..11 {
        let mut value = asset(200 + n, &format!("seen-{n:02}.jpg"), "image/jpeg", "IMAGE");
        value["smart"] = json!("core");
        put(&mut f, value, true);
    }
    (f, expected)
}

// spec: IMM-013
#[test]
fn imm_013_paging_to_the_end_lists_every_hit_the_server_has() {
    let (f, expected) = many();
    let (pages, last) = pages(&f, &account(URL, json!({})));
    assert!(pages.iter().all(|p| p.len() <= 20), "{pages:?}");
    let listed: BTreeSet<String> = pages.concat().into_iter().collect();
    assert_eq!(listed, expected);
    assert!(!last.capped);
}

// spec: IMM-013
#[test]
fn imm_013_a_page_without_a_row_is_not_the_end_and_a_search_that_is_done_is_not_asked_again() {
    let mut f = FakeImmich::new(URL);
    for n in 0..16 {
        f.assets.push(asset(n, &format!("core-{n:02}.mp3"), "audio/mpeg", "AUDIO"));
    }
    f.assets.push(asset(16, "core-last.jpg", "image/jpeg", "IMAGE"));
    let account = account(URL, json!({}));
    let first = run(&f, &account, "core", 20, Some("")).unwrap();
    assert!(first.hits.is_empty());
    // (the descriptions and the content had one page without a hit: they are done)
    assert_eq!(first.next.as_deref(), Some("n:2.0"));
    let (pages, _) = pages(&f, &account);
    assert_eq!(pages.concat(), [format!("{URL}/photos/{}", f.assets[16]["id"].as_str().unwrap())]);
    let before = f.asked().len();
    run(&f, &account, "core", 20, Some("n:3.0")).unwrap();
    assert_eq!(f.asked().len() - before, 1);
}

// spec: IMM-013
#[test]
fn imm_013_a_search_that_failed_keeps_its_place() {
    let mut f = cores();
    f.faults.insert("search/smart".into(), Fault::Status(503));
    let account = account(URL, json!({}));
    let first = run(&f, &account, "core", 20, Some("")).unwrap();
    assert_eq!(first.next.as_deref(), Some("c:1.0"));
    assert!(run(&f, &account, "core", 20, Some("c:1.0")).is_err(), "nothing answered: the host keeps the place");
    f.faults.clear();
    let again = run(&f, &account, "core", 20, Some("c:1.0")).unwrap();
    assert_eq!((again.hits.len(), again.next), (1, None));
}

// spec: IMM-013
#[test]
fn imm_013_a_next_page_that_cannot_be_asked_for_says_that_the_server_gives_no_more() {
    let mut f = FakeImmich::new(URL);
    for path in ["search/metadata", "search/smart"] {
        f.faults.insert(path.into(), Fault::Body(r#"{"assets": {"items": [], "nextPage": "1"}}"#));
    }
    let answer = run(&f, &account(URL, json!({})), "core", 20, Some("")).unwrap();
    assert_eq!((answer.next, answer.capped), (None, true));
}

// spec: IMM-013
#[test]
fn imm_013_a_cursor_that_is_not_one_of_the_add_on_is_refused_and_nothing_is_asked() {
    let f = cores();
    let account = account(URL, json!({}));
    for bad in ["x", "n", "n:1", "n:0.0", "n:1.8", "n:+1.0", "n:1.0;", "c:1.0;n:1.0", "n:1.0;n:1.0", "n:99999999.0", "s3cret:1.0"] {
        let e = run(&f, &account, "core", 20, Some(bad)).unwrap_err();
        assert_eq!(e, "the cursor is not one of this add-on", "{bad}");
    }
    assert!(f.asked().is_empty());
}
