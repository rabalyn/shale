//! XWIKI-047, XWIKI-049, XWIKI-050: the login by the cookies of a browser session: the header, the form token of a write, the session that is over.
//! The server is a pretend XWiki on this computer (`mock_http_with`); the real one is in `xwiki_env_tests/cookie.rs`.

use super::client::{Client, Kind};
use super::login::EXPIRED;
use super::names::PageRef;
use crate::http_curl::tests::mock_http_with;
use crate::secret::Secret;

const COOKIE: &str = "JSESSIONID=sess-secret-4711; username=ada";
const SIGNED_IN: &str = "XWiki-User: xwiki:XWiki.ada\r\n";
const ROOT_XML: &str = "<xwiki xmlns=\"http://www.xwiki.org\"><version>18.4.8</version></xwiki>";
const PAGE_XML: &str = "<page xmlns=\"http://www.xwiki.org\"><title>t</title><version>2.1</version><author>XWiki.ada</author><modified>2026-12-02T08:00:00Z</modified></page>";

fn client(base: &str) -> Client {
    Client::with_cookie(base, "", Secret::new(COOKIE)).unwrap().without_waiting()
}

fn page() -> PageRef {
    PageRef(vec!["Docs".into(), "A b".into()])
}

/// The answer of `GET /rest/` of a signed-in session, with this form token.
fn root(token: &str) -> (u16, String, String) {
    (200, format!("XWiki-Form-Token: {token}\r\n{SIGNED_IN}"), ROOT_XML.into())
}

// spec: XWIKI-047
#[test]
fn xwiki_047_the_cookie_is_sent_as_a_header_in_place_of_basic_and_is_in_no_debug_output() {
    assert!(Client::with_cookie("http://wiki.example.org", "", Secret::new(COOKIE)).is_err(), "plain http to another computer");
    assert!(Client::with_cookie("https://wiki.example.org", "bad wiki!", Secret::new(COOKIE)).is_err());
    assert!(Client::with_cookie("https://wiki.example.org", "", Secret::default()).is_err(), "no cookie");
    let c = Client::with_cookie("https://wiki.example.org/", "", Secret::new(COOKIE)).unwrap();
    let shown = format!("{c:?}");
    assert!(!shown.contains("sess-secret-4711") && !shown.contains("username=ada") && shown.contains("***"), "{shown}");
    let (base, h) = mock_http_with(1, |_, _, headers, _| {
        let h = headers.to_ascii_lowercase();
        assert!(h.contains(&format!("cookie: {}", COOKIE.to_ascii_lowercase())), "{headers}");
        assert!(!h.contains("authorization"), "no Basic login beside the cookie: {headers}");
        assert!(!h.contains("xwiki-form-token"), "a read carries no form token: {headers}");
        (200, SIGNED_IN.into(), ROOT_XML.into())
    });
    let c = client(&base);
    assert_eq!(c.check().unwrap(), "18.4.8");
    assert_eq!(c.session_user().as_deref(), Some("xwiki:XWiki.ada"));
    assert_eq!(h.join().unwrap(), ["GET /rest/"]);
    // a Basic client names its user the same way (XWIKI-062)
    let (base, _h) = mock_http_with(1, |_, _, _, _| (200, SIGNED_IN.into(), ROOT_XML.into()));
    let basic = Client::new(&base, "", "ada", Secret::new("pw")).unwrap();
    basic.check().unwrap();
    assert_eq!(basic.session_user().as_deref(), Some("xwiki:XWiki.ada"));
}

