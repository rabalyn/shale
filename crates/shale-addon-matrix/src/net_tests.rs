//! The tests of `net.rs`: the list of servers, the redirect policy, what asks the host for a grant, and the real client against pretend servers on
//! this computer (no timing: each server answers what it is told and ends). The classification of addresses (SEC-065, SEC-066) is the broker's on
//! Linux (its tests are the broker's) and the program's [`Resolver`] in process.

use super::*;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};

fn url(text: &str) -> Url {
    Url::parse(text).unwrap()
}

/// A network whose program answers every question about a redirect with no.
fn net() -> Network {
    Network::new(Route::Direct, Arc::new(crate::testkit::Refusing), Arc::new(SystemResolver { local: true }), std::env::temp_dir())
}

fn hosts(typed: &str) -> Hosts {
    Hosts::new(typed, &net(), true).unwrap()
}

fn origin(text: &str) -> Origin {
    Origin::check(text, true).unwrap()
}

/// `n` earlier requests of a chain, all to the same server.
fn previous(n: usize) -> Vec<Url> {
    (0..n).map(|i| url(&format!("https://matrix.example.org/{i}"))).collect()
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

/// A program that records what it was asked and refuses the hosts named in `refuse`.
struct Recording {
    asked: Mutex<Vec<(String, u16)>>,
    redirects: Mutex<Vec<(String, u16, String)>>,
    refuse: Vec<&'static str>,
    calls: AtomicUsize,
}

impl Recording {
    fn new(refuse: Vec<&'static str>) -> Arc<Recording> {
        Arc::new(Recording { asked: Mutex::new(Vec::new()), redirects: Mutex::new(Vec::new()), refuse, calls: AtomicUsize::new(0) })
    }
}

impl Grants for Recording {
    fn allow_redirect(&self, _account: &str, from: (&str, u16), host: &str, port: u16) -> Result<(), String> {
        self.redirects.lock().unwrap().push((host.to_string(), port, from.0.to_string()));
        if self.refuse.contains(&host) {
            Err(format!("the person said no to {host}"))
        } else {
            Ok(())
        }
    }

    fn allow<'a>(&'a self, _account: &'a str, host: &'a str, port: u16) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.asked.lock().unwrap().push((host.to_string(), port));
            if self.refuse.contains(&host) {
                Err(format!("{host} is on the local network"))
            } else {
                Ok(())
            }
        })
    }
}

fn network_with(grants: Arc<dyn Grants>) -> Network {
    Network::new(Route::Direct, grants, Arc::new(SystemResolver { local: true }), std::env::temp_dir())
}

// spec: SEC-066
#[test]
fn sec_066_at_most_ten_hops_are_followed() {
    let h = hosts("matrix.example.org");
    let next = url("https://matrix.example.org/next");
    assert_eq!(h.judge_redirect(302, &previous(10), &next), Ok(()), "the tenth redirect is followed");
    let why = h.judge_redirect(302, &previous(11), &next).unwrap_err();
    assert!(why.contains("Matrix") && why.contains("too many"), "{why}");
}

// spec: SEC-066
#[test]
fn sec_066_a_hop_from_https_to_plain_http_is_refused_even_on_this_computer() {
    let h = hosts("matrix.example.org");
    runtime().block_on(h.add_url("http://127.0.0.1:8008")).unwrap();
    let why = h.judge_redirect(302, &previous(1), &url("http://127.0.0.1:8008/")).unwrap_err();
    assert!(why.contains("Matrix") && why.contains("plain http"), "{why}");
    let why = h.judge_redirect(302, &previous(1), &url("http://other.example.org/")).unwrap_err();
    assert!(why.contains("not allowed"), "plain http to another computer never passes: {why}");
}

// spec: EXT-172, SEC-065
#[test]
fn ext_172_a_redirect_to_a_server_that_is_not_listed_is_asked_and_a_no_fails_it_with_the_reason_and_adds_nothing() {
    let h = hosts("matrix.example.org");
    let why = h.judge_redirect(302, &previous(1), &url("https://evil.example.net/x")).unwrap_err();
    assert!(why.contains("Matrix") && why.contains("evil.example.net") && why.contains("the connection was not allowed to reach"), "{why}");
    // the same name at another port is another server
    runtime().block_on(h.add_url("https://auth.example.org")).unwrap();
    assert!(h.judge_redirect(302, &previous(1), &url("https://auth.example.org:8443/")).is_err());
    // a subdomain is never implied
    assert!(h.judge_redirect(302, &previous(1), &url("https://x.matrix.example.org/")).is_err());
    // and a refused redirect adds nothing to the list
    assert!(!h.permits(&origin("https://evil.example.net")));
}

