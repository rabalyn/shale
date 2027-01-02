//! Taking deleted chat messages out of the history, in the window (CHAT-446…CHAT-449, #828, ADR-0047). A deletion
//! queues itself when the archive handles it (`chat::archive::purge`); this module runs the queue in the background:
//! the history that never left the device without asking, in a batch (at most once an hour, or at once on request),
//! and the history a remote has only when the person turned that on **and** says yes to this run.

use super::ShaleApp;
use crate::busy::{self, Cancel, Key};
use crate::git::purge::{self, Assessment, Consent, Outcome, Redaction, Remain};
use crate::git::{history, Git, Options, TreeLock};
use crate::gitsync;
use eframe::egui;
use std::path::Path;
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

pub(crate) const PURGE: Key = Key::new("history-purge");

/// The queue is run at most this often (CHAT-447), unless the person asks.
const EVERY_SECS: i64 = 3600;

/// Does a look at the queue start a run? Something waits (a queued deletion, or the note of a stopped run) and the hour is up; the note of a stopped run does not wait for the hour
/// the first time after the window opened (`ran`), but a run that failed does not start the next one at once (CHAT-573).
pub(crate) fn run_wanted(waiting: usize, note: bool, due: bool, ran: bool) -> bool {
    (waiting > 0 || note) && (due || (note && !ran))
}

/// Does the pace of this window hold an automatic run back (#1483, CHAT-447)? `since_start`: the seconds since the last run was started in this window (`None`: none yet). `last_run`
/// is on the disk, in the folder of the queue, and a folder that cannot be written never moves it, so the window remembers the start itself: no other run starts within `EVERY_SECS`,
/// unless the person asked (`asked`, "Purge now") or work was queued since (`fresh`). A clock that went back (a negative time) holds nothing back. Pure: the elapsed time is passed in.
pub(crate) fn paced(since_start: Option<i64>, fresh: bool, asked: bool) -> bool {
    !asked && !fresh && since_start.is_some_and(|s| (0..EVERY_SECS).contains(&s))
}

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
    /// The paths that cannot be searched and the versions that were not cleaned, as the last toast named them: the same ones are not told again every hour (#1483, CHAT-571).
    left_told: (Vec<String>, Vec<Remain>),
    /// The lines of the lasting report of what a purge left (CHAT-571), as the settings show them; empty when there is none.
    pub(crate) report: Vec<String>,
    /// The lines of the report as the last look or run saw them: a line that is new at the next look was written while the window was open (a note that a deletion could not clean, CHAT-578)
    /// and is told once. None before the first look: what an earlier session said was told then.
    report_told: Option<Vec<String>>,
    /// The last run that a look started in this window: when (seconds since 1970) and what was queued then. The hourly pace holds in memory too, so a folder that cannot be written does
    /// not start a run at every look (#1483).
    auto: Option<(i64, Vec<Redaction>)>,
    /// A run was started since the window opened: the note of a stopped run starts one run at once only the first time, after that the hourly pace holds (CHAT-573).
    ran: bool,
    /// The error the last run ended with, so that the same one is told once.
    last_error: Option<String>,
    /// The one-time new search for messages deleted earlier (CHAT-576).
    pub(crate) earlier: super::purge_earlier::EarlierState,
}

impl PurgeState {
    /// The words for the lines of the report that were not there at the last look (once), or none: notes and counts, never a text (CHAT-578).
    fn news_of(&mut self, lines: &[String]) -> Option<String> {
        let told = self.report_told.replace(lines.to_vec())?;
        let fresh: Vec<&String> = lines.iter().filter(|l| !told.contains(l)).collect();
        let shown: Vec<&str> = fresh.iter().take(3).map(|l| l.as_str()).collect();
        let more = fresh.len().saturating_sub(shown.len());
        let tail = if more > 0 { format!(" (and {more} more)") } else { String::new() };
        (!fresh.is_empty()).then(|| format!("A deleted chat message is not cleaned everywhere: {}{tail}. It is not clean; the report in Settings → Add-ons → Matrix → Deleted messages stays until you dismiss it", shown.join("; ")))
    }

    /// Does a run of the queue or the new search for messages deleted earlier work on the repository (a sync, a snapshot and the vault's jobs wait for it)?
    pub fn running(&self) -> bool {
        self.job.is_some() || self.earlier.running()
    }

    /// The next frame looks at the queue and at the new search at once, not after the pause (the button of the settings).
    pub(crate) fn look_soon(&mut self) {
        self.looked = None;
    }
}

/// What the report says of earlier versions that were left as they are because their check line could not be read for sure.
pub(super) fn unclear_words(versions: &[(String, usize)]) -> String {
    let parts: Vec<String> = versions.iter().map(|(note, n)| format!("{n} earlier version(s) of “{note}”")).collect();
    format!("{} could not be read for sure and may still hold the text of a deleted message", parts.join(", "))
}

/// What the report says of paths of deleted messages that cannot be searched in the history: they are not forgotten, the history is not said to be clean of them.
fn refused_words(paths: &[String]) -> String {
    format!("{} path(s) of deleted chat messages cannot be searched in the history, so it is not known to be clean of them: {}", paths.len(), paths.join(", "))
}

/// What the report says of versions that hold the block id of a deleted message and were not cleaned (CHAT-571): notes and counts, never a text; the lasting report lists them all.
fn remains_words(remains: &[Remain]) -> String {
    let shown: Vec<String> = remains.iter().take(3).map(Remain::words).collect();
    let more = remains.len().saturating_sub(3);
    let tail = if more > 0 { format!(" (and {more} more)") } else { String::new() };
    format!("{}{tail}: the history is not clean of them, see the report in Settings → Add-ons → Matrix → Deleted messages", shown.join("; "))
}

/// What a status says while the lasting report has open lines (CHAT-578): the history is not said to be clean.
fn open_words(lines: usize) -> Option<String> {
    (lines > 0).then(|| format!("{lines} line(s) of the report in Settings → Add-ons → Matrix → Deleted messages are still open: what they name may still hold the deleted text"))
}

/// What the report says of what a run left: the paths and the versions, or none.
pub(super) fn left_words(paths: &[String], remains: &[Remain]) -> Option<String> {
    let mut parts: Vec<String> = vec![];
    if !paths.is_empty() {
        parts.push(refused_words(paths));
    }
    if !remains.is_empty() {
        parts.push(remains_words(remains));
    }
    (!parts.is_empty()).then(|| parts.join(". "))
}

