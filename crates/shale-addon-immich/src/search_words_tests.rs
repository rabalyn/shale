use super::super::run as search;
use super::*;
use crate::fake_server::{account, asset, id, FakeImmich, Fault, URL};
use serde_json::{json, Value};
use shale_source_protocol::validate::Validate;
use std::collections::BTreeSet;

/// A picture with this file name and description.
fn picture(n: u32, name: &str, description: &str) -> Value {
    let mut value = asset(n, name, "image/jpeg", "IMAGE");
    value["exifInfo"]["description"] = json!(description);
    value
}

fn immich(assets: impl IntoIterator<Item = Value>) -> FakeImmich {
    let mut f = FakeImmich::new(URL);
    f.assets.extend(assets);
    f
}

fn no_content() -> AccountConfig {
    account(URL, json!({"search_content": false}))
}

/// One page as the host asks for it.
fn page(f: &FakeImmich, account: &AccountConfig, query: &str, cursor: &str) -> LinkSearchAnswer {
    let answer = search(f, account, query, 20, Some(cursor)).unwrap();
    answer.validate().expect("the answer passes the protocol's checks");
    answer
}

fn titles(f: &FakeImmich, query: &str) -> Vec<String> {
    page(f, &no_content(), query, "").hits.into_iter().map(|h| h.title).collect()
}

/// The path, the field and the text of every request since the `from`th, sorted.
fn asked_since(f: &FakeImmich, from: usize) -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> = f.log.lock().unwrap()[from..]
        .iter()
        .map(|r| {
            let body: Value = serde_json::from_str(r.body.as_deref().unwrap()).unwrap();
            let field = ["originalFileName", "description", "query"].into_iter().find(|k| !body[*k].is_null()).unwrap();
            (field.to_string(), body[field].as_str().unwrap().to_string())
        })
        .collect();
    all.sort();
    all
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> = expected.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    all.sort();
    all
}

// spec: IMM-014
#[test]
fn imm_014_each_word_is_asked_by_name_and_by_description_and_the_whole_text_once_by_content() {
    let f = immich([]);
    page(&f, &account(URL, json!({})), "  lantern meadow ", "");
    let expected = [("originalFileName", "lantern"), ("description", "lantern"), ("originalFileName", "meadow"), ("description", "meadow"), ("query", "lantern meadow")];
    assert_eq!(asked_since(&f, 0), pairs(&expected));
    // (the longest three; a word of one character is only compared)
    let from = f.asked().len();
    page(&f, &no_content(), "aa cccc x bb ddd", "");
    let expected: Vec<(&str, &str)> = ["aa", "cccc", "ddd"].iter().flat_map(|w| [("originalFileName", *w), ("description", *w)]).collect();
    assert_eq!(asked_since(&f, from), pairs(&expected));
}

// spec: IMM-014
#[test]
fn imm_014_one_quoted_piece_and_a_word_twice_are_asked_as_one() {
    for (query, word) in [("\"old town\"", "old town"), ("Core core", "Core"), ("\"open", "open")] {
        let f = immich([]);
        page(&f, &account(URL, json!({})), query, "");
        assert_eq!(asked_since(&f, 0), pairs(&[("originalFileName", word), ("description", word), ("query", word)]), "{query}");
    }
}

// spec: IMM-014
#[test]
fn imm_014_the_words_of_a_hit_may_stand_in_different_fields_in_any_order() {
    let mut norway = picture(4, "lamp-north.jpg", "");
    norway["exifInfo"]["country"] = json!("Norway");
    let mut film = asset(5, "lamp-film.mp4", "video/mp4", "VIDEO");
    film["exifInfo"] = json!({"city": "Bergen"});
    let f = immich([picture(1, "lamp-one.jpg", "on the meadow"), picture(2, "other.jpg", "only the meadow"), picture(3, "lamp-bare.jpg", ""), norway, film]);
    for query in ["lamp meadow", "meadow lamp"] {
        assert_eq!(titles(&f, query), ["on the meadow"], "{query}");
    }
    assert_eq!(titles(&f, "lamp norway"), ["lamp-north"]);
    assert_eq!(titles(&f, "bergen lamp"), ["lamp-film"]);
    assert_eq!(titles(&f, "lamp video"), ["lamp-film"]);
    // (the day taken and the city of the assets of `asset`)
    assert_eq!(titles(&f, "bare 2026-05"), ["lamp-bare"]);
    assert_eq!(titles(&f, "bare harbor"), ["lamp-bare"]);
    assert!(titles(&f, "lamp nothing").is_empty());
}

