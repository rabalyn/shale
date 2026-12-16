//! EXT-135: the address and the login of a sink are the host's: a helper never gets a secret, a request goes only to the origin of the settings,
//! and the login is added by the host.

use super::net::{clean_cookie, is_stored, login_of, origin_of, settings_for_helper, store_secret};
use super::run::{push, Push, RunDirs};
use super::testkit::{decl, launcher, plan_of, plan_with_file, values, Script, Step, ADDON};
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

// spec: EXT-135, XWIKI-011
#[test]
fn ext_135_a_secret_the_keyring_does_not_answer_is_read_from_the_environment_of_the_run_and_the_keyring_wins() {
    use super::net::{net_account, secret_of};
    // the alias of the test sink is `testsink`: SHALE_TESTSINK_<FIELD>
    let sink = decl_named("env-secret");
    std::env::remove_var("SHALE_TESTSINK_PASSWORD");
    std::env::remove_var("SHALE_TESTSINK_COOKIE");
    assert!(secret_of("env-secret-addon", &sink, "password").is_none() && secret_of("env-secret-addon", &sink, "cookie").is_none(), "nothing stored, nothing in the environment");
    std::env::set_var("SHALE_TESTSINK_PASSWORD", "pw-from-env");
    std::env::set_var("SHALE_TESTSINK_COOKIE", "JSESSIONID=from-env");
    assert_eq!(secret_of("env-secret-addon", &sink, "password").unwrap().expose(), "pw-from-env");
    assert_eq!(secret_of("env-secret-addon", &sink, "cookie").unwrap().expose(), "JSESSIONID=from-env");
    // an empty variable is none
    std::env::set_var("SHALE_TESTSINK_PASSWORD", "");
    assert!(secret_of("env-secret-addon", &sink, "password").is_none());
    std::env::set_var("SHALE_TESTSINK_PASSWORD", "pw-from-env");
    // the login of a run accepts it: Basic with the password, the cookie login with the cookie
    let vals = values("https://wiki.example.org");
    assert!(net_account("env-secret-addon", &sink, &vals).is_ok(), "basic with the password of the environment");
    let mut cookie_vals = vals.clone();
    cookie_vals.insert("login".into(), "cookie".into());
    match net_account("env-secret-addon", &sink, &cookie_vals).unwrap().connect.credentials {
        crate::connect::Credentials::Cookie(line) => assert_eq!(line().unwrap().as_str(), "JSESSIONID=from-env", "the cookie login with the cookie of the environment"),
        _ => panic!("the cookie login is a cookie credential"),
    }
    // the keyring wins over the environment, and the environment is written nowhere
    store_secret("env-secret-addon", &sink, "password", "pw-from-keyring").unwrap();
    assert_eq!(secret_of("env-secret-addon", &sink, "password").unwrap().expose(), "pw-from-keyring");
    assert!(!is_stored("env-secret-addon", &sink, "cookie"), "the environment is no stored secret");
    // a sink without an alias reads no variable
    let mut bare = decl_named("env-secret-bare");
    bare.cli_alias = None;
    std::env::set_var("SHALE_TESTSINK_COOKIE", "JSESSIONID=ignored");
    assert!(secret_of("env-secret-addon-bare", &bare, "cookie").is_none());
    std::env::remove_var("SHALE_TESTSINK_PASSWORD");
    std::env::remove_var("SHALE_TESTSINK_COOKIE");
}

// spec: EXT-135
#[test]
fn ext_135_an_address_with_a_password_in_it_is_not_kept() {
    let why = origin_of("https://shale:hunter2@wiki.example.org/").unwrap_err();
    assert!(why.contains("user name or password") && !why.contains("hunter2"), "{why}");
    assert!(origin_of("https://wiki.example.org/path@here").is_ok(), "an @ in the path is no login");
}