/// What is said when the vault's own history is done (`rest`) and the versions of held-back files, or what no branch holds (CHAT-590), are not.
pub(super) fn held_left_words(rest: &Outcome, why: &str) -> String {
    let done = match rest {
        Outcome::Purged { pushed: true, .. } => "Removed deleted chat messages from the synced history and pushed it, but ",
        Outcome::Purged { .. } => "Removed deleted chat messages from the file history, but ",
        _ => "",
    };
    format!("{done}the versions outside of the branches on this computer could not be cleaned ({why}); the deletions stay queued and are tried again")
}

/// Is the run over (what it found is settled), or must the deletions be tried again? Only an error and a run that was cut off (it asked, or its last look still finds the text)
/// are tried again: a deletion that is finished except for paths and versions that could not be cleaned is done, and says so in a lasting report (CHAT-447, CHAT-571).
pub(super) fn settled(o: &Outcome) -> bool {
    match o {
        Outcome::Clean | Outcome::Unclear(_) | Outcome::Purged { .. } => true,
        Outcome::Left { rest, .. } => settled(rest),
        Outcome::NeedsConsent(_) | Outcome::Incomplete { .. } | Outcome::Stopped | Outcome::HeldLeft { .. } => false,
    }
}

/// The background job: look through the history for the deletions of the queue and purge it. With `confirmed` the
/// person said yes to rewriting what a remote has: the repository is synced first, so the rewrite starts from what the
/// remote has, and pushed with a lease on that.
#[cfg(test)]
pub(crate) fn run_job(git: &Git, root: &Path, history_root: &Path, opts: &Options, tree: &TreeLock, confirmed: bool) -> Result<Outcome, String> {
    run_job_with(git, root, history_root, opts, tree, confirmed, &Cancel::default())
}

/// [`run_job`] that stops while it searches and builds when `cancel` says so (CHAT-573): nothing is changed, the deletions stay queued.
pub(crate) fn run_job_with(git: &Git, root: &Path, history_root: &Path, opts: &Options, tree: &TreeLock, confirmed: bool, cancel: &Cancel) -> Result<Outcome, String> {
    let Some(dir) = purge::existing_store(root) else { return Ok(Outcome::Clean) };
    // a queue that cannot be read is an error, not an empty queue
    let reds = purge::pending_checked(&dir)?;
    let repo = history::locate(git, root, history_root)?;
    // a run that was stopped is finished first, also when nothing is queued (a file test when there is none), and before anything is searched (CHAT-573)
    let kept = match purge::finish_stopped(&repo, tree) {
        Ok(k) => k,
        Err(e) => {
            // the time of this run is written also when it fails, so that the next one waits for its hour
            let _ = purge::done(&dir, &[], crate::time::now());
            return Err(e);
        }
    };
    if !kept.is_empty() {
        purge::write_report(&dir, &kept, &[], crate::time::now()).map_err(|e| format!("the report of what could not be cleaned could not be kept ({e})"))?;
        // what git keeps is in the report now: the note of the stopped run (it held it until now) goes
        purge::release_note(&repo)?;
    }
    if reds.is_empty() {
        let _ = purge::done(&dir, &[], crate::time::now());
        return Ok(Outcome::Clean);
    }
    // no rewrite of the history starts while a drive inside the vault is away: what is on it is not known, and the deletions stay queued (CHAT-586)
    if let Err(e) = crate::git::drives::check(root) {
        let _ = purge::done(&dir, &[], crate::time::now());
        return Err(e);
    }
    if confirmed {
        gitsync::sync(git, root, opts, tree)?;
    }
    let consent = match confirmed.then(|| purge::assess(&repo, &reds)).transpose()?.and_then(|a| a.tip) {
        Some(tip) => Consent::Given { tip },
        None => Consent::No,
    };
    let result = purge::run_with(&repo, opts, tree, &reds, &consent, cancel);
    let now = crate::time::now();
    // a run that found nothing, purged, or is finished except for paths that cannot be searched and versions that were not cleaned is done; one that asks or failed is tried
    // again in an hour. The report of what was left is on the disk **before** the deletions leave the queue: when it cannot be written they stay (CHAT-447, CHAT-571)
    match &result {
        Ok(o) if settled(o) => {
            if let Outcome::Left { paths, remains, .. } = o {
                if let Err(e) = purge::write_report(&dir, remains, paths, now) {
                    let _ = purge::done(&dir, &[], now);
                    return Err(format!("the report of what could not be cleaned could not be kept ({e}); the deletions stay queued"));
                }
            }
            let _ = purge::done(&dir, &reds, now);
            // the remains of this run are in the report: the note that held them goes
            let _ = purge::release_note(&repo);
        }
        _ => {
            let _ = purge::done(&dir, &[], now);
        }
    }
    result
}

