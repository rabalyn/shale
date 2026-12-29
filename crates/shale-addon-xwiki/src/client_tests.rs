//! EXT-141 (the tests of the add-on moved with its code), XWIKI-010, XWIKI-012, XWIKI-013, XWIKI-020, XWIKI-047 to XWIKI-050, XWIKI-058, XWIKI-062 to XWIKI-066: the REST calls as `http/request`s of the host,
//! against the pretend XWiki of `fake_host.rs`. What the helper sends is read from the host's record, never from a clock.

use crate::client::{attachments_of, edit_right_of, history_of, pages_found, remote_of, Client, Here, Kind, Put, Saved, Target, EXPIRED, MAX_ATTACHMENT, MAX_PAGE, NOT_SIGNED_IN};
use crate::config::{Config, Home, Login};
use crate::fake_host::{FakeHost, SERVER, TOKEN};
use crate::names::PageRef;
use test_dir::TestDir;

fn cfg(login: Login) -> Config {
    Config { server: SERVER.into(), wiki: "xwiki".into(), homes: vec![Home { home: String::new(), target: vec!["Docs".into()] }], old_settings: false, login }
}

fn host(tag: &str) -> (TestDir, FakeHost) {
    let dir = TestDir::new(tag);
    let input = dir.join("in");
    std::fs::create_dir_all(&input).unwrap();
    (dir, FakeHost::new(input))
}

fn client(login: Login) -> Client {
    Client::new("push", &cfg(login)).without_waiting()
}

fn page() -> PageRef {
    PageRef(vec!["Docs".into(), "Note".into()])
}

// spec: XWIKI-010, XWIKI-047, EXT-135
#[test]
fn xwiki_010_every_request_names_the_sink_as_its_account_and_sets_no_login_header_the_host_adds_it() {
    let (_d, mut h) = host("xwiki-client-account");
    let mut c = client(Login::Basic);
    assert_eq!(c.check(&mut h).unwrap(), "18.4.8");
    c.page(&mut h, &page()).unwrap();
    assert!(h.requests.iter().all(|r| r.account == "push" && r.headers.iter().all(|x| !["authorization", "cookie", "proxy-authorization"].contains(&x.name.to_ascii_lowercase().as_str()))), "{:?}", h.requests);
    assert_eq!(h.seen(), ["GET /rest/", "GET /rest/wikis", "GET /rest/wikis/xwiki/spaces/Docs/spaces/Note/pages/WebHome"]);
}

// spec: XWIKI-012, XWIKI-062
#[test]
fn xwiki_012_a_refusal_and_a_server_that_is_no_xwiki_say_what_to_check() {
    let (_d, mut h) = host("xwiki-client-check");
    let mut c = client(Login::Basic);
    assert_eq!(c.check(&mut h).unwrap(), "18.4.8");
    assert_eq!(c.session_user(), Some("xwiki:XWiki.shale"));
    // a wrong password is a guest to a stock XWiki: only the header tells (XWIKI-062)
    h.xwiki.user = None;
    let e = client(Login::Basic).check(&mut h).unwrap_err();
    assert_eq!((e.kind, e.message.as_str()), (Kind::Login, NOT_SIGNED_IN));
    // nothing answers at the address
    h.xwiki.busy.push_back((404, None));
    let e = client(Login::Basic).check(&mut h).unwrap_err();
    assert_eq!(e.kind, Kind::Server);
    assert!(e.message.contains("no XWiki") && e.message.contains("404"), "{e}");
    // another status
    h.xwiki.busy.push_back((500, None));
    assert!(client(Login::Basic).check(&mut h).unwrap_err().message.contains("500"));
}

