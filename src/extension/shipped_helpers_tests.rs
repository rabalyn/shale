//! The real helpers of the first-party add-ons (`shale-source-<id>`, the binaries of `crates/shale-addon-*`) started the way the app starts
//! them on macOS: through [`ProcessLauncher`], so through `sandbox-exec` with the Seatbelt profile of the helper policy (EXT-031, EXT-069, EXT-413,
//! EXT-079), with the capabilities of the manifest that is shipped beside each helper (EXT-106). Each one answers the host over the protocol
//! crate under that profile (its hello agrees with the shipped manifest, a ping, an unknown method, a cancel, a malformed line, a clean stop),
//! and the Zammad and CalDAV helpers run a sync against their crate's fake host (no server, no network: the host answers their
//! `http/request`). A profile that is missing what a helper needs shows here as a helper that dies or does not answer. (The whole conformance
//! kit of the SDK, EXT-252, runs in each add-on crate's own tests, EXT-254: the host never depends on the SDK, EXT-250.)
//!
//! Since #1046 macOS runs every add-on this way, as Linux does: each of the seven helpers is also started through the launchers of the app
//! (`app::system_launchers`, the launcher of its kind, the Matrix one behind the connection broker), and the TeX programs the LaTeX helper
//! starts stay inside its profile.
//!
//! The hello the host side sends is never written here: [`app_hello`] makes it from the feature list the app uses for that add-on (#1467), so a helper that needs
//! a feature Shale does not announce shows here as it would in the app.
//!
//! The helpers are found where the host finds a shipped helper in a development build (`shipped_dir`: `target/<profile>`); a workspace
//! build or test run builds them (`cargo build --locked` of the default members). On Linux the same helpers run in the sandbox in the env
//! suites (`addon_zammad::env_tests`, `addon_caldav::env_tests`, `extension::chat::env_tests`).

use super::launch::{work_dir, Launcher, ProcessLauncher};
use serde_json::{json, Value};
use shale_source_protocol::framing::{read_message, write_message, Id, Message, METHOD_NOT_FOUND};
use shale_source_protocol::transport::Endpoint;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{feature, methods, negotiate, Hello, Manifest, SyncResult};
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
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