impl ShaleApp {
    /// Every frame: collect a finished purge, ask about the synced history, start the queue when it is due.
    pub(crate) fn purge_tick(&mut self, ctx: &egui::Context) {
        if self.purge_collect(ctx) || self.earlier_collect(ctx) {
            return;
        }
        if self.sync.purge.ask.is_some() {
            return self.purge_dialog(ctx);
        }
        if self.sync.purge.earlier.question.is_some() {
            return self.earlier_dialog(ctx);
        }
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        let asked = std::mem::take(&mut self.sync.purge.now);
        if !asked && self.sync.purge.looked.is_some_and(|t| t.elapsed() < LOOK) {
            return;
        }
        self.sync.purge.looked = Some(Instant::now());
        let Some(dir) = purge::existing_store(&root) else {
            // nothing was ever queued; the new search for messages deleted earlier may still be due (CHAT-576)
            let quiet = !self.purge_blocked();
            self.earlier_tick(&root, quiet);
            return;
        };
        let lines = purge::read_report(&dir).map(|r| r.lines()).unwrap_or_default();
        self.sync.purge.report = lines.clone();
        // what a deletion could not clean while the window was open is told once (CHAT-578)
        if let Some(words) = self.sync.purge.news_of(&lines) {
            self.toast(words);
        }
        // a queue that cannot be read is no empty queue: the purges it names may still be due, and nothing says that the history is clean
        let queue = purge::pending_checked(&dir);
        if let Err(e) = &queue {
            self.sync.purge.status = Some(format!("{e}: the purges it names may still be due"));
        } else if !self.sync.purge.damaged_told && !crate::git::purge::open::damaged(&dir).is_empty() {
            self.sync.purge.damaged_told = true;
            let msg = "The list of deleted messages that wait for a note was damaged and was set aside (open-deletions.json.broken-N next to the queue of the purge): some may no longer be tried again, and the history is not known to be clean of them".to_string();
            self.sync.purge.status = Some(msg.clone());
            self.toast(msg);
        } else if !self.sync.purge.damaged_told && !purge::damaged(&dir).is_empty() {
            self.sync.purge.damaged_told = true;
            let at = purge::damaged(&dir).first().map(|p| p.display().to_string()).unwrap_or_default();
            let msg = format!("The queue of deleted messages was damaged and was set aside as {at}: the purges named in it may still be due");
            self.sync.purge.status = Some(msg.clone());
            self.toast(msg);
        }
        // quiet for the new search: no run of the queue is due or going on, no note of a stopped run, and the queue can be read (an entry that waits for a consent is no reason to wait)
        let queue_ok = queue.is_ok() && purge::damaged(&dir).is_empty();
        let entries = queue.unwrap_or_default();
        let waiting = entries.len();
        self.sync.purge.waiting = waiting;
        let now = crate::time::now();
        let (since, fresh) = match &self.sync.purge.auto {
            Some((at, seen)) => (Some(now - at), entries.iter().any(|r| !seen.contains(r))),
            None => (None, false),
        };
        let due = asked || (now - purge::last_run(&dir) >= EVERY_SECS && !paced(since, fresh, asked));
        // the note of a run that was stopped is finished at once, also when nothing is queued (a file test, CHAT-573)
        let stopped = match history::try_locate(&self.sync.git, &root, &self.usage.places.history) {
            Ok(repo) => purge::note_pending(&repo),
            // the vault's ID has to be written and the files are busy: nothing this time, the next look does it (PERF-027)
            Err(e) if e == history::ID_BUSY => {
                self.sync.purge.now = asked;
                ctx.request_repaint_after(LOOK);
                return;
            }
            Err(_) => false,
        };
        let blocked = self.purge_blocked();
        if !run_wanted(waiting, stopped, due, self.sync.purge.ran) || blocked {
            // a quiet moment (no run of the queue due or going on, no note of a stopped run, no sync, no LFS job, no snapshot): the new search for messages deleted earlier may be due (CHAT-576)
            self.earlier_tick(&root, !blocked && queue_ok && !stopped);
            ctx.request_repaint_after(LOOK);
            return;
        }
        if self.purge_start(false) {
            self.sync.purge.auto = Some((now, entries));
        }
    }

