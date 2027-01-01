//! SYNC-250 and SEC-105: Shale's own LFS transfer against pretend LFS servers on this computer.

use super::batch::MAX_OBJECTS;
use super::server::{self, Server, Web};
use super::transfer::{check_stored, fetch, send, Wanted};
use super::*;
use crate::git::tests::Env;
use crate::http_curl::tests::mock_http_with;
use crate::secret::Secret;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const CONTENT: &str = "the bytes of one media file";
/// `Basic ada:pw`
pub(super) const SIGNED: &str = "authorization: basic ywrhonb3";

pub(super) fn pointer(content: &str) -> Pointer {
    let hash = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, content.as_bytes());
    Pointer { oid: hash.as_ref().iter().map(|b| format!("{b:02x}")).collect(), size: content.len() as u64 }
}

pub(super) fn wanted(content: &str, name: &str) -> Vec<Wanted> {
    vec![(pointer(content), name.to_string())]
}

pub(super) fn server_at(base: &str) -> Server {
    Server::Http(Web { base: base.to_string(), user: None, password: None })
}

/// The same with a login in the address.
pub(super) fn signed_at(base: &str) -> Server {
    Server::Http(Web { base: base.to_string(), user: Some("ada".into()), password: Some(Secret::new("pw")) })
}

pub(super) struct Fixture {
    pub(super) env: Env,
    vault: PathBuf,
    media: PathBuf,
}

pub(super) fn fixture(tag: &str) -> Option<Fixture> {
    if !crate::test_net::curl_usable() {
        return None;
    }
    let env = Env::new(tag);
    let vault = env.folder("vault");
    let media = env.root.join("lfs").join("objects");
    Some(Fixture { env, vault, media })
}

impl Fixture {
    pub(super) fn fetch(&self, server: Server, files: Vec<Wanted>) -> Result<(), String> {
        fetch(&self.env.git, &self.vault, &self.media, server, files)
    }

    pub(super) fn send(&self, server: Server, files: Vec<Wanted>) -> Result<(), String> {
        send(&self.env.git, &self.vault, &self.media, server, files, "main")
    }

    pub(super) fn keep(&self, content: &str, stored: &str) {
        let object = object_of(&self.media, &pointer(content));
        std::fs::create_dir_all(object.parent().unwrap()).unwrap();
        std::fs::write(object, stored).unwrap();
    }

    pub(super) fn stored(&self, content: &str) -> Option<String> {
        std::fs::read_to_string(object_of(&self.media, &pointer(content))).ok()
    }

    /// Files left in the temporary folder of the store.
    pub(super) fn left_over(&self) -> usize {
        std::fs::read_dir(self.media.parent().unwrap().join("tmp")).map_or(0, |d| d.count())
    }
}

