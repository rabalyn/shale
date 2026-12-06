//! The login by the cookies of a browser session against the real stock XWiki of `tests/xwiki-env/` (XWIKI-047 to XWIKI-052): the session cookie
//! is got as a browser gets it, by posting XWiki's own login form; the check names the user, a push with the cookie makes pages with the form
//! token, and a cookie that is no session, or one that was logged out, is reported as expired before any write.
//! Run with the filter `xwiki_env` (the parent module's).

use super::{account, call, ADMIN, PORT, USER};
use crate::busy::Cancel;
use crate::secret::Secret;
use crate::vault::Vault;
use crate::xwiki_export::client::{Client, Kind};
use crate::xwiki_export::login::{cookie_line, EXPIRED};
use crate::xwiki_export::names::PageRef;
use crate::xwiki_export::publish::{self, Outcome};
use crate::xwiki_export::{job, plan};
use std::io::Write;
use std::process::Stdio;
use test_dir::TestDir;

const SPACE: &str = "ShaleEnvCookie";

fn url() -> String {
    format!("http://127.0.0.1:{PORT}")
}

/// The cookies a browser has after signing in to the XWiki with its login form (`j_rememberme` adds the remember-me cookies): the pairs of the
/// `Set-Cookie` headers of the answer, as one cleaned cookie line. The form is posted by curl with the account on its standard input.
fn browser_cookies(who: (&str, &str), remember: bool) -> String {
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
    cookie_line(&pairs.join("; ")).unwrap()
}

/// A vault `v/` below `d` whose XWiki settings use the cookie login to the test server and the space `space`.
fn vault(d: &TestDir, space: &str, files: &[(&str, &[u8])]) -> Vault {
    let root = d.join("v");
    std::fs::create_dir_all(root.join(".shale")).unwrap();
    let settings = format!("{{\"version\": 1, \"xwiki\": {{\"enabled\": true, \"url\": \"{}\", \"login\": \"cookie\", \"space\": \"{space}\", \"rules\": {{\"all_notes\": true}}}}}}", url());
    std::fs::write(root.join(".shale/settings.json"), settings).unwrap();
    for (rel, bytes) in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
    }
    Vault::open(&root).unwrap()
}

fn push(v: &Vault, client: &Client) -> Result<Outcome, crate::xwiki_export::client::Error> {
    let settings = crate::publish_rules::rules::read_settings(&v.root).unwrap();
    let p = plan::build(v, &settings).unwrap();
    let run = publish::Run { client, root: &v.root, server: &url(), wiki: "xwiki", dry_run: false, cancel: &Cancel::default(), say: &|_| {} };
    publish::run(&p, &run)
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
    let client = Client::with_cookie(&url(), "", Secret::new(&cookies)).unwrap();
    assert!(client.check().unwrap().starts_with("18.4.8"));
    assert!(client.session_user().is_some_and(|u| u.ends_with("XWiki.shale")), "{:?}", client.session_user());
    // the check of the settings page says who is signed in
    let d = TestDir::new("xwiki-env-cookie-push");
    let v = vault(&d, &space, &[("Guide.md", b"# The guide\n\nSome **text**.\n")]);
    let settings = crate::publish_rules::rules::read_settings(&v.root).unwrap();
    let said = job::check(&settings.xwiki, Some(Secret::new(&cookies))).unwrap();
    assert_eq!(said, format!("XWiki 18.4.8 answers at {}, signed in as XWiki.shale", url()));
    // the push with the cookie: a page is made (a write: with the form token), the second push sends nothing
    let o = push(&v, &client).unwrap();
    assert_eq!((o.created.len(), o.refused.len(), o.failed.len()), (1, 0, 0), "{o:?}");
    assert_eq!(status_of(&[&space, "Guide"]), 200);
    let again = push(&v, &Client::with_cookie(&url(), "", Secret::new(&cookies)).unwrap()).unwrap();
    assert_eq!((again.unchanged, again.created.len(), again.changed.len()), (1, 0, 0), "{again:?}");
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
    let token = read.form_token.clone().expect("an authenticated read answers an XWiki-Form-Token");
    assert!(read.xwiki_user.is_some_and(|u| u.ends_with("XWiki.shale")));
    // observed on 18.4.8 (XWIKI-049): the REST API does not enforce the form token for a cookie session, so a write without one or with a
    // wrong one goes through too; Shale sends the token it was given all the same (a server or a configuration may enforce it)
    assert_eq!(put(""), 201, "a write with the cookie and no form token");
    assert_eq!(put("XWiki-Form-Token: not-the-token"), 202, "a write with a wrong form token");
    assert_eq!(put(&format!("XWiki-Form-Token: {token}")), 202);
    // a guest is a read-only visitor of this wiki: it is given a form token too, but no XWiki-User header, and its write is refused
    let guest = crate::http_curl::request_bytes("GET", &format!("{}/rest/", url()), &[], "", &none, 1 << 20).unwrap();
    assert!(guest.xwiki_user.is_none(), "a guest has no XWiki-User header: {guest:?}");
    let gtoken = guest.form_token.clone().expect("a guest is given a form token too");
    let refused = crate::http_curl::request_bytes("PUT", &path, &["Content-Type: application/xml", format!("XWiki-Form-Token: {gtoken}").as_str()], body, &none, 1 << 20).unwrap();
    assert_eq!(refused.status, 401, "a guest's write is refused");
    // and the client of Shale makes a page with its own token
    let client = Client::with_cookie(&url(), "", Secret::new(&cookies)).unwrap();
    client.put_page(&PageRef(vec![space.clone(), "B".into()]), "B", "text", "m", false).unwrap();
    assert_eq!(status_of(&[&space, "B"]), 200);
    clean(&space, &["A", "B"]);
}

