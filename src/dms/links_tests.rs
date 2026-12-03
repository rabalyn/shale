//! The tests of the Paperless links in notes (DMS-057 to DMS-059, DMS-061): what recognises a link, the preview that one read
//! makes, how the views ask for it, and the menu. The window's side (the menu's items, the download) is in
//! `app/dms_links_tests.rs`, the rewrite in `rewrite_tests.rs`.

use super::*;
use crate::dms::client_tests::client_for;
use crate::dms::fake_server::{FakePaperless, Request, Response};
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};

fn settings(url: &str, aliases: &[&str]) -> PaperlessVault {
    PaperlessVault { url: url.into(), aliases: aliases.iter().map(|a| a.to_string()).collect(), ..PaperlessVault::default() }
}

fn recogniser() -> Recogniser {
    Recogniser::of(&settings("https://paperless.example", &["https://paperless.lan", "http://10.0.0.5:8000/p"])).unwrap()
}

fn preview(title: &str) -> Preview {
    Preview { title: title.into(), created: "2026-03-01".into(), correspondent: String::new(), document_type: String::new(), tags: Vec::new() }
}

// spec: DMS-057, DMS-030, DMS-061
#[test]
fn dms_057_a_link_is_recognised_by_the_base_and_the_aliases_and_by_nothing_else() {
    let rec = recogniser();
    let doc = |u: &str| rec.recognise(u).map(|d| (d.id, d.alias));
    assert_eq!(doc("https://paperless.example/documents/12/details"), Some((12, false)));
    assert_eq!(doc("https://paperless.example/documents/12"), Some((12, false)), "also without /details");
    assert_eq!(doc("https://paperless.example/documents/12/"), Some((12, false)));
    assert_eq!(doc("https://paperless.example/documents/12/details?page=2#top"), Some((12, false)), "a query or a fragment may follow");
    assert_eq!(doc("HTTPS://Paperless.Example/documents/12/details"), Some((12, false)), "scheme and host are not case sensitive");
    assert_eq!(doc("https://paperless.lan/documents/3/details"), Some((3, true)), "an alias");
    assert_eq!(doc("http://10.0.0.5:8000/p/documents/4/details"), Some((4, true)), "an alias with a port and a path");
    assert_eq!(doc("http://10.0.0.5:8000/P/documents/4/details"), None, "the path is case sensitive");
    // DMS-061: an address that only looks like the server's is none of ours
    for other in [
        "https://other.example/documents/12/details",
        "https://paperless.example.evil.test/documents/12/details",
        "https://paperless.example@evil.test/documents/12/details",
        "https://paperless.example:8443/documents/12/details",
        "http://paperless.example/documents/12/details",
        "https://paperless.example/documents/abc/details",
        "https://paperless.example/documents/0/details",
        "https://paperless.example/documents/99999999999/details",
        "https://paperless.example/documents/12/preview",
        "https://paperless.example/documents/12/details/more",
        "https://paperless.example/documents/",
        "https://paperless.example/api/documents/12/",
        "mailto:a@b.example",
        "",
    ] {
        assert_eq!(rec.recognise(other), None, "{other}");
    }
    // no server, no recognition (DMS-030)
    assert_eq!(Recogniser::of(&PaperlessVault::default()), None);
    // a plain Markdown link and a bare address, found by the finder of every web link: there is no custom scheme
    let text = "[Rechnung](https://paperless.example/documents/12/details) and [x](https://example.org/a) and https://paperless.lan/documents/3\n";
    let found: Vec<_> = crate::lists::find_web_links(text).into_iter().map(|w| (w.label, rec.recognise(&w.url).map(|d| d.id))).collect();
    assert_eq!(found, [("Rechnung".to_string(), Some(12)), ("x".to_string(), None), ("https://paperless.lan/documents/3".to_string(), Some(3))]);
}