/// The `ssp/hello` the app sends the helper of `id` (manifest `manifest`), made by the code that starts it and not written here (#1467): an add-on with an engine, a sink or an
/// importer is started by the host of that point, any other one by the window's host (`AddonsApp::start`), whose list is `app::host_features`. A feature that Shale does not announce is
/// one the helper does not get, so a test that reads its answers here finds a helper that needs more than Shale offers.
fn app_hello(id: &str, manifest: &Manifest) -> Hello {
    use std::sync::Arc;
    if !manifest.engines.is_empty() {
        super::engine::run::config(id).hello()
    } else if !manifest.sinks.is_empty() {
        super::sink::run::host_for(id, Arc::new(super::services::Dispatch::new()), Arc::new(super::net::NetService::new())).hello()
    } else if !manifest.importers.is_empty() {
        crate::importers::run::hello()
    } else {
        super::app::testkit::window_hello(id, manifest)
    }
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

/// The talk of the host with a helper over the protocol crate, with the raw pipe kept for a malformed line.
struct Talk {
    id: String,
    reader: BufReader<Box<dyn Read + Send>>,
    writer: Box<dyn Write + Send>,
    next: i64,
}

impl Talk {
    /// The answer to a request, the helper's notifications passed over.
    fn call(&mut self, method: &str, params: Value) -> Result<Value, shale_source_protocol::framing::RpcError> {
        let (id, who) = (self.next, self.id.clone());
        self.next += 1;
        write_message(&mut self.writer, &Message::request(id, method, params)).unwrap_or_else(|e| panic!("{who}: {method} could not be sent: {e}"));
        loop {
            match read_message(&mut self.reader) {
                Ok(Some(Message::Response(r))) if r.id == Id::Number(id) => return r.outcome,
                Ok(Some(Message::Response(r))) => panic!("{who}: an answer to {:?}, which was not asked, in place of {method}", r.id),
                Ok(Some(_)) => {}
                other => panic!("{who}: no answer to {method}, the helper died or wrote no message: {other:?}"),
            }
        }
    }

    fn still_answers(&mut self, after: &str) {
        if let Err(e) = self.call(methods::PING, Value::Null) {
            panic!("{}: after {after} the ping was refused: {e:?}", self.id);
        }
    }
}

// spec: EXT-031, EXT-069, EXT-079
#[test]
fn ext_069_every_shipped_helper_answers_under_its_macos_profile() {
    for id in addons() {
        let root = TestDir::new(&format!("helper-answers-{id}"));
        let (_, manifest) = shipped(&id);
        manifest.validate().unwrap_or_else(|e| panic!("{id}: the shipped manifest is refused: {e}"));
        let link = launcher(&id, &root).launch().unwrap_or_else(|e| panic!("{id}: the helper did not start: {e}"));
        let mut child = link.process.expect("a child process");
        let mut talk = Talk { id: id.clone(), reader: BufReader::new(link.reader), writer: link.writer, next: 1 };
        // the hello: the add-on of the shipped manifest, in its version and protocol range, and one the host can negotiate with
        // (the hello the app sends this add-on, made by the code that starts it: what Shale does not announce, the helper does not get, #1467)
        let ours = app_hello(&id, &manifest);
        let answer = talk.call(methods::HELLO, serde_json::to_value(&ours).unwrap()).unwrap_or_else(|e| panic!("{id}: the hello was refused: {e:?}"));
        let theirs: Hello = serde_json::from_value(answer).unwrap_or_else(|e| panic!("{id}: the answer to the hello is no hello: {e}"));
        theirs.validate().unwrap_or_else(|e| panic!("{id}: the hello is invalid: {e}"));
        let ext = theirs.extension.clone().unwrap_or_else(|| panic!("{id}: the hello does not say which add-on it is"));
        assert_eq!((ext.id.as_str(), ext.version.as_str()), (manifest.id.as_str(), manifest.version.as_str()), "{id}: the helper is the add-on of its shipped manifest");
        assert!(theirs.protocol.iter().all(|v| manifest.protocol.min <= *v && *v <= manifest.protocol.max), "{id}: the hello's versions {:?} are in the manifest's range", theirs.protocol);
        negotiate(&ours, &theirs).unwrap_or_else(|e| panic!("{id}: the host cannot negotiate with the hello: {e:?}"));
        for (declared, name) in [(!manifest.sinks.is_empty(), feature::SINKS), (!manifest.engines.is_empty(), feature::ENGINES), (!manifest.importers.is_empty(), feature::IMPORTERS)] {
            assert!(!declared || theirs.features.iter().any(|f| f == name), "{id}: the manifest declares what {name:?} is for and the hello lists it");
        }
        // the plain requests of every helper, and what it does with an unknown method and a line that is no message
        talk.still_answers("the hello");
        assert_eq!(talk.call("host-check/no-such-method", json!({"a": 1})).map_err(|e| e.code), Err(METHOD_NOT_FOUND), "{id}: an unknown method is refused");
        talk.still_answers("an unknown method");
        talk.call(methods::TASKS_CANCEL, json!({"key": "host-check:not-running"})).unwrap_or_else(|e| panic!("{id}: a cancel of a task that is not running was refused: {e:?}"));
        talk.writer.write_all(b"this is not json\n").and_then(|()| talk.writer.flush()).unwrap();
        talk.still_answers("a line that is no JSON");
        // a clean stop: its input closed, it ends on its own, with no signal (a sandbox denial that kills it shows here)
        drop(talk);
        let status = child.wait().unwrap();
        assert!(status.success(), "{id}: the helper ended with {status:?}");
    }
}

// spec: EXT-031, EXT-069, EXT-079, EXT-106, EXT-107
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
    let ours = app_hello("zammad", &shipped("zammad").1);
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
    // (the hello of the calendar's own calls, #1454)
    let ours = super::app::runs::call_config("caldav", &super::accounts::CALENDAR_NEEDS).hello();
    host.request_over(&mut wire, 1, methods::HELLO, serde_json::to_value(&ours).unwrap()).unwrap();
    let sync = json!({"account": "Work", "collection": format!("{SERVER}{CAL}"), "record": record()});
    let done: SyncResult = serde_json::from_value(host.request_over(&mut wire, 2, methods::SYNC, sync).unwrap()).unwrap();
    assert_eq!(done.counts.as_ref().map(|c| (c.new, c.failed)), Some((2, 0)), "{done:?}");
    assert_eq!(host.changes.iter().map(|c| c.upserts.len()).sum::<usize>(), 2);
    ends_cleanly("caldav", wire, child);
}

