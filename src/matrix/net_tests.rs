//! The tests of `net.rs`: the list of servers, the redirect policy, the resolver's class check, and the real client against
//! pretend servers on this computer (no timing: each server answers what it is told and ends).

use super::*;
use std::io::{Read, Write};
use std::net::TcpListener;

fn url(text: &str) -> Url {
    Url::parse(text).unwrap()
}

fn hosts(typed: &str) -> Hosts {
    Hosts::with_env(typed, &|_| None).unwrap()
}

fn origin(text: &str) -> Origin {
    Origin::parse(text).unwrap()
}

fn ip(text: &str) -> IpAddr {
    text.parse().unwrap()
}

/// `n` earlier requests of a chain, all to the same server.
fn previous(n: usize) -> Vec<Url> {
    (0..n).map(|i| url(&format!("https://matrix.example.org/{i}"))).collect()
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
    h.add_url("http://127.0.0.1:8008").unwrap();
    let why = h.judge_redirect(302, &previous(1), &url("http://127.0.0.1:8008/")).unwrap_err();
    assert!(why.contains("Matrix") && why.contains("plain http"), "{why}");
    let why = h.judge_redirect(302, &previous(1), &url("http://other.example.org/")).unwrap_err();
    assert!(why.contains("not allowed"), "plain http to another computer never passes: {why}");
}

// spec: SEC-065, SEC-066
#[test]
fn sec_065_a_redirect_to_a_server_that_is_not_listed_is_refused_naming_matrix_and_the_host() {
    let h = hosts("matrix.example.org");
    let why = h.judge_redirect(302, &previous(1), &url("https://evil.example.net/x")).unwrap_err();
    assert!(why.contains("Matrix") && why.contains("evil.example.net"), "{why}");
    // the same name at another port is another server
    h.add_url("https://auth.example.org").unwrap();
    assert!(h.judge_redirect(302, &previous(1), &url("https://auth.example.org:8443/")).is_err());
    // a subdomain is never implied
    assert!(h.judge_redirect(302, &previous(1), &url("https://x.matrix.example.org/")).is_err());
}

// spec: SEC-065, SEC-066
#[test]
fn sec_065_a_redirect_to_a_listed_server_is_followed_a_307_to_another_server_is_not() {
    let h = hosts("matrix.example.org");
    h.add_url("https://auth.example.org").unwrap();
    assert_eq!(h.judge_redirect(302, &previous(1), &url("https://auth.example.org/login")), Ok(()));
    assert_eq!(h.judge_redirect(301, &previous(1), &url("https://auth.example.org/login")), Ok(()));
    let why = h.judge_redirect(307, &previous(1), &url("https://auth.example.org/login")).unwrap_err();
    assert!(why.contains("Matrix") && why.contains("carry data"), "a request that may carry data goes to no other server: {why}");
    assert!(h.judge_redirect(308, &previous(1), &url("https://auth.example.org/login")).is_err());
    // on the same server a 307 is fine
    assert_eq!(h.judge_redirect(307, &previous(1), &url("https://matrix.example.org/other")), Ok(()));
}

// spec: SEC-066
#[test]
fn sec_066_a_redirect_to_an_address_is_as_internal_as_the_first_one_at_most() {
    let h = hosts("matrix.example.org");
    h.add_url("https://10.0.0.7").unwrap();
    // the typed server has not been looked up yet: a literal address of another server is held to the internet
    let why = h.judge_redirect(302, &previous(1), &url("https://10.0.0.7/")).unwrap_err();
    assert!(why.contains("Matrix") && why.contains("the local network"), "{why}");
    // a person's own server on this network: an address of the same kind is fine, a more internal one is not
    let own = hosts("https://192.168.1.5");
    own.add_url("https://192.168.1.6").unwrap();
    own.add_url("https://127.0.0.1").unwrap();
    let from = [url("https://192.168.1.5/")];
    assert_eq!(own.judge_redirect(302, &from, &url("https://192.168.1.6/")), Ok(()));
    let why = own.judge_redirect(302, &from, &url("https://127.0.0.1/")).unwrap_err();
    assert!(why.contains("this computer"), "{why}");
}

// spec: SEC-066
#[test]
fn sec_066_a_later_answer_of_the_name_is_never_more_internal_than_the_first() {
    let h = hosts("matrix.example.org");
    let first = h.admit("matrix.example.org", &[ip("8.8.8.8"), ip("2606:4700:4700::1111")]).unwrap();
    assert_eq!(first.len(), 2, "every checked address, for the connection to use");
    let why = h.admit("matrix.example.org", &[ip("127.0.0.1")]).unwrap_err();
    assert!(why.contains("Matrix") && why.contains("this computer"), "a name that turns to an address inside is refused: {why}");
    assert!(h.admit("matrix.example.org", &[ip("8.8.8.8"), ip("10.0.0.1")]).is_err(), "one internal address makes the answer internal");
    assert!(h.admit("matrix.example.org", &[]).unwrap_err().contains("could not be found"));
}

// spec: SEC-050, SEC-066
#[test]
fn sec_066_a_server_the_homeserver_names_gets_public_addresses_when_the_typed_server_is_public() {
    let h = hosts("matrix.example.org");
    h.add_url("https://auth.example.org").unwrap();
    // the delegation is looked up before any answer for the typed name: the stranger rule holds from the start
    assert!(h.admit("auth.example.org", &[ip("10.0.0.5")]).is_err());
    assert_eq!(h.admit("auth.example.org", &[ip("8.8.4.4")]).unwrap().len(), 1);
    // a name that is no server of the account is not resolved at all
    let why = h.admit("elsewhere.example", &[ip("8.8.8.8")]).unwrap_err();
    assert!(why.contains("Matrix may not connect to elsewhere.example"), "{why}");
}