// spec: EXT-135, XWIKI-048
#[test]
fn ext_135_a_pasted_cookie_line_with_a_line_break_is_refused_and_is_kept_in_the_keyring_only() {
    assert_eq!(clean_cookie("Cookie: JSESSIONID=abc; other=1").unwrap(), "JSESSIONID=abc; other=1");
    assert_eq!(clean_cookie("JSESSIONID=abc\n  other=1\r\n").unwrap(), "JSESSIONID=abc; other=1", "one per line is the pasted form of a browser's cookie list");
    // a copied `Set-Cookie` line: its attributes are dropped, a repeated name keeps its last value (XWIKI-048)
    assert_eq!(clean_cookie("JSESSIONID=abc; Path=/xwiki; Expires=Wed, 21 Oct 2026 07:28:00 GMT; Max-Age=60; Secure; HttpOnly; SameSite=Lax").unwrap(), "JSESSIONID=abc");
    assert_eq!(clean_cookie("a=1; b=2; a=3; PATH=/; httponly").unwrap(), "a=3; b=2");
    assert!(clean_cookie("Path=/; HttpOnly").is_err(), "attributes alone are no cookie");
    assert!(clean_cookie(&format!("a={}", "x".repeat(3800))).is_err(), "more than 3800 bytes");
    assert!(clean_cookie(&format!("a={}", "x".repeat(3790))).is_ok(), "less is fine");
    assert!(!clean_cookie("a=b\u{7}").unwrap_err().contains("a=b"), "a refusal never repeats the paste");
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
    let (base, server) = crate::http_curl::tests::mock_http_with(1, |_, _, _, _| (200, "XWiki-User: xwiki:XWiki.shale\r\nXWiki-Form-Token: tok123\r\nX-Not-Listed: nope\r\nSet-Cookie: JSESSIONID=secret-session\r\n".into(), "pong".into()));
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
    assert!(!names.iter().any(|n| n.eq_ignore_ascii_case("x-not-listed")), "{names:?}: only the headers the manifest names are passed on");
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

/// A run of the test sink that makes the requests of `script` for the sink `sink_id`, with the plan `plan` of the files of the world `dir`.
fn run_script(sink_id: &str, values: serde_json::Map<String, serde_json::Value>, plan: crate::sinks::plan::Plan, dir: &TestDir, script: Script) -> std::sync::Arc<super::testkit::Seen> {
    let (vault, data) = (dir.join("vault"), dir.join("data"));
    std::fs::create_dir_all(&vault).unwrap();
    let (launcher, seen) = launcher(script);
    let job = Push::new(ADDON, decl_named(sink_id), values, vault, plan, RunDirs::new(&data, ADDON, sink_id));
    let report = push(launcher, job, &Cancel::default(), &|_| {}).unwrap();
    assert_eq!(report.result.outcome, SinkOutcome::Done, "{:?}", report.result);
    seen
}

fn answers(seen: &super::testkit::Seen) -> Vec<Result<(u16, String), String>> {
    seen.http.lock().unwrap().iter().map(|a| a.clone().map(|(s, b, _)| (s, b))).collect()
}

fn with_password(sink_id: &str) {
    store_secret(ADDON, &decl_named(sink_id), "password", "pw-jar").unwrap();
}

fn get(url: String) -> Script {
    Script { http_get: Some(url), ..Script::default() }
}

// spec: EXT-134
#[test]
fn ext_134_a_body_from_input_streams_a_50_mb_copy_and_the_server_counts_every_byte() {
    let size = 50usize << 20;
    let (base, server) = crate::http_curl::tests::mock_http_with(1, |_, _, headers, body| (if headers.contains("Authorization: Basic") { 200 } else { 401 }, String::new(), body.len().to_string()));
    with_password("up-big");
    let dir = TestDir::new("sink-net-upload");
    let plan = plan_with_file(&dir, ("A.md", "a"), "files/big.bin", &vec![0u8; size]);
    let script = Script { steps: vec![Step { method: "POST", url: format!("{base}/upload"), open: Some("files/big.bin".into()), ..Step::default() }], ..Script::default() };
    let seen = run_script("up-big", values(&base), plan, &dir, script);
    assert_eq!(server.join().unwrap(), ["POST /upload"]);
    assert_eq!(answers(&seen), [Ok((200, size.to_string()))], "the server received 50 MB, counted in bytes");
    assert!(seen.errors.lock().unwrap().is_empty());
}

// spec: EXT-134
#[test]
fn ext_134_a_from_input_outside_the_folder_or_of_an_entry_that_was_never_opened_is_refused() {
    let (base, _server) = crate::http_curl::tests::mock_http_with(0, |_, _, _, _| (200, String::new(), String::new()));
    with_password("up-refused");
    let dir = TestDir::new("sink-net-upload-refused");
    let steps = ["../data/secret", "a/b.md", "/etc/passwd", "..", ".hidden", "00000.md", "00099.bin"].map(|name| Step { method: "POST", url: format!("{base}/x"), from_input: Some(name.into()), ..Step::default() });
    let seen = run_script("up-refused", values(&base), plan_of(&dir, &[("A.md", "a")]), &dir, Script { open: Some(vec![]), steps: steps.to_vec(), ..Script::default() });
    let got = answers(&seen);
    assert_eq!(got.len(), 7);
    assert!(got.iter().all(|a| a.is_err()), "{got:?}: not one of them reached the server (it accepts none)");
}

// spec: EXT-134
#[test]
fn ext_134_the_upload_path_is_a_plain_regular_file_that_sink_open_made_and_within_the_cap() {
    use crate::extension::net::NetService;
    use std::sync::Arc;
    let dir = TestDir::new("sink-net-upload-path");
    let (input, other) = (dir.join("in"), dir.join("elsewhere"));
    std::fs::create_dir_all(&input).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(input.join("00000.md"), "12345").unwrap();
    std::fs::write(input.join("00001.md"), "never opened").unwrap();
    std::fs::write(other.join("secret"), "s").unwrap();
    let net = NetService::new();
    assert!(net.upload_path("00000.md").is_err(), "no input folder, no upload");
    net.set_uploads(input.clone(), 5, Arc::new(|name| name == "00000.md" || name == "00002.md"));
    assert_eq!(net.upload_path("00000.md").unwrap(), input.join("00000.md"));
    assert!(net.upload_path("00001.md").is_err(), "a file nobody opened in this run");
    assert!(net.upload_path("00002.md").is_err(), "opened, but not there");
    for climbing in ["../elsewhere/secret", "a/b", "..", ".", "", "/etc/passwd"] {
        assert!(net.upload_path(climbing).is_err(), "{climbing:?}");
    }
    net.set_uploads(input.clone(), 4, Arc::new(|_| true));
    assert!(net.upload_path("00000.md").unwrap_err().message.contains("more than 4 bytes"));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(other.join("secret"), input.join("link")).unwrap();
        net.set_uploads(input.clone(), 100, Arc::new(|_| true));
        assert!(net.upload_path("link").is_err(), "a link is not followed");
    }
}