// spec: XWIKI-050
#[test]
fn xwiki_050_a_session_that_answers_as_a_guest_is_expired_and_no_write_is_sent() {
    // the stock XWiki answers a dead session as a guest who may read: 200 and a version, but no XWiki-User header
    let (base, h) = mock_http_with(1, |_, _, _, _| (200, String::new(), ROOT_XML.into()));
    let e = client(&base).check().unwrap_err();
    assert_eq!((e.kind, e.message.as_str()), (Kind::Session, EXPIRED), "{e}");
    h.join().unwrap();
    // a wiki that does not let a guest read says 401
    let (base, _h) = mock_http_with(1, |_, _, _, _| (401, String::new(), String::new()));
    assert_eq!(client(&base).check().unwrap_err().kind, Kind::Session);
    // a redirect (to a sign-in page) is not followed: it is the end of the session
    let (base, h) = mock_http_with(1, |_, _, _, _| (302, "Location: https://idp.example.org/login\r\n".into(), String::new()));
    let e = client(&base).check().unwrap_err();
    assert_eq!((e.kind, e.message.as_str()), (Kind::Session, EXPIRED), "{e}");
    assert_eq!(h.join().unwrap(), ["GET /rest/"], "nothing was sent to the other server");
    // a write with a session that is over: the form token cannot be had, the write is never sent
    let (base, h) = mock_http_with(2, |method, _, _, _| {
        assert_eq!(method, "GET", "no write goes out");
        (200, String::new(), ROOT_XML.into())
    });
    let c = client(&base);
    let e = c.put_page(&page(), "t", "c", "m", false).unwrap_err();
    assert_eq!((e.kind, e.message.as_str()), (Kind::Session, EXPIRED), "{e}");
    let e = c.put_attachment(&page(), "a.bin", std::path::Path::new("unused")).unwrap_err();
    assert_eq!(e.kind, Kind::Session);
    assert_eq!(h.join().unwrap(), ["GET /rest/", "GET /rest/"]);
    // the words are the ones the person is told to act on
    assert!(EXPIRED.contains("sign in again in the browser") && EXPIRED.contains("paste the new cookie"));
    // a session that ends in the middle of a push: the server answers the write as a guest
    let (base, _h) = mock_http_with(2, |method, _, _, _| if method == "GET" { root("tok-1") } else { (401, String::new(), String::new()) });
    let e = client(&base).put_page(&page(), "t", "c", "m", false).unwrap_err();
    assert_eq!((e.kind, e.message.as_str()), (Kind::Session, EXPIRED), "{e}");
}

// spec: XWIKI-050, XWIKI-041
#[test]
fn xwiki_050_a_push_and_a_dry_run_with_an_expired_session_stop_before_any_page_is_asked_for_and_say_so() {
    use super::plan::{Page, Plan};
    use super::publish::{run, Run};
    let d = test_dir::TestDir::new("xwiki-cookie-expired");
    let plan = Plan { space: "Docs".into(), pages: vec![Page { note: "A.md".into(), page: page(), title: "A".into(), content: "text".into(), attachments: vec![] }], ..Plan::default() };
    for dry_run in [false, true] {
        let (base, h) = mock_http_with(1, |_, _, _, _| (200, String::new(), ROOT_XML.into()));
        let c = client(&base);
        let r = Run { client: &c, root: &d, server: &base, wiki: "xwiki", dry_run, cancel: &crate::busy::Cancel::default(), say: &|_| {} };
        let e = run(&plan, &r).unwrap_err();
        assert_eq!((e.kind, e.message.as_str()), (Kind::Session, EXPIRED));
        assert_eq!(h.join().unwrap(), ["GET /rest/"], "only the check was asked");
        assert!(!d.join(super::publish::STATE_FILE).exists(), "nothing was recorded");
    }
}

// spec: XWIKI-050
#[test]
fn xwiki_050_a_redirect_of_a_page_write_or_an_attachment_upload_is_an_expired_session_and_is_not_followed() {
    let (base, h) = mock_http_with(2, |method, _, _, _| if method == "GET" { root("tok-1") } else { (302, "Location: https://idp.example.org/login\r\n".into(), String::new()) });
    let c = client(&base);
    let d = test_dir::TestDir::new("xwiki-cookie-redirect");
    let file = d.join("a.bin");
    std::fs::write(&file, "BYTES").unwrap();
    let e = c.put_attachment(&page(), "a.bin", &file).unwrap_err();
    assert_eq!((e.kind, e.message.as_str()), (Kind::Session, EXPIRED), "{e}");
    assert_eq!(h.join().unwrap(), ["GET /rest/", "PUT /rest/wikis/xwiki/spaces/Docs/spaces/A%20b/pages/WebHome/attachments/a.bin"]);
    let (base, h) = mock_http_with(2, |method, _, _, _| if method == "GET" { root("tok-1") } else { (302, "Location: /login\r\n".into(), String::new()) });
    let e = client(&base).put_page(&page(), "t", "c", "m", false).unwrap_err();
    assert_eq!(e.kind, Kind::Session, "{e}");
    assert_eq!(h.join().unwrap().len(), 2, "the sign-in page was not asked for");
}

