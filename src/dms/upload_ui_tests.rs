//! The tests of the upload's data and text work (DMS-048 to DMS-056), without a window; the window is tested in `panels_ui_tests.rs`.

use super::*;
use crate::dms::fake_server::{FakePaperless, Request, Response};
use crate::vault::Vault;
use serde_json::json;

fn vault_with_scan(tag: &str) -> (test_dir::TestDir, Vault) {
    let dir = test_dir::TestDir::new(tag);
    std::fs::create_dir_all(dir.path().join("docs")).unwrap();
    std::fs::write(dir.path().join("docs").join("Scan.pdf"), b"%PDF-1.4 a scan").unwrap();
    std::fs::write(dir.path().join("Inbox.md"), "# Inbox\n").unwrap();
    let vault = Vault::open(dir.path()).unwrap();
    (dir, vault)
}

// spec: DMS-048, DMS-056
#[test]
fn dms_048_only_a_plain_file_of_the_vault_of_a_type_paperless_takes_is_sent() {
    assert!(offered(Path::new("docs/Scan.PDF")) && offered(Path::new("a.docx")) && offered(Path::new("p.png")) && offered(Path::new("t.txt")));
    assert!(!offered(Path::new("Note.md")) && !offered(Path::new("movie.mkv")) && !offered(Path::new("noextension")));
    let (dir, _) = vault_with_scan("dms-048");
    let root = dir.path();
    assert_eq!(check(root, Path::new("docs/Scan.pdf")), Ok(root.join("docs").join("Scan.pdf")));
    // a note is not a type Paperless takes: refused with the reason, before anything is sent
    let why = check(root, Path::new("Inbox.md")).unwrap_err();
    assert!(why.contains("takes no “.md” file") && why.contains("Inbox.md"), "{why}");
    assert!(check(root, Path::new("noextension")).unwrap_err().contains("no file type"));
    assert!(check(root, Path::new("docs/missing.pdf")).unwrap_err().contains("cannot be read"));
    // a path that leaves the vault, or has no name, is not a file of the vault
    assert!(check(root, Path::new("../Scan.pdf")).unwrap_err().contains("not a file of this vault"));
    assert!(check(root, Path::new("")).unwrap_err().contains("not a file of this vault"));
    // a folder with a file name is no file
    std::fs::create_dir_all(root.join("folder.pdf")).unwrap();
    assert!(check(root, Path::new("folder.pdf")).unwrap_err().contains("not a file of the vault"));
    // more than the limit: a sparse file is enough to say so
    let big = std::fs::File::create(root.join("big.pdf")).unwrap();
    big.set_len(MAX_FILE_BYTES + 1).unwrap();
    assert!(check(root, Path::new("big.pdf")).unwrap_err().contains("bigger than 100 MiB"));
}

// spec: DMS-056
#[cfg(unix)]
#[test]
fn dms_056_a_link_to_a_file_is_not_followed_out_of_the_vault() {
    let (dir, _) = vault_with_scan("dms-056");
    let outside = test_dir::TestDir::new("dms-056-outside");
    std::fs::write(outside.path().join("secret.pdf"), b"%PDF-1.4 not for the server").unwrap();
    std::os::unix::fs::symlink(outside.path().join("secret.pdf"), dir.path().join("docs").join("alias.pdf")).unwrap();
    assert!(check(dir.path(), Path::new("docs/alias.pdf")).unwrap_err().contains("link or a folder"));
}

// spec: DMS-049
#[test]
fn dms_049_a_quick_upload_names_the_file_without_its_type_as_one_plain_line() {
    assert_eq!(default_title(Path::new("docs/Rechnung März.pdf")), "Rechnung März");
    assert_eq!(default_title(Path::new("a\u{202e}b.pdf")), "ab");
    assert_eq!(default_title(Path::new(".pdf")), ".pdf", "a name that is all a dot keeps it");
    assert_eq!(default_title(Path::new("")), "Document");
}

// spec: DMS-048, DMS-052, DMS-056
#[test]
fn dms_048_the_link_under_the_cursor_or_the_selection_names_the_file() {
    let (_dir, vault) = vault_with_scan("dms-048-link");
    let note = "See [the scan](docs/Scan.pdf) and ![[Scan.pdf]] and [[@Media/y.pdf]] here Scan.pdf";
    let from = Path::new("Inbox.md");
    let at = |w: &str| note.find(w).unwrap();
    let rel = PathBuf::from("docs").join("Scan.pdf");
    // the cursor inside the link
    let got = linked(&vault, note, from, at("the scan")..at("the scan")).unwrap();
    assert_eq!((got.rel.clone(), got.text.as_str()), (rel.clone(), "[the scan](docs/Scan.pdf)"));
    let got = linked(&vault, note, from, at("Scan.pdf]]")..at("Scan.pdf]]")).unwrap();
    assert_eq!((got.rel.clone(), got.text.as_str()), (rel.clone(), "![[Scan.pdf]]"), "an embed counts");
    // a selection that covers a whole link
    let start = at("[the scan]");
    let got = linked(&vault, note, from, start..start + "[the scan](docs/Scan.pdf)".len()).unwrap();
    assert_eq!(got.rel, rel);
    // a link to a file outside the vault says to copy it first (only a file of the vault is sent)
    let why = linked(&vault, note, from, at("@Media")..at("@Media")).unwrap_err();
    assert!(why.contains("outside the vault"), "{why}");
    // off a link: the selected name, else the words that say what to do
    let tail = note.rfind("Scan.pdf").unwrap();
    let got = linked(&vault, note, from, tail..tail + "Scan.pdf".len()).unwrap();
    assert_eq!((got.rel, got.text.as_str()), (rel, "Scan.pdf"));
    assert!(linked(&vault, note, from, at("See")..at("See") + 3).unwrap_err().contains("is not the name of a file"));
    assert!(linked(&vault, note, from, at("here")..at("here")).unwrap_err().contains("Put the cursor on a link"));
    assert!(linked(&vault, "", from, 0..0).is_err());
}

