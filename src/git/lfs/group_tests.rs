//! SYNC-250 and SEC-105: many files by one run of curl, against pretend LFS servers that keep their connections.

use super::transfer::Wanted;
use super::transfer_tests::{fixture, pointer, server_at, signed_at, wanted, Fixture, SIGNED};
use crate::http_curl::GROUP_RUNS;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
struct Request {
    method: String,
    path: String,
    /// the header lines, lower case
    headers: String,
    body: String,
}

struct Reply {
    status: u16,
    headers: String,
    body: String,
    /// the `Content-Length` that is claimed; more than the body has cuts the answer off
    length: usize,
}

fn reply(status: u16, body: &str) -> Option<Reply> {
    Some(Reply { status, headers: String::new(), body: body.to_string(), length: body.len() })
}

struct Pretend {
    url: String,
    seen: Arc<Mutex<Vec<Request>>>,
    connections: Arc<AtomicUsize>,
}

impl Pretend {
    fn count(&self, path: &str) -> usize {
        self.seen.lock().unwrap().iter().filter(|r| r.path == path).count()
    }

    fn requests(&self, path: &str) -> Vec<Request> {
        self.seen.lock().unwrap().iter().filter(|r| r.path == path).cloned().collect()
    }
}

/// Answer the requests of one connection until it ends; `None` of `handler` closes it without an answer.
fn serve(stream: std::net::TcpStream, base: &str, seen: &Mutex<Vec<Request>>, handler: &dyn Fn(&str, &Request) -> Option<Reply>) {
    let Ok(read) = stream.try_clone() else { return };
    let (mut read, mut write) = (BufReader::new(read), stream);
    loop {
        let mut first = String::new();
        if read.read_line(&mut first).map_or(true, |n| n == 0) {
            return;
        }
        let (mut headers, mut length) = (String::new(), 0);
        loop {
            let mut line = String::new();
            if read.read_line(&mut line).map_or(true, |n| n == 0) {
                return;
            }
            if line.trim().is_empty() {
                break;
            }
            let line = line.to_ascii_lowercase();
            if let Some(v) = line.strip_prefix("content-length:") {
                length = v.trim().parse().unwrap_or(0);
            }
            headers.push_str(&line);
        }
        let mut body = vec![0u8; length];
        if read.read_exact(&mut body).is_err() {
            return;
        }
        let mut parts = first.split_whitespace().map(str::to_string);
        let (method, path) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
        let request = Request { method, path, headers, body: String::from_utf8_lossy(&body).into_owned() };
        seen.lock().unwrap().push(request.clone());
        let Some(r) = handler(base, &request) else { return };
        let text = format!("HTTP/1.1 {} X\r\nContent-Length: {}\r\n{}\r\n{}", r.status, r.length, r.headers, r.body);
        if write.write_all(text.as_bytes()).is_err() || r.length != r.body.len() {
            return;
        }
    }
}

fn pretend(handler: impl Fn(&str, &Request) -> Option<Reply> + Send + Sync + 'static) -> Pretend {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let server = Pretend { url: url.clone(), seen: Arc::default(), connections: Arc::default() };
    let (seen, connections, handler) = (server.seen.clone(), server.connections.clone(), Arc::new(handler));
    std::thread::spawn(move || {
        while let Ok((stream, _)) = crate::test_net::accept(&listener) {
            connections.fetch_add(1, Ordering::SeqCst);
            let (url, seen, handler) = (url.clone(), seen.clone(), handler.clone());
            std::thread::spawn(move || serve(stream, &url, &seen, &*handler));
        }
    });
    server
}

fn content(i: usize) -> String {
    format!("the bytes of media file {i:02}")
}

fn files(n: usize) -> Vec<Wanted> {
    (0..n).flat_map(|i| wanted(&content(i), &format!("file {i}"))).collect()
}

/// The batch answer for the files that were asked for, with the actions that `actions` gives for the number of each.
fn batch(request: &Request, actions: &dyn Fn(usize) -> Value) -> Option<Reply> {
    let asked: Value = serde_json::from_str(&request.body).unwrap();
    let objects: Vec<Value> = asked["objects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| {
            let i = (0..100).find(|&i| o["oid"] == pointer(&content(i)).oid).unwrap();
            json!({"oid": o["oid"], "size": o["size"], "actions": actions(i)})
        })
        .collect();
    reply(200, &json!({ "objects": objects }).to_string())
}

fn number(path: &str) -> usize {
    path.rsplit('/').next().and_then(|n| n.parse().ok()).unwrap()
}

fn download(base: &str, i: usize) -> Value {
    json!({"download": {"href": format!("{base}/o/{i}")}})
}

fn runs() -> usize {
    GROUP_RUNS.with(std::cell::Cell::get)
}

