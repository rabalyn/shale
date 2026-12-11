//! XWIKI-010 to XWIKI-013, XWIKI-020: the requests, the words of a refusal, the limits.

use super::client::{attachments_of, edit_right_of, pages_found, remote_of, Client, Kind, Put, Target, MAX_PAGE};
use super::names::PageRef;
use crate::http_curl::tests::mock_http_with;
use crate::secret::Secret;

fn client(base: &str) -> Client {
    Client::new(base, "", "ada", Secret::new("pw-secret")).unwrap().without_waiting()
}

fn page() -> PageRef {
    PageRef(vec!["Docs".into(), "A b".into()])
}

const PAGE_XML: &str = "<page xmlns=\"http://www.xwiki.org\"><title>t</title><version>2.1</version><author>XWiki.ada</author><modified>2026-12-02T08:00:00Z</modified></page>";

// spec: XWIKI-010
#[test]
fn xwiki_010_the_address_is_https_or_this_computer_the_password_is_not_in_debug_output_and_basic_auth_is_sent() {
    assert!(Client::new("http://wiki.example.org", "", "ada", Secret::new("x")).is_err(), "plain http to another computer");
    assert!(Client::new("https://wiki.example.org", "", "", Secret::new("x")).is_err(), "no user");
    assert!(Client::new("https://wiki.example.org", "bad wiki!", "ada", Secret::new("x")).is_err());
    let c = Client::new("https://wiki.example.org/", "", "ada", Secret::new("pw-secret")).unwrap();
    let shown = format!("{c:?}");
    assert!(!shown.contains("pw-secret") && shown.contains("***"), "{shown}");
    let (base, h) = mock_http_with(1, |_, _, headers, _| {
        assert!(headers.to_ascii_lowercase().contains("authorization: basic"), "{headers}");
        (200, "XWiki-User: xwiki:XWiki.ada\r\n".into(), "<xwiki xmlns=\"http://www.xwiki.org\"><version>17.10.15</version></xwiki>".into())
    });
    assert_eq!(client(&base).check().unwrap(), "17.10.15");
    assert_eq!(h.join().unwrap(), ["GET /rest/"]);
}

// spec: XWIKI-012
#[test]
fn xwiki_012_a_refusal_and_a_server_that_is_no_xwiki_say_what_to_check() {
    let (base, _h) = mock_http_with(3, |_, path, _, _| match path {
        "/rest/" => (200, String::new(), "<html>hello</html>".into()),
        _ => (401, String::new(), String::new()),
    });
    let c = client(&base);
    let e = c.check().unwrap_err();
    assert_eq!(e.kind, Kind::Server);
    assert!(e.message.contains("not as an XWiki does"), "{e}");
    let e = c.page(&page()).unwrap_err();
    assert_eq!(e.kind, Kind::Login);
    assert!(e.message.contains("user name or password"), "{e}");
    let (base, _h) = mock_http_with(2, |_, _, _, _| (404, String::new(), String::new()));
    let c = client(&base);
    assert!(c.check().unwrap_err().message.contains("REST API is switched off"));
    assert_eq!(c.page(&page()).unwrap(), None, "no such page");
    let (base, _h) = mock_http_with(2, |_, _, _, _| (403, String::new(), String::new()));
    assert!(client(&base).put_page(&page(), "t", "c", "m", false).unwrap_err().message.contains("403"));
    let (base, _h) = mock_http_with(1, |_, _, _, _| (412, String::new(), String::new()));
    let e = client(&base).put_page(&page(), "t", "c", "m", true).unwrap_err();
    assert_eq!(e.kind, Kind::Locked);
    assert!(e.message.contains("editor"));
}

// spec: XWIKI-012
#[test]
fn xwiki_012_too_many_requests_are_waited_out_three_times_and_then_the_run_stops() {
    let n = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = n.clone();
    let (busy, h) = mock_http_with(2, move |_, _, _, _| {
        if seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
            (429, "Retry-After: 0\r\n".into(), String::new())
        } else {
            (200, "XWiki-User: xwiki:XWiki.ada\r\n".into(), "<xwiki><version>17.10</version></xwiki>".into())
        }
    });
    assert_eq!(client(&busy).check().unwrap(), "17.10", "one 429 and then the answer");
    assert_eq!(h.join().unwrap().len(), 2);
    let (always, h) = mock_http_with(4, |_, _, _, _| (503, "Retry-After: 0\r\n".into(), String::new()));
    let e = client(&always).check().unwrap_err();
    assert_eq!(e.kind, Kind::Server);
    assert!(e.message.contains("too busy"), "{e}");
    assert_eq!(h.join().unwrap().len(), 4, "the first try and three more");
}

