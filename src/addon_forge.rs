//! The real forge helper run in process by the window's add-on host.

use crate::extension::accounts::{model, Account};
use crate::extension::app::target::record_of;
use crate::extension::app::testkit::{linux, negotiated, waker, VERSION};
use crate::extension::app::{AddonsApp, Env, Launchers};
use crate::extension::launch::{InProcessPipes, Launcher};
use crate::extension::package::installer::{installer, shipped_manifest_name, Kind};
use crate::extension::package::store::Store;
use crate::extension::supervise::Timing;
use crate::http_curl::tests::{has_curl, mock_http};
use serde_json::{json, Map};
use shale_addon_forge::fake_server::{FakeGithub, REPO};
use shale_addon_forge::index::Cursors;
use shale_addon_forge::{server, ID, MANIFEST};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{feature, methods, Capabilities, ForgeItem, Header, HttpRequest, Payload, SyncResult};
use std::io;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;
use test_dir::TestDir;

const ACCOUNT: &str = "forge-host-sync-1336";
const TOKEN: &str = "test-forge-host-sync-token";

struct InProcess;

impl Launchers for InProcess {
    fn launcher(&self, _: &str, _: PathBuf, _: Capabilities) -> io::Result<Box<dyn Launcher>> {
        Ok(Box::new(InProcessPipes::new(|reader, writer| {
            server::serve(reader, writer).expect("serve the forge helper");
        })))
    }
}

struct TestToken;

impl Drop for TestToken {
    fn drop(&mut self) {
        crate::secrets::clear_addon_secret(ID, ACCOUNT, "token");
    }
}

fn github() -> (String, std::thread::JoinHandle<Vec<String>>) {
    let mut github = FakeGithub::new();
    github.overrides.insert(format!("/repos/{REPO}/issues"), json!([{ "number": 42, "title": "Index this issue", "state": "open" }]).to_string());
    github.overrides.insert(format!("/repos/{REPO}/pulls"), "[]".into());
    github.overrides.insert(format!("/repos/{REPO}/commits"), "[]".into());
    let github = Mutex::new(github);
    mock_http(3, move |method, path, headers, _| {
        let headers: Vec<Header> = headers.lines().filter_map(|line| line.split_once(':')).map(|(name, value)| Header { name: name.into(), value: value.trim().into() }).collect();
        let expected = format!("Bearer {TOKEN}");
        if !headers.iter().any(|header| header.name.eq_ignore_ascii_case("authorization") && header.value == expected) {
            return (401, "{}".into());
        }
        let path = path.strip_prefix("/api/v3").expect("GitHub Enterprise API path");
        let response = github
            .lock()
            .unwrap()
            .respond(&HttpRequest { account: ACCOUNT.into(), method: method.into(), url: format!("https://api.github.com{path}"), headers, body: None, follow: true, to_blob: false, from_input: None, from_output: None })
            .expect("fake GitHub response");
        (response.status, String::from_utf8(crate::encoding::base64_decode(response.body_base64.as_bytes())).unwrap())
    })
}

// spec: FRG-201, EXT-021, EXT-300
#[test]
fn frg_201_the_window_and_the_real_forge_helper_sync_a_repository_into_the_host_index() {
    if !has_curl() {
        return;
    }
    let dir = TestDir::new("addon-forge-sync");
    let data = dir.join("data");
    let shipped = dir.join("shipped");
    std::fs::create_dir_all(&shipped).unwrap();
    crate::fsutil::write_atomic(&shipped.join(linux().helper_name(ID)), b"in-process helper").unwrap();
    crate::fsutil::write_atomic(&shipped.join(shipped_manifest_name(ID)), MANIFEST.as_bytes()).unwrap();
    let installer = installer(Kind::InApp, Store::new(data.clone()), linux(), VERSION, shipped);
    let timing = Timing { heartbeat: Duration::from_secs(600), ..Timing::default() };
    let mut app = AddonsApp::new(Env { installer, launchers: Box::new(InProcess), allow_experimental: false, timing, data_root: data, index_save_every: Duration::ZERO });

    let (base, github_thread) = github();
    let manifest = app.manifest(ID).expect("installed forge manifest");
    let mut account = Account::new(manifest.account_schema.as_ref().expect("forge account schema"));
    account.id = ACCOUNT.into();
    account.name = "Test forge".into();
    account.url = base;
    account.values.insert("kind".into(), json!("github"));
    account.values.insert("repos".into(), json!([{ "name": REPO }]));
    let record = record_of(&account, Some(&manifest));
    let mut addons = Map::new();
    model::upsert(&mut addons, ID, account);
    let _token = TestToken;
    assert!(crate::secrets::set_addon_secret(ID, ACCOUNT, "token", TOKEN));

    let enabled = [ID.to_string()];
    let waker = waker();
    app.start(ID, &enabled, &waker).expect("start the forge helper");
    app.sync_accounts(&addons, &[], &crate::vault_state::VaultSettings::default());
    let ask = |method, params| app.request(ID, method, params).expect("the forge helper is started").wait(Duration::from_secs(120)).expect("the forge helper answered").expect("the forge request succeeded");
    ask(methods::INVOKE, json!({"account": ACCOUNT, "action": "account", "record": record}));
    let agreed = negotiated(&app, ID).expect("the running host completed its handshake");
    assert!(agreed.has(feature::FORGE), "the host negotiated the forge feature: {agreed:?}");
    for needed in server::hello().features {
        assert!(agreed.has(&needed), "the running host did not negotiate {needed}: {agreed:?}");
    }
    let result: SyncResult = serde_json::from_value(ask(methods::SYNC, json!({"account": ACCOUNT, "collection": "*"}))).expect("sync result");
    result.validate().unwrap();
    let counts = result.counts.expect("sync counts");
    assert_eq!((result.more, counts.new, counts.failed), (false, 2, 0), "{counts:?}");
    assert_eq!(github_thread.join().unwrap().len(), 3);

    app.pump(&enabled);
    let (issue, cursor) = app.index(ID).expect("the host wired the forge index").with(|index| (index.get(ACCOUNT, REPO, "issue/42").cloned(), Cursors::read(index.token(ACCOUNT, "*")).get(REPO)));
    assert!(app.remove_account(&mut addons, ID, ACCOUNT, &enabled, &waker));
    app.pump(&[]);

    let issue = issue.expect("the host applied the issue batch");
    issue.validate().unwrap();
    let Some(Payload::Other(payload)) = issue.payload else { panic!("the indexed issue must carry a forge payload") };
    let issue: ForgeItem = serde_json::from_value(payload).expect("forge issue payload");
    issue.check().unwrap();
    assert_eq!((issue.account.as_str(), issue.repo.as_str(), issue.title.as_str()), (ACCOUNT, REPO, "Index this issue"));
    assert!(cursor.is_some_and(|cursor| cursor.full_ms > 0), "the host kept the repository cursor");
}
