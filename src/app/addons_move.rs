//! The one-time move of the source folders into the addons folder, in the window (ADDON-020 to
//! ADDON-023, ADDON-027 to ADDON-030, ADDON-041, ADR-0058 §5): when a vault is opened, and with **Move now**, the
//! window looks at what lies outside the addons folder and runs [`crate::addons::migrate::run`] as a
//! background job with progress and Cancel (JOB-001). **This is the one place that calls `run`** (a test scans for it): the command
//! line never moves. **Shale asks first** (ADDON-041, owner decision 2026-12-15): while this device has no recorded yes for the vault's
//! resolved path ([`consent`], kept in the device settings and never in the vault) and there is something to move, or a journal of an
//! interrupted move, nothing of the folder is changed, read for repair or removed; the question says what would move (counted in the background,
//! read only), and Move is the yes, Not now changes nothing and is asked again at the next start. Until the answer the sources and the
//! add-ons write nothing ([`ShaleApp::sources_blocked`]). The job holds the tree lock of the vault, so the
//! window writes no note and no sync runs while it works; an interrupted run is taken up again before
//! any sync (the journal is in the device-local state). When it has ended the window follows the moves
//! (open tabs, the index), converts the settings that named an old folder, writes the marker into the
//! vault's settings and keeps one history snapshot of the move.

use super::ShaleApp;
use crate::addons::migrate::preview::{self, Preview};
use crate::addons::migrate::{self, consent, journal, open_links, Inputs, Report};
use crate::busy::{self, Key};
use crate::git;
use crate::git::history::{self, Outcome, Reason, Request};
use crate::i18n::{tr, tr_args, tr_count};
use eframe::egui;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, TryRecvError};
use std::sync::Arc;
use std::time::Duration;

/// How long the window waits for the result of a move that has ended: it is sent at once, so this only guards against a hang.
const RESULT_WAIT: Duration = Duration::from_secs(30);

/// The move as a task (JOB-003): it can be stopped between two notes; what is not moved is moved at the next start.
pub(crate) const ADDONS_MOVE: Key = Key::new("addons-move");

/// What the job brings back: what it moved and the snapshot it made of it.
pub(crate) struct Done {
    pub(crate) report: Report,
    /// The history snapshot of the move: its id, None when there was no history or nothing for it, or why it was not made.
    pub(crate) snapshot: Result<Option<String>, String>,
}

/// Where the window is with the question before the first move of a vault (ADDON-041).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Phase {
    /// The folder was not looked at yet: nothing may write into a source (from the first frame of an opened vault).
    #[default]
    Unlooked,
    /// Something is to be moved and there is no yes: the count runs in the background.
    Counting,
    /// The question is open (or waits for the window to be free of another dialog).
    Asking,
    /// The person said Not now: nothing moves and nothing is written into a source until Move now, or the next start.
    Declined,
    /// Nothing to ask: nothing to move, or a recorded yes, or the move was answered with yes.
    Open,
}

/// What the question shows.
#[derive(Clone, Debug)]
pub(crate) struct Question {
    /// The vault's folder.
    pub root: PathBuf,
    /// What would move, or why it could not be counted.
    pub preview: Result<Preview, String>,
}

impl Question {
    /// The body of the dialog (ADDON-041): the folder with its full path, what moves from where to where, how many notes get their links
    /// rewritten, and that nothing was changed yet.
    pub(crate) fn show(&self, ui: &mut egui::Ui) {
        let path = consent::key(&self.root);
        crate::theme::paragraph(ui, tr_args("addons-move-folder", &[("path", path.as_str())]));
        match &self.preview {
            Err(why) => {
                crate::theme::problem(ui, tr_args("addons-move-count-failed", &[("why", why.as_str())]));
            }
            Ok(p) => {
                if p.interrupted {
                    crate::theme::problem(ui, tr("addons-move-interrupted"));
                }
                for g in &p.groups {
                    let from = if g.from.is_empty() { tr("addons-move-top-folder") } else { g.from.clone() };
                    let (notes, files) = (tr_count("addons-move-notes", g.notes), tr_count("addons-move-files", g.files));
                    crate::theme::paragraph(ui, tr_args("addons-move-group", &[("notes", notes.as_str()), ("files", files.as_str()), ("from", from.as_str()), ("to", g.to.as_str())]));
                }
                if p.left_files > 0 {
                    crate::theme::paragraph(ui, tr_count("addons-move-left-files", p.left_files));
                }
                if p.rewritten > 0 {
                    crate::theme::paragraph(ui, tr_count("addons-move-rewrite", p.rewritten));
                }
                if p.open_links > 0 {
                    crate::theme::paragraph(ui, tr_count("addons-move-open-links", p.open_links));
                }
            }
        }
        crate::theme::hint(ui, tr("addons-move-hint"));
    }
}