// spec: DMS-052
#[test]
fn dms_052_the_paperless_link_comes_next_to_the_local_one_and_the_origin_is_recorded_like_a_download() {
    let text = linked_text("[the scan](docs/Scan.pdf)", "https://p.example/", 77, "Brief an [Amt]");
    assert_eq!(text, "[the scan](docs/Scan.pdf) ([Brief an Amt in Paperless](https://p.example/documents/77/details))");
    let o = origin_of(Path::new("docs/Scan.pdf"), "https://p.example", 77, 1_795_000_000, "ab");
    assert_eq!((o.file.as_str(), o.id, o.base.as_str(), o.downloaded, o.sha256.as_str()), ("docs/Scan.pdf", 77, "https://p.example", 1_795_000_000, "ab"));
    let dir = test_dir::TestDir::new("dms-052");
    crate::dms::origin::record(crate::git::TreeGuard::shared_test(), dir.path(), o.clone()).unwrap();
    assert_eq!(crate::dms::origin::load(dir.path()), vec![o]);
}

// spec: DMS-049
#[test]
fn dms_049_the_form_sends_only_what_was_set_and_names_a_date_that_is_none() {
    let mut f = Form::new("Scan");
    assert_eq!(f.meta().unwrap(), UploadMeta { title: Some("Scan".into()), ..UploadMeta::default() });
    f.title = "  ".into();
    f.created = " 2026-12-03 ".into();
    f.correspondent = Some(2);
    f.document_type = Some(3);
    f.tags.extend([9, 5]);
    f.owner = Some(4);
    assert_eq!(f.meta().unwrap(), UploadMeta { title: None, created: Some("2026-12-03".into()), correspondent: Some(2), document_type: Some(3), tags: vec![5, 9], owner: Some(4), allow_duplicate: false });
    for bad in ["yesterday", "2026-13-01", "2026-12-32", "26-12-03", "2026/12/03", "2026-1-03"] {
        f.created = bad.into();
        assert!(f.meta().unwrap_err().contains("YYYY-MM-DD"), "{bad}");
    }
}

/// A server that has the lists and takes uploads: one task that succeeds as document 77.
fn server() -> FakePaperless {
    FakePaperless::start(|r: &Request| match (r.method.as_str(), r.path()) {
        ("GET", "/api/correspondents/") => Response::json(200, &json!({"results": [{"id": 2, "name": "Finanzamt"}]})),
        ("GET", "/api/document_types/") => Response::json(200, &json!({"results": [{"id": 3, "name": "Rechnung"}]})),
        ("GET", "/api/tags/") => Response::json(200, &json!({"results": [{"id": 5, "name": "steuer"}, {"id": 6, "name": "haus"}]})),
        ("GET", "/api/users/") if r.query().contains("fields=id,username") => Response::json(200, &json!({"results": [{"id": 1, "username": "admin"}]})),
        ("GET", "/api/documents/") => Response::json(200, &json!({"results": []})),
        ("POST", "/api/documents/post_document/") => Response::json(200, &json!("0a1b2c3d-0000-4000-8000-123456789abc")),
        ("GET", "/api/tasks/") => Response::json(200, &json!([{"status": "SUCCESS", "related_document_ids": [77]}])),
        _ => Response::json(404, &json!({})),
    })
}

fn wait<T>(job: &crate::busy::Job<T>) -> T {
    job.recv_timeout(test_dir::HANG_GUARD).expect("an answer in time").expect("no panic")
}

