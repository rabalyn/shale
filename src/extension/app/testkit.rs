//! What the tests of the add-on state and of Settings → Add-ons share: an in-process source that stands in for a helper, launchers
//! that write down what they were asked for, and the installer over a folder of shipped helpers and a data folder with a
//! downloaded add-on (EXT-086).

#![cfg(test)]

use super::{AddonsApp, Env, Launchers};
use crate::extension::launch::{InProcessLauncher, Launcher, Link};
use crate::extension::package::installer::{installer, Installer, Kind};
use crate::extension::package::target::{Arch, Target};
use crate::extension::supervise::Timing;
use crate::update::kind::Os;
use serde_json::{json, Value};
use shale_source_protocol::framing::{Id, Message};
use shale_source_protocol::transport::PipeEndpoint;
use shale_source_protocol::{methods, Capabilities, ExtensionInfo, Hello, ProtocolVersion};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use test_dir::TestDir;

pub(crate) const VERSION: &str = "0.9.0";

pub(crate) fn linux() -> Target {
    Target { os: Os::Linux, arch: Arch::X86_64 }
}

pub(crate) fn quick() -> Timing {
    Timing {
        heartbeat: Duration::from_millis(40),
        // an answer to a ping is not late for any load of the machine; the test of a hung extension makes its own timing (DEV-130)
        heartbeat_timeout: Duration::from_secs(60),
        handshake_timeout: Duration::from_secs(30),
        backoff_base: Duration::from_millis(20),
        backoff_max: Duration::from_millis(200),
        crash_window: Duration::from_secs(600),
        max_restarts: 2,
        idle_timeout: Duration::from_secs(600),
        stop_grace: Duration::from_secs(5),
    }
}

pub(crate) fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + test_dir::HANG_GUARD;
    while !done() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub(crate) fn strings(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|s| (*s).to_string()).collect()
}

pub(crate) fn waker() -> crate::chat::Waker {
    Arc::new(|| {})
}

/// The `hello` of the fake add-on `id` that offers `features`.
pub(crate) fn hello_with(id: &str, features: &[String]) -> Hello {
    let features: Vec<&str> = features.iter().map(String::as_str).collect();
    let mut h = Hello::new(vec![ProtocolVersion::new(1, 0)], &features);
    h.extension = Some(ExtensionInfo { id: id.into(), version: "1".into(), manifest_hash: String::new() });
    h
}

/// What a fake add-on does besides answering the `hello` and the pings (EXT-091): it sends `on_invoke` when it is invoked, answers
/// `usage` with `usage`, and writes down every `invoke`, `sync`, `usage/clear` and `tasks/cancel` it gets (EXT-105).
#[derive(Default)]
pub(crate) struct Script {
    pub(crate) on_invoke: Mutex<Vec<Message>>,
    pub(crate) usage: Mutex<Value>,
    pub(crate) seen: Mutex<Vec<(String, Value)>>,
    /// What `invoke` answers for an action, one answer each time, in order; no answer left (or none for the action) is `"done"`.
    pub(crate) answers: Mutex<std::collections::HashMap<String, std::collections::VecDeque<Value>>>,
    /// The features the fake add-on offers in its `hello` (a test of the sign-in steps offers `credential-stored`).
    pub(crate) features: Mutex<Vec<String>>,
    /// What `invoke` refuses for an action, one refusal (its message) each time, in order, before any answer is given.
    pub(crate) refusals: Mutex<std::collections::HashMap<String, std::collections::VecDeque<String>>>,
    /// The methods whose request the add-on keeps without an answer (`sync`, `usage/prune`, `usage`, `invoke`) until the test sends it [`RELEASE`] (or `tasks/cancel`), as the SDK's
    /// add-on does while it waits for its server: every other request but a ping and `tasks/cancel` is answered `busy: a run is going on` meanwhile (EXT-412).
    pub(crate) held: Mutex<Vec<String>>,
    /// What the add-on did with `sync` and `usage/prune`, in order: `start:<method>:<account>` when the request came, `end:<method>:<account>` when it was answered,
    /// `busy:<method>` for a request that was refused because one was held. A held `invoke` or `usage` writes only its `end:`, when it is answered.
    pub(crate) events: Mutex<Vec<String>>,
    /// While it holds a receiver, the next `invoke` waits for a message on it before it answers: a call that is running (EXT-390).
    pub(crate) gate: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

/// A request of the test to the add-on (through [`AddonsApp::request`]): the request that is held is answered.
pub(crate) const RELEASE: &str = "test/release";

/// A request of the test to the add-on: the add-on ends, without an answer, as a crash does.
pub(crate) const CRASH: &str = "test/crash";

impl Script {
    /// From now on the add-on keeps the requests of `methods` until it is released (see [`Script::held`]); none: it answers at once again.
    pub(crate) fn hold(&self, methods: &[&str]) {
        *self.held.lock().unwrap() = methods.iter().map(|m| m.to_string()).collect();
    }