/// What the window keeps of the move.
#[derive(Default)]
pub struct MoveState {
    job: Option<(PathBuf, busy::Job<Result<Done, String>>)>,
    /// Set by the job of `job` right after it took the tree lock (#1372). See [`MoveState::ended_unfollowed`].
    locked: Arc<AtomicBool>,
    /// The vault (its `uid`) that `phase` is about.
    uid: Option<u64>,
    /// How far the question of that vault is (ADDON-041).
    pub(crate) phase: Phase,
    /// The count for the question, running in the background (read only).
    counting: Option<mpsc::Receiver<Result<Preview, String>>>,
    /// The open question.
    pub(crate) question: Option<Question>,
    /// "Move now" was clicked, or Move in the question: both are the yes. It names the vault (its `uid`) that was open at the click, and a click that
    /// meets another open vault is dropped, never taken as the yes for that one ([`ShaleApp::addons_move_now`]).
    pub now: Option<u64>,
    /// A journal of an interrupted move is in the vault's folder: set when the folder is looked at and when a run was collected (not looked for every
    /// frame). The sources wait for it, and Move now goes on with it.
    journal_left: bool,
    /// The yes was given but the start was refused (another job holds the vault or the key): tried again on a later tick, with what `asked` says.
    pending: Option<bool>,
    /// What the last run said, for Settings → Vault.
    pub last: Option<String>,
    /// The last run, or the one before it, left files that could not be moved (the list is kept in the device-local state).
    pub left_over: bool,
    /// The notes whose links still name an old place, with the reason (the list in the device-local state, ADDON-042): shown in Settings → Vault.
    /// They block neither the sources nor the sync.
    pub open_links: Vec<open_links::Open>,
    /// The toast for open links was shown in this session (a start that only tries them again says it once; the list stays in Settings).
    warned_open: bool,
    /// The warning "update Shale" was shown for this vault.
    warned: bool,
}

impl MoveState {
    /// Settings → Vault shows Move now while something is going on or there is something to say or to try again (ADDON-030), and while the
    /// answer to the question is open, when its click is the yes (ADDON-041).
    pub fn shows_button(&self) -> bool {
        self.running() || self.last.is_some() || self.left_over || !self.open_links.is_empty() || self.answer_open() || self.journal_left || self.pending.is_some()
    }

    pub fn running(&self) -> bool {
        self.job.is_some()
    }

    /// The question is being counted, is open or was answered with Not now.
    pub(crate) fn answer_open(&self) -> bool {
        matches!(self.phase, Phase::Counting | Phase::Asking | Phase::Declined)
    }

    /// The question is open.
    pub(crate) fn asking(&self) -> bool {
        self.phase == Phase::Asking
    }

    /// Not now: nothing changes; the question is not asked again in this session.
    pub(crate) fn not_now(&mut self) {
        if self.phase == Phase::Asking {
            self.phase = Phase::Declined;
        }
    }

    /// Where the question of the vault `uid` is.
    fn phase_of(&self, uid: u64) -> Phase {
        if self.uid == Some(uid) {
            self.phase
        } else {
            Phase::Unlooked
        }
    }

    /// Another vault, or none: the question starts again.
    fn forget(&mut self) {
        self.uid = None;
        self.phase = Phase::Unlooked;
        self.counting = None;
        self.question = None;
        self.journal_left = false;
        self.pending = None;
        self.open_links.clear();
        self.warned_open = false;
    }

    /// Has the move ended without the window following it (#1372)? Only to be asked by a caller that **holds the tree lock**: the job holds that lock
    /// from before it reads the vault until it has moved everything, then lets go and sends its result, and the files are at their new paths while
    /// the buffers are still at the old ones until the window follows. With the lock in hand, a job that is there and marked has taken the lock and
    /// let go of it, so it has ended and is not followed yet: nothing may be saved at a path from before, because that would make the old file
    /// again (a missing file is no conflict). A job that is there and not marked has not begun (it reads the vault only after it has the lock), so
    /// saving now is safe, and the job then waits for the lock. Without the lock the answer means nothing: the job may be at work.
    pub(crate) fn ended_unfollowed(&self) -> bool {
        self.job.is_some() && self.locked.load(Ordering::SeqCst)
    }
}

/// What a test says to the job of [`ShaleApp::addons_move_test_job`], and what it hears from it.
#[cfg(test)]
pub(crate) struct MoveGates {
    pub go: std::sync::mpsc::Sender<()>,
    pub started: std::sync::mpsc::Receiver<()>,
    pub release: std::sync::mpsc::Sender<()>,
    pub ended: std::sync::mpsc::Receiver<()>,
}