// spec: EXT-135
#[test]
fn ext_135_the_form_token_flow_works_with_basic_the_token_is_fetched_then_accepted_with_the_same_session() {
    let (base, server) = crate::http_curl::tests::mock_http_with(2, |method, _, headers, _| {
        if method == "GET" {
            (200, "XWiki-Form-Token: tok-1\r\nSet-Cookie: JSESSIONID=sess-A; Path=/; HttpOnly\r\n".into(), "first".into())
        } else if headers.contains("Cookie: JSESSIONID=sess-A") && headers.contains("XWiki-Form-Token: tok-1") && headers.contains("Authorization: Basic") {
            (200, String::new(), "accepted".into())
        } else {
            (403, String::new(), "rejected".into())
        }
    });
    with_password("jar-basic");
    let dir = TestDir::new("sink-net-jar-basic");
    let script = Script { http_get: Some(format!("{base}/rest/")), steps: vec![Step { method: "POST", url: format!("{base}/save"), token_from_previous: true, ..Step::default() }], ..Script::default() };
    let seen = run_script("jar-basic", values(&base), plan_of(&dir, &[("A.md", "a")]), &dir, script);
    assert_eq!(server.join().unwrap(), ["GET /rest/", "POST /save"]);
    assert_eq!(answers(&seen), [Ok((200, "first".into())), Ok((200, "accepted".into()))]);
    // the helper has the token and never the session
    let headers = seen.http.lock().unwrap()[0].clone().unwrap().2;
    assert!(headers.iter().any(|(n, v)| n == "XWiki-Form-Token" && v == "tok-1"));
    assert!(!headers.iter().any(|(n, _)| n.eq_ignore_ascii_case("set-cookie")), "{headers:?}");
    assert!(!format!("{:?}", seen.http.lock().unwrap()).contains("sess-A"));
}