/// The helper of `id` started through the launchers of the app over the data folder `root`, the way the app starts it (EXT-086, EXT-107): an engine and
/// a sink with the folders of their run, an importer with its input, any other add-on with the plain launcher (the Matrix one behind the connection broker,
/// EXT-173). The launcher is given back too: a brokered one keeps the broker of the run until it is dropped.
fn start_through_the_app(id: &str, root: &Path) -> (Box<dyn Launcher>, super::launch::Link) {
    let (helper, manifest) = shipped(id);
    let launchers = super::app::system_launchers(root);
    let caps = manifest.capabilities.clone();
    let made = if !manifest.engines.is_empty() || !manifest.sinks.is_empty() {
        let (read, write) = (root.join("run-in"), root.join("run-out"));
        std::fs::create_dir_all(&read).unwrap();
        std::fs::create_dir_all(&write).unwrap();
        launchers.sink_launcher(id, helper, caps, vec![read], vec![write])
    } else if !manifest.importers.is_empty() {
        let input = root.join("import-in");
        let output = root.join("import-out");
        std::fs::create_dir_all(&input).unwrap();
        std::fs::create_dir_all(&output).unwrap();
        launchers.importer(id, helper, caps, &input, &output)
    } else {
        launchers.launcher(id, helper, caps)
    };
    let mut launcher = made.unwrap_or_else(|e| panic!("{id}: no launcher: {e}"));
    let link = launcher.launch().unwrap_or_else(|e| panic!("{id}: the helper did not start: {e}"));
    (launcher, link)
}

extern "C" {
    /// libsystem_sandbox (part of libSystem): what the sandbox of a process allows, without logging a denial.
    fn sandbox_check(pid: libc::pid_t, operation: *const std::ffi::c_char, filter_type: std::ffi::c_int, ...) -> std::ffi::c_int;
}

/// Whether the process `pid` runs in a Seatbelt sandbox: `sandbox_check` of libsystem_sandbox (part of libSystem) with no operation answers 1 for a
/// process with a sandbox applied and 0 for one without.
fn sandboxed(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else { return false };
    // SAFETY: `sandbox_check` only looks up the process; a null operation and the filter type 0 (none) take no further argument
    unsafe { sandbox_check(pid, std::ptr::null(), 0) == 1 }
}

/// The hello of the helper on `wire`, after the host's own (EXT-002); notifications that come first are passed over.
fn hello(id: &str, wire: &mut Wire) -> Hello {
    let ours = app_hello(id, &shipped(id).1);
    wire.send(&Message::request(1, methods::HELLO, &ours)).unwrap();
    loop {
        match wire.recv() {
            Ok(Some(Message::Response(r))) => return serde_json::from_value(r.outcome.unwrap_or_else(|e| panic!("{id}: the hello was refused: {e:?}"))).unwrap(),
            Ok(Some(_)) => {}
            other => panic!("{id}: no answer to the hello: {other:?}"),
        }
    }
}

