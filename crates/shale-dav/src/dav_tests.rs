//! Tests of the DAV wire helper (EXT-191), on sample answers written out as text. They are the cases of today's `calendar/dav.rs`
//! (the listing of calendars, the task lists, the read-only calendars, the addresses, the nesting limit) and the cases CardDAV adds.

use crate::*;

const CALENDARS: &str = r##"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:a="http://apple.com/ns/ical/" xmlns:cs="http://calendarserver.org/ns/">
  <d:response><d:href>/cal/tasks/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/><c:calendar/></d:resourcetype><c:supported-calendar-component-set><c:comp name="VTODO"/></c:supported-calendar-component-set></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
  <d:response><d:href>/cal/holidays/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/><c:calendar/></d:resourcetype><c:supported-calendar-component-set><c:comp name="VEVENT"/></c:supported-calendar-component-set><d:current-user-privilege-set><d:privilege><d:read/></d:privilege></d:current-user-privilege-set><a:calendar-color>#ff00aaff</a:calendar-color><cs:getctag>c-7</cs:getctag></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat><d:propstat><d:prop><d:displayname/></d:prop><d:status>HTTP/1.1 404 Not Found</d:status></d:propstat></d:response>
  <d:response><d:href>/cal/work/</d:href><d:propstat><d:prop><d:displayname>Work &amp; more</d:displayname><d:resourcetype><d:collection/><c:calendar/></d:resourcetype><d:current-user-privilege-set><d:privilege><d:read/></d:privilege><d:privilege><d:write/></d:privilege></d:current-user-privilege-set></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
  <d:response><d:href>/cal/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop></d:propstat></d:response>
</d:multistatus>"##;

fn find<'a>(m: &'a Multistatus, href: &str) -> &'a Response {
    m.responses.iter().find(|r| r.href == href).unwrap_or_else(|| panic!("no response {href}"))
}

// spec: EXT-191
#[test]
fn ext_191_a_calendar_listing_gives_names_colours_tags_and_the_read_only_state() {
    let m = Multistatus::parse(CALENDARS).unwrap();
    assert_eq!(m.responses.len(), 4);
    let work = find(&m, "/cal/work/");
    assert!(work.is_calendar() && !work.is_addressbook() && work.holds_events());
    assert_eq!((work.display_name().as_deref(), work.read_only()), (Some("Work & more"), Some(false)));
    let holidays = find(&m, "/cal/holidays/");
    assert_eq!((holidays.read_only(), holidays.color().as_deref(), holidays.ctag().as_deref()), (Some(true), Some("#ff00aa"), Some("c-7")), "the alpha of the colour is cut");
    assert_eq!(holidays.display_name(), None, "a property the server did not find (404 propstat) is not taken");
    let tasks = find(&m, "/cal/tasks/");
    assert!(tasks.is_calendar() && !tasks.holds_events(), "a list of tasks only can't hold events");
    let home = find(&m, "/cal/");
    assert!(!home.is_calendar() && home.read_only().is_none() && home.holds_events());
    assert_eq!(m.sync_token, None);
}

