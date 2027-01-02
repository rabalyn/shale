//! The publish in the window (SITE-065, SITE-072, SITE-074): the publish and the look at the target
//! run as tasks of the busy registry, so that the page of Settings → Add-ons → Publishing and the indicator
//! show them, a second one cannot start, and Cancel stops the publish with the remote as it was
//! (JOB-003…JOB-006). The state of the page is [`PublishState`]; the page itself is
//! `settings/publishing.rs`.

use super::publish::{self, Failure, Last, NoNotes, Published, Request, Summary, Takeover};
use crate::app::ShaleApp;
use crate::busy::{self, Key};
use crate::git::host::diagnose::{self, Facts};
use crate::git::host::test_sync::Problem;
use crate::publish_rules::lists::Lists;
use crate::vault_state::PublishSettings;
use eframe::egui;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The publish as a task (JOB-003): it can be stopped, because the push is its last step.
pub(crate) const PUBLISH: Key = Key::new("site-publish");

/// Reading who published the target last, as a task that is listed only when it takes long (JOB-022).
pub(crate) const PUBLISH_LOOK: Key = Key::new("site-publish-look");

type Outcome = Result<Published, Failure>;
type Looked = Result<Option<Last>, Failure>;

/// What the target held when it was looked at: the address and branch that were asked, and the answer.
pub type TargetLook = ((String, String), Result<Option<Last>, String>);

/// What the notes chosen by the rules were worked out for.
type ChoiceKey = (u64, u64, PublishSettings, Vec<String>);

/// What the person already said yes to for the publish that starts.
#[derive(Clone, Copy, Default)]
pub(crate) struct Said {
    /// This vault replaces what another vault published (SITE-074).
    pub(crate) take_over: bool,
    /// A site without a note replaces the earlier one (SITE-109).
    pub(crate) without_notes: bool,
}

/// The state of Settings → Add-ons → Publishing and of the publish.
#[derive(Default)]
pub struct PublishState {
    job: Option<(PathBuf, busy::Job<Outcome>)>,
    /// What the running publish does now (SITE-065).
    pub(crate) step: Arc<Mutex<String>>,
    /// The last publish of this session: when it ended and how.
    pub last: Option<(String, Result<Summary, String>)>,
    /// The question of SITE-074 that waits for the person's answer.
    pub(crate) takeover: Option<Takeover>,
    /// The question of SITE-109 that waits for the person's answer: a site without notes over an earlier one.
    pub(crate) no_notes: Option<NoNotes>,
    /// The address and branch that this computer has not confirmed yet (SEC-030): the publish
    /// waits for the person's answer.
    pub(crate) confirm: Option<(String, String)>,
    /// What looks like personal data in the notes to publish, while the dialog of SITE-092 asks (the publish waits).
    pub(crate) personal: Option<Vec<crate::personal_data::Finding>>,
    look: Option<busy::Job<Looked>>,
    /// What the target held when it was looked at: the address and branch asked and the answer.
    pub target: Option<TargetLook>,
    /// The page looked at the target by itself for this vault already.
    pub(crate) looked_once: bool,
    /// The address or the branch was typed in and the field has not been left yet.
    pub(crate) target_dirty: bool,
    /// The address as typed, which may have a password in it that is not kept (SEC-010).
    pub(crate) url_text: Option<String>,
    /// The address of the site as typed; kept apart until it is allowed (SITE-081).
    pub(crate) site_address_text: Option<String>,
    /// The box "Notices of manufacturers" beside Publish is turned off and Publish was not pressed yet; never stored (SHAPE-113).
    pub(crate) box_off: bool,
    /// The publish of the last press, its follow-up questions included, is without the line.
    pub(crate) run_without: bool,
    /// What the checks found when an SSH sign-in failed (SYNC-077), read where the error is shown.
    facts: Arc<Mutex<Facts>>,
    pub lists: Lists,
    chosen: Option<(ChoiceKey, crate::publish_rules::choice::Choice)>,
    /// The list of the chosen notes is open.
    pub list_open: bool,
}

impl PublishState {
    /// The vault is being left: a running publish or look is asked to stop, so that it does not
    /// push on for a vault that is closed.
    pub(crate) fn stop(&self) {
        if let Some((_, job)) = &self.job {
            job.cancel();
        }
        if let Some(job) = &self.look {
            job.cancel();
        }
    }

