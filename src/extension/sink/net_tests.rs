//! EXT-135: the address and the login of a sink are the host's: a helper never gets a secret, a request goes only to the origin of the settings,
//! and the login is added by the host.

use super::net::{clean_cookie, is_stored, login_of, origin_of, settings_for_helper, store_secret};
use super::run::{push, Push, RunDirs};
use super::testkit::{decl, launcher, plan_of, values, Script, ADDON};
use crate::busy::Cancel;
use shale_source_protocol::{SinkDecl, SinkLogin, SinkOutcome};
use test_dir::TestDir;

fn decl_named(id: &str) -> SinkDecl {
    SinkDecl { id: id.into(), ..decl() }
}

// spec: EXT-135
#[test]
fn ext_135_a_request_to_another_origin_or_over_plain_http_is_refused() {
    assert_eq!(origin_of("https://wiki.example.org/xwiki/").unwrap(), "https://wiki.example.org");
    assert_eq!(origin_of(" HTTPS://wiki.example.org:8443/a?b#c ").unwrap(), "https://wiki.example.org:8443");
    for local in ["http://localhost:8080", "http://127.0.0.1:1", "http://[::1]:2/x"] {
        assert!(origin_of(local).is_ok(), "{local}: this computer may be reached over plain http");
    }
    for bad in ["http://wiki.example.org", "ftp://wiki.example.org", "wiki.example.org", "", "https://", "https://wiki example", "http://localhost.evil.example"] {
        assert!(origin_of(bad).is_err(), "{bad:?}");
    }
}

// spec: EXT-135
#[test]
fn ext_135_an_address_with_a_password_in_it_is_not_kept() {
    let why = origin_of("https://shale:hunter2@wiki.example.org/").unwrap_err();
    assert!(why.contains("user name or password") && !why.contains("hunter2"), "{why}");
    assert!(origin_of("https://wiki.example.org/path@here").is_ok(), "an @ in the path is no login");
}

// spec: EXT-135
#[test]
fn ext_135_a_pasted_cookie_line_with_a_line_break_is_refused_and_is_kept_in_the_keyring_only() {
    assert_eq!(clean_cookie("Cookie: JSESSIONID=abc; other=1").unwrap(), "JSESSIONID=abc; other=1");
    assert_eq!(clean_cookie("JSESSIONID=abc\n  other=1\r\n").unwrap(), "JSESSIONID=abc; other=1", "one per line is the pasted form of a browser's cookie list");
    for bad in ["", "Cookie:", "nonsense", "a b=c", "a=b\u{7}", "=x", "a=b c"] {
        assert!(clean_cookie(bad).is_err(), "{bad:?}");
    }
    let sink = decl_named("net-store");
    assert!(store_secret(ADDON, &sink, "cookie", "JSESSIONID=a\u{1b}[31m").is_err());
    assert!(!is_stored(ADDON, &sink, "cookie"), "a refused cookie is kept nowhere");
    assert!(store_secret(ADDON, &sink, "url", "x").is_err(), "only a secret field goes to the keyring");
    store_secret(ADDON, &sink, "cookie", "Cookie: JSESSIONID=sess; x=y").unwrap();
    assert_eq!(crate::secrets::addon_secret(ADDON, "net-store", "cookie").unwrap().expose(), "JSESSIONID=sess; x=y");
    // the helper is told only that one is stored
    let for_helper = settings_for_helper(ADDON, &sink, &values("https://wiki.example.org"));
    assert_eq!(for_helper["cookie"], serde_json::json!({"stored": true}));
    assert_eq!(for_helper["password"], serde_json::json!({"stored": false}));
    assert!(!for_helper.to_string().contains("sess"), "{for_helper}");
    assert!(for_helper.get("enabled").is_none() && for_helper["user"] == "shale", "{for_helper}");
}

// spec: EXT-135
#[test]
fn ext_135_the_login_is_the_one_the_settings_choose_among_those_the_manifest_declares() {
    let sink = decl();
    let mut v = values("https://wiki.example.org");
    assert_eq!(login_of(&sink, &v).unwrap(), SinkLogin::Basic);
    v.insert("login".into(), "cookie".into());
    assert_eq!(login_of(&sink, &v).unwrap(), SinkLogin::Cookie);
    v.insert("login".into(), "bearer".into());
    assert!(login_of(&sink, &v).is_err(), "the manifest declares basic and cookie only");
    v.remove("login");
    assert_eq!(login_of(&sink, &v).unwrap(), SinkLogin::Basic, "the first declared is the default");
}

