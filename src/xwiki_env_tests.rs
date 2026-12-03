//! Tests against the stock XWiki of `tests/xwiki-env/` (DEV-100, #867): the XWiki version of the office, pinned, with no
//! extension, its made-up seed pages and the logins. They are ignored unless asked for, because they
//! need the containers:
//!
//! ```text
//! tests/xwiki-env/xwiki-env.sh up
//! cargo test -- --ignored xwiki_env --test-threads=1
//! ```
//!
//! The XWiki export (#869) puts its own tests below this file's name (`xwiki_env_tests::…`), so the
//! one filter `xwiki_env` finds them all. The tests never read or write Shale's settings or keyring
//! (DEV-047): the accounts are the test accounts the helper script documents.

mod cookie;
mod export;

use crate::http_curl::{request_with, Account, Response};
use crate::secret::Secret;

const PORT: u16 = 18190;
const HELP: &str = "Start the environment first: tests/xwiki-env/xwiki-env.sh up";
const USER: (&str, &str) = ("shale", "shale-xwiki-env-user-1");
const ADMIN: (&str, &str) = ("superadmin", "shale-xwiki-env-admin-1");
/// the space the test writes into and removes again
const SCRATCH: &str = "ShaleEnvScratch";

fn account(who: (&str, &str)) -> Account {
    Account { url: String::new(), username: who.0.into(), password: Secret::new(who.1) }
}

fn nobody() -> Account {
    Account { url: String::new(), username: String::new(), password: Secret::default() }
}

fn call(who: &Account, method: &str, path: &str, body: &str) -> Response {
    let url = format!("http://127.0.0.1:{PORT}/rest{path}");
    request_with(method, &url, &["Accept: application/xml", "Content-Type: application/xml"], body, who).unwrap_or_else(|e| panic!("{method} {path}: {e}\n{HELP}"))
}

fn page(title: &str, content: &str) -> String {
    format!("<page xmlns=\"http://www.xwiki.org\"><title>{title}</title><syntax>xwiki/2.1</syntax><content>{content}</content></page>")
}

/// The text between `<tag>` and `</tag>` (the first one).
fn between<'a>(xml: &'a str, tag: &str) -> &'a str {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let from = xml.find(&open).unwrap_or_else(|| panic!("no <{tag}> in {xml}")) + open.len();
    &xml[from..from + xml[from..].find(&close).unwrap_or_else(|| panic!("no </{tag}> in {xml}"))]
}

// spec: DEV-100
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn dev_100_the_stack_is_the_pinned_stock_xwiki_and_has_its_seeded_pages() {
    crate::env_lock::hold(); // the machine-wide lock of the podman stacks (DEV-034)
    let root = call(&account(USER), "GET", "/", "");
    assert_eq!(root.status, 200, "{}", root.body);
    assert_eq!(between(&root.body, "version"), "18.4.8", "the pinned version of the office");
    // the seed: a home page, a nested page two levels down, and an attachment
    let home = call(&account(USER), "GET", "/wikis/xwiki/spaces/ShaleEnvSeed/pages/WebHome", "");
    assert_eq!((home.status, between(&home.body, "title"), between(&home.body, "syntax")), (200, "Seed home", "xwiki/2.1"));
    let nested = call(&account(USER), "GET", "/wikis/xwiki/spaces/ShaleEnvSeed/spaces/Handbook/spaces/Printers/pages/WebHome", "");
    assert_eq!(nested.status, 200, "{}", nested.body);
    assert!(between(&nested.body, "content").contains("second floor"));
    let file = request_with("GET", &format!("http://127.0.0.1:{PORT}/rest/wikis/xwiki/spaces/ShaleEnvSeed/pages/WebHome/attachments/seed-note.txt"), &[], "", &account(USER)).unwrap();
    assert_eq!((file.status, file.body.trim_end()), (200, "made-up attachment of the Shale test environment"));
    // the version of a page is what the export compares (XWIKI-0xx): "<major>.<minor>", with the author
    assert!(between(&home.body, "version").contains('.') && between(&home.body, "author").starts_with("XWiki."));
}

// spec: DEV-100
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn dev_100_writing_asks_for_a_login_and_a_page_is_made_updated_and_removed_with_basic_auth() {
    crate::env_lock::hold();
    let path = format!("/wikis/xwiki/spaces/{SCRATCH}/pages/WebHome");
    // no login and a wrong password are refused; reading is open
    assert_eq!(call(&nobody(), "PUT", &path, &page("x", "x")).status, 401, "an anonymous visitor may not write");
    let wrong = Account { password: Secret::new("not-the-password"), ..account(USER) };
    assert_eq!(call(&wrong, "PUT", &path, &page("x", "x")).status, 401, "a wrong password");
    assert_eq!(call(&nobody(), "GET", "/wikis/xwiki/spaces/ShaleEnvSeed/pages/WebHome", "").status, 200, "the wiki can be read without a login");
    // the local user writes: 201 when the page is made, 202 when it is changed, and the version moves on
    let me = account(USER);
    let made = call(&me, "PUT", &path, &page("Scratch", "first"));
    assert_eq!(made.status, 201, "{}", made.body);
    let v1 = between(&made.body, "version").to_string();
    let changed = call(&me, "PUT", &path, &page("Scratch", "second"));
    assert_eq!(changed.status, 202, "{}", changed.body);
    let v2 = between(&changed.body, "version").to_string();
    assert_ne!(v1, v2, "a change is a new version");
    assert_eq!(between(&call(&me, "GET", &path, "").body, "content"), "second");
    // the administrator removes it again, so the next run starts clean
    let admin = account(ADMIN);
    assert_eq!(call(&admin, "DELETE", &path, "").status, 204);
    assert_eq!(call(&me, "GET", &path, "").status, 404);
}
