//! A pure wire helper for WebDAV, CalDAV and CardDAV (EXT-191, #1023, #1237): it reads the XML a server answers with and builds the
//! bodies of the requests, and does nothing else. **No network, no state**: the add-on sends the requests through the host's
//! `http/request` (EXT-062), decides which server an address may name (EXT-084, SEC-051) and says a status in words (CAL-019).
//!
//! * [`Multistatus::parse`] reads a `207` answer into owned [`Response`]s, with questions the callers ask (is it a calendar, is it
//!   an address book, may it be written, what are its name, colour, ctag and sync token, what is the event's version and data).
//! * [`propfind_body`], [`calendar_query_body`], [`addressbook_query_body`], [`sync_collection_body`] and [`multiget_body`] build
//!   the request bodies.
//! * [`resolve`], [`resource_name`] and [`clean_etag`] are the small address and name rules of CalDAV today.
//!
//! An answer from outside is untrusted input: [`Multistatus::parse`] refuses a document type declaration and a nesting beyond the
//! limit of DEV-038 (see `dav_xml`).

mod dav_xml;
use roxmltree::Node;
use shale_ical::utc_stamp;

/// The namespace of WebDAV.
pub const DAV: &str = "DAV:";
/// The namespace of CalDAV (RFC 4791).
pub const CALDAV: &str = "urn:ietf:params:xml:ns:caldav";
/// The namespace of CardDAV (RFC 6352).
pub const CARDDAV: &str = "urn:ietf:params:xml:ns:carddav";
/// The namespace of the calendar server's extensions (`getctag`).
pub const CS: &str = "http://calendarserver.org/ns/";
/// The namespace of Apple's calendar extensions (`calendar-color`).
pub const APPLE: &str = "http://apple.com/ns/ical/";

/// What a collection holds: events (a calendar) or contacts (an address book).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Calendar,
    AddressBook,
}

/// An element inside a property, with its attributes (a `comp name="VEVENT"`, a `privilege`'s `write`, a `resourcetype`'s
/// `calendar`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Element {
    pub ns: String,
    pub name: String,
    pub attributes: Vec<(String, String)>,
}

impl Element {
    pub fn is(&self, ns: &str, name: &str) -> bool {
        self.ns == ns && self.name == name
    }

    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

/// One property of a response, as the server found it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prop {
    pub ns: String,
    pub name: String,
    /// All the text inside the property, as it is (not trimmed).
    pub text: String,
    /// The `DAV:href` values inside it (the principal, a home set).
    pub hrefs: Vec<String>,
    /// The elements inside it, at any depth, in document order.
    pub elements: Vec<Element>,
}

/// One `<response>` of a multistatus answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Response {
    /// The address as the server wrote it (relative or absolute; see [`resolve`]).
    pub href: String,
    /// The response's own status code (a sync answer says `404` for a removed resource); none when it has none.
    pub status: Option<u16>,
    /// The properties of the propstats with a 2xx status (or none).
    pub props: Vec<Prop>,
}

/// A parsed `207` answer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Multistatus {
    pub responses: Vec<Response>,
    /// The `sync-token` of a `sync-collection` answer.
    pub sync_token: Option<String>,
}

fn is_el(n: &Node, ns: &str, name: &str) -> bool {
    n.is_element() && n.tag_name().name() == name && n.tag_name().namespace() == Some(ns)
}

fn child<'a, 'i>(n: Node<'a, 'i>, ns: &str, name: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|c| is_el(c, ns, name))
}

fn text_of(n: Node) -> String {
    n.descendants().filter(|d| d.is_text()).filter_map(|d| d.text()).collect()
}

/// The code of a status line (`HTTP/1.1 200 OK`).
fn status_code(s: &str) -> Option<u16> {
    s.split_whitespace().nth(1).and_then(|c| c.parse().ok())
}

fn prop_of(p: Node) -> Prop {
    let hrefs = p.descendants().filter(|d| is_el(d, DAV, "href")).map(|h| text_of(h).trim().to_string()).collect();
    let elements = p
        .descendants()
        .filter(|d| d.is_element() && *d != p)
        .map(|d| Element { ns: d.tag_name().namespace().unwrap_or_default().to_string(), name: d.tag_name().name().to_string(), attributes: d.attributes().map(|a| (a.name().to_string(), a.value().to_string())).collect() })
        .collect();
    Prop { ns: p.tag_name().namespace().unwrap_or_default().to_string(), name: p.tag_name().name().to_string(), text: text_of(p), hrefs, elements }
}

