//! A page and its files as one version against the real stock XWiki of `tests/xwiki-env/` (XWIKI-172 to XWIKI-178, #1412): the add-on uploads the files as the
//! editor does (kept by the server until the save) and saves the page with one form post. A new page with a picture and a mermaid diagram is exactly one
//! version, a changed page with a changed file exactly one more, and what a colleague added (tags, a comment, the hidden mark, the parent, a file of his
//! own) stays. Run with the filter `xwiki_env` (the parent module's), with the Basic login and with the cookies of a browser session.

use super::cookie::browser_cookies;
use super::{account, between, call, Rig, ADMIN, PORT, USER};
use shale_addon_xwiki::names::PageRef;

const SPACE: &str = "ShaleEnvOneVersion";

fn rest_path(space: &str, note: &str) -> String {
    format!("/wikis/xwiki{}", PageRef(vec![space.to_string(), note.to_string()]).rest_path())
}

fn clean(space: &str, note: &str) {
    call(&account(ADMIN), "DELETE", &rest_path(space, note), "");
    call(&account(ADMIN), "DELETE", &format!("/wikis/xwiki{}", PageRef(vec![space.to_string()]).rest_path()), "");
}

/// How many versions the page has.
fn versions(space: &str, note: &str) -> usize {
    let r = call(&account(USER), "GET", &format!("{}/history?number=100", rest_path(space, note)), "");
    assert_eq!(r.status, 200, "{}", r.body);
    r.body.matches("<historySummary>").count()
}

/// The status of `GET` of one file of the page, as the add-on asks for it (`…/attachments/{name}`).
fn file_status(space: &str, note: &str, name: &str) -> u16 {
    let url = format!("http://127.0.0.1:{PORT}/rest{}/attachments/{name}", rest_path(space, note));
    crate::http_curl::request_with("GET", &url, &[], "", &account(USER)).unwrap().status
}

/// The bytes of a file as a browser downloads it.
fn downloaded(space: &str, note: &str, name: &str) -> Vec<u8> {
    let url = format!("http://127.0.0.1:{PORT}/bin/download/{space}/{note}/WebHome/{name}");
    let r = crate::http_curl::request_bytes("GET", &url, &[], "", &account(USER), 8 << 20).unwrap();
    assert_eq!(r.status, 200, "{url}");
    r.body
}

/// What the XWiki says of the page, as XML.
fn page_xml(space: &str, note: &str) -> String {
    call(&account(USER), "GET", &rest_path(space, note), "").body
}

fn push_counts(o: &crate::actions::Outcome) -> [u64; 5] {
    ["created", "changed", "attachments sent", "refused", "failed"].map(|l| Rig::count(o, l))
}