/// How the job of [`ShaleApp::addons_move_test_job_ending`] ends.
#[cfg(test)]
pub(crate) enum TestEnd {
    Done(Box<Report>),
    Error(String),
    Panic,
}

#[cfg(test)]
impl MoveGates {
    /// Let the job run to its end: it takes the lock, `while_held` runs (the test moves the files as the job would), then it lets go of the lock and
    /// ends. The window has not followed it then.
    pub(crate) fn run_to_the_end(&self, while_held: impl FnOnce()) {
        let wait = test_dir::HANG_GUARD;
        self.go.send(()).unwrap();
        self.started.recv_timeout(wait).unwrap();
        while_held();
        self.release.send(()).unwrap();
        self.ended.recv_timeout(wait).unwrap();
    }

    /// Let the job take the lock and keep it: the move runs for longer than any wait.
    pub(crate) fn hold_the_lock(&self) {
        self.go.send(()).unwrap();
        self.started.recv_timeout(test_dir::HANG_GUARD).unwrap();
    }
}

/// The value of a job: the message of a panic is a failure of the move.
fn flatten(r: Result<Result<Done, String>, String>) -> Result<Done, String> {
    r.unwrap_or_else(|e| Err(format!("the move stopped with an internal error: {e}")))
}

/// Every path a run touched, for its history snapshot: where things were, where they are, and the notes whose links changed.
fn paths_of(report: &Report) -> Vec<PathBuf> {
    report.moves.iter().flat_map(|(from, to)| [from.clone(), to.clone()]).chain(report.rewritten.iter().cloned()).collect()
}

impl ShaleApp {
    /// What the sources must not do now (ADDON-028, ADDON-041): the vault was moved by a newer Shale than this one, the move is running, or the
    /// move was not answered yet (not looked at, being counted, asked, or Not now). None: the sources may write. A window that never runs the move
    /// (a test or screenshot run, `persist_config` off) does not wait for it.
    pub(crate) fn sources_blocked(&self) -> Option<String> {
        if migrate::needs_update(&self.vdata.settings) {
            return Some("This vault's source folders were moved by a newer Shale. Update Shale; until then nothing is written into the sources.".into());
        }
        if self.addons_move.running() {
            return Some("The source folders are being moved into the addons folder; try again when that is done.".to_string());
        }
        let uid = self.vault.as_ref().filter(|_| self.persist_config).map(|v| v.uid)?;
        match self.addons_move.phase_of(uid) {
            Phase::Open if self.addons_move.journal_left => {
                Some("A move of this vault's source folders was interrupted and has not ended. Until it has (Move now in Settings → Vault goes on with it), nothing is written into the sources.".to_string())
            }
            Phase::Open if self.addons_move.pending.is_some() => Some("The move of this vault's source folders starts as soon as what else holds the vault has ended; until then nothing is written into the sources.".to_string()),
            Phase::Open => None,
            Phase::Unlooked | Phase::Counting => Some("Shale is looking at this vault's source folders before anything is written into them; try again in a moment.".to_string()),
            Phase::Asking => {
                Some("Shale asks before it moves this vault's source folders into the addons folder for the first time. Until you answer (Move now in Settings → Vault is a yes), nothing is written into the sources.".to_string())
            }
            Phase::Declined => Some(
                "You chose Not now for moving this vault's source folders into the addons folder. Until you move them (Move now in Settings → Vault), nothing is written into the sources; Shale asks again at the next start.".to_string(),
            ),
        }
    }

    /// What the move needs of the settings of the open vault.
    pub(crate) fn addons_inputs(&self) -> Option<Inputs> {
        let root = &self.vault.as_ref()?.root;
        let clip_here = self.cfg.clipper.vault_path(&self.cfg.vaults).is_some_and(|v| &v == root || crate::known_vaults::canonical(&v) == crate::known_vaults::canonical(root));
        Some(Inputs { settings: self.vdata.settings.clone(), chat: self.cfg.chat_archive_folder.clone(), clips: clip_here.then(|| self.cfg.clipper.folder().to_string()), social: self.vdata.state.last_social_folder.clone() })
    }

