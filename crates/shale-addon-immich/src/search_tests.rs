use super::*;
use crate::fake_server::{account, asset, filled, id, FakeImmich, Fault, URL};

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
    run(f, &account(URL, json!({})), "core", limit).unwrap().hits.into_iter().map(|h| h.title).collect()
}

// spec: IMM-003
#[test]
fn imm_003_three_searches_of_eight_hits_are_asked_and_none_for_no_text() {
    let f = cores();
    let account = account(URL, json!({}));
    assert!(run(&f, &account, "  ", 20).unwrap().hits.is_empty());
    assert!(f.asked().is_empty());
    run(&f, &account, " core ", 20).unwrap();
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
    run(&f, &account(URL, json!({"search_content": false})), "core", 20).unwrap();
    assert_eq!((f.count("search/metadata"), f.count("search/smart")), (2, 0));
}

// spec: IMM-003
#[test]
fn imm_003_a_server_without_smart_search_is_asked_once() {
    let mut f = cores();
    f.smart = false;
    let kept = account(URL, json!({}));
    for _ in 0..3 {
        assert_eq!(run(&f, &kept, "core", 20).unwrap().hits.len(), 3);
    }
    assert_eq!(f.count("search/smart"), 1);
    run(&f, &account(URL, json!({})), "core", 20).unwrap();
    assert_eq!(f.count("search/smart"), 2);
}

// spec: IMM-003, IMM-010
#[test]
fn imm_003_one_failed_search_does_not_hide_the_others() {
    let mut f = cores();
    f.faults.insert("search/smart".into(), Fault::Status(500));
    assert_eq!(titles(&f, 20), ["core too", "my-core", "described"]);
    f.faults.insert("search/metadata".into(), Fault::Status(503));
    assert_eq!(run(&f, &account(URL, json!({})), "core", 20).unwrap_err(), "Immich answered with an error (503).");
}

// spec: IMM-010, IMM-003
#[test]
fn imm_010_a_refused_key_and_a_missing_permission_are_said() {
    let mut f = cores();
    f.bad_key = true;
    assert_eq!(run(&f, &account(URL, json!({})), "core", 20).unwrap_err(), "Immich refused the key.");
    f.bad_key = false;
    f.permissions = vec!["asset.view"];
    assert_eq!(run(&f, &account(URL, json!({})), "core", 20).unwrap_err(), "This key lacks the permission asset.read.");
    f.faults.insert("search/metadata".into(), Fault::Message(400, "Missing required permission: asset.read"));
    f.faults.insert("search/smart".into(), Fault::Status(404));
    assert_eq!(run(&f, &account(URL, json!({})), "core", 20).unwrap_err(), "This key lacks the permission asset.read.");
    f.faults.insert("search/metadata".into(), Fault::Status(404));
    assert_eq!(run(&f, &account(URL, json!({})), "core", 20).unwrap_err(), "This address answers, but not as an Immich.");
    f.faults.insert("search/metadata".into(), Fault::Host("the certificate is not valid for secret-host"));
    f.faults.insert("search/smart".into(), Fault::Host("certificate"));
    assert_eq!(run(&f, &account(URL, json!({})), "core", 20).unwrap_err(), "The certificate of the Immich server is not trusted.");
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
    let hits = run(&f, &account(URL, json!({"search_content": false})), "beach", 20).unwrap().hits;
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
    let answer = run(&f, &account, "n", 20).unwrap();
    assert_eq!(answer.hits.len(), 1);
    assert_eq!(answer.hits[0].title.chars().count(), MAX_LINK_LINE);
    shale_source_protocol::validate::Validate::validate(&answer).unwrap();
    for body in ["[]", "{\"assets\":{\"items\":7}}", "<html>"] {
        f.faults.insert("search/metadata".into(), Fault::Body(body));
        assert_eq!(run(&f, &account, "n", 20).unwrap_err(), "This address answers, but not as an Immich.", "{body}");
    }
}

// spec: IMM-012
#[test]
fn imm_012_a_picture_and_a_video_have_a_small_picture_but_only_a_picture_a_file() {
    let mut f = FakeImmich::new(URL);
    f.assets.push(asset(1, "beach.jpg", "image/jpeg", "IMAGE"));
    f.assets.push(asset(2, "beach.mp4", "video/mp4", "VIDEO"));
    let hits = run(&f, &account(URL, json!({"search_content": false})), "beach", 20).unwrap().hits;
    let rows: Vec<(&str, bool, bool)> = hits.iter().map(|h| (h.kind.as_str(), h.picture, h.file)).collect();
    assert_eq!(rows, [("Picture", true, true), ("Video", true, false)]);
}
