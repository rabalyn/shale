//! Taking deleted chat messages out of the history, in the window (CHAT-446…CHAT-449, #828, ADR-0047). A deletion
//! queues itself when the archive handles it (`chat::archive::purge`); this module runs the queue in the background:
//! the history that never left the device without asking, in a batch (at most once an hour, or at once on request),
//! and the history a remote has only when the person turned that on **and** says yes to this run.

use super::ShaleApp;
use crate::busy::{self, Key};
use crate::git::purge::{self, Assessment, Consent, Outcome};
use crate::git::{history, Git, Options, TreeLock};
use crate::gitsync;
use eframe::egui;
use std::path::Path;
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

pub(crate) const PURGE: Key = Key::new("history-purge");

/// The queue is run at most this often (CHAT-447), unless the person asks.
const EVERY_SECS: i64 = 3600;

/// How often a frame looks at the queue.
const LOOK: Duration = Duration::from_secs(30);

/// What the window keeps of the purge of the history.
#[derive(Default)]
pub struct PurgeState {
    job: Option<busy::Job<Result<Outcome, String>>>,
    /// The synced history holds deleted messages and the person is asked whether to rewrite it (CHAT-448).
    pub(crate) ask: Option<Assessment>,
    /// How many deletions wait for their purge of the history (the settings say it).
    pub(crate) waiting: usize,
    /// "Purge now" was clicked.
    pub(crate) now: bool,
    /// What the last run found, for the settings.
    pub(crate) status: Option<String>,
    looked: Option<Instant>,
    /// The person was told that the queue was set aside as damaged.
    damaged_told: bool,
    /// The paths that cannot be searched, as the last toast named them: the same paths are not told again every hour (#1483).
    refused_told: Vec<String>,
}

impl PurgeState {
    pub fn running(&self) -> bool {
        self.job.is_some()
    }
}

/// What the report says of earlier versions that were left as they are because their check line could not be read for sure.
fn unclear_words(versions: &[(String, usize)]) -> String {
    let parts: Vec<String> = versions.iter().map(|(note, n)| format!("{n} earlier version(s) of “{note}”")).collect();
    format!("{} could not be read for sure and may still hold the text of a deleted message", parts.join(", "))
}

/// What the report says of paths of deleted messages that cannot be searched in the history: they are not forgotten, the deletions stay queued.
fn refused_words(paths: &[String]) -> String {
    format!("{} path(s) of deleted chat messages cannot be searched in the history, so those deletions stay queued and the history is not known to be clean of them: {}", paths.len(), paths.join(", "))
}

/// Is the run over (what it found is settled), or must the deletions be tried again?
fn settled(o: &Outcome) -> bool {
    match o {
        Outcome::Clean | Outcome::Unclear(_) | Outcome::Purged { .. } => true,
        Outcome::Refused { rest, .. } => settled(rest),
        Outcome::NeedsConsent(_) | Outcome::Incomplete { .. } => false,
    }
}

/// The background job: look through the history for the deletions of the queue and purge it. With `confirmed` the
/// person said yes to rewriting what a remote has: the repository is synced first, so the rewrite starts from what the
/// remote has, and pushed with a lease on that.
pub(crate) fn run_job(git: &Git, root: &Path, history_root: &Path, opts: &Options, tree: &TreeLock, confirmed: bool) -> Result<Outcome, String> {
    let Some(dir) = purge::existing_store(root) else { return Ok(Outcome::Clean) };
    // a queue that cannot be read is an error, not an empty queue
    let reds = purge::pending_checked(&dir)?;
    if reds.is_empty() {
        return Ok(Outcome::Clean);
    }
    let repo = history::locate(git, root, history_root)?;
    if confirmed {
        gitsync::sync(git, root, opts, tree)?;
    }
    let consent = match (confirmed, purge::assess(&repo, &reds)?.tip) {
        (true, Some(tip)) => Consent::Given { tip },
        _ => Consent::No,
    };
    let result = purge::run(&repo, opts, tree, &reds, &consent);
    let now = crate::time::now();
    // a run that found nothing or purged is done; one that asks or failed is tried again in an hour. A deletion with a path that cannot be searched is not done: it stays
    // queued (#1483)
    let usable: Vec<purge::Redaction> = reds.iter().filter(|r| purge::refused(root, r).is_empty()).cloned().collect();
    let _ = match &result {
        Ok(o) if settled(o) => purge::done(&dir, &usable, now),
        _ => purge::done(&dir, &[], now),
    };
    result
}

