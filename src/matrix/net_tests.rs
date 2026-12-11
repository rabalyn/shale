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
    assert!(why.contains("Matrix") && why.contains("carries data") && why.contains("auth.example.org"), "a request that may carry data goes to no other server: {why}");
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
    assert!(why.contains("Matrix") && why.contains("elsewhere.example") && why.contains("approve"), "{why}");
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
fn sec_065_the_delegation_and_the_account_service_are_put_on_the_list_when_the_homeserver_names_them_but_not_the_account_management_host() {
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
    let (_, guarded) = runtime().block_on(guarded(&typed, true, &[], None)).unwrap();
    assert!(guarded.hosts.permits(&origin("http://localhost:18008")), "the delegation of .well-known");
    runtime().block_on(guarded.learn_account_service(&url(&typed)));
    for listed in ["http://localhost:18009", "http://localhost:18010"] {
        assert!(guarded.hosts.permits(&origin(listed)), "{listed}");
    }
    assert!(!guarded.hosts.permits(&origin("http://localhost:18012")), "the page of the browser is never reached by Shale");
    assert!(!guarded.hosts.permits(&origin("http://localhost:18011")), "the account-management address is opened by the browser only: not on the list");
    assert_eq!(guarded.service_urls().len(), 2, "nor kept with the account");
    assert_eq!(server.join().unwrap().len(), 2);
}