    /// What the add-on did with its runs, in order (see [`Script::events`]).
    pub(crate) fn events(&self) -> Vec<String> {
        self.events.lock().unwrap().clone()
    }

    pub(crate) fn seen(&self, method: &str) -> Vec<Value> {
        self.seen.lock().unwrap().iter().filter(|(m, _)| m == method).map(|(_, p)| p.clone()).collect()
    }

    /// The answers `invoke` gives for `action`, one each time (EXT-017, EXT-056, EXT-059).
    pub(crate) fn answer(&self, action: &str, answers: Vec<Value>) {
        self.answers.lock().unwrap().insert(action.to_string(), answers.into());
    }

    /// `invoke` of `action` is refused with each of `messages` in turn (EXT-104: the preview of a query that Zammad does not take).
    pub(crate) fn refuse(&self, action: &str, messages: &[&str]) {
        self.refusals.lock().unwrap().insert(action.to_string(), messages.iter().map(|m| m.to_string()).collect());
    }
}

/// The fake add-on asks the host for the service that `send` names (`{"method", "params"}`, the way an add-on asks for `http/request`) and gives what the host said
/// as `{"ok": ...}` or `{"error": ...}`; none when the host's side is gone.
fn ask_host(end: &mut PipeEndpoint, send: &Value) -> Option<Value> {
    let method = send["method"].as_str().unwrap_or("").to_string();
    let _ = end.send(&Message::request(900, &method, send["params"].clone()));
    loop {
        match end.recv() {
            Ok(Some(Message::Response(x))) if x.id == Id::Number(900) => {
                return Some(match x.outcome {
                    Ok(v) => json!({"ok": v}),
                    Err(e) => json!({"error": {"code": e.code, "message": e.message}}),
                });
            }
            Ok(Some(Message::Request(p))) if p.method == methods::PING => {
                let _ = end.send(&Message::ok(p.id, json!({})));
            }
            Ok(None) | Err(_) => return None,
            _ => {}
        }
    }
}

/// A source that answers the `hello` and the pings, and that dies at once while `broken` is set.
pub(crate) fn source(id: String, broken: Arc<AtomicBool>, script: Arc<Script>, mut end: PipeEndpoint) {
    if broken.load(SeqCst) {
        return;
    }
    // the request of a held method that is not answered yet: its id, its method and its account
    let mut flying: Option<(shale_source_protocol::framing::Id, String, String)> = None;
    loop {
        let r = match end.recv() {
            Ok(Some(Message::Request(r))) => r,
            Ok(None) | Err(_) => return,
            _ => continue,
        };
        let reply = match r.method.as_str() {
            methods::HELLO => Message::ok(r.id, hello_with(&id, &script.features.lock().unwrap())),
            methods::PING => Message::ok(r.id, json!({})),
            RELEASE => {
                if let Some((held_id, method, account)) = flying.take() {
                    script.events.lock().unwrap().push(format!("end:{method}:{account}"));
                    if end.send(&Message::ok(held_id, json!({}))).is_err() {
                        return;
                    }
                }
                Message::ok(r.id, json!({}))
            }
            CRASH => return,
            other if flying.is_some() && other != methods::TASKS_CANCEL => {
                script.events.lock().unwrap().push(format!("busy:{other}"));
                Message::err(r.id, shale_source_protocol::framing::RpcError::new(shale_source_protocol::framing::INTERNAL_ERROR, "busy: a run is going on"))
            }
            // an action, or the question for its caches, that the add-on keeps without an answer, as it does while it waits for its server, until the test sends it [`RELEASE`]: no event is written for it
            // except its end, and a pending `invoke` is not blocking, so the pings are answered (EXT-411, EXT-412)
            methods::INVOKE | methods::USAGE if script.held.lock().unwrap().contains(&r.method) => {
                script.seen.lock().unwrap().push((r.method.clone(), r.params.clone()));
                let account = r.params.get("account").and_then(Value::as_str).unwrap_or_default().to_string();
                flying = Some((r.id, r.method.clone(), account));
                continue;
            }
            methods::INVOKE => {
                script.seen.lock().unwrap().push((r.method.clone(), r.params.clone()));
                for m in script.on_invoke.lock().unwrap().iter() {
                    let _ = end.send(m);
                }
                let gate = script.gate.lock().unwrap().take();
                if let Some(gate) = gate {
                    let _ = gate.recv();
                }
                // (`send` in the params of the action: the call asks the host for a service, EXT-390)
                if let Some(send) = r.params.get("params").and_then(|p| p.get("send")).cloned() {
                    match ask_host(&mut end, &send) {
                        Some(said) => {
                            let _ = end.send(&Message::ok(r.id, said));
                            continue;
                        }
                        None => return,
                    }
                }
                let action = r.params.get("action").and_then(Value::as_str).unwrap_or_default().to_string();
                let refusal = script.refusals.lock().unwrap().get_mut(&action).and_then(|a| a.pop_front());
                let answer = script.answers.lock().unwrap().get_mut(&action).and_then(|a| a.pop_front());
                match refusal {
                    Some(why) => Message::err(r.id, shale_source_protocol::framing::RpcError::new(shale_source_protocol::framing::INTERNAL_ERROR, why)),
                    None => Message::ok(r.id, answer.unwrap_or_else(|| json!("done"))),
                }
            }
            // (`link/card`: the queued answer, else a card whose title is the address asked for)
            shale_source_protocol::LINK_CARD => {
                script.seen.lock().unwrap().push((r.method.clone(), r.params.clone()));
                let answer = script.answers.lock().unwrap().get_mut(shale_source_protocol::LINK_CARD).and_then(|a| a.pop_front());
                Message::ok(r.id, answer.unwrap_or_else(|| json!({"card": {"title": format!("Card of {}", r.params["url"].as_str().unwrap_or("")), "kind": "Device"}})))
            }
            // (`link/search`: the queued answer, else one hit whose title names the text asked for)
            shale_source_protocol::LINK_SEARCH => {
                script.seen.lock().unwrap().push((r.method.clone(), r.params.clone()));
                let answer = script.answers.lock().unwrap().get_mut(shale_source_protocol::LINK_SEARCH).and_then(|a| a.pop_front());
                Message::ok(r.id, answer.unwrap_or_else(|| json!({"hits": [{"title": format!("Hit for {}", r.params["query"].as_str().unwrap_or("")), "kind": "Device", "url": "https://box.example.org/dcim/devices/1/"}]})))
            }
            // (`link/picture`: the queued answer, `{"refuse": code}` is an error with that code; none is a small picture of the address)
            shale_source_protocol::LINK_PICTURE => {
                script.seen.lock().unwrap().push((r.method.clone(), r.params.clone()));
                let answer = script.answers.lock().unwrap().get_mut(shale_source_protocol::LINK_PICTURE).and_then(|a| a.pop_front());
                match answer.as_ref().and_then(|v| v.get("refuse").and_then(Value::as_i64)) {
                    Some(code) => Message::err(r.id, shale_source_protocol::framing::RpcError::new(code, "no picture")),
                    None => Message::ok(r.id, answer.unwrap_or_else(|| crate::extension::link_demo::picture("fixture", r.params["url"].as_str().unwrap_or("")))),
                }
            }
            // (`link/file`: the queued answer, `{"refuse": code}` is an error with that code; none is an error)
            shale_source_protocol::LINK_FILE => {
                script.seen.lock().unwrap().push((r.method.clone(), r.params.clone()));
                let answer = script.answers.lock().unwrap().get_mut(shale_source_protocol::LINK_FILE).and_then(|a| a.pop_front());
                let code = answer.as_ref().map_or(Some(shale_source_protocol::framing::INTERNAL_ERROR), |v| v.get("refuse").and_then(Value::as_i64));
                match code {
                    Some(code) => Message::err(r.id, shale_source_protocol::framing::RpcError::new(code, "no file")),
                    None => Message::ok(r.id, answer.unwrap_or_default()),
                }
            }
            methods::USAGE => Message::ok(r.id, script.usage.lock().unwrap().clone()),
            methods::USAGE_CLEAR | methods::TASKS_CANCEL | methods::SYNC | methods::USAGE_PRUNE => {
                script.seen.lock().unwrap().push((r.method.clone(), r.params.clone()));
                let account = r.params.get("account").and_then(Value::as_str).unwrap_or_default().to_string();
                let run = r.method == methods::SYNC || r.method == methods::USAGE_PRUNE;
                if r.method == methods::TASKS_CANCEL {
                    // (the SDK ends the run that was cancelled)
                    if let Some((held_id, method, held_account)) = flying.take() {
                        script.events.lock().unwrap().push(format!("end:{method}:{held_account}"));
                        if end.send(&Message::ok(held_id, json!({}))).is_err() {
                            return;
                        }
                    }
                }
                if run {
                    script.events.lock().unwrap().push(format!("start:{}:{account}", r.method));
                    if script.held.lock().unwrap().contains(&r.method) {
                        flying = Some((r.id, r.method.clone(), account));
                        continue;
                    }
                    script.events.lock().unwrap().push(format!("end:{}:{account}", r.method));
                }
                Message::ok(r.id, json!({}))
            }
            _ => Message::err(r.id, shale_source_protocol::framing::RpcError::new(shale_source_protocol::framing::METHOD_NOT_FOUND, "no such method")),
        };
        if end.send(&reply).is_err() {
            return;
        }
    }
}

pub(crate) struct Refusing;

impl Launcher for Refusing {
    fn launch(&mut self) -> io::Result<Link> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "the add-on is not started: this system cannot confine it (a test system)"))
    }
}