    /// The lines of the lasting report of what a purge left, as the settings show them (none when there is none).
    fn report_lines(&self) -> Vec<String> {
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return vec![] };
        purge::existing_store(&root).and_then(|dir| purge::read_report(&dir)).map(|r| r.lines()).unwrap_or_default()
    }

    /// Does something else hold a run of the purge back: a sync, an LFS job, a snapshot or no git?
    fn purge_blocked(&mut self) -> bool {
        self.sync.running() || self.sync.lfs_job_running() || self.history.busy() || self.sync.purge.earlier.running() || self.git_version().is_none()
    }

    /// The person dismissed the report of what a purge left (CHAT-571): the file is removed and the settings show none.
    pub(crate) fn purge_dismiss_report(&mut self) {
        if let Some(dir) = self.vault.as_ref().and_then(|v| purge::existing_store(&v.root)) {
            if let Err(e) = purge::dismiss_report(&dir) {
                self.toast(format!("The report of the purge could not be removed: {e}"));
                return;
            }
        }
        self.sync.purge.report.clear();
    }

    /// Start a run in the background. False: nothing started.
    pub(crate) fn purge_start(&mut self, confirmed: bool) -> bool {
        let Some((git, root, history_root, opts)) = self.history_job_data() else { return false };
        let tree = self.sync.tree.clone();
        let ctx = self.ctx.clone();
        // the task can be stopped (Cancel in the indicator) while it searches and builds; from the recovery note on it cannot (CHAT-573)
        let job = self.busy.spawn_cancellable(
            PURGE,
            "Removing deleted chat messages from the history…",
            move |cancel| run_job_with(&git, &root, &history_root, &opts, &tree, confirmed, cancel),
            move || {
                if let Some(c) = ctx {
                    c.request_repaint();
                }
            },
        );
        self.sync.purge.job = job;
        self.sync.purge.ran |= self.sync.purge.job.is_some();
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
        let failed = r.as_ref().err().cloned();
        if failed.is_none() {
            self.sync.purge.last_error = None;
        }
        // paths that cannot be searched and versions that were not cleaned are said besides what the run found (the toast only when they are other than the ones the last toast named)
        let (r, refused, remains) = match r {
            Ok(Outcome::Left { paths, remains, rest }) => (Ok(*rest), paths, remains),
            other => (other, vec![], vec![]),
        };
        // (the versions whose check line cannot be read are in the lasting report too; the status says them in its own words)
        let said: Vec<Remain> = remains.iter().filter(|r| r.reason != purge::Reason::Unclear).cloned().collect();
        // the lasting report as it is now: what the run said is told once, what is open in it is said besides every result, so that no status calls the history clean while a note that holds
        // the deleted text is in it (CHAT-578)
        let open = self.report_lines();
        self.sync.purge.report_told = Some(open.clone());
        self.sync.purge.report = open.clone();
        let extra = left_words(&refused, &said).or_else(|| open_words(open.len()));
        let news = (refused.clone(), remains.clone()) != self.sync.purge.left_told;
        self.sync.purge.left_told = (refused, remains);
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
            Ok(Outcome::HeldLeft { rest, why }) => {
                let msg = held_left_words(&rest, &why);
                self.sync.purge.status = Some(msg.clone());
                self.toast(msg);
                self.sync.last_start = None;
            }
            Ok(Outcome::Stopped) => {
                self.sync.purge.status = Some("The removal of deleted chat messages from the history was stopped; it is tried again later".into());
            }
            Ok(Outcome::NeedsConsent(a)) if self.cfg.chat_purge_synced => self.sync.purge.ask = Some(a),
            Ok(Outcome::NeedsConsent(a)) => {
                self.sync.purge.status = Some(format!("{} commit(s) of the synced history still hold deleted chat messages (rewriting it is off)", a.commits));
            }
            // (the paths and the remains were taken off above; a run never wraps a wrapper)
            Ok(Outcome::Left { paths, remains, .. }) => self.sync.purge.status = left_words(&paths, &remains),
            Err(e) => {
                let msg = format!("Could not remove deleted chat messages from the history: {e}");
                self.sync.purge.status = Some(msg.clone());
                // the same error is told once, not at every run
                if self.sync.purge.last_error.as_deref() != Some(msg.as_str()) {
                    self.sync.purge.last_error = Some(msg.clone());
                    self.toast(msg);
                }
            }
        }
        true
    }

    /// What the report says of the deleted messages whose question about the person's text below them is not answered: they wait for the answer, and the history is not
    /// said to be clean of them (OWN-016).
    fn waiting_for_answer(&self) -> Option<String> {
        let dir = self.vault.as_ref().and_then(|v| purge::existing_store(&v.root))?;
        let asked = match crate::chat::archive::questions::waiting_count(&dir) {
            None => Some("The record of the questions about deleted messages cannot be read: messages may wait for your answer, and the history is not known to be clean".to_string()),
            Some(n) => (n > 0).then(|| format!("{n} deleted message(s) wait for your answer about your text below them: the history is not clean of it yet")),
        };
        // deletions whose note could not be changed yet are not clean either, and nothing says so otherwise (CHAT-578)
        let open = match crate::git::purge::open::count(&dir) {
            None => Some("The list of the deleted messages that wait for a note cannot be read: the history is not known to be clean".to_string()),
            Some(n) => (n > 0).then(|| format!("{n} deleted message(s) wait for a note that could not be changed yet: the history is not clean of them (Shale tries again when it starts, and hourly)")),
        };
        let words: Vec<String> = asked.into_iter().chain(open).collect();
        (!words.is_empty()).then(|| words.join(". "))
    }

    /// The question before each rewrite of the synced history (CHAT-448): what is rewritten, where it is pushed, what
    /// it cannot reach.
    fn purge_dialog(&mut self, ctx: &egui::Context) {
        let Some(a) = self.sync.purge.ask.clone() else { return };
        let mut yes = false;
        let earlier = self.sync.purge.earlier.synced.is_some();
        let resp = crate::dialog::Dialog::new("purge-synced-history", "Remove deleted chat messages from the synced history?").width(520.0).show(ctx, |ui| {
            if earlier {
                crate::theme::paragraph(ui, "This is the second question of the search for messages deleted earlier: the first one changed nothing of the synced history. Only the messages you were shown are cleaned; if the history changed since, nothing is changed and you are asked again from the start.");
            }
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
        // the second question of the new search (CHAT-576) runs the set that was shown, not the queue
        if yes {
            self.sync.purge.ask = None;
            if !self.earlier_confirm() {
                self.purge_start(true);
            }
        } else if resp.should_close() || self.sync.purge.ask.is_none() {
            self.sync.purge.ask = None;
            self.earlier_declined();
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
        Redaction { note: NOTE.into(), event_id: EVENT.into(), also: vec![], files: vec![], blocks_of: None, blocks: vec![], answered: 0, block_ids: vec![] }
    }

    fn wait(app: &mut ShaleApp, ctx: &egui::Context) {
        let end = Instant::now() + test_dir::HANG_GUARD;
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

    // spec: SYNC-165
    #[test]
    fn sync_165_the_look_at_the_queue_does_nothing_while_the_vaults_id_has_to_be_written_and_the_files_are_busy() {
        let (mut app, d) = test_app("purge-id-busy");
        app.sync.git = hermetic();
        let ctx = egui::Context::default();
        let root = d.to_path_buf();
        let dir = purge::store_dir(&root).unwrap();
        purge::queue(&dir, red()).unwrap();
        // the history of this ID is another folder's that has the ID too: the look would give this vault a new one
        let id = history::vault_id(&root).unwrap();
        let other = test_dir::TestDir::new("purge-id-busy-original");
        std::fs::create_dir_all(other.join(".shale")).unwrap();
        std::fs::write(other.join(history::ID_FILE), format!("{id}\n")).unwrap();
        let place = app.usage.places.history.join(&id);
        std::fs::create_dir_all(&place).unwrap();
        std::fs::write(place.join(history::WORKTREE_FILE), format!("{}\n", other.display())).unwrap();
        let lock = app.sync.tree.try_hold().expect("the files are free");
        // (the steps above may have waited for a job of the window; only the look itself may not)
        let waits = app.sync.tree.waits_here();
        app.sync.purge.now = true;
        app.purge_tick(&ctx);
        assert!(!app.sync.purge.running(), "nothing this time");
        assert!(app.sync.purge.now, "what was asked for is still to be done");
        assert_eq!(history::vault_id(&root), Some(id), "nothing was written");
        assert_eq!(app.sync.tree.waits_here(), waits, "the window's thread never waited for the lock");
        drop(lock);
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

    // spec: CHAT-573, CHAT-447
    #[test]
    fn chat_573_a_run_that_was_stopped_is_finished_when_nothing_is_queued_and_a_cancelled_run_keeps_the_queue() {
        let (mut app, d) = test_app("purge-stopped");
        app.sync.git = hermetic();
        app.cfg.chat_hold_hours = 0;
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
        let dir = purge::store_dir(&root).unwrap();
        purge::queue(&dir, red()).unwrap();
        // asked to stop before it starts: nothing is changed and the deletion is still queued
        let cancel = Cancel::default();
        cancel.cancel();
        // the break: in `run_job_with` pass `&Cancel::default()` on to `purge::run_with` (the request is then not looked at): the run purges and the queue is empty
        let out = run_job_with(&git, &root, &history_root, &app.sync_options(), &app.sync.tree, false, &cancel).unwrap();
        assert_eq!(out, Outcome::Stopped);
        assert_eq!(purge::pending(&dir), vec![red()]);
        assert!(holds(&repo));
        // a run that ends after the refs moved: the note is left
        {
            let _hook = purge::on_point(|p| if p == purge::Point::Moved { Err(purge::CRASH.into()) } else { Ok(()) });
            assert_eq!(run_job(&git, &root, &history_root, &app.sync_options(), &app.sync.tree, false).unwrap_err(), purge::CRASH);
        }
        assert!(purge::note_pending(&repo) && holds(&repo));
        // nothing is queued any more, and the next run finishes the old one first (a file test tells that there is a note)
        purge::done(&dir, &[red()], 1).unwrap();
        assert!(purge::pending(&dir).is_empty());
        // the break: in `run_job_with` return `Clean` for an empty queue before `finish_stopped`: the note and the old objects stay
        assert_eq!(run_job(&git, &root, &history_root, &app.sync_options(), &app.sync.tree, false).unwrap(), Outcome::Clean);
        assert!(!holds(&repo) && !purge::note_pending(&repo));
    }

    // spec: CHAT-573, CHAT-447
    #[test]
    fn chat_573_a_note_that_cannot_be_finished_starts_one_run_and_then_waits_for_its_hour() {
        // the break: in `run_wanted` let `note` start a run whatever `ran` and `due` say: a note that cannot be finished starts a run at every look
        assert!(run_wanted(0, true, false, false), "a note starts one run right after the window opened");
        assert!(!run_wanted(0, true, false, true), "after a run the hour holds");
        assert!(run_wanted(0, true, true, true) && run_wanted(2, false, true, true));
        assert!(!run_wanted(0, false, true, false) && !run_wanted(3, false, false, false));
        // the runs, counted: the looks of one hour start one
        let looks = |due: bool, ran: &mut bool| -> usize {
            (0..10)
                .filter(|_| {
                    run_wanted(0, true, due, *ran) && {
                        *ran = true;
                        true
                    }
                })
                .count()
        };
        let mut ran = false;
        assert_eq!(looks(false, &mut ran), 1);
        assert_eq!(looks(false, &mut ran), 0);

        // a run that fails to finish the note writes the time of the run all the same, and the queue is not touched
        let (mut app, d) = test_app("purge-note-fails");
        app.sync.git = hermetic();
        app.cfg.chat_hold_hours = 0;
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
        purge::queue(&dir, red()).unwrap();
        {
            let _hook = purge::on_point(|p| if p == purge::Point::Moved { Err(purge::CRASH.into()) } else { Ok(()) });
            run_job(&git, &root, &history_root, &app.sync_options(), &app.sync.tree, false).unwrap_err();
        }
        assert!(purge::note_pending(&repo));
        let before = purge::last_run(&dir);
        // the clean-up of the note fails (not a crash: an error)
        let _hook = purge::on_point(|p| if p == purge::Point::Cleaned { Err("the collection failed".into()) } else { Ok(()) });
        let e = run_job(&git, &root, &history_root, &app.sync_options(), &app.sync.tree, false).unwrap_err();
        assert!(e.contains("the collection failed"), "{e}");
        assert!(purge::last_run(&dir) >= before && purge::last_run(&dir) > 0 && purge::pending(&dir) == vec![red()], "the time is written, the queue is as it was");
        assert!(purge::note_pending(&repo), "the note stays");
    }

    // spec: CHAT-447, CHAT-573
    #[test]
    fn chat_447_a_folder_that_cannot_be_written_does_not_start_a_run_at_every_look() {
        // the break: in `paced` return false whatever `since_start` says (or take `(0..EVERY_SECS)` for a range that is never met): `last_run` stays 0 on a folder that cannot be written and a run starts at every look
        assert!(!paced(None, false, false), "none started yet");
        assert!(paced(Some(0), false, false) && paced(Some(EVERY_SECS - 1), false, false));
        assert!(!paced(Some(EVERY_SECS), false, false), "the hour is up");
        assert!(!paced(Some(10), true, false), "work was queued since");
        assert!(!paced(Some(10), false, true), "the person asked");
        assert!(!paced(Some(-5), false, false), "a clock that went back holds nothing back");
        // the runs, counted: `last_run` never moves (the folder cannot be written), a look every 30 seconds for two hours: one run in each hour
        let (mut started, mut runs) = (None::<i64>, 0);
        for look in 0..240i64 {
            let now = look * 30;
            if paced(started.map(|at| now - at), false, false) {
                continue;
            }
            runs += 1;
            started = Some(now);
        }
        assert_eq!(runs, 2);
        // new work starts a run at once, once
        let mut seen = 0;
        let mut again = 0;
        for queued in [1, 1, 2, 2, 2, 3] {
            if paced(Some(100), queued > seen, false) {
                continue;
            }
            again += 1;
            seen = queued;
        }
        assert_eq!(again, 3, "each time something new was queued, not at the other looks");
    }

    // spec: CHAT-563, CHAT-447, CHAT-571
    #[test]
    fn chat_563_a_deletion_with_a_path_that_cannot_be_searched_leaves_the_queue_with_a_report_and_is_toasted_once() {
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
        // the break: in `run_job` write the report after `done` (or not at all), or in `purge::run` return `Purged` or `Clean` without the refused paths
        assert!(matches!(&out, Outcome::Left { paths, remains, rest } if paths == &["Notes/outside.png".to_string()] && remains.is_empty() && matches!(**rest, Outcome::Purged { .. })), "{out:?}");
        assert!(purge::pending(&dir).is_empty(), "the deletions are finished except for the path: they leave the queue");
        let report = purge::read_report(&dir).expect("the report was written before they left");
        assert_eq!(report.refused, vec!["Notes/outside.png".to_string()]);
        assert!(app.sync.purge.status.as_deref().is_some_and(|s| s.contains("Notes/outside.png") && s.contains("not known to be clean")), "{:?}", app.sync.purge.status);
        assert_eq!(toasts(&app), 1);
        // the same path again: the report is kept, once, and the path is not toasted again
        purge::queue(&dir, refused.clone()).unwrap();
        let out = finish(&mut app);
        assert!(matches!(&out, Outcome::Left { rest, .. } if **rest == Outcome::Clean), "{out:?}");
        assert!(purge::pending(&dir).is_empty());
        assert_eq!(purge::read_report(&dir).unwrap().refused, vec!["Notes/outside.png".to_string()]);
        assert!(app.sync.purge.status.as_deref().is_some_and(|s| s.contains("Notes/outside.png")));
        assert_eq!(toasts(&app), 1, "told once");
    }

    // spec: CHAT-571, CHAT-447
    #[test]
    fn chat_571_a_deletion_that_leaves_remains_leaves_the_queue_with_a_report_that_survives_and_names_no_text_and_an_error_keeps_it_queued() {
        let (mut app, d) = test_app("purge-report");
        app.sync.git = hermetic();
        app.cfg.chat_hold_hours = 0;
        let ctx = egui::Context::default();
        let root = d.to_path_buf();
        let (git, history_root) = (app.sync.git.clone(), app.usage.places.history.clone());
        let repo = history::locate(&git, &root, &history_root).unwrap();
        history::ensure(&repo).unwrap();
        let id = crate::chat::archive::render::anchor(EVENT);
        // a note of the person's with a copy of the block made by hand: no rule takes it out, so it is said
        let mine = "Chat/Mine.md";
        std::fs::create_dir_all(root.join(NOTE).parent().unwrap()).unwrap();
        std::fs::write(root.join(mine), format!("my words\n\nby hand ^{id}\n")).unwrap();
        for text in [note(false), note(true)] {
            std::fs::write(root.join(NOTE), text).unwrap();
            history::snapshot(&repo, &app.sync_options(), &Request::new(Reason::Save, vec![PathBuf::from(NOTE), PathBuf::from(mine)]), &app.sync.tree, Duration::from_secs(5)).unwrap();
        }
        let dir = purge::store_dir(&root).unwrap();
        purge::queue(&dir, red()).unwrap();
        let finish = |app: &mut ShaleApp| {
            let out = run_job(&git, &root, &history_root, &app.sync_options(), &app.sync.tree, false);
            let at = out.clone();
            app.sync.purge.job = app.busy.spawn(PURGE, "test", move || at, || {});
            wait(app, &ctx);
            out
        };
        let out = finish(&mut app).unwrap();
        // the break: in `run_job` call `done` before `write_report` (or not write it), or in `settled` take `Left` for a run that is tried again
        let Outcome::Left { paths, remains, rest } = &out else { panic!("left: {out:?}") };
        assert!(paths.is_empty() && matches!(**rest, Outcome::Purged { .. }), "{out:?}");
        assert_eq!(remains, &vec![Remain { note: mine.into(), versions: 1, reason: purge::Reason::Copy }]);
        assert!(purge::pending(&dir).is_empty(), "the deletion is finished except for the copy: it leaves the queue");
        let on_disk = std::fs::read_to_string(dir.join("report.json")).expect("the report is a file next to the queue");
        assert!(on_disk.contains("Chat/Mine.md"));
        // nothing of the deleted text, no event id, no block id: not in the report, the status or a toast
        let status = app.sync.purge.status.clone().unwrap_or_default();
        assert!(status.contains("Mine.md") && status.contains("not clean"), "{status}");
        let toasts: Vec<String> = app.toasts.iter().map(|(t, _)| t.clone()).collect();
        for said in [on_disk.as_str(), status.as_str()].into_iter().chain(toasts.iter().map(String::as_str)) {
            assert!(!said.contains("hunter2") && !said.contains(EVENT) && !said.contains(&id), "{said}");
        }
        // a restart of the state reads the report again; the settings show these lines
        app.sync.purge = PurgeState::default();
        app.purge_tick(&ctx);
        assert_eq!(app.sync.purge.report.len(), 1, "{:?}", app.sync.purge.report);
        assert!(app.sync.purge.report[0].contains("Mine.md"));
        // a second run has nothing queued and searches nothing
        purge::BLOBS_READ.with(|c| c.set(0));
        assert_eq!(run_job(&git, &root, &history_root, &app.sync_options(), &app.sync.tree, false), Ok(Outcome::Clean));
        assert_eq!(purge::BLOBS_READ.with(|c| c.get()), 0, "an empty queue reads nothing");
        // the person dismisses it
        app.purge_dismiss_report();
        assert!(app.sync.purge.report.is_empty() && purge::read_report(&dir).is_none());
        assert!(!dir.join("report.json").exists());
        // an error: the deletion stays queued and nothing is reported
        purge::queue(&dir, red()).unwrap();
        let no_git = Git { program: "git-that-is-not-installed".into(), env: vec![] };
        assert!(run_job(&no_git, &root, &history_root, &app.sync_options(), &app.sync.tree, false).is_err());
        assert_eq!(purge::pending(&dir), vec![red()]);
        assert!(purge::read_report(&dir).is_none());
    }

    // spec: CHAT-448
    #[test]
    fn chat_448_what_a_remote_has_is_asked_about_only_when_the_setting_is_on_and_a_failure_is_told() {
        let (mut app, _d) = test_app("purge-ask");
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let a = Assessment { commits: 3, pushed: true, branch: "main".into(), remote: Some("https://example.test/vault.git".into()), tip: Some("abc".into()), unclear: vec![], remains: vec![], digest: String::new() };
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

    /// Every ref of a repository with its commit.
    fn refs(git: &Git, dir: &Path) -> String {
        git.ok(dir, &["for-each-ref", "--format=%(refname) %(objectname)"].map(std::ffi::OsStr::new)).unwrap().text()
    }

    // spec: CHAT-586, SYNC-264
    #[test]
    fn chat_586_no_rewrite_of_the_history_starts_while_a_drive_is_away_and_the_queue_runs_when_it_is_back() {
        // the break: take `drives::check` out of `run_job_with`: the first run rewrites the history
        let (mut app, d) = test_app("purge-away");
        app.sync.git = hermetic();
        app.cfg.chat_hold_hours = 0;
        let root = d.to_path_buf();
        let far = root.join("Far");
        let (git, history_root) = (app.sync.git.clone(), app.usage.places.history.clone());
        let repo = history::locate(&git, &root, &history_root).unwrap();
        history::ensure(&repo).unwrap();
        std::fs::create_dir_all(root.join(NOTE).parent().unwrap()).unwrap();
        std::fs::create_dir(&far).unwrap();
        std::fs::write(far.join("Mine.md"), "my words\n").unwrap();
        crate::git::drives::testing::mount(&far);
        for text in [note(false), note(true)] {
            std::fs::write(root.join(NOTE), text).unwrap();
            history::snapshot(&repo, &app.sync_options(), &Request::new(Reason::Save, vec![PathBuf::from(NOTE), PathBuf::from("Far/Mine.md")]), &app.sync.tree, Duration::from_secs(5)).unwrap();
        }
        let dir = purge::store_dir(&root).unwrap();
        purge::queue(&dir, red()).unwrap();
        // the drive goes: an empty folder is at its place
        crate::git::drives::testing::unmount(&far);
        std::fs::remove_file(far.join("Mine.md")).unwrap();
        let before = repo.run_for_test(&["rev-list", "--all"]);
        for confirmed in [false, true] {
            let why = run_job(&git, &root, &history_root, &app.sync_options(), &app.sync.tree, confirmed).unwrap_err();
            assert!(why.contains("the folder \"Far\""), "{why}");
            assert_eq!(repo.run_for_test(&["rev-list", "--all"]), before, "no commit was made or replaced");
            assert_eq!(purge::pending(&dir).len(), 1, "it stays queued");
        }
        assert!(purge::last_run(&dir) > 0, "the next try waits for its hour");
        // it is back
        std::fs::write(far.join("Mine.md"), "my words\n").unwrap();
        crate::git::drives::testing::mount(&far);
        let out = run_job(&git, &root, &history_root, &app.sync_options(), &app.sync.tree, false);
        crate::git::drives::testing::unmount(&far);
        assert!(matches!(&out, Ok(Outcome::Purged { .. })), "{out:?}");
        assert!(purge::pending(&dir).is_empty() && repo.run_for_test(&["rev-list", "--all"]) != before);
    }

    /// A vault with a repository of its own that Shale uses, whose history holds the deleted message, with the deletion in the queue.
    fn own_repo_scene(tag: &str) -> (ShaleApp, test_dir::TestDir, history::Repo, PathBuf) {
        let (mut app, d) = test_app(tag);
        app.sync.git = hermetic();
        app.cfg.chat_hold_hours = 0;
        let root = d.to_path_buf();
        app.sync.git.ok(&root, &["init", "--quiet"].map(std::ffi::OsStr::new)).unwrap();
        crate::git::known::trust(&root).unwrap();
        let repo = history::locate(&app.sync.git, &root, &app.usage.places.history).unwrap();
        assert!(repo.git_dir.is_none(), "the vault's own repository");
        std::fs::create_dir_all(root.join(NOTE).parent().unwrap()).unwrap();
        for text in [note(false), note(true)] {
            std::fs::write(root.join(NOTE), text).unwrap();
            history::snapshot(&repo, &app.sync_options(), &Request::new(Reason::Save, vec![PathBuf::from(NOTE)]), &app.sync.tree, Duration::from_secs(5)).unwrap();
        }
        let dir = purge::store_dir(&root).unwrap();
        purge::queue(&dir, red()).unwrap();
        (app, d, repo, dir)
    }

    fn holds_secret(repo: &history::Repo) -> bool {
        repo.run_for_test(&["cat-file", "--batch-all-objects", "--batch"]).contains("hunter2")
    }

    /// Writes `text` into the repository as `git add` does, with no commit and no index that names it; returns its id.
    fn write_loose(root: &Path, repo: &history::Repo, text: &str) -> String {
        std::fs::write(root.join("loose.txt"), text).unwrap();
        let id = repo.run_for_test(&["hash-object", "-w", "loose.txt"]).trim().to_string();
        std::fs::remove_file(root.join("loose.txt")).unwrap();
        id
    }

    // spec: CHAT-590
    #[test]
    fn chat_590_what_git_add_left_of_a_deleted_message_goes_and_everything_else_that_no_commit_names_stays() {
        // the break: take the call of `loose::sweep` out of `purge::held_too`: the run says Purged and the text is still in `.git`
        let (app, d, repo, dir) = own_repo_scene("purge-own-loose");
        let root = d.to_path_buf();
        // a version that only the add of a sync wrote: neither history has it
        write_loose(&root, &repo, &note(true).replace("hello", "hello again"));
        // (the break for this one: remove every blob that no ref reaches) what the person may want to get back, and a version of the note without the message's text
        let mine = write_loose(&root, &repo, "my lost words\n");
        let clean = write_loose(&root, &repo, &crate::note_rules::redact(&note(true).replace("hello", "hello once more"), EVENT).unwrap());
        assert!(holds_secret(&repo));
        let out = run_job(&app.sync.git, &root, &app.usage.places.history, &app.sync_options(), &app.sync.tree, false);
        assert!(matches!(out, Ok(Outcome::Purged { .. })), "{out:?}");
        assert!(purge::pending(&dir).is_empty() && !holds_secret(&repo));
        for id in [mine, clean] {
            assert_eq!(repo.run_for_test(&["cat-file", "-t", &id]).trim(), "blob", "it stays");
        }
    }

    // spec: CHAT-590, CHAT-571
    #[test]
    fn chat_590_what_git_has_in_a_pack_is_said_and_not_called_done() {
        // the break: in `loose::sweep` leave out the second `outside` and say nothing of `found`: the outcome is Purged without a word of what is left
        let (app, d, repo, _dir) = own_repo_scene("purge-own-packed");
        let root = d.to_path_buf();
        repo.run_for_test(&["repack", "-a", "-d", "-k", "-q"]);
        let out = run_job(&app.sync.git, &root, &app.usage.places.history, &app.sync_options(), &app.sync.tree, false);
        assert!(holds_secret(&repo), "the pack is not touched");
        let Ok(Outcome::Left { remains, .. }) = &out else { panic!("left: {out:?}") };
        assert!(remains.iter().any(|r| r.note == NOTE && r.reason == purge::Reason::KeptByGit), "{remains:?}");
    }

    // spec: CHAT-586, CHAT-448
    #[test]
    fn chat_586_a_yes_to_the_synced_history_pushes_nothing_while_a_drive_is_away() {
        // the break: take `drives::check` out of `run_job_with` **and** the look out of `gitsync::sync`: the branch of the remote is replaced
        let (mut app, d) = test_app("purge-away-synced");
        app.sync.git = hermetic();
        app.cfg.chat_hold_hours = 0;
        let git = app.sync.git.clone();
        let (v, remote) = (d.join("vault"), d.join("remote.git"));
        let far = v.join("Far");
        let tree = crate::git::TreeLock::for_vault(&v);
        std::fs::create_dir_all(&remote).unwrap();
        std::fs::create_dir_all(v.join(NOTE).parent().unwrap()).unwrap();
        std::fs::create_dir(&far).unwrap();
        git.ok(&remote, &["init", "--quiet", "--bare"].map(std::ffi::OsStr::new)).unwrap();
        gitsync::connect(crate::git::TreeGuard::shared_test(), &git, &v, remote.to_str().unwrap()).unwrap();
        std::fs::write(far.join("Mine.md"), "my words\n").unwrap();
        std::fs::write(v.join(NOTE), note(true)).unwrap();
        crate::git::drives::testing::mount(&far);
        assert!(gitsync::sync(&git, &v, &app.sync_options(), &tree).unwrap().pushed);
        let dir = purge::store_dir(&v).unwrap();
        purge::queue(&dir, red()).unwrap();
        crate::git::drives::testing::unmount(&far);
        std::fs::remove_file(far.join("Mine.md")).unwrap();
        let before = (refs(&git, &v), refs(&git, &remote));
        assert!(before.1.contains("refs/heads/"), "{}", before.1);
        let why = run_job(&git, &v, &app.usage.places.history, &app.sync_options(), &tree, true).unwrap_err();
        assert!(why.contains("the folder \"Far\""), "{why}");
        assert_eq!((refs(&git, &v), refs(&git, &remote)), before, "nothing was rewritten or pushed");
        assert_eq!(purge::pending(&dir).len(), 1);
    }

    // spec: CHAT-578, CHAT-571, CHAT-447
    #[test]
    fn chat_578_a_note_that_could_not_be_cleaned_stays_in_the_report_through_the_run_of_the_queue_and_a_restart_once_and_no_status_says_clean() {
        // the break: in `report` (chat/archive/purge.rs) do not write the entries, or in `purge_collect` leave out `open_words` (the status then says "Removed" alone), or in `run_job` replace the report instead of merging into it
        let (mut app, d) = test_app("purge-left");
        app.sync.git = hermetic();
        app.cfg.chat_hold_hours = 0;
        let ctx = egui::Context::default();
        let root = d.to_path_buf();
        let (git, history_root) = (app.sync.git.clone(), app.usage.places.history.clone());
        let repo = history::locate(&git, &root, &history_root).unwrap();
        history::ensure(&repo).unwrap();
        let id = crate::chat::archive::render::anchor(EVENT);
        std::fs::create_dir_all(root.join(NOTE).parent().unwrap()).unwrap();
        for text in [note(false), note(true)] {
            std::fs::write(root.join(NOTE), text).unwrap();
            history::snapshot(&repo, &app.sync_options(), &Request::new(Reason::Save, vec![PathBuf::from(NOTE)]), &app.sync.tree, Duration::from_secs(5)).unwrap();
        }
        // another note, in UTF-16, holds the block id: it cannot be cleaned
        let mut wide = vec![0xff, 0xfe];
        wide.extend(format!("a copy ^{id}\n").encode_utf16().flat_map(u16::to_le_bytes));
        std::fs::write(root.join("Wide.md"), &wide).unwrap();
        // the deletion is followed in the window: the steps run, what failed is in the report, the deletion is queued all the same
        for _ in 0..2 {
            let vault = app.vault.as_mut().unwrap();
            let mut io = crate::app::chat_archive::app_io!(app, vault, Some(crate::git::TreeGuard::shared_test()));
            crate::chat::archive::purge::after_deletion(&mut io, Path::new(NOTE), EVENT, "The password is hunter2").unwrap();
        }
        let dir = purge::store_dir(&root).unwrap();
        let entry = Remain { note: "Wide.md".into(), versions: 1, reason: purge::Reason::FileUndecodable };
        assert_eq!(crate::git::purge::open::read(&dir).unwrap().len(), 1, "the note waits to be tried again");
        assert_eq!(purge::read_report(&dir).unwrap().remains, vec![entry.clone()], "the same note and reason once");
        assert_eq!(purge::pending(&dir).len(), 1, "the deletion is queued");
        // the run of the queue: the history is purged, the entry stays, and the status does not say that it is clean
        let at = run_job(&git, &root, &history_root, &app.sync_options(), &app.sync.tree, false);
        assert!(matches!(&at, Ok(Outcome::Purged { .. })), "{at:?}");
        app.sync.purge.job = app.busy.spawn(PURGE, "test", move || at, || {});
        wait(&mut app, &ctx);
        assert_eq!(purge::read_report(&dir).unwrap().remains, vec![entry.clone()], "a run of the queue does not drop it");
        let status = app.sync.purge.status.clone().unwrap_or_default();
        assert!(status.contains("still open") && status.contains("wait for a note"), "{status}");
        // a restart reads it again; nothing of the text, the id or the event is in the file, the status or a toast
        app.sync.purge = PurgeState::default();
        app.purge_tick(&ctx);
        assert_eq!(app.sync.purge.report.len(), 1, "{:?}", app.sync.purge.report);
        let on_disk = std::fs::read_to_string(dir.join("report.json")).unwrap();
        let toasts: Vec<String> = app.toasts.iter().map(|(t, _)| t.clone()).collect();
        for said in [on_disk.as_str(), status.as_str()].into_iter().chain(toasts.iter().map(String::as_str)) {
            assert!(!said.contains("hunter2") && !said.contains(EVENT) && !said.contains(&id), "{said}");
        }
        // the entry stays until it is dismissed: another run of an empty queue does not remove it
        assert_eq!(run_job(&git, &root, &history_root, &app.sync_options(), &app.sync.tree, false), Ok(Outcome::Clean));
        assert_eq!(purge::read_report(&dir).unwrap().remains, vec![entry]);
        app.purge_dismiss_report();
        assert!(purge::read_report(&dir).is_none() && app.sync.purge.report.is_empty());
        // a line that appears while the window is open is told once, by the look of the next frame
        app.sync.purge.looked = None;
        app.purge_tick(&ctx);
        let before = app.toasts.len();
        purge::write_report(&dir, &[Remain { note: "Later.md".into(), versions: 1, reason: purge::Reason::NotRead }], &[], 1).unwrap();
        for _ in 0..2 {
            app.sync.purge.looked = None;
            app.purge_tick(&ctx);
        }
        assert_eq!(app.toasts.len(), before + 1, "told once");
        assert!(app.toasts.iter().any(|(t, _)| t.contains("Later.md") && t.contains("not clean")));
    }
}
