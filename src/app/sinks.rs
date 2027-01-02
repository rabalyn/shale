//! The sinks of the add-ons in the window (EXT-133, EXT-137, EXT-140): the push and the check of the connection run as tasks of the busy registry
//! (`<addon-id>/<sink-id>-push` and `-check`, with Cancel), so Settings → Add-ons → Publishing and the indicator show them and a second one of the same sink
//! cannot start. The page itself is `app/sinks_ui.rs`; the work of the tasks is `extension/sink/run.rs`, which has no window in it.

use crate::actions::sink::render;
use crate::app::ShaleApp;
use crate::busy::Key;
use crate::extension::sink::net;
use crate::extension::sink::run::{self, Report, RunDirs};
use crate::extension::sink::state::{key_of, Finished, Pushing};
use crate::one_state::{self, Side};
use crate::publish_rules::rules;
use crate::sinks::{choose, plan::HashCache, settings, writeback};
use crate::vault::Vault;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A push that ended, or why its task is gone.
type Ended = Result<Result<Report, String>, String>;

/// The task of a push of the sink `key` (`<addon-id>/<sink-id>`).
const PUSH: Key = Key::new("sink-push");
/// The task of the check of the connection of the sink `key`.
const CHECK: Key = Key::new("sink-check");

fn now_hhmm() -> String {
    let (_, sod) = crate::time::utc_to_local(crate::time::now());
    crate::time::hhmm(sod)
}

impl ShaleApp {
    /// Push through sink `sink` of add-on `addon` in the background (EXT-133); `dry_run` changes nothing on either side. `only` is the plan keys of the
    /// notes to send (EXT-151, XWIKI-104: "Publish this note"): the plan stays the whole one, the helper writes only these. Says why in a toast when
    /// it cannot start.
    pub(crate) fn start_sink_push(&mut self, addon: &str, sink: &str, dry_run: bool, only: Option<Vec<String>>, confirmed: Option<super::sink_review::Confirmed>) {
        let key = key_of(addon, sink);
        if self.addons_app.sinks.pushing(&key).is_some() {
            self.toast(format!("A push to {key} is running already"));
            return;
        }
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        // the notes as they are now and the settings as they are now: the push reads both from the vault's files (EXT-133)
        if let Err(unsaved) = self.flush_all() {
            return self.toast(unsaved.message());
        }
        if let Err(e) = self.vdata.save() {
            self.toast(e);
            return;
        }
        let (decl, helper, caps) = match self.addons_app.sink_target(addon, sink) {
            Ok(t) => t,
            Err(why) => return self.toast(why),
        };
        let mine = settings::read(&self.vdata.settings, addon, sink);
        if !mine.enabled {
            return self.toast_setting(format!("{} is off for this vault: switch it on in Settings → Add-ons → Publishing", decl.name), "publishing.enabled");
        }
        if let Err(why) = net::net_account(addon, &decl, &mine.values) {
            return self.toast(format!("{}: {why}", decl.name));
        }
        let Some(data_root) = crate::userdirs::data_dir() else { return self.toast("This computer has no data folder".to_string()) };
        let (run_id, dirs) = RunDirs::new(&data_root, addon, sink);
        let read = vec![dirs.input(), writeback::state_path(&root, addon, sink)];
        let launcher = match self.addons_app.sink_launcher(addon, helper, caps, read, vec![dirs.output()]) {
            Ok(l) => l,
            Err(e) => return self.toast(format!("{} cannot be started: {e}", decl.name)),
        };
        let step = Arc::new(Mutex::new("Starting…".to_string()));
        let (say_step, say_ctx, notify_ctx) = (step.clone(), self.ctx.clone(), self.ctx.clone());
        let cache = self.sink_marks.doc_cache();
        let (addon_id, sink_id, job_root) = (addon.to_string(), sink.to_string(), root.clone());
        let confirmed = confirmed.unwrap_or_default();
        let label = if dry_run { format!("Looking at what a push to {} would do…", decl.name) } else { format!("Pushing to {}…", decl.name) };
        let job = self.busy.spawn_cancellable(
            PUSH.with(&key),
            label,
            move |cancel| {
                let say = |what: &str| {
                    if let Ok(mut s) = say_step.lock() {
                        *s = what.to_string();
                    }
                    if let Some(c) = &say_ctx {
                        c.request_repaint();
                    }
                };
                say("Reading the notes…");
                // the notes and the settings are read as one state of the vault (DATA-040); nothing is sent before that is proven
                let waiting = || say("Waiting for the files of the vault, which are busy");
                let (built, mine) = one_state::read(&job_root, Side::Window, &|| cancel.is_cancelled(), &waiting, || {
                    let vault_settings = rules::read_settings(&job_root)?;
                    let mine = settings::read(&vault_settings, &addon_id, &sink_id);
                    if !mine.enabled {
                        return Err(format!("{} is off for this vault: switch it on in Settings → Add-ons → Publishing", decl.name));
                    }
                    let vault = Vault::open_existing(&job_root).map_err(|e| format!("could not open {}: {e}", job_root.display()))?;
                    let make = super::sink_marks::cached_make(&cache, crate::actions::sink::render_version());
                    let built = choose::build_with(&vault, &vault_settings, &mine, &decl, &render, choose::Docs { make: Some(&make), render_version: &crate::actions::sink::render_version(), overlay: None }, &mut HashCache::default())?;
                    Ok((built, mine))
                })?;
                let mut push = run::Push::new(&addon_id, decl, mine.values, job_root.clone(), built.plan, (run_id, dirs));
                // XWIKI-184: what was shown is what is sent: a note that is not the one reviewed sends nothing
                let now = push.plan.note_hashes();
                if let Some(k) = confirmed.expect.iter().find(|(k, h)| now.get(*k) != Some(*h)).map(|(k, _)| k.clone()) {
                    return Err(format!("{k} changed since the window before publishing was drawn: nothing was sent, publish again"));
                }
                push.dry_run = dry_run;
                push.only = only;
                push.overwrite = confirmed.overwrite;
                // the window has no command line that prints what the plan says of a note it did not send (EXT-159)
                push.warnings = built.warnings;
                run::push(launcher, push, cancel, &|p| say(format!("{} {}", p.label, p.step.clone().unwrap_or_default()).trim()))
            },
            move || {
                if let Some(c) = notify_ctx {
                    c.request_repaint();
                }
            },
        );
        if let Some(job) = job {
            self.addons_app.sinks.pushing.push(Pushing { key, root, dry_run, step, job });
        }
    }