pub(crate) type Made = Arc<Mutex<Vec<(String, PathBuf, Capabilities)>>>;

/// Launchers that write down what they were asked for and run an in-process source.
pub(crate) struct TestLaunchers {
    made: Made,
    broken: Arc<AtomicBool>,
    script: Arc<Script>,
    refuse: bool,
}

impl Launchers for TestLaunchers {
    fn launcher(&self, id: &str, helper: PathBuf, caps: Capabilities) -> io::Result<Box<dyn Launcher>> {
        self.made.lock().unwrap().push((id.to_string(), helper, caps));
        if self.refuse {
            return Ok(Box::new(Refusing));
        }
        let (id, broken, script) = (id.to_string(), Arc::clone(&self.broken), Arc::clone(&self.script));
        Ok(Box::new(InProcessLauncher::new(move |end| source(id.clone(), Arc::clone(&broken), Arc::clone(&script), end))))
    }
}

pub(crate) struct Fixture {
    pub(crate) app: AddonsApp,
    pub(crate) made: Made,
    pub(crate) broken: Arc<AtomicBool>,
    pub(crate) script: Arc<Script>,
    pub(crate) data: PathBuf,
    pub(crate) dir: TestDir,
}

/// The data folder of a downloaded add-on `addon` 1.2.0 that may use the network (the tests use `paper`; a test that wires an add-on
/// takes one of its own, because what a wired add-on registers is kept by its id for the whole run, and the tests of a process run
/// side by side), and the folder of the helpers that ship: `zammad`.
pub(crate) fn folders_of(dir: &TestDir, addon: &str) -> (PathBuf, PathBuf) {
    let (data, shipped) = (dir.join("data"), dir.join("shipped"));
    std::fs::create_dir_all(&shipped).unwrap();
    std::fs::write(shipped.join(linux().helper_name("zammad")), b"#!/bin/sh\n").unwrap();
    let program = data.join("shale").join("addon-programs").join(addon).join("1.2.0");
    std::fs::create_dir_all(&program).unwrap();
    std::fs::write(program.join(linux().helper_name(addon)), b"#!/bin/sh\n").unwrap();
    std::fs::write(program.join("manifest.toml"), format!("id = \"{addon}\"\nversion = \"1.2.0\"\ntargets = [\"x86_64-unknown-linux-gnu\"]\n[protocol]\nmin = \"1.0\"\nmax = \"1.0\"\n[capabilities]\nnetwork = true\noauth = true\n"))
        .unwrap();
    std::fs::write(data.join("shale").join("addons-state.json"), format!("{{\"index_version\": 3, \"installed\": {{\"{addon}\": \"1.2.0\"}}}}")).unwrap();
    (data, shipped)
}

