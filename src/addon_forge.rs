//! The real forge add-on behind the window's own host (EXT-413, #1467): the library of `crates/shale-addon-forge` runs in process over the in-process transport behind a real
//! [`AddonsApp`], started by `AddonsApp::start`, so the `ssp/hello` it gets, the features agreed and the routing of `forge/*` requests are the app's and not the test's. The
//! pretend GitHub of the crate (`fake_server`) answers on a socket of this computer; the host's own `http/request` (the connection service, with the token added from the
//! keyring) is what reaches it. Before #1467 the real add-on ran only in the crate's own `server_tests.rs`, with a hello that the test wrote itself, so a host that stopped
//! offering `forge` would not have been noticed here.
//!
//! * [`ext_413_the_window_offers_the_forge_add_on_the_forge_feature_and_everything_its_hello_needs`]: the window's list of features against the add-on's own hello, no process.
//! * [`ext_413_the_real_forge_add_on_behind_the_window_host_lists_rows_from_the_pretend_github_and_never_holds_the_token`]: the whole way, through `AddonsApp`.

use crate::extension::accounts::{model, Account};
use crate::extension::app::target::record_of;
use crate::extension::app::testkit::{linux, waker, window_hello, VERSION};
use crate::extension::app::{AddonsApp, Env, Launchers};
use crate::extension::launch::{InProcessPipes, Launcher};
use crate::extension::package::installer::{installer, shipped_manifest_name, Kind};
use crate::extension::package::store::Store;
use crate::extension::supervise::Timing;
use crate::http_curl::tests::{has_curl, mock_http_with};
use serde_json::{json, Map, Value};
use shale_addon_forge::fake_server::{FakeGithub, REPO};
use shale_source_protocol::transport::PipeReader;
use shale_source_protocol::{feature, methods, negotiate, Capabilities, ForgeListAnswer, ForgeSupport, Header, HttpRequest, Manifest, FORGE_LIST};
use std::io::{self, Read};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use test_dir::TestDir;

const ID: &str = shale_addon_forge::ID;

/// The id of the account of the test: no other test names it, so the keyring entry of its token is the test's own.
const ACCOUNT: &str = "forge1467";

/// The token of the account. It is in the keyring only: the add-on never gets it.
const TOKEN: &str = "ghp-1467-the-token-of-the-person";

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the host wrote to the add-on: the reader of the add-on's end of the pipe, passing every byte on and keeping a copy.
struct Tee {
    inner: PipeReader,
    heard: Arc<Mutex<Vec<u8>>>,
}

impl Read for Tee {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        lock(&self.heard).extend_from_slice(&buf[..n]);
        Ok(n)
    }
}

/// Launches the add-on of the crate inside this process, with a copy of everything the host sends it.
struct InProcess {
    heard: Arc<Mutex<Vec<u8>>>,
}

impl Launchers for InProcess {
    fn launcher(&self, _: &str, _: PathBuf, _: Capabilities) -> io::Result<Box<dyn Launcher>> {
        let heard = Arc::clone(&self.heard);
        Ok(Box::new(InProcessPipes::new(move |reader, writer| {
            let reader = Tee { inner: reader, heard: Arc::clone(&heard) };
            let _ = shale_addon_forge::server::serve(reader, writer);
        })))
    }
}

/// Takes the token out of the keyring of the tests when the test ends, also when it fails.
struct Token;

impl Drop for Token {
    fn drop(&mut self) {
        crate::secrets::clear_addon_secret(ID, ACCOUNT, "token");
    }
}

/// One request that reached the socket, answered by the pretend GitHub as GitHub would. The account's address is this socket, so the add-on asked `<address>/api/v3/...` (an
/// Enterprise server, FRG-004); the pretend GitHub is the one at `api.github.com` and answers for the same path below it. The headers are the ones that arrived, with the
/// login the host added.
fn answer(github: &Mutex<FakeGithub>, method: &str, path: &str, headers: &str) -> (u16, String, String) {
    let headers: Vec<Header> = headers.lines().filter_map(|l| l.split_once(':')).map(|(n, v)| Header { name: n.trim().to_string(), value: v.trim().to_string() }).collect();
    let target = path.strip_prefix("/api/v3").unwrap_or(path);
    let request = HttpRequest { account: ACCOUNT.into(), method: method.into(), url: format!("https://api.github.com{target}"), headers, body: None, follow: true, to_blob: false, from_input: None, from_output: None, tail_bytes: None };
    let reply = lock(github).respond(&request);
    match reply {
        Ok(r) => {
            let extra: String = r.headers.iter().filter(|h| !h.name.eq_ignore_ascii_case("content-type")).map(|h| format!("{}: {}\r\n", h.name, h.value)).collect();
            (r.status, extra, String::from_utf8_lossy(&crate::encoding::base64_decode(r.body_base64.as_bytes())).into_owned())
        }
        Err(e) => (502, String::new(), e.message),
    }
}

