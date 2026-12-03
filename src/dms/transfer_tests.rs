//! The tests of download, upload, task polling and the seam (DMS-002, DMS-016 to DMS-021), against the pretend server.

use super::client::*;
use super::client_tests::client_for;
use super::fake_server::{FakePaperless, Request, Response};
use super::seam::{BlobHandle, DocumentSource, UploadMeta, Uploaded};
use super::transfer::*;
use serde_json::json;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

const PDF: &[u8] = b"%PDF-1.7\n1 0 obj<<>>endobj\n";

fn no_cancel() -> AtomicBool {
    AtomicBool::new(false)
}

fn spool_files(dir: &test_dir::TestDir) -> Vec<String> {
    std::fs::read_dir(dir.path().join("spool")).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default()
}

// spec: DMS-002
#[test]
fn dms_002_the_client_is_a_document_source_search_export_and_upload_through_the_seam() {
    let fake = FakePaperless::start(|r: &Request| match (r.method.as_str(), r.path()) {
        ("GET", "/api/documents/") if r.query().contains("title_search") => Response::json(200, &json!({"results": [{"id": 3, "title": "Vertrag"}]})),
        ("GET", "/api/documents/") => Response::json(200, &json!({"results": []})),
        ("GET", "/api/documents/3/download/") => Response::bytes(200, PDF.to_vec()),
        ("POST", "/api/documents/post_document/") => Response::json(200, &json!("11111111-2222-3333-4444-555555555555")),
        _ => Response::json(200, &json!([{"status": "SUCCESS", "related_document_ids": [42]}])),
    });
    let dir = test_dir::TestDir::new("dms-002");
    let (client, _) = client_for(&fake, &dir);
    let source: &dyn DocumentSource = &client;
    let hits = source.remote_search("vertrag", 5).unwrap();
    assert_eq!(hits[0].id, 3);
    let blob = source.export_blob(3, "Vertrag").unwrap();
    assert_eq!(std::fs::read(&blob.path).unwrap(), PDF);
    blob.discard();
    let handle = BlobHandle { path: dir.path().join("scan.pdf") };
    std::fs::write(&handle.path, b"%PDF-1.4 scan").unwrap();
    assert_eq!(source.upload(&handle, &UploadMeta::default(), &no_cancel()).unwrap(), Uploaded::Done { id: 42 });
}

// spec: DMS-016
#[test]
fn dms_016_a_download_is_the_archived_pdf_into_a_private_temporary_file_and_never_the_original() {
    let fake = FakePaperless::start(|_| Response::bytes(200, PDF.to_vec()));
    let dir = test_dir::TestDir::new("dms-016");
    let (c, _) = client_for(&fake, &dir);
    let blob = c.download(12, "Mietvertrag 2026", MAX_FILE_BYTES).unwrap();
    assert_eq!(fake.requests()[0].target, "/api/documents/12/download/", "the archived file: no `original` parameter");
    assert_eq!(blob.len, PDF.len() as u64);
    assert_eq!(blob.sha256, crate::pdf::tex::archive::sha256_hex(PDF));
    assert!(blob.path.starts_with(dir.path().join("spool")), "in the private folder");
    assert_eq!(std::fs::read(&blob.path).unwrap(), PDF);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&blob.path).unwrap().permissions().mode() & 0o077, 0, "only the owner may read it");
    }
    let path = blob.path.clone();
    blob.discard();
    assert!(!path.exists());
    // a body over the cap is an error and nothing stays behind
    let fake = FakePaperless::start(|_| Response::bytes(200, vec![b'%'; 5000]));
    let (c, _) = client_for(&fake, &dir);
    assert!(matches!(c.download(1, "t", 1000), Err(Error::Network(_))));
    assert!(spool_files(&dir).is_empty(), "no file is left: {:?}", spool_files(&dir));
}