// spec: IMM-014
#[test]
fn imm_014_an_accent_in_a_text_of_the_picture_does_not_hide_it() {
    // (only the request for `lamp` brings these: this server, unlike Immich, looks for the letters as they are)
    let f = immich([picture(1, "big-lamp.jpg", "Cr\u{e8}me br\u{fb}l\u{e9}e"), picture(2, "Cr\u{e8}me.jpg", "a lamp")]);
    let order: Vec<String> = page(&f, &no_content(), "lamp creme", "").hits.into_iter().map(|h| h.url).collect();
    assert_eq!(order, [2, 1].map(|n| format!("{URL}/photos/{}", id(n))), "a name that begins with a word comes first, with its accent too");
}

// spec: IMM-014
#[test]
fn imm_014_quoted_words_are_one_piece_among_others() {
    let f = immich([picture(1, "lamp.jpg", "the old town at night"), picture(2, "lamp-2.jpg", "the town is old")]);
    assert_eq!(titles(&f, "\"old town\" lamp"), ["the old town at night"]);
    assert_eq!(titles(&f, "old town lamp").len(), 2);
}

// spec: IMM-014
#[test]
fn imm_014_an_answer_to_the_request_for_a_word_counts_as_a_match_of_it() {
    // (Immich takes `_` as any character; a comparison of the letters would not)
    let f = immich([picture(1, "abc.jpg", "meadow")]);
    assert_eq!(titles(&f, "a_c meadow"), ["meadow"]);
}

// spec: IMM-014
#[test]
fn imm_014_names_beginning_with_a_word_come_first_then_names_with_all_and_content_hits_last() {
    let mut content = asset(1, "unrelated.jpg", "image/jpeg", "IMAGE");
    content["smart"] = json!("lamp meadow");
    let f = immich([content, picture(2, "x.jpg", "a lamp on the meadow"), picture(3, "big-lamp-meadow.jpg", ""), picture(4, "meadow-at-night.jpg", "lamp")]);
    let order: Vec<String> = page(&f, &account(URL, json!({})), "lamp meadow", "").hits.into_iter().map(|h| h.url).collect();
    let expected = [4, 3, 2, 1].map(|n| format!("{URL}/photos/{}", id(n)));
    assert_eq!(order, expected);
    // (a host without `link-more` gets the same rows, as many as it takes)
    let old = search(&f, &account(URL, json!({})), "lamp meadow", 2, None).unwrap();
    assert_eq!((old.hits.iter().map(|h| h.url.clone()).collect::<Vec<_>>(), old.next), (expected[..2].to_vec(), None));
}

// spec: IMM-014
#[test]
fn imm_014_content_hits_are_not_compared_and_are_not_asked_when_off() {
    let mut content = asset(1, "unrelated.jpg", "image/jpeg", "IMAGE");
    content["smart"] = json!("lamp meadow");
    let mut f = immich([content]);
    assert_eq!(page(&f, &account(URL, json!({})), "lamp meadow", "").hits.len(), 1);
    let from = f.asked().len();
    assert!(page(&f, &no_content(), "lamp meadow", "").hits.is_empty());
    assert_eq!(f.asked().len() - from, 4);
    f.smart = false;
    let kept = account(URL, json!({}));
    page(&f, &kept, "lamp meadow", "");
    let from = f.asked().len();
    page(&f, &kept, "lamp meadow", "");
    assert_eq!(f.asked().len() - from, 4, "a server without smart search is asked once");
}

/// Every page from the first one on. Fails where the pages do not end, name a row twice or ask more than 7 requests.
fn every(f: &FakeImmich, account: &AccountConfig, query: &str) -> (BTreeSet<String>, usize) {
    let (mut cursor, mut listed) = (String::new(), BTreeSet::new());
    for pages in 1..=60 {
        let before = f.asked().len();
        let answer = page(f, account, query, &cursor);
        assert!(f.asked().len() - before <= 7, "at most 7 requests for one page");
        let urls: BTreeSet<String> = answer.hits.iter().map(|h| h.url.clone()).collect();
        assert_eq!(urls.len(), answer.hits.len(), "no row twice in a page");
        listed.extend(urls);
        match answer.next {
            Some(next) => cursor = next,
            None => return (listed, pages),
        }
    }
    panic!("the pages never end");
}

