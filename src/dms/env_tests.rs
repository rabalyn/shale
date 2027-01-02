//! Tests against a real Paperless-ngx 3.x with its fictional seed (`tests/paperless-env/`, DMS-006 to DMS-009, DEV-005, DEV-011).
//! They are ignored unless asked for, because they need the containers:
//!
//! ```text
//! tests/paperless-env/paperless-env.sh up
//! cargo test -- --ignored dms::env_tests --test-threads=1
//! ```
//!
//! This file holds the smoke test of the stack (phase 1, #966): the API answers version 10 and the seed is there, and the tests of the
//! client (phase 2, #967): token, version check, search, names, download, the duplicate check and an upload with its task poll. The credentials are the test values of the stack (`compose.yaml`); the tests never read
//! or write Shale's settings or keyring (DEV-047) and never talk to another server than `127.0.0.1`.

use super::client::{Client, Error, Names};
use super::seam::{BlobHandle, DocumentSource, UploadMeta, Uploaded};
use crate::http_curl;
use crate::secret::Secret;
use serde_json::Value;
use std::sync::atomic::AtomicBool;

const PORT: u16 = 18100;
const HELP: &str = "Start the environment first: tests/paperless-env/paperless-env.sh up";

fn server() -> String {
    format!("http://127.0.0.1:{PORT}")
}

/// One GET of the API as the admin of the stack with the given `Accept` header; the answer's status and JSON (null when it is none).
fn get_accepting(path: &str, accept: &str) -> (u16, Value) {
    let acct = http_curl::Account { url: server(), username: "admin".into(), password: Secret::new("shale-test-pw") };
    let r = http_curl::request_bytes("GET", &format!("{}{path}", server()), &[&format!("Accept: {accept}")], "", &acct, 5_000_000).unwrap_or_else(|e| panic!("Paperless does not answer: {e}. {HELP}"));
    (r.status, serde_json::from_slice(&r.body).unwrap_or(Value::Null))
}

/// One GET of the API with `Accept: application/json; version=10`.
fn api_get(path: &str) -> (u16, Value) {
    get_accepting(path, "application/json; version=10")
}

fn count(path: &str) -> u64 {
    let (status, json) = api_get(path);
    assert_eq!(status, 200, "{path}: {json}");
    json["count"].as_u64().unwrap_or_else(|| panic!("{path} has no count: {json}"))
}

// spec: DMS-006, DMS-007
#[test]
#[ignore = "needs tests/paperless-env/paperless-env.sh up"]
fn dms_006_the_stack_answers_api_version_10_and_holds_the_seed() {
    // the machine-wide lock of the podman stacks (DEV-034)
    crate::env_lock::hold();
    // the server speaks API version 10 and refuses one it does not know (the 406 of DMS-013)
    let (status, json) = api_get("/api/documents/?page_size=1");
    assert_eq!(status, 200, "{json}");
    assert_eq!(get_accepting("/api/documents/?page_size=1", "application/json; version=99").0, 406);
    // the seed of DMS-007: counts, a title with accents and the duplicate pair
    assert_eq!(count("/api/documents/?page_size=1"), 14, "documents");
    assert_eq!(count("/api/correspondents/?page_size=1"), 4, "correspondents");
    assert_eq!(count("/api/document_types/?page_size=1"), 5, "document types");
    assert_eq!(count("/api/tags/?page_size=1"), 5, "tags");
    let (_, found) = api_get("/api/documents/?title__icontains=Caf%C3%A9&fields=id,title");
    assert_eq!(found["results"][0]["title"], "Café Zürich – Quittung");
    // document 14 is document 1 again: the server lists it as its duplicate (on the document itself, not in the list)
    let (_, last) = api_get("/api/documents/?archive_serial_number=14&fields=id");
    let id = last["results"][0]["id"].as_u64().expect("document 14");
    let (_, detail) = api_get(&format!("/api/documents/{id}/"));
    let duplicates = detail["duplicate_documents"].as_array().expect("a list of duplicates");
    assert_eq!(duplicates.len(), 1, "{detail}");
    assert_eq!(duplicates[0]["title"], "Rechnung Müller & Söhne März 2024");
}