// spec: EXT-135
#[test]
fn ext_135_the_jar_is_empty_in_the_next_run_and_a_cookie_for_another_host_is_ignored() {
    // run 1: the server sets a cookie for itself and one for another domain; the request after it carries the first only
    let (base, server) =
        crate::http_curl::tests::mock_http_with(
            2,
            |method, _, headers, _| {
                if method == "GET" {
                    (200, "Set-Cookie: mine=1; Path=/\r\nSet-Cookie: evil=2; Domain=evil.example\r\n".into(), String::new())
                } else {
                    (200, String::new(), headers.to_string())
                }
            },
        );
    with_password("jar-foreign");
    let dir = TestDir::new("sink-net-jar-foreign");
    let script = Script { http_get: Some(format!("{base}/a")), steps: vec![Step { method: "PUT", url: format!("{base}/b"), ..Step::default() }], ..Script::default() };
    let seen = run_script("jar-foreign", values(&base), plan_of(&dir, &[("A.md", "a")]), &dir, script);
    server.join().unwrap();
    let echoed = answers(&seen)[1].clone().unwrap().1;
    assert!(echoed.contains("Cookie: mine=1") && !echoed.contains("evil"), "{echoed}");
    // run 2 of the same sink: nothing of run 1 is sent
    let (base2, server2) = crate::http_curl::tests::mock_http_with(1, |_, _, headers, _| (200, String::new(), headers.to_string()));
    let seen2 = run_script("jar-foreign", values(&base2), plan_of(&dir, &[("A.md", "a")]), &dir, get(format!("{base2}/a")));
    server2.join().unwrap();
    let echoed2 = answers(&seen2)[0].clone().unwrap().1;
    assert!(!echoed2.to_ascii_lowercase().contains("cookie:"), "{echoed2}");
}

// spec: EXT-135
#[test]
fn ext_135_the_jar_is_kept_apart_from_the_stored_cookie_login_and_both_go_in_one_header() {
    let (base, server) = crate::http_curl::tests::mock_http_with(2, |method, _, headers, _| if method == "GET" { (200, "Set-Cookie: x=jar\r\n".into(), headers.to_string()) } else { (200, String::new(), headers.to_string()) });
    let sink = decl_named("jar-merge");
    store_secret(ADDON, &sink, "cookie", "JSESSIONID=stored").unwrap();
    let mut v = values(&base);
    v.insert("login".into(), "cookie".into());
    let dir = TestDir::new("sink-net-jar-merge");
    let script = Script { http_get: Some(format!("{base}/a")), steps: vec![Step { method: "PUT", url: format!("{base}/b"), ..Step::default() }], ..Script::default() };
    let seen = run_script("jar-merge", v, plan_of(&dir, &[("A.md", "a")]), &dir, script);
    server.join().unwrap();
    let got = answers(&seen);
    let (first, second) = (got[0].clone().unwrap().1, got[1].clone().unwrap().1);
    assert!(first.contains("Cookie: JSESSIONID=stored") && !first.contains("x=jar"), "{first}");
    assert_eq!(second.matches("Cookie:").count(), 1, "{second}");
    assert!(second.contains("Cookie: JSESSIONID=stored; x=jar"), "{second}");
    assert_eq!(crate::secrets::addon_secret(ADDON, "jar-merge", "cookie").unwrap().expose(), "JSESSIONID=stored", "the keyring still holds the login only");
}