// spec: EXT-172, SEC-065
#[test]
fn ext_172_a_yes_to_the_question_follows_the_redirect_and_puts_the_host_on_the_list_and_the_program_is_asked_once() {
    let grants = Recording::new(vec!["no.example.net"]);
    let h = Hosts::new("matrix.example.org", &network_with(grants.clone()), true).unwrap();
    assert_eq!(h.judge_redirect(302, &previous(1), &url("https://cdn.example.net/file")), Ok(()), "a yes");
    assert!(h.permits(&origin("https://cdn.example.net")), "the host is on the list from now on");
    assert_eq!(h.judge_redirect(302, &previous(1), &url("https://cdn.example.net/other")), Ok(()), "and is not asked again");
    assert_eq!(*grants.redirects.lock().unwrap(), vec![("cdn.example.net".to_string(), 443, "matrix.example.org".to_string())]);
    let why = h.judge_redirect(302, &previous(1), &url("https://no.example.net/x")).unwrap_err();
    assert!(why.contains("no.example.net") && why.contains("the person said no to no.example.net"), "a no says why: {why}");
    assert!(!h.permits(&origin("https://no.example.net")));
}

// spec: SEC-066
#[test]
fn sec_066_a_307_or_308_of_a_request_with_a_body_is_never_sent_to_another_host_a_download_may_be() {
    let grants = Recording::new(vec![]);
    let h = Hosts::new("matrix.example.org", &network_with(grants.clone()), true).unwrap();
    let rt = runtime();
    rt.block_on(h.add_url("https://auth.example.org")).unwrap();
    for status in [307, 308] {
        let why = h.judge_redirect(status, &previous(1), &url("https://auth.example.org/login")).unwrap_err();
        assert!(why.contains("Matrix") && why.contains("carries data") && why.contains("auth.example.org"), "a request that may carry data goes to no other server: {why}");
        assert!(h.judge_redirect(status, &previous(1), &url("https://cdn.example.net/x")).is_err(), "not even after a yes: the program is not asked");
    }
    assert!(grants.redirects.lock().unwrap().is_empty());
    // on the same server a 307 is fine; the other statuses go on to a listed server
    assert_eq!(h.judge_redirect(307, &previous(1), &url("https://matrix.example.org/other")), Ok(()));
    assert_eq!(h.judge_redirect(302, &previous(1), &url("https://auth.example.org/login")), Ok(()));
    // a download has no body: its 307 may go to a host the person allows
    assert_eq!(rt.block_on(bodyless(async { h.judge_redirect(307, &previous(1), &url("https://cdn.example.net/x")) })), Ok(()));
    assert!(h.permits(&origin("https://cdn.example.net")));
}

// spec: EXT-172, SEC-065
#[test]
fn ext_172_the_list_holds_the_typed_server_and_what_is_learned_from_it_and_each_new_host_is_asked_of_the_program_first() {
    let grants = Recording::new(vec![]);
    let net = network_with(grants.clone());
    let rt = runtime();
    let h = Hosts::new("example.org:8448", &net, true).unwrap();
    assert!(h.permits(&origin("https://example.org:8448")) && !h.permits(&origin("https://example.org")));
    rt.block_on(h.learn(["https://matrix.example.org", "https://auth.example.org:8443/realms/x", "http://insecure.example.org", "https://user:secret@named.example.org", "not an address", "https://matrix.example.org"]));
    assert!(h.permits(&origin("https://matrix.example.org")), "the delegation");
    assert!(h.permits(&origin("https://auth.example.org:8443")), "the account service, with its port");
    for out in ["https://insecure.example.org", "http://insecure.example.org", "https://named.example.org", "https://auth.example.org"] {
        assert!(!h.permits(&origin(out)), "{out} is not on the list");
    }
    assert_eq!(*grants.asked.lock().unwrap(), vec![("matrix.example.org".to_string(), 443), ("auth.example.org".to_string(), 8443)], "each new host once, none that is not allowed at all");
    // a typed address that is not https is no server (this computer excepted)
    assert!(Hosts::new("http://matrix.example.org", &net, false).err().unwrap().contains("https"));
    assert!(Hosts::new("http://matrix.example.org", &net, true).err().unwrap().contains("https"));
    assert!(Hosts::new("http://127.0.0.1:8008", &net, true).is_ok());
    assert!(Hosts::new("http://127.0.0.1:8008", &net, false).is_err(), "the production path takes no http at all");
}