// spec: SEC-065
#[test]
fn sec_065_the_servers_kept_from_an_earlier_start_are_allowed_with_no_lookup_and_a_fresh_answer_replaces_them() {
    // nothing is asked: no discovery, and the client is only built
    let kept = ["https://auth.example.org".to_string(), "https://revoke.example.org:8443".to_string(), "http://insecure.example.org".to_string()];
    let (_, guarded) = runtime().block_on(guarded("https://matrix.example.org", false, &kept, None)).unwrap();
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

// ---------------------------------------------------------------- the question about a redirect (SEC-065, SEC-066, #994)

use crate::connector_hosts::{self, Question};

fn asked(key: &str) -> Option<Question> {
    connector_hosts::pending().filter(|q| q.key == key)
}

/// What the window does with "Allow redirects": the question is gone and the host is on the account's list.
fn allow(q: &Question) {
    connector_hosts::resolve(q);
    connector_hosts::allow_redirects(&q.key, &q.to).unwrap();
}

fn get(rt: &tokio::runtime::Runtime, client: &reqwest::Client, url: String, token: bool) -> Result<String, String> {
    rt.block_on(async {
        let request = if token { client.get(url).header("Authorization", "Bearer secret-token") } else { client.get(url) };
        request.send().await?.text().await
    })
    .map_err(|e| explain(&e))
}

// spec: SEC-065, SEC-066
#[test]
fn sec_066_a_redirect_to_an_unlisted_server_posts_the_question_once_and_the_failure_says_what_to_approve() {
    connector_hosts::resolve_all();
    let key = "matrix/sec066-ask";
    let (port, server) = serve(vec![redirect("https://elsewhere.example/x"), redirect("https://elsewhere.example/x")]);
    let rt = runtime();
    let _g = rt.enter();
    let client = hosts(&format!("http://127.0.0.1:{port}")).keyed(Some(key)).client().unwrap();
    for _ in 0..2 {
        let text = get(&rt, &client, format!("http://127.0.0.1:{port}/start"), true).unwrap_err();
        assert!(text.contains("Matrix") && text.contains("elsewhere.example") && text.contains("approve"), "{text}");
    }
    let q = asked(key).expect("the question is posted");
    assert_eq!((q.connector.as_str(), q.from.host.as_str(), q.to.host.as_str(), q.with_body), ("Matrix", "127.0.0.1", "elsewhere.example", false));
    connector_hosts::resolve(&q);
    assert!(connector_hosts::pending().is_none(), "the same question is kept once");
    assert_eq!(server.join().unwrap().len(), 2, "nothing was sent to the other server");
}

// spec: SEC-066
#[test]
fn sec_066_after_allow_redirects_the_next_try_follows_without_the_access_token() {
    connector_hosts::resolve_all();
    let key = "matrix/sec066-allow";
    let (other, second) = serve(vec![reply("200 OK", &[], "arrived")]);
    let to = format!("http://localhost:{other}/b");
    let (port, first) = serve(vec![redirect(&to), redirect(&to)]);
    let rt = runtime();
    let _g = rt.enter();
    let h = hosts(&format!("http://127.0.0.1:{port}")).keyed(Some(key));
    let client = h.client().unwrap();
    let url = format!("http://127.0.0.1:{port}/a");
    assert!(get(&rt, &client, url.clone(), true).unwrap_err().contains("approve"));
    allow(&asked(key).expect("the question is posted"));
    assert_eq!(get(&rt, &client, url, true).as_deref(), Ok("arrived"));
    let (heads, other_heads) = (first.join().unwrap(), second.join().unwrap());
    assert!(heads[1].to_ascii_lowercase().contains("authorization: bearer secret-token"), "the account's own server gets the token");
    assert!(!other_heads[0].to_ascii_lowercase().contains("authorization"), "the allowed host does not: {}", other_heads[0]);
    // the answer is the account's: another account has no such host
    let elsewhere = hosts(&format!("http://127.0.0.1:{port}")).keyed(Some("matrix/sec066-allow-other"));
    assert!(!elsewhere.permits(&origin(&format!("http://localhost:{other}"))));
    connector_hosts::forget(key).unwrap();
}

// spec: SEC-066
#[test]
fn sec_066_refuse_is_the_default_and_the_question_is_not_asked_again_after_it() {
    connector_hosts::resolve_all();
    let key = "matrix/sec066-refuse";
    let (port, server) = serve(vec![redirect("https://elsewhere.example/x"), redirect("https://elsewhere.example/x")]);
    let rt = runtime();
    let _g = rt.enter();
    let client = hosts(&format!("http://127.0.0.1:{port}")).keyed(Some(key)).client().unwrap();
    let url = format!("http://127.0.0.1:{port}/a");
    assert!(get(&rt, &client, url.clone(), false).unwrap_err().contains("approve"), "no answer is a refusal that says what to approve");
    connector_hosts::refuse(&asked(key).unwrap());
    let text = get(&rt, &client, url, false).unwrap_err();
    assert!(text.contains("elsewhere.example") && asked(key).is_none(), "still refused, and nothing asks again: {text}");
    assert!(connector_hosts::approved(key).is_empty());
    server.join().unwrap();
    connector_hosts::resolve_all();
}

// spec: SEC-066
#[test]
fn sec_066_a_307_or_308_to_another_server_asks_with_data_and_only_the_new_address_lets_it_go() {
    connector_hosts::resolve_all();
    let key = "matrix/sec066-new-address";
    let dir = test_dir::TestDir::new("matrix-new-address");
    let layout = crate::matrix::accounts::Layout::new(dir.path().join("matrix"));
    let (other, second) = serve(vec![reply("200 OK", &[], "arrived")]);
    let to = format!("http://localhost:{other}/b");
    let (port, first) = serve(vec![reply("307 Temporary Redirect", &[("Location", to.clone())], ""), reply("308 Permanent Redirect", &[("Location", to.clone())], ""), reply("308 Permanent Redirect", &[("Location", to)], "")]);
    let old = origin(&format!("http://127.0.0.1:{port}"));
    let record = crate::matrix::accounts::Record {
        id: "sec066-new-address".into(),
        user_id: "@a:x.org".into(),
        device_id: "D".into(),
        homeserver: format!("http://127.0.0.1:{port}/"),
        method: crate::matrix::accounts::Method::Sso,
        client_id: None,
        hosts: Vec::new(),
    };
    layout.save(&record).unwrap();
    let rt = runtime();
    let _g = rt.enter();
    let h = hosts(&format!("http://127.0.0.1:{port}")).keyed(Some(key));
    let client = h.client().unwrap();
    let url = format!("http://127.0.0.1:{port}/a");
    assert!(get(&rt, &client, url.clone(), true).unwrap_err().contains("carries data"));
    let q = asked(key).expect("the question is posted");
    assert!(q.with_body, "a 307 may carry a body: only the new address lets it go");
    // "Allow redirects" is for requests without a body: the host is on the list, and a 308 still asks with data
    allow(&q);
    assert!(h.permits(&origin(&format!("http://localhost:{other}"))));
    let text = get(&rt, &client, url.clone(), true).unwrap_err();
    assert!(text.contains("carries data") && asked(key).is_some_and(|q| q.with_body), "{text}");
    connector_hosts::resolve_all();
    // "This is the new address of my server": the account's homeserver moves, and the request goes on
    let new = origin(&format!("http://localhost:{other}"));
    assert!(!super::redirects::move_homeserver(&layout, key, &new, &old).unwrap(), "only the server of the account can move");
    assert!(super::redirects::holds_server(&layout, key, &old));
    assert!(super::redirects::move_homeserver(&layout, key, &old, &new).unwrap());
    assert_eq!(layout.find("sec066-new-address").unwrap().unwrap().homeserver, format!("http://localhost:{other}/"));
    assert_eq!(get(&rt, &client, url, true).as_deref(), Ok("arrived"), "the new address gets the request");
    let (heads, other_heads) = (first.join().unwrap(), second.join().unwrap());
    assert_eq!((heads.len(), other_heads.len()), (3, 1));
    connector_hosts::forget(key).unwrap();
}

// spec: SEC-066
#[test]
fn sec_066_a_307_of_a_request_without_a_body_goes_to_an_allowed_host_and_never_to_another() {
    connector_hosts::resolve_all();
    let key = "matrix/sec066-bodyless";
    let h = hosts("matrix.example.org").keyed(Some(key));
    connector_hosts::allow_redirects(key, &origin("https://cdn.example.net")).unwrap();
    let next = url("https://cdn.example.net/file");
    let rt = runtime();
    assert_eq!(rt.block_on(bodyless(async { h.judge_redirect(307, &previous(1), &next) })), Ok(()), "a download is sent again as it is");
    assert_eq!(rt.block_on(bodyless(async { h.judge_redirect(308, &previous(1), &next) })), Ok(()));
    assert!(h.judge_redirect(308, &previous(1), &next).unwrap_err().contains("carries data"), "the same hop for a request that may carry data asks");
    assert!(connector_hosts::pending().is_some_and(|q| q.with_body && q.to.host == "cdn.example.net"));
    let why = rt.block_on(bodyless(async { h.judge_redirect(307, &previous(1), &url("https://other.example.net/file")) })).unwrap_err();
    assert!(why.contains("other.example.net") && why.contains("approve"), "an unlisted host asks even for a download: {why}");
    connector_hosts::forget(key).unwrap();
    connector_hosts::resolve_all();
}

// spec: SEC-065, SEC-066
#[test]
fn sec_065_the_resolver_asks_the_same_question_for_a_name_that_is_not_on_the_list() {
    connector_hosts::resolve_all();
    let key = "matrix/sec065-resolver";
    let h = hosts("matrix.example.org").keyed(Some(key));
    let why = h.admit("cdn.example.net", &[ip("8.8.8.8")]).unwrap_err();
    assert!(why.contains("Matrix") && why.contains("cdn.example.net") && why.contains("approve"), "{why}");
    let q = asked(key).expect("the resolver posts the question");
    assert_eq!((q.from.host.as_str(), q.to.host.as_str()), ("matrix.example.org", "cdn.example.net"));
    allow(&q);
    assert_eq!(h.admit("cdn.example.net", &[ip("8.8.8.8")]).unwrap().len(), 1, "after the answer the name is resolved, still held to the public internet");
    assert!(h.admit("cdn.example.net", &[ip("127.0.0.1")]).is_err());
    connector_hosts::forget(key).unwrap();
}

/// The `.well-known` of a typed server that names `base` as the homeserver.
fn well_known(base: &str) -> String {
    json(&serde_json::json!({"m.homeserver": {"base_url": base}}))
}

// spec: SEC-065
#[test]
fn sec_065_a_well_known_that_names_another_homeserver_asks_and_allow_lets_the_next_login_use_it() {
    connector_hosts::resolve_all();
    let (port, server) = serve((0..3).map(|_| well_known("http://localhost:18008")).collect());
    let typed = format!("http://127.0.0.1:{port}");
    let key = super::redirects::login_key(&typed);
    let account = "matrix/sec065-login";
    let rt = runtime();
    let _g = rt.enter();
    let Err(words) = rt.block_on(guarded(&typed, true, &[], Some(account))) else { panic!("the login must stop") };
    assert!(words.contains(&format!("127.0.0.1:{port}")) && words.contains("localhost:18008") && words.contains("sign in again"), "{words}");
    let q = asked(&key).expect("the question names the typed server and the delegated one");
    assert_eq!((q.from.host.as_str(), q.to.host.as_str(), q.with_body), ("127.0.0.1", "localhost", false));
    // Refuse: stops as before, and asks nothing again
    connector_hosts::refuse(&q);
    assert!(rt.block_on(guarded(&typed, true, &[], Some(account))).is_err() && asked(&key).is_none());
    // Allow: the next login goes on against the delegated server, which is on the list
    connector_hosts::ask_again(&key, "localhost:18008");
    allow(&q);
    let (_, through) = rt.block_on(guarded(&typed, true, &[], Some(account))).unwrap();
    assert!(through.hosts.permits(&origin("http://localhost:18008")));
    // it stays in the account's list once the login is through
    super::redirects::carry_over(&key, account);
    assert_eq!(connector_hosts::approved(account), ["localhost:18008"]);
    assert!(connector_hosts::approved(&key).is_empty());
    connector_hosts::forget(account).unwrap();
    server.join().unwrap();
}

// spec: SEC-065
#[test]
fn sec_065_a_well_known_that_names_the_typed_server_itself_asks_nothing() {
    connector_hosts::resolve_all();
    let (port, server) = serve_with(|port| vec![well_known(&format!("http://127.0.0.1:{port}"))]);
    let typed = format!("http://127.0.0.1:{port}");
    let rt = runtime();
    let _g = rt.enter();
    assert!(rt.block_on(guarded(&typed, true, &[], Some("matrix/sec065-same"))).is_ok());
    assert!(connector_hosts::pending().is_none());
    server.join().unwrap();
}
