//! The login by the cookies of a browser session against the real stock XWiki of `tests/xwiki-env/` (XWIKI-047 to XWIKI-052, EXT-141): the session cookie
//! is got as a browser gets it, by posting XWiki's own login form; the check names the user, a push with the cookie makes pages with the form
//! token, and a cookie that is no session, or one that was logged out, is reported as expired before any write.
//! Run with the filter `xwiki_env` (the parent module's).

use super::{account, call, Rig, ADMIN, PORT, USER};
use crate::extension::sink::net::clean_cookie;
use crate::secret::Secret;
use shale_addon_xwiki::names::PageRef;
use std::io::Write;
use std::process::Stdio;

const SPACE: &str = "ShaleEnvCookie";

fn url() -> String {
    format!("http://127.0.0.1:{PORT}")
}

/// The cookies a browser has after signing in to the XWiki with its login form (`j_rememberme` adds the remember-me cookies): the pairs of the
/// `Set-Cookie` headers of the answer, as one cleaned cookie line. The form is posted by curl with the account on its standard input.
pub(super) fn browser_cookies(who: (&str, &str), remember: bool) -> String {
    let form = format!("j_username={}&j_password={}{}", who.0, who.1, if remember { "&j_rememberme=true" } else { "" });
    let config = format!("url = \"{}/bin/loginsubmit/XWiki/XWikiLogin\"\ndata = \"{form}\"\n", url());
    let mut curl = crate::program::unconfined("curl", crate::program::Why::TestOnly).args(["-q", "-s", "-D", "-", "-o", "/dev/null", "-K", "-"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("curl runs");
    curl.stdin.take().unwrap().write_all(config.as_bytes()).unwrap();
    let out = curl.wait_with_output().unwrap();
    let headers = String::from_utf8_lossy(&out.stdout).into_owned();
    let pairs: Vec<&str> = headers
        .lines()
        .filter_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie")).map(|(_, v)| v.trim()))
        .filter_map(|v| v.split(';').next())
        .filter(|p| p.split_once('=').is_some_and(|(_, value)| !value.is_empty() && value != "deleted"))
        .collect();
    assert!(pairs.iter().any(|p| p.starts_with("JSESSIONID=")), "the login form answered no session: {headers}\nStart the environment first: tests/xwiki-env/xwiki-env.sh up");
    clean_cookie(&pairs.join("; ")).unwrap()
}

fn clean(space: &str, notes: &[&str]) {
    let admin = account(ADMIN);
    for n in notes.iter().map(|n| std::iter::once(space.to_string()).chain(std::iter::once(n.to_string())).collect::<Vec<_>>()).chain(std::iter::once(vec![space.to_string()])) {
        call(&admin, "DELETE", &format!("/wikis/xwiki{}", PageRef(n).rest_path()), "");
    }
}

fn status_of(reference: &[&str]) -> u16 {
    call(&account(USER), "GET", &format!("/wikis/xwiki{}", PageRef(reference.iter().map(|s| s.to_string()).collect()).rest_path()), "").status
}

// spec: XWIKI-047, XWIKI-049, XWIKI-050, XWIKI-052
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_052_a_real_session_cookie_is_checked_names_its_user_and_pushes_pages_with_the_form_token() {
    crate::env_lock::hold(); // the machine-wide lock of the podman stacks (DEV-034)
    let space = format!("{SPACE}Push");
    clean(&space, &["Guide"]);
    let cookies = browser_cookies(USER, true);
    let rig = Rig::new("cookie-push", &space, "cookie", "", &[("Guide.md", b"# The guide\n\nSome **text**.\n")]);
    rig.secret("cookie", &cookies);
    // the check says who is signed in
    let said = rig.check().unwrap();
    assert_eq!(said, format!("XWiki 18.4.8 answers at {}, signed in as XWiki.shale. The target {space} does not exist yet: its pages are made on the way", url()));
    // the push with the cookie: a page is made (a write: with the form token), the second push sends nothing
    let o = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&o, "created"), Rig::count(&o, "refused"), Rig::count(&o, "failed")), (1, 0, 0), "{}", o.text);
    assert_eq!(status_of(&[&space, "Guide"]), 200);
    let again = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&again, "unchanged"), Rig::count(&again, "created"), Rig::count(&again, "changed")), (1, 0, 0), "{}", again.text);
    // the author of the page is the user of the session
    let page = call(&account(USER), "GET", &format!("/wikis/xwiki{}", PageRef(vec![space.clone(), "Guide".into()]).rest_path()), "");
    assert!(page.body.contains("<author>XWiki.shale</author>"), "{}", page.body);
    clean(&space, &["Guide"]);
}