// spec: DMS-059
#[test]
fn dms_059_a_preview_is_one_read_of_the_document_with_the_search_fields_and_the_names_of_its_ids() {
    let fake = FakePaperless::start(|r| match r.path() {
        "/api/documents/7/" => Response::json(200, &json!({"id": 7, "title": "Rechnung März", "created": "2026-03-01T00:00:00+01:00", "correspondent": 2, "document_type": 3, "tags": [4, 9]})),
        "/api/documents/8/" => Response::json(200, &json!({"id": 8, "title": "Mahnung", "created": "2026-04-02", "correspondent": 2, "document_type": null, "tags": []})),
        "/api/correspondents/" => Response::json(200, &json!({"count": 1, "results": [{"id": 2, "name": "Müller & Söhne"}]})),
        "/api/document_types/" => Response::json(200, &json!({"count": 1, "results": [{"id": 3, "name": "Rechnung"}]})),
        "/api/tags/" => Response::json(200, &json!({"count": 2, "results": [{"id": 4, "name": "finanzen"}, {"id": 5, "name": "privat"}]})),
        _ => Response::json(404, &json!({"detail": "Not found."})),
    });
    let dir = test_dir::TestDir::new("dms-059-read");
    let (c, _) = client_for(&fake, &dir);
    let names = NameLists::default();
    let p = preview_of(&c, &names, 7).unwrap();
    assert_eq!(
        p,
        Preview { title: "Rechnung März".into(), created: "2026-03-01".into(), correspondent: "Müller & Söhne".into(), document_type: "Rechnung".into(), tags: vec!["finanzen".into()] },
        "a tag the server does not list is left out"
    );
    assert_eq!(p.detail(), "2026-03-01 · Müller & Söhne · Rechnung");
    let on = |path: &str| fake.requests().into_iter().filter(|r| r.path() == path).collect::<Vec<Request>>();
    let document = on("/api/documents/7/");
    assert_eq!(document.len(), 1, "one read of the document");
    assert_eq!(document[0].query(), "fields=id,title,created,correspondent,document_type,tags", "the fields of the search and nothing else");
    assert!(fake.requests().iter().all(|r| r.method == "GET"), "reads only");
    assert!(fake.requests().iter().all(|r| ["/api/documents/7/", "/api/correspondents/", "/api/document_types/", "/api/tags/"].contains(&r.path())), "nothing else is asked: {:?}", fake.requests());
    // the names are kept: the next document with the same correspondent asks for no list again
    let q = preview_of(&c, &names, 8).unwrap();
    assert_eq!((q.title.as_str(), q.correspondent.as_str(), q.document_type.as_str(), q.tags.is_empty()), ("Mahnung", "Müller & Söhne", "", true));
    assert_eq!(on("/api/correspondents/").len(), 1, "the list of correspondents was read once");
    // a document the server does not have
    assert_eq!(preview_of(&c, &names, 99), Err(Error::NotFound));
}