// spec: XWIKI-012
#[test]
fn xwiki_012_too_many_requests_are_waited_out_three_times_and_then_the_run_stops() {
    let (_d, mut h) = host("xwiki-client-busy");
    h.xwiki.busy.extend([(429, Some("7".into())), (503, None)]);
    let mut c = Client::new("push", &cfg(Login::Basic));
    assert_eq!(c.check(&mut h).unwrap(), "18.4.8");
    assert_eq!(h.waits.iter().map(|d| d.as_secs()).collect::<Vec<_>>(), [7, 2], "the Retry-After of the server, else two seconds, as the host is asked to wait");
    // always busy: three waits, then the run stops with words that say why
    h.waits.clear();
    h.xwiki.busy.extend([(503, None), (503, None), (503, None), (503, None)]);
    let e = Client::new("push", &cfg(Login::Basic)).check(&mut h).unwrap_err();
    assert_eq!(e.kind, Kind::Server);
    assert!(e.message.contains("too busy") && h.waits.len() == 3, "{e} {:?}", h.waits);
    // a wait is never longer than 30 seconds
    h.waits.clear();
    h.xwiki.busy.push_back((429, Some("3600".into())));
    Client::new("push", &cfg(Login::Basic)).check(&mut h).unwrap();
    assert_eq!(h.waits[0].as_secs(), 30);
}

// spec: XWIKI-020, XWIKI-006
#[test]
fn xwiki_020_a_page_is_made_with_a_put_of_an_xml_page_in_xwiki_2_1_and_changed_as_a_minor_revision() {
    let (_d, mut h) = host("xwiki-client-put");
    let mut c = client(Login::Basic);
    let made = c.put_page(&mut h, &page(), "Title & <more>", "= H =\n\nText < & >", "Shale: 12345678", false).unwrap();
    assert!(matches!(&made, Put::Created(r) if r.version == "1.1"), "{made:?}");
    let changed = c.put_page(&mut h, &page(), "Title", "new", "Shale: 87654321", true).unwrap();
    assert!(matches!(&changed, Put::Changed(r) if r.version == "1.2"), "{changed:?}");
    assert_eq!(h.seen(), ["PUT /rest/wikis/xwiki/spaces/Docs/spaces/Note/pages/WebHome", "PUT /rest/wikis/xwiki/spaces/Docs/spaces/Note/pages/WebHome?minorRevision=true"]);
    let body = h.requests[0].body.clone().unwrap();
    assert!(body.contains("<syntax>xwiki/2.1</syntax>") && body.contains("<title>Title &amp; &lt;more&gt;</title>") && body.contains("<comment>Shale: 12345678</comment>"), "{body}");
    let ct = h.requests[0].headers.iter().find(|x| x.name == "Content-Type").map(|x| x.value.as_str());
    assert_eq!(ct, Some("application/xml; charset=utf-8"));
    assert_eq!(h.xwiki.pages["Docs.Note"].content, "new");
    // what the server stores of the text is what was sent
    let (_d2, mut h2) = host("xwiki-client-put-text");
    client(Login::Basic).put_page(&mut h2, &page(), "T", "a < b & c > d", "c", false).unwrap();
    assert_eq!(h2.xwiki.pages["Docs.Note"].content, "a < b & c > d");
}

// spec: XWIKI-013
#[test]
fn xwiki_013_a_text_over_the_limit_and_an_answer_that_cannot_be_read_are_errors_of_that_page() {
    let (_d, mut h) = host("xwiki-client-limits");
    let mut c = client(Login::Basic);
    let e = c.put_page(&mut h, &page(), "T", &"x".repeat(MAX_PAGE + 1), "c", false).unwrap_err();
    assert_eq!(e.kind, Kind::Page);
    assert!(e.message.contains("1 MB") && h.requests.is_empty(), "nothing was sent: {e}");
    let e = c.put_attachment(&mut h, &page(), "big.bin", "1.bin", MAX_ATTACHMENT + 1).unwrap_err();
    assert_eq!(e.kind, Kind::Page);
    assert!(e.message.contains("50 MB") && h.requests.is_empty(), "{e}");
    // an answer that is no XML of a page is an error of the page, not a crash
    assert_eq!(remote_of("<page><version>1.3</version>").unwrap_err().kind, Kind::Page);
    assert_eq!(remote_of("<page/>").unwrap_err().kind, Kind::Page);
    // an answer nested deeper than the limit is refused, not parsed (DEV-038)
    let deep = format!("{}{}", "<a>".repeat(400), "</a>".repeat(400));
    assert!(remote_of(&deep).is_err());
}

