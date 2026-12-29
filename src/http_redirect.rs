//! The one redirect core of Shale's HTTP requests (SEC-051, SEC-065, SEC-066, #994): `http_curl::request_bytes_opts` (CalDAV,
//! the git forges, XWiki, social, link previews, ...) and `connect::http::request` (the host-opened connections) both send
//! each hop through [`follow`], so there is one set of rules and no caller can skip one.
//!
//! * at most [`MAX_REDIRECTS`] hops; every hop's address passes `http_curl::check_url` and the [`Grant`]; a hop from
//!   https to http is refused;
//! * credentials (user name and password, `Authorization`, `Cookie`) go only to the account's own server: a redirect on the
//!   same host keeps them, a redirect to another host drops them and goes on when that host is granted and the request has
//!   no body; a redirect that would send a body or an upload again to another host is never sent;
//! * a host that is not granted is a [`HttpError::NeedsApproval`], a structured error the caller can turn into a question;
//! * every hop is checked here: the name is resolved and classified, and a later hop is not more internal than the first (public,
//!   local network, this computer). The connection broker (SEC-071) resolves and pins again for itself;
//!   where there is none (Windows) the program has no network (SEC-067).

use crate::connlog::{self, Line, Verdict};
use crate::grant::Grant;
use crate::http_curl::{self, BytesResponse, Origin, Upload};
use crate::netguard;
use crate::sandbox::Target;
use std::net::IpAddr;

/// The most redirects one request follows.
pub const MAX_REDIRECTS: usize = 10;

/// Why a request failed. Holds no credential: only words and addresses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HttpError {
    /// anything: the words for the person
    Plain(String),
    /// the answer sent the request on to a host that the connector may not reach (or would have sent a body again to
    /// another host): the person can approve it, naming the connector, the old and the new address
    NeedsApproval { connector: String, from: Box<Origin>, to: Box<Origin>, with_body: bool },
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HttpError::Plain(text) => f.write_str(text),
            HttpError::NeedsApproval { connector, from, to, with_body: false } => write!(
                f,
                "{connector} was sent on from {} to {}, which is not on its list of servers; approve redirects to {} for {connector} in the question Shale asks (your login is not sent there), or change the server's address if it moved",
                from.label(),
                to.label(),
                to.host
            ),
            HttpError::NeedsApproval { connector, from, to, with_body: true } => write!(
                f,
                "{} sent the request of {connector}, which carries data, on to {}; Shale does not send data again to another server — if {} is the new address of the server, approve that in the question Shale asks for {connector}",
                from.label(),
                to.label(),
                to.host
            ),
        }
    }
}

impl From<String> for HttpError {
    fn from(text: String) -> HttpError {
        HttpError::Plain(text)
    }
}

impl From<&str> for HttpError {
    fn from(text: &str) -> HttpError {
        HttpError::Plain(text.to_string())
    }
}

/// For the callers that keep a text error: `?` turns the error into its words.
impl From<HttpError> for String {
    fn from(e: HttpError) -> String {
        e.to_string()
    }
}

/// What the core needs from the system, so that a test can give names and proxies of its own.
pub struct Env<'a> {
    /// the addresses of a name (an address in the text is not asked)
    pub resolve: &'a (dyn Fn(&str, u16) -> Vec<IpAddr> + Sync),
    /// the proxy (host and port) that curl connects to for this address, if any
    pub proxy: &'a (dyn Fn(&Origin) -> Option<(String, u16)> + Sync),
}

fn system_proxy(o: &Origin) -> Option<(String, u16)> {
    crate::sandbox::curl::proxy_for(&|n| std::env::var(n).ok(), o.scheme == "https", &o.host)
}

/// The system's resolver and proxy settings.
pub static SYSTEM: Env<'static> = Env { resolve: &netguard::system_resolve, proxy: &system_proxy };

/// What the core found out about one hop: the kind of address curl will connect to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    /// the kind of address the hop goes to (the broker's grant for the hop is built from it, SEC-071)
    pub target: Target,
}

/// Resolve the host of one hop and pin it. `stranger`: the server is not the person's own, so every address must be
/// public (SEC-050; not checked in a test that has not turned the guard on). Otherwise the address curl connects to is
/// classified: the proxy's behind a proxy, else the server's, by the most internal of its addresses (SEC-060); an address
/// that is refused (multicast, `0.0.0.0`, Teredo, …) refuses the host on both paths (SEC-073).
pub fn hop_pin(origin: &Origin, stranger: bool, env: &Env) -> Result<Pin, String> {
    if stranger && netguard::enforced() {
        netguard::pin_public(&origin.host, origin.port, env.resolve)?;
        return Ok(Pin { target: Target::Public });
    }
    let (host, port) = (env.proxy)(origin).unwrap_or_else(|| (origin.host.clone(), origin.port));
    let ips = netguard::own_addresses(&host, port, env.resolve)?;
    if ips.is_empty() {
        return Err(format!("the server's name {host} could not be found — check the address and your network"));
    }
    Ok(Pin { target: netguard::most_internal(&ips)? })
}

fn kind_words(kind: Target) -> &'static str {
    match kind {
        Target::Public => "the internet",
        Target::Private => "the local network",
        Target::Loopback => "this computer",
    }
}

/// A later hop is not more internal than the first (SEC-066): the first address decides what the request may reach.
pub(crate) fn check_class(first: &mut Option<Target>, now: Target, to: &Origin) -> Result<(), String> {
    match *first {
        None => {
            *first = Some(now);
            Ok(())
        }
        Some(f) if netguard::rank(now) > netguard::rank(f) => Err(format!("the server sent the request on to {}, which is on {} while the request began on {}; Shale does not follow that", to.label(), kind_words(now), kind_words(f))),
        Some(_) => Ok(()),
    }
}

/// Both addresses are the same host and port, or the second is the https upgrade of the first (port 80 to 443).
pub(crate) fn same_host(a: &Origin, b: &Origin) -> bool {
    a.host == b.host && (a.port == b.port || (a.scheme == "http" && b.scheme == "https" && a.port == 80 && b.port == 443))
}

