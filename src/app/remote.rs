//! The commands of the command line that the window runs (CLI-035): the thread of the socket hands each one over
//! (`Handover::take_calls`), the window saves unsaved typing first, and runs it as a task of its busy registry
//! (CLI-018) in the world of the window: its settings, its git, the vault and the mail store it has open, and its own
//! locks. `sync now` is the window's own sync, so that a command-line sync is the same task as **Sync now**.

use super::ShaleApp;
use crate::actions::remote::{Call, Runs, WindowHold, CHANGES_VAULT};
use crate::actions::{Ctx, Env, Failure, Outcome};
use crate::cli::exit::Exit;
use crate::cli::table::Tool;
use crate::update::kind::Capability;
use crate::update::{Action, CheckResult, Phase};
use eframe::egui;
use serde_json::json;
use std::path::PathBuf;
use std::time::Duration;

/// What the window keeps of the commands it runs.
#[derive(Default)]
pub struct RemoteState {
    runs: Runs,
    /// `sync now` calls that wait for the window's sync, with the vault they asked for
    syncing: Vec<(PathBuf, Call)>,
    /// the tools of an AI tool that wait for the person's answer (CLI-029), the first one is on the screen
    confirm: Vec<Call>,
    /// how many AI tools are connected through `shale mcp` (CLI-029)
    mcp: usize,
    /// `update install` calls that wait for the window's own update (download, install), which is the one of the notice
    updating: Vec<Call>,
    /// where that update is for these calls; none until the first frame looks at it
    update_stage: Option<UpdateStage>,
}

/// What `update install` from the command line waits for in the window.
#[derive(Clone, Copy, PartialEq, Eq)]
enum UpdateStage {
    /// the check for the newest release
    Checking,
    /// the download and the install of the window's `UpdateState`
    Working,
}

impl RemoteState {
    /// How many AI tools are connected (the status bar and Settings show it).
    pub fn mcp_clients(&self) -> usize {
        self.mcp
    }
}

/// The commands that read, send or change the notes of the vault (DATA-039). `sync.now` is the window's own sync and has its own rule.
const ON_THE_NOTES: [&str; 9] = ["export.site", "export.addon", "export.pdf", "export.docx", "publish.site", "publish.addon", "push", "import.files", "import.addon"];

/// What the person is told when MCP is off (CLI-029).
const MCP_OFF: &str = "MCP is off in Shale: turn on “Let AI tools use Shale (MCP)” in Settings → Vault.";