// spec: EXT-107, EXT-031, EXT-069, EXT-079, EXT-178, EXT-197, EXT-224, EXT-279
#[test]
fn ext_107_every_add_on_runs_out_of_process_on_macos_in_its_sandbox_through_the_launchers_of_the_app() {
    let ids = addons();
    // (the seven of the workspace; their names are the add-ons' own and stay out of the core's code, EXT-143)
    assert!(ids.len() >= 7, "every add-on of the workspace has its helper: {ids:?}");
    for id in ids {
        // (a short path: the Matrix helper's forwarder socket is in its data folder)
        let root = TestDir::for_sockets(&format!("app-{id}"));
        let (launcher, link) = start_through_the_app(&id, &root);
        let mut child = link.process.unwrap_or_else(|| panic!("{id}: the add-on runs as a program of its own, not on a thread of Shale"));
        let mut wire: Wire = Endpoint::new(link.reader, link.writer);
        let theirs = hello(&id, &mut wire);
        assert_eq!(theirs.extension.map(|e| e.id), Some(id.clone()), "{id}: the helper of the add-on answered");
        assert!(sandboxed(child.id()), "{id}: the helper runs in its Seatbelt sandbox");
        drop(wire);
        let status = child.wait().unwrap();
        assert!(status.success(), "{id}: the helper ended with {status:?}");
        drop(launcher);
    }
}

// spec: EXT-269, EXT-271, EXT-279, EXT-107
#[test]
fn ext_269_the_tex_programs_of_the_latex_helper_stay_in_its_macos_profile() {
    use super::engine::call::{LatexSource, MakeLauncher, Run};
    use super::engine::catalog::Engine;
    use super::engine::run::EngineError;
    use std::os::unix::fs::PermissionsExt;
    let dir = TestDir::new("helper-latex-tex");
    let outside = dir.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("secret.txt"), "the secret").unwrap();
    let (leak, secret) = (outside.join("leak.txt"), outside.join("secret.txt"));
    // the stand-in LuaLaTeX, started by the real helper: it tries to write and read outside the folders of the run, then writes its log in the scratch folder
    // (the folder it runs in) and stops with an error, so that the log comes back to the host (EXT-268)
    let bin = dir.join("tex-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let script = format!(
        "#!/bin/sh\necho leaked > '{}' 2>/dev/null\nif cat '{}' >/dev/null 2>&1; then got=read; else got=refused; fi\nprintf 'the stand-in LuaTeX ran; the secret was %s\\n! Emergency stop.\\nl.1 x\\n' \"$got\" > main.log\nexit 1\n",
        leak.display(),
        secret.display()
    );
    let lualatex = bin.join("lualatex");
    std::fs::write(&lualatex, script).unwrap();
    std::fs::set_permissions(&lualatex, std::fs::Permissions::from_mode(0o755)).unwrap();
    // the engine of the shipped manifest, started as the export starts it: a ticket of `LatexSource` with the launchers of the app (EXT-275)
    let (helper, manifest) = shipped("latex");
    let decl = manifest.engines.first().cloned().expect("the LaTeX add-on declares its engine");
    let engine = Engine { addon: manifest.id.clone(), addon_name: manifest.name.clone().unwrap_or_default(), decl, helper, capabilities: manifest.capabilities.clone(), on: true };
    let root = dir.join("data");
    let launch_root = root.clone();
    let make: MakeLauncher = std::sync::Arc::new(move |id, helper, caps, read, write| super::app::system_launchers(&launch_root).sink_launcher(id, helper, caps, read, write));
    let latex = shale_source_protocol::LatexOptions { max_runs: Some(1), ..shale_source_protocol::LatexOptions::new(&bin.display().to_string()) };
    let mut ticket = LatexSource::new(engine, root, make).ticket(latex).unwrap();
    ticket.folder().put_text("main.tex", b"\\documentclass{article}\\begin{document}x\\end{document}").unwrap();
    let cancel = crate::busy::Cancel::default();
    let got = ticket.compile(Run { cancel: &cancel, progress: &|_| {}, options: Default::default() });
    match got {
        Err(EngineError::Failed { log: Some(log), .. }) => assert!(log.contains("the stand-in LuaTeX ran; the secret was refused"), "the program ran, wrote its folder and could not read outside: {log}"),
        other => panic!("the stand-in's failed compile with its log, not {other:?}"),
    }
    assert!(!leak.exists(), "the TeX program wrote nothing outside the folders of its run");
}