fn run_get(tag: &str, sink_id: &str, values: serde_json::Map<String, serde_json::Value>, url: String) -> (std::sync::Arc<super::testkit::Seen>, TestDir) {
    let dir = TestDir::new(tag);
    let (vault, data) = (dir.join("vault"), dir.join("data"));
    std::fs::create_dir_all(&vault).unwrap();
    let (launcher, seen) = launcher(Script { http_get: Some(url), ..Script::default() });
    let plan = plan_of(&dir, &[("A.md", "a")]);
    let job = Push::new(ADDON, decl_named(sink_id), values, vault, plan, RunDirs::new(&data, ADDON, sink_id));
    let report = push(launcher, job, &Cancel::default(), &|_| {}).unwrap();
    assert_eq!(report.result.outcome, SinkOutcome::Done, "{:?}", report.result);
    (seen, dir)
}

// spec: EXT-135
#[test]
fn ext_135_the_host_adds_basic_and_the_helper_sees_none_of_it_and_set_cookie_is_not_passed_to_it() {
    let (base, server) = crate::http_curl::tests::mock_http_with(1, |_, _, _, _| (200, "XWiki-User: xwiki:XWiki.shale\r\nXWiki-Form-Token: tok123\r\nSet-Cookie: JSESSIONID=secret-session\r\n".into(), "pong".into()));
    let sink = decl_named("net-basic");
    store_secret(ADDON, &sink, "password", "pw-basic-9").unwrap();
    let (seen, _dir) = run_get("sink-net-basic", "net-basic", values(&base), format!("{base}/rest/"));
    let seen_by_server = server.join().unwrap();
    assert_eq!(seen_by_server, ["GET /rest/"]);
    let answer = seen.http.lock().unwrap()[0].clone().unwrap();
    assert_eq!((answer.0, answer.1.as_str()), (200, "pong"));
    let names: Vec<&str> = answer.2.iter().map(|(n, _)| n.as_str()).collect();
    assert!(names.contains(&"XWiki-User") && names.contains(&"XWiki-Form-Token"), "{names:?}: the helper needs both (XWIKI-049, XWIKI-050)");
    assert!(!names.iter().any(|n| n.eq_ignore_ascii_case("set-cookie")), "{names:?}");
    let told = seen.params.lock().unwrap().clone().unwrap();
    assert!(!serde_json::to_string(&told).unwrap().contains("pw-basic-9"), "the helper never got the password");
    assert_eq!(told.settings["password"], serde_json::json!({"stored": true}));
}

// spec: EXT-135
#[test]
fn ext_135_the_host_adds_the_cookie_as_the_cookie_header_and_the_basic_login_as_authorization() {
    let (base, server) = crate::http_curl::tests::mock_http_with(1, |_, _, headers, _| (200, String::new(), headers.to_string()));
    let sink = decl_named("net-cookie");
    store_secret(ADDON, &sink, "cookie", "JSESSIONID=sess-ext135; theme=dark").unwrap();
    let mut v = values(&base);
    v.insert("login".into(), "cookie".into());
    let (seen, _dir) = run_get("sink-net-cookie", "net-cookie", v, format!("{base}/rest/"));
    server.join().unwrap();
    let echoed = seen.http.lock().unwrap()[0].clone().unwrap().1;
    assert!(echoed.contains("Cookie: JSESSIONID=sess-ext135; theme=dark"), "{echoed}");
    assert!(!echoed.to_ascii_lowercase().contains("authorization"), "a cookie login sends no Authorization: {echoed}");
}

// spec: EXT-135
#[test]
fn ext_135_a_request_to_another_host_or_port_gets_no_connection_and_no_login() {
    let sink = decl_named("net-other");
    store_secret(ADDON, &sink, "password", "pw-other").unwrap();
    let (base, _server) = crate::http_curl::tests::mock_http_with(0, |_, _, _, _| (200, String::new(), String::new()));
    // another port on this computer, and another host: both are outside the grant of the typed origin
    for url in ["http://127.0.0.1:1/rest/".to_string(), "https://elsewhere.example/rest/".to_string()] {
        let (seen, _dir) = run_get("sink-net-other", "net-other", values(&base), url.clone());
        let answer = seen.http.lock().unwrap()[0].clone();
        assert!(answer.is_err(), "{url}: {answer:?}");
    }
}