fn response_of(r: Node) -> Response {
    let href = child(r, DAV, "href").map(text_of).unwrap_or_default().trim().to_string();
    let status = child(r, DAV, "status").and_then(|s| status_code(&text_of(s)));
    let props = r
        .children()
        .filter(|c| is_el(c, DAV, "propstat"))
        .filter(|ps| child(*ps, DAV, "status").map(|s| status_code(&text_of(s)).is_some_and(|c| (200..300).contains(&c))).unwrap_or(true))
        .filter_map(|ps| child(ps, DAV, "prop"))
        .flat_map(|prop| prop.children().filter(|c| c.is_element()).map(prop_of).collect::<Vec<_>>())
        .collect();
    Response { href, status, props }
}

impl Multistatus {
    /// Read a multistatus answer. A document nested too deeply, with a document type declaration, or not XML is an error in words.
    pub fn parse(xml: &str) -> Result<Multistatus, String> {
        let doc = dav_xml::parse(xml).map_err(|e| format!("the server's answer could not be read ({e})"))?;
        let responses = doc.descendants().filter(|n| is_el(n, DAV, "response")).map(response_of).collect();
        let sync_token = doc.root_element().children().find(|c| is_el(c, DAV, "sync-token")).map(|t| text_of(t).trim().to_string()).filter(|t| !t.is_empty());
        Ok(Multistatus { responses, sync_token })
    }
}

impl Response {
    pub fn prop(&self, ns: &str, name: &str) -> Option<&Prop> {
        self.props.iter().find(|p| p.ns == ns && p.name == name)
    }

    /// The text of a property, trimmed; none when it is missing or empty.
    pub fn prop_text(&self, ns: &str, name: &str) -> Option<String> {
        self.prop(ns, name).map(|p| p.text.trim().to_string()).filter(|t| !t.is_empty())
    }

    /// The first `DAV:href` inside a property (`current-user-principal`, `calendar-home-set`).
    pub fn prop_href(&self, ns: &str, name: &str) -> Option<String> {
        self.prop(ns, name).and_then(|p| p.hrefs.first()).cloned().filter(|h| !h.is_empty())
    }

    /// The server says the resource is gone (a `404` response of a sync answer).
    pub fn is_removed(&self) -> bool {
        self.status == Some(404)
    }

    fn resource_is(&self, ns: &str, name: &str) -> bool {
        self.prop(DAV, "resourcetype").is_some_and(|rt| rt.elements.iter().any(|e| e.is(ns, name)))
    }

    /// A calendar collection (its resourcetype has `caldav:calendar`; another namespace's `calendar` is not one).
    pub fn is_calendar(&self) -> bool {
        self.resource_is(CALDAV, "calendar")
    }

    /// An address book (its resourcetype has `carddav:addressbook`).
    pub fn is_addressbook(&self) -> bool {
        self.resource_is(CARDDAV, "addressbook")
    }

    /// Can hold events: no `supported-calendar-component-set`, an empty one, or one with `VEVENT` (a list of tasks only can't).
    pub fn holds_events(&self) -> bool {
        match self.prop(CALDAV, "supported-calendar-component-set") {
            None => true,
            Some(set) => {
                let comps: Vec<&Element> = set.elements.iter().filter(|e| e.is(CALDAV, "comp")).collect();
                comps.is_empty() || comps.iter().any(|c| c.attribute("name").is_some_and(|n| n.eq_ignore_ascii_case("VEVENT")))
            }
        }
    }

    /// From `current-user-privilege-set`: writable when it has `write`, `write-content` or `all`; none when the server didn't say.
    pub fn read_only(&self) -> Option<bool> {
        self.prop(DAV, "current-user-privilege-set").map(|set| !set.elements.iter().any(|e| e.is(DAV, "write") || e.is(DAV, "write-content") || e.is(DAV, "all")))
    }

    pub fn display_name(&self) -> Option<String> {
        self.prop_text(DAV, "displayname")
    }