/// Asks the Matrix helper, started through the launchers of the app (behind the connection broker, under its Seatbelt profile), for the versions of `server`
/// (its action `versions`, which `shale matrix-versions` uses). The add-on's `accounts.json` names one account whose servers are `server` and `hosts`, so the
/// broker's grant holds them from the start (EXT-173); the host side answers the helper's `net/allow` with yes and any other request with "not offered".
/// The answer of the action: the versions, or the error with the helper's words.
fn matrix_versions(root: &Path, server: &str, hosts: &[String]) -> Result<Value, String> {
    use shale_source_protocol::framing::{Id, RpcError};
    let dir = work_dir(root, "matrix");
    std::fs::create_dir_all(&dir).unwrap();
    let list = json!({"accounts": [{"id": "probe", "homeserver": format!("https://{server}"), "hosts": hosts}]});
    std::fs::write(dir.join("accounts.json"), list.to_string()).unwrap();
    let (launcher, link) = start_through_the_app("matrix", root);
    let mut child = link.process.expect("the Matrix helper is a program of its own");
    let mut wire: Wire = Endpoint::new(link.reader, link.writer);
    let ours = app_hello("matrix", &shipped("matrix").1);
    wire.send(&Message::request(1, methods::HELLO, &ours)).unwrap();
    let invoke = shale_source_protocol::InvokeParams { account: "probe".into(), action: "versions".into(), items: vec![], params: json!({"server": server}), record: None };
    let mut answer = None;
    while answer.is_none() {
        match wire.recv() {
            Ok(Some(Message::Response(r))) if r.id == Id::Number(1) => {
                r.outcome.unwrap_or_else(|e| panic!("the hello was refused: {e:?}"));
                wire.send(&Message::request(2, methods::INVOKE, &invoke)).unwrap();
            }
            Ok(Some(Message::Response(r))) if r.id == Id::Number(2) => answer = Some(r.outcome.map_err(|e| e.message)),
            Ok(Some(Message::Request(r))) if r.method == shale_source_protocol::NET_ALLOW => wire.send(&Message::ok(r.id, json!({}))).unwrap(),
            Ok(Some(Message::Request(r))) => wire.send(&Message::err(r.id, RpcError::new(-32601, format!("the probe does not offer {}", r.method)))).unwrap(),
            Ok(Some(_)) => {}
            other => panic!("the helper ended before it answered: {other:?}"),
        }
    }
    drop(wire);
    let _ = child.wait();
    drop(launcher);
    answer.unwrap_or_else(|| Err("no answer".into()))
}

// spec: EXT-178, EXT-079, EXT-173
#[test]
#[ignore = "needs the internet: a real TLS connection of the Matrix helper to matrix.org, run by hand (#1046)"]
fn ext_178_the_matrix_helper_checks_the_tls_of_a_public_homeserver_under_its_macos_profile() {
    let root = TestDir::for_sockets("matrix-tls");
    let answer = matrix_versions(&root, "matrix.org", &["matrix-client.matrix.org".to_string()]);
    let versions = answer.unwrap_or_else(|e| panic!("the helper reached matrix.org over TLS under its profile: {e}"));
    assert!(versions["versions"].as_array().is_some_and(|v| !v.is_empty()), "{versions}");
}

/// Whether the sandbox of the process `pid` lets it look up the Mach service `name`: `sandbox_check` with the operation `mach-lookup` and the filter type
/// `SANDBOX_FILTER_GLOBAL_NAME` (2) answers 0 for an allowed lookup and 1 for a denied one, and logs nothing.
fn may_look_up(pid: u32, name: &str) -> bool {
    let (Ok(pid), Ok(name)) = (libc::pid_t::try_from(pid), std::ffi::CString::new(name)) else { return false };
    // SAFETY: both strings are NUL-terminated and outlive the call; the filter type 2 takes the one string argument that follows
    unsafe { sandbox_check(pid, c"mach-lookup".as_ptr(), 2, name.as_ptr()) == 0 }
}