// spec: XWIKI-013, DEV-038
#[test]
fn xwiki_013_an_answer_with_too_many_attributes_or_namespaces_is_an_error_of_that_page_in_words() {
    let attributes: String = (0..257).map(|i| format!(" a{i}=\"1\"")).collect();
    let e = remote_of(&format!("<page{attributes}><version>1.3</version></page>")).unwrap_err();
    assert_eq!(e.kind, Kind::Page);
    assert!(e.message.contains("the XML has an element with too many attributes (more than 256)"), "{e}");
    let namespaces: String = (0..257).map(|i| format!(" xmlns:p{i}=\"u{i}\"")).collect();
    let e = remote_of(&format!("<page{namespaces}><version>1.3</version></page>")).unwrap_err();
    assert!(e.message.contains("the XML declares too many namespaces (more than 256)"), "{e}");
    // 256 of each are read
    let fine: String = (0..256).map(|i| format!(" a{i}=\"1\" xmlns:p{i}=\"u{i}\"")).collect();
    assert_eq!(remote_of(&format!("<page{fine}><version>1.3</version></page>")).unwrap().version, "1.3");
}

// spec: XWIKI-020, XWIKI-013, EXT-134
#[test]
fn xwiki_020_an_attachment_is_sent_by_the_copy_of_the_host_and_no_line_carries_its_bytes() {
    let (_d, mut h) = host("xwiki-client-attach");
    h.xwiki.put_page("Docs.Note", "T", "x", (1, 1), "xwiki:XWiki.shale");
    h.file("pic.png", b"PNG-BYTES");
    let copy = crate::push::open(&mut h, crate::fake_host::RUN, "pic.png", None).unwrap();
    let mut c = client(Login::Basic);
    c.put_attachment(&mut h, &page(), "pic.png", &copy, 9).unwrap();
    let r = h.requests.last().unwrap();
    assert_eq!((r.method.as_str(), r.from_input.as_deref(), r.body.as_deref()), ("PUT", Some(copy.as_str()), None));
    assert!(r.url.ends_with("/pages/WebHome/attachments/pic.png"));
    assert_eq!(h.xwiki.pages["Docs.Note"].attachments["pic.png"].bytes, b"PNG-BYTES");
    // a name with a space and a slash is encoded
    c.put_attachment(&mut h, &page(), "a b#1.png", &copy, 9).unwrap();
    assert!(h.requests.last().unwrap().url.ends_with("/attachments/a%20b%231.png"), "{}", h.requests.last().unwrap().url);
}

// spec: XWIKI-058
#[test]
fn xwiki_058_the_edit_right_is_read_from_the_answer_to_check_right_and_unknown_when_the_server_says_nothing() {
    assert_eq!(edit_right_of("<page><right name=\"edit\" value=\"true\"/></page>"), Some(true));
    assert_eq!(edit_right_of("<page><right><name>edit</name><allowed>false</allowed></right></page>"), Some(false));
    assert_eq!(edit_right_of("<page><right name=\"view\" value=\"true\"/></page>"), None);
    assert_eq!(edit_right_of("<page><right name=\"edit\" value=\"maybe\"/></page>"), None);
    assert_eq!(edit_right_of("not xml"), None);
    let (_d, mut h) = host("xwiki-client-target");
    let mut c = client(Login::Basic);
    assert_eq!(c.target(&mut h, &PageRef(vec!["Docs".into()])).unwrap(), Target { exists: false, may_edit: None });
    h.xwiki.put_page("Docs", "T", "x", (1, 1), "a");
    assert_eq!(c.target(&mut h, &PageRef(vec!["Docs".into()])).unwrap(), Target { exists: true, may_edit: Some(true) });
    assert!(h.seen().last().unwrap().ends_with("?checkRight=edit"));
}

