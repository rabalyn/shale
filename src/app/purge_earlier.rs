//! The one-time new search of the history for chat messages that were deleted earlier, in the window (CHAT-576, #1483, CHAT-446, CHAT-448). Once per vault and device, in the
//! background, at a quiet moment after the window has been open for a while; one question before anything is changed; a yes cleans exactly the set that was shown. The pure parts
//! (state, set, digest, words) are `git::purge::{earlier, earlier_state, earlier_words}`; this is the window code: when to start, the jobs, the question, the result.

use super::purge::{held_left_words, left_words, settled, unclear_words};
use super::ShaleApp;
use crate::busy::{self, Cancel, Key};
use crate::git::purge::earlier::{self, Asked, Asking, Candidates, Expect, Found};
use crate::git::purge::earlier_state::{self, Phase, State, When};
use crate::git::purge::{self, earlier_disk, earlier_words, Consent, Outcome, Remain};
use crate::git::{history, Git, Options, TreeLock};
use crate::gitsync;
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::mpsc::TryRecvError;
use std::time::Duration;

pub(crate) const EARLIER: Key = Key::new("history-earlier");

/// What a job of the search came to.
pub(crate) enum Step {
    /// the search ran to its end
    Looked(Found),
    /// the set was not the one that was asked about: nothing was changed, this is the set now
    Differs(Found),
    /// the set that was asked about was run
    Cleaned(Outcome),
}

/// What a job needs of the window: the git program, the vault, the folder of the history and the options of a sync (`history_job_data`).
type Data = (Git, PathBuf, PathBuf, Options);

/// What the running job is for.
enum Task {
    Look,
    /// the set that was shown
    Clean(Found),
}

/// What the window keeps of the search.
#[derive(Default)]
pub struct EarlierState {
    job: Option<busy::Job<Result<Step, String>>>,
    task: Option<Task>,
    /// The question: what the search found, until it is answered.
    pub(crate) question: Option<Found>,
    /// The set that the person said yes to and whose synced history waits for the second question (CHAT-448).
    pub(crate) synced: Option<Found>,
    /// The line of the settings and whether its button searches again.
    pub(crate) line: Option<String>,
    pub(crate) again: bool,
    /// The button of the settings was clicked.
    pub(crate) search_now: bool,
    /// The vault and when the window first looked at it (seconds since 1970): the search waits until the window has been open for a while.
    opened: Option<(PathBuf, i64)>,
    /// When a search was last started in this window (a folder that cannot be written does not keep the pace).
    started: Option<i64>,
    /// The vault that has no saved chat note and no folder of the device: nothing to write and nothing to do in this window.
    nothing_here: Option<PathBuf>,
    last_error: Option<String>,
}

impl EarlierState {
    pub fn running(&self) -> bool {
        self.job.is_some()
    }
}

/// The notes of the disk without the messages that wait in the queue (they are not asked about twice).
fn disk(root: &Path, cancel: &Cancel) -> Result<Candidates, String> {
    earlier_disk::on_disk_except(root, cancel, &earlier_disk::queued_in(root)?)
}

/// The search for the messages of the notes on the disk (a vault with none needs no history).
fn look_job(git: &Git, root: &Path, history_root: &Path, cancel: &Cancel) -> Result<Found, String> {
    let cands = disk(root, cancel)?;
    if cands.marks() == 0 {
        return Ok(Found::of(&cands));
    }
    let repo = history::locate(git, root, history_root)?;
    earlier::look(&repo, &cands, cancel)
}

/// The yes: the set that was asked about is made again, in full, and compared; then **only the messages that were shown** are run (`purge::run_asked`), also under the lock before the
/// refs move, so a mark that no version holds the text of never reaches the marker or another device. With `confirmed` the person said yes to the synced history too (CHAT-448): it is
/// synced first, so the rewrite starts from what the remote has, and pushed with a lease. A set that is another one changes nothing and is asked about anew.
fn clean_job(data: &Data, tree: &TreeLock, asked: Asked, confirmed: bool, cancel: &Cancel) -> Result<Step, String> {
    let (git, root, history_root, opts) = data;
    let repo = history::locate(git, root, history_root)?;
    if confirmed {
        gitsync::sync(git, root, opts, tree)?;
    }
    let cands = disk(root, cancel)?;
    let full = earlier::look(&repo, &cands, cancel)?;
    if full.asked != asked {
        return Ok(Step::Differs(full));
    }
    let reds = cands.only(&asked.touched).redactions();
    let consent = match confirmed.then(|| purge::assess(&repo, &reds)).transpose()?.and_then(|a| a.tip) {
        Some(tip) => Consent::Given { tip },
        None => Consent::No,
    };
    let fresh = || -> Result<_, String> { Ok(disk(root, cancel)?.pairs()) };
    let expect = Expect { asked: asked.clone(), fresh: &fresh };
    match purge::run_asked(&repo, opts, tree, &reds, &consent, cancel, &expect)? {
        Asking::Different => {
            let now = earlier::look(&repo, &disk(root, cancel)?, cancel)?;
            if now.asked != asked {
                return Ok(Step::Differs(now));
            }
            // the full set is the one that was shown, and the messages of it alone make another set: nothing was changed, and it is said (never asked again in a loop)
            Err("the messages that were shown could not be cleaned on their own: the set that the other marks leave is not the one that was asked about; nothing was changed".into())
        }
        Asking::Ran(out) => {
            // the remains that the full look found for the marks that were not run (they were named in the question) are said too, once (`merge_remains` keeps the larger count)
            let out = with_remains(out, &full.remains);
            // what was left is in the lasting report before the note that held it goes (CHAT-571)
            if settled(&out) {
                if let Outcome::Left { paths, remains, .. } = &out {
                    let dir = purge::store_dir(root)?;
                    purge::write_report(&dir, remains, paths, crate::time::now()).map_err(|e| format!("the report of what could not be cleaned could not be kept ({e})"))?;
                }
                let _ = purge::release_note(&repo);
            }
            Ok(Step::Cleaned(out))
        }
    }
}