/// Every run of curl started on this thread, grouped or not.
fn every_run() -> usize {
    crate::http_curl::CURL_RUNS.with(std::cell::Cell::get)
}

/// The files of `0..n` that are whole in the store; a file with other bytes fails the test.
fn stored(f: &Fixture, n: usize) -> Vec<usize> {
    (0..n).filter(|&i| f.stored(&content(i)).inspect(|held| assert_eq!(*held, content(i))).is_some()).collect()
}

// spec: SYNC-250
#[test]
fn sync_250_small_downloads_go_by_one_run_of_curl_over_a_few_connections() {
    let Some(f) = fixture("lfs-group") else { return };
    let server = pretend(|base, r| if r.path.ends_with("/objects/batch") { batch(r, &|i| download(base, i)) } else { reply(200, &content(number(&r.path))) });
    let before = runs();
    f.fetch(server_at(&server.url), files(20)).unwrap();
    assert_eq!(runs() - before, 1);
    assert_eq!(server.seen.lock().unwrap().len(), 21, "the batch request and one request a file");
    // the batch request has a run of its own
    let connections = server.connections.load(Ordering::SeqCst);
    assert!(connections <= 1 + crate::netlimits::MAX_CONNECTIONS, "{connections}");
    assert_eq!((stored(&f, 20).len(), f.left_over()), (20, 0));
}

// spec: SEC-105
#[test]
fn sec_105_each_file_of_a_group_has_its_own_headers_and_the_login_stays_at_the_server() {
    let Some(mut f) = fixture("lfs-group-headers") else { return };
    let config = f.env.folder("home").join("config");
    std::fs::write(&config, "[http]\n\textraheader = X-Gate: person\n").unwrap();
    f.env.git.env.push(("GIT_CONFIG_GLOBAL".into(), config.into_os_string()));
    let storage = pretend(|_, r| reply(200, &content(number(&r.path))));
    let there = storage.url.clone();
    let server = pretend(move |base, r| {
        if !r.path.ends_with("/objects/batch") {
            return reply(200, &content(number(&r.path)));
        }
        batch(r, &|i| {
            let at = if i < 2 { base } else { there.as_str() };
            let mut header = json!({"X-Ticket": format!("t{i}")});
            if i == 1 {
                header["Authorization"] = json!("Token own");
            }
            json!({"download": {"href": format!("{at}/o/{i}"), "header": header}})
        })
    });
    let before = runs();
    f.fetch(signed_at(&server.url), files(4)).unwrap();
    assert_eq!(runs() - before, 2, "a run for each server");
    for i in 0..4 {
        let seen = if i < 2 { &server } else { &storage }.requests(&format!("/o/{i}"));
        let [request] = seen.as_slice() else { panic!("file {i} asked for {} times", seen.len()) };
        let h = &request.headers;
        assert!(h.contains(&format!("x-ticket: t{i}\r\n")) && h.matches("x-ticket").count() == 1, "{h}");
        assert_eq!(h.contains("x-gate: person"), i < 2, "{h}");
        match i {
            0 => assert!(h.contains(SIGNED), "{h}"),
            1 => assert!(h.contains("authorization: token own") && h.matches("authorization").count() == 1, "{h}"),
            _ => assert!(!h.contains("authorization"), "{h}"),
        }
    }
}

// spec: SYNC-250
#[test]
fn sync_250_a_file_that_fails_in_a_group_goes_the_single_way() {
    let Some(f) = fixture("lfs-group-fails") else { return };
    let server = pretend(|base, r| {
        if r.path.ends_with("/objects/batch") {
            return batch(r, &|i| download(base, i));
        }
        let i = number(&r.path);
        let whole = content(i);
        match (i, r.path.starts_with("/o/")) {
            (2, _) => reply(404, "gone"),
            (3, _) => reply(200, &whole.to_uppercase()),
            (4, _) => Some(Reply { status: 200, headers: String::new(), body: whole[..4].to_string(), length: whole.len() }),
            (5, true) => Some(Reply { status: 302, headers: "Location: /there/5\r\n".into(), body: String::new(), length: 0 }),
            (6, _) => reply(200, &format!("{whole} and more")),
            _ => reply(200, &whole),
        }
    });
    let before = runs();
    let error = f.fetch(server_at(&server.url), files(7)).unwrap_err();
    assert!(error.contains("file 2") && error.contains("404"), "{error}");
    assert_eq!(runs() - before, 1);
    assert_eq!(stored(&f, 7), [0, 1, 5]);
    assert_eq!(f.left_over(), 0);
    assert_eq!([0, 1, 2, 3, 5, 6].map(|i| server.count(&format!("/o/{i}"))), [1, 1, 2, 2, 2, 2]);
    assert!(server.count("/o/4") >= 2);
    assert_eq!(server.count("/there/5"), 1);
}