// spec: XWIKI-063, XWIKI-067, EXT-142
#[test]
fn xwiki_063_an_attachment_is_deleted_with_a_delete_of_its_url_and_no_body_and_a_refusal_is_the_one_attachments() {
    let (_d, mut h) = host("xwiki-client-delete");
    h.xwiki.put_page("Docs.Note", "T", "x", (1, 1), "a");
    h.xwiki.pages.get_mut("Docs.Note").unwrap().attachments.insert("old.png".into(), Default::default());
    let mut c = client(Login::Basic);
    c.delete_attachment(&mut h, &page(), "old.png").unwrap();
    let r = h.requests.last().unwrap();
    assert_eq!((r.method.as_str(), r.body.as_deref(), r.from_input.as_deref()), ("DELETE", None, None));
    assert!(r.url.ends_with("/pages/WebHome/attachments/old.png"));
    // gone already is fine
    c.delete_attachment(&mut h, &page(), "old.png").unwrap();
    // 401 of a signed-in user is the stock refusal: the attachment's alone
    h.xwiki.deny_delete = true;
    let e = c.delete_attachment(&mut h, &page(), "old.png").unwrap_err();
    assert_eq!(e.kind, Kind::Page);
    assert!(e.message.contains("may not delete"), "{e}");
}

// spec: XWIKI-064
#[test]
fn xwiki_064_the_attachments_of_a_page_are_listed_with_their_versions() {
    let xml = "<attachments><attachment><name>a.png</name><version>1.2</version></attachment><attachment><name>b.pdf</name><version>2.1</version></attachment><attachment><version>1.1</version></attachment></attachments>";
    let list = attachments_of(xml).unwrap();
    assert_eq!(list.iter().map(|a| (a.name.as_str(), a.version.as_str())).collect::<Vec<_>>(), [("a.png", "1.2"), ("b.pdf", "2.1")], "one without a name is left out");
    let (_d, mut h) = host("xwiki-client-list");
    let mut c = client(Login::Basic);
    assert!(c.attachments(&mut h, &page()).unwrap().is_empty(), "a page that is not there has none");
    h.xwiki.put_page("Docs.Note", "T", "x", (1, 1), "a");
    h.xwiki.pages.get_mut("Docs.Note").unwrap().attachments.insert("a.png".into(), Default::default());
    assert_eq!(c.attachments(&mut h, &page()).unwrap()[0].name, "a.png");
}

// spec: XWIKI-066
#[test]
fn xwiki_066_the_search_names_the_pages_that_show_the_file_and_the_page_itself_is_not_another_page() {
    let (_d, mut h) = host("xwiki-client-search");
    let mut c = client(Login::Basic);
    assert_eq!(c.shown_elsewhere(&mut h, &page(), "pic.png").unwrap(), None);
    h.xwiki.shown_elsewhere.insert("pic.png".into(), "Docs.Other".into());
    assert_eq!(c.shown_elsewhere(&mut h, &page(), "pic.png").unwrap(), Some("Docs.Other.WebHome".into()));
    let url = &h.requests.last().unwrap().url;
    assert!(url.contains("/query?type=solr") && url.contains("links%3A") && url.contains("pic.png"), "{url}");
    // the page itself is no other page
    let own = "<searchResults><searchResult><pageFullName>Docs.Note.WebHome</pageFullName></searchResult><searchResult><id>xwiki:Docs.Else.WebHome</id></searchResult></searchResults>";
    assert_eq!(pages_found(own).unwrap(), ["Docs.Note.WebHome", "Docs.Else.WebHome"]);
    assert!(pages_found("no xml").is_none());
    // a search that fails is an error, not an answer: the attachment stays
    h.xwiki.search_fails = true;
    assert!(c.shown_elsewhere(&mut h, &page(), "pic.png").unwrap_err().contains("500"));
}

// spec: XWIKI-066
#[test]
fn xwiki_066_the_query_names_the_reference_and_the_file_with_the_characters_solr_takes_as_syntax_escaped() {
    let (_d, mut h) = host("xwiki-client-solr");
    let mut c = client(Login::Basic);
    let p = PageRef(vec!["Main".into(), "A b".into()]);
    c.shown_elsewhere(&mut h, &p, "x (1).png").unwrap();
    let url = h.requests.last().unwrap().url.clone();
    // Main.A\ b.WebHome@x\ \(1\).png, then percent-encoded
    assert!(url.contains("Main.A%5C%20b.WebHome%40x%5C%20%5C%281%5C%29.png"), "{url}");
}

