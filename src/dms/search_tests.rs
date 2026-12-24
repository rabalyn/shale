//! DMS-067 and DMS-068 through the backend of the `[[d ` list and a pretend server that searches titles as Paperless-ngx 3.x
//! does: every word in the title, any order; quotes are letters like others; a blank title search finds nothing.

use crate::dms::completion::{server_backend, Backend};
use crate::dms::fake_server::{FakePaperless, Response, TOKEN};
use crate::secret::Secret;
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Clone)]
struct Doc {
    id: u64,
    title: String,
    correspondent: Option<u64>,
    kind: Option<u64>,
    tags: Vec<u64>,
}

fn doc(id: u64, title: &str) -> Doc {
    Doc { id, title: title.into(), correspondent: None, kind: None, tags: Vec::new() }
}

const CORRESPONDENTS: [(u64, &str); 3] = [(1, "Acme"), (2, "Tax Office"), (3, "M\u{fc}ller")];
const TYPES: [(u64, &str); 2] = [(1, "Invoice"), (2, "Acme")];
const TAGS: [(u64, &str); 3] = [(1, "paid"), (2, "home"), (3, "Acme")];

fn decoded(value: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = value.as_bytes().iter();
    while let Some(&b) = rest.next() {
        if b == b'%' {
            let hex: Vec<u8> = rest.by_ref().take(2).copied().collect();
            bytes.push(u8::from_str_radix(std::str::from_utf8(&hex).unwrap(), 16).unwrap());
        } else {
            bytes.push(b);
        }
    }
    String::from_utf8(bytes).unwrap()
}

fn answer(docs: &[Doc], query: &str) -> Response {
    let value = |name: &str| query.split('&').find_map(|p| p.strip_prefix(name)?.strip_prefix('=')).map(decoded);
    let holds = |doc: &Doc| {
        let title = doc.title.to_lowercase();
        value("title_search").is_none_or(|words| !words.trim().is_empty() && words.to_lowercase().split_whitespace().all(|w| title.contains(w)))
            && value("correspondent__id").is_none_or(|id| doc.correspondent == id.parse().ok())
            && value("document_type__id").is_none_or(|id| doc.kind == id.parse().ok())
            && value("tags__id__all").is_none_or(|ids| ids.split(',').all(|id| id.parse().is_ok_and(|id| doc.tags.contains(&id))))
    };
    let found: Vec<&Doc> = docs.iter().filter(|d| holds(d)).collect();
    let page: usize = value("page").and_then(|p| p.parse().ok()).unwrap_or(1);
    let size: usize = value("page_size").and_then(|p| p.parse().ok()).unwrap();
    if page > 1 && (page - 1) * size >= found.len() {
        return Response::json(404, &json!({"detail": "Invalid page."}));
    }
    let rows: Vec<_> = found.iter().skip((page - 1) * size).take(size).map(|d| json!({"id": d.id, "title": d.title, "created": "2026-03-05", "correspondent": d.correspondent, "document_type": d.kind, "tags": d.tags})).collect();
    Response::json(200, &json!({"results": rows, "next": (page * size < found.len()).then_some("more")}))
}

/// The server, its backend and a switch that makes every filtered search fail.
fn server(docs: Vec<Doc>) -> (FakePaperless, Backend, Arc<AtomicBool>) {
    let broken = Arc::new(AtomicBool::new(false));
    let fails = broken.clone();
    let fake = FakePaperless::start(move |r| {
        let names = |list: &[(u64, &str)]| Response::json(200, &json!({"results": list.iter().map(|(id, name)| json!({"id": id, "name": name})).collect::<Vec<_>>(), "next": null}));
        match r.path() {
            "/api/correspondents/" => names(&CORRESPONDENTS),
            "/api/document_types/" => names(&TYPES),
            "/api/tags/" => names(&TAGS),
            _ if fails.load(Ordering::SeqCst) && r.query().contains("__id") => Response::json(400, &json!({})),
            _ => answer(&docs, r.query()),
        }
    });
    let backend = server_backend(fake.address(), || Some(Secret::new(TOKEN)));
    (fake, backend, broken)
}