// spec: XWIKI-020, XWIKI-006
#[test]
fn xwiki_020_a_page_is_made_with_a_put_of_an_xml_page_in_xwiki_2_1_and_changed_as_a_minor_revision() {
    let (base, h) = mock_http_with(2, |method, path, headers, body| {
        assert_eq!(method, "PUT");
        assert!(headers.to_ascii_lowercase().contains("content-type: application/xml"), "{headers}");
        assert!(body.starts_with("<page xmlns=\"http://www.xwiki.org\"><title>A &amp; &lt;B&gt;</title><syntax>xwiki/2.1</syntax><content>"), "{body}");
        assert!(body.contains("<content>== H ==\n\n**x** &lt;y&gt; &amp;</content><comment>Shale: abc12345</comment>"), "{body}");
        if path.contains("minorRevision") {
            (202, String::new(), PAGE_XML.replace("2.1", "2.2"))
        } else {
            (201, String::new(), PAGE_XML.into())
        }
    });
    let c = client(&base);
    let made = c.put_page(&page(), "A & <B>", "== H ==\n\n**x** <y> &", "Shale: abc12345", false).unwrap();
    assert!(matches!(&made, Put::Created(r) if r.version == "2.1" && r.author == "XWiki.ada"), "{made:?}");
    let changed = c.put_page(&page(), "A & <B>", "== H ==\n\n**x** <y> &", "Shale: abc12345", true).unwrap();
    assert!(matches!(&changed, Put::Changed(r) if r.version == "2.2"), "{changed:?}");
    assert_eq!(h.join().unwrap(), ["PUT /rest/wikis/xwiki/spaces/Docs/spaces/A%20b/pages/WebHome", "PUT /rest/wikis/xwiki/spaces/Docs/spaces/A%20b/pages/WebHome?minorRevision=true"]);
}

// spec: XWIKI-013
#[test]
fn xwiki_013_a_text_over_the_limit_and_an_answer_that_cannot_be_read_are_errors_of_that_page() {
    let c = Client::new("http://127.0.0.1:1", "", "ada", Secret::new("x")).unwrap();
    let e = c.put_page(&page(), "t", &"x".repeat(MAX_PAGE + 1), "m", false).unwrap_err();
    assert_eq!(e.kind, Kind::Page);
    assert!(e.message.contains("larger than 1 MB"), "{e}");
    assert!(remote_of("<page><title>x</title></page>").unwrap_err().message.contains("no version"));
    let deep = format!("{}{}", "<a>".repeat(5000), "</a>".repeat(5000));
    assert!(remote_of(&deep).unwrap_err().message.contains("could not be read"));
    let r = remote_of(PAGE_XML).unwrap();
    assert_eq!((r.version.as_str(), r.author.as_str(), r.modified.as_str()), ("2.1", "XWiki.ada", "2026-12-02T08:00:00Z"));
}

// spec: XWIKI-020
#[test]
fn xwiki_020_an_attachment_is_sent_as_the_bytes_of_the_file() {
    let d = test_dir::TestDir::new("xwiki-client-attach");
    let file = d.join("a.bin");
    std::fs::write(&file, "BYTES").unwrap();
    let (base, h) = mock_http_with(1, |method, path, _, body| {
        assert_eq!((method, body), ("PUT", "BYTES"));
        assert!(path.ends_with("/pages/WebHome/attachments/my%20pic.png"), "{path}");
        (201, String::new(), String::new())
    });
    client(&base).put_attachment(&page(), "my pic.png", &file).unwrap();
    h.join().unwrap();
}

// spec: XWIKI-058
#[test]
fn xwiki_058_the_edit_right_is_read_from_the_answer_to_check_right_and_unknown_when_the_server_says_nothing() {
    let page = |inner: &str| format!("<page xmlns=\"http://www.xwiki.org\"><version>1.1</version>{inner}</page>");
    // the shapes a right may take: attributes, children, or the text; the one place that reads them is `edit_right_of`
    assert_eq!(edit_right_of(&page("<rights><right name=\"edit\" value=\"true\"/></rights>")), Some(true));
    assert_eq!(edit_right_of(&page("<rights><right name=\"edit\" value=\"false\"/></rights>")), Some(false));
    assert_eq!(edit_right_of(&page("<rights><right><name>edit</name><allowed>true</allowed></right></rights>")), Some(true));
    assert_eq!(edit_right_of(&page("<rights><right name=\"Edit\">false</right></rights>")), Some(false));
    // a right that is not the edit right, an answer with none, and no XML: unknown, never a guess
    assert_eq!(edit_right_of(&page("<rights><right name=\"view\" value=\"true\"/></rights>")), None);
    assert_eq!(edit_right_of(&page("")), None);
    assert_eq!(edit_right_of("not xml"), None);
    assert_eq!(edit_right_of(&page("<rights><right name=\"edit\" value=\"maybe\"/></rights>")), None);
}