// spec: XWIKI-047, XWIKI-049, XWIKI-050
#[test]
fn xwiki_049_a_write_with_a_cookie_login_carries_the_form_token_asked_once_and_reused_and_a_guest_is_an_expired_session() {
    let (_d, mut h) = host("xwiki-client-cookie");
    let mut c = client(Login::Cookie);
    c.put_page(&mut h, &page(), "T", "x", "c", false).unwrap();
    c.put_page(&mut h, &page(), "T", "y", "c", true).unwrap();
    // the form token came from one `GET /rest/` and is the header of both writes; a read carries none
    assert_eq!(h.seen().iter().filter(|s| *s == "GET /rest/").count(), 1);
    let tokens: Vec<Option<&str>> = h.requests.iter().map(|r| r.headers.iter().find(|x| x.name == "XWiki-Form-Token").map(|x| x.value.as_str())).collect();
    assert_eq!(tokens, [None, Some(TOKEN), Some(TOKEN)]);
    assert!(h.requests.iter().all(|r| !r.follow), "a cookie login follows no redirect (XWIKI-050)");
    // a form token the server no longer takes is asked for again once
    h.xwiki.reject_first_token = true;
    c.put_page(&mut h, &page(), "T", "z", "c", true).unwrap();
    assert_eq!(h.seen().iter().filter(|s| *s == "GET /rest/").count(), 2, "{:?}", h.seen());
    // the session is over: the server answers as a guest, no write is sent
    h.xwiki.user = None;
    h.requests.clear();
    let mut dead = client(Login::Cookie);
    let e = dead.put_page(&mut h, &page(), "T", "x", "c", false).unwrap_err();
    assert_eq!((e.kind, e.message.as_str()), (Kind::Session, EXPIRED));
    assert_eq!(h.seen(), ["GET /rest/"]);
    let e = client(Login::Cookie).check(&mut h).unwrap_err();
    assert_eq!(e.kind, Kind::Session);
}

// spec: XWIKI-050
#[test]
fn xwiki_050_a_redirect_of_a_cookie_login_is_an_expired_session_and_is_not_followed() {
    let (_d, mut h) = host("xwiki-client-redirect");
    h.xwiki.busy.push_back((302, None));
    let e = client(Login::Cookie).check(&mut h).unwrap_err();
    assert_eq!((e.kind, e.message.as_str()), (Kind::Session, EXPIRED));
    // Basic follows what the host follows
    let (_d2, mut h2) = host("xwiki-client-redirect-basic");
    client(Login::Basic).check(&mut h2).unwrap();
    assert!(h2.requests[0].follow);
}

// spec: XWIKI-012
#[test]
fn xwiki_012_a_locked_page_and_a_signed_in_user_without_the_right_are_told_apart() {
    let (_d, mut h) = host("xwiki-client-locked");
    h.xwiki.busy.push_back((412, None));
    assert_eq!(client(Login::Basic).page(&mut h, &page()).unwrap_err().kind, Kind::Locked);
    // 401 with the XWiki-User header: signed in, no right; 403 without a cookie
    let (_d2, mut h2) = host("xwiki-client-rights");
    h2.xwiki.busy.push_back((401, None));
    let e = client(Login::Basic).page(&mut h2, &page()).unwrap_err();
    assert_eq!(e.kind, Kind::Login);
    h2.xwiki.busy.push_back((403, None));
    assert!(client(Login::Basic).page(&mut h2, &page()).unwrap_err().message.contains("403"));
}

