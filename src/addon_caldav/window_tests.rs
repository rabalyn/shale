//! A run of a CalDAV account through the window's own host (EXT-105, EXT-197): the add-on as the app installs it, started by [`AddonsApp`] in process. The
//! calendar store's calls have a host of their own (`extension::app::runs`); this one starts the account's schedule and its check, and it must announce what
//! the add-on needs as well (#1454). No server is asked: the run names no calendar and the add-on answers it at once.

use crate::extension::accounts::{model, Account};
use crate::extension::app::scheduler::Outcome;
use crate::extension::app::testkit::{linux, wait_for, waker, VERSION};
use crate::extension::app::{AddonsApp, Env, Launchers, RunEnv};
use crate::extension::launch::{InProcessLauncher, Launcher};
use crate::extension::package::installer::{installer, shipped_manifest_name, Kind};
use crate::extension::package::store::Store;
use crate::extension::supervise::Timing;
use crate::logins::Login;
use serde_json::{json, Map};
use shale_source_protocol::Capabilities;
use std::io;
use std::path::PathBuf;
use std::time::Duration;
use test_dir::TestDir;

const ID: &str = shale_addon_caldav::ID;

/// Launchers that run the real add-on in process.
struct InProcess;

impl Launchers for InProcess {
    fn launcher(&self, _: &str, _: PathBuf, _: Capabilities) -> io::Result<Box<dyn Launcher>> {
        Ok(Box::new(InProcessLauncher::new(|mut end| {
            let _ = shale_addon_caldav::server::serve(&mut end);
        })))
    }
}

// spec: EXT-197, EXT-195, EXT-192, EXT-105
#[test]
fn ext_197_a_run_of_the_accounts_schedule_through_the_windows_host_is_taken_by_the_add_on() {
    let dir = TestDir::new("addon-caldav-window");
    let (data, shipped, vault) = (dir.join("data"), dir.join("shipped"), dir.join("vault"));
    for d in [&data, &shipped, &vault] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(shipped.join(linux().helper_name(ID)), b"#!/bin/sh\n").unwrap();
    std::fs::write(shipped.join(shipped_manifest_name(ID)), shale_addon_caldav::MANIFEST).unwrap();
    let installer = installer(Kind::InApp, Store::new(data.clone()), linux(), VERSION, shipped);
    // (no heartbeat: a busy machine must not make the host give the add-on up, DEV-130)
    let timing = Timing { heartbeat: Duration::from_secs(600), ..Timing::default() };
    let mut app = AddonsApp::new(Env { installer, launchers: Box::new(InProcess), allow_experimental: false, timing, data_root: data, index_save_every: Duration::ZERO });

    let mut account = Account::new(&app.manifest(ID).and_then(|m| m.account_schema).expect("the manifest has an account schema"));
    account.id = "acct".into();
    account.name = "Work".into();
    account.values.insert("login".into(), json!("window197"));
    let mut addons = Map::new();
    model::upsert(&mut addons, ID, account);
    let login = Login { id: "window197".into(), name: "Work server".into(), url: "https://dav.window197.example".into(), user: "ada".into() };
    app.sync_accounts(&addons, &[login], &crate::vault_state::VaultSettings::default());

    let (enabled, w) = (vec![ID.to_string()], waker());
    app.sync_now(&addons, ID, "acct", &vault, false, &RunEnv { enabled: &enabled, waker: &w }).expect("the run starts");
    let mut done = Vec::new();
    wait_for("the run to end", || {
        done.extend(app.poll_syncs());
        !done.is_empty()
    });
    assert_eq!(done[0].outcome, Outcome::Done);
}