    /// Every frame: collect a finished move, and when a vault has just been opened, look whether anything is to be moved (ADDON-029: at
    /// every start), take up an interrupted run first (ADDON-023), or warn that a newer Shale moved the vault (ADDON-028). **Without a recorded
    /// yes of this device nothing is moved, repaired or removed: the person is asked first (ADDON-041).**
    pub(crate) fn addons_move_tick(&mut self, ctx: &egui::Context) {
        if self.addons_move_collect(ctx) {
            return;
        }
        let Some((root, uid)) = self.vault.as_ref().map(|v| (v.root.clone(), v.uid)) else {
            self.addons_move.forget();
            return;
        };
        if self.addons_move.uid != Some(uid) {
            self.addons_move.forget();
            self.addons_move.uid = Some(uid);
        }
        self.addons_move_counted(ctx);
        // a click that was made in another vault is none for this one
        let asked = std::mem::take(&mut self.addons_move.now) == Some(uid);
        // a start that was refused is tried again, without a second question; the sources wait until it ran
        if !asked && self.addons_move.phase == Phase::Open {
            if let Some(was_asked) = self.addons_move.pending.take() {
                if !self.addons_move_start(was_asked) {
                    self.addons_move.pending = Some(was_asked);
                    ctx.request_repaint_after(std::time::Duration::from_millis(500));
                }
                return;
            }
        }
        if self.addons_move.phase != Phase::Unlooked && !asked {
            self.addons_move_show_question();
            return;
        }
        if !self.persist_config && !asked {
            return;
        }
        self.addons_move.left_over = !migrate::retry::read(&root).is_empty();
        self.addons_move.journal_left = journal::interrupted(&root);
        let open = open_links::peek(&root);
        self.addons_move.open_links = open.entries.clone();
        if migrate::needs_update(&self.vdata.settings) {
            if !self.addons_move.warned {
                self.addons_move.warned = true;
                self.toast("This vault's source folders were moved by a newer Shale. Update Shale: until then it writes nothing into the sources.");
            }
            self.addons_move.phase = Phase::Open;
            return;
        }
        let Some(inputs) = self.addons_inputs() else { return };
        if asked {
            // Move now, or Move in the question: the click is the yes
            self.addons_move_yes(&root, true);
            return;
        }
        let todo = self.vault.as_ref().is_some_and(|v| !migrate::plan::make(v, &inputs).is_empty());
        // open links alone are something to do: they are tried again (ADDON-042); a list that is damaged or unreadable is dealt with by a run, after the yes
        let given = consent::is_given(&self.cfg.addons_move_yes, &root);
        let open_left = !open.entries.is_empty();
        if !todo && !self.addons_move.journal_left && !open_left && !(given && (open.damaged || open.unreadable.is_some())) {
            self.addons_move.phase = Phase::Open;
            return;
        }
        if given {
            self.addons_move.phase = Phase::Open;
            if !self.addons_move_start(false) {
                self.addons_move.pending = Some(false);
            }
            return;
        }
        self.addons_move_ask(root, inputs, todo);
    }

    /// The person said yes for the vault at `root`: it is saved first, and only then does anything change. A yes that cannot be saved moves
    /// nothing and is said (ADDON-041).
    fn addons_move_yes(&mut self, root: &Path, asked: bool) {
        if let Err(e) = self.addons_move_keep_yes(root) {
            let line = format!("Nothing was moved: the answer could not be saved ({e}). The source folders stay as they are; try Move now again in Settings → Vault.");
            self.addons_move.last = Some(line.clone());
            self.toast_setting(line, "vault.addons_folder");
            if self.addons_move.phase == Phase::Unlooked {
                self.addons_move.phase = Phase::Declined;
            }
            return;
        }
        self.addons_move.phase = Phase::Open;
        self.addons_move.counting = None;
        self.addons_move.question = None;
        // (a start that waited is replaced by this one, so the move never runs twice for one yes)
        self.addons_move.pending = if self.addons_move_start(asked) { None } else { Some(asked) };
        if self.addons_move.pending.is_some() && self.unsaved_while_busy() {
            self.toast(crate::i18n::tr("flush-busy"));
        }
    }

    /// The question before the first move of the source folders: the yes is Move (saved before anything changes, ADDON-041); Not now, Esc and the close box
    /// change nothing. Whether the dialog stays open.
    pub(crate) fn addons_move_dialog(&mut self, ctx: &egui::Context) -> bool {
        let question = self.addons_move.question.clone();
        let (mut yes, mut not_now) = (false, false);
        let resp = crate::dialog::Dialog::new("addons-move", tr("addons-move-title")).width(560.0).show(ctx, |ui| {
            if let Some(q) = &question {
                q.show(ui);
            }
            ui.horizontal(|ui| {
                if ui.button(egui::RichText::new(tr("addons-move-yes")).strong()).on_hover_text(tr("addons-move-yes-hover")).clicked() {
                    yes = true;
                }
                if ui.button(tr("addons-move-not-now")).on_hover_text(tr("addons-move-not-now-hover")).clicked() {
                    not_now = true;
                }
            });
        });
        if yes {
            // the tick takes it from here, as with Move now in Settings → Vault
            self.addons_move_now();
            return false;
        } else if not_now || resp.should_close() || !self.addons_move.asking() {
            self.addons_move.not_now();
            return false;
        }
        true
    }