// spec: XWIKI-058
#[test]
fn xwiki_058_the_target_asks_the_page_with_check_right_and_a_missing_page_is_no_error() {
    let (base, h) =
        mock_http_with(2, |_, path, _, _| if path.contains("Gone") { (404, String::new(), String::new()) } else { (200, String::new(), PAGE_XML.replace("</page>", "<rights><right name=\"edit\" value=\"true\"/></rights></page>")) });
    let c = client(&base);
    assert_eq!(c.target(&page()).unwrap(), Target { exists: true, may_edit: Some(true) });
    assert_eq!(c.target(&PageRef(vec!["Gone".into()])).unwrap(), Target { exists: false, may_edit: None });
    assert_eq!(h.join().unwrap(), ["GET /rest/wikis/xwiki/spaces/Docs/spaces/A%20b/pages/WebHome?checkRight=edit", "GET /rest/wikis/xwiki/spaces/Gone/pages/WebHome?checkRight=edit"]);
}

// spec: XWIKI-062, XWIKI-012
#[test]
fn xwiki_062_a_basic_login_the_server_treats_as_a_guest_is_refused_in_words_and_a_good_one_names_its_user() {
    // a wrong password is a guest to a stock XWiki: 200 and a version, but no XWiki-User header
    let (base, h) = mock_http_with(1, |_, _, _, _| (200, String::new(), "<xwiki xmlns=\"http://www.xwiki.org\"><version>18.4.8</version></xwiki>".into()));
    let c = client(&base);
    let e = c.check().unwrap_err();
    assert_eq!(e.kind, Kind::Login);
    assert!(e.message.contains("user name or password is wrong, or the account may not sign in"), "{e}");
    assert_eq!(c.session_user(), None);
    assert_eq!(h.join().unwrap(), ["GET /rest/"], "nothing else was asked for");
    // the header names the user
    let (base, _h) = mock_http_with(1, |_, _, _, _| (200, "XWiki-User: xwiki:XWiki.ada\r\n".into(), "<xwiki xmlns=\"http://www.xwiki.org\"><version>18.4.8</version></xwiki>".into()));
    let c = client(&base);
    assert_eq!(c.check().unwrap(), "18.4.8");
    assert_eq!(c.session_user().as_deref(), Some("xwiki:XWiki.ada"));
}

// spec: XWIKI-063, XWIKI-067
#[test]
fn xwiki_063_an_attachment_is_deleted_with_a_delete_of_its_url_and_no_body_and_a_refusal_is_the_one_attachments() {
    let (base, h) = mock_http_with(4, |method, path, headers, body| {
        assert_eq!((method, body), ("DELETE", ""));
        assert!(!headers.to_ascii_lowercase().contains("xwiki-form-token"), "Basic sends no form token: {headers}");
        match path.rsplit('/').next().unwrap() {
            "my%20pic.png" => (204, String::new(), String::new()),
            "gone.png" => (404, String::new(), String::new()),
            "locked.png" => (403, String::new(), String::new()),
            _ => (500, String::new(), String::new()),
        }
    });
    let c = client(&base);
    c.delete_attachment(&page(), "my pic.png").unwrap();
    c.delete_attachment(&page(), "gone.png").unwrap();
    let e = c.delete_attachment(&page(), "locked.png").unwrap_err();
    assert_eq!(e.kind, Kind::Page, "no right to delete is not the end of the run: {e}");
    assert!(e.message.contains("locked.png") && e.message.contains("403"), "{e}");
    assert_eq!(c.delete_attachment(&page(), "boom.png").unwrap_err().kind, Kind::Page);
    let seen = h.join().unwrap();
    assert_eq!(seen[0], "DELETE /rest/wikis/xwiki/spaces/Docs/spaces/A%20b/pages/WebHome/attachments/my%20pic.png");
    // a refused login still stops the run
    let (base, _h) = mock_http_with(1, |_, _, _, _| (401, String::new(), String::new()));
    assert_eq!(client(&base).delete_attachment(&page(), "a.png").unwrap_err().kind, Kind::Login);
    // the stock 18.4.8 answers a signed-in user without the right with 401 too: the `XWiki-User` header tells it from a wrong password
    let (base, _h) = mock_http_with(2, |_, _, _, _| (401, "XWiki-User: xwiki:XWiki.ada\r\n".into(), String::new()));
    let e = client(&base).delete_attachment(&page(), "a.png").unwrap_err();
    assert!(e.kind == Kind::Page && e.message.contains("401"), "{e}");
    assert!(client(&base).put_page(&page(), "t", "c", "m", false).unwrap_err().message.contains("may not do that"), "a page the user may not edit is no wrong password");
}