/// Whether `origin`, another port than the server's, is a file address on the machine of the server itself (SEC-105, a
/// storage service next to it): the server's exact name over https, every address one that the server's name and port
/// resolve to, and none of them this computer.
fn on_server_machine(grant: &Grant, origin: &Origin, env: &Env) -> bool {
    let ports = grant.server_ports_for_file(&origin.host);
    if origin.scheme != "https" || ports.is_empty() {
        return false;
    }
    let addresses = |port| netguard::own_addresses(&origin.host, port, env.resolve).unwrap_or_default();
    let server: Vec<IpAddr> = ports.into_iter().flat_map(addresses).collect();
    let there = addresses(origin.port);
    !there.is_empty() && there.iter().all(|ip| server.contains(ip) && netguard::classify(*ip).is_ok_and(|kind| kind != Target::Loopback))
}

/// Under [`Grant::server_alone_is_local`] a host that is not the account's own server must be a public one (SEC-105).
fn server_alone_local(grant: &Grant, origin: &Origin, env: &Env) -> Result<(), String> {
    let Some(what_to_do) = grant.local_refusal().filter(|_| netguard::enforced()) else { return Ok(()) };
    let ips = netguard::own_addresses(&origin.host, origin.port, env.resolve)?;
    if ips.iter().all(|ip| netguard::is_public(*ip)) {
        return Ok(());
    }
    Err(format!("{} is an address on this computer or its network and not the server itself, so Shale does not reach it. {what_to_do}", origin.label()))
}

/// Whether the redirect from `origin` to `to` is made. Where the person can allow it, the question is posted.
fn may_go(grant: &Grant, who: &str, origin: &Origin, to: &Origin, resends: bool, download: bool, env: &Env) -> Result<(), HttpError> {
    if origin.scheme == "https" && to.scheme == "http" {
        return Err(refuse(who, to, HttpError::Plain("the server sent the request on from https to plain http; Shale does not follow that".into())));
    }
    if same_host(origin, to) || (!resends && grant.permits(&to.host, to.port)) {
        return Ok(());
    }
    if download && !resends && on_server_machine(grant, to, env) {
        return Ok(());
    }
    if download && !resends && grant.follows_public_downloads() {
        // followed to the public internet only (`hop_pin` of a stranger), and nobody is asked
        return if to.scheme == "https" && to.port == 443 { Ok(()) } else { Err(refuse(who, to, HttpError::Plain(format!("the server sent the download on to {}, which Shale follows only to https at port 443", to.label())))) };
    }
    let ask = HttpError::NeedsApproval { connector: grant.connector(), from: Box::new(origin.clone()), to: Box::new(to.clone()), with_body: resends };
    // the window asks the person (SEC-066); a request with no window (a background sync) just fails with the words
    crate::connector_hosts::post(grant.key(), &ask);
    Err(refuse(who, to, ask))
}

/// The request as the caller describes it.
pub struct Plan<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub body: &'a str,
    pub upload: Option<Upload<'a>>,
    pub grant: &'a Grant,
    /// follow redirects; false returns the answer with its `Location`
    pub follow: bool,
}

/// One request the core asks the sender to make: no redirect is followed by it.
pub struct Hop<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub body: &'a str,
    pub upload: Option<Upload<'a>>,
    /// the user name and password, the `Authorization` and the cookies of the caller go with this request
    pub credentials: bool,
    pub pin: &'a Pin,
}

/// An answer and the address of its `Location` header.
pub type Sent = (BytesResponse, Option<String>);

/// Log a refusal of a connection to `at` (SEC-077) and give the error back, for `map_err`.
fn refuse<E: ToString>(who: &str, at: &Origin, why: E) -> E {
    connlog::record(&Line { who, host: &at.host, port: at.port, verdict: Verdict::Refused(why.to_string()), sent: 0, received: 0, duration: std::time::Duration::ZERO });
    why
}

/// Log a hop that was sent (SEC-077). The bytes are approximate: `sent` is the length of the request's body (the size of an
/// uploaded file is not counted), `received` the length of the answer's body; headers are not counted. A failed request
/// is logged as closed with a fixed reason, never the error's own words, which may name an address.
fn log_hop(who: &str, at: &Origin, sent: usize, started: std::time::Instant, outcome: &Result<Sent, HttpError>) {
    let (verdict, received) = match outcome {
        Ok((r, _)) => (Verdict::Allowed, r.body.len()),
        Err(_) => (Verdict::Closed("the request failed".to_string()), 0),
    };
    connlog::record(&Line { who, host: &at.host, port: at.port, verdict, sent: sent as u64, received: received as u64, duration: started.elapsed() });
}

/// Whether the grant lets a request be made to `origin` at all (one with a body only where the grant takes data), and
/// whether that is the account's own server.
pub(crate) fn admit(grant: &Grant, who: &str, origin: &Origin, sends: bool) -> Result<bool, HttpError> {
    grant.check(&origin.host, origin.port).map_err(|e| refuse(who, origin, e))?;
    let own = grant.is_own(&origin.host, origin.port);
    if !own && !grant.takes_data(&origin.host, origin.port) && sends {
        return Err(refuse(who, origin, HttpError::Plain(format!("a request with a body goes only to the account's own server, not to {}", origin.host))));
    }
    Ok(own)
}

/// The address rules of one hop to `origin` (`own`: the account's own server) and the kind of address it is pinned to.
pub(crate) fn admitted_pin(grant: &Grant, who: &str, origin: &Origin, own: bool, env: &Env) -> Result<Pin, HttpError> {
    // the server's machine at another port is pinned like the server itself, but gets no login
    let stranger = !own && !on_server_machine(grant, origin, env);
    if stranger {
        server_alone_local(grant, origin, env).map_err(|e| refuse(who, origin, HttpError::Plain(e)))?;
    }
    Ok(hop_pin(origin, stranger, env).map_err(|e| refuse(who, origin, e))?)
}