    /// "Move now" in Settings → Vault, or Move in the question: the yes of the person for the vault that is open now.
    pub(crate) fn addons_move_now(&mut self) {
        self.addons_move.now = self.vault.as_ref().map(|v| v.uid);
    }

    /// Record the yes of this device for the vault at `root` in the device settings and save them, before the first change of a move.
    pub(super) fn addons_move_keep_yes(&mut self, root: &Path) -> Result<(), String> {
        if consent::is_given(&self.cfg.addons_move_yes, root) {
            return Ok(());
        }
        let saves = self.keeps_config_file();
        if saves && self.cfg.read_only {
            return Err("the settings file of this computer cannot be written".into());
        }
        consent::give(&mut self.cfg.addons_move_yes, root);
        if saves {
            // taken in first, never over a change of another program (CFG-095): the file's value may win over the yes, so it is looked at after the save
            if let Err(e) = self.save_settings_merged() {
                consent::withdraw(&mut self.cfg.addons_move_yes, root);
                return Err(e);
            }
            self.settings_file_written();
            if self.cfg.read_only || !consent::is_given(&self.cfg.addons_move_yes, root) {
                return Err("the yes could not be kept in the settings file of this computer: another program changed it, or it cannot be read".into());
            }
        }
        Ok(())
    }

    /// Something is to be moved (`todo`) or a journal is there, and there is no yes: ask. The count runs in the background; a journal alone is
    /// not read at all, the question only says that a move was interrupted.
    fn addons_move_ask(&mut self, root: PathBuf, inputs: Inputs, todo: bool) {
        self.addons_move.question = None;
        if !todo {
            let preview = Preview { interrupted: self.addons_move.journal_left, open_links: self.addons_move.open_links.len(), ..Preview::default() };
            self.addons_move.question = Some(Question { root, preview: Ok(preview) });
            self.addons_move.phase = Phase::Asking;
            return;
        }
        let (tx, rx) = mpsc::channel();
        let repaint = self.ctx.clone();
        let job_root = root.clone();
        let spawned = std::thread::Builder::new().name("addons-move-count".into()).spawn(move || {
            let counted = crate::vault::Vault::open_existing(&job_root).map(|v| preview::make(&v, &inputs)).map_err(|e| format!("the vault could not be read: {e}"));
            let _ = tx.send(counted);
            if let Some(c) = repaint {
                c.request_repaint();
            }
        });
        match spawned {
            Ok(_) => {
                self.addons_move.counting = Some(rx);
                self.addons_move.phase = Phase::Counting;
            }
            Err(e) => {
                self.addons_move.question = Some(Question { root, preview: Err(format!("the count could not be started: {e}")) });
                self.addons_move.phase = Phase::Asking;
            }
        }
    }