// spec: SEC-066
#[test]
fn sec_066_a_server_on_the_local_network_may_name_servers_on_the_local_network_but_not_this_computer() {
    let h = hosts("matrix.home.example");
    assert!(h.admit("matrix.home.example", &[ip("192.168.1.5")]).is_ok());
    h.add_url("https://auth.home.example").unwrap();
    assert!(h.admit("auth.home.example", &[ip("192.168.1.6")]).is_ok());
    assert!(h.admit("auth.home.example", &[ip("8.8.8.8")]).is_ok(), "less internal is fine");
    assert!(h.admit("auth.home.example", &[ip("127.0.0.1")]).is_err());
}

// spec: SEC-066
#[test]
fn sec_066_the_proxy_of_the_environment_is_resolved_without_being_a_server_of_the_account() {
    let env = |name: &str| (name == "https_proxy").then(|| "http://proxy.corp.example:3128".to_string());
    let h = Hosts::with_env("matrix.example.org", &env).unwrap();
    assert!(h.admit("proxy.corp.example", &[ip("10.1.1.1")]).is_ok());
    assert!(hosts("matrix.example.org").admit("proxy.corp.example", &[ip("10.1.1.1")]).is_err(), "without the setting it is a stranger");
}

// spec: SEC-065
#[test]
fn sec_065_the_list_holds_the_typed_server_and_what_is_learned_from_it() {
    let h = hosts("example.org:8448");
    assert!(h.permits(&origin("https://example.org:8448")) && !h.permits(&origin("https://example.org")));
    h.learn(["https://matrix.example.org", "https://auth.example.org:8443/realms/x", "http://insecure.example.org", "https://user:secret@named.example.org", "not an address"]);
    assert!(h.permits(&origin("https://matrix.example.org")), "the delegation");
    assert!(h.permits(&origin("https://auth.example.org:8443")), "the account service, with its port");
    for out in ["https://insecure.example.org", "http://insecure.example.org", "https://named.example.org", "https://auth.example.org"] {
        assert!(!h.permits(&origin(out)), "{out} is not on the list");
    }
    // a typed address that is not https is no server (this computer excepted)
    assert!(Hosts::new("http://matrix.example.org").unwrap_err().contains("https"));
    assert!(Hosts::new("http://127.0.0.1:8008").is_ok());
    // a typed address is its own first answer
    assert_eq!(hosts("http://127.0.0.1:8008").state().ceiling, Some(Target::Loopback));
    assert_eq!(hosts("https://192.168.1.5").state().ceiling, Some(Target::Private));
    assert_eq!(hosts("matrix.example.org").state().ceiling, None);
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
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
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

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

// spec: SEC-065, SEC-066
#[test]
fn sec_066_the_client_refuses_a_redirect_to_an_unlisted_server_and_says_so() {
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
    h.add_url(&format!("http://localhost:{other}")).unwrap();
    let client = h.client().unwrap();
    let body = runtime().block_on(async { client.get(format!("http://127.0.0.1:{port}/a")).header("Authorization", "Bearer secret-token").send().await?.text().await }).unwrap();
    assert_eq!(body, "arrived");
    let heads = (first.join().unwrap(), second.join().unwrap());
    assert!(heads.0[0].to_ascii_lowercase().contains("authorization: bearer secret-token"), "the account's own server gets it");
    assert!(!heads.1[0].to_ascii_lowercase().contains("authorization"), "another server does not: {}", heads.1[0]);
}

// spec: SEC-065
#[test]
fn sec_065_the_delegation_and_the_account_service_are_put_on_the_list_when_the_homeserver_names_them() {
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
    let (_, guarded) = runtime().block_on(guarded(&typed, true, &[])).unwrap();
    assert!(guarded.hosts.permits(&origin("http://localhost:18008")), "the delegation of .well-known");
    runtime().block_on(guarded.learn_account_service(&url(&typed)));
    for listed in ["http://localhost:18009", "http://localhost:18010", "http://localhost:18011"] {
        assert!(guarded.hosts.permits(&origin(listed)), "{listed}");
    }
    assert!(!guarded.hosts.permits(&origin("http://localhost:18012")), "the page of the browser is never reached by Shale");
    assert_eq!(server.join().unwrap().len(), 2);
}

// spec: SEC-065
#[test]
fn sec_065_the_servers_kept_from_an_earlier_start_are_allowed_with_no_lookup_and_a_fresh_answer_replaces_them() {
    // nothing is asked: no discovery, and the client is only built
    let kept = ["https://auth.example.org".to_string(), "https://revoke.example.org:8443".to_string(), "http://insecure.example.org".to_string()];
    let (_, guarded) = runtime().block_on(guarded("https://matrix.example.org", false, &kept)).unwrap();
    let h = &guarded.hosts;
    assert!(h.permits(&origin("https://auth.example.org")) && h.permits(&origin("https://revoke.example.org:8443")), "the issuer is allowed on a start without the network");
    assert!(!h.permits(&origin("http://insecure.example.org")), "a kept address that is not allowed stays off");
    assert!(h.admit("auth.example.org", &[ip("8.8.8.8")]).is_ok(), "the resolver lets the issuer through");
    assert!(h.judge_redirect(302, &previous(1), &url("https://auth.example.org/x")).is_ok());
    // an answer with nothing usable drops nothing
    h.set_service(["not an address", "http://insecure.example.org"]);
    assert!(h.permits(&origin("https://auth.example.org")));
    // a fresh answer replaces the kept list, and what is kept for the next start is what is on the list now
    h.set_service(["https://other.example.org"]);
    assert!(!h.permits(&origin("https://auth.example.org")) && h.permits(&origin("https://other.example.org")));
    assert_eq!(guarded.service_urls(), vec!["https://other.example.org".to_string()]);
}
