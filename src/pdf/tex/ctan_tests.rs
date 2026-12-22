//! The CTAN download of the template-set import (TEX-006, EXT-273): the redirector is resolved to a
//! mirror, a dead mirror is left for another, a mirror whose archive the helper could not read too,
//! three tries in all. The host only downloads: it never reads the archive. The mirrors and the
//! redirector are pretend web servers on 127.0.0.1; a dead mirror is a port nobody listens on.

#[cfg(unix)]
pub(in crate::pdf::tex) mod mirrors {
    use crate::http_curl::tests::{closed_port, ClosedPort};
    use crate::pdf::tex::ctan::{fetch, Tries};
    use crate::pdf::tex::install::{Handle, MIRROR_TRIES};
    use crate::unpack_tests::{z, zip};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Mutex};
    use test_dir::TestDir;

    pub(in crate::pdf::tex) enum Reply {
        Body(Vec<u8>),
        Redirect(String),
        Status(u16),
    }

    /// A web server that answers every request with `answer(path)`; gives its address and the log of paths asked.
    pub(in crate::pdf::tex) fn serve(answer: impl Fn() -> Reply + Send + 'static) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let asked = Arc::new(Mutex::new(vec![]));
        let log = asked.clone();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let first = String::from_utf8_lossy(&buf[..n]).lines().next().unwrap_or("").to_string();
                log.lock().unwrap().push(first.split_whitespace().nth(1).unwrap_or("").to_string());
                let (head, body) = match answer() {
                    Reply::Body(b) => (format!("HTTP/1.0 200 OK\r\nContent-Length: {}\r\n\r\n", b.len()), b),
                    Reply::Redirect(to) => (format!("HTTP/1.0 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\n\r\n"), vec![]),
                    Reply::Status(code) => (format!("HTTP/1.0 {code} Nope\r\nContent-Length: 0\r\n\r\n"), vec![]),
                };
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        (url, asked)
    }

    pub(in crate::pdf::tex) fn good_zip() -> Vec<u8> {
        zip(&[z("tuda-ci/tudapub.cls", b"% class")])
    }

    /// A mirror with the file.
    pub(in crate::pdf::tex) fn mirror() -> (String, Arc<Mutex<Vec<String>>>) {
        serve(|| Reply::Body(good_zip()))
    }

    /// An address nobody listens on: connecting fails at once. The port is held closed while the
    /// second value lives (a released port could be handed to another test's server, #659).
    fn dead() -> (String, ClosedPort) {
        let held = closed_port();
        (format!("http://127.0.0.1:{}", held.port), held)
    }

    /// A pretend `mirrors.ctan.org`: each request is sent to the next of `mirrors`, in turn.
    pub(in crate::pdf::tex) fn redirector(mirrors: Vec<String>) -> (String, Arc<Mutex<Vec<String>>>) {
        let next = AtomicU32::new(0);
        serve(move || Reply::Redirect(format!("{}/tuda-ci.zip", mirrors[next.fetch_add(1, Ordering::SeqCst) as usize % mirrors.len()])))
    }

    /// A folder for the downloaded `archive`.
    fn dirs(tag: &str) -> TestDir {
        TestDir::new(&format!("ctan-{tag}"))
    }

    fn run(url: &str, tag: &str) -> (Result<String, String>, TestDir) {
        let d = dirs(tag);
        (fetch(&Handle::default(), url, &d.join("archive"), &mut Tries::default()), d)
    }

    fn asked(log: &Arc<Mutex<Vec<String>>>) -> usize {
        log.lock().unwrap().len()
    }

    // spec: TEX-006
    #[test]
    fn a_dead_first_mirror_is_left_for_the_second_which_the_import_uses() {
        let (good, got) = mirror();
        let (dead, _held) = dead();
        let (red, _) = redirector(vec![dead.clone(), good.clone()]);
        let (r, dir) = run(&format!("{red}/macros/tuda-ci.zip"), "second");
        assert_eq!(r, Ok(format!("{good}/tuda-ci.zip")), "the mirror the file came from");
        assert_eq!(std::fs::read(dir.join("archive")).unwrap(), good_zip(), "the archive is downloaded as it is, the host does not unpack it");
        assert_eq!(asked(&got), 1);
    }

    // spec: TEX-006
    #[test]
    fn three_dead_mirrors_give_an_error_that_names_all_three() {
        let ((a, _ha), (b, _hb), (c, _hc)) = (dead(), dead(), dead());
        let (red, asked_red) = redirector(vec![a.clone(), b.clone(), c.clone()]);
        let (r, _) = run(&format!("{red}/x.zip"), "three-dead");
        let e = r.unwrap_err();
        for m in [&a, &b, &c] {
            assert!(e.contains(m.as_str()) && e.contains("could not be connected to"), "{e}");
        }
        assert!(e.contains("3 mirrors"), "{e}");
        assert_eq!(asked(&asked_red), MIRROR_TRIES, "one question per try, no more tries");
    }

    // spec: TEX-006
    #[test]
    fn a_mirror_the_redirector_names_again_is_skipped_but_the_try_counts() {
        let (bad, asked_bad) = serve(|| Reply::Status(404));
        let (red, asked_red) = redirector(vec![bad.clone(), bad.clone(), bad.clone()]);
        let (r, _) = run(&format!("{red}/x.zip"), "again");
        let e = r.unwrap_err();
        assert_eq!(asked(&asked_red), MIRROR_TRIES, "the repeats counted as tries");
        assert_eq!(asked(&asked_bad), 1, "the repeated mirror was not asked again");
        assert!(e.contains("answered with the error 404") && e.contains("named it again"), "{e}");
    }

    // spec: TEX-006
    #[test]
    fn a_redirector_that_cannot_be_reached_fails_at_once() {
        let (dead, _held) = dead();
        let (r, _) = run(&format!("{dead}/x.zip"), "no-redirector");
        let e = r.unwrap_err();
        assert!(e.contains("could not be reached") && !e.contains("mirror"), "{e}");
    }

    // spec: TEX-006
    #[test]
    fn an_address_that_does_not_redirect_is_its_own_mirror_and_is_tried_once() {
        let (bad, asked_bad) = serve(|| Reply::Status(503));
        let (r, _) = run(&format!("{bad}/x.zip"), "direct");
        let e = r.unwrap_err();
        assert!(e.contains("503"), "{e}");
        assert_eq!(asked(&asked_bad), 2, "one question whether it redirects, one download, no second try");
        let (good, _) = mirror();
        let (r, _) = run(&format!("{good}/x.zip"), "direct-ok");
        assert_eq!(r, Ok(format!("{good}/x.zip")));
    }

    // spec: TEX-006, EXT-273, EXT-274
    #[test]
    fn a_mirror_whose_archive_the_helper_cannot_read_is_a_failure_of_that_mirror_and_the_next_one_is_fetched() {
        // the host does not look at what a mirror sends: it is the helper that says the archive is broken
        let (broken, _) = serve(|| Reply::Body(b"PK this is cut off".to_vec()));
        let (good, _) = mirror();
        let (red, _) = redirector(vec![broken.clone(), good.clone()]);
        let d = dirs("broken");
        let url = format!("{red}/x.zip");
        let mut tries = Tries::default();
        let first = fetch(&Handle::default(), &url, &d.join("archive"), &mut tries).unwrap();
        assert_eq!(first, format!("{broken}/tuda-ci.zip"));
        assert_eq!(std::fs::read(d.join("archive")).unwrap(), b"PK this is cut off", "downloaded, not read");
        tries.broken("the zip file is damaged").unwrap();
        let second = fetch(&Handle::default(), &url, &d.join("archive"), &mut tries).unwrap();
        assert_eq!(second, format!("{good}/tuda-ci.zip"));
        assert_eq!(std::fs::read(d.join("archive")).unwrap(), good_zip());
    }

    // spec: TEX-006, EXT-273, EXT-274
    #[test]
    fn mirrors_that_all_send_broken_archives_end_after_the_tries_and_name_every_mirror() {
        let (broken, asked_broken) = serve(|| Reply::Body(b"PK cut".to_vec()));
        let ((other, _), (third, _)) = (serve(|| Reply::Body(b"PK cut".to_vec())), serve(|| Reply::Body(b"PK cut".to_vec())));
        let (red, asked_red) = redirector(vec![broken.clone(), other.clone(), third.clone()]);
        let d = dirs("all-broken");
        let url = format!("{red}/x.zip");
        let mut tries = Tries::default();
        let mut last = Ok(());
        for _ in 0..MIRROR_TRIES {
            fetch(&Handle::default(), &url, &d.join("archive"), &mut tries).unwrap();
            last = tries.broken("the zip file is damaged");
        }
        let e = last.unwrap_err();
        for m in [&broken, &other, &third] {
            assert!(e.contains(m.as_str()) && e.contains("it sent a broken archive"), "{e}");
        }
        assert_eq!((asked(&asked_red), asked(&asked_broken)), (MIRROR_TRIES, 1), "no try beyond the three; the redirector is asked once per try, a mirror once for the file");
        // no try is left: a further fetch fails at once without asking anyone
        assert!(fetch(&Handle::default(), &url, &d.join("archive"), &mut tries).is_err());
        assert_eq!(asked(&asked_red), MIRROR_TRIES);
    }

    // spec: TEX-006, EXT-273, EXT-274
    #[test]
    fn an_address_that_does_not_redirect_has_no_other_mirror_for_a_broken_archive() {
        let (direct, _) = serve(|| Reply::Body(b"PK cut".to_vec()));
        let d = dirs("direct-broken");
        let mut tries = Tries::default();
        fetch(&Handle::default(), &format!("{direct}/x.zip"), &d.join("archive"), &mut tries).unwrap();
        let e = tries.broken("the zip file is damaged").unwrap_err();
        assert_eq!(e, "the archive is broken: the zip file is damaged");
    }
}

