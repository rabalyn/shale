//! The rig of the XWiki suite: the add-on as the app sees it (shipped next to the program, its manifest beside it), launchers that run the real helper of
//! `crates/shale-addon-xwiki` in process over the pipe transport, a vault with notes and the settings of the sink, and a pretend XWiki behind a real
//! local HTTP server (the host's own network code, curl, talks to it, EXT-135). Every request is counted, never timed: the server of a test takes exactly the
//! number of requests the scenario makes.
#![cfg(test)]

use crate::extension::app::testkit::{linux, quick, VERSION};
use crate::extension::app::{AddonsApp, Env, Launchers};
use crate::extension::launch::{InProcessLauncher, Launcher};
use crate::extension::package::installer::{installer, Kind};
use crate::extension::package::store::Store;
use shale_addon_xwiki::fake_host::FakeXwiki;
use shale_source_protocol::{Capabilities, Header, HttpRequest};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use test_dir::TestDir;

pub(crate) const ADDON: &str = shale_addon_xwiki::ID;
pub(crate) const SINK: &str = "push";

/// Launchers that run the real helper of the add-on in process, the same lines as its stdio.
pub(crate) struct InProcess;

impl Launchers for InProcess {
    fn launcher(&self, _: &str, _: PathBuf, _: Capabilities) -> io::Result<Box<dyn Launcher>> {
        Err(io::Error::other("the XWiki add-on has no source"))
    }

    fn sink_launcher(&self, _: &str, _: PathBuf, _: Capabilities, _: Vec<PathBuf>, _: Vec<PathBuf>) -> io::Result<Box<dyn Launcher>> {
        Ok(Box::new(InProcessLauncher::new(|mut end| {
            let _ = shale_addon_xwiki::server::serve(&mut end);
        })))
    }
}

/// The add-ons of the app with the XWiki add-on installed (shipped) below `dir`: its folders are `shipped` and `data`.
pub(crate) fn addons_in(dir: &Path) -> (AddonsApp, PathBuf) {
    let (data, shipped) = (dir.join("data"), dir.join("shipped"));
    for d in [&data, &shipped] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(shipped.join(linux().helper_name(ADDON)), b"#!/bin/sh\n").unwrap();
    std::fs::write(shipped.join(format!("shale-source-{ADDON}.toml")), shale_addon_xwiki::MANIFEST).unwrap();
    let installer = installer(Kind::InApp, Store::new(data.clone()), linux(), VERSION, shipped);
    let addons = AddonsApp::new(Env { installer, launchers: Box::new(InProcess), allow_experimental: true, timing: quick(), data_root: data.clone(), index_save_every: Duration::ZERO });
    (addons, data)
}

/// The pretend XWiki behind a local HTTP server that takes `n` requests: its address, the state to look at and the thread that ends after `n` requests
/// (its `join` is the list of `METHOD path` it saw).
pub(crate) fn serve(n: usize, xwiki: FakeXwiki) -> (String, Arc<Mutex<FakeXwiki>>, std::thread::JoinHandle<Vec<String>>) {
    let state = Arc::new(Mutex::new(xwiki));
    let for_thread = Arc::clone(&state);
    // the address is known only when the server is bound, and the pretend XWiki must know it before the first request: set below
    let (base, handle) = crate::http_curl::tests::mock_http_with(n, move |method, path, headers, body| {
        let mut x = for_thread.lock().unwrap();
        let token = headers.lines().find_map(|l| l.strip_prefix("XWiki-Form-Token:")).map(|v| v.trim().to_string());
        let req = HttpRequest {
            account: "push".into(),
            method: method.into(),
            url: format!("{}{path}", x.server),
            headers: token.iter().map(|t| Header { name: "XWiki-Form-Token".into(), value: t.clone() }).collect(),
            body: None,
            follow: true,
            to_blob: false,
            from_input: None,
            from_output: None,
            tail_bytes: None,
        };
        let r = x.handle(&req, body.as_bytes(), token.as_deref());
        let extra: String = r.headers.iter().map(|h| format!("{}: {}\r\n", h.name, h.value)).collect();
        let text = String::from_utf8_lossy(&crate::encoding::base64_decode(r.body_base64.as_bytes())).into_owned();
        (r.status, extra, text)
    });
    state.lock().unwrap().server = base.clone();
    (base, state, handle)
}

/// A vault with two notes, the settings of the sink below `sinks.xwiki.push` and the add-on installed.
pub(crate) struct Kit {
    pub dir: TestDir,
    pub vault: PathBuf,
    pub data: PathBuf,
    pub addons: AddonsApp,
}

impl Kit {
    /// `settings` is the block of the sink (the address is the one of the pretend server).
    pub(crate) fn new(tag: &str, base: &str, enabled: bool) -> Kit {
        let dir = TestDir::new(&format!("xwiki-{tag}"));
        let (addons, data) = addons_in(&dir);
        let vault = dir.join("Office");
        std::fs::create_dir_all(vault.join(".shale")).unwrap();
        let block =
            format!("{{\"version\": 1, \"sinks\": {{\"{ADDON}\": {{\"{SINK}\": {{\"enabled\": {enabled}, \"rules\": {{\"all_notes\": true}}, \"url\": \"{base}\", \"space\": \"Docs\", \"user\": \"shale\", \"login\": \"basic\"}}}}}}}}");
        std::fs::write(vault.join(".shale").join("settings.json"), block).unwrap();
        std::fs::write(vault.join("Guide.md"), "# The guide\n\nSome **text** and [[Other]].\n").unwrap();
        std::fs::write(vault.join("Other.md"), "Another note.\n").unwrap();
        Kit { dir, vault, data, addons }
    }

    /// The password of the pretend XWiki in the pretend keyring, as the settings page's "Save" does.
    pub(crate) fn store_password(&self) {
        let (decl, _, _) = self.addons.sink_target(ADDON, SINK).unwrap();
        crate::extension::sink::net::store_secret(ADDON, &decl, "password", "pw-xwiki-suite").unwrap();
    }
}