// spec: EXT-172
#[test]
fn ext_172_a_host_that_the_program_refuses_stays_off_the_list_and_the_reason_is_told() {
    let grants = Recording::new(vec!["nas.home.example"]);
    let h = Hosts::new("matrix.example.org", &network_with(grants), true).unwrap();
    let rt = runtime();
    let why = rt.block_on(h.add_url("https://nas.home.example")).unwrap_err();
    assert!(why.contains("nas.home.example") && why.contains("on the local network"), "{why}");
    assert!(!h.permits(&origin("https://nas.home.example")));
    let redirect = h.judge_redirect(302, &previous(1), &url("https://nas.home.example/x")).unwrap_err();
    assert!(redirect.contains("on the local network"), "a redirect there says why: {redirect}");
    // the account service list keeps the hosts that were allowed and leaves the refused one out
    rt.block_on(h.set_service(["https://auth.example.org", "https://nas.home.example"]));
    assert_eq!(h.service_urls(), vec!["https://auth.example.org".to_string()]);
    // the typed server is asked too
    let refusing = Hosts::new("nas.home.example", &network_with(Recording::new(vec!["nas.home.example"])), true).unwrap();
    assert!(rt.block_on(refusing.grant_typed()).unwrap_err().contains("was refused"));
}

// spec: EXT-173
#[test]
fn ext_173_an_address_inside_the_network_is_told_from_one_outside_it() {
    for inside in ["127.0.0.1", "10.1.2.3", "172.16.0.9", "192.168.1.5", "169.254.1.1", "0.0.0.0", "100.64.0.1", "::1", "fe80::1", "fd00::1", "::ffff:10.0.0.1"] {
        assert!(is_internal(inside.parse().unwrap()), "{inside}");
    }
    for outside in ["8.8.8.8", "1.1.1.1", "100.128.0.1", "2606:4700:4700::1111"] {
        assert!(!is_internal(outside.parse().unwrap()), "{outside}");
    }
    let rt = runtime();
    let strict = SystemResolver { local: false };
    let why = rt.block_on(strict.resolve("localhost", "localhost")).unwrap_err();
    assert!(why.contains("inside your network"), "{why}");
    assert!(rt.block_on(SystemResolver { local: true }.resolve("localhost", "localhost")).is_ok());
}

fn reply(status: &str, headers: &[(&str, String)], body: &str) -> String {
    let extra: String = headers.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect();
    format!("HTTP/1.1 {status}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
}

fn json(body: &serde_json::Value) -> String {
    reply("200 OK", &[("Content-Type", "application/json".to_string())], &body.to_string())
}

fn redirect(to: &str) -> String {
    reply("302 Found", &[("Location", to.to_string())], "")
}

/// A pretend server on this computer that answers each connection with the next reply and ends; what it was asked comes back
/// as the request heads when the thread is joined. The read limit is a guard against a hang, not a measure.
fn serve(replies: Vec<String>) -> (u16, std::thread::JoinHandle<Vec<String>>) {
    serve_with(|_| replies)
}

/// [`serve`] with replies that name the server's own port.
fn serve_with(replies: impl FnOnce(u16) -> Vec<String>) -> (u16, std::thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let replies = replies(port);
    let thread = std::thread::spawn(move || {
        let mut heads = Vec::new();
        for answer in replies {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|n| n == 1) {
                head.push(byte[0]);
            }
            heads.push(String::from_utf8_lossy(&head).into_owned());
            let _ = stream.write_all(answer.as_bytes());
        }
        heads
    });
    (port, thread)
}

// spec: EXT-172, SEC-066
#[test]
fn ext_172_the_client_refuses_a_redirect_to_an_unlisted_server_and_says_so() {
    let (port, server) = serve(vec![redirect("https://elsewhere.example/x")]);
    let h = hosts(&format!("http://127.0.0.1:{port}"));
    // the runtime outlives the client: the refused request leaves an open connection in the client's pool, which is closed
    // when the client is dropped, and that needs the reactor of the runtime it was made in
    let rt = runtime();
    let _in_runtime = rt.enter();
    let client = h.client().unwrap();
    let error = rt.block_on(client.get(format!("http://127.0.0.1:{port}/start")).send()).unwrap_err();
    let text = explain(&error);
    assert!(text.contains("Matrix") && text.contains("elsewhere.example"), "{text}");
    assert_eq!(server.join().unwrap().len(), 1, "nothing was sent to the other server");
}