// spec: XWIKI-143, #1192
#[test]
fn xwiki_143_an_upload_whose_download_differs_is_an_error_of_the_page() {
    let (_d, mut h) = host("xwiki-client-verify");
    h.xwiki.put_page("Docs.Note", "T", "x", (1, 1), "xwiki:XWiki.shale");
    h.file("pic.png", b"PNG-BYTES");
    let copy = crate::push::open(&mut h, crate::fake_host::RUN, "pic.png", None).unwrap();
    let sha = crate::fake_host::hex(b"PNG-BYTES");
    let mut c = client(Login::Basic);
    c.put_attachment(&mut h, &page(), "pic.png", &copy, 9).unwrap();
    // the same bytes: one GET of the download address, nothing else
    let before = h.requests.len();
    c.verify_attachment(&mut h, &page(), "pic.png", 9, &sha).unwrap();
    assert_eq!(h.requests.len() - before, 1);
    assert!(h.requests.last().unwrap().url.ends_with("/bin/download/Docs/Note/WebHome/pic.png"), "{}", h.requests.last().unwrap().url);
    // a wrong length or hash, a 404 and other bytes are each the page's own failure
    for (size, hash) in [(8, sha.clone()), (9, crate::fake_host::hex(b"other"))] {
        let e = c.verify_attachment(&mut h, &page(), "pic.png", size, &hash).unwrap_err();
        assert_eq!(e.kind, Kind::Page, "{}", e.message);
    }
    h.xwiki.no_content.insert("pic.png".into());
    let e = c.verify_attachment(&mut h, &page(), "pic.png", 9, &sha).unwrap_err();
    assert!(e.kind == Kind::Page && e.message.contains("without its content") && e.message.contains("404"), "{}", e.message);
}

// spec: XWIKI-003, XWIKI-164, EXT-289
#[test]
fn xwiki_003_a_history_entry_without_a_version_is_kept_with_an_empty_one_and_explains_nothing() {
    let xml = "<history><historySummary><version>1.1</version><modifier>XWiki.me</modifier></historySummary><historySummary><modifier>XWiki.colleague</modifier></historySummary><historySummary><version>2.1</version><modifier>XWiki.me</modifier></historySummary></history>";
    let list = history_of(xml).unwrap();
    assert_eq!(list.len(), 3, "{list:?}");
    assert_eq!((list[1].version.as_str(), list[1].modifier.as_str()), ("", "XWiki.colleague"));
    assert!(!crate::push::explained_by_us("1.1", Some(&list[..]), 3, Some("XWiki.me")), "the entry that could be an edit of another explains nothing");
    assert!(crate::push::explained_by_us("1.1", Some(&[list[0].clone(), list[2].clone()][..]), 1, Some("XWiki.me")), "the opposite: without it, our own version is explained");
}

// spec: XWIKI-141, XWIKI-064, XWIKI-171, #1413
#[test]
fn xwiki_141_a_name_the_listing_lacks_is_asked_for_itself_and_only_404_says_it_is_gone() {
    let (_d, mut h) = host("xwiki-client-named");
    h.xwiki.put_page("Docs.Note", "T", "x", (1, 1), "a");
    {
        let p = h.xwiki.pages.get_mut("Docs.Note").unwrap();
        p.attachments.insert("a.png".into(), Default::default());
        p.attachments.insert("b.png".into(), Default::default());
    }
    let mut c = client(Login::Basic);
    // a visible page: the listing has both, and no request for a file itself is made
    let found = c.attachments_named(&mut h, &page(), None, &["a.png", "b.png", "c.png"]).unwrap();
    assert_eq!(found, [("a.png".to_string(), Here::Listed("1.0".into())), ("b.png".to_string(), Here::Listed("1.0".into())), ("c.png".to_string(), Here::Gone)]);
    let asks = |h: &FakeHost| h.seen().into_iter().filter(|r| r.ends_with("/attachments/c.png") || r.ends_with("/attachments/a.png")).collect::<Vec<_>>();
    assert_eq!(asks(&h).len(), 1, "only the name the listing lacks was asked for: {:?}", h.seen());
    // a hidden page lists nothing: each file is there (200), the one that is not answers 404
    h.xwiki.pages.get_mut("Docs.Note").unwrap().hidden = true;
    let found = c.attachments_named(&mut h, &page(), None, &["a.png", "c.png"]).unwrap();
    assert_eq!(found, [("a.png".to_string(), Here::Unlisted), ("c.png".to_string(), Here::Gone)]);
    // any other answer proves nothing: neither there nor missing
    // (a server that is too busy stops the call: that is no answer about the file)
    h.xwiki.attachment_get_status = Some(503);
    assert_eq!(c.attachments_named(&mut h, &page(), None, &["a.png"]).unwrap_err().kind, Kind::Server);
    h.xwiki.attachment_get_status = Some(500);
    let found = c.attachments_named(&mut h, &page(), None, &["a.png"]).unwrap();
    assert!(matches!(found.as_slice(), [(_, Here::Unclear(why))] if why.contains("500")), "{found:?}");
    // the page is marked hidden in what the server says of it
    assert!(c.page(&mut h, &page()).unwrap().unwrap().hidden);
}