/// 40 names with "lamp" and descriptions with "meadow", 20 the other way round, 30 pictures that hold only one of the two, 11 content
/// hits: more on one page than it holds.
fn many() -> (FakeImmich, BTreeSet<String>) {
    let mut assets = Vec::new();
    for n in 0..40 {
        assets.push(picture(n, &format!("lamp-{n:02}.jpg"), "the meadow"));
    }
    for n in 0..20 {
        assets.push(picture(300 + n, &format!("meadow-{n:02}.jpg"), "the lamp"));
    }
    for n in 0..30 {
        assets.push(picture(100 + n, &format!("lamp-only-{n:02}.jpg"), ""));
    }
    for n in 0..11 {
        let mut content = asset(200 + n, &format!("seen-{n:02}.jpg"), "image/jpeg", "IMAGE");
        content["smart"] = json!("lamp meadow");
        assets.push(content);
    }
    let expected = (0..40).chain(200..211).chain(300..320).map(|n| format!("{URL}/photos/{}", id(n))).collect();
    (immich(assets), expected)
}

// spec: IMM-015
#[test]
fn imm_015_paging_to_the_end_lists_every_hit() {
    let (f, expected) = many();
    let (listed, pages) = every(&f, &account(URL, json!({})), "lamp meadow");
    assert_eq!(listed, expected);
    assert!(pages > 2, "{pages}");
}

// spec: IMM-015
#[test]
fn imm_015_a_page_without_a_hit_asks_once_and_offers_more() {
    let f = immich((0..30).map(|n| picture(n, &format!("lamp-{n:02}.jpg"), "")));
    let first = page(&f, &no_content(), "lamp meadow", "");
    assert!(first.hits.is_empty());
    assert_eq!(f.asked().len(), 4);
    // (only the search that has a further page is named: by name, the second asked word, `meadow` being the longer one)
    assert_eq!(first.next.as_deref(), Some("2;2:2.0"));
    let from = f.asked().len();
    page(&f, &no_content(), "lamp meadow", "2;2:2.0");
    assert_eq!(asked_since(&f, from), pairs(&[("originalFileName", "lamp")]));
}

// spec: IMM-015
#[test]
fn imm_015_no_more_than_four_requests_are_on_their_way_at_once() {
    let mut f = immich([]);
    f.hold = true;
    page(&f, &account(URL, json!({})), "lamp meadow night", "");
    assert_eq!(f.asked().len(), 7);
    assert_eq!(f.most_at_once(), 4);
}

// spec: IMM-015, IMM-010
#[test]
fn imm_015_a_failed_search_keeps_its_place_and_a_refused_key_ends_all() {
    let mut f = immich([picture(1, "lamp.jpg", "meadow")]);
    f.faults.insert("search/smart".into(), Fault::Status(503));
    let account = account(URL, json!({}));
    let first = page(&f, &account, "lamp meadow", "");
    assert_eq!((first.hits.len(), first.next.as_deref()), (1, Some("2;6:1.0")));
    assert!(search(&f, &account, "lamp meadow", 20, Some("2;6:1.0")).is_err(), "nothing answered: the host keeps the place");
    f.faults.clear();
    assert_eq!(page(&f, &account, "lamp meadow", "2;6:1.0").next, None);
    f.faults.insert("search/metadata".into(), Fault::Status(503));
    assert_eq!(search(&f, &no_content(), "lamp meadow", 20, Some("")).unwrap_err(), "Immich answered with an error (503).");
    f.faults.clear();
    f.bad_key = true;
    assert_eq!(search(&f, &no_content(), "lamp meadow", 20, Some("")).unwrap_err(), "Immich refused the key.");
}

// spec: IMM-015
#[test]
fn imm_015_a_cursor_that_does_not_fit_is_refused_and_nothing_is_asked() {
    let f = immich([]);
    let account = no_content();
    let bad = ["x", "2", "2;", "3;0:1.0", "2;4:1.0", "2;7:1.0", "2;0:0.0", "2;0:1.8", "2;+0:1.0", "2;0:1.0;0:1.0", "2;1:1.0;0:1.0", "2;0:99999999.0", "99999999;0:1.0", "n:1.0", "2;n:1.0"];
    for bad in bad {
        let e = search(&f, &account, "lamp meadow", 20, Some(bad)).unwrap_err();
        assert_eq!(e, "the cursor is not one of this add-on", "{bad}");
    }
    assert!(search(&f, &account, "lamp", 20, Some("2;0:1.0")).is_err(), "nor is it one of one word");
    assert!(f.asked().is_empty());
}