// spec: SYNC-250
#[test]
fn sync_250_a_server_that_dies_in_a_group_leaves_only_whole_files_and_the_next_fetch_asks_for_the_rest() {
    let Some(f) = fixture("lfs-group-dies") else { return };
    let left = Arc::new(AtomicUsize::new(5));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (budget, note) = (left.clone(), asked.clone());
    let server = pretend(move |base, r| {
        if r.path.ends_with("/objects/batch") {
            note.lock().unwrap().push(serde_json::from_str::<Value>(&r.body).unwrap()["objects"].as_array().unwrap().len());
            return batch(r, &|i| download(base, i));
        }
        budget.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)).ok()?;
        reply(200, &content(number(&r.path)))
    });
    let error = f.fetch(server_at(&server.url), files(12)).unwrap_err();
    assert!(error.contains("was not downloaded"), "{error}");
    assert_eq!((stored(&f, 12).len(), f.left_over()), (5, 0));
    left.store(100, Ordering::SeqCst);
    f.fetch(server_at(&server.url), files(12)).unwrap();
    assert_eq!(*asked.lock().unwrap(), [12, 7]);
    assert_eq!((stored(&f, 12).len(), f.left_over()), (12, 0));
}

/// A server of uploads with a `verify` for each file; the file `refused` is not taken, and the answer says it was.
fn uploads(refused: Option<usize>) -> Pretend {
    pretend(move |base, r| {
        if r.path.ends_with("/objects/batch") {
            return batch(r, &|i| json!({"upload": {"href": format!("{base}/o/{i}")}, "verify": {"href": format!("{base}/verify/{i}")}}));
        }
        match refused {
            Some(i) if r.path == format!("/o/{i}") => reply(500, &format!("\n__SHALE__{i} {i} 200 0 0 {}\n", content(i).len())),
            _ => reply(200, ""),
        }
    })
}

// spec: SYNC-250
#[test]
fn sync_250_uploads_go_by_one_run_and_each_is_confirmed_and_a_refused_one_stops_the_push() {
    let Some(f) = fixture("lfs-group-up") else { return };
    for i in 0..4 {
        f.keep(&content(i), &content(i));
    }
    let server = uploads(None);
    let (before, all) = (runs(), every_run());
    f.send(server_at(&server.url), files(4)).unwrap();
    assert_eq!(runs() - before, 2, "the uploads, then the confirmations");
    assert_eq!(every_run() - all, 3, "the batch request and the two, and no file or confirmation on its own");
    for i in 0..4 {
        let put = server.requests(&format!("/o/{i}"));
        assert!(put.len() == 1 && put[0].method == "PUT" && put[0].body == content(i), "file {i}");
        let asked = server.requests(&format!("/verify/{i}"));
        let [confirmation] = asked.as_slice() else { panic!("file {i} confirmed {} times", asked.len()) };
        let body: Value = serde_json::from_str(&confirmation.body).unwrap();
        assert_eq!((confirmation.method.as_str(), body), ("POST", json!({"oid": pointer(&content(i)).oid, "size": content(i).len()})));
    }
    let server = uploads(Some(2));
    let error = f.send(server_at(&server.url), files(4)).unwrap_err();
    assert!(error.contains("file 2") && error.contains("nothing was pushed") && error.contains("500"), "{error}");
    assert_eq!(server.count("/o/2"), 2, "in the run and on its own");
    assert_eq!([0, 1, 2, 3].map(|i| server.count(&format!("/verify/{i}"))), [1, 1, 0, 1], "what went is confirmed");
}

// spec: SYNC-250, SEC-105
#[test]
fn sync_250_a_confirmation_that_is_not_done_in_the_run_is_asked_again_alone_and_stops_the_push() {
    let Some(f) = fixture("lfs-group-verify") else { return };
    for i in 0..4 {
        f.keep(&content(i), &content(i));
    }
    // a redirect that makes a GET of the confirmation: its 200 must not pass for "done"
    for (status, why) in [(500, "500"), (303, "turned the request into another one")] {
        let server = pretend(move |base, r| {
            if r.path.ends_with("/objects/batch") {
                return batch(r, &|i| json!({"upload": {"href": format!("{base}/o/{i}")}, "verify": {"href": format!("{base}/verify/{i}")}}));
            }
            match r.path.as_str() {
                "/verify/2" => Some(Reply { status, headers: "Location: /there\r\n".into(), body: String::new(), length: 0 }),
                _ => reply(200, ""),
            }
        });
        let error = f.send(server_at(&server.url), files(4)).unwrap_err();
        assert!(["file 2", "nothing was pushed", "did not confirm", why].iter().all(|w| error.contains(w)), "{status}: {error}");
        assert_eq!([0, 1, 2, 3].map(|i| server.count(&format!("/verify/{i}"))), [1, 1, 2, 1], "{status}");
        assert_eq!(server.count("/there"), 0);
    }
}