    /// A publish or a look at the target runs (the tests wait for it).
    #[cfg(test)]
    pub fn running(&self) -> bool {
        self.job.is_some() || self.look.is_some()
    }
}

/// "14:05", the local time now.
fn now_hhmm() -> String {
    let (_, sod) = crate::time::utc_to_local(crate::time::now());
    crate::time::hhmm(sod)
}

impl ShaleApp {
    /// The notes the rules of the open vault choose now, in path order (SITE-058): the same notes
    /// as `shale export-site --dry-run` lists. Worked out again only when the vault or the rules change.
    pub(crate) fn publish_chosen(&mut self) -> &[PathBuf] {
        &self.publish_choice().chosen
    }

    /// The private notes the rules would choose but hold back (SITE-056, SITE-058, ZAM-081).
    pub(crate) fn publish_held_back(&mut self) -> &[PathBuf] {
        &self.publish_choice().held_back
    }

    fn publish_choice(&mut self) -> &crate::publish_rules::choice::Choice {
        static NONE: std::sync::OnceLock<crate::publish_rules::choice::Choice> = std::sync::OnceLock::new();
        let Some(v) = self.vault.as_ref() else { return NONE.get_or_init(Default::default) };
        let key = (v.uid, v.generation, self.vdata.settings.publish.clone(), crate::publish_rules::rules::private_folders(&self.vdata.settings).into_iter().map(|(dir, _)| dir).collect());
        if self.publishing.chosen.as_ref().is_none_or(|(k, _)| *k != key) {
            let choice = super::plan::choice(v, &self.vdata.settings);
            self.publishing.chosen = Some((key, choice));
        }
        self.publishing.chosen.as_ref().map_or_else(|| NONE.get_or_init(Default::default), |(_, c)| c)
    }

    /// What a failed publish or look says in plain words (SYNC-077…SYNC-081), as for git sync; None
    /// when the text of git is all there is.
    pub(crate) fn publish_problem(&self, error: &str) -> Option<Problem> {
        let facts = self.publishing.facts.lock().map(|f| *f).unwrap_or_default();
        Some(diagnose::diagnose(error, &facts)).filter(|p| !matches!(p, Problem::Other(_)))
    }

    /// The folder of the publish repositories (SITE-063): below the data folder, as the managed git is.
    pub(crate) fn publish_base(&self) -> PathBuf {
        self.sync.managed.data.as_deref().map_or_else(crate::device_local::default_base, |d| d.join("shale").join("vaults"))
    }

    /// The press on Publish: the run takes what the box says, and the box is on again at once (SHAPE-113).
    pub(crate) fn press_publish(&mut self) {
        self.publishing.run_without = std::mem::take(&mut self.publishing.box_off);
        self.start_publish(Default::default());
    }

    /// Publish the open vault in the background (SITE-065). `said`: the questions the person has answered.
    pub(crate) fn start_publish(&mut self, said: Said) {
        if self.publishing.job.is_some() || self.publishing.look.is_some() {
            return;
        }
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        // the notes as they are now, and the rules as they are now: the publish reads both from the vault's files
        if let Err(unsaved) = self.flush_all() {
            self.toast(unsaved.message());
            return;
        }
        if let Err(e) = self.vdata.save() {
            self.toast(e);
            return;
        }
        // the address comes with the vault's settings: this computer confirms it once (SEC-030)
        match publish::unconfirmed_target(&root, &self.publish_base()) {
            Ok(None) => {}
            Ok(Some(target)) => {
                self.publishing.confirm = Some(target);
                return;
            }
            Err(busy) => {
                self.toast(busy);
                return;
            }
        }
        self.publishing.takeover = None;
        self.publishing.no_notes = None;
        self.publishing.personal = None;
        let (git, libraries, base, device) = (self.sync.git.clone(), self.cfg.media_libraries.clone(), self.publish_base(), crate::git::host_name());
        let (step, facts, home, ctx, job_root) = (self.publishing.step.clone(), self.publishing.facts.clone(), self.sync.setup.home().unwrap_or_default(), self.ctx.clone(), root.clone());
        if let Ok(mut s) = step.lock() {
            *s = "Starting…".into();
        }
        let notices = !self.publishing.run_without;
        let makers = self.shape_makers();
        let job = self.busy.spawn_cancellable(
            PUBLISH,
            "Publishing the site…",
            move |cancel| {
                let say = |what: &str| {
                    if let Ok(mut s) = step.lock() {
                        *s = what.to_string();
                    }
                    if let Some(c) = &ctx {
                        c.request_repaint();
                    }
                };
                let r = publish::publish(
                    &git,
                    &Request {
                        vault: &job_root,
                        libraries: &libraries,
                        makers: &makers,
                        base: &base,
                        device: &device,
                        take_over: said.take_over,
                        without_notes: said.without_notes,
                        checked: false,
                        notices,
                        side: crate::one_state::Side::Window,
                    },
                    cancel,
                    &say,
                );
                // a failed sign-in with an SSH key is looked at here, off the frame (SYNC-077)
                let found = match &r {
                    Err(Failure::Error(e)) => diagnose::gather(&git, &job_root, &home, e),
                    _ => Facts::default(),
                };
                if let Ok(mut f) = facts.lock() {
                    *f = found;
                }
                r
            },
            {
                let ctx = self.ctx.clone();
                move || {
                    if let Some(c) = ctx {
                        c.request_repaint();
                    }
                }
            },
        );
        self.publishing.job = job.map(|j| (root, j));
    }

