//! DMS-067 and DMS-068 through the backend of the `[[d ` list and a pretend server that searches titles as Paperless-ngx 3.x
//! does: every word in the title, any order; quotes are letters like others; a blank title search finds nothing. Its full search
//! (`query=`, DMS-070) looks every word up in the `text` of a document, which stands for what the index holds; `*` and quote
//! marks are left out.

use crate::dms::completion::{backend_keeping, server_backend, Backend};
use crate::dms::fake_server::{FakePaperless, Response, TOKEN};
use crate::secret::Secret;
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone)]
struct Doc {
    id: u64,
    title: String,
    correspondent: Option<u64>,
    kind: Option<u64>,
    tags: Vec<u64>,
    /// what the full search finds it by
    text: String,
}

fn doc(id: u64, title: &str) -> Doc {
    Doc { id, title: title.into(), correspondent: None, kind: None, tags: Vec::new(), text: String::new() }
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
            && value("query").is_none_or(|query| {
                let text = doc.text.to_lowercase();
                query.to_lowercase().replace(['*', '"'], "").split_whitespace().all(|w| text.contains(w))
            })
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

/// What a test changes on the server while it runs.
#[derive(Default)]
struct Switches {
    /// every filtered search fails
    broken: AtomicBool,
    /// the lists of names fail
    no_names: AtomicBool,
    /// the first correspondent has another name
    renamed: AtomicBool,
    /// the full search answers 400: it cannot read the query
    bad_query: AtomicBool,
    /// the full search answers 500
    query_down: AtomicBool,
}

fn fake_server(docs: Vec<Doc>) -> (FakePaperless, Arc<Switches>) {
    let switches = Arc::new(Switches::default());
    let on = switches.clone();
    let fake = FakePaperless::start(move |r| {
        let names = |list: &[(u64, &str)]| Response::json(200, &json!({"results": list.iter().map(|(id, name)| json!({"id": id, "name": name})).collect::<Vec<_>>(), "next": null}));
        let list = match r.path() {
            "/api/correspondents/" => Some(CORRESPONDENTS.to_vec()),
            "/api/document_types/" => Some(TYPES.to_vec()),
            "/api/tags/" => Some(TAGS.to_vec()),
            _ => None,
        };
        match list {
            Some(_) if on.no_names.load(Ordering::SeqCst) => Response::json(400, &json!({})),
            Some(mut list) => {
                if r.path() == "/api/correspondents/" && on.renamed.load(Ordering::SeqCst) {
                    list[0].1 = "Other";
                }
                names(&list)
            }
            None if on.broken.load(Ordering::SeqCst) && r.query().contains("__id") => Response::json(400, &json!({})),
            None if on.bad_query.load(Ordering::SeqCst) && r.query().starts_with("query=") => Response::json(400, &json!({"detail": "Invalid query"})),
            // (no wait before the further tries)
            None if on.query_down.load(Ordering::SeqCst) && r.query().starts_with("query=") => Response::json(500, &json!({})).with_header("Retry-After", "0"),
            None => answer(&docs, r.query()),
        }
    });
    (fake, switches)
}

/// The server, its backend and the switches of the server.
fn server(docs: Vec<Doc>) -> (FakePaperless, Backend, Arc<Switches>) {
    let (fake, switches) = fake_server(docs);
    let backend = server_backend(fake.address(), || Some(Secret::new(TOKEN)));
    (fake, backend, switches)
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
    let sent = searches(&fake);
    assert_eq!(
        sent,
        ["title_search=contract", "query=contract%2A", "title_search=rent%20contract", "query=rent%20contract%2A", "title_search=CONTRACT%20%20rent", "query=CONTRACT%20rent%2A"],
        "one title search each, the text as typed, then the full search"
    );
}

// spec: DMS-067
#[test]
fn dms_067_quoted_words_are_sent_as_words_and_compared_with_the_title() {
    let (fake, backend, _) = server(vec![doc(1, "Floor  1 room plan"), doc(2, "Room 1 floor plan"), doc(3, "floor 1"), doc(4, "Room on FLOOR 10")]);
    assert_eq!(ids(&backend, "\"floor 1\" room"), [1, 4], "blanks in the title count as one");
    assert_eq!(ids(&backend, "\"floor 1\""), [1, 3, 4]);
    assert_eq!(ids(&backend, "\"plan\" \"room plan\""), [1]);
    let sent = searches(&fake);
    assert_eq!(sent, ["title_search=floor%201%20room", "query=%22floor%201%22%20room", "title_search=floor%201", "query=%22floor%201%22", "title_search=plan%20room%20plan", "query=%22plan%22%20%22room%20plan%22"]);
}

// spec: DMS-067
#[test]
fn dms_067_a_page_of_documents_that_all_fail_goes_on_to_the_next_one() {
    let mut docs: Vec<Doc> = (1..=50).map(|n| doc(n, "1 floor")).collect();
    docs.push(doc(51, "floor 1"));
    let (fake, backend, _) = server(docs);
    let found = backend("\"floor 1\"", 1).unwrap();
    assert_eq!((found.items.iter().map(|r| r.id).collect::<Vec<_>>(), found.more), (vec![51], false));
    assert_eq!(searches(&fake), ["title_search=floor%201", "query=%22floor%201%22", "title_search=floor%201&page=2", "title_search=floor%201&page=3"]);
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
    assert_eq!(searches(&fake), ["title_search=ACME%20march", "title_search=march&correspondent__id=1", "title_search=march&document_type__id=2", "title_search=march&tags__id__all=3", "query=ACME%20march%2A"]);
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
fn dms_068_one_word_or_quoted_piece_reads_no_names_and_no_filter_search() {
    let docs = vec![Doc { correspondent: Some(1), ..doc(1, "Bill") }, doc(2, "acme")];
    let (fake, backend, _) = server(docs);
    assert_eq!(ids(&backend, "acme"), [2]);
    assert_eq!(ids(&backend, "\"tax office\""), Vec::<u64>::new());
    assert_eq!(searches(&fake), ["title_search=acme", "query=acme%2A", "title_search=tax%20office", "query=%22tax%20office%22"]);
    assert!(fake.requests().iter().all(|r| r.path() != "/api/tags/"));
}

// spec: DMS-068
#[test]
fn dms_068_no_more_than_five_searches_stand_side_by_side() {
    let (fake, backend, _) = server(vec![doc(1, "x")]);
    backend("acme paid home invoice", 1).unwrap();
    let sent = searches(&fake);
    assert_eq!((sent.len(), sent[4].as_str()), (5, "query=acme%20paid%20home%20invoice%2A"), "{sent:?}");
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
    assert_eq!(sent.len(), 5 + 2 + 1, "a search that has no more is not asked again: {sent:?}");
}

// spec: DMS-068
#[test]
fn dms_068_a_failed_request_fails_the_page_and_the_same_page_is_asked_again() {
    let mut docs: Vec<Doc> = (1..=25).map(|n| Doc { correspondent: Some(1), ..doc(n, "march") }).collect();
    docs.push(doc(26, "acme march"));
    let (_fake, backend, switches) = server(docs);
    assert_eq!(backend("acme march", 1).unwrap().items.len(), 21);
    switches.broken.store(true, Ordering::SeqCst);
    assert_eq!(backend("acme march", 2), Err("failed".to_string()));
    switches.broken.store(false, Ordering::SeqCst);
    let second = backend("acme march", 2).unwrap();
    assert_eq!((second.items.len(), second.more), (5, false));
}

/// 25 documents found by their titles and 25 by their correspondent Acme.
fn two_kinds() -> Vec<Doc> {
    let mut docs: Vec<Doc> = (1..=25).map(|n| doc(n, "acme march")).collect();
    docs.extend((26..=50).map(|n| Doc { correspondent: Some(1), ..doc(n, "march") }));
    docs
}

// spec: DMS-068
#[test]
fn dms_068_names_that_answer_only_later_start_no_search_in_the_middle() {
    let (fake, backend, switches) = server(two_kinds());
    switches.no_names.store(true, Ordering::SeqCst);
    let first = backend("acme march", 1).unwrap();
    assert_eq!((first.items.len(), first.more), (20, true));
    switches.no_names.store(false, Ordering::SeqCst);
    let second = backend("acme march", 2).unwrap();
    assert_eq!((second.items.iter().map(|r| r.id).collect::<Vec<_>>(), second.more), ((21..=25).collect(), false));
    assert_eq!(searches(&fake), ["title_search=acme%20march", "query=acme%20march%2A", "title_search=acme%20march&page=2"]);
}

// spec: DMS-068
#[test]
fn dms_068_names_that_change_between_two_pages_lose_no_hit_of_the_first_plan() {
    let (fake, switches) = fake_server(two_kinds());
    // (names kept for no time: every look at them reads them again)
    let backend = backend_keeping(fake.address(), || Some(Secret::new(TOKEN)), Duration::ZERO);
    let mut found: Vec<u64> = ids(&backend, "acme march");
    switches.renamed.store(true, Ordering::SeqCst);
    found.extend(backend("acme march", 2).unwrap().items.iter().map(|r| r.id));
    found.sort_unstable();
    assert_eq!(found, (1..=50).collect::<Vec<_>>());
}

/// A document whose index holds `text`.
fn indexed(id: u64, title: &str, text: &str) -> Doc {
    Doc { text: text.into(), ..doc(id, title) }
}

/// The queries of the full searches sent so far.
fn full_searches(fake: &FakePaperless) -> Vec<String> {
    searches(fake).iter().filter_map(|s| s.strip_prefix("query=")).map(decoded).collect()
}

// spec: DMS-070
// the break: in `plan`, put the full search in front of the title searches (`searches.insert(0, ..)`)
#[test]
fn dms_070_the_title_matches_stand_above_the_text_hits_and_a_document_is_listed_once() {
    let (_fake, backend, _) = server(vec![indexed(1, "Letter", "about the roof"), indexed(2, "Roof offer", "roof offer")]);
    assert_eq!(ids(&backend, "roof"), [2, 1]);
}

// spec: DMS-070
// the break: in `plan`, drop the `searches.extend(full_query(..))` line
#[test]
fn dms_070_a_document_is_found_by_a_word_that_is_only_in_its_text() {
    let (_fake, backend, _) = server(vec![indexed(1, "Letter", "about the roof")]);
    assert_eq!(ids(&backend, "roof"), [1]);
}

// spec: DMS-070
// the break: in `full_query`, make the last line `parts.join(" ")` without the `*`
#[test]
fn dms_070_the_last_plain_word_gets_a_star() {
    let (fake, backend, _) = server(Vec::new());
    ids(&backend, "roof rechn");
    ids(&backend, "rechn");
    assert_eq!(full_searches(&fake), ["roof rechn*", "rechn*"]);
}

// spec: DMS-070
// the break: in `full_query`, drop the `if is_syntax(typed)` block
#[test]
fn dms_070_a_text_with_query_syntax_is_sent_as_typed() {
    let (fake, backend, _) = server(Vec::new());
    let typed = ["re*nung", "tag:paid", "\"tax office\"", "roof AND offer", "roof NOT offer", "(roof OR offer)", "created:[2024 TO 2025]", "notes.user:anna", "-type:invoice"];
    for query in typed {
        ids(&backend, query);
    }
    assert_eq!(full_searches(&fake), typed);
}

// spec: DMS-070
// the break: in `full_query`, split at blanks only (`typed.split_whitespace()` in the place of the `split` closure)
#[test]
fn dms_070_punctuation_parts_words_and_letters_of_every_script_stay() {
    let (fake, backend, _) = server(Vec::new());
    // (the last name is decomposed: u and a combining diaeresis)
    for query in ["M\u{fc}ller-Strom 12/2023", "re: a.b, c_d and", "\u{8acb}\u{6c42}\u{66f8} \u{41f}\u{440}\u{438}", "Mu\u{308}ller"] {
        ids(&backend, query);
    }
    assert_eq!(full_searches(&fake), ["M\u{fc}ller Strom 12 2023*", "re a b c d and*", "\u{8acb}\u{6c42}\u{66f8} \u{41f}\u{440}\u{438}*", "Mu\u{308}ller*"]);
}

// spec: DMS-070
// the break: in `full_query`, make the syntax branch `return Some(typed.to_string())`
#[test]
fn dms_070_half_typed_syntax_is_not_sent() {
    let (fake, backend, _) = server(Vec::new());
    for query in ["**", "\"tax off", "tag:", "roof correspondent:", "-type:", "--"] {
        ids(&backend, query);
    }
    assert_eq!(full_searches(&fake), Vec::<String>::new());
}

// spec: DMS-070
// the break: in `run`, take out the arm for `Error::Status { code: 400, .. }`
#[test]
fn dms_070_a_query_the_server_cannot_read_shows_the_title_hits_and_no_error() {
    let (_fake, backend, switches) = server(vec![doc(1, "created:[2024 plan")]);
    switches.bad_query.store(true, Ordering::SeqCst);
    let found = backend("created:[2024", 1).unwrap();
    assert_eq!((found.items.iter().map(|r| r.id).collect::<Vec<_>>(), found.more), (vec![1], false));
}

// spec: DMS-070, DMS-068
// the break: in `run`, let the arm for 400 match every error of the full search (`Err(_) if matches!(..)`)
#[test]
fn dms_070_another_failure_of_the_full_search_fails_the_page() {
    let (_fake, backend, switches) = server(vec![doc(1, "roof")]);
    switches.query_down.store(true, Ordering::SeqCst);
    assert_eq!(backend("roof", 1), Err("server problem".to_string()));
}

// spec: DMS-070
// the break: in `Search::ask`, ask `client.search_full(query, 1)` in the place of `page`
#[test]
fn dms_070_the_pages_reach_every_hit_of_the_full_search_and_no_document_twice() {
    let mut docs: Vec<Doc> = (1..=5).map(|n| indexed(n, "roof", "roof")).collect();
    docs.extend((6..=50).map(|n| indexed(n, "Letter", "roof")));
    let (_fake, backend, _) = server(docs);
    let (found, pages) = all_pages(&backend, "roof", 6);
    assert_eq!((found, pages), ((1..=50).collect(), 3));
}