// spec: XWIKI-172, XWIKI-173, XWIKI-174, XWIKI-175, XWIKI-176, XWIKI-177, XWIKI-171
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_172_a_new_page_with_a_picture_and_a_diagram_is_one_version_a_changed_page_with_a_changed_file_is_one_more_and_what_a_colleague_added_stays() {
    crate::env_lock::hold(); // the machine-wide lock of the podman stacks (DEV-034)
    let _in_process = crate::mermaid::export::InProcess::on();
    let space = format!("{SPACE}Basic");
    clean(&space, "Pics");
    let note = "# Pics\n\nA picture and a diagram.\n\n![[a.png]]\n\n```mermaid\nflowchart LR\n    A[Write] --> B[Done]\n```\n";
    let rig = Rig::new("one-version", &space, "basic", "", &[("Pics.md", note.as_bytes()), ("a.png", b"PNG-ONE")]);
    rig.secret("password", USER.1);
    // a new page with a picture and a diagram: exactly one version, not one for the page and one for each file
    let first = rig.publish(&[]).unwrap();
    assert_eq!(push_counts(&first), [1, 0, 2, 0, 0], "{}", first.text);
    assert_eq!(versions(&space, "Pics"), 1, "the page and its two files are one version");
    assert_eq!(downloaded(&space, "Pics", "a.png"), b"PNG-ONE");
    assert!(downloaded(&space, "Pics", "mermaid-1.png").starts_with(b"\x89PNG"));
    // a colleague adds tags, a comment, the hidden mark, a parent and a file of their own; their version is taken in, as a person does who looked at it
    let path = rest_path(&space, "Pics");
    assert!(matches!(call(&account(USER), "PUT", &format!("{path}/tags"), "<tags xmlns=\"http://www.xwiki.org\"><tag name=\"red\"/><tag name=\"blue\"/></tags>").status, 200 | 202));
    assert_eq!(call(&account(USER), "POST", &format!("{path}/objects"), "<object xmlns=\"http://www.xwiki.org\"><className>XWiki.XWikiComments</className><property name=\"comment\"><value>hello</value></property></object>").status, 201);
    let now = page_xml(&space, "Pics");
    let hidden = format!("<page xmlns=\"http://www.xwiki.org\"><title>{}</title><syntax>xwiki/2.1</syntax><hidden>true</hidden><parent>Main.WebHome</parent><content>{}</content></page>", between(&now, "title"), between(&now, "content"));
    assert_eq!(call(&account(USER), "PUT", &path, &hidden).status, 202);
    let theirs = format!("http://127.0.0.1:{PORT}/rest{path}/attachments/theirs.txt");
    assert_eq!(crate::http_curl::request_with("PUT", &theirs, &["Content-Type: application/octet-stream"], "THEIRS", &account(USER)).unwrap().status, 201);
    let state_file = crate::sinks::writeback::state_path(&rig.vault, super::ADDON, super::SINK);
    let mut state: serde_json::Value = serde_json::from_slice(&std::fs::read(&state_file).unwrap()).unwrap();
    state["pages"][format!("{space}.Pics.WebHome")]["version"] = between(&page_xml(&space, "Pics"), "version").into();
    std::fs::write(&state_file, serde_json::to_vec(&state).unwrap()).unwrap();
    // the note and the picture change: exactly one more version, and everything of the colleague is still there
    let before = versions(&space, "Pics");
    rig.write("Pics.md", &note.replace("A picture and a diagram.", "A picture and a diagram, changed."));
    std::fs::write(rig.vault.join("a.png"), b"PNG-TWO").unwrap();
    let second = rig.publish(&[]).unwrap();
    assert_eq!(push_counts(&second), [0, 1, 1, 0, 0], "{}", second.text);
    assert_eq!(versions(&space, "Pics"), before + 1, "the changed text and the changed file are one version");
    let hist = call(&account(USER), "GET", &format!("{path}/history?number=100"), "");
    assert!(between(&hist.body, "comment").starts_with("Shale: "), "{}", hist.body);
    assert_eq!(downloaded(&space, "Pics", "a.png"), b"PNG-TWO");
    assert!(page_xml(&space, "Pics").contains("changed."));
    let tags = call(&account(USER), "GET", &format!("{path}/tags"), "").body;
    assert!(tags.contains("red") && tags.contains("blue"), "the tags stay: {tags}");
    assert!(call(&account(USER), "GET", &format!("{path}/objects"), "").body.contains("XWiki.XWikiComments"), "the comment stays");
    let after = page_xml(&space, "Pics");
    assert!(after.contains("<hidden>true</hidden>") && after.contains("Main.WebHome"), "the hidden mark and the parent stay: {after}");
    assert_eq!((file_status(&space, "Pics", "theirs.txt"), file_status(&space, "Pics", "mermaid-1.png")), (200, 200), "the colleague's file and the diagram stay");
    // nothing changed: nothing is sent, no version is made
    let third = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&third, "unchanged"), Rig::count(&third, "refused"), versions(&space, "Pics")), (1, 0, before + 1), "{}", third.text);
    clean(&space, "Pics");
}

// spec: XWIKI-172, XWIKI-173, XWIKI-174, XWIKI-176, XWIKI-177, XWIKI-171
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_172_the_same_with_the_cookies_of_a_browser_session_one_version_for_a_new_page_and_one_more_for_a_changed_one() {
    crate::env_lock::hold();
    let space = format!("{SPACE}Cookie");
    clean(&space, "Pics");
    let note = "# Pics\n\nA picture.\n\n![[a.png]]\n";
    let rig = Rig::new("one-version-cookie", &space, "cookie", "", &[("Pics.md", note.as_bytes()), ("a.png", b"PNG-ONE")]);
    // the cookies as the browser has them after signing in, with the remember-me cookies: the session of the run is the host's jar (EXT-135)
    rig.secret("cookie", &browser_cookies(USER, true));
    let first = rig.publish(&[]).unwrap();
    assert_eq!(push_counts(&first), [1, 0, 1, 0, 0], "{}", first.text);
    assert_eq!(versions(&space, "Pics"), 1);
    std::fs::write(rig.vault.join("a.png"), b"PNG-TWO").unwrap();
    rig.write("Pics.md", &note.replace("A picture.", "A picture, changed."));
    let second = rig.publish(&[]).unwrap();
    assert_eq!(push_counts(&second), [0, 1, 1, 0, 0], "{}", second.text);
    assert_eq!(versions(&space, "Pics"), 2, "one more version, not two");
    assert_eq!(downloaded(&space, "Pics", "a.png"), b"PNG-TWO");
    clean(&space, "Pics");
}
