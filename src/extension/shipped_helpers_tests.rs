//! The real helpers of the first-party add-ons (`shale-source-<id>`, the binaries of `crates/shale-addon-*`) started the way the app starts
//! them on macOS: through [`ProcessLauncher`], so through `sandbox-exec` with the Seatbelt profile of the helper policy (EXT-031, EXT-069,
//! EXT-079), with the capabilities of the manifest that is shipped beside each helper (EXT-106). Each one answers the SDK's conformance
//! kit (EXT-252) under that profile, and the Zammad and CalDAV helpers run a sync against their crate's fake host (no server, no network:
//! the host answers their `http/request`). A profile that is missing what a helper needs shows here as a helper that dies or does not answer.
//!
//! The helpers are found where the host finds a shipped helper in a development build (`shipped_dir`: `target/<profile>`); a workspace
//! build or test run builds them (`cargo build --locked` of the default members). On Linux the same helpers run in the sandbox in the env
//! suites (`addon_zammad::env_tests`, `addon_caldav::env_tests`, `extension::chat::env_tests`).

use super::launch::{work_dir, Launcher, ProcessLauncher};
use serde_json::json;
use shale_addon_sdk::conformance::{assert_conforms, Helper, Subject};
use shale_addon_sdk::retry::RetryPolicy;
use shale_source_protocol::transport::Endpoint;
use shale_source_protocol::{feature, methods, Hello, Manifest, ProtocolVersion, SyncResult};
use std::io::{Read, Write};
use std::path::PathBuf;
use test_dir::TestDir;

/// The id of every first-party add-on with a helper of its own: the `manifest.toml` of each crate of the workspace that has one
/// (the add-on crates; the SDK and the protocol have none). Read from the files, so a new add-on is tested without naming it here.
fn addons() -> Vec<String> {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("crates");
    let mut ids: Vec<String> =
        std::fs::read_dir(&crates).unwrap().filter_map(|e| std::fs::read_to_string(e.ok()?.path().join("manifest.toml")).ok()).map(|text| toml::from_str::<Manifest>(&text).expect("an add-on's manifest.toml is a manifest").id).collect();
    ids.sort();
    assert!(ids.len() >= 6, "the add-ons of the workspace are found: {ids:?}");
    ids
}

/// The built helper of `id` and the manifest shipped beside it.
fn shipped(id: &str) -> (PathBuf, Manifest) {
    let exe = std::env::current_exe().expect("the path of the test binary");
    let dir = super::app::shipped_dir(&exe, true);
    let helper = dir.join(format!("shale-source-{id}"));
    let manifest = dir.join(super::package::installer::shipped_manifest_name(id));
    assert!(helper.is_file() && manifest.is_file(), "the helper is not built: no {} and {}. Build it first: cargo build --locked -p shale-addon-{id}", helper.display(), manifest.display());
    let text = std::fs::read_to_string(&manifest).unwrap();
    (helper, toml::from_str(&text).unwrap_or_else(|e| panic!("{} is not a manifest: {e}", manifest.display())))
}

/// A launcher of the helper of `id` in the sandbox, with the data folder below `root` and the capabilities of its manifest.
fn launcher(id: &str, root: &std::path::Path) -> ProcessLauncher {
    let (helper, manifest) = shipped(id);
    assert!(crate::sandbox::support().files, "this system confines programs: {}", crate::sandbox::support().describe());
    let launcher = ProcessLauncher::new(id, helper, root.to_path_buf()).unwrap();
    let launcher = launcher.capabilities(manifest.capabilities);
    let cmd = launcher.command().unwrap_or_else(|e| panic!("{id}: the helper is refused: {e}"));
    assert_eq!(cmd.get_program(), "/usr/bin/sandbox-exec", "{id}: the helper runs under its Seatbelt profile, never without it");
    launcher
}

type Wire = Endpoint<Box<dyn Read + Send>, Box<dyn Write + Send>>;

/// The helper of `id`, started in the sandbox: its connection and its process.
fn start(id: &str, root: &std::path::Path) -> (Wire, std::process::Child) {
    let link = launcher(id, root).launch().unwrap_or_else(|e| panic!("{id}: the helper did not start: {e}"));
    (Endpoint::new(link.reader, link.writer), link.process.expect("a child process"))
}

/// The helper's process has ended on its own once its stdin closed, with no signal (a sandbox denial that kills it shows here).
fn ends_cleanly(id: &str, wire: Wire, mut child: std::process::Child) {
    drop(wire);
    let status = child.wait().unwrap();
    assert!(status.success(), "{id}: the helper ended with {status:?}");
}