/// `out` with `more` merged into its remains; a run that ended as plain `Clean`, `Unclear` or `Purged` becomes `Left` with them. Other outcomes (a question, a stop) are not changed.
fn with_remains(out: Outcome, more: &[Remain]) -> Outcome {
    if more.is_empty() {
        return out;
    }
    match out {
        Outcome::Left { paths, mut remains, rest } => {
            purge::merge_remains(&mut remains, more);
            Outcome::Left { paths, remains, rest }
        }
        rest @ (Outcome::Clean | Outcome::Unclear(_) | Outcome::Purged { .. }) => {
            let mut remains = vec![];
            purge::merge_remains(&mut remains, more);
            Outcome::Left { paths: vec![], remains, rest: Box::new(rest) }
        }
        other => other,
    }
}

impl ShaleApp {
    /// A look at a quiet moment (no run of the queue is due or going on, no note of a stopped run, no sync, no LFS job, no snapshot): shows the state in the settings and starts the search when it is due.
    pub(crate) fn earlier_tick(&mut self, root: &Path, quiet: bool) {
        let now = crate::time::now();
        let opened = match &self.sync.purge.earlier.opened {
            Some((r, at)) if r == root => *at,
            _ => {
                self.sync.purge.earlier.opened = Some((root.to_path_buf(), now));
                now
            }
        };
        let search_now = std::mem::take(&mut self.sync.purge.earlier.search_now);
        let e = &mut self.sync.purge.earlier;
        if e.nothing_here.as_deref() == Some(root) && !search_now {
            return;
        }
        let state = purge::existing_store(root).map(|d| earlier_state::read(&d)).unwrap_or_default();
        e.line = earlier_words::settings(&state);
        e.again = earlier_words::can_search_again(&state);
        let when = When { phase: state.phase, last_try: state.last_try, started_here: e.started, now, open_secs: now - opened, quiet: quiet && e.job.is_none() && e.question.is_none(), asked: search_now };
        if earlier_state::start_wanted(&when) {
            self.earlier_start_look(&state, now);
        }
    }

    /// Start the search in the background; the time of the try is written first, so that a search that is cut off or fails keeps the hourly pace.
    fn earlier_start_look(&mut self, state: &State, now: i64) {
        let Some((git, root, history_root, _)) = self.history_job_data() else { return };
        if let Some(dir) = purge::existing_store(&root) {
            // (a folder that cannot be written is told when something is found; the window keeps the pace itself)
            let _ = earlier_state::write(&dir, &State { last_try: now, ..state.clone() });
        }
        let ctx = self.ctx.clone();
        let job = self.busy.spawn_cancellable(
            EARLIER,
            "Looking through the history for chat messages that were deleted earlier…",
            move |cancel| look_job(&git, &root, &history_root, cancel).map(Step::Looked),
            move || {
                if let Some(c) = ctx {
                    c.request_repaint();
                }
            },
        );
        let e = &mut self.sync.purge.earlier;
        e.started = Some(now);
        e.task = job.as_ref().map(|_| Task::Look);
        e.job = job;
    }

    /// The yes to the question: run the set that was shown. With `confirmed` the synced history is rewritten too.
    fn earlier_clean(&mut self, found: Found, confirmed: bool) {
        let Some(data) = self.history_job_data() else { return };
        let tree = self.sync.tree.clone();
        let (ctx, asked) = (self.ctx.clone(), found.asked.clone());
        let job = self.busy.spawn_cancellable(
            EARLIER,
            "Removing deleted chat messages from the history…",
            move |cancel| clean_job(&data, &tree, asked, confirmed, cancel),
            move || {
                if let Some(c) = ctx {
                    c.request_repaint();
                }
            },
        );
        let e = &mut self.sync.purge.earlier;
        e.task = job.as_ref().map(|_| Task::Clean(found));
        e.job = job;
    }