// spec: EXT-079, EXT-178
#[test]
fn ext_079_only_the_matrix_helper_may_ask_the_trust_service_under_its_macos_profile() {
    use crate::sandbox::sbpl::{HELPER_MACH_SERVICES, HELPER_TLS_MACH_SERVICES};
    for id in ["matrix", "zammad"] {
        let root = TestDir::for_sockets(&format!("trust-{id}"));
        let (launcher, link) = start_through_the_app(id, &root);
        let mut child = link.process.expect("a program of its own");
        let mut wire: Wire = Endpoint::new(link.reader, link.writer);
        hello(id, &mut wire);
        let pid = child.id();
        for (name, _) in HELPER_MACH_SERVICES {
            assert!(may_look_up(pid, name), "{id}: {name} is on the list of every helper");
        }
        for (name, _) in HELPER_TLS_MACH_SERVICES {
            assert_eq!(may_look_up(pid, name), id == "matrix", "{id}: {name} is for the helper that checks TLS itself, and for no other");
        }
        for never in ["com.apple.SecurityServer", "com.apple.trustd", "com.apple.cfprefsd.daemon", "com.apple.windowserver.active"] {
            assert!(!may_look_up(pid, never), "{id}: {never} stays denied");
        }
        drop(wire);
        let _ = child.wait();
        drop(launcher);
    }
}

// spec: EXT-178, EXT-173, EXT-079
#[test]
fn ext_178_the_matrix_helper_refuses_a_certificate_nobody_trusts_under_its_macos_profile() {
    use std::net::{TcpListener, TcpStream};
    // a TLS server on this computer whose certificate is self-signed (offline): the helper connects through the broker, checks the certificate with the system's
    // verifier under its profile and refuses it, which the server hears as a fatal alert of the handshake
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (tcp, _) = listener.accept().unwrap();
        let conn = rustls::ServerConnection::new(untrusted_server()).unwrap();
        let mut tls = rustls::StreamOwned::new(conn, tcp);
        let mut byte = [0u8; 1];
        match tls.read(&mut byte) {
            Ok(n) => format!("the client read {n} bytes"),
            Err(e) => e.to_string(),
        }
    });
    let root = TestDir::for_sockets("matrix-tls-refused");
    let answer = matrix_versions(&root, &format!("localhost:{port}"), &[]);
    assert!(answer.is_err(), "a certificate nobody trusts is refused: {answer:?}");
    // (a helper that never connected: this connection ends the server's wait, and what it hears is no alert)
    let _ = TcpStream::connect(("127.0.0.1", port));
    let heard = server.join().unwrap();
    assert!(heard.contains("received fatal alert"), "the helper reached the server through the broker and refused its certificate in the handshake (helper: {answer:?}, server: {heard})");
}

/// The configuration of a TLS server for `localhost` whose certificate is self-signed and otherwise one the system accepts (valid for a few days, for the server
/// side, with the name): the only thing wrong with it is that no one trusts its issuer.
fn untrusted_server() -> std::sync::Arc<rustls::ServerConfig> {
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
    let today = i64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()).unwrap() / 86_400;
    let day = |days: i64| {
        let (y, m, d) = crate::time::civil_from_days(days);
        rcgen::date_time_ymd(y, u8::try_from(m).unwrap(), u8::try_from(d).unwrap())
    };
    let mut params = rcgen::CertificateParams::new(vec!["localhost".to_string()]).unwrap();
    params.not_before = day(today - 1);
    params.not_after = day(today + 7);
    params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ServerAuth];
    let key = rcgen::KeyPair::generate().unwrap();
    let cert = params.self_signed(&key).unwrap();
    let provider = std::sync::Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let der = CertificateDer::from(cert.der().to_vec());
    let config = rustls::ServerConfig::builder_with_provider(provider).with_safe_default_protocol_versions().unwrap().with_no_client_auth();
    std::sync::Arc::new(config.with_single_cert(vec![der], PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()))).unwrap())
}