// spec: XWIKI-050, XWIKI-012, XWIKI-052
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_050_a_cookie_that_is_no_session_and_one_that_was_logged_out_are_expired_before_any_write() {
    crate::env_lock::hold();
    let space = format!("{SPACE}Expired");
    clean(&space, &["Guide"]);
    let d = TestDir::new("xwiki-env-cookie-expired");
    let v = vault(&d, &space, &[("Guide.md", b"Some text.\n")]);
    // a cookie that never was a session
    let invalid = Client::with_cookie(&url(), "", Secret::new("JSESSIONID=0123456789ABCDEF0123456789ABCDEF")).unwrap();
    let e = push(&v, &invalid).unwrap_err();
    assert_eq!((e.kind, e.message.as_str()), (Kind::Session, EXPIRED), "{e}");
    // a session that was signed out in the browser (no remember-me cookies, which would sign in again)
    // (XWiki makes the username, password and validation cookies at every sign-in, also without j_rememberme: only JSESSIONID is kept)
    let cookies = browser_cookies(USER, false).split("; ").filter(|p| p.starts_with("JSESSIONID=")).collect::<Vec<_>>().join("; ");
    let alive = Client::with_cookie(&url(), "", Secret::new(&cookies)).unwrap();
    assert!(alive.check().is_ok(), "the new session works");
    let none = crate::http_curl::Account { url: String::new(), username: String::new(), password: Secret::default() };
    let cookie = format!("Cookie: {cookies}");
    crate::http_curl::request_bytes("GET", &format!("{}/bin/logout/XWiki/XWikiLogout", url()), &[cookie.as_str()], "", &none, 1 << 20).unwrap();
    let e = push(&v, &Client::with_cookie(&url(), "", Secret::new(&cookies)).unwrap()).unwrap_err();
    assert_eq!((e.kind, e.message.as_str()), (Kind::Session, EXPIRED), "{e}");
    // the settings page's check and push say the same
    let settings = crate::publish_rules::rules::read_settings(&v.root).unwrap();
    assert_eq!(job::check(&settings.xwiki, Some(Secret::new(&cookies))).unwrap_err(), EXPIRED);
    assert_eq!(job::push(&v.root, Some(Secret::new(&cookies)), &Cancel::default(), &|_| {}).unwrap_err(), EXPIRED);
    assert_eq!(status_of(&[&space, "Guide"]), 404, "nothing was written");
    // observed on 18.4.8: the remember-me cookies sign the browser in again after a sign-out, so with them the session does not end
    // (without them, only JSESSIONID, it does)
    let remembered = browser_cookies(USER, true);
    let cookie = format!("Cookie: {remembered}");
    crate::http_curl::request_bytes("GET", &format!("{}/bin/logout/XWiki/XWikiLogout", url()), &[cookie.as_str()], "", &none, 1 << 20).unwrap();
    assert!(Client::with_cookie(&url(), "", Secret::new(&remembered)).unwrap().check().is_ok(), "remember-me cookies keep the user signed in");
    clean(&space, &["Guide"]);
}