    /// A finished job: say what happened. True while a job runs or has just ended.
    pub(crate) fn earlier_collect(&mut self, ctx: &egui::Context) -> bool {
        let Some(job) = &self.sync.purge.earlier.job else { return false };
        let r = match job.try_recv() {
            Ok(r) => r.unwrap_or_else(|_| Err("the search stopped with an internal error".into())),
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(200));
                return true;
            }
            Err(TryRecvError::Disconnected) => Err("the search stopped unexpectedly".into()),
        };
        let task = {
            let e = &mut self.sync.purge.earlier;
            e.job = None;
            e.task.take()
        };
        self.sync.purge.look_soon();
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return true };
        match (r, task) {
            (Ok(Step::Looked(found)), _) => self.earlier_found(&root, found, false),
            (Ok(Step::Differs(found)), _) => self.earlier_found(&root, found, true),
            (Ok(Step::Cleaned(out)), Some(Task::Clean(found))) => self.earlier_cleaned(&root, found, out),
            (Ok(Step::Cleaned(_)), _) => {}
            (Err(e), _) if earlier::is_stopped(&e) => self.sync.purge.status = Some("The search of the history for messages deleted earlier was stopped; nothing was changed and it is tried again later".into()),
            (Err(e), _) => {
                let msg = format!("Could not search the history for chat messages that were deleted earlier, or clean it: {e}");
                self.sync.purge.status = Some(msg.clone());
                // the same error is told once, not at every try
                if self.sync.purge.earlier.last_error.as_deref() != Some(msg.as_str()) {
                    self.sync.purge.earlier.last_error = Some(msg.clone());
                    self.toast(msg);
                }
            }
        }
        true
    }

    /// Keep the state on the disk of the device; a failure is said, and the window goes on from its own memory.
    fn earlier_keep(&mut self, root: &Path, state: &State) {
        let kept = purge::try_store_dir(root).and_then(|dir| earlier_state::write(&dir, state).map_err(|e| e.to_string()));
        if let Err(e) = kept {
            self.sync.purge.status = Some(format!("The state of the search for messages deleted earlier could not be kept ({e}): it is asked again at the next start"));
        }
        self.sync.purge.earlier.line = earlier_words::settings(state);
        self.sync.purge.earlier.again = earlier_words::can_search_again(state);
    }

    /// A search ran to its end: nothing to clean is said with numbers and finishes it; something is asked about. `again`: the set that was asked about was another one.
    fn earlier_found(&mut self, root: &Path, found: Found, again: bool) {
        let now = crate::time::now();
        if found.chat_notes == 0 && purge::existing_store(root).is_none() {
            // opening a vault writes nothing into it: this one has no saved chat note and no folder of the device, and there is nothing to say
            self.sync.purge.earlier.nothing_here = Some(root.to_path_buf());
            return;
        }
        if !found.something() {
            self.earlier_keep(root, &State::of(Phase::NothingFound, &found, now));
            if !found.remains.is_empty() {
                if let Err(e) = purge::try_store_dir(root).and_then(|dir| purge::write_report(&dir, &found.remains, &[], now).map_err(|e| e.to_string())) {
                    self.toast(format!("The report of what could not be cleaned could not be kept ({e})"));
                }
            }
            if let Some(words) = earlier_words::nothing(&found) {
                let words = if again { format!("The history changed since you were asked, and nothing is left to clean now. {words}") } else { words };
                self.sync.purge.status = Some(words.clone());
                self.toast(words);
            }
            return;
        }
        self.earlier_keep(root, &State::of(Phase::Waiting, &found, now));
        if again {
            self.sync.purge.status = Some("The history or the notes changed since you were asked: nothing was changed, and you are asked about what is there now".into());
        }
        self.sync.purge.earlier.question = Some(found);
    }

    /// The set that was asked about was run: say what came of it, with numbers.
    fn earlier_cleaned(&mut self, root: &Path, found: Found, out: Outcome) {
        let now = crate::time::now();
        let (out, extra) = match out {
            Outcome::Left { paths, remains, rest } => (*rest, left_words(&paths, &remains)),
            other => (other, None),
        };
        let done = |this: &mut Self, mut msg: String, stashes: usize| {
            if stashes > 0 {
                msg.push_str(&format!(". {stashes} git stash(es) of the vault still hold the deleted text: drop them with git stash drop when you no longer need them"));
            }
            if let Some(e) = &extra {
                msg.push_str(&format!(". {e}"));
            }
            this.earlier_keep(root, &State::of(Phase::Done, &found, now));
            this.sync.purge.status = Some(msg.clone());
            this.toast(msg);
        };
        match out {
            Outcome::Purged { pushed, stashes, unclear, .. } => {
                let mut msg = earlier_words::cleaned(&found, pushed);
                if !unclear.is_empty() {
                    msg.push_str(&format!(". {}", unclear_words(&unclear)));
                }
                done(self, msg, stashes);
                self.sync.last_start = None;
            }
            Outcome::Clean | Outcome::Unclear(_) | Outcome::Left { .. } => done(self, earlier_words::nothing(&found).unwrap_or_else(|| earlier_words::cleaned(&found, false)), 0),
            Outcome::NeedsConsent(a) if self.cfg.chat_purge_synced => {
                // the first yes changed nothing of the synced history: its own question comes next (CHAT-448)
                self.earlier_keep(root, &State::of(Phase::Waiting, &found, now));
                self.sync.purge.earlier.synced = Some(found);
                self.sync.purge.ask = Some(a);
            }
            Outcome::NeedsConsent(a) => {
                let msg = earlier_words::held_back(&found, a.commits);
                self.earlier_keep(root, &State::of(Phase::HeldBack, &found, now));
                self.sync.purge.status = Some(msg.clone());
                self.toast(msg);
            }
            Outcome::Incomplete { left } => {
                let msg = format!("{left} commit(s) still hold text of a deleted chat message after the rewrite; you are asked again at the next search");
                self.earlier_keep(root, &State::of(Phase::Waiting, &found, now));
                self.sync.purge.status = Some(msg.clone());
                self.toast(msg);
            }
            Outcome::Stopped => self.sync.purge.status = Some("The removal of deleted chat messages from the history was stopped; you are asked again at the next search".into()),
            Outcome::HeldLeft { rest, why } => {
                let msg = held_left_words(&rest, &why);
                self.earlier_keep(root, &State::of(Phase::Waiting, &found, now));
                self.sync.purge.status = Some(msg.clone());
                self.toast(msg);
                self.sync.last_start = None;
            }
        }
    }

    /// "Not now" (or the question was closed): nothing was changed, and it is not asked again at a start; the settings search again.
    pub(crate) fn earlier_not_now(&mut self, found: &Found) {
        if let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) {
            self.earlier_keep(&root, &State::of(Phase::NotNow, found, crate::time::now()));
        }
    }

    /// The question about the history (CHAT-576): what was found, what a yes does, the list of the messages with the time of each, and what is not covered.
    pub(crate) fn earlier_dialog(&mut self, ctx: &egui::Context) {
        let Some(found) = self.sync.purge.earlier.question.clone() else { return };
        let (mut yes, mut no) = (false, false);
        let resp = crate::dialog::Dialog::new("purge-earlier-history", earlier_words::TITLE).width(560.0).show(ctx, |ui| {
            for p in earlier_words::question(&found) {
                crate::theme::paragraph(ui, p);
            }
            egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                for (note, stamp) in &found.messages {
                    ui.label(format!("{stamp}  ·  {note}"));
                }
                for note in &found.quoting {
                    ui.label(format!("quote  ·  {note}"));
                }
            });
            crate::theme::hint(ui, purge::LIMITS);
            ui.horizontal(|ui| {
                yes = ui.button(egui::RichText::new(earlier_words::YES).strong()).clicked();
                no = ui.button(earlier_words::NOT_NOW).clicked();
            });
        });
        if yes {
            self.sync.purge.earlier.question = None;
            self.earlier_clean(found, false);
        } else if no || resp.should_close() {
            self.sync.purge.earlier.question = None;
            self.earlier_not_now(&found);
        }
        ctx.request_repaint();
    }

    /// The yes to the second question, the one about the synced history: when it belongs to the new search it runs that set. False: it was another run's question.
    pub(crate) fn earlier_confirm(&mut self) -> bool {
        match self.sync.purge.earlier.synced.take() {
            Some(found) => {
                self.earlier_clean(found, true);
                true
            }
            None => false,
        }
    }

    /// The second question was not answered with yes: nothing of the synced history was changed.
    pub(crate) fn earlier_declined(&mut self) {
        if let Some(found) = self.sync.purge.earlier.synced.take() {
            self.earlier_not_now(&found);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::purge::PurgeState;
    use super::*;
    use crate::app::tests::test_app;
    use crate::git::history::{Reason, Request};
    use crate::git::purge::Assessment;
    use std::ffi::OsString;
    use std::time::Instant;

    const NOTE: &str = "Chat/ada-x/Dev/2026-11/Dev 2026-11-27.md";
    const MINE: &str = "Chat/Mine.md";
    const EVENT: &str = "$secret:x";
    const SECRET: &str = "The password is hunter2";
    const T0: i64 = 1_800_000_000;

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

    fn id() -> String {
        crate::chat::archive::render::anchor(EVENT)
    }

    fn note(body: &str) -> String {
        format!("---\ntype: chat-archive\nnetwork: matrix\naccount: \"@ada:x\"\nroom-id: \"!r:x\"\ndate: 2026-11-27\n---\n\n# Dev\n\n#### 09:12 · ada:x\n\n*@ada:x*\n\nhello ^m-0000000000000001\n\n*09:13*\n\n{body} ^{}\n", id())
    }

    struct Scene {
        app: ShaleApp,
        root: PathBuf,
        ctx: egui::Context,
        repo: history::Repo,
        // (kept so that the folder lives as long as the scene)
        _dir: test_dir::TestDir,
    }

    /// A vault whose history holds the text of a message (and a copy of its block made by hand), and whose note on the disk shows the message deleted, with no entry in a check line.
    fn scene(tag: &str) -> Scene {
        let (mut app, dir) = test_app(tag);
        app.sync.git = hermetic();
        app.cfg.chat_hold_hours = 0;
        let root = dir.to_path_buf();
        let repo = history::locate(&app.sync.git, &root, &app.usage.places.history).unwrap();
        history::ensure(&repo).unwrap();
        std::fs::create_dir_all(root.join(NOTE).parent().unwrap()).unwrap();
        std::fs::write(root.join(NOTE), note(SECRET)).unwrap();
        std::fs::write(root.join(MINE), format!("my words\n\nby hand ^{}\n", id())).unwrap();
        history::snapshot(&repo, &app.sync_options(), &Request::new(Reason::Save, vec![PathBuf::from(NOTE), PathBuf::from(MINE)]), &app.sync.tree, Duration::from_secs(5)).unwrap();
        std::fs::write(root.join(NOTE), note("*Message deleted*")).unwrap();
        Scene { app, root, ctx: egui::Context::default(), repo, _dir: dir }
    }

    /// One look of the window, at once.
    fn tick(s: &mut Scene) {
        s.app.sync.purge.look_soon();
        s.app.purge_tick(&s.ctx);
    }

    fn wait(s: &mut Scene) {
        let end = Instant::now() + test_dir::HANG_GUARD;
        while s.app.sync.purge.earlier.running() {
            assert!(Instant::now() < end, "the job ends");
            std::thread::sleep(Duration::from_millis(10));
            s.app.purge_tick(&s.ctx);
        }
    }

    fn phase(s: &Scene) -> Phase {
        earlier_state::read(&purge::store_dir(&s.root).unwrap()).phase
    }

    /// The window has been open long enough: the search starts at the next look, runs to its end and asks.
    fn open_and_ask(s: &mut Scene, at: i64) -> Found {
        let mut clock = crate::time::pin_now(at);
        tick(s);
        drop(clock);
        clock = crate::time::pin_now(at + 400);
        tick(s);
        assert!(s.app.sync.purge.earlier.running(), "a search starts when the window has been open for a while and nothing else runs");
        wait(s);
        drop(clock);
        s.app.sync.purge.earlier.question.take().expect("the question")
    }

    // spec: CHAT-576
    #[test]
    fn chat_576_not_now_survives_a_restart_is_not_asked_at_a_start_the_settings_search_again_and_a_search_that_was_cut_off_is_not_finished() {
        let mut s = scene("earlier-not-now");
        let found = open_and_ask(&mut s, T0);
        assert!(found.something() && found.messages.len() == 1, "{found:?}");
        let dir = purge::store_dir(&s.root).unwrap();
        assert_eq!(earlier_state::read(&dir).phase, Phase::Waiting, "asked, not answered");
        // "Not now" (and closing the question): nothing was changed, the state says so
        // the break: in `earlier_not_now` write `Phase::Waiting` (it is asked at every start), or in `start_wanted` let `NotNow` start a search
        s.app.earlier_not_now(&found);
        let state = earlier_state::read(&dir);
        assert_eq!((state.phase, state.messages, state.notes), (Phase::NotNow, 1, 1));
        // a restart: the window forgets everything it kept in memory, and is not asked at its start
        s.app.sync.purge = PurgeState::default();
        let mut clock = crate::time::pin_now(T0 + 100_000);
        tick(&mut s);
        drop(clock);
        clock = crate::time::pin_now(T0 + 100_500);
        tick(&mut s);
        drop(clock);
        assert!(!s.app.sync.purge.earlier.running() && s.app.sync.purge.earlier.question.is_none(), "not asked again at a start");
        assert!(s.app.sync.purge.earlier.line.as_deref().is_some_and(|l| l.contains("Not now") && l.contains("1 message(s) in 1 note(s)")) && s.app.sync.purge.earlier.again, "{:?}", s.app.sync.purge.earlier.line);
        // the button of the settings searches again and asks
        let clock = crate::time::pin_now(T0 + 100_600);
        s.app.sync.purge.earlier.search_now = true;
        tick(&mut s);
        assert!(s.app.sync.purge.earlier.running());
        wait(&mut s);
        drop(clock);
        assert!(s.app.sync.purge.earlier.question.take().is_some(), "asked again");
        assert_eq!(phase(&s), Phase::Waiting);
        // a search that was cut off, or failed, is not finished: the phase stays as it was
        earlier_state::write(&dir, &State::default()).unwrap();
        // the break: in `earlier_collect` write a finished phase (`NothingFound`) for an error
        for error in [earlier::stopped(), "git went away".to_string()] {
            let e = error.clone();
            s.app.sync.purge.earlier.job = s.app.busy.spawn(EARLIER, "test", move || -> Result<Step, String> { Err(e) }, || {});
            wait(&mut s);
            assert_eq!(phase(&s), Phase::NotFinished, "{error}");
            assert!(s.app.sync.purge.status.as_deref().is_some_and(|m| m.contains("stopped") || m.contains(&error)), "{:?}", s.app.sync.purge.status);
        }
        assert!(s.app.sync.purge.earlier.question.is_none());
    }

    // spec: CHAT-586, CHAT-576
    #[test]
    fn chat_586_a_search_while_a_drive_is_away_does_not_count_as_finished_and_runs_again() {
        // the break: take `drives::check` out of `earlier_disk::on_disk_except`: the search ends without the notes of the drive
        let mut s = scene("earlier-away");
        let far = s.root.join("Far");
        std::fs::create_dir(&far).unwrap();
        std::fs::write(far.join("Mine.md"), "my words\n").unwrap();
        crate::git::drives::testing::mount(&far);
        history::snapshot(&s.repo, &s.app.sync_options(), &Request::new(Reason::Save, vec![PathBuf::from("Far/Mine.md")]), &s.app.sync.tree, Duration::from_secs(5)).unwrap();
        crate::git::drives::testing::unmount(&far);
        std::fs::remove_file(far.join("Mine.md")).unwrap();
        {
            let _clock = crate::time::pin_now(T0);
            tick(&mut s);
        }
        {
            let _clock = crate::time::pin_now(T0 + 400);
            tick(&mut s);
            assert!(s.app.sync.purge.earlier.running(), "the search was started");
            wait(&mut s);
        }
        assert_eq!(phase(&s), Phase::NotFinished);
        assert!(s.app.sync.purge.earlier.question.is_none() && s.app.sync.purge.status.as_deref().is_some_and(|m| m.contains("the folder \"Far\"")), "{:?}", s.app.sync.purge.status);
        // the drive is back: a later look of the window searches again and asks
        std::fs::write(far.join("Mine.md"), "my words\n").unwrap();
        crate::git::drives::testing::mount(&far);
        {
            let _clock = crate::time::pin_now(T0 + 100_000);
            tick(&mut s);
            assert!(s.app.sync.purge.earlier.running(), "it runs again by itself");
            wait(&mut s);
        }
        crate::git::drives::testing::unmount(&far);
        assert!(s.app.sync.purge.earlier.question.is_some() && phase(&s) == Phase::Waiting);
    }

    // spec: CHAT-576, CHAT-448
    #[test]
    fn chat_576_the_second_question_comes_after_the_first_and_with_the_setting_off_the_numbers_and_the_reason_stay_in_the_settings() {
        let mut s = scene("earlier-synced");
        let found = look_job(&s.app.sync.git, &s.root, &s.app.usage.places.history, &Cancel::default()).unwrap();
        assert!(found.something());
        let a = Assessment { commits: 3, pushed: true, branch: "main".into(), remote: Some("https://example.test/vault.git".into()), tip: Some("abc".into()), unclear: vec![], remains: vec![], digest: String::new() };
        let root = s.root.clone();
        // off: nothing of the synced history is changed, no second question, the numbers and the reason are in the settings
        s.app.cfg.chat_purge_synced = false;
        s.app.earlier_cleaned(&root, found.clone(), Outcome::NeedsConsent(a.clone()));
        let state = earlier_state::read(&purge::store_dir(&root).unwrap());
        // the break: in `earlier_cleaned` ask the second question although the setting is off, or forget the state of a history that is held back
        assert!(s.app.sync.purge.ask.is_none() && s.app.sync.purge.earlier.synced.is_none());
        assert_eq!((state.phase, state.commits), (Phase::HeldBack, found.commits));
        let line = s.app.sync.purge.earlier.line.clone().unwrap_or_default();
        assert!(line.contains("off") && line.contains("1 message(s)") && s.app.sync.purge.earlier.again, "{line}");
        assert!(s.app.sync.purge.status.as_deref().is_some_and(|m| m.contains("3 commit(s)") && m.contains("off") && m.contains("nothing of it was changed")), "{:?}", s.app.sync.purge.status);
        // on: the second question, its own, for the set that was shown
        s.app.cfg.chat_purge_synced = true;
        s.app.earlier_cleaned(&root, found.clone(), Outcome::NeedsConsent(a));
        assert!(s.app.sync.purge.ask.is_some() && s.app.sync.purge.earlier.synced.as_ref() == Some(&found));
        assert_eq!(phase(&s), Phase::Waiting);
        // not answered with yes: nothing was changed, and it is not asked at a start
        s.app.sync.purge.ask = None;
        s.app.earlier_declined();
        assert_eq!(phase(&s), Phase::NotNow);
        assert!(s.app.sync.purge.earlier.synced.is_none() && !s.app.earlier_confirm(), "a yes to the question of another run is not ours");
    }

    // spec: CHAT-576
    #[test]
    fn chat_576_the_question_the_state_the_report_the_status_and_the_toasts_hold_no_text_no_event_id_and_no_block_id_and_the_result_is_said_with_numbers() {
        let mut s = scene("earlier-words");
        let found = open_and_ask(&mut s, T0);
        let (event, block) = (EVENT.to_string(), id());
        let quiet = |text: &str| !text.contains("hunter2") && !text.contains(&event) && !text.contains(&block);
        let asked: Vec<String> = earlier_words::question(&found).into_iter().chain(found.messages.iter().flat_map(|(n, t)| [n.clone(), t.clone()])).collect();
        // the break: put the text, the event id or the block id of a message into `earlier_words::question` or into `Found::messages`
        assert!(asked.iter().all(|t| quiet(t)), "{asked:?}");
        assert!(asked.iter().any(|t| t.contains("2026-11-27 09:13")), "the day and time of the message are in the list");
        // the question is drawn: the list scrolls, the buttons are there, and it stays until it is answered
        crate::theme::install_fonts(&s.ctx);
        s.app.sync.purge.earlier.question = Some(found.clone());
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(900.0, 700.0))), ..Default::default() };
        let mut out = s.ctx.run_ui(raw, |ui| s.app.purge_tick(ui.ctx()));
        out.textures_delta.clear();
        assert!(s.app.sync.purge.earlier.question.take().is_some(), "the question stays until it is answered");
        // the yes cleans the set that was shown, and the result is said once, with numbers
        let clock = crate::time::pin_now(T0 + 1000);
        s.app.earlier_clean(found, false);
        wait(&mut s);
        drop(clock);
        assert_eq!(phase(&s), Phase::Done);
        let status = s.app.sync.purge.status.clone().unwrap_or_default();
        assert!(status.contains("Looked through") && status.contains("1 deleted message(s) of 1 note(s)") && status.contains(MINE), "{status}");
        let dir = purge::store_dir(&s.root).unwrap();
        let report = std::fs::read_to_string(dir.join("report.json")).expect("what was counted is in the lasting report");
        let state = std::fs::read_to_string(dir.join("earlier.json")).unwrap();
        let toasts: Vec<String> = s.app.toasts.iter().map(|(t, _)| t.clone()).collect();
        for said in [status.as_str(), report.as_str(), state.as_str()].into_iter().chain(toasts.iter().map(String::as_str)) {
            assert!(quiet(said), "{said}");
        }
        assert!(toasts.iter().filter(|t| t.contains("Looked through")).count() == 1, "said once: {toasts:?}");
        assert!(!s.repo.run_for_test(&["cat-file", "--batch-all-objects", "--batch"]).contains("hunter2"), "no object holds the text");
        assert!(purge::pending(&dir).is_empty() && !dir.join("pending.json").exists(), "the yes ran the set, no queue entry was made");
    }

    // spec: CHAT-576
    #[test]
    fn chat_576_a_vault_without_a_chat_note_says_nothing_and_writes_nothing_and_one_whose_notes_hold_no_deleted_message_says_so_with_numbers() {
        let (mut app, dir) = test_app("earlier-none");
        app.sync.git = hermetic();
        let root = dir.to_path_buf();
        std::fs::write(root.join("Plain.md"), "# a note\n").unwrap();
        let cancel = Cancel::default();
        let found = look_job(&app.sync.git, &root, &app.usage.places.history, &cancel).unwrap();
        assert_eq!((found.chat_notes, found.marks, found.something()), (0, 0, false));
        assert_eq!(earlier_words::nothing(&found), None, "no saved chat note: no message");
        assert!(purge::existing_store(&root).is_none(), "nothing was written into the vault");
        let toasts = app.toasts.len();
        app.earlier_found(&root, found, false);
        assert!(purge::existing_store(&root).is_none() && app.sync.purge.status.is_none() && app.toasts.len() == toasts);
        // a chat note with no deleted message: said, with the number of notes
        std::fs::write(root.join("Chat.md"), note("alive")).unwrap();
        let found = look_job(&app.sync.git, &root, &app.usage.places.history, &cancel).unwrap();
        assert_eq!((found.chat_notes, found.marks), (1, 0));
        app.earlier_found(&root, found, false);
        assert_eq!(earlier_state::read(&purge::store_dir(&root).unwrap()).phase, Phase::NothingFound);
        assert!(app.sync.purge.status.as_deref().is_some_and(|s| s.contains("1 chat note(s)") && s.contains("nothing to clean")), "{:?}", app.sync.purge.status);
    }

    // spec: CHAT-576, CHAT-447
    #[test]
    fn chat_576_an_entry_of_the_queue_that_waits_for_a_consent_does_not_stop_the_search() {
        // the break: in `purge_tick` make the quiet moment `waiting == 0` again: the search never starts while an entry waits
        let mut s = scene("earlier-queue-waits");
        let dir = purge::store_dir(&s.root).unwrap();
        purge::queue(&dir, purge::Redaction { note: NOTE.into(), event_id: "$another:x".into(), ..Default::default() }).unwrap();
        // the queue ran just now and waits for its hour: nothing of it is due
        purge::done(&dir, &[], T0 + 300).unwrap();
        let found = open_and_ask(&mut s, T0 + 300);
        assert_eq!(s.app.sync.purge.waiting, 1, "the entry is still queued");
        assert_eq!(found.messages.len(), 1, "the search asks about the message that is not in the queue: {found:?}");
        assert_eq!(purge::pending(&dir).len(), 1);
        // a damaged queue still holds the search back
        let mut s = scene("earlier-queue-damaged");
        let dir = purge::store_dir(&s.root).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("pending.json"), "{ not json").unwrap();
        let mut clock = crate::time::pin_now(T0);
        tick(&mut s);
        drop(clock);
        clock = crate::time::pin_now(T0 + 400);
        tick(&mut s);
        drop(clock);
        assert!(!s.app.sync.purge.earlier.running(), "a queue that cannot be read is no quiet moment");
    }

    // spec: CHAT-576
    #[test]
    fn chat_576_another_vault_is_opened_with_the_first_question_the_second_question_and_a_job_open_and_nothing_of_it_reaches_the_new_vault() {
        // the break: in `SyncState::drop_vault` leave `purge` as it is, or in `earlier_collect` write the state of whatever vault is open when a job ends
        let mut s = scene("earlier-switch");
        let found = open_and_ask(&mut s, T0);
        let before = std::fs::read_to_string(purge::store_dir(&s.root).unwrap().join("earlier.json")).unwrap();
        s.app.sync.purge.earlier.question = Some(found.clone());
        s.app.sync.purge.earlier.synced = Some(found);
        s.app.sync.purge.ask = Some(Assessment { commits: 1, pushed: true, branch: "main".into(), remote: None, tip: Some("abc".into()), unclear: vec![], remains: vec![], digest: String::new() });
        let (go, wait_for) = std::sync::mpsc::channel::<()>();
        s.app.sync.purge.earlier.job = s.app.busy.spawn(
            EARLIER,
            "test",
            move || -> Result<Step, String> {
                let _ = wait_for.recv();
                Err(earlier::stopped())
            },
            || {},
        );
        assert!(s.app.sync.purge.running());
        // another vault is opened: what the window kept for this one goes (`drop_vault_state` calls this)
        s.app.sync.drop_vault();
        let e = &s.app.sync.purge.earlier;
        assert!(e.question.is_none() && e.synced.is_none() && !e.running() && s.app.sync.purge.ask.is_none() && !s.app.sync.purge.running());
        // the job goes on and ends: its result is not taken by the new vault, and the state of the vault it ran for is as it was (still waiting: it is asked again at the next opening)
        go.send(()).unwrap();
        let end = Instant::now() + test_dir::HANG_GUARD;
        while s.app.busy.is_running(&EARLIER) {
            assert!(Instant::now() < end, "the job ends");
            std::thread::sleep(Duration::from_millis(10));
        }
        s.app.purge_tick(&s.ctx);
        assert!(s.app.sync.purge.status.is_none() && s.app.sync.purge.earlier.question.is_none());
        assert_eq!(std::fs::read_to_string(purge::store_dir(&s.root).unwrap().join("earlier.json")).unwrap(), before, "not written by the job that ended after the switch");
        assert_eq!(phase(&s), Phase::Waiting);
        // the new vault can search: nothing was kept that holds it back
        let again = open_and_ask(&mut s, T0 + 50_000);
        assert!(again.something());
    }

    // spec: CHAT-576
    #[test]
    fn chat_576_the_event_log_sees_the_kind_of_the_task_and_no_span_of_the_search_and_no_text_or_id() {
        // the break: put the text, an event id or a block id into the label of the task, or into a span of the search
        let mut s = scene("earlier-log");
        let (event, block) = (EVENT.to_string(), id());
        let quiet = |text: &str| !text.contains("hunter2") && !text.contains(&event) && !text.contains(&block);
        let (subscriber, queue) = crate::events::spans::FlowSpans::new();
        let found = tracing::subscriber::with_default(subscriber, || look_job(&s.app.sync.git, &s.root, &s.app.usage.places.history, &Cancel::default()).unwrap());
        let spans = queue.drain();
        assert!(found.something());
        assert!(spans.iter().all(|(name, phase)| quiet(name) && quiet(phase)) && spans.iter().all(|(name, _)| !name.contains("earlier")), "the search writes no span of its own: {spans:?}");
        // the job cannot end before it holds the tree lock (the run takes it to move the refs, a run that finds nothing to do never gets here); while the test holds it the job waits
        let lock = s.app.sync.tree.clone();
        let held = lock.hold();
        s.app.earlier_clean(found, false);
        let kinds = s.app.busy.kinds();
        assert!(kinds.iter().any(|k| k.1 == "history-earlier") && kinds.iter().all(|k| quiet(&k.1)), "{kinds:?}");
        drop(held);
        wait(&mut s);
        assert!(s.app.toasts.iter().all(|(t, _)| quiet(t)));
    }

    // spec: CHAT-576, CHAT-571
    #[test]
    fn chat_576_the_remains_of_a_mark_that_was_not_shown_are_in_the_result_and_the_report_once() {
        // the break: in `clean_job` leave out `with_remains` (the remains of the other marks are gone after the yes), or in `merge_remains` add the versions of the two looks
        let s = scene("earlier-remains");
        let id2 = crate::chat::archive::render::anchor("$second:x");
        // a second mark whose only version is a note with a check line that cannot be read: counted, never changed
        let newer = format!("{}\n<!-- shale: check 2 other x=1 -->\n", note("alive").replace(&id(), &id2));
        std::fs::write(s.root.join("Chat/Newer.md"), newer).unwrap();
        history::snapshot(&s.repo, &s.app.sync_options(), &Request::new(Reason::Save, vec![PathBuf::from("Chat/Newer.md")]), &s.app.sync.tree, Duration::from_secs(5)).unwrap();
        std::fs::write(s.root.join(NOTE), format!("{}\n*09:15*\n\n*Message deleted* ^{id2}\n", note("*Message deleted*"))).unwrap();
        let found = look_job(&s.app.sync.git, &s.root, &s.app.usage.places.history, &Cancel::default()).unwrap();
        assert_eq!(found.messages.len(), 1, "{found:?}");
        let unclear = Remain { note: "Chat/Newer.md".into(), versions: 1, reason: purge::Reason::Unclear };
        assert!(found.remains.contains(&unclear), "{:?}", found.remains);
        let data = s.app.history_job_data().unwrap();
        let tree = s.app.sync.tree.clone();
        let Ok(Step::Cleaned(out)) = clean_job(&data, &tree, found.asked.clone(), false, &Cancel::default()) else { panic!("cleaned") };
        let Outcome::Left { remains, rest, .. } = out else { panic!("left: {out:?}") };
        assert!(matches!(*rest, Outcome::Purged { .. }));
        assert_eq!(remains.iter().filter(|r| r.note == "Chat/Newer.md").collect::<Vec<_>>(), vec![&unclear], "named once, with the number of versions of one look");
        let report = purge::read_report(&purge::store_dir(&s.root).unwrap()).expect("the report");
        assert_eq!(report.remains.iter().filter(|r| r.note == "Chat/Newer.md").collect::<Vec<_>>(), vec![&unclear]);
    }
}