    /// The calendar's colour as `#RRGGBB` (a server may add an alpha, which is cut); none for anything else.
    pub fn color(&self) -> Option<String> {
        self.prop_text(APPLE, "calendar-color").filter(|c| c.len() >= 7 && c.starts_with('#') && c.is_char_boundary(7) && c[1..7].chars().all(|h| h.is_ascii_hexdigit())).map(|c| c[..7].to_string())
    }

    /// The collection's `getctag`.
    pub fn ctag(&self) -> Option<String> {
        self.prop_text(CS, "getctag")
    }

    /// The collection's `sync-token` property (a sync answer's own token is [`Multistatus::sync_token`]).
    pub fn sync_token(&self) -> Option<String> {
        self.prop_text(DAV, "sync-token")
    }

    /// The version tag of a resource (`getetag`), as [`clean_etag`] allows it.
    pub fn etag(&self) -> Option<String> {
        self.prop_text(DAV, "getetag").and_then(|e| clean_etag(&e))
    }

    /// The text of a `calendar-data`, as the server sent it.
    pub fn calendar_data(&self) -> Option<&str> {
        self.prop(CALDAV, "calendar-data").map(|p| p.text.as_str())
    }

    /// The text of an `address-data`, as the server sent it.
    pub fn address_data(&self) -> Option<&str> {
        self.prop(CARDDAV, "address-data").map(|p| p.text.as_str())
    }

    /// The user's principal (`current-user-principal`).
    pub fn principal(&self) -> Option<String> {
        self.prop_href(DAV, "current-user-principal")
    }

    /// Where the user's collections of a kind are (`calendar-home-set`, `addressbook-home-set`).
    pub fn home_set(&self, kind: Kind) -> Option<String> {
        match kind {
            Kind::Calendar => self.prop_href(CALDAV, "calendar-home-set"),
            Kind::AddressBook => self.prop_href(CARDDAV, "addressbook-home-set"),
        }
    }

    /// Is a collection of this kind.
    pub fn is_collection_of(&self, kind: Kind) -> bool {
        match kind {
            Kind::Calendar => self.is_calendar(),
            Kind::AddressBook => self.is_addressbook(),
        }
    }
}

// ---------------------------------------------------------------- building

/// The prefixes of the request bodies: `d` WebDAV, `c` CalDAV, `card` CardDAV, `a` Apple, `cs` the calendar server.
const NS: &str = r#"xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:card="urn:ietf:params:xml:ns:carddav" xmlns:a="http://apple.com/ns/ical/" xmlns:cs="http://calendarserver.org/ns/""#;

const XML_DECL: &str = r#"<?xml version="1.0" encoding="utf-8"?>"#;

/// The properties that tell a collection of a kind apart and describe it (for a PROPFIND of a home set).
pub fn collection_props(kind: Kind) -> &'static str {
    match kind {
        Kind::Calendar => "<d:resourcetype/><d:displayname/><a:calendar-color/><c:supported-calendar-component-set/><d:current-user-privilege-set/>",
        Kind::AddressBook => "<d:resourcetype/><d:displayname/><d:current-user-privilege-set/>",
    }
}

/// The properties that lead from an address to the collections: the principal and the home set of a kind.
pub fn home_props(kind: Kind) -> &'static str {
    match kind {
        Kind::Calendar => "<d:current-user-principal/><c:calendar-home-set/>",
        Kind::AddressBook => "<d:current-user-principal/><card:addressbook-home-set/>",
    }
}

/// The properties that say whether a collection changed: `getctag`, `sync-token` and the privileges.
pub const STATE_PROPS: &str = "<cs:getctag/><d:sync-token/><d:current-user-privilege-set/>";