// spec: SEC-066
#[test]
fn sec_066_the_client_follows_a_listed_server_without_the_authorization_header() {
    let (other, second) = serve(vec![reply("200 OK", &[], "arrived")]);
    let (port, first) = serve(vec![redirect(&format!("http://localhost:{other}/b"))]);
    let h = hosts(&format!("http://127.0.0.1:{port}"));
    let rt = runtime();
    rt.block_on(h.add_url(&format!("http://localhost:{other}"))).unwrap();
    let client = h.client().unwrap();
    let body = rt.block_on(async { client.get(format!("http://127.0.0.1:{port}/a")).header("Authorization", "Bearer secret-token").send().await?.text().await }).unwrap();
    assert_eq!(body, "arrived");
    let heads = (first.join().unwrap(), second.join().unwrap());
    assert!(heads.0[0].to_ascii_lowercase().contains("authorization: bearer secret-token"), "the account's own server gets it");
    assert!(!heads.1[0].to_ascii_lowercase().contains("authorization"), "another server does not: {}", heads.1[0]);
}

// spec: EXT-172, SEC-065
#[test]
fn ext_172_the_delegation_and_the_account_service_are_put_on_the_list_when_the_homeserver_names_them_but_not_the_account_management_host() {
    let (port, server) = serve(vec![
        json(&serde_json::json!({"m.homeserver": {"base_url": "http://localhost:18008"}})),
        json(&serde_json::json!({
            "issuer": "http://localhost:18009/",
            "token_endpoint": "http://localhost:18009/oauth2/token",
            "registration_endpoint": "http://localhost:18009/oauth2/registration",
            "revocation_endpoint": "http://localhost:18010/oauth2/revoke",
            "account_management_uri": "http://localhost:18011/account",
            "authorization_endpoint": "http://localhost:18012/authorize"
        })),
    ]);
    let typed = format!("http://127.0.0.1:{port}");
    let grants = Recording::new(vec![]);
    let rt = runtime();
    let (_, guarded) = rt.block_on(guarded(&network_with(grants.clone()), &typed, true, &[], true)).unwrap();
    assert!(guarded.hosts.permits(&origin("http://localhost:18008")), "the delegation of .well-known");
    rt.block_on(guarded.learn_account_service(&url(&typed)));
    for listed in ["http://localhost:18009", "http://localhost:18010"] {
        assert!(guarded.hosts.permits(&origin(listed)), "{listed}");
    }
    assert!(!guarded.hosts.permits(&origin("http://localhost:18012")), "the page of the browser is never reached by Shale");
    assert!(!guarded.hosts.permits(&origin("http://localhost:18011")), "the account-management address is opened by the browser only: not on the list");
    assert_eq!(guarded.service_urls().len(), 2, "nor kept with the account");
    let asked: Vec<u16> = grants.asked.lock().unwrap().iter().map(|(_, p)| *p).collect();
    assert_eq!(asked, vec![port, 18008, 18009, 18010], "the typed server first, then each host that was added, once");
    assert_eq!(server.join().unwrap().len(), 2);
}

// spec: SEC-065
#[test]
fn sec_065_the_servers_kept_from_an_earlier_start_are_allowed_with_no_lookup_and_a_fresh_answer_replaces_them() {
    // nothing is asked: no discovery, and the client is only built
    let kept = ["https://auth.example.org".to_string(), "https://revoke.example.org:8443".to_string(), "http://insecure.example.org".to_string()];
    let rt = runtime();
    let (_, guarded) = rt.block_on(guarded(&net(), "https://matrix.example.org", false, &kept, true)).unwrap();
    let h = &guarded.hosts;
    assert!(h.permits(&origin("https://auth.example.org")) && h.permits(&origin("https://revoke.example.org:8443")), "the issuer is allowed on a start without the network");
    assert!(!h.permits(&origin("http://insecure.example.org")), "a kept address that is not allowed stays off");
    assert!(h.judge_redirect(302, &previous(1), &url("https://auth.example.org/x")).is_ok());
    // an answer with nothing usable drops nothing
    rt.block_on(h.set_service(["not an address", "http://insecure.example.org"]));
    assert!(h.permits(&origin("https://auth.example.org")));
    // a fresh answer replaces the kept list, and what is kept for the next start is what is on the list now
    rt.block_on(h.set_service(["https://other.example.org"]));
    assert!(!h.permits(&origin("https://auth.example.org")) && h.permits(&origin("https://other.example.org")));
    assert_eq!(guarded.service_urls(), vec!["https://other.example.org".to_string()]);
}

// spec: EXT-173
#[test]
fn ext_173_the_name_of_a_server_not_on_the_list_is_not_resolved_by_the_direct_route() {
    let h = hosts("matrix.example.org");
    let why = runtime().block_on(resolve_listed(h, "elsewhere.example".to_string())).err().unwrap();
    assert!(why.contains("Matrix") && why.contains("elsewhere.example") && why.contains("not one of this account's servers"), "{why}");
}