// spec: DMS-049, DMS-024
#[test]
fn dms_049_the_lists_of_the_form_come_from_the_server_as_a_task_and_a_token_that_may_not_list_users_still_works() {
    let fake = server();
    let busy = Busy::default();
    let mut f = Form::new("Scan");
    f.fetch_lists(&busy, &fake.address(), Secret::new(crate::dms::fake_server::TOKEN), || {});
    assert!(f.loading());
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while !f.poll() && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!f.loading() && f.problem.is_none(), "{:?}", f.problem);
    let lists = f.lists.clone().expect("the lists");
    assert_eq!(lists.correspondents.get(&2).map(String::as_str), Some("Finanzamt"));
    assert_eq!((lists.document_types.len(), lists.tags.len(), lists.users.get(&1).map(String::as_str)), (1, 2, Some("admin")));
    // the users may be refused: the form has the other lists, and no owner to pick
    let no_users = FakePaperless::start(|r: &Request| match r.path() {
        "/api/users/" => Response::json(403, &json!({"detail": "no"})),
        "/api/tags/" | "/api/correspondents/" | "/api/document_types/" => Response::json(200, &json!({"results": []})),
        _ => Response::json(404, &json!({})),
    });
    let mut g = Form::new("Scan");
    g.fetch_lists(&busy, &no_users.address(), Secret::new(crate::dms::fake_server::TOKEN), || {});
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while !g.poll() && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(g.problem.is_none() && g.lists.expect("the lists").users.is_empty());
    // a server that does not answer: said in words, the upload stays possible
    let down = FakePaperless::start(|_| Response::json(401, &json!({})));
    let mut h = Form::new("Scan");
    h.fetch_lists(&busy, &down.address(), Secret::new("tok"), || {});
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while !h.poll() && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(h.lists.is_none() && h.problem.as_deref().is_some_and(|p| p.contains("refused the token") && p.contains("title and a date only")), "{:?}", h.problem);
    assert!(h.meta().is_ok());
}

// spec: DMS-055, DMS-056, DMS-021, DMS-024, DMS-050
#[test]
fn dms_055_the_upload_is_a_task_that_gives_the_checksum_and_ends_when_the_server_has_the_file() {
    let fake = server();
    let dir = test_dir::TestDir::new("dms-055-job");
    let file = dir.path().join("Scan.pdf");
    std::fs::write(&file, b"%PDF-1.4 a scan").unwrap();
    let busy = Busy::default();
    let meta = UploadMeta { title: Some("Scan".into()), ..UploadMeta::default() };
    let job = start(&busy, &fake.address(), Secret::new(crate::dms::fake_server::TOKEN), dir.path().to_path_buf(), file.clone(), meta.clone(), || {}).expect("the task starts");
    let (done, sha256) = wait(&job).unwrap();
    assert_eq!(done, Uploaded::Done { id: 77 });
    assert_eq!(sha256, crate::digest::sha256_hex(b"%PDF-1.4 a scan"));
    assert!(fake.requests().iter().any(|r| r.method == "POST"));
    assert_eq!(std::fs::read(&file).unwrap(), b"%PDF-1.4 a scan", "the file stays");
    // a second upload of the same file at the same time is refused while the first runs
    let slow = FakePaperless::start(|r: &Request| {
        std::thread::sleep(std::time::Duration::from_millis(300));
        if r.path() == "/api/documents/" {
            Response::json(200, &json!({"results": [{"id": 9, "title": "Already there"}]}))
        } else {
            Response::json(404, &json!({}))
        }
    });
    let first = start(&busy, &slow.address(), Secret::new("tok"), dir.path().to_path_buf(), file.clone(), meta.clone(), || {}).expect("the task starts");
    assert!(start(&busy, &slow.address(), Secret::new("tok"), dir.path().to_path_buf(), file, meta, || {}).is_none(), "the same file is uploaded once at a time");
    let (answer, _) = wait(&first).unwrap();
    assert_eq!(answer, Uploaded::Duplicate { id: 9, title: "Already there".into() }, "a duplicate comes back as a question, nothing was sent");
    assert!(slow.requests().iter().all(|r| r.method != "POST"));
}

// spec: DATA-041
// Read the file in `start` with `limits::read_capped` alone (without `one_state::read`) and it is sent while the files are held.
#[test]
fn data_041_a_file_is_not_uploaded_to_paperless_while_the_files_of_the_vault_are_being_changed() {
    let fake = server();
    let (dir, _) = vault_with_scan("data-041-dms");
    let file = dir.path().join("docs").join("Scan.pdf");
    let tree = crate::git::TreeLock::for_vault(&crate::known_vaults::canonical(dir.path()));
    tree.set_reader_wait(std::time::Duration::from_millis(20));
    let held = tree.try_hold().expect("free");
    let busy = Busy::default();
    let go = || start(&busy, &fake.address(), Secret::new(crate::dms::fake_server::TOKEN), dir.path().to_path_buf(), file.clone(), UploadMeta::default(), || {}).expect("the task starts");
    let Err(why) = wait(&go()) else { panic!("uploaded while the files were held") };
    assert!(why.to_string().contains(&crate::one_state::busy_words()), "{why}");
    assert!(fake.requests().is_empty(), "nothing went to the server");
    drop(held);
    // a holder that comes in the middle of the reading: the file is read again, and the whole file is sent
    let reads = crate::one_state::holder_in_the_middle(dir.path(), "docs/Scan.pdf");
    let (done, sha256) = wait(&go()).unwrap();
    assert_eq!(done, Uploaded::Done { id: 77 });
    assert_eq!(sha256, crate::digest::sha256_hex(b"%PDF-1.4 a scan"));
    assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 2);
}