// spec: XWIKI-173, XWIKI-178
#[test]
fn xwiki_173_a_save_is_sent_once_whatever_the_answer_and_a_redirect_is_the_answer_not_an_ended_session() {
    let (_d, mut h) = host("xwiki-client-save");
    h.xwiki.put_page("Docs.Note", "T", "x", (1, 1), "xwiki:XWiki.shale");
    for login in [Login::Basic, Login::Cookie] {
        let mut c = client(login);
        c.check(&mut h).unwrap();
        h.requests.clear();
        let fields = [("form_token", TOKEN), ("content", "x"), ("title", "T")];
        // a redirect: not followed, no ended session (a cookie login takes every other redirect for one), the answer is as it is
        h.xwiki.login_redirect_on_save = true;
        let answer = c.save_page(&mut h, &page(), &fields).unwrap();
        assert!(matches!(&answer, Saved::Unclear(why) if why.contains("to sign in")), "{login:?}: {answer:?}");
        let posts: Vec<_> = h.requests.iter().filter(|r| r.method == "POST").collect();
        assert_eq!((posts.len(), posts[0].follow), (1, false), "{login:?}");
        h.xwiki.login_redirect_on_save = false;
        // a busy server is not waited out and the form is not sent again: the caller reads the page
        h.requests.clear();
        h.xwiki.busy.push_back((503, Some("1".into())));
        let e = c.save_page(&mut h, &page(), &fields).unwrap_err();
        assert_eq!(e.kind, Kind::Server, "{login:?}");
        assert_eq!(h.requests.iter().filter(|r| r.method == "POST").count(), 1, "{login:?}: sent once");
        assert!(h.waits.is_empty(), "{login:?}: nothing was waited");
    }
}

// spec: XWIKI-174, XWIKI-175
#[test]
fn xwiki_175_an_upload_is_a_post_of_the_file_of_the_output_folder_with_the_temporary_header_and_its_error_is_the_files_alone() {
    let (d, mut h) = host("xwiki-client-upload");
    let output = d.join("out");
    std::fs::create_dir_all(&output).unwrap();
    h.output = Some(output.clone());
    let output = output.to_string_lossy().into_owned();
    let boundary = "----ShaleXWikiAAA";
    let file = crate::files::write_upload(&output, &crate::multipart::body(boundary, "a.png", b"BYTES")).unwrap();
    let mut c = client(Login::Basic);
    let token = c.fresh_form_token(&mut h).unwrap();
    assert_eq!(token, TOKEN);
    c.upload_temporary(&mut h, &page(), &file, boundary, &token).unwrap();
    let r = h.requests.last().unwrap();
    assert_eq!((r.method.as_str(), r.from_output.as_deref(), r.follow, r.body.is_none()), ("POST", Some("upload.part"), false, true));
    assert!(r.url.ends_with("/bin/get/Docs/Note/WebHome?sheet=XWiki.WYSIWYG.FileUploader&outputSyntax=plain&form_token=tok-1&initiator=filetools"), "{}", r.url);
    assert!(r.headers.iter().any(|x| x.name == "X-XWiki-Temporary-Attachment-Support" && x.value == "true"));
    assert!(r.headers.iter().any(|x| x.name == "Content-Type" && x.value == format!("multipart/form-data; boundary={boundary}")));
    // a form token the server does not take (a redirect) and a server without the call are errors of the file, never of the run
    for (wrong, calls) in [("wrong", true), (TOKEN, false)] {
        h.xwiki.browser_calls = calls;
        let e = c.upload_temporary(&mut h, &page(), &file, boundary, wrong).unwrap_err();
        assert_eq!(e.kind, Kind::Page, "{e}");
    }
    // a name that the address of /bin/ cannot carry (a slash, an empty name, `.` and `..`) is refused before any request; a dot, a colon or a backslash goes as one
    // percent-encoded segment, and a server that refuses such an address is an error of the file, which leads to the old way
    let sent = h.requests.len();
    for odd in ["a/b", "", ".", ".."] {
        let page = PageRef(vec!["Docs".into(), odd.into()]);
        assert_eq!(c.upload_temporary(&mut h, &page, &file, boundary, &token).unwrap_err().kind, Kind::Page, "{odd:?}");
    }
    assert_eq!(h.requests.len(), sent);
    h.xwiki.browser_calls = true;
    let dotted = PageRef(vec!["Docs".into(), "v1.2 notes".into(), "a:b".into(), "a\\b".into()]);
    c.upload_temporary(&mut h, &dotted, &file, boundary, &token).unwrap();
    assert!(h.requests.last().unwrap().url.contains("/bin/get/Docs/v1.2%20notes/a%3Ab/a%5Cb/WebHome?"), "{}", h.requests.last().unwrap().url);
    h.xwiki.browser_calls = false;
    assert_eq!(c.upload_temporary(&mut h, &dotted, &file, boundary, &token).unwrap_err().kind, Kind::Page, "a server that refuses the address leads to the old way");
}