// spec: EXT-413, EXT-300, EXT-004
#[test]
fn ext_413_the_window_offers_the_forge_add_on_the_forge_feature_and_everything_its_hello_needs() {
    let manifest: Manifest = toml::from_str(shale_addon_forge::MANIFEST).expect("the manifest of the add-on reads");
    // the hello the window sends this add-on, from the list `AddonsApp::start` uses, against the one the add-on's own code answers with
    let ours = window_hello(ID, &manifest);
    let theirs = shale_addon_forge::server::hello();
    let agreed = negotiate(&ours, &theirs).expect("the window and the add-on speak a protocol in common");
    assert!(ForgeSupport::of(&agreed).forge, "the window offers `forge` and protocol 1.3 to the forge add-on: {agreed:?}");
    for needed in &theirs.features {
        assert!(agreed.has(needed), "the add-on lists {needed:?} in its hello and the window does not offer it (agreed: {:?})", agreed.features);
    }
}

// spec: EXT-413, EXT-300, EXT-302, EXT-094, FRG-002, FRG-005
#[test]
fn ext_413_the_real_forge_add_on_behind_the_window_host_lists_rows_from_the_pretend_github_and_never_holds_the_token() {
    // (the host's connection service runs curl)
    if !has_curl() {
        return;
    }
    let dir = TestDir::new("addon-forge-window");
    let (data, shipped) = (dir.join("data"), dir.join("shipped"));
    for d in [&data, &shipped] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(shipped.join(linux().helper_name(ID)), b"#!/bin/sh\n").unwrap();
    std::fs::write(shipped.join(shipped_manifest_name(ID)), shale_addon_forge::MANIFEST).unwrap();
    let installer = installer(Kind::InApp, Store::new(data.clone()), linux(), VERSION, shipped);
    // (no heartbeat: a busy machine must not make the host give the add-on up, DEV-130)
    let timing = Timing { heartbeat: Duration::from_secs(600), ..Timing::default() };
    let heard = Arc::new(Mutex::new(Vec::new()));
    let mut app = AddonsApp::new(Env { installer, launchers: Box::new(InProcess { heard: Arc::clone(&heard) }), allow_experimental: false, timing, data_root: data, index_save_every: Duration::ZERO });

    let github = Arc::new(Mutex::new(FakeGithub::new()));
    let served = Arc::clone(&github);
    let (base, _server) = mock_http_with(usize::MAX, move |method, path, headers, _body| answer(&served, method, path, headers));

    // the account as the person makes it in Settings → Add-ons: a GitHub of this computer, the token in the keyring
    let schema = app.manifest(ID).and_then(|m| m.account_schema).expect("the manifest has an account schema");
    let mut account = Account::new(&schema);
    account.id = ACCOUNT.to_string();
    account.name = "Forge".to_string();
    account.url = base;
    account.values.insert("kind".into(), json!("github"));
    // the settings of the account as the window tells them, made by the code of the app (EXT-104)
    let record = record_of(&account, app.manifest(ID).as_ref());
    let mut addons = Map::new();
    model::upsert(&mut addons, ID, account);
    let _token = Token;
    assert!(crate::secrets::set_addon_secret(ID, ACCOUNT, "token", TOKEN), "the token goes into the keyring of the tests");

    let enabled = vec![ID.to_string()];
    app.start(ID, &enabled, &waker()).expect("the add-on starts");
    app.sync_accounts(&addons, &[], &crate::vault_state::VaultSettings::default());
    let ask = |method: &str, params: Value| app.request(ID, method, params).expect("the add-on is started").wait(Duration::from_secs(120)).expect("the add-on answered");

    // the account's settings, as the window's source sends them, then a page of issues through the host's `http/request`
    let told = ask(methods::INVOKE, json!({"account": ACCOUNT, "action": "account", "record": record})).expect("the account is told");
    let page = ask(FORGE_LIST, json!({"account": ACCOUNT, "repo": REPO, "kind": "issue", "page": 2, "per_page": 30})).expect("the list is answered");
    let list: ForgeListAnswer = serde_json::from_value(page.clone()).expect("a list answer");
    assert_eq!((list.items.len(), list.next_page), (30, Some(3)), "the rows of the second page of the pretend GitHub");

    // the host agreed `forge` and everything the add-on lists, in the host that `AddonsApp::start` made; a host that did not offer `forge` fails here
    assert!(app.agreed(ID, feature::FORGE), "the window's host agreed the feature `forge` with the add-on");
    for needed in &shale_addon_forge::server::hello().features {
        assert!(app.agreed(ID, needed), "the add-on lists {needed:?} in its hello and the running host did not agree it");
    }
    assert!(app.keeps_secrets(ID), "the add-on agreed that Shale keeps its secrets");

    // the token was added by the host to every request that reached the server, and it is nowhere the add-on could read it
    let seen = lock(&github);
    assert!(seen.count(&format!("GET /repos/{REPO}/issues")) >= 1, "the list came from the pretend server: {:?}", seen.requests);
    let bearer = format!("Bearer {TOKEN}");
    assert!(!seen.headers_seen.is_empty() && seen.headers_seen.iter().all(|h| h.iter().any(|(n, v)| n.eq_ignore_ascii_case("authorization") && *v == bearer)), "every request carries the login that the host added: {:?}", seen.headers_seen);
    let heard = String::from_utf8_lossy(&lock(&heard)).into_owned();
    assert!(heard.contains(FORGE_LIST) && heard.contains(ACCOUNT), "what the host sent the add-on was recorded: {heard}");
    assert!(!heard.contains(TOKEN), "the host never sent the token to the add-on");
    assert!(!told.to_string().contains(TOKEN) && !page.to_string().contains(TOKEN), "no answer of the add-on holds the token");
}