/// A token of the admin (`POST /api/token/`, basic authentication as the seed does). Fetched once
/// per test process and shared: Paperless rate-limits that endpoint (429), so a token for every test fails.
fn token() -> String {
    static TOKEN: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    TOKEN
        .get_or_init(|| {
            let acct = http_curl::Account { url: server(), username: "admin".into(), password: Secret::new("shale-test-pw") };
            let r = http_curl::request_bytes("POST", &format!("{}/api/token/", server()), &["Content-Type: application/json", "Accept: application/json; version=10"], r#"{"username":"admin","password":"shale-test-pw"}"#, &acct, 100_000)
                .unwrap_or_else(|e| panic!("Paperless does not answer: {e}. {HELP}"));
            assert_eq!(r.status, 200, "the token of the admin: {}", String::from_utf8_lossy(&r.body));
            let token: Value = serde_json::from_slice(&r.body).unwrap();
            token["token"].as_str().expect("a token").to_string()
        })
        .clone()
}

/// A client that uses the token of the admin.
fn client(dir: &test_dir::TestDir) -> Client {
    Client::new(&server(), Secret::new(&token())).unwrap().with_temp(dir.path().join("spool"))
}

/// A one-page PDF with a line of text that is different on every run (so it is never a duplicate of an earlier run).
fn unique_pdf(text: &str) -> Vec<u8> {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let stream = format!("BT /F1 14 Tf 72 720 Td ({text} {nanos}) Tj ET");
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_string(),
    ];
    let mut out = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.push_str(&format!("{} 0 obj\n{o}\nendobj\n", i + 1));
    }
    let xref = out.len();
    out.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1));
    for off in offsets {
        out.push_str(&format!("{off:010} 00000 n \n"));
    }
    out.push_str(&format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1));
    out.into_bytes()
}