// spec: XWIKI-064
#[test]
fn xwiki_064_the_attachments_of_a_page_are_listed_with_their_versions() {
    let (base, h) = mock_http_with(2, |_, path, _, _| {
        if path.contains("Gone") {
            return (404, String::new(), String::new());
        }
        let list = "<attachments xmlns=\"http://www.xwiki.org\"><attachment><id>xwiki:Docs.A b@my pic.png</id><name>my pic.png</name><version>1.3</version><size>5</size></attachment><attachment><name>b.bin</name><version>2.1</version></attachment><attachment><version>9.9</version></attachment></attachments>";
        (200, String::new(), list.into())
    });
    let c = client(&base);
    let list = c.attachments(&page()).unwrap();
    assert_eq!(list.iter().map(|a| (a.name.as_str(), a.version.as_str())).collect::<Vec<_>>(), [("my pic.png", "1.3"), ("b.bin", "2.1")], "one with no name is left out");
    assert!(c.attachments(&PageRef(vec!["Gone".into()])).unwrap().is_empty(), "no such page, no attachments");
    assert_eq!(h.join().unwrap()[0], "GET /rest/wikis/xwiki/spaces/Docs/spaces/A%20b/pages/WebHome/attachments");
    assert!(attachments_of("<a>").is_err());
}

// spec: XWIKI-066
#[test]
fn xwiki_066_the_search_names_the_pages_that_show_the_file_and_the_page_itself_is_not_another_page() {
    let shape = "<searchResults xmlns=\"http://www.xwiki.org\"><searchResult><id>xwiki:A.B.WebHome</id></searchResult><searchResult><id>x</id><pageFullName>C.WebHome</pageFullName></searchResult><searchResult/></searchResults>";
    assert_eq!(pages_found(shape), Some(vec!["A.B.WebHome".to_string(), "C.WebHome".to_string()]));
    assert_eq!(pages_found("not xml"), None);
    let (base, h) = mock_http_with(3, |_, path, _, _| {
        if path.contains("Gone") {
            return (404, String::new(), String::new());
        }
        let found =
            if path.contains("pic.png") { "<searchResult><id>xwiki:Docs.A b.WebHome</id></searchResult><searchResult><id>xwiki:Other.WebHome</id></searchResult>" } else { "<searchResult><id>xwiki:Docs.A b.WebHome</id></searchResult>" };
        (200, String::new(), format!("<searchResults xmlns=\"http://www.xwiki.org\">{found}</searchResults>"))
    });
    let c = client(&base);
    assert_eq!(c.shown_elsewhere(&page(), "pic.png"), Ok(Some("Other.WebHome".to_string())), "the page itself is not another page");
    assert_eq!(c.shown_elsewhere(&page(), "other.png"), Ok(None), "only the page itself names it");
    assert_eq!(c.shown_elsewhere(&PageRef(vec!["Gone".into()]), "pic.png"), Ok(None), "a server with no query resource (404): nothing can be known, the delete goes on");
    let asked = h.join().unwrap();
    assert!(asked[0].starts_with("GET /rest/wikis/xwiki/query"), "{asked:?}");
}

// spec: XWIKI-066
#[test]
fn xwiki_066_the_query_names_the_reference_and_the_file_with_the_characters_solr_takes_as_syntax_escaped() {
    let (base, h) = mock_http_with(1, |_, path, _, _| {
        let q = path.split(['?', '&']).find_map(|kv| kv.strip_prefix("q=")).map(crate::media::percent_decode).unwrap();
        assert_eq!(q, r"links:*My\\.Space.A\ b.WebHome@pic\ \(1\).png");
        (200, String::new(), "<searchResults xmlns=\"http://www.xwiki.org\"/>".into())
    });
    let c = client(&base);
    assert_eq!(c.shown_elsewhere(&PageRef(vec!["My.Space".into(), "A b".into()]), "pic (1).png"), Ok(None));
    h.join().unwrap();
}

// spec: XWIKI-066
#[test]
fn xwiki_066_a_search_that_fails_or_cannot_be_read_is_an_error_not_an_answer() {
    let (base, _h) = mock_http_with(3, |_, path, _, _| {
        if path.contains("Five") {
            (500, String::new(), String::new())
        } else if path.contains("Bad") {
            (200, String::new(), "not xml".into())
        } else {
            (403, String::new(), String::new())
        }
    });
    let c = client(&base);
    assert!(c.shown_elsewhere(&PageRef(vec!["Five".into()]), "a.png").unwrap_err().contains("500"));
    assert!(c.shown_elsewhere(&PageRef(vec!["Bad".into()]), "a.png").unwrap_err().contains("could not be read"));
    assert!(c.shown_elsewhere(&PageRef(vec!["Other".into()]), "a.png").is_err(), "a 403 on the read");
}