// spec: SEC-105
#[test]
fn sec_105_each_confirmation_of_a_group_has_its_own_headers_and_the_login_stays_at_the_server() {
    let Some(mut f) = fixture("lfs-group-verify-headers") else { return };
    let config = f.env.folder("home").join("config");
    std::fs::write(&config, "[http]\n\textraheader = X-Gate: person\n").unwrap();
    f.env.git.env.push(("GIT_CONFIG_GLOBAL".into(), config.into_os_string()));
    for i in 0..4 {
        f.keep(&content(i), &content(i));
    }
    let other = pretend(|_, _| reply(200, ""));
    let there = other.url.clone();
    let server = pretend(move |base, r| {
        if !r.path.ends_with("/objects/batch") {
            return reply(200, "");
        }
        batch(r, &|i| {
            let at = if i < 2 { base } else { there.as_str() };
            let mut header = json!({"X-Ticket": format!("t{i}")});
            if i == 1 {
                header["Authorization"] = json!("Token own");
            }
            json!({"upload": {"href": format!("{base}/o/{i}")}, "verify": {"href": format!("{at}/verify/{i}"), "header": header}})
        })
    });
    let before = runs();
    f.send(signed_at(&server.url), files(4)).unwrap();
    assert_eq!(runs() - before, 3, "the uploads, then a run of confirmations for each server");
    for i in 0..4 {
        let seen = if i < 2 { &server } else { &other }.requests(&format!("/verify/{i}"));
        let [request] = seen.as_slice() else { panic!("file {i} confirmed {} times", seen.len()) };
        let h = &request.headers;
        assert!(h.contains(&format!("x-ticket: t{i}\r\n")) && h.matches("x-ticket").count() == 1, "{h}");
        assert!(h.contains("content-type: application/vnd.git-lfs+json") && h.contains("accept: application/vnd.git-lfs+json"), "{h}");
        assert_eq!(h.contains("x-gate: person"), i < 2, "{h}");
        match i {
            0 => assert!(h.contains(SIGNED), "{h}"),
            1 => assert!(h.contains("authorization: token own") && h.matches("authorization").count() == 1, "{h}"),
            _ => assert!(!h.contains("authorization"), "{h}"),
        }
    }
}

// spec: SEC-105
#[test]
fn sec_105_no_run_of_curl_confirms_at_another_port_of_the_servers_machine() {
    let Some(f) = fixture("lfs-group-verify-port") else { return };
    for i in 0..2 {
        f.keep(&content(i), &content(i));
    }
    let server = pretend(|base, r| {
        if r.path.ends_with("/objects/batch") {
            return batch(r, &|i| json!({"upload": {"href": format!("{base}/o/{i}")}, "verify": {"href": format!("http://127.0.0.1:1/verify/{i}")}}));
        }
        reply(200, "")
    });
    crate::netguard::ENFORCE.with(|e| e.set(true));
    let before = runs();
    let error = f.send(server_at(&server.url), files(2)).unwrap_err();
    crate::netguard::ENFORCE.with(|e| e.set(false));
    assert!(["file 0", "did not confirm", "127.0.0.1:1"].iter().all(|w| error.contains(w)), "{error}");
    assert_eq!(runs() - before, 1, "the run of the uploads alone");
    assert_eq!([0, 1].map(|i| server.count(&format!("/o/{i}"))), [1, 1]);
}

// spec: SEC-105
#[test]
fn sec_105_no_run_of_curl_starts_for_another_machine_of_the_local_network() {
    let Some(f) = fixture("lfs-group-local") else { return };
    for i in 0..2 {
        f.keep(&content(i), &content(i));
    }
    let server = pretend(|_, r| batch(r, &|i| json!({"download": {"href": format!("https://192.168.1.5/o/{i}")}, "upload": {"href": format!("https://192.168.1.5/o/{i}")}})));
    let empty = fixture("lfs-group-local-down").unwrap();
    crate::netguard::ENFORCE.with(|e| e.set(true));
    let before = runs();
    let down = empty.fetch(server_at(&server.url), files(2)).unwrap_err();
    let up = f.send(server_at(&server.url), files(2)).unwrap_err();
    crate::netguard::ENFORCE.with(|e| e.set(false));
    for why in [&down, &up] {
        assert!(why.contains("192.168.1.5") && why.contains("not the server itself"), "{down}\n{up}");
    }
    assert_eq!(runs() - before, 0);
    assert!(stored(&empty, 2).is_empty());
}