    /// "Check the connection" of sink `sink` of add-on `addon` in the background (EXT-140).
    pub(crate) fn start_sink_check(&mut self, addon: &str, sink: &str) {
        let key = key_of(addon, sink);
        if self.addons_app.sinks.checking(&key) {
            return;
        }
        let (decl, helper, caps) = match self.addons_app.sink_target(addon, sink) {
            Ok(t) => t,
            Err(why) => return self.toast(why),
        };
        let mine = settings::read(&self.vdata.settings, addon, sink);
        let launcher = match self.addons_app.sink_launcher(addon, helper, caps, Vec::new(), Vec::new()) {
            Ok(l) => l,
            Err(e) => return self.toast(format!("{} cannot be started: {e}", decl.name)),
        };
        let (addon_id, ctx) = (addon.to_string(), self.ctx.clone());
        let check_root = self.vault.as_ref().map(|v| v.root.clone()).unwrap_or_default();
        let label = format!("Checking {}…", decl.name);
        let job = self.busy.spawn_cancellable(
            CHECK.with(&key),
            label,
            move |cancel| run::check(launcher, &addon_id, &decl, &mine.values, &check_root, cancel),
            move || {
                if let Some(c) = ctx {
                    c.request_repaint();
                }
            },
        );
        if let Some(job) = job {
            self.addons_app.sinks.checking.push((key, job));
        }
    }

    /// Every frame: take what the tasks have finished.
    pub(crate) fn sinks_tick(&mut self, ctx: &eframe::egui::Context) {
        let mut done: Vec<(Pushing, Ended)> = Vec::new();
        let mut waiting = false;
        for p in std::mem::take(&mut self.addons_app.sinks.pushing) {
            match p.job.try_recv() {
                Ok(r) => done.push((p, Ok(r.unwrap_or_else(|e| Err(format!("the push stopped with an internal error: {e}")))))),
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    waiting = true;
                    self.addons_app.sinks.pushing.push(p);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => done.push((p, Err("the push stopped unexpectedly".into()))),
            }
        }
        for (p, outcome) in done {
            let result = outcome.and_then(|r| r);
            // the push or dry run wrote the status of the notes: the marks of the file list are worked out again
            self.sink_marks.status_changed();
            // a window that waits for this push comes back when a page it confirmed had moved (XWIKI-184)
            let stale = result.as_ref().map(|r| r.result.stale.clone()).unwrap_or_default();
            self.sink_review_pushed(&p.key, &stale);
            if self.vault.as_ref().map(|v| v.root.as_path()) == Some(p.root.as_path()) {
                let dry_run_done = p.dry_run && result.as_ref().is_ok_and(|r| !r.cancelled && r.result.outcome == shale_source_protocol::SinkOutcome::Done);
                let told = match &result {
                    Ok(r) if r.cancelled => format!("The push to {} was cancelled", p.key),
                    Ok(r) if r.result.outcome == shale_source_protocol::SinkOutcome::Done => {
                        if p.dry_run {
                            "Dry run done: see Settings → Add-ons → Publishing".to_string()
                        } else {
                            format!("Pushed to {}", p.key)
                        }
                    }
                    Ok(r) => format!("The push to {} ended: {}", p.key, if r.result.summary.is_empty() { r.result.outcome.as_str().to_string() } else { r.result.summary.clone() }),
                    Err(e) => format!("Pushing to {} failed: {e}", p.key),
                };
                // only Shale's own sentence that names the settings is a link; an add-on's words never are
                match dry_run_done {
                    true => self.toast_setting(told, "publishing.enabled"),
                    false => self.toast(told),
                }
                self.addons_app.sinks.last.insert(p.key, Finished { at: now_hhmm(), dry_run: p.dry_run, result });
            }
        }
        let mut checks = Vec::new();
        for (key, job) in std::mem::take(&mut self.addons_app.sinks.checking) {
            match job.try_recv() {
                Ok(r) => {
                    self.addons_app.sinks.checked.insert(key, Finished { at: now_hhmm(), dry_run: false, result: r.unwrap_or_else(Err) });
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    waiting = true;
                    checks.push((key, job));
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.addons_app.sinks.checked.insert(key, Finished { at: now_hhmm(), dry_run: false, result: Err("the check stopped unexpectedly".into()) });
                }
            }
        }
        self.addons_app.sinks.checking = checks;
        if waiting {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }
}