// spec: EXT-031, EXT-069, EXT-079, EXT-252
#[test]
fn ext_069_every_shipped_helper_conforms_under_its_macos_profile() {
    for id in addons() {
        let root = TestDir::new(&format!("helper-conforms-{id}"));
        let (_, mut manifest) = shipped(&id);
        // the packaging names the targets; the file does not
        if manifest.targets.is_empty() {
            manifest.targets.push("aarch64-apple-darwin".into());
        }
        let (data_root, helper_id) = (root.to_path_buf(), id.clone());
        let start = move || {
            let link = launcher(&helper_id, &data_root).launch().unwrap_or_else(|e| panic!("{helper_id}: the helper did not start: {e}"));
            let (mut child, id) = (link.process.expect("a child process"), helper_id.clone());
            Helper::new(link.reader, link.writer).on_close(move || {
                let status = child.wait().unwrap();
                assert!(status.success(), "{id}: the helper ended with {status:?}");
            })
        };
        assert_conforms(&Subject { id, start: Box::new(start), manifest, retry: RetryPolicy::DEFAULT });
    }
}

// spec: EXT-031, EXT-069, EXT-079, EXT-106
#[test]
fn ext_069_the_zammad_helper_syncs_under_its_macos_profile_and_keeps_its_state_in_its_data_folder() {
    use shale_addon_zammad::fake_host::FakeHost;
    const VAULT: &str = "9f2c4a1b07";
    let root = TestDir::new("helper-zammad-sync");
    let (mut wire, child) = start("zammad", &root);
    let mut host = FakeHost::new();
    for id in 1..=3 {
        host.zammad.add_ticket(id, &format!("Ticket {id}"), "open", "2026-11-28T08:00:00.000Z", &[]);
        host.zammad.tickets[id as usize - 1]["created_at"] = json!("2026-11-01T10:00:00.000Z");
        let article = json!({"id": id * 100, "ticket_id": id, "type": "email", "sender": "Customer", "internal": false, "from": "Max <max@kunde.example>", "content_type": "text/plain", "body": "Hello", "created_at": "2026-11-01T10:00:00.000Z", "attachments": []});
        host.zammad.add_article(id, article);
    }
    let ours = Hello::new(vec![ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1)], &feature::V1_1);
    let theirs: Hello = serde_json::from_value(host.request_over(&mut wire, 1, methods::HELLO, serde_json::to_value(&ours).unwrap()).unwrap()).unwrap();
    assert_eq!(theirs.extension.map(|e| e.id), Some("zammad".to_string()));
    let record = json!({"name": "Work", "url": "http://127.0.0.1:3000", "folder": "Zammad-Tickets", "queries": [{"name": "all", "text": "*", "paused": false}]});
    let sync = json!({"account": "Work", "collection": "*", "vault": VAULT, "time_zone": "UTC0", "confirmed": true, "record": record});
    let done: SyncResult = serde_json::from_value(host.request_over(&mut wire, 2, methods::SYNC, sync).unwrap()).unwrap();
    assert_eq!(done.counts.as_ref().map(|c| (c.new, c.failed)), Some((3, 0)), "{done:?}");
    assert_eq!(host.proposals.len(), 3);
    // the state was written by the helper, in its own folder, which is the one place the profile lets it write
    let state = shale_addon_zammad::state::path_of(&work_dir(&root, "zammad"), "Work", VAULT);
    assert!(state.is_file(), "the helper wrote its state: {}", state.display());
    ends_cleanly("zammad", wire, child);
}

// spec: EXT-031, EXT-069, EXT-079, EXT-197
#[test]
fn ext_069_the_caldav_helper_syncs_under_its_macos_profile() {
    use shale_addon_caldav::fake_host::{record, FakeHost};
    use shale_addon_caldav::fake_server::{ics, SERVER};
    const CAL: &str = "/calendars/ada/work/";
    let root = TestDir::new("helper-caldav-sync");
    let (mut wire, child) = start("caldav", &root);
    let mut host = FakeHost::with_calendar();
    host.dav().write(CAL, "a.ics", &ics("a", "Lunch", "20261113"));
    host.dav().write(CAL, "b.ics", &ics("b", "Dinner", "20261114"));
    let ours = Hello::new(vec![ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1)], &[feature::ITEM_VERSIONS, feature::ITEM_WRITE, feature::COLLECTION_DISCOVERY, feature::ACCOUNT_SCHEMA, feature::HTTP_READ]);
    host.request_over(&mut wire, 1, methods::HELLO, serde_json::to_value(&ours).unwrap()).unwrap();
    let sync = json!({"account": "Work", "collection": format!("{SERVER}{CAL}"), "record": record()});
    let done: SyncResult = serde_json::from_value(host.request_over(&mut wire, 2, methods::SYNC, sync).unwrap()).unwrap();
    assert_eq!(done.counts.as_ref().map(|c| (c.new, c.failed)), Some((2, 0)), "{done:?}");
    assert_eq!(host.changes.iter().map(|c| c.upserts.len()).sum::<usize>(), 2);
    ends_cleanly("caldav", wire, child);
}