/// The queries of the searches sent so far, without the parameters every search has.
fn searches(fake: &FakePaperless) -> Vec<String> {
    let fixed = ["fields=id,title,created,correspondent,document_type,tags", "page_size=20"];
    fake.requests().iter().filter(|r| r.path() == "/api/documents/").map(|r| r.query().split('&').filter(|p| !fixed.contains(p)).collect::<Vec<_>>().join("&")).collect()
}

/// Every page of `query`, at most `limit` of them: the ids in the order listed, doubles and all, and the pages it took.
fn all_pages(backend: &Backend, query: &str, limit: u32) -> (Vec<u64>, u32) {
    let mut ids = Vec::new();
    for page in 1..=limit {
        let found = backend(query, page).unwrap();
        ids.extend(found.items.iter().map(|r| r.id));
        if !found.more {
            return (ids, page);
        }
    }
    panic!("{query}: more than {limit} pages");
}

fn ids(backend: &Backend, query: &str) -> Vec<u64> {
    backend(query, 1).unwrap().items.iter().map(|r| r.id).collect()
}

// spec: DMS-067
#[test]
fn dms_067_title_words_go_to_the_server_as_typed_in_one_request() {
    let (fake, backend, _) = server(vec![doc(1, "Rent contract"), doc(2, "Contract for the rent"), doc(3, "Rent")]);
    assert_eq!(ids(&backend, "contract"), [1, 2]);
    assert_eq!(ids(&backend, "rent contract"), [1, 2], "any order");
    assert_eq!(ids(&backend, "CONTRACT  rent"), [1, 2]);
    assert_eq!(searches(&fake), ["title_search=contract", "title_search=rent%20contract", "title_search=CONTRACT%20%20rent"], "one request each, the text as typed");
}

// spec: DMS-067
#[test]
fn dms_067_quoted_words_are_sent_as_words_and_compared_with_the_title() {
    let (fake, backend, _) = server(vec![doc(1, "Floor  1 room plan"), doc(2, "Room 1 floor plan"), doc(3, "floor 1"), doc(4, "Room on FLOOR 10")]);
    assert_eq!(ids(&backend, "\"floor 1\" room"), [1, 4], "blanks in the title count as one");
    assert_eq!(ids(&backend, "\"floor 1\""), [1, 3, 4]);
    assert_eq!(ids(&backend, "\"plan\" \"room plan\""), [1]);
    assert_eq!(searches(&fake), ["title_search=floor%201%20room", "title_search=floor%201", "title_search=plan%20room%20plan"]);
}

// spec: DMS-067
#[test]
fn dms_067_a_page_of_documents_that_all_fail_goes_on_to_the_next_one() {
    let mut docs: Vec<Doc> = (1..=50).map(|n| doc(n, "1 floor")).collect();
    docs.push(doc(51, "floor 1"));
    let (fake, backend, _) = server(docs);
    let found = backend("\"floor 1\"", 1).unwrap();
    assert_eq!((found.items.iter().map(|r| r.id).collect::<Vec<_>>(), found.more), (vec![51], false));
    assert_eq!(searches(&fake), ["title_search=floor%201", "title_search=floor%201&page=2", "title_search=floor%201&page=3"]);
}

// spec: DMS-067
#[test]
fn dms_067_a_page_stops_at_eight_requests_offers_more_and_loses_nothing() {
    let docs: Vec<Doc> = (1..=400).map(|n| doc(n, if n % 190 == 0 { "floor 1" } else { "1 floor" })).collect();
    let (fake, backend, _) = server(docs);
    let first = backend("\"floor 1\"", 1).unwrap();
    assert_eq!((first.items.len(), first.more, searches(&fake).len()), (0, true, 8));
    let (found, _) = all_pages(&backend, "\"floor 1\"", 10);
    assert_eq!(found, [190, 380]);
}