// spec: XWIKI-049
#[test]
fn xwiki_049_a_write_carries_the_form_token_of_an_authenticated_get_and_the_token_is_reused_for_the_run() {
    let (base, h) = mock_http_with(3, |method, path, headers, _| {
        let h = headers.to_ascii_lowercase();
        assert!(h.contains("cookie: jsessionid=sess-secret-4711"), "every request carries the cookie: {headers}");
        match (method, path) {
            ("GET", "/rest/") => {
                assert!(!h.contains("xwiki-form-token"), "{headers}");
                root("tok-1")
            }
            ("PUT", _) => {
                assert!(h.contains("xwiki-form-token: tok-1"), "a write carries the token: {headers}");
                (201, String::new(), PAGE_XML.into())
            }
            _ => panic!("{method} {path}"),
        }
    });
    let c = client(&base);
    // no check before: the first write asks for the token itself, the second reuses it
    c.put_page(&page(), "t", "c", "m", false).unwrap();
    c.put_page(&page(), "t", "c", "m", true).unwrap();
    let seen = h.join().unwrap();
    assert_eq!(seen.iter().filter(|r| r.starts_with("GET")).count(), 1, "{seen:?}");
}

// spec: XWIKI-049
#[test]
fn xwiki_049_a_form_token_that_is_refused_is_asked_for_again_once_and_an_attachment_carries_it_too() {
    let n = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = n.clone();
    let (base, h) = mock_http_with(5, move |method, _, headers, _| {
        let h = headers.to_ascii_lowercase();
        let k = count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        match (k, method) {
            (0, "GET") => root("tok-old"),
            (1, "PUT") => {
                assert!(h.contains("xwiki-form-token: tok-old"), "{headers}");
                (403, String::new(), String::new())
            }
            (2, "GET") => root("tok-new"),
            (3, "PUT") => {
                assert!(h.contains("xwiki-form-token: tok-new"), "{headers}");
                (201, String::new(), PAGE_XML.into())
            }
            (4, "PUT") => {
                assert!(h.contains("xwiki-form-token: tok-new") && h.contains("cookie: jsessionid=sess-secret-4711"), "the attachment carries both: {headers}");
                (201, String::new(), String::new())
            }
            _ => panic!("{k} {method}"),
        }
    });
    let c = client(&base);
    c.put_page(&page(), "t", "c", "m", false).unwrap();
    let d = test_dir::TestDir::new("xwiki-client-cookie-attach");
    let file = d.join("a.bin");
    std::fs::write(&file, "BYTES").unwrap();
    c.put_attachment(&page(), "a.bin", &file).unwrap();
    assert_eq!(h.join().unwrap().len(), 5);
    // a 403 that stays is said in words, with the form token among the possible reasons
    let (base, h) = mock_http_with(4, |method, _, _, _| if method == "GET" { root("tok-1") } else { (403, String::new(), String::new()) });
    let e = client(&base).put_page(&page(), "t", "c", "m", false).unwrap_err();
    assert_eq!(e.kind, Kind::Login);
    assert!(e.message.contains("403") && e.message.contains("form token"), "{e}");
    assert_eq!(h.join().unwrap().len(), 4, "the token is asked for again once, not again and again");
}

// spec: XWIKI-049, XWIKI-063
#[test]
fn xwiki_049_a_delete_of_an_attachment_carries_the_cookie_and_the_form_token_and_a_403_is_the_attachments_alone() {
    let n = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = n.clone();
    let (base, h) = mock_http_with(5, move |method, path, headers, body| {
        let h = headers.to_ascii_lowercase();
        let k = count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        match (k, method) {
            (0, "GET") | (3, "GET") => root("tok-1"),
            (1, "DELETE") | (2, "DELETE") | (4, "DELETE") => {
                assert!(h.contains("xwiki-form-token: tok-1") && h.contains("cookie: jsessionid=sess-secret-4711"), "the delete carries both: {headers}");
                assert!(path.ends_with("/attachments/a.bin") && body.is_empty(), "{path}");
                (if k == 1 { 204 } else { 403 }, String::new(), String::new())
            }
            _ => panic!("{k} {method}"),
        }
    });
    let c = client(&base);
    c.delete_attachment(&page(), "a.bin").unwrap();
    // refused: the token is asked for once more (as for any write), and when it is refused again that is no right to delete, said for this one file
    let e = c.delete_attachment(&page(), "a.bin").unwrap_err();
    assert_eq!(e.kind, Kind::Page, "{e}");
    assert!(e.message.contains("403"), "{e}");
    assert_eq!(h.join().unwrap().len(), 5);
}