// spec: EXT-191
#[test]
fn ext_191_a_calendar_element_of_another_namespace_is_not_a_calendar_and_a_dtd_is_refused() {
    let other = r#"<d:multistatus xmlns:d="DAV:" xmlns:o="urn:other"><d:response><d:href>/o/</d:href><d:propstat><d:prop><d:resourcetype><o:calendar/><o:addressbook/></d:resourcetype></d:prop></d:propstat></d:response></d:multistatus>"#;
    let m = Multistatus::parse(other).unwrap();
    assert!(!m.responses[0].is_calendar() && !m.responses[0].is_addressbook());
    let e = Multistatus::parse(r#"<!DOCTYPE x [<!ENTITY a "b">]><d:multistatus xmlns:d="DAV:">&a;</d:multistatus>"#).unwrap_err();
    assert!(e.starts_with("the server's answer could not be read ("), "{e}");
    assert!(Multistatus::parse("this is no XML").is_err());
    assert!(Multistatus::parse("").is_err());
}

// spec: EXT-191, DEV-038
#[test]
fn ext_191_an_answer_nested_too_deeply_is_an_error_in_words() {
    let deep = format!("<d:multistatus xmlns:d=\"DAV:\">{}{}</d:multistatus>", "<d:response>".repeat(5000), "</d:response>".repeat(5000));
    let e = Multistatus::parse(&deep).unwrap_err();
    assert!(e.starts_with("the server's answer could not be read (the XML is nested too deeply"), "{e}");
}

// spec: EXT-191, DEV-038
#[test]
fn ext_191_an_answer_with_too_many_attributes_or_namespaces_is_an_error_in_words() {
    let attributes: String = (0..257).map(|i| format!(" a{i}=\"1\"")).collect();
    let e = Multistatus::parse(&format!("<d:multistatus xmlns:d=\"DAV:\"{attributes}/>")).unwrap_err();
    assert!(e.starts_with("the server's answer could not be read (the XML has an element with too many attributes (more than 256)"), "{e}");
    let namespaces: String = (0..256).map(|i| format!(" xmlns:p{i}=\"u{i}\"")).collect();
    let e = Multistatus::parse(&format!("<d:multistatus xmlns:d=\"DAV:\"{namespaces}/>")).unwrap_err();
    assert!(e.starts_with("the server's answer could not be read (the XML declares too many namespaces (more than 256)"), "{e}");
    assert!(Multistatus::parse(&format!("<d:multistatus xmlns:d=\"DAV:\"{}/>", &namespaces[..namespaces.rfind(" xmlns:p255").unwrap()])).is_ok(), "256 declarations are read");
}

// spec: EXT-191
#[test]
fn ext_191_the_principal_and_the_home_set_are_read_for_both_families() {
    let x = r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:card="urn:ietf:params:xml:ns:carddav"><d:response><d:href>/</d:href><d:propstat><d:prop>
      <d:current-user-principal><d:href>/principals/users/shale/</d:href></d:current-user-principal>
      <c:calendar-home-set><d:href>/calendars/shale/</d:href></c:calendar-home-set>
      <card:addressbook-home-set><d:href>/addressbooks/shale/</d:href></card:addressbook-home-set>
    </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#;
    let m = Multistatus::parse(x).unwrap();
    let r = &m.responses[0];
    assert_eq!(r.principal().as_deref(), Some("/principals/users/shale/"));
    assert_eq!(r.home_set(Kind::Calendar).as_deref(), Some("/calendars/shale/"));
    assert_eq!(r.home_set(Kind::AddressBook).as_deref(), Some("/addressbooks/shale/"));
    let listing = Multistatus::parse(CALENDARS).unwrap();
    let none = &listing.responses[0];
    assert_eq!((none.principal(), none.home_set(Kind::Calendar)), (None, None));
}

// spec: EXT-191
#[test]
fn ext_191_an_address_book_is_told_apart_and_its_contacts_are_read() {
    let x = r#"<d:multistatus xmlns:d="DAV:" xmlns:card="urn:ietf:params:xml:ns:carddav">
      <d:response><d:href>/ab/main/</d:href><d:propstat><d:prop><d:displayname>Contacts</d:displayname><d:resourcetype><d:collection/><card:addressbook/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
      <d:response><d:href>/ab/main/ann.vcf</d:href><d:propstat><d:prop><d:getetag>"e9"</d:getetag><card:address-data>BEGIN:VCARD
FN:Ann
END:VCARD
</card:address-data></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
    </d:multistatus>"#;
    let m = Multistatus::parse(x).unwrap();
    let book = find(&m, "/ab/main/");
    assert!(book.is_addressbook() && !book.is_calendar() && book.is_collection_of(Kind::AddressBook) && !book.is_collection_of(Kind::Calendar));
    assert_eq!(book.display_name().as_deref(), Some("Contacts"));
    let ann = find(&m, "/ab/main/ann.vcf");
    assert_eq!(ann.etag().as_deref(), Some("\"e9\""));
    assert!(ann.address_data().unwrap().starts_with("BEGIN:VCARD\nFN:Ann"));
    assert!(collection_props(Kind::AddressBook).contains("<d:resourcetype/>"), "an address book is told apart by its resourcetype, which the property set asks for");
}

// spec: EXT-191
#[test]
fn ext_191_a_sync_answer_has_its_token_the_changed_resources_and_the_removed_ones() {
    let x = r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
      <d:response><d:href>/cal/work/a.ics</d:href><d:propstat><d:prop><d:getetag>"v2"</d:getetag></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
      <d:response><d:href>/cal/work/gone.ics</d:href><d:status>HTTP/1.1 404 Not Found</d:status></d:response>
      <d:sync-token>http://example.com/sync/42</d:sync-token>
    </d:multistatus>"#;
    let m = Multistatus::parse(x).unwrap();
    assert_eq!(m.sync_token.as_deref(), Some("http://example.com/sync/42"));
    let a = find(&m, "/cal/work/a.ics");
    assert_eq!((a.etag().as_deref(), a.is_removed(), a.status), (Some("\"v2\""), false, None));
    let gone = find(&m, "/cal/work/gone.ics");
    assert!(gone.is_removed() && gone.status == Some(404) && gone.props.is_empty());
}

// spec: EXT-191
#[test]
fn ext_191_the_data_of_an_event_and_its_version_come_with_the_response_and_a_bad_version_is_dropped() {
    let x = "<d:multistatus xmlns:d=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:caldav\"><d:response><d:href>/c/a.ics</d:href><d:propstat><d:prop><d:getetag> \"x1\" </d:getetag><c:calendar-data>BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n</c:calendar-data></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response><d:response><d:href>/c/b.ics</d:href><d:propstat><d:prop><d:getetag>%header{x}</d:getetag></d:prop></d:propstat></d:response></d:multistatus>";
    let m = Multistatus::parse(x).unwrap();
    let a = find(&m, "/c/a.ics");
    assert_eq!(a.etag().as_deref(), Some("\"x1\""));
    // an XML parser reads a line end as a line feed (XML 1.0, 2.11); the parser of the events takes both
    assert_eq!(a.calendar_data(), Some("BEGIN:VCALENDAR\nEND:VCALENDAR\n"));
    assert_eq!(find(&m, "/c/b.ics").etag(), None);
    assert_eq!(clean_etag("a\u{7}b"), None);
}

// spec: EXT-191
#[test]
fn ext_191_the_request_bodies_are_xml_and_carry_what_was_asked() {
    fn ok(body: &str) -> roxmltree::Document<'_> {
        roxmltree::Document::parse(body).unwrap_or_else(|e| panic!("{e}: {body}"))
    }
    ok(&propfind_body(collection_props(Kind::Calendar)));
    ok(&propfind_body(&format!("{}{}", home_props(Kind::AddressBook), STATE_PROPS)));
    let q = calendar_query_body(1_767_225_600, 1_798_761_600);
    ok(&q);
    assert!(q.contains(r#"<c:time-range start="20260101T000000Z" end="20270101T000000Z"/>"#), "{q}");
    ok(&addressbook_query_body());
    assert!(addressbook_query_body().contains("addressbook-query"));
    let s = sync_collection_body(Some("tok&<1>"));
    assert!(ok(&s).root_element().tag_name().name() == "sync-collection" && s.contains("tok&amp;&lt;1&gt;"), "{s}");
    assert!(sync_collection_body(None).contains("<d:sync-token></d:sync-token>"), "the first sync asks with an empty token");
    let g = multiget_body(Kind::Calendar, &["/c/a.ics", "/c/b&c.ics"]);
    ok(&g);
    assert!(g.contains("calendar-multiget") && g.contains("<d:href>/c/b&amp;c.ics</d:href>"), "{g}");
    let g = multiget_body(Kind::AddressBook, &["/ab/x.vcf"]);
    ok(&g);
    assert!(g.contains("addressbook-multiget") && g.contains("address-data"));
    assert_eq!(xml_escape("a&b<c>\"d'"), "a&amp;b&lt;c&gt;&quot;d&apos;");
}

// spec: EXT-191
#[test]
fn ext_191_an_href_is_made_absolute_and_a_foreign_one_is_left_for_the_caller_to_judge() {
    assert_eq!(resolve("https://h.example/a/b/", "c/"), "https://h.example/a/b/c/");
    assert_eq!(resolve("https://h.example/a/b/", "/x/"), "https://h.example/x/");
    assert_eq!(resolve("https://h.example", "http://o.example/y"), "http://o.example/y");
    assert_eq!(resolve("https://h.example/a/", "//o.example/y"), "https://o.example/y");
    assert_eq!(resolve("https://h.example/a/", "file:///etc/passwd"), "file:///etc/passwd");
    assert_eq!(resolve("https://h.example/a/b", "  c.ics "), "https://h.example/a/c.ics");
    assert_eq!(resolve("https://h.example", "c.ics"), "https://h.example/c.ics");
}

// spec: EXT-191, CAL-005, SEC-008
#[test]
fn ext_191_a_resource_name_is_the_uid_when_plain_and_else_cut_and_hashed_so_two_uids_never_share_a_file() {
    assert_eq!(resource_name("abc-123_x.y", "ics"), "abc-123_x.y.ics");
    assert_eq!(resource_name("abc", "vcf"), "abc.vcf");
    let (a, b) = (resource_name("a/b c@example.org", "ics"), resource_name("a/b c@example.com", "ics"));
    assert_ne!(a, b);
    assert!(a.starts_with("a_b_c_example_org-") && a.ends_with(".ics") && !a.contains('/') && !a.contains(' '), "{a}");
    let long = "u".repeat(101);
    let n = resource_name(&long, "ics");
    assert!(n.len() < 90 && n.contains('-'), "{n}");
    for odd in ["", ".hidden", "..", "a\u{0}b"] {
        let n = resource_name(odd, "ics");
        assert!(n.contains('-') && !n.starts_with('.') && !n.contains('/'), "{odd:?} -> {n}");
    }
    assert_eq!(resource_name("same", "ics"), resource_name("same", "ics"));
}