/// An answer of the batch API for one object with `actions` (JSON of the `actions` object).
fn one(content: &str, actions: &str) -> String {
    let p = pointer(content);
    format!(r#"{{"transfer":"basic","objects":[{{"oid":"{}","size":{}{actions}}}]}}"#, p.oid, p.size)
}

fn action(name: &str, href: &str) -> String {
    format!(r#","actions":{{"{name}":{{"href":"{href}"}}}}"#)
}

/// A server whose batch answer has `actions` (with `BASE` for its own address) and whose other requests get `other`.
fn lfs_server(n: usize, content: &'static str, actions: &'static str, other: (u16, &'static str)) -> (String, std::thread::JoinHandle<Vec<String>>) {
    let base = Arc::new(Mutex::new(String::new()));
    let own = base.clone();
    let (url, handle) = mock_http_with(n, move |_, path, _, _| {
        if path.ends_with("/objects/batch") {
            let actions = actions.replace("BASE", &own.lock().unwrap());
            (200, String::new(), one(content, &actions))
        } else {
            (other.0, "Location: /elsewhere\r\n".into(), other.1.to_string())
        }
    });
    *base.lock().unwrap() = url.clone();
    (url, handle)
}

const DOWNLOAD: &str = r#","actions":{"download":{"href":"BASE/object"}}"#;
const UPLOAD: &str = r#","actions":{"upload":{"href":"BASE/object"}}"#;
const UPLOAD_AND_VERIFY: &str = r#","actions":{"upload":{"href":"BASE/object"},"verify":{"href":"BASE/verify"}}"#;

// spec: SYNC-250
#[test]
fn sync_250_a_checked_download_is_put_into_the_store() {
    let Some(f) = fixture("lfs-down") else { return };
    let (base, handle) = lfs_server(2, CONTENT, DOWNLOAD, (200, CONTENT));
    f.fetch(server_at(&base), wanted(CONTENT, "a.mp3")).unwrap();
    assert_eq!(f.stored(CONTENT).as_deref(), Some(CONTENT));
    assert_eq!(f.left_over(), 0);
    handle.join().unwrap();
    // held already: nothing is asked
    f.fetch(server_at("http://127.0.0.1:1"), wanted(CONTENT, "a.mp3")).unwrap();
}

// spec: SYNC-250
#[test]
fn sync_250_a_download_of_another_size_or_hash_never_reaches_the_store() {
    let Some(f) = fixture("lfs-down-wrong") else { return };
    for sent in ["the bytes of one media fil", "the bytes of one media file and more", "THE bytes of one media file"] {
        let (base, handle) = lfs_server(2, CONTENT, DOWNLOAD, (200, sent));
        let error = f.fetch(server_at(&base), wanted(CONTENT, "a.mp3")).unwrap_err();
        assert!(error.contains("a.mp3"), "{error}");
        assert_eq!((f.stored(CONTENT), f.left_over()), (None, 0), "{sent}");
        handle.join().unwrap();
    }
}

// spec: SYNC-250
#[test]
fn sync_250_a_download_that_fails_does_not_keep_the_others_back() {
    let Some(f) = fixture("lfs-down-others") else { return };
    let second = "the second file";
    let base = Arc::new(Mutex::new(String::new()));
    let own = base.clone();
    let (url, handle) = mock_http_with(2, move |_, path, _, _| {
        if path.ends_with("/objects/batch") {
            let base = own.lock().unwrap().clone();
            let (a, b) = (pointer(CONTENT), pointer(second));
            let body = format!(r#"{{"objects":[{{"oid":"{}","size":{},"error":{{"code":404,"message":"gone"}}}},{{"oid":"{}","size":{}{}}}]}}"#, a.oid, a.size, b.oid, b.size, action("download", &format!("{base}/object")));
            (200, String::new(), body)
        } else {
            (200, String::new(), second.to_string())
        }
    });
    *base.lock().unwrap() = url.clone();
    let files = [wanted(CONTENT, "gone.mp3"), wanted(second, "there.mp3")].concat();
    let error = f.fetch(server_at(&url), files).unwrap_err();
    assert!(error.contains("gone.mp3") && error.contains("gone"), "{error}");
    assert_eq!((f.stored(CONTENT), f.stored(second).as_deref()), (None, Some(second)));
    handle.join().unwrap();
}

// spec: SEC-105
#[test]
fn sec_105_an_object_that_was_not_asked_for_is_ignored_and_no_text_of_the_answer_becomes_a_path() {
    let Some(f) = fixture("lfs-unasked") else { return };
    let (base, handle) = mock_http_with(1, |_, _, _, _| (200, String::new(), r#"{"objects":[{"oid":"../../outside","size":1,"actions":{"download":{"href":"http://127.0.0.1:1/x"}}}]}"#.to_string()));
    let error = f.fetch(server_at(&base), wanted(CONTENT, "a.mp3")).unwrap_err();
    assert!(error.contains("did not answer"), "{error}");
    assert!(!f.media.exists() || std::fs::read_dir(&f.media).unwrap().next().is_none());
    handle.join().unwrap();
}

// spec: SYNC-250
#[test]
fn sync_250_a_download_that_is_cut_off_leaves_no_object() {
    let Some(f) = fixture("lfs-cut") else { return };
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let object = format!("http://127.0.0.1:{}/object", l.local_addr().unwrap().port());
    let cut = std::thread::spawn(move || {
        use std::io::{Read, Write};
        let (mut s, _) = crate::test_net::accept(&l).unwrap();
        let _ = s.read(&mut [0u8; 4096]);
        s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\nthe by", CONTENT.len()).as_bytes()).unwrap();
    });
    let answer = one(CONTENT, &action("download", &object));
    let (base, handle) = mock_http_with(1, move |_, _, _, _| (200, String::new(), answer.clone()));
    let error = f.fetch(server_at(&base), wanted(CONTENT, "a.mp3")).unwrap_err();
    assert!(error.contains("a.mp3"), "{error}");
    assert_eq!((f.stored(CONTENT), f.left_over()), (None, 0));
    handle.join().unwrap();
    cut.join().unwrap();
}

// spec: SEC-105
#[test]
fn sec_105_the_login_is_not_sent_to_a_host_that_the_answer_names() {
    let Some(f) = fixture("lfs-other-host") else { return };
    let seen = Arc::new(Mutex::new(HashMap::new()));
    let note = seen.clone();
    let (storage, storage_handle) = mock_http_with(1, move |_, _, headers, _| {
        note.lock().unwrap().insert("storage", headers.to_ascii_lowercase());
        (200, String::new(), CONTENT.to_string())
    });
    let answer = one(CONTENT, &format!(r#","actions":{{"download":{{"href":"{storage}/object","header":{{"X-Ticket":"t1"}}}}}}"#));
    let note = seen.clone();
    let (base, handle) = mock_http_with(1, move |_, _, headers, _| {
        note.lock().unwrap().insert("lfs", headers.to_ascii_lowercase());
        (200, String::new(), answer.clone())
    });
    f.fetch(signed_at(&base), wanted(CONTENT, "a.mp3")).unwrap();
    let seen = seen.lock().unwrap();
    assert!(seen["lfs"].contains(SIGNED) && !seen["lfs"].contains("x-ticket"), "{}", seen["lfs"]);
    assert!(!seen["storage"].contains("authorization") && seen["storage"].contains("x-ticket: t1"), "{}", seen["storage"]);
    handle.join().unwrap();
    storage_handle.join().unwrap();
}

// spec: SEC-105
#[test]
fn sec_105_a_refused_request_is_made_again_with_the_login_of_the_persons_credential_helper() {
    let Some(mut f) = fixture("lfs-401") else { return };
    let seen = Arc::new(Mutex::new(Vec::new()));
    let note = seen.clone();
    let (base, handle) = mock_http_with(2, move |_, _, headers, _| {
        let signed = headers.to_ascii_lowercase().contains(SIGNED);
        note.lock().unwrap().push(signed);
        if signed {
            (200, String::new(), one(CONTENT, ""))
        } else {
            (401, "WWW-Authenticate: Basic realm=\"x\"\r\n".into(), String::new())
        }
    });
    let home = f.env.folder("home");
    std::fs::write(home.join("config"), "[credential]\n\thelper = store\n").unwrap();
    std::fs::write(home.join(".git-credentials"), format!("{}\n", base.replace("http://", "http://ada:pw@"))).unwrap();
    for (name, value) in [("HOME", &home), ("USERPROFILE", &home), ("XDG_CONFIG_HOME", &home), ("GIT_CONFIG_GLOBAL", &home.join("config"))] {
        f.env.git.env.push((name.into(), value.clone().into_os_string()));
    }
    // the server has the file already
    f.send(server_at(&base), wanted(CONTENT, "a.mp3")).unwrap();
    assert_eq!(*seen.lock().unwrap(), [false, true]);
    handle.join().unwrap();
}

// spec: SYNC-250
#[test]
fn sync_250_a_file_the_server_has_is_not_sent_and_need_not_be_here() {
    let Some(f) = fixture("lfs-has") else { return };
    let (base, handle) = lfs_server(1, CONTENT, "", (500, ""));
    f.send(server_at(&base), wanted(CONTENT, "a.mp3")).unwrap();
    handle.join().unwrap();
}

// spec: SYNC-250
#[test]
fn sync_250_a_damaged_object_of_a_file_the_server_has_is_left_alone() {
    let Some(env) = Env::lfs("lfs-has-damaged") else { return };
    if !crate::test_net::curl_usable() {
        return;
    }
    let vault = env.folder("vault");
    let (base, handle) = lfs_server(1, CONTENT, "", (500, ""));
    env.git(&vault, &["init", "--quiet"]);
    env.git(&vault, &["config", "user.name", "t"]);
    env.git(&vault, &["config", "user.email", "t@example.org"]);
    env.git(&vault, &["remote", "add", "origin", "https://git.example.org/a/b.git"]);
    env.git(&vault, &["config", "lfs.url", &base]);
    let p = pointer(CONTENT);
    std::fs::write(vault.join("a.mp3"), format!("{POINTER_VERSION}\noid sha256:{}\nsize {}\n", p.oid, p.size)).unwrap();
    env.git(&vault, &["add", "a.mp3"]);
    env.git(&vault, &["commit", "--quiet", "-m", "a"]);
    let tip = env.git(&vault, &["rev-parse", "HEAD"]);
    // the file of the work tree is the right one, so a repair would change the object
    std::fs::write(vault.join("a.mp3"), CONTENT).unwrap();
    let object = object_of(&vault.join(".git").join("lfs").join("objects"), &p);
    std::fs::create_dir_all(object.parent().unwrap()).unwrap();
    let damaged = "x".repeat(CONTENT.len());
    std::fs::write(&object, &damaged).unwrap();
    push(&env.git, &vault, &tip, None, "main", &crate::busy::Cancel::default()).unwrap();
    assert_eq!(std::fs::read_to_string(&object).unwrap(), damaged, "neither needed for the push nor made again");
    handle.join().unwrap();
}

// spec: SYNC-250
#[test]
fn sync_250_a_file_the_server_lacks_and_this_computer_does_not_have_stops_the_push() {
    let Some(f) = fixture("lfs-lacks") else { return };
    let (base, handle) = lfs_server(1, CONTENT, UPLOAD, (200, ""));
    let error = f.send(server_at(&base), wanted(CONTENT, "a.mp3")).unwrap_err();
    assert!(error.contains("a.mp3") && error.contains("does not have it"), "{error}");
    handle.join().unwrap();
}

// spec: SYNC-250
#[test]
fn sync_250_a_stored_file_that_does_not_match_its_pointer_is_not_sent() {
    let Some(f) = fixture("lfs-damaged-up") else { return };
    f.keep(CONTENT, "THE bytes of one media file");
    let (base, handle) = lfs_server(1, CONTENT, UPLOAD, (200, ""));
    let error = f.send(server_at(&base), wanted(CONTENT, "a.mp3")).unwrap_err();
    assert!(error.contains("a.mp3") && error.contains("nothing was pushed") && error.contains("damaged or cut off"), "{error}");
    handle.join().unwrap();
}

// spec: SYNC-250, SEC-105
#[test]
fn sync_250_a_damaged_object_is_made_again_only_from_the_very_file_and_never_through_a_link() {
    let Some(f) = fixture("lfs-make-again") else { return };
    let damaged = "x".repeat(CONTENT.len());
    let object = object_of(&f.media, &pointer(CONTENT));
    let files = wanted(CONTENT, "a.mp3");
    let file = f.vault.join("a.mp3");
    // another file of the same size at that name: nothing is made of it, and the push stops
    f.keep(CONTENT, &damaged);
    std::fs::write(&file, "y".repeat(CONTENT.len())).unwrap();
    assert!(check_stored(&f.vault, &f.media, &files, &|_, _| Ok(())).unwrap_err().contains("a.mp3"));
    assert_eq!(std::fs::read_to_string(&object).unwrap(), damaged);
    // a link to the right content is not followed
    #[cfg(unix)]
    {
        let elsewhere = f.vault.with_file_name("elsewhere.mp3");
        std::fs::write(&elsewhere, CONTENT).unwrap();
        std::fs::remove_file(&file).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &file).unwrap();
        assert!(check_stored(&f.vault, &f.media, &files, &|_, _| Ok(())).is_err());
        assert_eq!(std::fs::read_to_string(&object).unwrap(), damaged);
        std::fs::remove_file(&file).unwrap();
        // nor is a folder that is a link
        let folder = f.vault.with_file_name("elsewhere");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("a.mp3"), CONTENT).unwrap();
        std::os::unix::fs::symlink(&folder, f.vault.join("sub")).unwrap();
        // also one further up
        std::fs::create_dir(folder.join("deep")).unwrap();
        std::fs::write(folder.join("deep").join("a.mp3"), CONTENT).unwrap();
        for name in ["sub/a.mp3", "sub/deep/a.mp3"] {
            assert!(check_stored(&f.vault, &f.media, &wanted(CONTENT, name), &|_, _| Ok(())).is_err(), "{name}");
            assert_eq!(std::fs::read_to_string(&object).unwrap(), damaged, "{name}");
        }
    }
    std::fs::write(&file, CONTENT).unwrap();
    check_stored(&f.vault, &f.media, &files, &|_, _| Ok(())).unwrap();
    assert_eq!(std::fs::read_to_string(&object).unwrap(), CONTENT);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), CONTENT);
}

// spec: SITE-065, SYNC-250
#[test]
fn site_065_a_stopped_transfer_starts_no_request() {
    let Some(f) = fixture("lfs-stopped") else { return };
    f.keep(CONTENT, CONTENT);
    let cancel = crate::busy::Cancel::default();
    cancel.cancel();
    let runs = || crate::http_curl::CURL_RUNS.get();
    let before = runs();
    let error = crate::http_curl::stoppable(cancel.flag(), || f.send(server_at("http://127.0.0.1:9"), wanted(CONTENT, "a.mp3"))).unwrap_err();
    assert!(error.contains("stopped"), "{error}");
    assert_eq!(runs(), before, "no curl was started");
}

// spec: SYNC-250
#[test]
fn sync_250_an_upload_sends_the_file_and_asks_to_verify_it() {
    let Some(f) = fixture("lfs-up") else { return };
    f.keep(CONTENT, CONTENT);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let note = seen.clone();
    let base = Arc::new(Mutex::new(String::new()));
    let own = base.clone();
    let (url, handle) = mock_http_with(3, move |method, path, _, body| {
        note.lock().unwrap().push((method.to_string(), path.to_string(), body.to_string()));
        let answer = if path.ends_with("/objects/batch") { one(CONTENT, &UPLOAD_AND_VERIFY.replace("BASE", &own.lock().unwrap())) } else { String::new() };
        (200, String::new(), answer)
    });
    *base.lock().unwrap() = url.clone();
    f.send(server_at(&url), wanted(CONTENT, "a.mp3")).unwrap();
    let seen = seen.lock().unwrap();
    assert!(seen[0].2.contains(r#""operation":"upload""#) && seen[0].2.contains("refs/heads/main"), "{}", seen[0].2);
    assert_eq!((seen[1].0.as_str(), seen[1].1.as_str(), seen[1].2.as_str()), ("PUT", "/object", CONTENT));
    assert!(seen[2].1 == "/verify" && seen[2].2.contains(&pointer(CONTENT).oid), "{}", seen[2].2);
    handle.join().unwrap();
}

// spec: SYNC-250
#[test]
fn sync_250_an_upload_or_a_confirmation_that_fails_stops_the_push() {
    let Some(f) = fixture("lfs-up-fails") else { return };
    f.keep(CONTENT, CONTENT);
    // refused, and turned into a GET by a 303 (which is not made: its 200 would pass for "done")
    for (status, why) in [(500, "500"), (303, "turned the request into another one")] {
        let (base, handle) = lfs_server(2, CONTENT, UPLOAD, (status, ""));
        let error = f.send(server_at(&base), wanted(CONTENT, "a.mp3")).unwrap_err();
        assert!(error.contains("a.mp3") && error.contains("nothing was pushed") && error.contains(why), "{status}: {error}");
        handle.join().unwrap();
    }
    let base = Arc::new(Mutex::new(String::new()));
    let own = base.clone();
    let (url, handle) = mock_http_with(3, move |_, path, _, _| match path {
        "/verify" => (404, String::new(), String::new()),
        "/object" => (200, String::new(), String::new()),
        _ => (200, String::new(), one(CONTENT, &UPLOAD_AND_VERIFY.replace("BASE", &own.lock().unwrap()))),
    });
    *base.lock().unwrap() = url.clone();
    let error = f.send(server_at(&url), wanted(CONTENT, "a.mp3")).unwrap_err();
    assert!(error.contains("did not confirm"), "{error}");
    handle.join().unwrap();
}

// spec: SYNC-250
#[test]
fn sync_250_more_than_a_hundred_files_are_asked_for_in_several_requests() {
    let Some(f) = fixture("lfs-many") else { return };
    let files: Vec<Wanted> = (0..=MAX_OBJECTS).map(|i| (pointer(&i.to_string()), i.to_string())).collect();
    let counts = Arc::new(Mutex::new(Vec::new()));
    let note = counts.clone();
    let (base, handle) = mock_http_with(2, move |_, _, _, body| {
        let asked: serde_json::Value = serde_json::from_str(body).unwrap();
        note.lock().unwrap().push(asked["objects"].as_array().unwrap().len());
        (200, String::new(), serde_json::json!({"objects": asked["objects"]}).to_string())
    });
    f.send(server_at(&base), files).unwrap();
    assert_eq!(*counts.lock().unwrap(), [MAX_OBJECTS, 1]);
    handle.join().unwrap();
}

// spec: SEC-105
#[test]
fn sec_105_a_custom_transfer_agent_is_an_error_before_anything_is_sent() {
    let Some(mut f) = fixture("lfs-agent") else { return };
    let config = f.env.folder("home").join("config");
    std::fs::write(&config, "[lfs]\n\tstandalonetransferagent = my-agent\n").unwrap();
    f.env.git.env.push(("GIT_CONFIG_GLOBAL".into(), config.into_os_string()));
    // nothing listens here: a request would be another error
    let error = f.send(server_at("http://127.0.0.1:1"), wanted(CONTENT, "a.mp3")).unwrap_err();
    assert!(error.contains("my-agent") && error.contains("no file was sent"), "{error}");
}

// spec: SEC-105
#[test]
fn sec_105_an_address_of_an_action_over_plain_http_elsewhere_is_refused() {
    let Some(f) = fixture("lfs-plain") else { return };
    let answer = one(CONTENT, &action("download", "http://media.example.org/x"));
    let (base, handle) = mock_http_with(1, move |_, _, _, _| (200, String::new(), answer.clone()));
    let error = f.fetch(server_at(&base), wanted(CONTENT, "a.mp3")).unwrap_err();
    assert!(error.contains("https only"), "{error}");
    handle.join().unwrap();
}

// spec: SYNC-250
#[test]
fn sync_250_the_files_of_a_push_are_the_pointers_that_the_server_history_does_not_hold() {
    let env = Env::new("lfs-pushed");
    let vault = env.folder("vault");
    env.git(&vault, &["init", "--quiet"]);
    env.git(&vault, &["config", "user.name", "t"]);
    env.git(&vault, &["config", "user.email", "t@example.org"]);
    let text = |content: &str| format!("{POINTER_VERSION}\noid sha256:{}\nsize {}\n", pointer(content).oid, content.len());
    let commit = |name: &str, body: &str| {
        std::fs::write(vault.join(name), body).unwrap();
        env.git(&vault, &["add", name]);
        env.git(&vault, &["commit", "--quiet", "-m", name]);
        env.git(&vault, &["rev-parse", "HEAD"])
    };
    let old = commit("old.mp3", &text("old"));
    commit("note.md", "no pointer");
    commit("added.mp3", &text("added"));
    // deleted again: the commit that named it is still pushed, so the server needs it
    commit("gone.mp3", &text("gone"));
    env.git(&vault, &["rm", "--quiet", "gone.mp3"]);
    env.git(&vault, &["commit", "--quiet", "-m", "rm"]);
    let tip = env.git(&vault, &["rev-parse", "HEAD"]);
    let names = |known: Option<&str>| {
        let mut names: Vec<String> = super::pushed::pointers(&env.git, &vault, &tip, known).unwrap().into_iter().map(|(_, name)| name).collect();
        names.sort();
        names
    };
    assert_eq!(names(Some(&old)), ["added.mp3", "gone.mp3"]);
    assert_eq!(names(None), ["added.mp3", "gone.mp3", "old.mp3"]);
}

// spec: SYNC-250
#[test]
fn sync_250_a_push_whose_media_cannot_be_uploaded_is_an_error() {
    if !crate::test_net::curl_usable() {
        return;
    }
    let Some(env) = Env::lfs("lfs-push-stops") else { return };
    let vault = env.folder("vault");
    let (base, handle) = lfs_server(1, CONTENT, UPLOAD, (200, ""));
    env.git(&vault, &["init", "--quiet"]);
    env.git(&vault, &["config", "user.name", "t"]);
    env.git(&vault, &["config", "user.email", "t@example.org"]);
    env.git(&vault, &["remote", "add", "origin", "https://git.example.org/a/b.git"]);
    env.git(&vault, &["config", "lfs.url", &base]);
    let p = pointer(CONTENT);
    std::fs::write(vault.join("a.mp3"), format!("{POINTER_VERSION}\noid sha256:{}\nsize {}\n", p.oid, p.size)).unwrap();
    env.git(&vault, &["add", "a.mp3"]);
    env.git(&vault, &["commit", "--quiet", "-m", "a"]);
    let tip = env.git(&vault, &["rev-parse", "HEAD"]);
    let error = push(&env.git, &vault, &tip, None, "main", &crate::busy::Cancel::default()).unwrap_err();
    assert!(error.contains("a.mp3") && error.contains("nothing was pushed"), "{error}");
    handle.join().unwrap();
}

// spec: SEC-105
#[test]
fn sec_105_the_lfs_server_of_an_address_is_found_as_git_lfs_finds_it() {
    let base = |url: &str| match server::classify(url, true) {
        Ok(Server::Http(web)) => web.base,
        _ => panic!("{url} is no web address"),
    };
    assert_eq!(base("https://example.org/a/b"), "https://example.org/a/b.git/info/lfs");
    assert_eq!(base("https://ada:pw@example.org:8443/a/b.git/"), "https://example.org:8443/a/b.git/info/lfs");
    assert_eq!(base("git://example.org/a/b.git"), "https://example.org/a/b.git/info/lfs");
    let ssh = |url: &str| match server::classify(url, true) {
        Ok(Server::Ssh(remote)) => (remote.user, remote.host, remote.port, remote.path, remote.fallback),
        _ => panic!("{url} is no ssh address"),
    };
    let fallback = "https://example.org/a/b.git/info/lfs".to_string();
    assert_eq!(ssh("git@example.org:a/b.git"), (Some("git".into()), "example.org".into(), None, "a/b.git".into(), fallback.clone()));
    assert_eq!(ssh("ssh://git@example.org:2222/a/b.git"), (Some("git".into()), "example.org".into(), Some(2222), "a/b.git".into(), fallback));
    for folder in ["/srv/git/b.git", "file:///srv/git/b.git", "../b.git"] {
        assert!(matches!(server::classify(folder, true), Ok(Server::Folder)), "{folder}");
    }
    // nothing that ssh takes for an option or the server's shell for more than a word
    for hostile in ["ssh://-oProxyCommand=x/a", "git@example.org:a;rm -rf b", "git@example.org:-a", "-oX@example.org:a", "git@example.org:$(x)"] {
        assert!(server::classify(hostile, true).is_err(), "{hostile}");
    }
}

// spec: SEC-105
#[test]
fn sec_105_the_ssh_command_is_split_into_words_without_a_shell() {
    let words = |command: &str| super::ssh::split_words(command, Some("/h"));
    assert_eq!(words(r#"ssh -i ~/key -o "ProxyCommand=\"/a b/shale\" --relay s" 'x y' a\ b"#).unwrap(), ["ssh", "-i", "/h/key", "-o", r#"ProxyCommand="/a b/shale" --relay s"#, "x y", "a b"]);
    for needs_a_shell in ["ssh; rm x", "ssh $HOME", "A=1 ssh", "ssh 'open", "ssh | tee", ""] {
        assert!(words(needs_a_shell).is_err(), "{needs_a_shell}");
    }
}

// spec: SEC-105
#[test]
fn sec_105_the_headers_of_an_answer_are_limited() {
    let headers = |json: &str| super::batch::headers(Some(&serde_json::from_str(json).unwrap()));
    assert_eq!(headers(r#"{"Authorization":"t","Host":"other","Content-Length":"1"}"#).unwrap(), ["Authorization: t"]);
    for bad in [r#"{"A":"b\r\nC: d"}"#, r#"{"A B":"c"}"#, r#"{"A":1}"#, r#"["A"]"#] {
        assert!(headers(bad).is_err(), "{bad}");
    }
}

// spec: SEC-105
#[cfg(unix)]
#[test]
fn sec_105_git_lfs_authenticate_is_asked_over_the_ssh_command_of_git() {
    let mut env = Env::new("lfs-ssh");
    let vault = env.folder("vault");
    let script = env.folder("bin").join("fake-ssh");
    // it answers only to the arguments that are expected, so it needs no file of its own
    crate::test_exec::write_script(
        &script,
        r#"#!/bin/sh
case "$*" in
*"-p 2222 git@localhost git-lfs-authenticate missing.git upload") echo 'git-lfs-authenticate: not found' >&2; exit 127 ;;
*ProxyCommand*"-p 2222 git@localhost git-lfs-authenticate a/b.git upload") printf '{"href":"https://lfs.example.org/x/","header":{"Authorization":"t"}}' ;;
*) echo 'Permission denied' >&2; exit 255 ;;
esac
"#,
    );
    env.git.env.push(("GIT_SSH_COMMAND".into(), format!("'{}'", script.display()).into()));
    // the sandbox lets the folders of `PATH` be run
    let path = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(script.parent().map(Path::to_path_buf).into_iter().chain(std::env::split_paths(&path))).unwrap();
    env.git.env.push(("PATH".into(), path));
    let ask = |path: &str| {
        let Ok(Server::Ssh(remote)) = server::classify(&format!("ssh://git@localhost:2222/{path}"), true) else { panic!("an ssh address") };
        super::ssh::authenticate(&env.git, &vault, &remote, "upload")
    };
    let answer = ask("a/b.git").unwrap().unwrap();
    assert_eq!((answer.href.as_deref(), answer.headers.as_slice()), (Some("https://lfs.example.org/x"), &["Authorization: t".to_string()][..]));
    assert!(ask("missing.git").unwrap().is_none(), "a server that does not know the command");
    assert!(ask("denied.git").is_err_and(|e| e.contains("Permission denied")), "ssh's own failure is no reason to go to https");
}

// spec: SEC-105
#[test]
fn sec_105_the_headers_of_an_action_are_not_sent_where_a_redirect_leads() {
    if !crate::test_net::curl_usable() {
        return;
    }
    let seen = Arc::new(Mutex::new(String::new()));
    let note = seen.clone();
    let (other, other_handle) = mock_http_with(1, move |_, _, headers, _| {
        *note.lock().unwrap() = headers.to_ascii_lowercase();
        (200, String::new(), "there".to_string())
    });
    let location = format!("Location: {other}/there\r\n");
    let (base, handle) = mock_http_with(1, move |_, _, _, _| (302, location.clone(), String::new()));
    let port = |url: &str| crate::http_curl::Origin::parse(url).unwrap().port;
    let grant = crate::grant::Grant::new().own("127.0.0.1", &[port(&base)]).extra("127.0.0.1", &[port(&other)]);
    let account = crate::http_curl::Account { url: base.clone(), username: "ada".into(), password: Secret::new("pw") };
    let headers = ["X-Ticket: t1".to_string()];
    let answer = crate::http_curl::request_scoped(&format!("{base}/here"), &headers, &account, crate::http_curl::Payload::Json(""), &grant, &Default::default());
    // a POST that becomes a GET is refused, so only a GET goes on
    assert!(answer.is_err(), "{answer:?}");
    let folder = test_dir::TestDir::new("lfs-scoped");
    handle.join().unwrap();
    let location = format!("Location: {other}/there\r\n");
    let (base, handle) = mock_http_with(1, move |_, _, _, _| (302, location.clone(), String::new()));
    let grant = crate::grant::Grant::new().own("127.0.0.1", &[port(&base)]).extra("127.0.0.1", &[port(&other)]);
    let to = folder.join("got");
    crate::http_curl::request_scoped(&format!("{base}/here"), &headers, &account, crate::http_curl::Payload::Get { to: &to, max: 100 }, &grant, &Default::default()).unwrap();
    let seen = seen.lock().unwrap();
    assert!(!seen.is_empty() && !seen.contains("x-ticket") && !seen.contains("authorization"), "{seen}");
    handle.join().unwrap();
    other_handle.join().unwrap();
}

// spec: SEC-105
#[test]
fn sec_105_extraheader_goes_to_the_server_alone_and_yields_to_a_header_of_the_answer() {
    let Some(mut f) = fixture("lfs-extra") else { return };
    let config = f.env.folder("home").join("config");
    std::fs::write(&config, "[http]\n\textraheader = X-Gate: person\n").unwrap();
    f.env.git.env.push(("GIT_CONFIG_GLOBAL".into(), config.into_os_string()));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let note = seen.clone();
    let (storage, storage_handle) = mock_http_with(1, move |_, _, headers, _| {
        note.lock().unwrap().push(headers.to_ascii_lowercase());
        (200, String::new(), CONTENT.to_string())
    });
    let note = seen.clone();
    let base = Arc::new(Mutex::new(String::new()));
    let own = base.clone();
    let second = "the second file";
    let (url, handle) = mock_http_with(2, move |_, path, headers, _| {
        note.lock().unwrap().push(headers.to_ascii_lowercase());
        if path.ends_with("/objects/batch") {
            let base = own.lock().unwrap().clone();
            let (a, b) = (pointer(CONTENT), pointer(second));
            let there = format!(r#"{{"download":{{"href":"{storage}/object"}}}}"#);
            let here = format!(r#"{{"download":{{"href":"{base}/object","header":{{"X-Gate":"answer"}}}}}}"#);
            let body = format!(r#"{{"objects":[{{"oid":"{}","size":{},"actions":{there}}},{{"oid":"{}","size":{},"actions":{here}}}]}}"#, a.oid, a.size, b.oid, b.size);
            (200, String::new(), body)
        } else {
            (200, String::new(), second.to_string())
        }
    });
    *base.lock().unwrap() = url.clone();
    f.fetch(signed_at(&url), [wanted(CONTENT, "a.mp3"), wanted(second, "b.mp3")].concat()).unwrap();
    let seen = seen.lock().unwrap();
    // batch, the storage, the server's own action
    assert!(seen[0].contains("x-gate: person"), "{}", seen[0]);
    // the storage is the server's name at another port: neither the login nor the header of the setting
    assert!(!seen[1].contains("x-gate") && !seen[1].contains("authorization"), "{}", seen[1]);
    assert!(seen[0].contains("authorization") && seen[2].contains("authorization"), "{seen:?}");
    assert!(seen[2].contains("x-gate: answer") && !seen[2].contains("x-gate: person"), "{}", seen[2]);
    handle.join().unwrap();
    storage_handle.join().unwrap();
}

/// An https server on this computer with a certificate of its own, for `n` connections. It answers `body` and counts the
/// requests that arrive (none where the certificate is refused). The authority to trust comes with it.
#[cfg(unix)]
fn tls_server(n: usize, body: String) -> (String, String, std::thread::JoinHandle<usize>) {
    use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
    use std::io::{BufRead, BufReader, Read, Write};
    let made = rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_string()]).unwrap();
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(made.signing_key.serialize_der()));
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider).with_safe_default_protocol_versions().unwrap().with_no_client_auth().with_single_cert(vec![made.cert.der().clone()], key).unwrap();
    let config = Arc::new(config);
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("https://127.0.0.1:{}", l.local_addr().unwrap().port());
    let handle = std::thread::spawn(move || {
        let mut asked = 0;
        for _ in 0..n {
            let (socket, _) = crate::test_net::accept(&l).unwrap();
            let mut tls = BufReader::new(rustls::StreamOwned::new(rustls::ServerConnection::new(config.clone()).unwrap(), socket));
            let (mut line, mut length) = (String::new(), 0);
            while tls.read_line(&mut line).is_ok_and(|read| read > 0) && line != "\r\n" {
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap_or(0);
                }
                line.clear();
            }
            if line != "\r\n" {
                continue;
            }
            asked += 1;
            let _ = tls.read_exact(&mut vec![0; length]);
            let answer = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            let _ = tls.get_mut().write_all(answer.as_bytes());
            tls.get_mut().conn.send_close_notify();
            let _ = tls.get_mut().flush();
        }
        asked
    });
    (url, made.cert.pem(), handle)
}

/// A path as a value of a configuration file.
#[cfg(unix)]
fn in_config(path: &Path) -> String {
    format!("\"{}\"", path.display().to_string().replace('\\', "\\\\").replace('"', "\\\""))
}

// spec: SEC-105
#[cfg(unix)]
#[test]
fn sec_105_a_certificate_that_does_not_pass_is_refused_whatever_sslverify_says() {
    let Some(mut f) = fixture("lfs-cert") else { return };
    let home = f.env.folder("home");
    let config = home.join("config");
    f.env.git.env.push(("GIT_CONFIG_GLOBAL".into(), config.clone().into_os_string()));
    f.env.git(&f.vault, &["init", "--quiet"]);
    let off = "[http]\n\tsslVerify = false\n";
    std::fs::write(&config, off).unwrap();
    let (base, pem, handle) = tls_server(2, one(CONTENT, ""));
    let authority = home.join("authority.pem");
    std::fs::write(&authority, pem).unwrap();
    // an authority that only the repository names is not trusted
    f.env.git(&f.vault, &["config", "http.sslCAInfo", authority.to_str().unwrap()]);
    let error = f.send(server_at(&base), wanted(CONTENT, "a.mp3")).unwrap_err();
    assert!(error.contains("unchecked certificate") && error.contains("http.sslCAInfo") && error.contains("(curl error 60)"), "{error}");
    assert_eq!(f.stored(CONTENT), None);
    // the person's own names it: the server works, although the check is switched off in the settings
    std::fs::write(&config, format!("{off}\tsslCAInfo = {}\n", in_config(&authority))).unwrap();
    f.send(server_at(&base), wanted(CONTENT, "a.mp3")).unwrap();
    assert_eq!(handle.join().unwrap(), 1, "the refused connection carried no request");
}

// spec: SEC-105
#[cfg(unix)]
#[test]
fn sec_105_the_client_key_does_not_go_to_a_host_that_the_answer_names() {
    let Some(mut f) = fixture("lfs-client-cert") else { return };
    let home = f.env.folder("home");
    let config = home.join("config");
    f.env.git.env.push(("GIT_CONFIG_GLOBAL".into(), config.clone().into_os_string()));
    let (storage, pem, storage_handle) = tls_server(1, CONTENT.to_string());
    let authority = home.join("authority.pem");
    std::fs::write(&authority, pem).unwrap();
    // no certificate and no key: a request that is given them fails before anything is sent
    let junk = home.join("junk.pem");
    std::fs::write(&junk, "junk").unwrap();
    let (authority, junk) = (in_config(&authority), in_config(&junk));
    std::fs::write(&config, format!("[http]\n\tsslCAInfo = {authority}\n\tsslCert = {junk}\n\tsslKey = {junk}\n")).unwrap();
    let answer = one(CONTENT, &action("download", &format!("{storage}/object")));
    let (base, handle) = mock_http_with(1, move |_, _, _, _| (200, String::new(), answer.clone()));
    f.fetch(server_at(&base), wanted(CONTENT, "a.mp3")).unwrap();
    assert_eq!(f.stored(CONTENT).as_deref(), Some(CONTENT));
    handle.join().unwrap();
    assert_eq!(storage_handle.join().unwrap(), 1);
}

// spec: SEC-105
#[test]
fn sec_105_a_file_address_elsewhere_on_the_local_network_is_refused() {
    let Some(f) = fixture("lfs-local") else { return };
    crate::netguard::ENFORCE.with(|e| e.set(true));
    let answering = |name: &str, href: &str| {
        let answer = one(CONTENT, &action(name, href));
        mock_http_with(1, move |_, _, _, _| (200, String::new(), answer.clone()))
    };
    for (href, host) in [("https://192.168.1.5/object", "192.168.1.5"), ("http://127.0.0.1:1/object", "127.0.0.1:1")] {
        let (base, handle) = answering("download", href);
        let error = f.fetch(server_at(&base), wanted(CONTENT, "a.mp3")).unwrap_err();
        assert!(error.contains("a.mp3") && error.contains(host) && error.contains("SERVE_DIRECT") && error.contains("external_url"), "{error}");
        assert_eq!((f.stored(CONTENT), f.left_over()), (None, 0));
        handle.join().unwrap();
    }
    f.keep(CONTENT, CONTENT);
    let (base, handle) = answering("upload", "https://192.168.1.5/object");
    let error = f.send(server_at(&base), wanted(CONTENT, "a.mp3")).unwrap_err();
    assert!(error.contains("nothing was pushed") && error.contains("192.168.1.5") && error.contains("proxy_download"), "{error}");
    assert_eq!(f.stored(CONTENT).as_deref(), Some(CONTENT), "nothing local is touched");
    // the same words at every run, so a background sync names the problem once
    let (base_again, handle_again) = answering("upload", "https://192.168.1.5/object");
    assert_eq!(f.send(server_at(&base_again), wanted(CONTENT, "a.mp3")).unwrap_err(), error);
    crate::netguard::ENFORCE.with(|e| e.set(false));
    handle.join().unwrap();
    handle_again.join().unwrap();
}

// spec: SEC-105
#[test]
fn sec_105_expired_ssh_headers_are_asked_for_once_more() {
    let Some(mut f) = fixture("lfs-ssh-expired") else { return };
    let ssh = || server::classify("ssh://git@localhost:2222/a/b.git", true).unwrap_or_else(|e| panic!("{e}"));
    if cfg!(windows) {
        // no ssh runs there yet (#1257): the person is told so, and nothing is sent
        assert_eq!(f.send(ssh(), wanted(CONTENT, "a.mp3")).unwrap_err(), crate::git::SSH_WINDOWS);
        return;
    }
    let seen = Arc::new(Mutex::new(Vec::new()));
    let note = seen.clone();
    // the first request of the first run is refused, then every request of the second run
    let (base, handle) = mock_http_with(4, move |_, _, headers, _| {
        let mut seen = note.lock().unwrap();
        seen.push(headers.lines().find(|l| l.to_ascii_lowercase().starts_with("authorization:")).unwrap_or_default().to_string());
        if seen.len() == 2 {
            (200, String::new(), one(CONTENT, ""))
        } else {
            (401, String::new(), String::new())
        }
    });
    let script = f.env.folder("bin").join("fake-ssh");
    // the header holds the number of the process, so each call of ssh gives another one
    crate::test_exec::write_script(&script, &format!("#!/bin/sh\nprintf '{{\"href\":\"{base}\",\"header\":{{\"Authorization\":\"t%s\"}}}}' \"$$\"\n"));
    f.env.git.env.push(("GIT_SSH_COMMAND".into(), format!("'{}'", script.display()).into()));
    let path = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(script.parent().map(Path::to_path_buf).into_iter().chain(std::env::split_paths(&path))).unwrap();
    f.env.git.env.push(("PATH".into(), path));
    f.send(ssh(), wanted(CONTENT, "a.mp3")).unwrap();
    let error = f.send(ssh(), wanted(CONTENT, "a.mp3")).unwrap_err();
    assert!(error.contains("did not accept the login"), "{error}");
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 4);
    assert!(seen[0] != seen[1] && seen[2] != seen[3], "ssh is asked again: {seen:?}");
    handle.join().unwrap();
}

// spec: SEC-105
#[test]
fn sec_105_only_the_files_themselves_may_be_at_another_port_of_the_servers_machine() {
    use super::transfer::action_grant;
    use crate::http_curl::{Origin, Payload};
    let server = crate::grant::Grant::new().own("lfs.lan.example", &[443]).server_alone_is_local("x");
    let storage = Origin::parse("https://lfs.lan.example:9000/o").unwrap();
    let ports = |payload| action_grant(&server, &storage, payload).server_ports_for_file("lfs.lan.example");
    let file = Path::new("object");
    assert_eq!((ports(Payload::Get { to: file, max: 1 }), ports(Payload::Put { from: file }), ports(Payload::Json(""))), (vec![443], vec![443], vec![]));
    assert!(!action_grant(&server, &storage, Payload::Put { from: file }).is_own("lfs.lan.example", 9000));
}

/// Other bytes of the size of [`CONTENT`].
const DAMAGED: &str = "THE bytes of one media file";

// spec: SYNC-250
#[test]
fn sync_250_a_damaged_object_of_the_right_size_is_fetched_once_more() {
    let Some(f) = fixture("lfs-damaged") else { return };
    f.keep(CONTENT, DAMAGED);
    let (base, handle) = lfs_server(2, CONTENT, DOWNLOAD, (200, CONTENT));
    f.fetch(server_at(&base), wanted(CONTENT, "a.mp3")).unwrap();
    assert_eq!((f.stored(CONTENT).as_deref(), f.left_over()), (Some(CONTENT), 0));
    assert_eq!(handle.join().unwrap().len(), 2);
    // undamaged now: a request to this address would fail
    f.fetch(server_at("http://127.0.0.1:1"), wanted(CONTENT, "a.mp3")).unwrap();
}

// spec: SYNC-250
#[test]
fn sync_250_a_damaged_object_stays_when_the_server_cannot_deliver() {
    let Some(f) = fixture("lfs-damaged-stays") else { return };
    f.keep(CONTENT, DAMAGED);
    let (base, handle) = lfs_server(2, CONTENT, DOWNLOAD, (404, ""));
    let error = f.fetch(server_at(&base), wanted(CONTENT, "a.mp3")).unwrap_err();
    assert!(error.contains("a.mp3") && error.contains("404"), "{error}");
    assert_eq!((f.stored(CONTENT).as_deref(), f.left_over()), (Some(DAMAGED), 0));
    handle.join().unwrap();
}

// spec: SYNC-250, SYNC-022
#[test]
fn sync_250_a_damaged_object_is_not_written_for_its_pointer() {
    let env = Env::new("lfs-expand-damaged");
    let vault = env.folder("vault");
    env.git(&vault, &["init", "--quiet"]);
    let p = pointer(CONTENT);
    let text = format!("version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize {}\n", p.oid, p.size).into_bytes();
    let object = object_of(&vault.join(".git").join("lfs").join("objects"), &p);
    std::fs::create_dir_all(object.parent().unwrap()).unwrap();
    std::fs::write(&object, CONTENT).unwrap();
    assert_eq!(expand(&env.git, &vault, text.clone()), CONTENT.as_bytes());
    std::fs::write(&object, DAMAGED).unwrap();
    assert_eq!(expand(&env.git, &vault, text.clone()), text);
}