// spec: DMS-017
#[test]
fn dms_017_the_type_of_a_download_comes_from_its_bytes_and_not_from_the_servers_content_type() {
    let dir = test_dir::TestDir::new("dms-017");
    for (body, named) in [(&b"<html>login</html>"[..], "text"), (b"PK\x03\x04docx", "Office"), (b"\x89PNG\r\n", "picture"), (&[1u8, 2, 3][..], "unknown")] {
        let b = body.to_vec();
        let fake = FakePaperless::start(move |_| Response::bytes(200, b.clone()));
        let (c, _) = client_for(&fake, &dir);
        match c.download(1, "t", MAX_FILE_BYTES) {
            Err(Error::Parse(m)) => assert!(m.contains(named), "{m}"),
            other => panic!("a file that is no PDF is refused: {other:?}"),
        }
    }
    assert!(spool_files(&dir).is_empty(), "nothing was written");
}

// spec: DMS-018
#[test]
fn dms_018_the_file_name_is_built_from_the_title_and_never_from_content_disposition() {
    assert_eq!(vault_name("Mietvertrag 2026"), "Mietvertrag 2026.pdf");
    assert_eq!(vault_name("../../etc/passwd\n\u{202e}x"), vault_name(&crate::remote_text::plain_name("../../etc/passwd\n\u{202e}x")));
    let n = vault_name("../../etc/passwd:*?\"<>|");
    assert!(n.ends_with(".pdf") && !n.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']), "{n}");
    assert_eq!(vault_name(""), "document.pdf");
    assert_eq!(vault_name("   \n "), "document.pdf");
    assert!(vault_name(&"ä".repeat(300)).len() <= 80, "cut to 80 bytes with its extension");
    // the server's header names `../../evil.sh`: the name and the temp file name ignore it
    let fake = FakePaperless::start(|_| Response::bytes(200, PDF.to_vec()));
    let dir = test_dir::TestDir::new("dms-018");
    let (c, _) = client_for(&fake, &dir);
    let blob = c.download(5, "Rechnung", MAX_FILE_BYTES).unwrap();
    assert_eq!(blob.name, "Rechnung.pdf");
    let temp = blob.path.file_name().unwrap().to_string_lossy().into_owned();
    assert!(temp.starts_with("download-") && temp.ends_with(".pdf") && !temp.contains("evil"), "{temp}");
    blob.discard();
}

/// A server for uploads: `exists` answers the checksum lookup, tasks end as `tasks` says in turn.
fn upload_server(exists: bool, tasks: Vec<serde_json::Value>) -> FakePaperless {
    let mut i = 0;
    FakePaperless::start(move |r: &Request| match (r.method.as_str(), r.path()) {
        ("GET", "/api/documents/") if exists => Response::json(200, &json!({"results": [{"id": 9, "title": "Already there"}]})),
        ("GET", "/api/documents/") => Response::json(200, &json!({"results": []})),
        ("POST", "/api/documents/post_document/") => Response::json(200, &json!("0a1b2c3d-0000-4000-8000-123456789abc")),
        ("GET", "/api/tasks/") => {
            let t = tasks[i.min(tasks.len() - 1)].clone();
            i += 1;
            Response::json(200, &json!([t]))
        }
        _ => Response::json(404, &json!({})),
    })
}

fn scan(dir: &test_dir::TestDir, name: &str) -> BlobHandle {
    let path = dir.path().join(name);
    std::fs::write(&path, b"%PDF-1.4 a scanned letter").unwrap();
    BlobHandle { path }
}

// spec: DMS-019
#[test]
fn dms_019_an_upload_posts_a_multipart_form_from_a_private_copy_with_the_metadata_and_removes_the_copy() {
    let fake = upload_server(false, vec![json!({"status": "SUCCESS", "related_document_ids": [77]})]);
    let dir = test_dir::TestDir::new("dms-019");
    let (c, _) = client_for(&fake, &dir);
    let meta = UploadMeta { title: Some("Brief\nan Amt".into()), created: Some("2026-12-01".into()), correspondent: Some(2), document_type: Some(3), tags: vec![5, 6], ..UploadMeta::default() };
    assert_eq!(c.upload_file(&scan(&dir, "my letter; final.pdf"), &meta, &no_cancel()).unwrap(), Uploaded::Done { id: 77 });
    let post = fake.requests().into_iter().find(|r| r.method == "POST").unwrap();
    assert!(post.header("content-type").unwrap().starts_with("multipart/form-data"));
    assert_eq!(post.header("accept"), Some("application/json; version=10"));
    let body = String::from_utf8_lossy(&post.body).into_owned();
    for want in ["name=\"document\"", "filename=\"upload-", "%PDF-1.4 a scanned letter", "name=\"title\"\r\n\r\nBrief an Amt", "name=\"created\"\r\n\r\n2026-12-01", "name=\"correspondent\"\r\n\r\n2", "name=\"document_type\"\r\n\r\n3"] {
        assert!(body.contains(want), "{want} in {body}");
    }
    assert_eq!(body.matches("name=\"tags\"").count(), 2, "one field per tag");
    assert!(!body.contains("my letter"), "the person's file name never leaves");
    assert!(spool_files(&dir).is_empty(), "the copy is removed: {:?}", spool_files(&dir));
    // a bad date and a file that cannot be read
    let meta = UploadMeta { created: Some("yesterday".into()), ..UploadMeta::default() };
    c.upload_file(&scan(&dir, "b.pdf"), &meta, &no_cancel()).unwrap();
    let last = fake.requests().into_iter().rfind(|r| r.method == "POST").unwrap();
    assert!(!String::from_utf8_lossy(&last.body).contains("name=\"created\""), "a date that is no date is not sent");
    assert!(matches!(c.upload_file(&BlobHandle { path: dir.path().join("missing.pdf") }, &UploadMeta::default(), &no_cancel()), Err(Error::Refused(_))));
}

// spec: DMS-020
#[test]
fn dms_020_the_checksum_is_asked_first_and_a_duplicate_sends_nothing_unless_the_person_said_so() {
    let fake = upload_server(true, vec![json!({"status": "SUCCESS", "related_document_ids": [78]})]);
    let dir = test_dir::TestDir::new("dms-020");
    let (c, _) = client_for(&fake, &dir);
    let file = scan(&dir, "a.pdf");
    let sha = crate::pdf::tex::archive::sha256_hex(b"%PDF-1.4 a scanned letter");
    assert_eq!(c.upload_file(&file, &UploadMeta::default(), &no_cancel()).unwrap(), Uploaded::Duplicate { id: 9, title: "Already there".into() });
    let seen = fake.requests();
    assert_eq!(seen.len(), 1, "only the lookup: {seen:?}");
    assert!(seen[0].target.contains(&format!("checksum__iexact={sha}")));
    let again = UploadMeta { allow_duplicate: true, ..UploadMeta::default() };
    assert_eq!(c.upload_file(&file, &again, &no_cancel()).unwrap(), Uploaded::Done { id: 78 });
    assert!(fake.requests().iter().any(|r| r.method == "POST"), "sent after the person said so");
}

// spec: DMS-021
#[test]
fn dms_021_the_task_poll_waits_longer_each_time_reads_the_new_id_and_names_a_failure() {
    let dir = test_dir::TestDir::new("dms-021");
    let pending = json!({"status": "PENDING"});
    let fake = upload_server(false, vec![pending.clone(), pending.clone(), json!({"status": "STARTED"}), pending.clone(), pending, json!({"status": "SUCCESS", "related_document_ids": [31, 32]})]);
    let (c, waits) = client_for(&fake, &dir);
    assert_eq!(c.poll_task("abc-1", &no_cancel()), Ok(31), "the first related document");
    let secs: Vec<u64> = waits.lock().unwrap().iter().map(|d| d.as_secs()).collect();
    assert_eq!(secs, [1, 2, 4, 8, 10]);
    // the older field name
    let fake = upload_server(false, vec![json!({"status": "success", "related_document": "55"})]);
    assert_eq!(client_for(&fake, &dir).0.poll_task("abc-1", &no_cancel()), Ok(55));
    // failure: the server's words as one plain line
    let fake = upload_server(false, vec![json!({"status": "failure", "result": "boom\nline \u{202e}two"})]);
    match client_for(&fake, &dir).0.poll_task("abc-1", &no_cancel()) {
        Err(Error::Refused(m)) => assert!(m.ends_with("boom line two"), "{m}"),
        other => panic!("{other:?}"),
    }
    // a task the server never finishes: 5 minutes of waiting, then words that say it may finish later
    let fake = upload_server(false, vec![json!([])]);
    let (c, waits) = client_for(&fake, &dir);
    match c.poll_task("abc-1", &no_cancel()) {
        Err(Error::Refused(m)) => assert!(m.contains("may finish later"), "{m}"),
        other => panic!("{other:?}"),
    }
    let total: u64 = waits.lock().unwrap().iter().map(|d| d.as_secs()).sum();
    assert!((300..=310).contains(&total), "{total}");
    // a finished task that names no document
    let fake = upload_server(false, vec![json!({"status": "SUCCESS", "related_document_ids": [0]})]);
    assert!(matches!(client_for(&fake, &dir).0.poll_task("abc-1", &no_cancel()), Err(Error::Parse(_))));
}

// spec: DMS-021, DMS-055
#[test]
fn dms_021_a_cancel_stops_the_poll_before_the_next_ask_and_says_the_server_may_still_finish() {
    let fake = upload_server(false, vec![json!({"status": "PENDING"})]);
    let dir = test_dir::TestDir::new("dms-021c");
    let (c, _) = client_for(&fake, &dir);
    let cancel = Arc::new(AtomicBool::new(false));
    let seen = Arc::new(Mutex::new(0));
    let (cc, s) = (cancel.clone(), seen.clone());
    let c = c.with_pause(move |_| {
        *s.lock().unwrap() += 1;
        cc.store(true, std::sync::atomic::Ordering::SeqCst);
    });
    match c.poll_task("abc-1", &cancel) {
        Err(Error::Refused(m)) => assert!(m.contains("cancelled") && m.contains("may still finish"), "{m}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(*seen.lock().unwrap(), 1);
    assert_eq!(fake.requests().len(), 1, "one ask, none after the cancel");
}

// spec: DMS-022
#[test]
fn dms_022_a_post_with_a_body_is_never_tried_again() {
    let n = Arc::new(Mutex::new(0));
    let counter = n.clone();
    let fake = FakePaperless::start(move |r: &Request| {
        if r.method == "POST" {
            *counter.lock().unwrap() += 1;
            Response::json(503, &json!({}))
        } else {
            Response::json(200, &json!({"results": []}))
        }
    });
    let dir = test_dir::TestDir::new("dms-022p");
    let (c, waits) = client_for(&fake, &dir);
    assert_eq!(c.upload_file(&scan(&dir, "a.pdf"), &UploadMeta::default(), &no_cancel()), Err(Error::Server(503)));
    assert_eq!(*n.lock().unwrap(), 1, "one POST");
    assert!(waits.lock().unwrap().is_empty(), "and no wait");
    assert!(spool_files(&dir).is_empty());
}

// spec: DMS-019
#[test]
fn dms_019_an_answer_that_is_no_task_id_is_refused_and_the_copy_is_removed() {
    let fake = FakePaperless::start(|r: &Request| if r.method == "POST" { Response::json(200, &json!("../../x")) } else { Response::json(200, &json!({"results": []})) });
    let dir = test_dir::TestDir::new("dms-019b");
    let (c, _) = client_for(&fake, &dir);
    assert!(matches!(c.upload_file(&scan(&dir, "a.pdf"), &UploadMeta::default(), &no_cancel()), Err(Error::Parse(_))));
    assert!(spool_files(&dir).is_empty());
}

// spec: DMS-049
#[test]
fn dms_049_the_owner_goes_as_a_form_field_only_when_it_was_chosen() {
    let fake = upload_server(false, vec![json!({"status": "SUCCESS", "related_document_ids": [80]})]);
    let dir = test_dir::TestDir::new("dms-049");
    let (c, _) = client_for(&fake, &dir);
    c.upload_file(&scan(&dir, "a.pdf"), &UploadMeta { owner: Some(4), ..UploadMeta::default() }, &no_cancel()).unwrap();
    c.upload_file(&scan(&dir, "b.pdf"), &UploadMeta::default(), &no_cancel()).unwrap();
    let posts: Vec<String> = fake.requests().into_iter().filter(|r| r.method == "POST").map(|r| String::from_utf8_lossy(&r.body).into_owned()).collect();
    assert!(posts[0].contains("name=\"owner\"\r\n\r\n4"), "{}", posts[0]);
    assert!(!posts[1].contains("name=\"owner\""), "the server's default is not sent");
}

// spec: DMS-055, DMS-056
#[test]
fn dms_055_a_cancel_before_the_file_is_sent_sends_nothing_and_leaves_no_copy() {
    let fake = upload_server(false, vec![json!({"status": "SUCCESS", "related_document_ids": [81]})]);
    let dir = test_dir::TestDir::new("dms-055");
    let (c, _) = client_for(&fake, &dir);
    let cancelled = AtomicBool::new(true);
    assert_eq!(c.upload_file(&scan(&dir, "a.pdf"), &UploadMeta::default(), &cancelled), Err(Error::Refused("cancelled; nothing was sent".into())));
    assert!(fake.requests().is_empty(), "not even the duplicate check: {:?}", fake.requests());
    assert!(spool_files(&dir).is_empty());
}

// spec: DMS-051, DMS-056
#[test]
fn dms_051_an_office_file_the_server_does_not_take_is_explained_with_tika_and_gotenberg_and_never_converted() {
    let refuse = FakePaperless::start(|r: &Request| if r.method == "POST" { Response::json(400, &json!({"detail": "File type application/msword not supported"})) } else { Response::json(200, &json!({"results": []})) });
    let dir = test_dir::TestDir::new("dms-051");
    let (c, _) = client_for(&refuse, &dir);
    let word = BlobHandle { path: dir.path().join("report.docx") };
    std::fs::write(&word.path, b"PK\x03\x04 not really a document").unwrap();
    let Err(Error::Refused(words)) = c.upload_file(&word, &UploadMeta::default(), &no_cancel()) else { panic!("an explanation") };
    assert!(words.contains("Tika and Gotenberg") && words.contains("never converts"), "{words}");
    let posts = refuse.requests().into_iter().filter(|r| r.method == "POST").count();
    assert_eq!(posts, 1, "the file is sent as it is, once");
    // the same words when the task fails instead
    let fails = upload_server(false, vec![json!({"status": "FAILURE", "result": "no parser"})]);
    let (c, _) = client_for(&fails, &dir);
    let Err(Error::Refused(words)) = c.upload_file(&word, &UploadMeta::default(), &no_cancel()) else { panic!("an explanation") };
    assert!(words.contains("Tika and Gotenberg"), "{words}");
    // a PDF with the same refusal gets the server's own words
    let (c, _) = client_for(&refuse, &dir);
    assert!(matches!(c.upload_file(&scan(&dir, "a.pdf"), &UploadMeta::default(), &no_cancel()), Err(Error::Status { code: 400, .. })));
    assert!(spool_files(&dir).is_empty(), "no copy is left");
}
