//! The tests of the `[[d ` completion (DMS-031 to DMS-037, DMS-005): the debounce, the stale answers and the cache with times
//! given to `poll`, and the real backend against the pretend server. The list in the editor is `editor/paperless_ui_tests.rs`.

use super::*;
use crate::dms::client::{Error, Page};
use crate::dms::fake_server::{FakePaperless, Request, Response, TOKEN};
use crate::link_pages::Rest;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};

fn row(id: u64, title: &str) -> Row {
    Row { id, title: title.into(), detail: String::new() }
}

/// A page with nothing after it.
fn last(items: Vec<Row>) -> Page<Row> {
    Page { items, more: false }
}

/// A backend that counts its calls and answers one row named after the query.
fn counting() -> (Backend, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let c = calls.clone();
    let backend: Backend = Arc::new(move |q, _| {
        c.fetch_add(1, Ordering::SeqCst);
        Ok(last(vec![row(1, &format!("hit for {q}"))]))
    });
    (backend, calls)
}

fn configured(backend: Backend) -> Completion {
    let mut c = Completion::default();
    c.set_server("https://paperless.example", "d", backend);
    c
}

/// Poll with the clock at `at` until no search is on its way (the worker answers), within a generous bound (DEV-058).
fn settle(c: &mut Completion, typed: Option<&str>, at: Instant, ctx: &egui::Context) {
    let end = Instant::now() + test_dir::HANG_GUARD;
    loop {
        c.poll(typed, at, ctx);
        if !c.busy() && c.phase() != Phase::Searching {
            return;
        }
        assert!(Instant::now() < end, "the worker did not answer");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

// spec: DMS-031
#[test]
fn dms_031_only_the_prefix_and_a_blank_open_a_paperless_query() {
    assert_eq!(typed_after_prefix("d rechnung", "d"), Some("rechnung"));
    assert_eq!(typed_after_prefix("d ", "d"), Some(""));
    assert_eq!(typed_after_prefix("D Rechnung", "d"), Some("Rechnung"), "the prefix is not case sensitive");
    assert_eq!(typed_after_prefix("doc steuer", "doc"), Some("steuer"));
    for plain in ["d", "dx rechnung", "drechnung", "rechnung", "", " d rechnung", "p max", "!d x"] {
        assert_eq!(typed_after_prefix(plain, "d"), None, "{plain:?} is the plain [[ completion");
    }
    assert_eq!(typed_after_prefix("d x", ""), None);
    // the completion decides by the server too: without one even `[[d ` is plain
    let mut c = Completion::default();
    assert_eq!(c.context("d x"), None);
    c.set_server("https://paperless.example", "doc", counting().0);
    assert_eq!(c.context("doc x"), Some("x"));
    assert_eq!(c.context("d x"), None, "another prefix");
}

// spec: DMS-005
// spec: DMS-031
#[test]
fn dms_005_no_request_is_made_without_a_server_or_outside_the_prefix() {
    let ctx = egui::Context::default();
    let t0 = Instant::now();
    // no server: typing after `[[d ` for as long as you like asks nothing
    let mut none = Completion::default();
    for k in 0..40 {
        none.poll(Some("rechnung"), t0 + ms(k * 100), &ctx);
    }
    assert_eq!(none.phase(), Phase::Idle);
    assert!(!none.busy() && none.rows.is_empty());
    // a server, but the plain `[[` completion: nothing typed for Paperless
    let (backend, calls) = counting();
    let mut c = configured(backend);
    for k in 0..40 {
        c.poll(None, t0 + ms(k * 100), &ctx);
    }
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    // removing the server removes the completion at once (DMS-030)
    c.poll(Some("rechnung"), t0, &ctx);
    c.configure(&PaperlessVault::default());
    assert_eq!(c.context("d rechnung"), None);
    c.poll(Some("rechnung"), t0 + ms(900), &ctx);
    std::thread::sleep(ms(30));
    assert_eq!(calls.load(Ordering::SeqCst), 0, "the wait was over, but the server is gone");
}

// spec: DMS-005
// spec: DMS-031
#[test]
fn dms_031_the_real_backend_sends_nothing_to_a_server_until_asked() {
    let fake = FakePaperless::start(|_| Response::json(200, &json!({"count": 0, "results": []})));
    let mut c = Completion::default();
    let s = PaperlessVault { url: fake.address(), ..Default::default() };
    c.configure(&s);
    let ctx = egui::Context::default();
    let t0 = Instant::now();
    c.poll(None, t0, &ctx);
    c.poll(Some("x"), t0 + ms(900), &ctx);
    assert!(fake.requests().is_empty(), "configuring and typing one letter asks nothing: {:?}", fake.requests());
}

// spec: DMS-032
#[test]
fn dms_032_the_search_starts_250_ms_after_the_last_key_and_only_for_two_characters() {
    let ctx = egui::Context::default();
    let (backend, calls) = counting();
    let mut c = configured(backend);
    let t0 = Instant::now();
    // one character is never searched, however long it waits
    c.poll(Some("r"), t0, &ctx);
    c.poll(Some("r"), t0 + Duration::from_secs(10), &ctx);
    assert_eq!((c.phase(), calls.load(Ordering::SeqCst)), (Phase::Idle, 0));
    // two characters: wait, and each further key starts the wait again
    c.poll(Some("re"), t0 + ms(100), &ctx);
    assert_eq!(c.phase(), Phase::Waiting);
    c.poll(Some("re"), t0 + ms(349), &ctx);
    assert_eq!(c.phase(), Phase::Waiting, "249 ms after the key");
    c.poll(Some("rec"), t0 + ms(350), &ctx);
    c.poll(Some("rec"), t0 + ms(599), &ctx);
    assert_eq!((c.phase(), calls.load(Ordering::SeqCst)), (Phase::Waiting, 0), "the key at 350 ms restarted the wait");
    settle(&mut c, Some("rec"), t0 + ms(600), &ctx);
    assert_eq!(calls.load(Ordering::SeqCst), 1, "one search, 250 ms after the last key");
    assert_eq!(c.rows, [row(1, "hit for rec")]);
    // blanks around the words are no characters
    let mut c = configured(counting().0);
    c.poll(Some(" r "), t0, &ctx);
    assert_eq!(c.phase(), Phase::Idle);
}

// spec: DMS-033
#[test]
fn dms_033_the_search_runs_on_a_worker_and_a_stale_answer_is_dropped() {
    let ctx = egui::Context::default();
    let (release, gate) = std::sync::mpsc::channel::<()>();
    let gate = Mutex::new(gate);
    let threads: Arc<Mutex<Vec<std::thread::ThreadId>>> = Arc::default();
    let t = threads.clone();
    let backend: Backend = Arc::new(move |q, _| {
        t.lock().unwrap().push(std::thread::current().id());
        if q == "old" {
            // the first query answers only when the test lets it
            gate.lock().unwrap().recv().unwrap();
        }
        Ok(last(vec![row(if q == "old" { 1 } else { 2 }, q)]))
    });
    let mut c = configured(backend);
    let t0 = Instant::now();
    c.poll(Some("old"), t0, &ctx);
    c.poll(Some("old"), t0 + ms(250), &ctx);
    assert!(c.busy(), "the first search is on its way and blocks its worker, not this thread");
    // the person types on: the new query is searched while the old one is still out
    c.poll(Some("new"), t0 + ms(300), &ctx);
    c.poll(Some("new"), t0 + ms(550), &ctx);
    let end = Instant::now() + test_dir::HANG_GUARD;
    while c.rows.is_empty() {
        c.poll(Some("new"), t0 + ms(550), &ctx);
        assert!(Instant::now() < end, "the new answer did not come");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(c.rows, [row(2, "new")]);
    release.send(()).unwrap();
    settle(&mut c, Some("new"), t0 + ms(600), &ctx);
    assert_eq!(c.rows, [row(2, "new")], "the late answer to `old` does not replace the rows of `new`");
    assert!(threads.lock().unwrap().iter().all(|id| *id != std::thread::current().id()), "the server is never asked on the frame thread");
    // the late answer is not lost: it is in the cache for the way back
    assert_eq!(c.cache_len(), 2);
}

// spec: DMS-033
#[test]
fn dms_033_a_panicking_search_ends_as_an_error_line() {
    let ctx = egui::Context::default();
    let backend: Backend = Arc::new(|_, _| panic!("the backend broke"));
    let mut c = configured(backend);
    let t0 = Instant::now();
    c.poll(Some("ab"), t0, &ctx);
    settle(&mut c, Some("ab"), t0 + ms(300), &ctx);
    assert_eq!(c.status_line().as_deref(), Some("Paperless: failed"));
}

// spec: DMS-035
#[test]
fn dms_035_the_cache_answers_the_way_back_for_a_minute_and_holds_32_queries() {
    let ctx = egui::Context::default();
    let (backend, calls) = counting();
    let mut c = configured(backend);
    let t0 = Instant::now();
    c.poll(Some("abc"), t0, &ctx);
    settle(&mut c, Some("abc"), t0 + ms(300), &ctx);
    c.poll(Some("abcd"), t0 + ms(400), &ctx);
    settle(&mut c, Some("abcd"), t0 + ms(700), &ctx);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    // one letter back: the rows are there at once and no search starts
    c.poll(Some("abc"), t0 + ms(800), &ctx);
    assert_eq!((c.phase(), c.rows.clone()), (Phase::Done, vec![row(1, "hit for abc")]));
    c.poll(Some("abc"), t0 + ms(2000), &ctx);
    std::thread::sleep(ms(30));
    assert_eq!(calls.load(Ordering::SeqCst), 2, "no second ask");
    // after a minute the answer is old: ask again
    c.poll(None, t0 + Duration::from_secs(61), &ctx);
    c.poll(Some("abc"), t0 + Duration::from_secs(62), &ctx);
    assert_eq!(c.phase(), Phase::Waiting);
    settle(&mut c, Some("abc"), t0 + Duration::from_secs(63), &ctx);
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    // at most 32 queries; the oldest go
    let mut c = configured(counting().0);
    for n in 0..40 {
        c.remember(format!("query {n}"), last(vec![]), t0);
    }
    assert_eq!(c.cache_len(), CACHE_QUERIES);
    assert!(c.cached("query 0", t0).is_none() && c.cached("query 39", t0).is_some());
    // an error is not cached: the next try asks again
    let fails = Arc::new(AtomicUsize::new(0));
    let f = fails.clone();
    let mut c = configured(Arc::new(move |_, _| {
        f.fetch_add(1, Ordering::SeqCst);
        Err("unreachable".into())
    }));
    c.poll(Some("ab"), t0, &ctx);
    settle(&mut c, Some("ab"), t0 + ms(300), &ctx);
    assert_eq!(c.cache_len(), 0);
}

/// A server with ten documents for any search, and the names of one correspondent and one type.
fn ten_documents() -> FakePaperless {
    FakePaperless::start(|r: &Request| match r.path() {
        "/api/documents/" => {
            let results: Vec<_> = (1..=10).map(|i| json!({"id": i, "title": format!("Rechnung [{i}]\nMärz"), "created": "2026-03-05T00:00:00+01:00", "correspondent": if i == 1 { json!(2) } else { json!(null) }, "document_type": if i <= 2 { json!(3) } else { json!(null) }, "tags": []})).collect();
            Response::json(200, &json!({"count": 10, "results": results}))
        }
        "/api/correspondents/" => Response::json(200, &json!({"count": 1, "results": [{"id": 2, "name": "ACME GmbH"}]})),
        "/api/document_types/" => Response::json(200, &json!({"count": 1, "results": [{"id": 3, "name": "Rechnung"}]})),
        _ => Response::json(404, &json!({})),
    })
}

// spec: DMS-034
#[test]
fn dms_034_the_rows_hold_date_correspondent_and_type() {
    let fake = ten_documents();
    let backend = server_backend(fake.address(), || Some(Secret::new(TOKEN)));
    let page = backend("rech", 1).unwrap();
    assert!(!page.more, "the server names no next page");
    let rows = page.items;
    assert_eq!(rows.len(), 10);
    assert_eq!(rows[0], Row { id: 1, title: "Rechnung [1] März".into(), detail: "2026-03-05 · ACME GmbH · Rechnung".into() });
    assert_eq!(rows[1].detail, "2026-03-05 · Rechnung");
    assert_eq!(rows[2].detail, "2026-03-05");
    assert_eq!(rows[0].label(), "Rechnung [1] März · 2026-03-05 · ACME GmbH · Rechnung", "what a screen reader reads");
    let seen = fake.requests();
    assert!(seen[0].target.contains("title_search=rech") && seen[0].target.contains("page_size=20"), "{}", seen[0].target);
    assert_eq!(seen[0].header("authorization"), Some(&*format!("Token {TOKEN}")));
    // a second search within the minute reads no names again
    backend("rechn", 1).unwrap();
    assert_eq!(fake.requests().iter().filter(|r| r.path() != "/api/documents/").count(), 2, "one read of the correspondents, one of the types");
}

// spec: DMS-036
#[test]
fn dms_036_an_error_is_one_muted_line_in_short_words_and_never_the_servers_text() {
    for (status, words) in [(401, "token refused"), (403, "token may not search"), (406, "not supported (needs Paperless-ngx 3.x)"), (418, "failed")] {
        let fake = FakePaperless::start(move |_| Response::json(status, &json!({"detail": "<b>SECRET server words</b>"})));
        let backend = server_backend(fake.address(), || Some(Secret::new(TOKEN)));
        let e = backend("abc", 1).unwrap_err();
        assert_eq!(e, words, "status {status}");
        assert!(!e.contains("SECRET") && !e.contains(&fake.address()));
    }
    // a server that is not there
    let port = crate::http_curl::tests::closed_port();
    let dead = server_backend(format!("http://127.0.0.1:{}", port.port), || Some(Secret::new(TOKEN)));
    assert_eq!(dead("abc", 1), Err("unreachable".to_string()));
    assert_eq!(short_words(&Error::Server(503)), "server problem", "(a 5xx is tried again with a back-off first, DMS-022)");
    // no token in the keyring
    let none = server_backend("http://127.0.0.1:9".into(), || None);
    assert_eq!(none("abc", 1).unwrap_err(), "no token yet (Settings → Add-ons → Paperless)");
    assert_eq!(short_words(&Error::Network("the certificate is not trusted".into())), "certificate not trusted");
    // and the line carries the header
    let ctx = egui::Context::default();
    let mut c = configured(Arc::new(|_, _| Err("token refused".into())));
    let t0 = Instant::now();
    c.poll(Some("ab"), t0, &ctx);
    assert_eq!(c.status_line().as_deref(), Some("Paperless: searching…"));
    settle(&mut c, Some("ab"), t0 + ms(300), &ctx);
    assert_eq!(c.status_line().as_deref(), Some("Paperless: token refused"));
    assert!(c.rows.is_empty());
    // the person types on: the line is gone with the next query
    c.poll(Some("abc"), t0 + ms(400), &ctx);
    assert_eq!(c.status_line().as_deref(), Some("Paperless: searching…"));
}

// spec: DMS-037
#[test]
fn dms_037_a_pick_is_a_plain_link_to_the_details_page_and_the_label_holds_no_brackets() {
    let base = "https://paperless.example";
    assert_eq!(pick_text(&row(42, "Rechnung März 2026"), base), "[Rechnung März 2026](https://paperless.example/documents/42/details)");
    assert_eq!(pick_text(&row(7, "Plan [v2]\n[draft]"), base), "[Plan v2 draft](https://paperless.example/documents/7/details)");
    assert_eq!(pick_text(&row(8, "[]"), base), "[Document 8](https://paperless.example/documents/8/details)", "an empty label is replaced");
    let mut c = Completion::default();
    c.set_server("https://paperless.example/", "d", counting().0);
    assert_eq!(c.base(), base, "the base has no trailing slash");
}

/// A library of documents behind a backend that pages it 20 at a time. `asked` holds the (query, page) of every request and
/// `broken` makes the next request for a page after the first one fail.
#[derive(Clone)]
struct Library {
    ids: Arc<Mutex<Vec<u64>>>,
    asked: Arc<Mutex<Vec<(String, u32)>>>,
    broken: Arc<std::sync::atomic::AtomicBool>,
}

impl Library {
    fn new(documents: u64) -> Library {
        Library { ids: Arc::new(Mutex::new((1..=documents).collect())), asked: Arc::default(), broken: Arc::default() }
    }

    fn page(&self, query: &str, page: u32) -> Result<Page<Row>, String> {
        self.asked.lock().unwrap().push((query.into(), page));
        if page > 1 && self.broken.swap(false, Ordering::SeqCst) {
            return Err("unreachable".into());
        }
        let ids = self.ids.lock().unwrap();
        let from = (page as usize - 1) * 20;
        let items = ids.iter().skip(from).take(20).map(|&i| row(i, &format!("{query} {i}"))).collect();
        Ok(Page { items, more: ids.len() > from + 20 })
    }

    fn backend(&self) -> Backend {
        let library = self.clone();
        Arc::new(move |q, page| library.page(q, page))
    }

    fn pages(&self) -> Vec<u32> {
        self.asked.lock().unwrap().iter().map(|a| a.1).collect()
    }
}

/// The list with the first page of `query`.
fn searched(library: &Library, query: &str, ctx: &egui::Context) -> (Completion, Instant) {
    let mut c = configured(library.backend());
    let t0 = Instant::now();
    c.poll(Some(query), t0, ctx);
    settle(&mut c, Some(query), t0 + ms(300), ctx);
    (c, t0 + ms(300))
}

fn ids(c: &Completion) -> Vec<u64> {
    c.rows.iter().map(|r| r.id).collect()
}

/// Down to the last row that is here.
fn to_the_end(c: &mut Completion, ctx: &egui::Context) {
    for _ in c.sel..c.rows.len().saturating_sub(1) {
        c.step(true, ctx);
    }
}

// spec: DMS-065, EXT-464
#[test]
fn dms_065_the_next_page_is_asked_once_near_the_end_and_goes_below_until_all_are_listed() {
    let ctx = egui::Context::default();
    let library = Library::new(45);
    let (mut c, at) = searched(&library, "doc", &ctx);
    assert_eq!((c.rows.len(), c.rest()), (20, Rest::More));
    // far from the end nothing is asked
    for _ in 0..14 {
        c.step(true, &ctx);
    }
    assert_eq!((c.sel, c.rest()), (14, Rest::More));
    // near the end: one request, however often the person presses on, and the selection waits at the last row
    for _ in 0..30 {
        c.step(true, &ctx);
    }
    assert_eq!((c.sel, c.rest()), (19, Rest::Loading));
    settle(&mut c, Some("doc"), at, &ctx);
    assert_eq!(library.pages(), [1, 2], "one request for the further page");
    assert_eq!((c.sel, c.rows.len(), c.rest()), (19, 40, Rest::More));
    assert_eq!(ids(&c), (1..=40).collect::<Vec<_>>(), "the rows stayed where they were");
    to_the_end(&mut c, &ctx);
    settle(&mut c, Some("doc"), at, &ctx);
    assert_eq!((c.rows.len(), c.rest(), library.pages()), (45, Rest::All, vec![1, 2, 3]));
    // at the end of everything the arrows go around, and nothing more is asked
    to_the_end(&mut c, &ctx);
    c.step(true, &ctx);
    assert_eq!(c.sel, 0);
    c.step(false, &ctx);
    assert_eq!((c.sel, library.pages().len()), (44, 3));
}

// spec: DMS-065
#[test]
fn dms_065_a_later_page_that_fails_keeps_the_rows_and_is_asked_again_when_the_person_moves() {
    let ctx = egui::Context::default();
    let library = Library::new(30);
    let (mut c, at) = searched(&library, "doc", &ctx);
    library.broken.store(true, Ordering::SeqCst);
    to_the_end(&mut c, &ctx);
    settle(&mut c, Some("doc"), at, &ctx);
    assert_eq!((c.rows.len(), c.rest(), c.status_line()), (20, Rest::Failed, None), "the rows stay, the last line says it");
    assert_eq!(library.pages(), [1, 2], "not asked again by itself");
    c.step(true, &ctx);
    settle(&mut c, Some("doc"), at, &ctx);
    assert_eq!((c.rows.len(), c.rest(), library.pages()), (30, Rest::All, vec![1, 2, 2]));
}

// spec: DMS-065, DMS-033
#[test]
fn dms_065_a_late_page_of_an_older_search_is_dropped_and_does_not_hold_the_new_one_back() {
    let ctx = egui::Context::default();
    let library = Library::new(30);
    // the further page of each search waits until the test lets it go
    let (release_old, old_gate) = std::sync::mpsc::channel::<()>();
    let (release_new, new_gate) = std::sync::mpsc::channel::<()>();
    let gates = (Mutex::new(old_gate), Mutex::new(new_gate));
    let held = Arc::new(AtomicUsize::new(0));
    let (inner, entered) = (library.clone(), held.clone());
    let mut c = configured(Arc::new(move |q, page| {
        if page == 2 {
            entered.fetch_add(1, Ordering::SeqCst);
            let gate = if q == "old" { &gates.0 } else { &gates.1 };
            gate.lock().unwrap().recv().unwrap();
        }
        inner.page(q, page)
    }));
    let t0 = Instant::now();
    let wait = |c: &mut Completion, done: &dyn Fn(&Completion) -> bool| {
        let end = Instant::now() + test_dir::HANG_GUARD;
        while !done(c) {
            c.poll(Some("new"), t0 + ms(700), &ctx);
            assert!(Instant::now() < end, "the answer did not come");
            std::thread::sleep(ms(2));
        }
    };
    c.poll(Some("old"), t0, &ctx);
    settle(&mut c, Some("old"), t0 + ms(300), &ctx);
    to_the_end(&mut c, &ctx);
    assert_eq!(c.rest(), Rest::Loading);
    // the person types on while the page of `old` is still out
    c.poll(Some("new"), t0 + ms(400), &ctx);
    c.poll(Some("new"), t0 + ms(700), &ctx);
    wait(&mut c, &|c| c.rows.len() == 20);
    to_the_end(&mut c, &ctx);
    wait(&mut c, &|_| held.load(Ordering::SeqCst) == 2);
    // the old page comes while the new one is still out: it changes nothing
    release_old.send(()).unwrap();
    wait(&mut c, &|c| c.inflight == 1);
    assert_eq!((c.rows.len(), c.rest()), (20, Rest::Loading));
    release_new.send(()).unwrap();
    wait(&mut c, &|c| c.rows.len() == 30);
    assert_eq!(c.rest(), Rest::All);
    assert!(c.rows.iter().all(|r| r.title.starts_with("new ")), "no row of the old search: {:?}", c.rows);
}

// spec: DMS-065
#[test]
fn dms_065_a_library_that_changes_between_pages_lists_no_document_twice() {
    let ctx = egui::Context::default();
    let library = Library::new(30);
    let (mut c, at) = searched(&library, "doc", &ctx);
    // two documents arrive in front: the next page starts with two that are listed already
    library.ids.lock().unwrap().splice(0..0, [101, 102]);
    to_the_end(&mut c, &ctx);
    settle(&mut c, Some("doc"), at, &ctx);
    assert_eq!(ids(&c), (1..=30).collect::<Vec<_>>(), "no document twice, the listed rows did not move");
    assert_eq!(c.rest(), Rest::All);
    // the library shrinks below the next page: the list has no more
    let library = Library::new(30);
    let (mut c, at) = searched(&library, "doc", &ctx);
    library.ids.lock().unwrap().truncate(5);
    to_the_end(&mut c, &ctx);
    settle(&mut c, Some("doc"), at, &ctx);
    assert_eq!((c.rows.len(), c.rest()), (20, Rest::All));
}

// spec: DMS-065, DMS-035
#[test]
fn dms_065_the_cache_holds_the_first_page_and_closing_the_list_stops_the_paging() {
    let ctx = egui::Context::default();
    let library = Library::new(30);
    let (mut c, at) = searched(&library, "doc", &ctx);
    to_the_end(&mut c, &ctx);
    settle(&mut c, Some("doc"), at, &ctx);
    assert_eq!(c.rows.len(), 30);
    // closed and opened again: the first page from the cache, and the further pages anew
    c.poll(None, at, &ctx);
    assert_eq!((c.rows.len(), c.rest()), (0, Rest::Unknown));
    c.poll(Some("doc"), at, &ctx);
    assert_eq!((c.rows.len(), c.rest(), c.sel), (20, Rest::More, 0));
    assert_eq!(library.pages(), [1, 2]);
}

// spec: DMS-067
#[test]
fn dms_067_a_page_without_a_hit_and_more_to_look_at_says_so_and_can_be_asked_further() {
    let backend: Backend = Arc::new(|_, page| Ok(Page { items: if page == 1 { Vec::new() } else { vec![row(7, "floor 1")] }, more: page == 1 }));
    let ctx = egui::Context::default();
    let mut c = configured(backend);
    let at = Instant::now();
    c.poll(Some("floor"), at, &ctx);
    settle(&mut c, Some("floor"), at + DEBOUNCE, &ctx);
    assert_eq!((c.status_line().as_deref(), c.rest()), (Some("Paperless: none found yet"), Rest::More));
    c.more(&ctx);
    settle(&mut c, Some("floor"), at + DEBOUNCE, &ctx);
    assert_eq!((c.status_line(), c.rows.len(), c.rest()), (None, 1, Rest::All));
}

// spec: DMS-070
// the break: in `run`, take out the arm for `Error::Status { code: 400, .. }`
#[test]
fn dms_070_a_refused_query_is_no_error_line_in_the_list() {
    let fake = FakePaperless::start(|r: &Request| match (r.path(), r.query().starts_with("query=")) {
        ("/api/documents/", true) => Response::json(400, &json!({"detail": "Invalid query"})),
        _ => Response::json(200, &json!({"results": []})),
    });
    let mut c = configured(server_backend(fake.address(), || Some(Secret::new(TOKEN))));
    let ctx = egui::Context::default();
    let t0 = Instant::now();
    c.poll(Some("tag:[x"), t0, &ctx);
    settle(&mut c, Some("tag:[x"), t0 + ms(300), &ctx);
    assert_eq!((c.status_line().as_deref(), c.rest()), (Some("Paperless: no document found"), Rest::Unknown));
    assert!(fake.requests().iter().any(|r| r.query().starts_with("query=")), "the full search was asked");
}