// spec: XWIKI-175, XWIKI-171
#[test]
fn xwiki_175_what_the_host_says_of_a_failed_upload_never_carries_the_form_token_or_the_address() {
    let (d, mut h) = host("xwiki-client-upload-secret");
    let output = d.join("out");
    std::fs::create_dir_all(&output).unwrap();
    h.output = Some(output.clone());
    let file = crate::files::write_upload(&output.to_string_lossy(), &crate::multipart::body("----ShaleXWikiAAA", "a.png", b"BYTES")).unwrap();
    h.xwiki.fail_upload_with_url = true;
    let mut c = client(Login::Basic);
    let e = c.upload_temporary(&mut h, &page(), &file, "----ShaleXWikiAAA", TOKEN).unwrap_err();
    assert!(!e.message.contains(TOKEN) && !e.message.contains("form_token") && !e.message.contains("/bin/get/") && !e.message.contains(SERVER), "{e}");
    assert!(h.requests.iter().any(|r| r.url.contains("form_token=tok-1")), "the request itself did carry the token");
}

// spec: XWIKI-171, XWIKI-173
#[test]
fn xwiki_171_the_page_and_its_files_come_in_one_answer_also_for_a_hidden_page_and_an_older_server_gives_the_page_alone() {
    let (_d, mut h) = host("xwiki-client-page-files");
    h.xwiki.put_page("Docs.Note", "T", "x", (1, 1), "a");
    h.xwiki.pages.get_mut("Docs.Note").unwrap().attachments.insert("a.png".into(), Default::default());
    h.xwiki.pages.get_mut("Docs.Note").unwrap().hidden = true;
    let mut c = client(Login::Basic);
    let r = c.page_and_files(&mut h, &page()).unwrap().unwrap();
    assert_eq!((r.hidden, r.files.as_deref().map(|f| f.iter().map(|a| (a.name.as_str(), a.version.as_str())).collect::<Vec<_>>())), (true, Some(vec![("a.png", "1.0")])), "the files of a hidden page are in the answer");
    assert!(h.requests.last().unwrap().url.ends_with("/pages/WebHome?attachments=true"));
    assert_eq!(c.files_of(&mut h, &page()).unwrap().len(), 1);
    // a name the answer lacks still needs the 404 of the file itself
    let found = c.attachments_named(&mut h, &page(), r.files.as_deref(), &["a.png", "b.png"]).unwrap();
    assert_eq!(found, [("a.png".to_string(), Here::Listed("1.0".into())), ("b.png".to_string(), Here::Gone)]);
    // an older server does not know the parameter: no `files`
    h.xwiki.no_attachments_param = true;
    assert_eq!(c.page_and_files(&mut h, &page()).unwrap().unwrap().files, None);
    assert!(c.page_and_files(&mut h, &PageRef(vec!["Docs".into(), "none".into()])).unwrap().is_none());
}