// spec: XWIKI-049, XWIKI-052
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_049_the_form_token_is_given_to_a_signed_in_session_and_a_guest_and_the_client_writes_with_it() {
    crate::env_lock::hold();
    let space = format!("{SPACE}Token");
    clean(&space, &["A", "B"]);
    let cookies = browser_cookies(USER, false);
    let cookie = format!("Cookie: {cookies}");
    let path = format!("{}/rest/wikis/xwiki{}", url(), PageRef(vec![space.clone(), "A".into()]).rest_path());
    let none = crate::http_curl::Account { url: String::new(), username: String::new(), password: Secret::default() };
    let body = "<page xmlns=\"http://www.xwiki.org\"><title>A</title><syntax>xwiki/2.1</syntax><content>text</content></page>";
    let headers = |extra: &str| vec!["Content-Type: application/xml", "Accept: application/xml", cookie.as_str(), extra].into_iter().filter(|h| !h.is_empty()).map(String::from).collect::<Vec<_>>();
    let put = |extra: &str| {
        let owned = headers(extra);
        let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
        crate::http_curl::request_bytes("PUT", &path, &refs, body, &none, 1 << 20).unwrap().status
    };
    // the token of an authenticated read
    let read = crate::http_curl::request_bytes("GET", &format!("{}/rest/", url()), &[cookie.as_str()], "", &none, 1 << 20).unwrap();
    let token = x_header(&read, "XWiki-Form-Token").expect("an authenticated read answers an XWiki-Form-Token");
    assert!(x_header(&read, "XWiki-User").is_some_and(|u| u.ends_with("XWiki.shale")));
    // observed on 18.4.8 (XWIKI-049): the REST API does not enforce the form token for a cookie session, so a write without one or with a
    // wrong one goes through too; Shale sends the token it was given all the same (a server or a configuration may enforce it)
    assert_eq!(put(""), 201, "a write with the cookie and no form token");
    assert_eq!(put("XWiki-Form-Token: not-the-token"), 202, "a write with a wrong form token");
    assert_eq!(put(&format!("XWiki-Form-Token: {token}")), 202);
    // a guest is a read-only visitor of this wiki: it is given a form token too, but no XWiki-User header, and its write is refused
    let guest = crate::http_curl::request_bytes("GET", &format!("{}/rest/", url()), &[], "", &none, 1 << 20).unwrap();
    assert!(x_header(&guest, "XWiki-User").is_none(), "a guest has no XWiki-User header: {guest:?}");
    let gtoken = x_header(&guest, "XWiki-Form-Token").expect("a guest is given a form token too");
    let refused = crate::http_curl::request_bytes("PUT", &path, &["Content-Type: application/xml", format!("XWiki-Form-Token: {gtoken}").as_str()], body, &none, 1 << 20).unwrap();
    assert_eq!(refused.status, 401, "a guest's write is refused");
    // and the add-on makes a page with its own token
    let rig = Rig::new("cookie-token", &space, "cookie", "", &[("B.md", b"text\n")]);
    rig.secret("cookie", &cookies);
    let o = rig.publish(&[]).unwrap();
    assert_eq!(Rig::count(&o, "created"), 1, "{}", o.text);
    assert_eq!(status_of(&[&space, "B"]), 200);
    clean(&space, &["A", "B"]);
}

// spec: XWIKI-050, XWIKI-012, XWIKI-052, EXT-137
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_050_a_cookie_that_is_no_session_and_one_that_was_logged_out_are_expired_before_any_write() {
    crate::env_lock::hold();
    let space = format!("{SPACE}Expired");
    clean(&space, &["Guide"]);
    let rig = Rig::new("cookie-expired", &space, "cookie", "", &[("Guide.md", b"Some text.\n")]);
    let expired = |rig: &Rig| {
        let f = rig.publish(&[]).unwrap_err();
        assert_eq!(f.exit, crate::cli::exit::Exit::SignIn, "{}", f.message);
        assert_eq!(f.message, shale_addon_xwiki::client::EXPIRED);
        assert_eq!(rig.check().unwrap_err(), shale_addon_xwiki::client::EXPIRED);
    };
    // a cookie that never was a session
    rig.secret("cookie", "JSESSIONID=0123456789ABCDEF0123456789ABCDEF");
    expired(&rig);
    // a session that was signed out in the browser (no remember-me cookies, which would sign in again)
    // (XWiki makes the username, password and validation cookies at every sign-in, also without j_rememberme: only JSESSIONID is kept)
    let cookies = browser_cookies(USER, false).split("; ").filter(|p| p.starts_with("JSESSIONID=")).collect::<Vec<_>>().join("; ");
    rig.secret("cookie", &cookies);
    assert!(rig.check().is_ok(), "the new session works");
    let none = crate::http_curl::Account { url: String::new(), username: String::new(), password: Secret::default() };
    let cookie = format!("Cookie: {cookies}");
    crate::http_curl::request_bytes("GET", &format!("{}/bin/logout/XWiki/XWikiLogout", url()), &[cookie.as_str()], "", &none, 1 << 20).unwrap();
    expired(&rig);
    assert_eq!(status_of(&[&space, "Guide"]), 404, "nothing was written");
    // observed on 18.4.8: the remember-me cookies sign the browser in again after a sign-out, so with them the session does not end
    // (without them, only JSESSIONID, it does)
    let remembered = browser_cookies(USER, true);
    let cookie = format!("Cookie: {remembered}");
    crate::http_curl::request_bytes("GET", &format!("{}/bin/logout/XWiki/XWikiLogout", url()), &[cookie.as_str()], "", &none, 1 << 20).unwrap();
    rig.secret("cookie", &remembered);
    assert!(rig.check().is_ok(), "remember-me cookies keep the user signed in");
    clean(&space, &["Guide"]);
}

/// The value of the response header `name` among those the HTTP layer keeps (the ones that start with `X`).
fn x_header(r: &crate::http_curl::BytesResponse, name: &str) -> Option<String> {
    r.x_headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.clone())
}