/// A `propfind` body for the property elements in `props` (written with the prefixes of this module).
pub fn propfind_body(props: &str) -> String {
    format!(r#"{XML_DECL}<d:propfind {NS}><d:prop>{props}</d:prop></d:propfind>"#)
}

/// A `calendar-query` for the events that overlap the UTC times `from` and `to` (seconds), with their version and data.
pub fn calendar_query_body(from: i64, to: i64) -> String {
    format!(
        r#"{XML_DECL}<c:calendar-query xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:prop><d:getetag/><c:calendar-data/></d:prop><c:filter><c:comp-filter name="VCALENDAR"><c:comp-filter name="VEVENT"><c:time-range start="{}" end="{}"/></c:comp-filter></c:comp-filter></c:filter></c:calendar-query>"#,
        utc_stamp(from),
        utc_stamp(to)
    )
}

/// An `addressbook-query` for every contact of an address book, with its version and data.
pub fn addressbook_query_body() -> String {
    format!(r#"{XML_DECL}<card:addressbook-query xmlns:d="DAV:" xmlns:card="urn:ietf:params:xml:ns:carddav"><d:prop><d:getetag/><card:address-data/></d:prop></card:addressbook-query>"#)
}

/// A `sync-collection` report (RFC 6578): what changed since `token`, or everything for none; with the version of each resource.
pub fn sync_collection_body(token: Option<&str>) -> String {
    format!(r#"{XML_DECL}<d:sync-collection xmlns:d="DAV:"><d:sync-token>{}</d:sync-token><d:sync-level>1</d:sync-level><d:prop><d:getetag/></d:prop></d:sync-collection>"#, xml_escape(token.unwrap_or("")))
}

/// A `calendar-multiget` or `addressbook-multiget` for the given addresses: their version and data.
pub fn multiget_body(kind: Kind, hrefs: &[&str]) -> String {
    let list: String = hrefs.iter().map(|h| format!("<d:href>{}</d:href>", xml_escape(h))).collect();
    match kind {
        Kind::Calendar => format!(r#"{XML_DECL}<c:calendar-multiget xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:prop><d:getetag/><c:calendar-data/></d:prop>{list}</c:calendar-multiget>"#),
        Kind::AddressBook => format!(r#"{XML_DECL}<card:addressbook-multiget xmlns:d="DAV:" xmlns:card="urn:ietf:params:xml:ns:carddav"><d:prop><d:getetag/><card:address-data/></d:prop>{list}</card:addressbook-multiget>"#),
    }
}

/// Text for the inside of an element or an attribute.
pub fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

// ---------------------------------------------------------------- addresses and names

fn has_scheme(href: &str) -> bool {
    match href.find(':') {
        Some(p) if p > 0 => {
            let s = &href[..p];
            s.starts_with(|c: char| c.is_ascii_alphabetic()) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.')
        }
        _ => false,
    }
}

/// An `href` from the server made absolute against the address `base` it was asked at. An href with its own scheme is returned as it
/// is: the caller decides whether the server it names may be used (SEC-051).
pub fn resolve(base: &str, href: &str) -> String {
    let href = href.trim();
    if has_scheme(href) {
        return href.to_string();
    }
    let scheme_end = base.find("://").map(|p| p + 3).unwrap_or(0);
    if let Some(rest) = href.strip_prefix("//") {
        return format!("{}{rest}", &base[..scheme_end]);
    }
    let origin_end = base[scheme_end..].find('/').map(|p| scheme_end + p).unwrap_or(base.len());
    if href.starts_with('/') {
        format!("{}{}", &base[..origin_end], href)
    } else {
        let dir = match base.rfind('/') {
            Some(p) if p >= origin_end => &base[..=p],
            _ => &base[..origin_end],
        };
        format!("{}{}{href}", dir, if dir.ends_with('/') { "" } else { "/" })
    }
}

/// A version tag as the server sent it, or none when it is empty or has a control character or `%header` (which a request line could
/// misuse to inject a header).
pub fn clean_etag(s: &str) -> Option<String> {
    let s = s.trim();
    (!s.is_empty() && !s.chars().any(char::is_control) && !s.contains("%header")).then(|| s.to_string())
}

fn fnv64(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3))
}

/// A file name for a resource on the server, from its UID (CAL-005): a UID that is a plain file name is used as it is, any other gets
/// its first 60 safe characters and the hash of the full UID, so two different UIDs never end up in the same file. `ext` is `ics` or
/// `vcf`.
pub fn resource_name(uid: &str, ext: &str) -> String {
    let plain = !uid.is_empty() && uid.len() <= 100 && !uid.starts_with('.') && uid.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.');
    if plain {
        return format!("{uid}.{ext}");
    }
    let clean: String = uid.chars().take(60).map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    format!("{clean}-{:016x}.{ext}", fnv64(uid))
}

#[cfg(test)]
mod dav_tests;