impl ShaleApp {
    /// Every frame: take the commands that arrived, run them, and send the end of those that ended.
    pub(crate) fn remote_tick(&mut self, ctx: &egui::Context) {
        let Some(handover) = &self.handover else { return };
        handover.attach_busy(&self.busy);
        let calls = handover.take_calls();
        if !calls.is_empty() {
            // unsaved typing is on disk before a command reads or changes the vault (CLI-035)
            // (each command that works on the notes looks again when it runs, `run_remote`)
            let _ = self.flush_all();
        }
        for call in calls {
            self.accept_remote(call);
        }
        self.remote_confirm_tick(ctx);
        // the AI tools that are connected are shown (CLI-029): a notice when the first comes and when the last goes
        let connected = self.handover.as_ref().map_or(0, |h| h.mcp_clients());
        if (connected > 0) != (self.remote.mcp > 0) {
            self.toast(if connected > 0 { "An AI tool is connected to Shale (MCP)." } else { "The AI tool is not connected to Shale any more." });
        }
        self.remote.mcp = connected;
        // whoever waits for a sync and has gone (the command was stopped) is not waited for
        self.remote.syncing.retain(|(_, call)| !call.cancel.is_cancelled());
        self.remote_update_step(ctx);
        for id in self.remote.runs.poll() {
            match id.as_str() {
                "mail.fetch" => self.mail.mark_dirty(),
                "import.files" | "vault.check" => self.rescan(),
                _ => {}
            }
        }
        if self.remote.runs.any() || !self.remote.syncing.is_empty() || !self.remote.updating.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    /// The world of a command in this window: its folder, the settings, git, vault and mail store of the window.
    fn remote_env(&self, cwd: PathBuf) -> Env {
        let dir = self.handover.as_ref().map(|h| h.dir().to_path_buf()).unwrap_or_else(crate::instance::default_dir);
        Env::of_window(cwd, self.cfg.clone(), self.sync.git.clone(), dir, self.vault.as_ref().map(|v| v.root.clone()), self.mail.ready_store())
    }

    /// A command arrived. One that an AI tool sent is looked at first (CLI-029): MCP has to be on, a tool that reads runs, and a tool
    /// that changes things waits for the person.
    fn accept_remote(&mut self, call: Call) {
        if !call.request.mcp {
            return self.run_remote(call);
        }
        match crate::cli::table::COMMANDS.iter().find(|c| c.id == call.request.id).map(|c| c.tool) {
            _ if !self.cfg.mcp_enabled => call.done(Err(Failure::new(Exit::Refused, MCP_OFF))),
            Some(Tool::Read) => self.run_remote(call),
            Some(Tool::Confirm) => self.remote.confirm.push(call),
            _ => call.done(Err(Failure::new(Exit::Refused, format!("{} is not a tool for AI tools", call.request.id)))),
        }
    }

    /// The question about the first tool that waits: **Allow** runs it, **Deny** and Esc refuse it (exit 7). A tool whose AI tool has gone is dropped.
    fn remote_confirm_tick(&mut self, ctx: &egui::Context) {
        self.remote.confirm.retain(|c| !c.cancel.is_cancelled());
        let Some(call) = self.remote.confirm.first() else { return };
        let mut allow = None;
        let text = call.request.describe();
        let resp = crate::dialog::Dialog::new("mcp-confirm", "Let an AI tool run this?").width(520.0).show(ctx, |ui| {
            crate::theme::paragraph(ui, "An AI tool that is connected through MCP asks Shale to run this command. It changes things, so it only runs when you say so:");
            ui.add(egui::Label::new(egui::RichText::new(&text).monospace()).wrap());
            ui.horizontal(|ui| {
                if crate::clickable::pointer(ui.button(egui::RichText::new("Allow").strong())).clicked() {
                    allow = Some(true);
                }
                if crate::clickable::pointer(ui.button("Deny")).clicked() {
                    allow = Some(false);
                }
            });
            crate::theme::hint(ui, "Esc: deny. Settings → Vault turns MCP off.");
        });
        if allow.is_none() && resp.should_close() {
            allow = Some(false);
        }
        let Some(allow) = allow else { return };
        let call = self.remote.confirm.remove(0);
        if allow && self.cfg.mcp_enabled {
            self.run_remote(call);
        } else {
            call.done(Err(Failure::new(Exit::Refused, "the person refused it in the Shale window")));
        }
        ctx.request_repaint();
    }

    /// Whether the question about a tool is on the screen: the keyboard belongs to it.
    pub(crate) fn remote_confirm_shown(&self) -> bool {
        !self.remote.confirm.is_empty()
    }

    fn run_remote(&mut self, call: Call) {
        let env = self.remote_env(call.request.cwd.clone());
        let id = call.request.id.clone();
        // a command that reads, sends or changes notes does not run while text is only in memory (DATA-039)
        if ON_THE_NOTES.contains(&id.as_str()) && !self.dirty_buffers().is_empty() {
            if self.unsaved_while_busy() {
                return call.done(Err(Failure::new(Exit::Busy, crate::i18n::tr("flush-busy"))));
            }
            if let Err(unsaved) = self.flush_all() {
                return call.done(Err(Failure::new(if unsaved.busy { Exit::Busy } else { Exit::Failed }, unsaved.message())));
            }
        }
        if id == "sync.now" {
            return self.remote_sync(call, env);
        }
        // a capture is the window's own dialog (TPL-037)
        if id == "capture" {
            return self.remote_capture(call);
        }
        // a dry run changes nothing and is the core's; the install itself is the window's own update (CLI-035)
        if id == "update.install" && !call.request.dry_run {
            return self.remote_update_install(call);
        }
        if id == "publish.site" && self.busy.is_running(&crate::site_export::job::PUBLISH_LOOK) {
            return call.done(Err(Failure::new(Exit::Busy, "Shale is reading the publishing target at this moment: try again when it is done")));
        }
        if id == "mail.fetch" && self.mail.ready_store().is_none() {
            return call.done(Err(Failure::new(Exit::Busy, "the mail store of Shale is not open yet: try again in a moment")));
        }
        if id == "mail.fetch" && self.mail.any_sync_running() {
            return call.done(Err(Failure::new(Exit::Busy, "Shale is fetching mail at this moment: try again when it is done")));
        }
        // the window's own lock of its vault, as another handle, for the commands that change the vault (CLI-013)
        let vault = self.vault.as_ref().zip(self.vault_lock.as_ref()).and_then(|(v, lock)| Some((v.root.clone(), lock.handle().ok()?)));
        if vault.is_some() && CHANGES_VAULT.contains(&id.as_str()) && self.busy.is_running(&super::sync::GIT_SYNC) {
            return call.done(Err(Failure::new(Exit::Busy, "Shale is syncing the vault at this moment: try again when it is done")));
        }
        let ctx = self.ctx.clone();
        self.remote.runs.start(call, env, WindowHold { vault }, &self.busy, move || {
            if let Some(c) = ctx {
                c.request_repaint();
            }
        });
    }

    /// `sync now` for the vault the window has open is the window's own sync: it starts one, or joins the one that runs, and
    /// answers when it is done. Another vault is the command as the CLI runs it, under that vault's own lock.
    fn remote_sync(&mut self, call: Call, env: Env) {
        let inv = match call.request.invocation() {
            Ok(inv) => inv,
            Err(message) => return call.done(Err(Failure::usage(message))),
        };
        let say = |_: &str| {};
        let vault = match (Ctx { env: &env, global: &inv.global, say: &say, cancel: Default::default(), window: None }).vault(None) {
            Ok(v) => v,
            Err(failure) => return call.done(Err(failure)),
        };
        let mine = self.vault.as_ref().is_some_and(|v| crate::cli::vault::same_folder(&v.root, &vault));
        if !mine {
            let hold = WindowHold { vault: None };
            let ctx = self.ctx.clone();
            return self.remote.runs.start(call, env, hold, &self.busy, move || {
                if let Some(c) = ctx {
                    c.request_repaint();
                }
            });
        }
        if !crate::git::uses_repo(&vault) {
            return call.done(Err(Failure::failed(format!("{} is not a git repository: there is nothing to sync.", vault.display()))));
        }
        if self.remote_changes_vault() {
            return call.done(Err(Failure::new(Exit::Busy, "a command from the command line changes the vault at this moment: try again when it is done")));
        }
        if !self.sync.running() && !self.start_sync_with(self.sync.git.clone()) {
            return call.done(Err(Failure::new(Exit::Busy, "Shale cannot sync the vault at this moment (another job holds the repository): try again in a moment")));
        }
        call.progress(&format!("syncing {}", vault.display()));
        self.remote.syncing.push((vault, call));
    }

    /// Whether a command from the command line holds the vault lock exclusive: the window's own sync does not start
    /// beside it (the guard of the other way is in `run_remote`).
    pub(crate) fn remote_changes_vault(&self) -> bool {
        self.remote.runs.changes_vault()
    }

    /// `update install` is the window's own update (CLI-035): the check, the download and the install of its
    /// `UpdateState`, shown in its notice, so the window shows the new version and **Restart now**. The command waits for it.
    fn remote_update_install(&mut self, call: Call) {
        if let Some(why) = crate::actions::update::off_reason(self.cfg.updates.mode, self.update.env_off) {
            return call.done(Err(Failure::new(Exit::Refused, why)));
        }
        if !self.update.enabled {
            return call.done(Err(Failure::new(Exit::Refused, "this Shale does not look for updates")));
        }
        match self.update.capability() {
            Capability::Install => self.remote.updating.push(call),
            Capability::DownloadOnly(why) | Capability::NotifyOnly(why) => call.done(Err(Failure::new(Exit::Refused, why))),
        }
    }

    /// Every frame: take the window's update one step further for the `update install` calls that wait, and answer them
    /// when it is installed, failed or stopped.
    fn remote_update_step(&mut self, ctx: &egui::Context) {
        self.remote.updating.retain(|c| !c.cancel.is_cancelled());
        if self.remote.updating.is_empty() {
            self.remote.update_stage = None;
            return;
        }
        let current = self.update.current.clone();
        let stage = match self.remote.update_stage {
            Some(stage) => stage,
            None => {
                // the first look: what the window does already is joined, else the newest release is asked for
                if matches!(self.update.phase, Phase::Failed(_)) {
                    self.update.phase = Phase::Idle;
                }
                let stage = if self.update.phase == Phase::Idle {
                    self.update.check_now();
                    for c in &self.remote.updating {
                        c.progress("asking for the newest release");
                    }
                    UpdateStage::Checking
                } else {
                    UpdateStage::Working
                };
                self.remote.update_stage = Some(stage);
                stage
            }
        };
        let phase = self.update.phase.clone();
        let end: Option<Box<dyn Fn() -> Result<Outcome, Failure>>> = match (stage, phase) {
            (_, Phase::Installed(done)) => {
                let text = format!("Updated to Shale {}. Restart Shale to use it (Restart now, in the window).", done.version);
                let data = json!({ "current": current, "latest": done.version, "installed": true });
                Some(Box::new(move || Ok(Outcome::new(text.clone(), data.clone()))))
            }
            (_, Phase::Failed(e)) => Some(Box::new(move || Err(Failure::failed(e.clone())))),
            (_, Phase::Ready(_)) => {
                // downloaded, and the window waits for the person (or the download mode): install it
                self.update.act(ctx, &mut self.cfg.updates, Action::Install);
                self.remote.update_stage = Some(UpdateStage::Working);
                None
            }
            (_, Phase::Downloading { .. } | Phase::Installing) => {
                if stage == UpdateStage::Checking {
                    self.remote.update_stage = Some(UpdateStage::Working);
                }
                None
            }
            (UpdateStage::Checking, Phase::Idle) if self.update.result.is_some() && !self.update.busy() => match self.update.result.clone() {
                Some(CheckResult::Available(_)) => match self.update.found.as_ref().and_then(|f| f.no_file.clone()) {
                    Some(why) => Some(Box::new(move || Err(Failure::failed(why.clone())))),
                    None => {
                        self.update.hidden = false;
                        self.update.act(ctx, &mut self.cfg.updates, Action::Install);
                        self.remote.update_stage = Some(UpdateStage::Working);
                        for c in &self.remote.updating {
                            c.progress("downloading and installing");
                        }
                        None
                    }
                },
                Some(CheckResult::Failed(e)) => Some(Box::new(move || Err(Failure::failed(format!("could not ask for the newest release: {e}"))))),
                _ => {
                    let (text, data) = (format!("Shale {current} is up to date."), json!({ "current": current, "installed": false }));
                    Some(Box::new(move || Ok(Outcome::new(text.clone(), data.clone()))))
                }
            },
            (UpdateStage::Working, Phase::Idle) => Some(Box::new(|| Err(Failure::new(Exit::Interrupted, "the update was stopped in the window")))),
            _ => None,
        };
        if let Some(end) = end {
            self.remote.update_stage = None;
            for call in std::mem::take(&mut self.remote.updating) {
                call.done(end());
            }
        }
    }

    /// The window's sync ended: whoever waited for it gets its report (called where the sync is collected).
    pub(crate) fn remote_sync_done(&mut self, result: &Result<crate::gitsync::Report, crate::gitsync::SyncFailure>) {
        for (vault, call) in std::mem::take(&mut self.remote.syncing) {
            call.done(match result {
                Ok(report) => Ok(crate::gitsync::action::outcome_of_report(&vault, report)),
                Err(f) => Err(Failure::failed(crate::gitsync::names::said(&f.error))),
            });
        }
    }
}