// spec: TEX-006
#[test]
fn which_failures_another_mirror_can_fix() {
    use super::ctan::another_mirror_can_help as can;
    assert!(can("the download of u failed: curl: (7) Failed to connect"));
    assert!(can("the download of u failed: curl: (6) Could not resolve host"));
    assert!(can("the download of u failed: curl: (22) The requested URL returned error: 403"));
    assert!(can("the download of u failed: curl: (22) The requested URL returned error: 502"));
    assert!(can("the download took too long and was stopped"));
    assert!(!can("the download of u failed: curl: (22) The requested URL returned error: 400"));
    assert!(!can("the download of u failed: curl: (23) Failure writing output to destination"));
    assert!(!can("cancelled"));
    assert!(!can("could not run curl (x) — is curl installed?"));
}

// spec: TEX-006, SEC-101
#[test]
fn a_hint_after_a_certificate_failure_keeps_the_exit_code_readable_and_77_is_no_mirror_s_fault() {
    use super::ctan::another_mirror_can_help as can;
    use crate::sandbox::policies::etc::with_store_hint;
    // whatever the system says about its certificate store follows the curl text, which `curl_code` still reads
    let sixty = with_store_hint(60, "the download of u failed: curl: (60) SSL certificate problem: unable to get local issuer certificate".into());
    assert!(sixty.starts_with("the download of u failed: curl: (60)") && can(&sixty), "another mirror may have a certificate this computer trusts: {sixty}");
    let seventy_seven = with_store_hint(77, "the download of u failed: curl: (77) error setting certificate file".into());
    assert!(seventy_seven.starts_with("the download of u failed: curl: (77)") && !can(&seventy_seven), "a file this computer cannot read is no mirror's fault: {seventy_seven}");
    assert_eq!(with_store_hint(7, "x curl: (7) refused".into()), "x curl: (7) refused", "no hint for another code");
}