/// A `credential` and an `account_schema` for the manifest of `paper` in [`with_settings`] (EXT-094, EXT-104): a token the host
/// keeps, a list of records and a text.
pub(crate) const PAPER_ACCOUNTS: &str = "
[credential]
field = \"token\"
scheme = \"token\"
[account_schema]
[[account_schema.fields]]
id = \"queries\"
label = \"Queries\"
kind = \"list\"
max_records = 5
[[account_schema.fields.fields]]
id = \"name\"
label = \"Query name\"
kind = \"text\"
required = true
[[account_schema.fields.fields]]
id = \"paused\"
label = \"Paused\"
kind = \"checkbox\"
[[account_schema.fields]]
id = \"note\"
label = \"Note\"
kind = \"text\"
";

/// The note layouts of an add-on with two families, the main one and `contact`, which is an address book of kind `zammad` (EXT-111, EXT-114): the
/// tail of a manifest for the tests of the book and of the matching (EXT-115).
pub(crate) const CONTACT_FAMILIES: &str = "
[note_layout]
owned_keys = [\"type\", \"number\", \"title\", \"tags\"]
owned_prefixes = [\"zammad-\"]
identity_keys = [\"zammad-account\", \"zammad-id\"]
hash_key = \"zammad-hash\"
list_keys = [\"zammad-updated-at\"]
person_heading = \"## My notes\"
[[note_layouts]]
family = \"contact\"
folder = \"Zammad-Kontakte\"
owned_keys = [\"type\", \"name\", \"emails\"]
owned_prefixes = [\"zammad-\"]
identity_keys = [\"zammad-account\", \"zammad-user-id\"]
leading_union_keys = [\"emails\"]
list_keys = [\"zammad-updated-at\"]
person_heading = \"## My notes\"
[note_layouts.address_book]
kind = \"zammad\"
name = \"Zammad contacts\"
";

/// The `settings_schema` of the manifest of `paper` in [`with_settings`]: one field of each kind (EXT-089).
pub(crate) const PAPER_SETTINGS: &str = "
[settings_schema]
type = \"object\"
description = \"Settings of the paper add-on.\"
order = [\"enabled\", \"sync_minutes\", \"folder\", \"mode\"]
[settings_schema.properties.enabled]
type = \"boolean\"
title = \"Fetch documents\"
description = \"Whether paper fetches documents.\"
default = true
[settings_schema.properties.sync_minutes]
type = \"integer\"
minimum = 1
maximum = 60
default = 15
description = \"Minutes between two fetches.\"
[settings_schema.properties.folder]
type = \"string\"
default = \"INBOX\"
description = \"The folder that paper reads.\"
[settings_schema.properties.mode]
type = \"string\"
enum = [\"fast\", \"full\"]
default = \"fast\"
description = \"How much paper fetches.\"
";

/// A `settings_schema` with a property of a type that a settings field cannot hold: it is refused (EXT-089).
pub(crate) const PAPER_SETTINGS_REFUSED: &str = "
[settings_schema]
type = \"object\"
[settings_schema.properties.ratio]
type = \"number\"
default = 0.5
description = \"A fraction.\"
";

/// The list of homes of [`paper_rows`] and [`paper_sink`] (EXT-152): the keys of its property, then its items, a folder of the vault and a switch.
const HOME_LIST: &str = "
type = \"array\"
title = \"Homes\"
description = \"The folders paper reads.\"
maxItems = 3
x-unique = \"home\"
default = [{ home = \"Team\", on = true }]
";

const HOME_ITEMS: &str = "
type = \"object\"
[PATH.items.properties.home]
type = \"string\"
format = \"vault-folder\"
default = \"\"
title = \"Home folder\"
description = \"A folder of the vault.\"
[PATH.items.properties.on]
type = \"boolean\"
default = true
title = \"Counts\"
description = \"Whether the folder counts.\"
";

/// The list of homes as the properties of the schema table `table`.
fn home_list(table: &str) -> String {
    let path = format!("{table}.properties.homes");
    format!("[{path}]{HOME_LIST}[{path}.items]{}", HOME_ITEMS.replace("PATH", &path))
}

/// The `settings_schema` of `paper` with a list of rows of two fields (EXT-152): the add-on's settings.
pub(crate) fn paper_rows() -> String {
    format!("\n[settings_schema]\ntype = \"object\"\ndescription = \"Settings of the paper add-on.\"\n{}", home_list("settings_schema"))
}

/// A sink `push` of `paper` whose settings are the same list of homes, with `home_keys` (EXT-152).
pub(crate) fn paper_sink() -> String {
    format!("\n[[sinks]]\nid = \"push\"\nname = \"Test sink\"\npush_label = \"Push to the test sink\"\nhome_keys = \"homes[].home\"\n[sinks.settings_schema]\ntype = \"object\"\n{}", home_list("sinks.settings_schema"))
}

pub(crate) fn fixture(tag: &str, kind: Kind, timing: Timing, refuse: bool) -> Fixture {
    fixture_with(tag, kind, timing, refuse, "")
}

/// The fixture whose downloaded add-on is called `addon` (not `paper`) and whose manifest has `head` (top-level keys such as
/// `families`) right after its `id` and `tail` (TOML tables, or keys of the last table, `[capabilities]`) added at its end: what
/// the drawing of an add-on's views, panel, forms and sign-in steps is tested with (EXT-017, EXT-090).
pub(crate) fn with_manifest(tag: &str, addon: &str, head: &str, tail: &str) -> Fixture {
    let f = fixture_for(tag, addon, Kind::InApp, quick(), false, "");
    let manifest = f.data.join("shale").join("addon-programs").join(addon).join("1.2.0").join("manifest.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    let id_line = format!("id = \"{addon}\"\n");
    std::fs::write(&manifest, format!("{}{tail}", text.replacen(&id_line, &format!("{id_line}{head}\n"), 1))).unwrap();
    // the manifest was changed on disk after the app read it (EXT-155)
    f.app.installer_changed();
    f.script.features.lock().unwrap().push(shale_source_protocol::feature::CREDENTIAL_STORED.to_string());
    f
}

/// The manifests of the first-party add-ons whose pages hold settings that once were tabs of their own.
const FIRST_PARTY: [(&str, &str); 3] =
    [("matrix", include_str!("../../../crates/shale-addon-matrix/manifest.toml")), ("latex", include_str!("../../../crates/shale-addon-latex/manifest.toml")), ("caldav", include_str!("../../../crates/shale-addon-caldav/manifest.toml"))];

/// The fixture with the Matrix, LaTeX and CalDAV add-ons shipped beside the app, with their real manifests, so that their pages are listed.
pub(crate) fn first_party(tag: &str) -> Fixture {
    let f = plain(tag);
    let shipped = f.dir.join("shipped");
    for (id, manifest) in FIRST_PARTY {
        std::fs::write(shipped.join(linux().helper_name(id)), b"#!/bin/sh\n").unwrap();
        std::fs::write(shipped.join(crate::extension::package::installer::shipped_manifest_name(id)), manifest).unwrap();
    }
    f.app.installer_changed();
    f
}

/// Gives `app` the [`first_party`] add-ons with `enabled` of them switched on. The folder they ship in lives as long as what is returned.
pub(crate) fn install_first_party(app: &mut crate::app::ShaleApp, tag: &str, enabled: &[&str]) -> TestDir {
    let f = first_party(tag);
    app.addons_app = f.app;
    app.cfg.enabled_addons.extend(strings(enabled));
    f.dir
}

/// The fixture whose downloaded add-on `paper` has `manifest_tail` (TOML tables) added to its manifest.
pub(crate) fn with_settings(tag: &str, manifest_tail: &str) -> Fixture {
    fixture_with(tag, Kind::InApp, quick(), false, manifest_tail)
}

fn fixture_with(tag: &str, kind: Kind, timing: Timing, refuse: bool, manifest_tail: &str) -> Fixture {
    fixture_for(tag, "paper", kind, timing, refuse, manifest_tail)
}

/// (`manifest_tail` is added to the manifest before the app reads it: the app loads the settings sections of the manifests when it is made.)
fn fixture_for(tag: &str, addon: &str, kind: Kind, timing: Timing, refuse: bool, manifest_tail: &str) -> Fixture {
    fixture_wrapped(tag, addon, (kind, timing, refuse), manifest_tail, |i| i)
}

/// [`fixture_for`] whose installer is `wrap` of the real one: a test that counts what the app asks of the installer (EXT-155).
pub(crate) fn counted(tag: &str, manifest_tail: &str, wrap: impl FnOnce(Box<dyn Installer>) -> Box<dyn Installer>) -> Fixture {
    fixture_wrapped(tag, "paper", (Kind::InApp, quick(), false), manifest_tail, wrap)
}

fn fixture_wrapped(tag: &str, addon: &str, (kind, timing, refuse): (Kind, Timing, bool), manifest_tail: &str, wrap: impl FnOnce(Box<dyn Installer>) -> Box<dyn Installer>) -> Fixture {
    let dir = TestDir::new(&format!("addons-app-{tag}"));
    let (data, shipped) = folders_of(&dir, addon);
    if !manifest_tail.is_empty() {
        let manifest = data.join("shale").join("addon-programs").join(addon).join("1.2.0").join("manifest.toml");
        let text = std::fs::read_to_string(&manifest).unwrap();
        std::fs::write(&manifest, format!("{text}{manifest_tail}")).unwrap();
    }
    let made: Made = Arc::default();
    let broken = Arc::new(AtomicBool::new(false));
    let script = Arc::new(Script { usage: Mutex::new(json!([])), ..Script::default() });
    let launchers = TestLaunchers { made: Arc::clone(&made), broken: Arc::clone(&broken), script: Arc::clone(&script), refuse };
    let installer = wrap(installer(kind, crate::extension::package::store::Store::new(data.clone()), linux(), VERSION, shipped));
    let app = AddonsApp::new(Env { installer, launchers: Box::new(launchers), allow_experimental: true, timing, data_root: data.clone(), index_save_every: Duration::ZERO });
    Fixture { app, made, broken, script, data, dir }
}

pub(crate) fn plain(tag: &str) -> Fixture {
    fixture(tag, Kind::InApp, quick(), false)
}

/// The `ssp/hello` the window's host sends add-on `id` when it starts it (`AddonsApp::start`, #1467): the features of `host_features` for this manifest in a host
/// config, so a test that plays the window's host says what Shale says and no more. The services are made for the list only (their spool and device data are in a folder of their own).
pub(crate) fn window_hello(id: &str, manifest: &shale_source_protocol::Manifest) -> Hello {
    let dir = TestDir::new(&format!("window-hello-{id}"));
    let spool = Arc::new(crate::extension::services::spool::Spool::new(&dir.join("spool")).expect("a spool folder"));
    let services = super::services::Services::new(id, Some(manifest), Arc::new(crate::extension::net::NetService::new()), spool);
    // (as the app does before it makes the list: the store of an add-on with `[[state]]` adds `device-state`)
    services.set_device_state(&dir.join("data"), Some(manifest));
    let mut config = crate::extension::host::Config::new(id, waker());
    config.features = super::host_features(id, Some(manifest), &services);
    config.hello()
}