impl ShaleApp {
    /// Every frame: collect a finished purge, ask about the synced history, start the queue when it is due.
    pub(crate) fn purge_tick(&mut self, ctx: &egui::Context) {
        if self.purge_collect(ctx) {
            return;
        }
        if self.sync.purge.ask.is_some() {
            return self.purge_dialog(ctx);
        }
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        let asked = std::mem::take(&mut self.sync.purge.now);
        if !asked && self.sync.purge.looked.is_some_and(|t| t.elapsed() < LOOK) {
            return;
        }
        self.sync.purge.looked = Some(Instant::now());
        let Some(dir) = purge::existing_store(&root) else { return };
        // a queue that cannot be read is no empty queue: the purges it names may still be due, and nothing says that the history is clean
        let queue = purge::pending_checked(&dir);
        if let Err(e) = &queue {
            self.sync.purge.status = Some(format!("{e}: the purges it names may still be due"));
        } else if !self.sync.purge.damaged_told && !purge::damaged(&dir).is_empty() {
            self.sync.purge.damaged_told = true;
            let at = purge::damaged(&dir).first().map(|p| p.display().to_string()).unwrap_or_default();
            let msg = format!("The queue of deleted messages was damaged and was set aside as {at}: the purges named in it may still be due");
            self.sync.purge.status = Some(msg.clone());
            self.toast(msg);
        }
        let waiting = queue.map(|q| q.len()).unwrap_or(0);
        self.sync.purge.waiting = waiting;
        let due = asked || crate::time::now() - purge::last_run(&dir) >= EVERY_SECS;
        if waiting == 0 || !due || self.sync.running() || self.sync.lfs_job_running() || self.history.busy() || self.git_version().is_none() {
            ctx.request_repaint_after(LOOK);
            return;
        }
        self.purge_start(false);
    }

    /// Start a run in the background. False: nothing started.
    pub(crate) fn purge_start(&mut self, confirmed: bool) -> bool {
        let Some((git, root, history_root, opts)) = self.history_job_data() else { return false };
        let tree = self.sync.tree.clone();
        let ctx = self.ctx.clone();
        let job = self.busy.spawn(
            PURGE,
            "Removing deleted chat messages from the history…",
            move || run_job(&git, &root, &history_root, &opts, &tree, confirmed),
            move || {
                if let Some(c) = ctx {
                    c.request_repaint();
                }
            },
        );
        self.sync.purge.job = job;
        self.sync.purge.job.is_some()
    }