// spec: DMS-068
#[test]
fn dms_068_a_word_that_is_a_name_is_also_searched_as_a_filter_with_the_other_words() {
    let docs = vec![Doc { correspondent: Some(1), ..doc(1, "March bill") }, doc(2, "acme march"), Doc { kind: Some(1), ..doc(3, "march") }, Doc { tags: vec![2], ..doc(4, "march plan") }, doc(5, "march")];
    let (fake, backend, _) = server(docs);
    assert_eq!(ids(&backend, "ACME march"), [2, 1], "the titles first, then the correspondent's");
    assert_eq!(searches(&fake), ["title_search=ACME%20march", "title_search=march&correspondent__id=1", "title_search=march&document_type__id=2", "title_search=march&tags__id__all=3"]);
    assert_eq!(ids(&backend, "march invoice"), [3]);
    assert_eq!(ids(&backend, "home march"), [4]);
    backend("muller march", 1).unwrap();
    assert!(searches(&fake).contains(&"title_search=march&correspondent__id=3".to_string()), "a name is found without its accents");
    assert_eq!(ids(&backend, "\"tax office\" march"), Vec::<u64>::new());
    assert!(searches(&fake).contains(&"title_search=march&correspondent__id=2".to_string()), "a name of several words is typed in quotes");
}

// spec: DMS-068
#[test]
fn dms_068_words_that_are_all_names_are_searched_by_the_filters_alone() {
    let docs = vec![Doc { correspondent: Some(2), kind: Some(1), ..doc(1, "Letter") }, Doc { correspondent: Some(2), ..doc(2, "Other") }, Doc { tags: vec![1, 2], ..doc(3, "Scan") }];
    let (fake, backend, _) = server(docs);
    assert_eq!(ids(&backend, "\"tax office\" invoice"), [1]);
    assert_eq!(searches(&fake)[1], "correspondent__id=2&document_type__id=1", "both at once, and no blank title search");
    assert_eq!(ids(&backend, "paid home"), [3]);
    assert!(searches(&fake).contains(&"tags__id__all=1,2".to_string()));
}

// spec: DMS-068
#[test]
fn dms_068_one_word_is_searched_in_the_titles_only() {
    let docs = vec![Doc { correspondent: Some(1), ..doc(1, "Bill") }, doc(2, "acme")];
    let (fake, backend, _) = server(docs);
    assert_eq!(ids(&backend, "acme"), [2]);
    assert_eq!(ids(&backend, "\"tax office\""), Vec::<u64>::new());
    assert_eq!(searches(&fake).len(), 2);
    assert!(fake.requests().iter().all(|r| r.path() != "/api/tags/"));
}

// spec: DMS-068
#[test]
fn dms_068_no_more_than_four_searches_stand_side_by_side() {
    let (fake, backend, _) = server(vec![doc(1, "x")]);
    backend("acme paid home invoice", 1).unwrap();
    assert_eq!(searches(&fake).len(), 4);
}

// spec: DMS-068
#[test]
fn dms_068_every_hit_is_reached_once_over_the_pages_of_all_searches() {
    let mut docs: Vec<Doc> = (1..=50).map(|n| doc(n, "acme march")).collect();
    docs.extend((51..=75).map(|n| Doc { correspondent: Some(1), ..doc(n, "march") }));
    docs.extend((76..=80).map(|n| Doc { correspondent: Some(1), ..doc(n, "acme march") }));
    let (fake, backend, _) = server(docs);
    let (mut found, pages) = all_pages(&backend, "acme march", 6);
    // (a document of two searches may come with two pages: the list drops it, EXT-461)
    found.sort_unstable();
    found.dedup();
    assert_eq!(found, (1..=80).collect::<Vec<_>>());
    assert_eq!(pages, 3);
    let sent = searches(&fake);
    assert_eq!(sent.len(), 4 + 2 + 1, "a search that has no more is not asked again: {sent:?}");
}

// spec: DMS-068
#[test]
fn dms_068_a_failed_request_fails_the_page_and_the_same_page_is_asked_again() {
    let mut docs: Vec<Doc> = (1..=25).map(|n| Doc { correspondent: Some(1), ..doc(n, "march") }).collect();
    docs.push(doc(26, "acme march"));
    let (_fake, backend, broken) = server(docs);
    assert_eq!(backend("acme march", 1).unwrap().items.len(), 21);
    broken.store(true, Ordering::SeqCst);
    assert_eq!(backend("acme march", 2), Err("failed".to_string()));
    broken.store(false, Ordering::SeqCst);
    let second = backend("acme march", 2).unwrap();
    assert_eq!((second.items.len(), second.more), (5, false));
}