/// The hits of a search for a document the test just uploaded: Paperless puts a consumed document into its search index a little
/// later (a background task), so the search is repeated until it lists `id`, for at most the hang guard (#1074).
fn search_until_indexed(c: &Client, query: &str, id: u64) -> Vec<super::client::Hit> {
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    loop {
        let hits = c.search("", query, 1).unwrap().items;
        if hits.iter().any(|h| h.id == id) || std::time::Instant::now() > end {
            return hits;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}

/// Remove a document the test made (the stack stays as seeded).
fn delete_document(id: u64) {
    let acct = http_curl::Account { url: server(), username: "admin".into(), password: Secret::new("shale-test-pw") };
    let r = http_curl::request_bytes("DELETE", &format!("{}/api/documents/{id}/", server()), &["Accept: application/json; version=10"], "", &acct, 100_000).unwrap();
    assert!(matches!(r.status, 200 | 204), "delete {id}: {}", r.status);
}

// spec: DMS-010, DMS-013, DMS-014, DMS-028
#[test]
#[ignore = "needs tests/paperless-env/paperless-env.sh up"]
fn dms_013_the_client_checks_the_version_searches_titles_and_lists_names_on_the_real_server() {
    crate::env_lock::hold();
    let dir = test_dir::TestDir::new("dms-env-search");
    let c = client(&dir);
    assert_eq!(c.check_version().unwrap(), 14, "the seed has 14 documents");
    // Test connection (DMS-028): the version, how many documents the token may read, and who the user is (`/api/ui_settings/`)
    let found = c.check().unwrap();
    assert_eq!((found.user.as_str(), found.documents), ("admin", 14), "{found:?}");
    let hits = c.search("", "Caf", 1).unwrap().items;
    let cafe = hits.iter().find(|h| h.title == "Café Zürich – Quittung").unwrap_or_else(|| panic!("{hits:?}"));
    assert_eq!(cafe.created, "2024-05-17");
    assert!(cafe.document_type.is_some(), "the document type id is there");
    // hostile titles come back as one plain line of text, nothing is rendered or dropped
    let script = c.search("", "script", 1).unwrap().items;
    assert!(script.iter().any(|h| h.title.contains("<script>")), "{script:?}");
    let types = c.names(Names::DocumentTypes).unwrap();
    assert_eq!(types.len(), 5);
    assert!(types.values().any(|n| n == "Rechnung"));
    assert!(c.names(Names::Correspondents).unwrap().values().any(|n| n == "Müller & Söhne GmbH"));
    assert_eq!(c.names(Names::Tags).unwrap().len(), 5);
    // a wrong token is refused in words
    let bad = Client::new(&server(), Secret::new("not-a-token")).unwrap();
    assert_eq!(bad.check_version(), Err(Error::Unauthorized));
}

// spec: DMS-016, DMS-017, DMS-020
#[test]
#[ignore = "needs tests/paperless-env/paperless-env.sh up"]
fn dms_016_the_client_downloads_a_pdf_and_finds_its_checksum_and_the_duplicate_pair_on_the_real_server() {
    crate::env_lock::hold();
    let dir = test_dir::TestDir::new("dms-env-download");
    let c = client(&dir);
    let hit = c.search("", "Müller & Söhne März", 1).unwrap().items.into_iter().find(|h| h.title.starts_with("Rechnung Müller & Söhne")).expect("document 1");
    // with the Accept header of version 10, the archived file (with OCR off, the original) is a PDF
    let blob = c.download(hit.id, &hit.title, 10 << 20).unwrap();
    assert_eq!(blob.name, "Rechnung Müller & Söhne März 2024.pdf");
    assert!(std::fs::read(&blob.path).unwrap().starts_with(b"%PDF-"));
    // its checksum is found, and the server holds the same file twice (documents 1 and 14)
    let found = c.find_by_checksum(&blob.sha256).unwrap().expect("the server has this file");
    assert!(found.1.starts_with("Rechnung Müller"), "{found:?}");
    blob.discard();
    assert_eq!(c.find_by_checksum(&"0".repeat(64)).unwrap(), None);
    // a document that is not there
    assert_eq!(c.download(999_999, "x", 1 << 20).map(|b| b.len), Err(Error::NotFound));
}

// spec: DMS-019, DMS-020, DMS-021
#[test]
#[ignore = "needs tests/paperless-env/paperless-env.sh up"]
fn dms_019_an_upload_is_consumed_found_as_a_duplicate_and_can_be_forced_on_the_real_server() {
    crate::env_lock::hold();
    let dir = test_dir::TestDir::new("dms-env-upload");
    let c = client(&dir);
    let file = dir.path().join("env scan.pdf");
    std::fs::write(&file, unique_pdf("Shale env upload")).unwrap();
    let handle = BlobHandle { path: file };
    let cancel = AtomicBool::new(false);
    let mut made = Vec::new();
    // the correspondent and a tag by their ids
    let correspondent = *c.names(Names::Correspondents).unwrap().iter().find(|(_, n)| n.starts_with("Finanzamt")).unwrap().0;
    let tag = *c.names(Names::Tags).unwrap().iter().find(|(_, n)| *n == "finanzen").unwrap().0;
    let meta = UploadMeta { title: Some("Shale env upload".into()), created: Some("2026-12-02".into()), correspondent: Some(correspondent), tags: vec![tag], ..UploadMeta::default() };
    let first = match c.upload(&handle, &meta, &cancel).unwrap() {
        Uploaded::Done { id } => id,
        other => panic!("{other:?}"),
    };
    made.push(first);
    let hits = search_until_indexed(&c, "Shale env upload", first);
    let new = hits.iter().find(|h| h.id == first).unwrap_or_else(|| panic!("{hits:?}"));
    assert_eq!((new.created.as_str(), new.correspondent, new.tags.clone()), ("2026-12-02", Some(correspondent), vec![tag]));
    // the same file again: found before anything is sent
    let again = c.upload(&handle, &UploadMeta::default(), &cancel).unwrap();
    assert_eq!(again, Uploaded::Duplicate { id: first, title: "Shale env upload".into() });
    // and after the person says so, the server takes it as a second document (measured on 3.5.1)
    let forced = c.upload(&handle, &UploadMeta { allow_duplicate: true, title: Some("Shale env upload zwei".into()), ..UploadMeta::default() }, &cancel);
    if let Ok(Uploaded::Done { id }) = &forced {
        made.push(*id);
    }
    for id in made {
        delete_document(id);
    }
    assert!(matches!(forced, Ok(Uploaded::Done { .. })), "{forced:?}");
    assert!(std::fs::read_dir(dir.path().join("spool")).map(|d| d.count()).unwrap_or(0) == 0, "no copy is left in the spool");
}

// spec: DMS-049, DMS-052, DMS-055
#[test]
#[ignore = "needs tests/paperless-env/paperless-env.sh up"]
fn dms_049_the_upload_job_sends_the_title_and_the_owner_and_the_users_are_listed_on_the_real_server() {
    crate::env_lock::hold();
    let dir = test_dir::TestDir::new("dms-env-job");
    let c = client(&dir);
    let users = c.names(Names::Users).unwrap();
    let admin = *users.iter().find(|(_, n)| *n == "admin").unwrap_or_else(|| panic!("{users:?}")).0;
    let file = dir.path().join("env job.pdf");
    std::fs::write(&file, unique_pdf("Shale env job")).unwrap();
    let meta = UploadMeta { title: Some("Shale env job".into()), owner: Some(admin), ..UploadMeta::default() };
    let busy = crate::busy::Busy::default();
    let job = super::upload_ui::start(&busy, &server(), Secret::new(&token()), dir.path().to_path_buf(), file, meta, || {}).expect("the task starts");
    let (uploaded, sha256) = job.recv_timeout(test_dir::HANG_GUARD).expect("an answer in time").expect("no panic").expect("the upload works");
    let Uploaded::Done { id } = uploaded else { panic!("{uploaded:?}") };
    let (status, detail) = api_get(&format!("/api/documents/{id}/?fields=title,owner"));
    delete_document(id);
    assert_eq!(status, 200, "{detail}");
    assert_eq!((detail["title"].as_str(), detail["owner"].as_u64()), (Some("Shale env job"), Some(admin)), "{detail}");
    assert_eq!(sha256.len(), 64);
}

// spec: DMS-034, DMS-036
#[test]
#[ignore = "needs tests/paperless-env/paperless-env.sh up"]
fn dms_034_the_completion_backend_lists_a_seeded_document_with_its_names_and_names_a_refused_token() {
    crate::env_lock::hold();
    let token = token();
    let backend = super::completion::server_backend(server(), move || Some(Secret::new(&token)));
    let rows = backend("Caf", 1).unwrap().items;
    let cafe = rows.iter().find(|r| r.title == "Café Zürich – Quittung").unwrap_or_else(|| panic!("{rows:?}"));
    assert!(cafe.detail.starts_with("2024-05-17"), "{}", cafe.detail);
    assert!(rows.len() <= super::client::PAGE);
    let refused = super::completion::server_backend(server(), || Some(Secret::new("not-a-token")));
    assert_eq!(refused("Caf", 1), Err("token refused".to_string()));
}

// spec: DMS-059
#[test]
#[ignore = "needs tests/paperless-env/paperless-env.sh up"]
fn dms_059_the_preview_of_a_seeded_document_names_its_correspondent_and_type_on_the_real_server() {
    crate::env_lock::hold();
    let dir = test_dir::TestDir::new("dms-env-preview");
    let c = client(&dir);
    let hit = c.search("", "Müller & Söhne März", 1).unwrap().items.into_iter().find(|h| h.title.starts_with("Rechnung Müller & Söhne")).expect("document 1");
    let names = super::links::NameLists::default();
    // one read of the document with the fields of the search, then the names of its ids
    let p = super::links::preview_of(&c, &names, hit.id).unwrap();
    assert_eq!(p.title, "Rechnung Müller & Söhne März 2024");
    assert_eq!(p.correspondent, "Müller & Söhne GmbH");
    assert!(!p.document_type.is_empty(), "{p:?}");
    assert!(p.created.starts_with("2024-03") && p.created.len() == 10, "{p:?}");
    assert!(p.detail().starts_with(&p.created), "{p:?}");
    // a document that is not there: no preview, no panic
    assert_eq!(super::links::preview_of(&c, &names, 999_999), Err(Error::NotFound));
}

/// Documents a test uploaded; removed again when the test ends, also when it fails (the stack stays as seeded).
#[derive(Default)]
struct Uploads(Vec<u64>);

impl Drop for Uploads {
    fn drop(&mut self) {
        for id in &self.0 {
            delete_document(*id);
        }
    }
}

/// How many documents of the test below are uploaded: more than one page.
const MANY: usize = 23;

// spec: DMS-065
#[test]
#[ignore = "needs tests/paperless-env/paperless-env.sh up"]
fn dms_065_the_completion_backend_reaches_every_hit_page_by_page_on_the_real_server() {
    crate::env_lock::hold();
    let dir = test_dir::TestDir::new("dms-env-pages");
    let mut made = Uploads::default();
    let cancel = AtomicBool::new(false);
    // (the server limits how often a token is given out: ask for it once, before the threads)
    let token = token();
    // more documents with one word in the title than a page holds
    let outcomes: Vec<_> = std::thread::scope(|s| {
        let jobs: Vec<_> = (0..MANY)
            .map(|n| {
                let (dir, cancel) = (&dir, &cancel);
                s.spawn(move || {
                    let file = dir.path().join(format!("page {n}.pdf"));
                    std::fs::write(&file, unique_pdf(&format!("Shale paging {n}"))).unwrap();
                    let meta = UploadMeta { title: Some(format!("Shalepaging {n}")), ..UploadMeta::default() };
                    client(dir).upload(&BlobHandle { path: file }, &meta, cancel)
                })
            })
            .collect();
        jobs.into_iter().map(|j| j.join().unwrap()).collect()
    });
    made.0.extend(outcomes.iter().filter_map(|o| if let Ok(Uploaded::Done { id }) = o { Some(*id) } else { None }));
    assert_eq!(made.0.len(), MANY, "{outcomes:?}");
    let backend = super::completion::server_backend(server(), move || Some(Secret::new(&token)));
    // the search index follows a little later (#1074): tried until the hang guard is over
    let mut pages = Vec::new();
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while std::time::Instant::now() < end {
        pages.clear();
        let mut number = 1;
        loop {
            let page = backend("Shalepaging", number).unwrap();
            let more = page.more;
            pages.push(page.items);
            if !more || number > 5 {
                break;
            }
            number += 1;
        }
        if pages.concat().iter().map(|r| r.id).collect::<std::collections::HashSet<_>>().len() == MANY {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    assert_eq!(pages.len(), 2, "{pages:?}");
    let mut ids: Vec<u64> = pages.concat().iter().map(|r| r.id).collect();
    ids.sort_unstable();
    // (the title search and the full search may bring a document with different pages; the list drops the second)
    ids.dedup();
    let mut expected = made.0.clone();
    expected.sort_unstable();
    assert_eq!(ids, expected, "every document once");
    // a page past the end is the end, on the real server too
    assert_eq!(backend("Shalepaging", 3).unwrap(), super::client::Page { items: vec![], more: false });
}

// spec: DMS-067, DMS-068
#[test]
#[ignore = "needs tests/paperless-env/paperless-env.sh up"]
fn dms_068_several_words_find_seeded_documents_by_title_and_names_on_the_real_server() {
    crate::env_lock::hold();
    let token = token();
    let backend = super::completion::server_backend(server(), move || Some(Secret::new(&token)));
    // (the title and name hits come first; the full search of DMS-070 may add others below)
    let titles = |query: &str| backend(query, 1).unwrap().items.into_iter().map(|r| r.title).take(1).collect::<Vec<_>>();
    let invoice = "Rechnung M\u{fc}ller & S\u{f6}hne M\u{e4}rz 2024";
    // words of the title in any order; quoted ones as they stand
    assert_eq!(titles("2024 sohne"), [invoice]);
    assert_eq!(titles("\"s\u{f6}hne m\u{e4}rz\""), [invoice]);
    assert!(titles("\"m\u{e4}rz s\u{f6}hne\"").is_empty());
    // a correspondent (of several words), a tag, and words that are all names
    assert_eq!(titles("\"finanzamt mitte\" 2023"), ["Steuerbescheid 2023"]);
    assert_eq!(titles("mietvertrag wichtig"), ["Mietvertrag Wohnung 3. OG"]);
    assert_eq!(titles("wichtig bescheid"), ["Steuerbescheid 2023"]);
}

// spec: DMS-070
#[test]
#[ignore = "needs tests/paperless-env/paperless-env.sh up"]
fn dms_070_the_full_search_finds_seeded_documents_by_wildcard_and_text_on_the_real_server() {
    crate::env_lock::hold();
    let token = token();
    let backend = super::completion::server_backend(server(), move || Some(Secret::new(&token)));
    let holds = |query: &str, title: &str| {
        let rows = backend(query, 1).unwrap().items;
        assert!(rows.iter().any(|r| r.title == title), "{query}: {rows:?}");
    };
    let invoice = "Rechnung M\u{fc}ller & S\u{f6}hne M\u{e4}rz 2024";
    holds("rechn*", invoice);
    holds("rechn", invoice);
    // words that are only in the text of a seeded document
    holds("Erstattung", "Steuerbescheid 2023");
    holds("endsal", "Kontoauszug Dezember 2023");
    // half-typed syntax is no error
    for query in ["tag:", "\"rechn", "created:[2024"] {
        assert!(backend(query, 1).is_ok(), "{query}");
    }
}
