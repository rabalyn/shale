//! The tests of the `[[d ` completion (DMS-031 to DMS-037, DMS-005): the debounce, the stale answers and the cache with times
//! given to `poll`, and the real backend against the pretend server. The list in the editor is `editor/paperless_ui_tests.rs`.

use super::*;
use crate::dms::client::Error;
use crate::dms::fake_server::{FakePaperless, Request, Response, TOKEN};
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};

fn row(id: u64, title: &str) -> Row {
    Row { id, title: title.into(), detail: String::new() }
}

/// A backend that counts its calls and answers one row named after the query.
fn counting() -> (Backend, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let c = calls.clone();
    let backend: Backend = Arc::new(move |q| {
        c.fetch_add(1, Ordering::SeqCst);
        Ok(vec![row(1, &format!("hit for {q}"))])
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
    let end = Instant::now() + Duration::from_secs(60);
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
    let backend: Backend = Arc::new(move |q| {
        t.lock().unwrap().push(std::thread::current().id());
        if q == "old" {
            // the first query answers only when the test lets it
            gate.lock().unwrap().recv().unwrap();
        }
        Ok(vec![row(if q == "old" { 1 } else { 2 }, q)])
    });
    let mut c = configured(backend);
    let t0 = Instant::now();
    c.poll(Some("old"), t0, &ctx);
    c.poll(Some("old"), t0 + ms(250), &ctx);
    assert!(c.busy(), "the first search is on its way and blocks its worker, not this thread");
    // the person types on: the new query is searched while the old one is still out
    c.poll(Some("new"), t0 + ms(300), &ctx);
    c.poll(Some("new"), t0 + ms(550), &ctx);
    let end = Instant::now() + Duration::from_secs(60);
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
    let backend: Backend = Arc::new(|_| panic!("the backend broke"));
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
        c.remember(format!("query {n}"), vec![], t0);
    }
    assert_eq!(c.cache_len(), CACHE_QUERIES);
    assert!(c.cached("query 0", t0).is_none() && c.cached("query 39", t0).is_some());
    // an error is not cached: the next try asks again
    let fails = Arc::new(AtomicUsize::new(0));
    let f = fails.clone();
    let mut c = configured(Arc::new(move |_| {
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
fn dms_034_the_list_has_at_most_eight_documents_with_date_correspondent_and_type() {
    let fake = ten_documents();
    let backend = server_backend(fake.address(), || Some(Secret::new(TOKEN)));
    let rows = backend("rech").unwrap();
    assert_eq!(rows.len(), MAX_LIST);
    assert_eq!(rows[0], Row { id: 1, title: "Rechnung [1] März".into(), detail: "2026-03-05 · ACME GmbH · Rechnung".into() });
    assert_eq!(rows[1].detail, "2026-03-05 · Rechnung");
    assert_eq!(rows[2].detail, "2026-03-05");
    assert_eq!(rows[0].label(), "Rechnung [1] März · 2026-03-05 · ACME GmbH · Rechnung", "what a screen reader reads");
    let seen = fake.requests();
    assert!(seen[0].target.contains("title_search=rech") && seen[0].target.contains("page_size=8"), "{}", seen[0].target);
    assert_eq!(seen[0].header("authorization"), Some(&*format!("Token {TOKEN}")));
    // a second search within the minute reads no names again
    backend("rechn").unwrap();
    assert_eq!(fake.requests().iter().filter(|r| r.path() != "/api/documents/").count(), 2, "one read of the correspondents, one of the types");
}

// spec: DMS-036
#[test]
fn dms_036_an_error_is_one_muted_line_in_short_words_and_never_the_servers_text() {
    for (status, words) in [(401, "token refused"), (403, "token may not search"), (406, "not supported (needs Paperless-ngx 3.x)"), (418, "failed")] {
        let fake = FakePaperless::start(move |_| Response::json(status, &json!({"detail": "<b>SECRET server words</b>"})));
        let backend = server_backend(fake.address(), || Some(Secret::new(TOKEN)));
        let e = backend("abc").unwrap_err();
        assert_eq!(e, words, "status {status}");
        assert!(!e.contains("SECRET") && !e.contains(&fake.address()));
    }
    // a server that is not there
    let port = crate::http_curl::tests::closed_port();
    let dead = server_backend(format!("http://127.0.0.1:{}", port.port), || Some(Secret::new(TOKEN)));
    assert_eq!(dead("abc"), Err("unreachable".to_string()));
    assert_eq!(short_words(&Error::Server(503)), "server problem", "(a 5xx is tried again with a back-off first, DMS-022)");
    // no token in the keyring
    let none = server_backend("http://127.0.0.1:9".into(), || None);
    assert_eq!(none("abc").unwrap_err(), "no token yet (Settings → Add-ons → Paperless)");
    assert_eq!(short_words(&Error::Network("the certificate is not trusted".into())), "certificate not trusted");
    // and the line carries the header
    let ctx = egui::Context::default();
    let mut c = configured(Arc::new(|_| Err("token refused".into())));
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