// spec: DMS-059
#[test]
fn dms_059_a_preview_is_asked_for_once_read_on_a_task_kept_and_a_failed_read_is_tried_again_after_a_minute() {
    let busy = Busy::default();
    let ctx = egui::Context::default();
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let mut previews = Previews::default();
    previews.set_fetcher(
        "https://p.example",
        Arc::new(move |id| {
            counted.fetch_add(1, Ordering::SeqCst);
            if id == 1 {
                Ok(preview("Brief"))
            } else {
                Err(Error::Network("unreachable".into()))
            }
        }),
    );
    let shared = previews.shared.clone();
    let settled = |previews: &mut Previews, id: u64| {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            previews.pump(&busy, &ctx);
            if shared.peek(id).is_some_and(|p| p != Peek::Loading) {
                break;
            }
            assert!(Instant::now() < deadline, "the read of {id} never ended");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let now = Instant::now();
    assert_eq!(shared.want(1, now), Peek::Loading);
    assert_eq!(shared.want(1, now), Peek::Loading, "asked for once, not on every frame of the hover");
    settled(&mut previews, 1);
    assert_eq!(shared.want(1, Instant::now()), Peek::Ready(preview("Brief")), "kept for the session");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    // an unreachable server: a failed entry (the hover shows the link's own text), not asked again at once
    assert_eq!(shared.want(2, now), Peek::Loading);
    settled(&mut previews, 2);
    assert_eq!(shared.want(2, Instant::now()), Peek::Failed);
    assert_eq!(calls.load(Ordering::SeqCst), 2, "no second try at once");
    assert!(shared.take_queue().is_empty());
    assert_eq!(shared.want(2, Instant::now() + RETRY_AFTER + Duration::from_secs(1)), Peek::Loading, "a minute later it is tried again");
    assert_eq!(shared.take_queue(), [2]);
    assert!(!previews.busy(), "nothing runs once the reads have ended");
    // another server forgets what the first one said
    previews.follow(&settings("https://other.example", &[]));
    assert_eq!(shared.peek(1), None);
    // no server: an ask ends as a failed one and nothing is read
    previews.follow(&PaperlessVault::default());
    assert_eq!(shared.want(5, Instant::now()), Peek::Loading);
    previews.pump(&busy, &ctx);
    assert_eq!(shared.peek(5), Some(Peek::Failed));
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

// spec: DMS-057, DMS-059, DMS-061
#[test]
fn dms_061_the_views_ask_the_context_and_an_address_that_is_not_the_servers_is_never_asked_for() {
    let fake = FakePaperless::start(|_| Response::json(404, &json!({})));
    let ctx = egui::Context::default();
    let shared = Shared::default();
    // before the window has said anything: nothing is recognised and a preview is a failed one
    assert_eq!(recognise_in(&ctx, "https://paperless.example/documents/1/details"), None);
    let rec = recogniser();
    let doc = rec.recognise("https://paperless.example/documents/1/details").unwrap();
    assert_eq!(peek_in(&ctx, &doc), Peek::Failed);
    publish(&ctx, Some(rec), &shared);
    assert_eq!(recognise_in(&ctx, "https://paperless.example/documents/1/details").map(|d| d.id), Some(1));
    for foreign in [fake.address() + "/documents/1/details", "https://example.org/documents/1/details".to_string(), "https://paperless.example.evil.test/documents/1/details".to_string()] {
        // what a view does with the address under the pointer
        if let Some(d) = recognise_in(&ctx, &foreign) {
            peek_in(&ctx, &d);
        }
    }
    assert!(shared.take_queue().is_empty(), "nothing was asked for");
    assert!(fake.requests().is_empty(), "and no request went anywhere");
    assert_eq!(peek_in(&ctx, &doc), Peek::Loading, "a recognised link asks for its read");
    assert_eq!(shared.take_queue(), [1]);
    publish(&ctx, None, &shared);
    assert_eq!(recognise_in(&ctx, "https://paperless.example/documents/1/details"), None, "a vault without a server recognises nothing");
}

// spec: DMS-058
#[test]
fn dms_058_the_menu_stays_open_until_an_item_is_chosen_or_escape_closes_it() {
    let ctx = egui::Context::default();
    let url = "https://paperless.example/documents/7/details";
    assert!(!menu_is_open(&ctx));
    open_menu(&ctx, Pos2::new(40.0, 40.0), Path::new("A.md"), url);
    assert!(menu_is_open(&ctx));
    let frame = |events: Vec<egui::Event>| {
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0))), events, ..Default::default() };
        let mut picked = None;
        let mut out = ctx.run_ui(raw, |ui| picked = show_menu(ui.ctx()));
        out.textures_delta.clear();
        picked
    };
    assert!(frame(vec![]).is_none(), "nothing chosen");
    assert!(menu_is_open(&ctx), "so it stays");
    assert!(frame(vec![egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }]).is_none());
    assert!(!menu_is_open(&ctx), "Escape closes it");
}