    /// The count of the question came in: the question opens.
    fn addons_move_counted(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.addons_move.counting else { return };
        let preview = match rx.try_recv() {
            Ok(p) => p,
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
                return;
            }
            Err(TryRecvError::Disconnected) => Err("the count stopped unexpectedly".into()),
        };
        self.addons_move.counting = None;
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        if self.addons_move.phase == Phase::Counting {
            self.addons_move.question = Some(Question { root, preview });
            self.addons_move.phase = Phase::Asking;
        }
    }

    /// The question is a dialog; it opens as soon as no other dialog is open, and not again after Not now.
    fn addons_move_show_question(&mut self) {
        if self.addons_move.phase == Phase::Asking && self.addons_move.question.is_some() && self.modal.is_none() {
            self.open_modal(super::Modal::AddonsMove);
        }
    }

    /// Start the move in the background. `asked`: the person clicked Move now, so an empty result is told. False: nothing started.
    pub(crate) fn addons_move_start(&mut self, asked: bool) -> bool {
        if self.addons_move.running() || self.move_job.running() || self.vault.is_none() || self.remote_changes_vault() {
            return false;
        }
        if self.unsaved_while_busy() {
            return false;
        }
        let Some(inputs) = self.addons_inputs() else { return false };
        // (the key is taken before anything is written: a start that is refused changes nothing)
        let Some(mut task) = self.busy.begin(ADDONS_MOVE, "Moving the source folders into the addons folder…") else { return false };
        // what is typed is saved first; what could not be saved stays where it is (ADDON-023), and while the files are busy nothing starts (DATA-039)
        if self.flush_all().is_err_and(|unsaved| unsaved.busy) {
            return false;
        }
        self.remember_open_files();
        // the update of the group lists that runs or waits for the lock names the notes where they are now: what it has not done waits for the move to be followed (VAULT-077)
        self.groups_before_move();
        let skip: HashSet<PathBuf> = self.dirty_buffers().into_iter().collect();
        let root = self.vault.as_ref().map(|v| v.root.clone()).unwrap_or_default();
        let hist = if self.history_active() { self.history_job_data() } else { None };
        // (the notes as they are before the move: the snapshot of the start is of them)
        let open = self.history_open_notes();
        let tree = self.sync.tree.clone();
        let ctx = self.ctx.clone();
        let cancel = task.cancellable();
        let labeller = task.labeller();
        let job_root = root.clone();
        let locked = Arc::new(AtomicBool::new(false));
        let marked = locked.clone();
        let job = task.run(
            move || {
                let tree = tree.hold();
                marked.store(true, Ordering::SeqCst);
                // a history that does not exist yet starts with the vault as it is *before* the move, so that the move is one entry of it (ADDON-023)
                let repo = hist.as_ref().and_then(|(git, vault, history_root, _)| history::locate_held(&tree, git, vault, history_root).ok());
                if let (Some(repo), Some((.., opts))) = (&repo, &hist) {
                    let _ = history::snapshot_held(&tree, repo, opts, &Request::new(Reason::Initial, vec![]).judged_by(open));
                }
                let ran = migrate::run(&tree, &job_root, &inputs, &skip, &cancel, &|done, total| labeller.step(&format!("{done} of {total}")));
                // folders may have moved even when the run ended with an error: a path worked out before this hold is not to be trusted (SYNC-145)
                tree.moved();
                let report = ran?;
                let paths = paths_of(&report);
                // the journal is gone now: a panic of the history part must not lose the report the window follows (#1372)
                let snapshot = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match (&repo, &hist) {
                    // a vault with its own git: one commit that holds the old and the new places of everything that moved, the data files
                    // included, made before the next sync (ADDON-023)
                    (Some(repo), Some((git, vault, _, opts))) if !paths.is_empty() && repo.git_dir.is_none() => git::commit_move(&tree, git, vault, opts, &paths),
                    // without git: one snapshot of the notes in the history of its own
                    (Some(repo), Some((.., opts))) if !paths.is_empty() => history::snapshot_held(&tree, repo, opts, &Request::new(Reason::Move, paths)).map(|o| match o {
                        Outcome::Committed(id) => Some(id),
                        Outcome::Unchanged | Outcome::Busy(_) => None,
                    }),
                    _ => Ok(None),
                }))
                .unwrap_or_else(|_| Err("the history of the move stopped with an internal error".to_string()));
                Ok(Done { report, snapshot })
            },
            move || {
                if let Some(c) = ctx {
                    c.request_repaint();
                }
            },
        );
        self.addons_move.job = Some((root, job));
        self.addons_move.locked = locked;
        if asked {
            self.addons_move.last = Some("Moving…".into());
        }
        true
    }

    /// A finished run: follow it. True while a run goes on.
    fn addons_move_collect(&mut self, ctx: &egui::Context) -> bool {
        let running = self.addons_move_poll();
        if running {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        running
    }

    /// Take a finished run now and follow it, without waiting and without a repaint: True while a run goes on, which then has the tree lock or is
    /// about to take it. What saves buffers asks this first (#1372): between the end of the job, which let go of the lock, and this call the files
    /// are at their new paths and the buffers still at the old ones, and a save then would make the old file again (a missing file is no conflict).
    /// Not to be called with the tree lock held: following the move writes notes, which takes it.
    pub(crate) fn addons_move_poll(&mut self) -> bool {
        let Some((_, job)) = &self.addons_move.job else { return false };
        let result = match job.try_recv() {
            Ok(r) => flatten(r),
            Err(TryRecvError::Empty) => return true,
            Err(TryRecvError::Disconnected) => Err("the move stopped unexpectedly".into()),
        };
        self.addons_move_finish(result);
        false
    }

    /// Follow a move that has ended (`ended_unfollowed`), waiting for its result, which comes at once (the job sends it right after it let go of the
    /// lock; the wait is only a guard against a hang, and then nothing is followed). **Not with the tree lock held** (#1372).
    pub(crate) fn addons_move_follow(&mut self) {
        self.addons_move_follow_within(RESULT_WAIT);
    }

    /// [`Self::addons_move_follow`] with a wait of at most `wait`: a move that has not ended by then is not followed.
    pub(super) fn addons_move_follow_within(&mut self, wait: Duration) {
        let Some((_, job)) = &self.addons_move.job else { return };
        let result = match job.recv_timeout(wait) {
            Ok(r) => flatten(r),
            Err(RecvTimeoutError::Timeout) => return,
            Err(RecvTimeoutError::Disconnected) => Err("the move stopped unexpectedly".into()),
        };
        self.addons_move_finish(result);
    }

    /// The result of the job is in: the job is done with, and the window follows it or says why the move failed.
    fn addons_move_finish(&mut self, result: Result<Done, String>) {
        let Some((root, _)) = self.addons_move.job.take() else { return };
        // a run that failed keeps its journal: the sources wait for it (the file is looked at once here, not in every frame)
        if self.vault.as_ref().is_some_and(|v| v.root == root) {
            self.addons_move.journal_left = journal::interrupted(&root);
        }
        match result {
            Ok(done) if self.vault.as_ref().map(|v| v.root.as_path()) == Some(root.as_path()) => self.addons_move_done(done),
            Ok(_) => {}
            Err(e) => {
                let tail = self.addons_move_follow_failed(&root);
                self.addons_move.last = Some(format!("The move failed: {e}{tail}"));
                self.toast(format!("Moving the source folders failed: {e}{tail}"));
            }
        }
    }

    /// A run that ended in an error or a panic may have moved files first (the journal stays, so the next start finishes it): what the journal names
    /// as really moved is followed like a finished run, so that no buffer makes the old file again (#1372). Not the marker, not the import folders:
    /// the run did not finish. The journal does not say whose links were rewritten, so every open note is looked at as one that may have been. Says what
    /// to add to the message.
    fn addons_move_follow_failed(&mut self, root: &Path) -> String {
        if self.vault.as_ref().map(|v| v.root.as_path()) != Some(root) {
            return String::new();
        }
        let moved = match journal::moved(root) {
            Ok(m) => m,
            Err(e) => return format!(". The journal of the move cannot be read ({e}), so what was moved is not followed"),
        };
        if moved.is_empty() {
            return String::new();
        }
        self.addons_move_follow_moves(&moved, &[]);
        for rel in self.notes.keys().cloned().collect::<Vec<_>>() {
            self.reload_buffer(&rel);
        }
        if let Err(e) = self.vdata.save() {
            self.toast(e);
        }
        self.save_config();
        ". What was moved is followed; the rest is done at the next start".to_string()
    }

    /// The index and the open tabs and buffers follow `moves`: every moved note, and a file that is no note (a drawing, a text file) only when a buffer or
    /// a tab is open at its old place (#1372). Not the originals in `kept`: they were copied and stay, and another note still uses them.
    fn addons_move_follow_moves(&mut self, moves: &[(PathBuf, PathBuf)], kept: &[PathBuf]) {
        if let Some(v) = self.vault.as_mut() {
            v.rescan();
        }
        let followed: Vec<(PathBuf, PathBuf)> = moves.iter().filter(|(from, _)| !kept.contains(from) && (crate::vault::kind_of(from) == crate::vault::FileKind::Note || self.open_at(from))).cloned().collect();
        for (from, to) in followed {
            self.after_move(&from, &to, false, &[]);
            self.follow_later(&from, &to);
        }
    }

    /// A move that the tests control: its job waits for `go`, takes the tree lock, is marked, says so on `started`, holds the lock until `release`,
    /// lets go of it, says so on `ended` and returns `report` as its result. The test moves the files itself, as the job would (DEV-130).
    #[cfg(test)]
    pub(crate) fn addons_move_test_job(&mut self, report: Report) -> MoveGates {
        self.addons_move_test_job_ending(TestEnd::Done(Box::new(report)))
    }

    /// [`Self::addons_move_test_job`] that ends as `end` says: with a result, with an error, or with a panic (after it let go of the lock).
    #[cfg(test)]
    pub(crate) fn addons_move_test_job_ending(&mut self, end: TestEnd) -> MoveGates {
        use std::sync::mpsc::channel;
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { panic!("no vault") };
        let ((go_tx, go), (started, started_rx), (release_tx, release), (ended, ended_rx)) = (channel(), channel(), channel(), channel());
        let (tree, locked) = (self.sync.tree.clone(), Arc::new(AtomicBool::new(false)));
        let marked = locked.clone();
        let job = self.busy.spawn(
            ADDONS_MOVE,
            "Moving the source folders into the addons folder…",
            move || {
                let _: Result<(), _> = go.recv();
                let held = tree.hold();
                marked.store(true, Ordering::SeqCst);
                let _ = started.send(());
                let _: Result<(), _> = release.recv();
                drop(held);
                let _ = ended.send(());
                match end {
                    TestEnd::Done(report) => Ok(Done { report: *report, snapshot: Ok(None) }),
                    TestEnd::Error(why) => Err(why),
                    TestEnd::Panic => panic!("the test job dies"),
                }
            },
            || {},
        );
        self.addons_move.job = job.map(|j| (root, j));
        self.addons_move.locked = locked;
        MoveGates { go: go_tx, started: started_rx, release: release_tx, ended: ended_rx }
    }

    /// Is a buffer or a tab open at `p`?
    fn open_at(&self, p: &Path) -> bool {
        self.notes.contains_key(p) || self.drawings.contains_key(p) || self.text_tabs.contains_key(p) || self.all_tabs().any(|t| std::iter::once(&t.view).chain(t.back.iter()).chain(t.fwd.iter()).any(|v| v.path() == Some(p)))
    }

    /// Bring the window in line with a finished run: the index, the open tabs and buffers, the settings that named an old folder, the
    /// marker (ADDON-027), the line for the person.
    pub(crate) fn addons_move_done(&mut self, done: Done) {
        let Done { report, snapshot } = done;
        self.addons_move_follow_moves(&report.moves, &report.kept);
        // the notes whose links were rewritten: a buffer without edits shows the file, one with edits keeps them for a conflict copy (#1372)
        for c in &report.rewritten {
            self.reload_buffer(c);
        }
        if report.forget_import_folders {
            self.vdata.state.last_social_folder.clear();
            self.vdata.state.last_import_folder.clear();
        }
        if report.complete && (report.notes > 0 || report.files > 0) {
            self.vdata.settings.addons_moved = migrate::MOVE_VERSION;
        }
        if let Err(e) = self.vdata.save() {
            self.toast(e);
        }
        self.save_config();
        self.addons_move.left_over = !report.retry.is_empty();
        self.addons_move.open_links = report.open_links.clone();
        // a start that only tried the open links again and left some says it once per session; the list in Settings → Vault stays
        let only_open = report.notes == 0 && report.files == 0 && report.unmoved.is_empty() && !report.open_links.is_empty();
        if only_open && self.addons_move.warned_open {
            self.addons_move.last = Some(report.line());
        } else if report.is_idle() {
            self.addons_move.last = Some("Nothing is outside the addons folder: there is nothing to move.".into());
        } else {
            let line = report.line();
            self.addons_move.last = Some(line.clone());
            self.addons_move.warned_open |= only_open;
            self.toast(line);
        }
        if let Err(e) = snapshot {
            self.toast(format!("The move is not in the history: {e}"));
        }
    }

    /// The person agreed to move the addons folder `from` to `to` (ADDON-008): the folder is renamed with every link to what is in it, and the
    /// setting is the new name. A refusal keeps the setting.
    ///
    /// It runs on the window's thread, unlike a rename the person asks for (VAULT-072): the folder and the setting change together.
    /// The journal of VAULT-075 says that the setting follows and goes only when the setting is saved, so that a move that is cut off
    /// between the two is put right at the next start ([`follow_folder`]).
    pub(crate) fn addons_folder_move(&mut self, from: &str, to: &str) {
        match self.rename_path_as(Path::new(from), Path::new(to), true) {
            Ok(((links, _), journal)) => {
                self.history_renamed(Path::new(from), Path::new(to), &links.changed);
                self.addons_field.moved(&mut self.vdata.settings);
                // (the journal goes once the setting is saved, so it is set here whatever the field asked)
                self.vdata.settings.addons_folder = to.to_string();
                if let Err(e) = self.vdata.save() {
                    self.toast(e);
                }
                if let Some(journal) = journal.filter(|_| self.vdata.settings_in_file()) {
                    let _ = std::fs::remove_file(journal);
                }
                self.toast_note(format!("Moved the addons folder to “{to}”"), std::path::PathBuf::from(&to));
            }
            Err(e) => self.addons_field.declined(Some(format!("The addons folder could not be moved: {e}. “{from}” stays."))),
        }
    }
}

/// The addons folder of a move that was cut off is at `to`: the setting that still names `from` names it too, and is saved. True when
/// nothing is left to do, so that the journal of the move can go.
pub(super) fn follow_folder(data: &mut crate::vault_state::VaultData, tree: &crate::git::TreeGuard, from: &str, to: &str) -> bool {
    if data.settings.addons_folder == from {
        data.settings.addons_folder = to.to_string();
    }
    if data.settings.addons_folder != to {
        return true;
    }
    // (a save that fails keeps the change, which the next save writes; the journal stays until then)
    let _ = data.save_settings_with(&crate::vault_state::settings_gate(), tree);
    data.settings_in_file()
}