    /// Ask the target who published it last (SITE-072), in the background.
    pub(crate) fn start_publish_look(&mut self) {
        if self.publishing.job.is_some() || self.publishing.look.is_some() {
            return;
        }
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        if publish::target(&self.vdata.settings.publish).is_err() {
            return;
        }
        // the address and branch as they are typed now
        if let Err(e) = self.vdata.save() {
            self.toast(e);
            return;
        }
        self.publishing.looked_once = true;
        // an address that this computer has not confirmed is not contacted by itself (SEC-030)
        if !matches!(publish::unconfirmed_target(&root, &self.publish_base()), Ok(None)) {
            return;
        }
        let (git, base, facts, home, ctx) = (self.sync.git.clone(), self.publish_base(), self.publishing.facts.clone(), self.sync.setup.home().unwrap_or_default(), self.ctx.clone());
        self.publishing.look = self.busy.spawn_cancellable_quiet(
            PUBLISH_LOOK,
            "Looking at the publish target…",
            move |cancel| {
                let r = publish::last_published(&git, &root, &base, cancel);
                let found = match &r {
                    Err(Failure::Error(e)) => diagnose::gather(&git, &root, &home, e),
                    _ => Facts::default(),
                };
                if let Ok(mut f) = facts.lock() {
                    *f = found;
                }
                r
            },
            move || {
                if let Some(c) = ctx {
                    c.request_repaint();
                }
            },
        );
    }

    /// The address and branch of the settings, as the look at the target is keyed.
    fn publish_key(&self) -> Option<(String, String)> {
        publish::target(&self.vdata.settings.publish).ok()
    }

    /// Every frame: take what the jobs have finished, ask the question of SITE-074.
    pub(crate) fn publish_tick(&mut self, ctx: &egui::Context) {
        if let Some((root, job)) = &self.publishing.job {
            match job.try_recv() {
                Ok(r) => {
                    let root = root.clone();
                    self.publishing.job = None;
                    self.publish_done(&root, r.unwrap_or_else(|e| Err(Failure::Error(format!("the publish stopped with an internal error: {e}")))));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(200)),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.publishing.job = None;
                    self.publishing.last = Some((now_hhmm(), Err("the publish stopped unexpectedly".into())));
                }
            }
        }
        if let Some(job) = &self.publishing.look {
            match job.try_recv() {
                Ok(r) => {
                    self.publishing.look = None;
                    let answer = match r.unwrap_or_else(|e| Err(Failure::Error(e))) {
                        Ok(last) => Ok(last),
                        Err(f) => Err(f.words()),
                    };
                    if let Some(key) = self.publish_key() {
                        self.publishing.target = Some((key, answer));
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(200)),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.publishing.look = None,
            }
        }
        self.publish_confirm_dialog(ctx);
        self.publish_takeover_dialog(ctx);
        self.publish_no_notes_dialog(ctx);
        self.publish_personal_dialog(ctx);
    }