/// One line of the log for the files that one run of curl moved over the connections to `at` (SEC-077).
pub(crate) fn log_group(who: &str, at: &Origin, sent: u64, received: u64, started: std::time::Instant, all_done: bool) {
    let verdict = if all_done { Verdict::Allowed } else { Verdict::Closed("the request failed".to_string()) };
    connlog::record(&Line { who, host: &at.host, port: at.port, verdict, sent, received, duration: started.elapsed() });
}

/// Send `plan` through `send`, one hop at a time, with the rules of this file. The answer is the last one, with its `Location`
/// header (a redirect that was not followed: `follow` false, or any answer that carries one).
pub fn follow(plan: &Plan, env: &Env, send: &mut dyn FnMut(&Hop) -> Result<Sent, HttpError>) -> Result<Sent, HttpError> {
    let grant = plan.grant;
    let mut url = plan.url.to_string();
    let mut origin = http_curl::check_url(&url)?;
    // every hop that is a connection, and every refusal, is one line of the local log (SEC-077)
    let who = grant.key().map_or_else(|| grant.connector(), str::to_string);
    let (mut method, mut body, mut upload) = (plan.method, plan.body, plan.upload);
    let mut own = admit(grant, &who, &origin, !body.is_empty() || upload.is_some())?;
    let mut credentials = own;
    let mut first: Option<Target> = None;
    let mut hops = 0;
    loop {
        let pin = admitted_pin(grant, &who, &origin, own, env)?;
        check_class(&mut first, pin.target, &origin).map_err(|e| refuse(&who, &origin, e))?;
        let started = std::time::Instant::now();
        let outcome = send(&Hop { method, url: &url, body, upload, credentials, pin: &pin });
        log_hop(&who, &origin, body.len(), started, &outcome);
        let (mut r, location) = outcome?;
        let Some(next) = location.clone().filter(|_| plan.follow && matches!(r.status, 301 | 302 | 303 | 307 | 308)) else {
            r.url = url;
            return Ok((r, location));
        };
        if hops == MAX_REDIRECTS {
            return Err(HttpError::Plain("the server sent the request on too many times (a redirect loop) — check the address".into()));
        }
        hops += 1;
        let next = http_curl::without_user_info(&http_curl::resolve(&url, &next));
        // the words of the refusal can name the address; a signed address carries its secret in the query (EXT-418), so the address is left out of them
        let to = http_curl::check_url(&next).map_err(|e| format!("the server redirected to an address that is not allowed: {}", e.replace(next.trim(), "the address")))?;
        let to_get = r.status == 303 || (matches!(r.status, 301 | 302) && method == "POST");
        let resends = !to_get && (!body.is_empty() || upload.is_some());
        let download = plan.method == "GET" && plan.body.is_empty() && plan.upload.is_none();
        may_go(grant, &who, &origin, &to, resends, download, env)?;
        let same = same_host(&origin, &to);
        if to_get {
            method = "GET";
            body = "";
            upload = None;
        }
        own = if same { own } else { grant.is_own(&to.host, to.port) };
        credentials = credentials && same;
        url = next;
        origin = to;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(h: &str, _port: u16) -> Vec<IpAddr> {
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        match h {
            "a.example" => vec![ip("93.184.216.34")],
            "b.example" => vec![ip("93.184.216.35")],
            "c.example" => vec![ip("93.184.216.36")],
            "two.example" => vec![ip("93.184.216.40"), ip("2606:4700:4700::1111"), ip("93.184.216.40")],
            "lan.example" | "alias.lan.example" | "box.localhost" => vec![ip("192.168.1.5")],
            "local.example" | "localhost" => vec![ip("127.0.0.1")],
            _ => vec![],
        }
    }

    fn no_proxy(_: &Origin) -> Option<(String, u16)> {
        None
    }

    const ENV: Env<'static> = Env { resolve: &names, proxy: &no_proxy };

    fn answer(status: u16) -> BytesResponse {
        BytesResponse { status, body: Vec::new(), url: String::new(), etag: None, content_type: None, date: None, retry_after: None, x_headers: Vec::new(), set_cookies: Vec::new(), tail_of: None }
    }

    /// What the sender saw of one hop: address, credentials, method, body bytes.
    type Seen = (String, bool, String, usize);

    /// Run `plan` with a sender that answers from `script` (status and `Location` per hop; a 200 after the script).
    fn run(grant: &Grant, method: &str, url: &str, body: &str, script: &[(u16, &str)], follow_on: bool) -> (Result<Sent, HttpError>, Vec<Seen>) {
        run_in(&ENV, grant, method, url, body, script, follow_on)
    }

    /// [`run`] with a resolver of the test's own.
    fn run_in(env: &Env, grant: &Grant, method: &str, url: &str, body: &str, script: &[(u16, &str)], follow_on: bool) -> (Result<Sent, HttpError>, Vec<Seen>) {
        let plan = Plan { method, url, body, upload: None, grant, follow: follow_on };
        let mut seen: Vec<Seen> = Vec::new();
        let mut send = |h: &Hop| -> Result<Sent, HttpError> {
            seen.push((h.url.to_string(), h.credentials, h.method.to_string(), h.body.len()));
            Ok(match script.get(seen.len() - 1) {
                Some((status, location)) => (answer(*status), Some(location.to_string())),
                None => (answer(200), None),
            })
        };
        let r = follow(&plan, env, &mut send);
        (r, seen)
    }

    fn two() -> Grant {
        Grant::new().named("Office calendar").own("a.example", &[443]).extra("b.example", &[443])
    }

    // spec: SEC-105
    #[test]
    fn sec_105_a_body_goes_to_another_host_only_where_the_grant_names_it_for_data() {
        let grant = two().data_to("c.example", &[443]);
        let (r, seen) = run(&grant, "POST", "https://b.example/x", "body", &[], true);
        assert!(r.is_err() && seen.is_empty(), "{seen:?}");
        let (r, seen) = run(&grant, "POST", "https://c.example/x", "body", &[], true);
        assert!(r.is_ok(), "{r:?}");
        assert!(!seen[0].1, "the account's login stays at home: {seen:?}");
    }

    // spec: SEC-066
    #[test]
    fn sec_066_a_redirect_on_the_same_host_keeps_the_credentials() {
        let (r, seen) = run(&two(), "GET", "https://a.example/x", "", &[(302, "/y")], true);
        let (a, _) = r.unwrap();
        assert_eq!((a.status, a.url.as_str()), (200, "https://a.example/y"));
        assert_eq!(seen.len(), 2);
        assert!(seen[0].1 && seen[1].1, "{seen:?}");
        assert_eq!(seen[1].0, "https://a.example/y");
        // the same name written another way is the same host (case, trailing dot)
        let (r, seen) = run(&two(), "GET", "https://a.example/x", "", &[(302, "https://A.Example.:443/y")], true);
        r.unwrap();
        assert!(seen[1].1, "{seen:?}");
    }

    // spec: SEC-066
    #[test]
    fn sec_066_a_redirect_to_another_granted_host_follows_without_credentials() {
        let (r, seen) = run(&two(), "GET", "https://a.example/x", "", &[(301, "https://b.example/z")], true);
        r.unwrap();
        assert_eq!(seen.len(), 2);
        assert!(seen[0].1 && !seen[1].1, "the login stays home: {seen:?}");
        assert_eq!(seen[1].0, "https://b.example/z");
        // and it does not come back on a redirect to the first host
        let (_, seen) = run(&two(), "GET", "https://a.example/x", "", &[(301, "https://b.example/z"), (301, "https://a.example/w")], true);
        assert_eq!(seen.iter().map(|s| s.1).collect::<Vec<_>>(), [true, false, false]);
    }

    // spec: SEC-066
    #[test]
    fn sec_066_a_redirect_to_a_host_that_is_not_granted_needs_approval_and_asks_nothing_there() {
        let (r, seen) = run(&two(), "GET", "https://a.example/x", "", &[(302, "https://c.example/z")], true);
        let Err(HttpError::NeedsApproval { connector, from, to, with_body }) = r else { panic!("{r:?}") };
        assert_eq!((connector.as_str(), from.host.as_str(), to.host.as_str(), with_body), ("Office calendar", "a.example", "c.example", false));
        assert_eq!(seen.len(), 1, "nothing was sent to c.example");
        let words = HttpError::NeedsApproval { connector, from, to, with_body }.to_string();
        assert!(words.contains("Office calendar") && words.contains("a.example") && words.contains("c.example") && words.contains("approve"), "{words}");
        // a text error keeps working with `?`
        let text: String = HttpError::Plain("x".into()).into();
        assert_eq!(text, "x");
    }

    // spec: SEC-066
    #[test]
    fn sec_066_a_307_or_308_with_a_body_to_another_host_is_never_sent() {
        for status in [307, 308] {
            // another host that is granted: still not sent, the body would leave the server
            let (r, seen) = run(&two(), "POST", "https://a.example/x", "SECRET-BODY", &[(status, "https://b.example/z")], true);
            let Err(HttpError::NeedsApproval { with_body, to, .. }) = r else { panic!("{r:?}") };
            assert!(with_body && to.host == "b.example");
            assert_eq!(seen.len(), 1);
            // on the same host the request is sent again as it is
            let (r, seen) = run(&two(), "POST", "https://a.example/x", "SECRET-BODY", &[(status, "/z")], true);
            r.unwrap();
            assert_eq!((seen[1].2.as_str(), seen[1].3, seen[1].1), ("POST", "SECRET-BODY".len(), true));
        }
        // a PUT that a 301 does not turn into a GET keeps its body too, so it does not leave either
        let (r, _) = run(&two(), "PUT", "https://a.example/x", "b", &[(301, "https://b.example/z")], true);
        assert!(matches!(r, Err(HttpError::NeedsApproval { with_body: true, .. })));
    }

    // spec: SEC-066, SEC-051
    #[test]
    fn sec_066_a_303_after_a_post_goes_on_as_a_get_without_a_body() {
        for status in [301, 302, 303] {
            for target in ["/z", "https://b.example/z"] {
                let (r, seen) = run(&two(), "POST", "https://a.example/x", "BODY", &[(status, target)], true);
                r.unwrap();
                assert_eq!((seen[1].2.as_str(), seen[1].3), ("GET", 0), "{status} {target}");
            }
        }
    }

    // spec: SEC-066
    #[test]
    fn sec_066_a_hop_from_https_to_http_is_refused() {
        let grant = Grant::new().own("localhost", &[80, 443]);
        let (r, seen) = run(&grant, "GET", "https://localhost/x", "", &[(302, "http://localhost/y")], true);
        assert!(r.unwrap_err().to_string().contains("plain http"));
        assert_eq!(seen.len(), 1);
        // http to https on the same name is an upgrade: the same host, the login goes along
        let (r, seen) = run(&grant, "GET", "http://localhost/x", "", &[(301, "https://localhost/x")], true);
        r.unwrap();
        assert!(seen[0].1 && seen[1].1, "{seen:?}");
        // an upgrade works when only the first port is granted, too
        let (r, _) = run(&Grant::new().own("localhost", &[80]), "GET", "http://localhost/x", "", &[(301, "https://localhost/x")], true);
        r.unwrap();
        // an address that check_url refuses is refused with its words
        let (r, _) = run(&two(), "GET", "https://a.example/x", "", &[(302, "http://b.example/z")], true);
        assert!(r.unwrap_err().to_string().contains("not allowed"));
    }

    // spec: SEC-066, SEC-051
    #[test]
    fn sec_051_ten_hops_are_followed_the_eleventh_is_a_loop() {
        let ten: Vec<(u16, &str)> = vec![(302, "/n"); 10];
        let (r, seen) = run(&two(), "GET", "https://a.example/x", "", &ten, true);
        r.unwrap();
        assert_eq!(seen.len(), 11, "the request and ten follow-ups");
        let eleven: Vec<(u16, &str)> = vec![(302, "/n"); 11];
        let (r, seen) = run(&two(), "GET", "https://a.example/x", "", &eleven, true);
        assert!(r.unwrap_err().to_string().contains("too many"));
        assert_eq!(seen.len(), 11, "the 12th request is never made");
        // a loop between two hosts ends the same way
        let pingpong: Vec<(u16, &str)> = (0..20).map(|i| (302, if i % 2 == 0 { "https://b.example/" } else { "https://a.example/" })).collect();
        let (r, _) = run(&two(), "GET", "https://a.example/", "", &pingpong, true);
        assert!(r.unwrap_err().to_string().contains("redirect loop"));
        // follow = false returns the redirect itself
        let (r, seen) = run(&two(), "GET", "https://a.example/x", "", &[(302, "/y")], false);
        let (a, location) = r.unwrap();
        assert_eq!((a.status, location.as_deref(), seen.len()), (302, Some("/y"), 1));
    }

    // spec: SEC-066
    #[test]
    fn sec_066_a_later_hop_is_never_more_internal_than_the_first() {
        // public -> local network: refused, and nothing is sent there
        let grant = Grant::new().own("a.example", &[443]).extra("lan.example", &[443]).extra("local.example", &[443]);
        let (r, seen) = run(&grant, "GET", "https://a.example/", "", &[(302, "https://lan.example/")], true);
        assert!(r.unwrap_err().to_string().contains("local network"), "public to private");
        assert_eq!(seen.len(), 1);
        let (r, _) = run(&grant, "GET", "https://a.example/", "", &[(302, "https://local.example/")], true);
        assert!(r.unwrap_err().to_string().contains("this computer"), "public to loopback");
        // local network -> this computer: refused; local network -> public is fine
        let grant = Grant::new().own("lan.example", &[443]).extra("local.example", &[443]).extra("a.example", &[443]);
        let (r, _) = run(&grant, "GET", "https://lan.example/", "", &[(302, "https://local.example/")], true);
        assert!(r.unwrap_err().to_string().contains("this computer"), "private to loopback");
        let (r, _) = run(&grant, "GET", "https://lan.example/", "", &[(302, "https://a.example/")], true);
        r.unwrap();
        // this computer -> anywhere that is not more internal
        let grant = Grant::new().own("local.example", &[443]).extra("lan.example", &[443]);
        let (r, _) = run(&grant, "GET", "https://local.example/", "", &[(302, "https://lan.example/")], true);
        r.unwrap();
    }

    // spec: SEC-066, SEC-060
    #[test]
    fn sec_066_the_pin_lists_every_address_and_names_the_proxy_behind_a_proxy() {
        let at = |url: &str| Origin::parse(url).unwrap();
        // every address of the name, each once, IPv6 in brackets (curl tries them in turn)
        let pin = hop_pin(&at("https://two.example/"), false, &ENV).unwrap();
        assert_eq!(pin, Pin { target: Target::Public });
        // the class is the most internal address
        let mixed = |h: &str, _: u16| -> Vec<IpAddr> {
            match h {
                "mixed.example" => vec!["8.8.8.8".parse().unwrap(), "192.168.0.7".parse().unwrap()],
                _ => vec![],
            }
        };
        let env = Env { resolve: &mixed, proxy: &no_proxy };
        let pin = hop_pin(&at("https://mixed.example:8443/"), false, &env).unwrap();
        assert_eq!(pin.target, Target::Private);
        // an address in the URL is classified as it is
        let pin = hop_pin(&at("http://127.0.0.1:5232/"), false, &ENV).unwrap();
        assert_eq!(pin.target, Target::Loopback);
        assert_eq!(hop_pin(&at("http://[::1]:5232/"), false, &ENV).unwrap().target, Target::Loopback);
        assert_eq!(hop_pin(&at("http://[fd00::5]:5232/"), false, &ENV).unwrap().target, Target::Private);
        // a name with no address is an error in words, not left to curl's own resolver
        assert!(hop_pin(&at("https://gone.example/"), false, &ENV).unwrap_err().contains("could not be found"));
        // text that looks internal counts as what the name resolves to
        assert_eq!(hop_pin(&at("https://a.example/"), false, &ENV).unwrap().target, Target::Public);
        // behind a proxy: the proxy is what curl connects to, so it is pinned and classified
        let lan_proxy = |_: &Origin| -> Option<(String, u16)> { Some(("lan.example".into(), 3128)) };
        let env = Env { resolve: &names, proxy: &lan_proxy };
        let pin = hop_pin(&at("https://a.example/"), false, &env).unwrap();
        assert_eq!(pin.target, Target::Private);
    }

    fn keyed() -> Grant {
        Grant::new().named("Office calendar").keyed("redir994.example").own("a.example", &[443])
    }

    // spec: SEC-066
    #[test]
    fn sec_066_no_answer_is_refuse_and_the_words_say_what_to_approve() {
        let (r, seen) = run(&keyed(), "GET", "https://a.example/x", "", &[(302, "https://c.example/z")], true);
        let words = r.unwrap_err().to_string();
        assert!(words.contains("Office calendar") && words.contains("approve redirects to c.example") && words.contains("question"), "{words}");
        assert_eq!(seen.len(), 1, "nothing was sent to c.example");
        let q = crate::connector_hosts::pending().expect("the window is asked");
        assert_eq!((q.key.as_str(), q.connector.as_str(), q.from.host.as_str(), q.to.host.as_str(), q.with_body), ("redir994.example", "Office calendar", "a.example", "c.example", false));
        assert!(crate::connector_hosts::approved("redir994.example").is_empty(), "no answer stores nothing");
        crate::connector_hosts::resolve(&q);
    }

    // spec: SEC-066
    #[test]
    fn sec_066_allowed_redirects_follow_without_credentials_and_never_with_a_body() {
        let allowed = keyed().approved(&["c.example".to_string()]);
        let (r, seen) = run(&allowed, "GET", "https://a.example/x", "", &[(302, "https://c.example/z")], true);
        r.unwrap();
        assert_eq!((seen[1].0.as_str(), seen[0].1, seen[1].1), ("https://c.example/z", true, false), "followed, the login stays home: {seen:?}");
        for status in [307, 308] {
            let (r, seen) = run(&allowed, "POST", "https://a.example/x", "SECRET-BODY", &[(status, "https://c.example/z")], true);
            assert!(matches!(r, Err(HttpError::NeedsApproval { with_body: true, .. })), "{r:?}");
            assert_eq!(seen.len(), 1, "the body is not sent to c.example");
        }
        // "the new address of my server": the setting holds the new host, so the login goes there
        let moved = Grant::new().named("Office calendar").own("c.example", &[443]);
        let (r, seen) = run(&moved, "GET", "https://c.example/z", "", &[], true);
        r.unwrap();
        assert!(seen[0].1, "{seen:?}");
        crate::connector_hosts::resolve_all();
    }

    // spec: SEC-066
    #[test]
    fn sec_066_only_a_location_header_is_a_redirect_a_dns_alias_is_not() {
        // an answer that carries a Location but is no 3xx is no redirect either
        let (r, seen) = run(&two(), "GET", "https://a.example/x", "", &[(200, "https://c.example/z")], true);
        let (a, _) = r.unwrap();
        assert_eq!((a.url.as_str(), seen.len(), seen[0].1), ("https://a.example/x", 1, true));
        // a name that resolves to the address of another name (a CNAME) is still the same host: one request, the login stays
        let alias = |h: &str, p: u16| names(if h == "alias.example" { "a.example" } else { h }, p);
        let env = Env { resolve: &alias, proxy: &no_proxy };
        let grant = Grant::new().own("alias.example", &[443]);
        let plan = Plan { method: "GET", url: "https://alias.example/", body: "", upload: None, grant: &grant, follow: true };
        let mut seen = Vec::new();
        let mut send = |h: &Hop| -> Result<Sent, HttpError> {
            seen.push((h.url.to_string(), h.credentials));
            Ok((answer(200), None))
        };
        follow(&plan, &env, &mut send).unwrap();
        assert_eq!(seen, [("https://alias.example/".to_string(), true)]);
    }

    /// A download of an LFS object: the server is `a.example`, which may hand the file over elsewhere.
    fn downloads() -> Grant {
        two().keyed("redir-lfs.example").public_downloads().server_alone_is_local("Let the server deliver the files.")
    }

    // spec: SEC-105
    #[test]
    fn sec_105_a_download_is_followed_to_any_public_https_host_without_login() {
        let (r, seen) = run(&downloads(), "GET", "https://a.example/x", "", &[(302, "https://c.example/z?sig=1")], true);
        r.unwrap();
        assert_eq!((seen[1].0.as_str(), seen[0].1, seen[1].1), ("https://c.example/z?sig=1", true, false), "{seen:?}");
        assert!(crate::connector_hosts::pending().is_none_or(|q| q.key != "redir-lfs.example"), "no question");
        // ten hops and no more
        let hop = (302, "https://c.example/again");
        let (r, seen) = run(&downloads(), "GET", "https://a.example/x", "", &[hop; MAX_REDIRECTS + 1], true);
        assert!(r.is_err_and(|e| e.to_string().contains("too many times")));
        assert_eq!(seen.len(), MAX_REDIRECTS + 1);
    }

    // spec: SEC-105
    #[test]
    fn sec_105_a_download_is_not_followed_to_a_private_address_plain_http_or_another_port() {
        crate::netguard::ENFORCE.with(|e| e.set(true));
        for (location, words) in
            [("https://lan.example/z", "lan.example is an address on this computer or its network"), ("http://c.example/z", "only https:// addresses are allowed"), ("https://c.example:8443/z", "only to https at port 443")]
        {
            let (r, seen) = run(&downloads(), "GET", "https://a.example/x", "", &[(302, location)], true);
            let said = r.unwrap_err().to_string();
            assert!(said.contains(words), "{location}: {said}");
            assert_eq!(seen.len(), 1, "{location}: nothing is sent there");
        }
        assert!(crate::connector_hosts::pending().is_none_or(|q| q.key != "redir-lfs.example"), "no question");
        // the first hop too: an address of a batch answer
        let (r, seen) = run(&downloads().extra("lan.example", &[443]), "GET", "https://lan.example/z", "", &[], true);
        let said = r.unwrap_err().to_string();
        assert!(said.contains("lan.example") && said.contains("Let the server deliver the files."), "{said}");
        assert!(seen.is_empty(), "{seen:?}");
        // the server itself may be on the local network
        let own = Grant::new().own("lan.example", &[443]).server_alone_is_local("x");
        let (r, seen) = run(&own, "GET", "https://lan.example/z", "", &[], true);
        r.unwrap();
        assert_eq!(seen.len(), 1);
        crate::netguard::ENFORCE.with(|e| e.set(false));
    }

    // spec: SEC-105
    #[test]
    fn sec_105_the_public_download_does_not_open_a_redirect_for_a_body_or_another_grant() {
        for (grant, method, body) in [(downloads(), "POST", "body"), (downloads(), "PUT", "body"), (two(), "GET", "")] {
            let (r, seen) = run(&grant, method, "https://a.example/x", body, &[(307, "https://c.example/z")], true);
            assert!(matches!(r, Err(HttpError::NeedsApproval { .. })), "{method}: {r:?}");
            assert_eq!(seen.len(), 1);
        }
        crate::connector_hosts::resolve_all();
    }

    /// The server `host` at port 443, and a file address of it (`method`) at `port`, as `Session::act` builds the grant.
    fn file_at(host: &str, port: u16, method: &str) -> Grant {
        let grant = Grant::new().keyed("redir-lfs-port.example").own(host, &[443]).server_alone_is_local("Use the server.");
        match method {
            "GET" => grant.extra(host, &[port]).public_downloads().file_address(),
            "PUT" => grant.data_to(host, &[port]).file_address(),
            _ => grant.data_to(host, &[port]),
        }
    }

    // spec: SEC-105
    #[test]
    fn sec_105_a_file_address_at_another_port_of_the_servers_machine_is_reached_without_login() {
        crate::netguard::ENFORCE.with(|e| e.set(true));
        for (method, body) in [("GET", ""), ("PUT", "body")] {
            let (r, seen) = run(&file_at("lan.example", 9000, method), method, "https://lan.example:9000/o", body, &[], true);
            r.unwrap();
            assert_eq!((seen.len(), seen[0].1), (1, false), "{seen:?}");
        }
        crate::netguard::ENFORCE.with(|e| e.set(false));
    }

    // spec: SEC-105
    #[test]
    fn sec_105_a_download_redirected_to_another_port_of_the_servers_machine_is_followed_without_a_question() {
        crate::netguard::ENFORCE.with(|e| e.set(true));
        // the port is named by the redirect alone: no entry of the grant for it; a private and a public server
        for host in ["lan.example", "a.example"] {
            let grant = Grant::new().keyed("redir-lfs-port.example").own(host, &[443]).public_downloads().server_alone_is_local("x").file_address();
            let location = format!("https://{host}:9000/o");
            let (r, seen) = run(&grant, "GET", &format!("https://{host}/x"), "", &[(302, &location)], true);
            r.unwrap();
            assert_eq!((seen.len(), seen[0].1, seen[1].1), (2, true, false), "{seen:?}");
        }
        crate::netguard::ENFORCE.with(|e| e.set(false));
    }

    /// `lan.example` has another address at port 9000 and one more than the server's at 9001.
    fn by_port(h: &str, port: u16) -> Vec<IpAddr> {
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        match (h, port) {
            ("lan.example", 9000) => vec![ip("192.168.1.6")],
            ("lan.example", 9001) => vec![ip("192.168.1.5"), ip("192.168.1.6")],
            _ => names(h, port),
        }
    }

    // spec: SEC-105
    #[test]
    fn sec_105_another_machine_plain_http_or_this_computer_at_another_port_is_refused() {
        const PORTS: Env<'static> = Env { resolve: &by_port, proxy: &no_proxy };
        crate::netguard::ENFORCE.with(|e| e.set(true));
        let cases = [
            ("lan.example", "https://lan.example:9000/o"),
            ("lan.example", "https://lan.example:9001/o"),
            ("lan.example", "http://lan.example:9000/o"),
            // a name below `.localhost` is the one kind that may be plain http
            ("box.localhost", "http://box.localhost:9000/o"),
            ("lan.example", "https://alias.lan.example:9000/o"),
            ("lan.example", "https://192.168.1.5:9000/o"),
            ("local.example", "https://local.example:9000/o"),
        ];
        for (server, address) in cases {
            let host = Origin::parse(address).unwrap().host;
            let grant = file_at(server, 9000, "GET").extra(&host, &[9000, 9001]);
            let (r, seen) = run_in(&PORTS, &grant, "GET", address, "", &[], true);
            assert!(r.is_err() && seen.is_empty(), "{address}: {seen:?}");
            // and as where the server sends the download on to
            let first = format!("https://{server}/x");
            let (r, seen) = run_in(&PORTS, &grant, "GET", &first, "", &[(302, address)], true);
            assert!(r.is_err() && seen.len() == 1, "{address}: {seen:?}");
        }
        // a verify request is not one for a file
        let (r, seen) = run(&file_at("lan.example", 9000, "POST"), "POST", "https://lan.example:9000/verify", "body", &[], true);
        assert!(r.is_err() && seen.is_empty(), "{seen:?}");
        // a body that is sent on keeps its question
        let (r, seen) = run(&file_at("lan.example", 9000, "PUT"), "PUT", "https://lan.example/o", "body", &[(307, "https://lan.example:9002/o")], true);
        assert!(matches!(r, Err(HttpError::NeedsApproval { .. })) && seen.len() == 1, "{r:?}");
        crate::netguard::ENFORCE.with(|e| e.set(false));
        crate::connector_hosts::resolve_all();
    }

    // spec: SEC-105
    #[test]
    fn sec_105_a_grant_that_does_not_keep_the_server_alone_local_asks_as_before() {
        let grant = Grant::new().keyed("redir-lfs-port.example").own("lan.example", &[443]).file_address();
        let (r, seen) = run(&grant, "GET", "https://lan.example/x", "", &[(302, "https://lan.example:9000/o")], true);
        assert!(matches!(r, Err(HttpError::NeedsApproval { .. })) && seen.len() == 1, "{r:?}");
        assert!(grant.server_ports_for_file("lan.example").is_empty());
        crate::connector_hosts::resolve_all();
    }

    // spec: SEC-077
    #[test]
    fn sec_077_a_hop_and_a_refusal_are_one_line_each_and_never_hold_the_address() {
        use crate::connlog::{self, Verdict};
        let dir = test_dir::TestDir::new("redirect-connlog");
        let path = dir.join("connections.log");
        let _place = connlog::testing::scoped(&path);
        // a hop that is made, then a redirect to a host that is not on the list
        let (r, _) = run(&two(), "GET", "https://a.example/secret/path?token=SECRET", "", &[(302, "https://c.example/z/deep?x=SECRET2")], true);
        assert!(matches!(r, Err(HttpError::NeedsApproval { .. })));
        let lines = connlog::read();
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert_eq!((lines[1].who.as_str(), lines[1].host.as_str(), lines[1].port, &lines[1].verdict), ("Office calendar", "a.example", 443, &Verdict::Allowed));
        assert_eq!((lines[0].who.as_str(), lines[0].host.as_str(), lines[0].port), ("Office calendar", "c.example", 443));
        let Verdict::Refused(why) = &lines[0].verdict else { panic!("{:?}", lines[0]) };
        assert!(why.contains("not on its list"), "{why}");
        // a host that is not granted at all, with the connector's key as the name
        let keyed = Grant::new().keyed("caldav/localhost").own("localhost", &[80, 443]);
        let (r, _) = run(&keyed, "GET", "https://localhost/x", "", &[(302, "http://localhost/y")], true);
        assert!(r.is_err());
        let (r, _) = run(&keyed, "GET", "https://other.example/x", "", &[], true);
        assert!(r.is_err());
        let lines = connlog::read();
        assert_eq!(lines.len(), 5, "{lines:?}");
        assert_eq!((lines[0].who.as_str(), lines[0].host.as_str()), ("caldav/localhost", "other.example"));
        assert!(matches!(&lines[0].verdict, Verdict::Refused(w) if w.contains("may not connect to other.example")), "{:?}", lines[0]);
        assert_eq!((lines[1].who.as_str(), lines[1].host.as_str(), lines[1].port), ("caldav/localhost", "localhost", 80));
        assert!(matches!(&lines[1].verdict, Verdict::Refused(w) if w.contains("plain http")), "{:?}", lines[1]);
        assert_eq!((lines[2].host.as_str(), lines[2].port, &lines[2].verdict), ("localhost", 443, &Verdict::Allowed));
        // no path, query or credential reached the file
        let text = std::fs::read_to_string(&path).unwrap();
        for never in ["secret", "SECRET", "token", "/z", "/deep", "/y"] {
            assert!(!text.contains(never), "{never:?} in {text}");
        }
    }

    // spec: SEC-077
    #[test]
    fn sec_077_a_request_that_fails_is_logged_as_closed_with_words_of_our_own() {
        use crate::connlog::{self, Verdict};
        let dir = test_dir::TestDir::new("redirect-connlog-failed");
        let _place = connlog::testing::scoped(&dir.join("connections.log"));
        let grant = two();
        let plan = Plan { method: "POST", url: "https://a.example/secret", body: "12345", upload: None, grant: &grant, follow: true };
        let mut send = |_: &Hop| -> Result<Sent, HttpError> { Err(HttpError::Plain("could not reach https://a.example/secret".into())) };
        assert!(follow(&plan, &ENV, &mut send).is_err());
        let lines = connlog::read();
        assert_eq!(lines.len(), 1);
        assert_eq!((lines[0].host.as_str(), lines[0].sent, lines[0].received, &lines[0].verdict), ("a.example", 5, 0, &Verdict::Closed("the request failed".into())));
        // the answer's size is what was received
        let mut send = |_: &Hop| -> Result<Sent, HttpError> {
            let mut a = answer(200);
            a.body = vec![0; 777];
            Ok((a, None))
        };
        follow(&plan, &ENV, &mut send).unwrap();
        assert_eq!((connlog::read()[0].sent, connlog::read()[0].received), (5, 777));
    }

    // spec: SEC-050, SEC-066
    #[test]
    fn sec_050_a_stranger_is_pinned_to_public_addresses_only() {
        crate::netguard::ENFORCE.with(|e| e.set(true));
        let at = |url: &str| Origin::parse(url).unwrap();
        let pin = hop_pin(&at("https://two.example/"), true, &ENV).unwrap();
        assert_eq!(pin.target, Target::Public);
        for internal in ["https://lan.example/", "https://local.example/", "http://127.0.0.1/"] {
            assert!(hop_pin(&at(internal), true, &ENV).is_err(), "{internal}");
        }
        // a redirect of a request for a stranger to an internal name is refused before it is sent
        let (r, seen) = run(&Grant::any(), "GET", "https://a.example/", "", &[(302, "https://lan.example/")], true);
        assert!(r.is_err());
        assert_eq!(seen.len(), 1);
        crate::netguard::ENFORCE.with(|e| e.set(false));
    }

    // spec: SEC-073
    #[test]
    fn sec_073_a_refused_address_refuses_the_host_for_a_stranger_and_for_the_own_server() {
        let refused = |h: &str, _: u16| -> Vec<IpAddr> {
            let ip = |s: &str| s.parse::<IpAddr>().unwrap();
            match h {
                "multicast.example" => vec![ip("93.184.216.34"), ip("224.0.0.1")],
                "zero.example" => vec![ip("0.0.0.0")],
                "teredo.example" => vec![ip("2001:0:4136:e378:8000:63bf:3fff:fdd2")],
                "mapped.example" => vec![ip("::ffff:192.168.1.5")],
                _ => vec![],
            }
        };
        let env = Env { resolve: &refused, proxy: &no_proxy };
        let at = |url: &str| Origin::parse(url).unwrap();
        crate::netguard::ENFORCE.with(|e| e.set(true));
        for host in ["multicast.example", "zero.example", "teredo.example"] {
            let url = format!("https://{host}/");
            assert!(hop_pin(&at(&url), true, &env).unwrap_err().contains("not an address Shale connects to"), "stranger {host}");
            assert!(hop_pin(&at(&url), false, &env).unwrap_err().contains("not an address Shale connects to"), "own {host}");
        }
        for literal in ["http://[::]/", "https://224.0.0.1/", "https://[ff02::1]/", "https://[64:ff9b:1::1]/"] {
            assert!(hop_pin(&at(literal), false, &env).is_err(), "{literal}");
        }
        assert!(hop_pin(&at("https://mapped.example/"), true, &env).is_err(), "an IPv4-mapped private address is private");
        assert_eq!(hop_pin(&at("https://mapped.example/"), false, &env).unwrap().target, Target::Private, "and the own server's class is the IPv4 one");
        crate::netguard::ENFORCE.with(|e| e.set(false));
    }

    // spec: EXT-418, SEC-066
    #[test]
    fn ext_418_an_address_that_is_refused_is_not_repeated_in_the_words() {
        // the storage address of a log is signed: its secret is in the query
        let (r, seen) = run(&two(), "GET", "https://a.example/x", "", &[(302, "https://bad!name.example/blob?sig=SIGNATURE-0815")], true);
        let words = r.map(|_| ()).unwrap_err().to_string();
        assert!(words.contains("not allowed") && !words.contains("SIGNATURE-0815"), "{words}");
        assert_eq!(seen.len(), 1);
    }
}