    /// A finished run: say what happened. True while a run goes on or has just ended.
    fn purge_collect(&mut self, ctx: &egui::Context) -> bool {
        let Some(job) = &self.sync.purge.job else { return false };
        let r = match job.try_recv() {
            Ok(r) => r.unwrap_or_else(|_| Err("the purge stopped with an internal error".into())),
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(200));
                return true;
            }
            Err(TryRecvError::Disconnected) => Err("the purge stopped unexpectedly".into()),
        };
        self.sync.purge.job = None;
        self.sync.purge.looked = None;
        // paths that cannot be searched are said besides what the run found (the toast only when they are other than the ones the last toast named)
        let (r, refused) = match r {
            Ok(Outcome::Refused { paths, rest }) => (Ok(*rest), paths),
            other => (other, vec![]),
        };
        let extra = (!refused.is_empty()).then(|| refused_words(&refused));
        let news = refused != self.sync.purge.refused_told;
        self.sync.purge.refused_told = refused;
        match r {
            Ok(Outcome::Clean) => {
                let words: Vec<String> = self.waiting_for_answer().into_iter().chain(extra.clone()).collect();
                self.sync.purge.status = (!words.is_empty()).then(|| words.join(". "));
                if let (true, Some(e)) = (news, &extra) {
                    self.toast(e.clone());
                }
            }
            Ok(Outcome::Incomplete { left }) => {
                // a fresh look at every ref still finds a deleted block: it is not clean, and the deletions stay queued
                let msg = format!("{left} commit(s) still hold text of a deleted chat message after the rewrite; it stays queued and is tried again");
                self.sync.purge.status = Some(msg.clone());
                self.toast(msg);
            }
            Ok(Outcome::Unclear(versions)) => {
                let msg = format!("{}{}{}", unclear_words(&versions), self.waiting_for_answer().map(|w| format!(". {w}")).unwrap_or_default(), extra.as_ref().map(|e| format!(". {e}")).unwrap_or_default());
                self.sync.purge.status = Some(msg.clone());
                self.toast(msg);
            }
            Ok(Outcome::Purged { pushed, stashes, unclear, note, .. }) => {
                let mut msg = if pushed { "Removed deleted chat messages from the synced history and pushed it; your other devices follow when they sync" } else { "Removed deleted chat messages from the file history" }.to_string();
                if stashes > 0 {
                    // a stash is not rewritten and is not touched either (SYNC-125, CHAT-450)
                    msg.push_str(&format!(". {stashes} git stash(es) of the vault still hold the deleted text: drop them with git stash drop when you no longer need them"));
                }
                // versions that could not be read for sure are said, not hidden: they are not rewritten and may still hold the text
                if !unclear.is_empty() {
                    msg.push_str(&format!(". {}", unclear_words(&unclear)));
                }
                // a message whose question is not answered is not said to be gone: its text below it may be the sender's (OWN-016)
                if let Some(w) = self.waiting_for_answer() {
                    msg.push_str(&format!(". {w}"));
                }
                if let Some(why) = note {
                    // the rewrite is done and pushed; what could not be written is only the note of the tip taken in (SYNC-128)
                    msg.push_str(&format!(". The rewrite is done, but a note of this device could not be kept ({why}); the next sync starts from the tip it finds"));
                }
                if let Some(e) = &extra {
                    msg.push_str(&format!(". {e}"));
                }
                let msg = msg.as_str();
                self.sync.purge.status = Some(msg.into());
                self.toast(msg);
                self.sync.last_start = None;
            }
            Ok(Outcome::NeedsConsent(a)) if self.cfg.chat_purge_synced => self.sync.purge.ask = Some(a),
            Ok(Outcome::NeedsConsent(a)) => {
                self.sync.purge.status = Some(format!("{} commit(s) of the synced history still hold deleted chat messages (rewriting it is off)", a.commits));
            }
            // (the paths were taken off above; a run never wraps a wrapper)
            Ok(Outcome::Refused { paths, .. }) => self.sync.purge.status = Some(refused_words(&paths)),
            Err(e) => {
                self.sync.purge.status = Some(format!("Could not remove deleted chat messages from the history: {e}"));
                self.toast(format!("Could not remove deleted chat messages from the history: {e}"));
            }
        }
        true
    }

    /// What the report says of the deleted messages whose question about the person's text below them is not answered: they wait for the answer, and the history is not
    /// said to be clean of them (OWN-016).
    fn waiting_for_answer(&self) -> Option<String> {
        let dir = self.vault.as_ref().and_then(|v| purge::existing_store(&v.root))?;
        match crate::chat::archive::questions::waiting_count(&dir) {
            None => Some("The record of the questions about deleted messages cannot be read: messages may wait for your answer, and the history is not known to be clean".into()),
            Some(n) => (n > 0).then(|| format!("{n} deleted message(s) wait for your answer about your text below them: the history is not clean of it yet")),
        }
    }

    /// The question before each rewrite of the synced history (CHAT-448): what is rewritten, where it is pushed, what
    /// it cannot reach.
    fn purge_dialog(&mut self, ctx: &egui::Context) {
        let Some(a) = self.sync.purge.ask.clone() else { return };
        let mut yes = false;
        let resp = crate::dialog::Dialog::new("purge-synced-history", "Remove deleted chat messages from the synced history?").width(520.0).show(ctx, |ui| {
            crate::theme::paragraph(ui, format!("{} commit(s) that other devices and the server already have hold the text or the files of deleted chat messages.", a.commits));
            let to = a.remote.clone().unwrap_or_else(|| "the remote".into());
            crate::theme::paragraph(ui, format!("Shale rewrites them and replaces the branch “{}” on {to} (a force push that is made only while the remote still is as it was a moment ago). Every commit after the first rewritten one gets a new id. Your other devices rewrite their copy the next time they sync; what they have not synced yet is kept.", a.branch));
            crate::theme::hint(ui, purge::LIMITS);
            ui.horizontal(|ui| {
                if ui.button(egui::RichText::new("Rewrite and push").strong()).clicked() {
                    yes = true;
                }
                if ui.button("Not now").clicked() {
                    self.sync.purge.ask = None;
                }
            });
        });
        if yes {
            self.sync.purge.ask = None;
            self.purge_start(true);
        } else if resp.should_close() {
            self.sync.purge.ask = None;
        }
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::test_app;
    use crate::git::history::{Reason, Request};
    use crate::git::purge::{Outcome, Redaction};
    use std::ffi::OsString;
    use std::path::PathBuf;

    const NOTE: &str = "Chat/ada-x/Dev/2026-11/Dev 2026-11-27.md";
    const EVENT: &str = "$secret:x";

    fn hermetic() -> Git {
        let nul = if cfg!(windows) { "NUL" } else { "/dev/null" };
        let env = [
            ("GIT_CONFIG_GLOBAL", nul),
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_CONFIG_COUNT", "2"),
            ("GIT_CONFIG_KEY_0", "init.defaultBranch"),
            ("GIT_CONFIG_VALUE_0", "main"),
            ("GIT_CONFIG_KEY_1", "core.autocrlf"),
            ("GIT_CONFIG_VALUE_1", "false"),
        ];
        Git { program: "git".into(), env: env.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))).collect() }
    }

    fn note(secret: bool) -> String {
        let head = "---\ntype: chat-archive\nnetwork: matrix\naccount: \"@ada:x\"\nroom-id: \"!r:x\"\ndate: 2026-11-27\n---\n\n# Dev\n\n#### 09:12 · ada:x\n\n*@ada:x*\n\nhello ^m-0000000000000001\n";
        let body = if secret { "The password is hunter2" } else { "fine" };
        format!("{head}\n*09:13*\n\n{body} ^{}\n", crate::chat::archive::render::anchor(EVENT))
    }

    fn red() -> Redaction {
        Redaction { note: NOTE.into(), event_id: EVENT.into(), also: vec![], files: vec![], blocks_of: None, blocks: vec![], answered: 0 }
    }

    fn wait(app: &mut ShaleApp, ctx: &egui::Context) {
        let end = Instant::now() + Duration::from_secs(30);
        while app.sync.purge.running() {
            assert!(Instant::now() < end, "the purge ends");
            std::thread::sleep(Duration::from_millis(10));
            app.purge_tick(ctx);
        }
    }

    // spec: CHAT-443
    #[test]
    fn chat_443_the_options_of_a_sync_and_a_snapshot_carry_the_holding_window_of_the_settings() {
        let (mut app, _d) = test_app("purge-holding");
        let h = app.sync_options().holding.expect("held by default");
        assert_eq!((h.folders, h.window), (vec![std::path::PathBuf::from("addons/Chat")], Duration::from_secs(24 * 3600)));
        app.cfg.chat_hold_hours = 0;
        assert!(app.sync_options().holding.is_some_and(|h| h.window.is_zero()), "0 hours: nothing is held");
        app.cfg.chat_hold_hours = 48;
        app.cfg.chat_archive_folder = "Archive/Chat".into();
        let h = app.sync_options().holding.unwrap();
        assert_eq!((h.folders, h.window), (vec![std::path::Path::new("addons").join("Archive").join("Chat")], Duration::from_secs(48 * 3600)));
        app.cfg.chat_archive_folder = "../outside".into();
        assert!(app.sync_options().holding.is_none(), "a folder that is no folder of the vault holds nothing");
    }

    // spec: CHAT-447
    #[test]
    fn chat_447_the_queue_runs_in_the_background_when_it_is_due_and_at_once_on_request() {
        let (mut app, d) = test_app("purge-queue");
        app.sync.git = hermetic();
        app.cfg.chat_hold_hours = 0; // the note is young: with the window it would not reach the history at all
        let ctx = egui::Context::default();
        let root = d.to_path_buf();
        let (git, history_root) = (app.sync.git.clone(), app.usage.places.history.clone());
        let repo = history::locate(&git, &root, &history_root).unwrap();
        history::ensure(&repo).unwrap();
        for text in [note(false), note(true)] {
            std::fs::create_dir_all(root.join(NOTE).parent().unwrap()).unwrap();
            std::fs::write(root.join(NOTE), text).unwrap();
            history::snapshot(&repo, &app.sync_options(), &Request::new(Reason::Save, vec![PathBuf::from(NOTE)]), &app.sync.tree, Duration::from_secs(5)).unwrap();
        }
        let holds = |repo: &history::Repo| repo.run_for_test(&["cat-file", "--batch-all-objects", "--batch"]).contains("hunter2");
        assert!(holds(&repo));
        let dir = purge::store_dir(&root).unwrap();
        // nothing queued: nothing runs
        app.purge_tick(&ctx);
        assert!(!app.sync.purge.running() && app.sync.purge.waiting == 0);
        // a deletion is queued: it is due (never run), so the next look starts it in the background
        purge::queue(&dir, red()).unwrap();
        app.sync.purge.looked = None;
        app.purge_tick(&ctx);
        assert!(app.sync.purge.running(), "started");
        wait(&mut app, &ctx);
        assert!(!holds(&repo), "the text is out of the file history");
        assert!(purge::pending(&dir).is_empty() && purge::last_run(&dir) > 0);
        assert_eq!(app.sync.purge.status.as_deref(), Some("Removed deleted chat messages from the file history"));
        // the next one is batched: not due within the hour, run when asked
        purge::queue(&dir, Redaction { event_id: "$other:x".into(), ..red() }).unwrap();
        app.purge_tick(&ctx);
        assert!(!app.sync.purge.running() && app.sync.purge.waiting == 1, "a second look finds it, but it is not due");
        app.sync.purge.now = true;
        app.purge_tick(&ctx);
        assert!(app.sync.purge.running(), "on request");
        wait(&mut app, &ctx);
        assert!(purge::pending(&dir).is_empty());
        assert_eq!(app.sync.purge.status, None, "nothing was found in the history: nothing to say");
        // a sync, a history job or a missing git hold it back
        purge::queue(&dir, red()).unwrap();
        app.sync.purge.now = true;
        app.sync.git = Git { program: "git-that-is-not-installed".into(), env: vec![] };
        app.sync.forget_git_version();
        app.purge_tick(&ctx);
        assert!(!app.sync.purge.running(), "git is missing");
    }

    // spec: CHAT-563, CHAT-447
    #[test]
    fn chat_563_a_deletion_with_a_path_that_cannot_be_searched_stays_queued_is_said_and_toasted_once() {
        let (mut app, d) = test_app("purge-refused");
        app.sync.git = hermetic();
        app.cfg.chat_hold_hours = 0;
        let ctx = egui::Context::default();
        let root = d.to_path_buf();
        let (git, history_root) = (app.sync.git.clone(), app.usage.places.history.clone());
        let repo = history::locate(&git, &root, &history_root).unwrap();
        history::ensure(&repo).unwrap();
        for text in [note(false), note(true)] {
            std::fs::create_dir_all(root.join(NOTE).parent().unwrap()).unwrap();
            std::fs::write(root.join(NOTE), text).unwrap();
            history::snapshot(&repo, &app.sync_options(), &Request::new(Reason::Save, vec![PathBuf::from(NOTE)]), &app.sync.tree, Duration::from_secs(5)).unwrap();
        }
        let dir = purge::store_dir(&root).unwrap();
        // one deletion names a file outside every folder a redaction may remove from, the other is in order
        let refused = Redaction { files: vec!["Notes/outside.png".into()], ..red() };
        purge::queue(&dir, refused.clone()).unwrap();
        purge::queue(&dir, Redaction { event_id: "$other:x".into(), ..red() }).unwrap();
        let toasts = |app: &ShaleApp| app.toasts.iter().filter(|(t, _)| t.contains("Notes/outside.png")).count();
        let finish = |app: &mut ShaleApp| {
            let out = run_job(&git, &root, &history_root, &app.sync_options(), &app.sync.tree, false);
            let at = out.clone();
            app.sync.purge.job = app.busy.spawn(PURGE, "test", move || at, || {});
            wait(app, &ctx);
            out.unwrap()
        };
        let out = finish(&mut app);
        // the break: in `run_job` pass every deletion of the run to `done` (the deletion with the refused path is forgotten), or in `purge::run` return `Purged` or `Clean` without the refused paths
        assert!(matches!(&out, Outcome::Refused { paths, rest } if paths == &["Notes/outside.png".to_string()] && matches!(**rest, Outcome::Purged { .. })), "{out:?}");
        assert_eq!(purge::pending(&dir), vec![refused.clone()], "only the deletion with the refused path stays");
        assert!(app.sync.purge.status.as_deref().is_some_and(|s| s.contains("Notes/outside.png") && s.contains("stay queued")), "{:?}", app.sync.purge.status);
        assert_eq!(toasts(&app), 1);
        // the next run finds nothing more, is not "clean", and does not toast the same path again
        let out = finish(&mut app);
        assert!(matches!(&out, Outcome::Refused { rest, .. } if **rest == Outcome::Clean), "{out:?}");
        assert_eq!(purge::pending(&dir), vec![refused]);
        assert!(app.sync.purge.status.as_deref().is_some_and(|s| s.contains("Notes/outside.png")));
        assert_eq!(toasts(&app), 1, "told once");
    }

    // spec: CHAT-448
    #[test]
    fn chat_448_what_a_remote_has_is_asked_about_only_when_the_setting_is_on_and_a_failure_is_told() {
        let (mut app, _d) = test_app("purge-ask");
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let a = Assessment { commits: 3, pushed: true, branch: "main".into(), remote: Some("https://example.test/vault.git".into()), tip: Some("abc".into()), unclear: vec![] };
        let finish = |app: &mut ShaleApp, r: Result<Outcome, String>| {
            app.sync.purge.job = app.busy.spawn(PURGE, "test", move || r, || {});
            wait(app, &ctx);
            app.purge_collect(&ctx);
        };
        // off (the default): said in the settings, not asked
        assert!(!app.cfg.chat_purge_synced);
        finish(&mut app, Ok(Outcome::NeedsConsent(a.clone())));
        assert!(app.sync.purge.ask.is_none());
        assert!(app.sync.purge.status.as_deref().is_some_and(|s| s.contains("3 commit(s)") && s.contains("rewriting it is off")), "{:?}", app.sync.purge.status);
        // on: asked, once for the run
        app.cfg.chat_purge_synced = true;
        finish(&mut app, Ok(Outcome::NeedsConsent(a.clone())));
        assert_eq!(app.sync.purge.ask.as_ref(), Some(&a));
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(900.0, 700.0))), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| app.purge_tick(ui.ctx()));
        out.textures_delta.clear();
        assert!(app.sync.purge.ask.is_some(), "the question stays until it is answered");
        // a failure is told
        app.sync.purge.ask = None;
        finish(&mut app, Err("the remote moved".into()));
        assert!(app.sync.purge.status.as_deref().is_some_and(|s| s.contains("the remote moved")));
        // a pushed purge says so
        finish(&mut app, Ok(Outcome::Purged { commits: 2, pushed: true, stashes: 0, unclear: vec![], note: None }));
        assert!(app.sync.purge.status.as_deref().is_some_and(|s| s.contains("synced history")));
    }
}