    /// The question of SEC-030: publish to this address? Asked once per address and branch.
    fn publish_confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some((url, branch)) = self.publishing.confirm.clone() else { return };
        let mut answer = None;
        let resp = crate::dialog::Dialog::new("site-confirm-target", "Publish to this address?").width(480.0).show(ctx, |ui| {
            crate::theme::paragraph(ui, publish::unconfirmed_words(&url, &branch));
            crate::theme::paragraph(ui, "Publishing sends the site, the notes you chose as web pages, there. Only continue if the address is yours.");
            ui.horizontal(|ui| {
                if ui.button(egui::RichText::new("Publish there").strong()).clicked() {
                    answer = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    answer = Some(false);
                }
            });
        });
        if answer.is_none() && resp.should_close() {
            answer = Some(false);
        }
        match answer {
            Some(true) => {
                let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
                match publish::confirm_target(&root, &self.publish_base(), &url, &branch) {
                    Ok(()) => {
                        self.publishing.confirm = None;
                        self.start_publish(Default::default());
                    }
                    // the question stays, so the person can say yes again (the files may be busy)
                    Err(e) => self.toast(e),
                }
            }
            Some(false) => {
                self.publishing.confirm = None;
            }
            None => {}
        }
    }

    fn publish_done(&mut self, root: &std::path::Path, r: Outcome) {
        if self.vault.as_ref().map(|v| v.root.as_path()) != Some(root) {
            return; // another vault was opened meanwhile
        }
        match r {
            Ok(done) => {
                // the address of the site as the person set it: it is checked like a link of a note when it opens
                let address = self.vdata.settings.publish.site_address.trim().to_string();
                let mut message = crate::messages::Message::new(done.summary.line());
                if !address.is_empty() {
                    message = message.link(crate::i18n::tr("message-open-site"), crate::messages::Target::Web(address));
                }
                self.say(message);
                if let Some(key) = self.publish_key() {
                    self.publishing.target = Some((key, Ok(Some(Last { meta: done.meta.clone(), this_vault: true }))));
                }
                self.publishing.last = Some((now_hhmm(), Ok(done.summary)));
            }
            Err(Failure::Takeover(t)) => self.publishing.takeover = Some(t),
            Err(Failure::NoNotes(n)) => self.publishing.no_notes = Some(n),
            Err(Failure::Personal(found)) => self.publishing.personal = Some(found),
            Err(Failure::Cancelled) => {
                self.publishing.last = Some((now_hhmm(), Err(Failure::Cancelled.words())));
            }
            Err(Failure::Error(e)) => {
                self.toast(format!("Publishing failed: {}", self.publish_problem(&e).map_or(e.clone(), |p| p.words())));
                self.publishing.last = Some((now_hhmm(), Err(e)));
            }
        }
    }

    /// The question of SITE-074: another vault published to the target (or nobody did), and publishing replaces it.
    fn publish_takeover_dialog(&mut self, ctx: &egui::Context) {
        let Some(t) = self.publishing.takeover.clone() else { return };
        let mut answer = None;
        let resp = crate::dialog::Dialog::new("site-takeover", "Replace what is published there?").width(480.0).show(ctx, |ui| {
            crate::theme::paragraph(ui, t.words());
            crate::theme::paragraph(ui, "The branch is replaced by one snapshot of this vault. What it held before is gone from the branch.");
            ui.horizontal(|ui| {
                if ui.button(egui::RichText::new("Replace it").strong()).clicked() {
                    answer = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    answer = Some(false);
                }
            });
        });
        if answer.is_none() && resp.should_close() {
            answer = Some(false);
        }
        match answer {
            Some(true) => self.start_publish(Said { take_over: true, ..Default::default() }),
            Some(false) => {
                self.publishing.takeover = None;
            }
            None => {}
        }
    }

    /// The question of SITE-109: the site has no note, and publishing replaces the one that is there.
    fn publish_no_notes_dialog(&mut self, ctx: &egui::Context) {
        let Some(n) = self.publishing.no_notes.clone() else { return };
        let mut answer = None;
        let resp = crate::dialog::Dialog::new("site-no-notes", "Publish a site without notes?").width(480.0).show(ctx, |ui| {
            crate::theme::paragraph(ui, n.words());
            ui.horizontal(|ui| {
                if ui.button("Publish without notes").clicked() {
                    answer = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    answer = Some(false);
                }
            });
        });
        if answer.is_none() && resp.should_close() {
            answer = Some(false);
        }
        match answer {
            Some(true) => self.start_publish(Said { take_over: n.take_over, without_notes: true }),
            Some(false) => self.publishing.no_notes = None,
            None => {}
        }
    }

    /// The question is on screen: the keyboard belongs to it.
    pub(crate) fn publish_ask_shown(&self) -> bool {
        self.publishing.takeover.is_some() || self.publishing.no_notes.is_some() || self.publishing.confirm.is_some() || self.publishing.personal.is_some()
    }
}
