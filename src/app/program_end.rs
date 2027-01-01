//! The end of the program (DATA-011, DATA-028, DATA-030, DATA-038, #1456): everything that is saved when the program leaves, in one place, for both ways of leaving.
//!
//! * [`Leave::Closed`]: the window was closed (`on_exit`). Every wait is as long as it always was.
//! * [`Leave::SessionEnd`]: the system ends the session (a signal, or `WM_ENDSESSION` on Windows, [`crate::session_end`]). The work is done in the
//!   window's `logic`, at once and not at eframe's close; no question is asked and nothing is shown; one deadline holds for all of it
//!   ([`session_end::DEADLINE`]); text that cannot be saved in time goes to the recovery folder. The window then asks to close, `on_exit` finds
//!   the work done, and `run_frame` draws and saves nothing more.
//!
//! One function ([`ShaleApp::end_program`]) lists the steps, so a save that is added to the end of the program is in both ways. The order
//! is the order of what a loss would cost: the open files, the rescue of what could not be saved, the text typed in the dialog that is open (DATA-033), the small files of the window and the settings,
//! and only then what may be missing (the history snapshot, the chat messages of the hold, the stop of a helper) and the lock that a merge must not
//! begin under. Every step stands apart: one that panics does not stop the ones after it.

use super::{sync, ShaleApp};
use crate::chat::state::QuitAnswer;
use crate::session_end;
use eframe::egui;
use std::time::{Duration, Instant};

/// How the program leaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Leave {
    /// The window was closed, by the person, "Restart now" of an update or a script.
    Closed,
    /// The system ends the session.
    SessionEnd,
}

/// The longest the end of a session waits for the lock of the vault's files, each of the four times it can need it (the chat saves that wait, the open files,
/// the settings of the vault, the group lists in closed notes):
/// a sync that holds it is usually a quick merge. What cannot be saved by then goes to the recovery folder, which needs no lock (DATA-028).
const SESSION_TREE_WAIT: Duration = Duration::from_secs(2);

/// What the end of a session does with the chat messages that are held (CHAT-509, CHAT-565; owner, 2026-12-16): they are sent now, as "Send now" of the
/// question of a close, and the ones the client did not confirm in time are kept in the plain owner-only file (CHAT-565). To discard them instead (the owner may
/// change this), this is [`QuitAnswer::Discard`]: `answer_quit` takes either, and the file is written only for "Send now", so nothing else changes.
const SESSION_END_HOLD: QuitAnswer = QuitAnswer::SendNow;

/// Tests: what is called with the name of each step of the end, inside the step.
#[cfg(test)]
pub(crate) type Gate = Box<dyn Fn(&str) + Send>;

/// What the window keeps of the end of the program.
pub(crate) struct ProgramEnd {
    /// Where the system's request is looked up: this process's ([`session_end::process`]); a test gives it one of its own.
    pub(crate) source: &'static session_end::State,
    /// How long in all the work after the system's request may take ([`session_end::DEADLINE`]; a test makes it shorter).
    pub(crate) deadline: Duration,
    /// How the work was done, once it was: it is not done a second time after the end of a session (a second copy in the recovery folder, a hold that is kept).
    done: Option<Leave>,
    /// The work runs now: the waits for the lock of the files are its own, and the request of the system does not cut them short.
    running: Option<Leave>,
    /// How the program ends itself when the display is lost (`std::process::exit`; a test notes the call instead).
    pub(crate) end_process: fn(i32),
    /// How the wait for the chat queue lets time pass between two rounds (`thread::sleep`; a test with a held clock moves the clock and counts the rounds instead).
    pub(crate) pause: fn(Duration),
    /// Tests: called with the name of each step, inside the step (it may block, or panic).
    #[cfg(test)]
    pub(crate) gate: Option<Gate>,
}

impl Default for ProgramEnd {
    fn default() -> Self {
        ProgramEnd {
            source: session_end::process(),
            deadline: session_end::DEADLINE,
            end_process: |code| std::process::exit(code),
            pause: std::thread::sleep,
            done: None,
            running: None,
            #[cfg(test)]
            gate: None,
        }
    }
}

impl ProgramEnd {
    /// Did the end of a session do its work? From then on the window draws nothing and saves nothing (the hold of the end is kept until the process ends).
    pub(crate) fn ended_by_system(&self) -> bool {
        self.done == Some(Leave::SessionEnd)
    }

    /// Does the end of the program run (or has it run)? A step of `keep_texts` that could go on waiting in a window that stays must then finish (CHAT-581).
    pub(crate) fn ending(&self) -> bool {
        self.running.is_some()
    }

    /// For the tests: the end of the program runs, without its steps.
    #[cfg(test)]
    pub(crate) fn begin_for_test(&mut self) {
        self.running = Some(Leave::Closed);
    }

    /// For a wait of the window's thread (the lock of the vault's files): is the system's request a reason to stop waiting? Not for the work of a session end itself.
    pub(crate) fn give_up_waiting(&self) -> impl Fn() -> bool {
        let (source, running, deadline) = (self.source, self.running, self.deadline);
        move || match running {
            None => source.requested(),
            // the work of a session end has its own budget
            Some(Leave::SessionEnd) => false,
            // a close that the system's request overtook (an error ended the window, then the logout came): the wait ends at the deadline
            Some(Leave::Closed) => source.asked_at().is_some_and(|at| at.elapsed() >= deadline),
        }
    }

    /// The end of a session starts no git: it may be gone, and what it takes is not known (a first save of a text file keeps its original in the trash).
    pub(crate) fn runs_no_git(&self) -> bool {
        self.running == Some(Leave::SessionEnd)
    }
}

/// How much time the end has left. A closed window has all it wants.
struct Budget {
    /// The moment the end of a session gives up; none for a closed window.
    end: Option<Instant>,
    /// How long a wait for the lock of the vault's files takes at the most.
    tree: Duration,
}

impl Budget {
    fn new(how: Leave, deadline: Duration) -> Budget {
        match how {
            Leave::Closed => Budget { end: None, tree: sync::TREE_WAIT },
            Leave::SessionEnd => Budget { end: Some(Instant::now() + deadline), tree: SESSION_TREE_WAIT },
        }
    }

    /// What is left; none when there is no limit.
    fn left(&self) -> Option<Duration> {
        self.end.map(|e| e.saturating_duration_since(Instant::now()))
    }

    /// How long a wait that takes `normal` may take: never longer than what is left.
    fn wait(&self, normal: Duration) -> Duration {
        self.left().map_or(normal, |left| normal.min(left))
    }

    fn spent(&self) -> bool {
        self.left().is_some_and(|left| left.is_zero())
    }
}

impl ShaleApp {
    /// Every pass of the window, also one without a frame (`eframe::App::logic`, DATA-038): has the system asked the program to end? Then the work is done
    /// here, in this call, and the window is asked to close. A window that draws no frame (minimised, or not shown by the compositor) gets this pass too.
    pub(crate) fn session_end_tick(&mut self, ctx: &egui::Context) {
        if !self.program_end.source.requested() {
            return;
        }
        // (a second call finds the work done)
        self.end_program(Leave::SessionEnd);
        // the X server is gone (DATA-029): closing the window would call the dead display. Everything is saved: the program ends here. The lock of the
        // single instance is the system's (a file lock) and goes with the process.
        if self.program_end.source.display_lost() {
            (self.program_end.end_process)(0);
            return;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        // asked again until the window is gone, but not in a loop of repaints
        ctx.request_repaint_after(Duration::from_millis(100));
    }

    /// `on_exit`: the end of a close. When the display is gone (the X server ended, DATA-029) it is the end of a session, and the program ends itself: nothing may
    /// call the display again, and eframe's painter, which comes after `on_exit`, would.
    pub(crate) fn leave_on_exit(&mut self) {
        if self.program_end.source.display_lost() {
            self.end_program(Leave::SessionEnd);
            (self.program_end.end_process)(0);
        } else {
            self.end_program(Leave::Closed);
        }
    }

    /// The end of the program, both ways (see the module). After the end of a session it does nothing a second time.
    pub(crate) fn end_program(&mut self, how: Leave) {
        if self.program_end.ended_by_system() {
            return;
        }
        self.program_end.done = Some(how);
        self.program_end.running = Some(how);
        let budget = Budget::new(how, self.program_end.deadline);
        self.end_saves(how, &budget);
        self.end_extras(how, &budget);
        // SYNC-124: a merge that is running ends first (the rest of the time at most); one that is about to start finds the lock taken and waits until the process is gone.
        // NOTHING MAY SAVE AFTER THIS STEP: the hold is kept until the process ends, so anything that takes the tree lock (a save of the settings
        // among them) would wait for ever. Keep it the last step, after `save_config`.
        self.step("the hold of the vault's files", |a| a.sync.exit_hold = sync::hold_tree_at_exit(&a.sync.tree, a.tree_wait_now(&budget, sync::TREE_WAIT)));
        if how == Leave::SessionEnd {
            self.program_end.source.finish();
        }
    }

    /// The steps that save what the person made: the open files, what could not be saved, the files of the window and the settings of the vault.
    fn end_saves(&mut self, how: Leave, budget: &Budget) {
        self.step("the move of files", ShaleApp::move_job_at_end);
        self.step("the log of a developer run", ShaleApp::finish_dev_log);
        // text the person sent goes first, whatever time is left: handing it over never blocks (CHAT-101), and it is no file that a lock could hold back
        self.step("the held chat messages", ShaleApp::hand_over_chat);
        // every text of the person: the chat saves that wait (CHAT-581), the open files, the settings tab, what could not be saved (the recovery folder takes no lock, DATA-011), the text of the open
        // dialog (DATA-033), the mail draft, the unsent post and the unsent forge texts. The window's check of a close runs the same function (DATA-037); the end cannot ask, so what
        // is kept nowhere is told on stderr by the steps and is not listed here
        let wait = self.keep_wait(how, budget);
        self.keep_texts(wait);
        // the settings as the window has them, before a version of the file by another program is taken in: what does not reach the file is rescued (CFG-095). What the save
        // of the settings tab took in is rescued there (`settings_tab_keep`), in the check of a close too
        let settings = self.keeps_config_file().then(|| self.cfg.clone());
        self.step("the undo histories", |a| a.undo.flush_all());
        self.step("the open tabs", ShaleApp::remember_open_files);
        // every save first: the settings of the vault wait for a sync that holds the tree lock, and are kept for the next start when they cannot be saved (CFG-094)
        self.step("the settings of the vault", |a| {
            a.limit_tree_wait(budget);
            a.save_vault_data_final();
        });
        // the changed graph views (LINK-072, #1550): the step before waited for the lock of the vault's files, so this one tries it once and waits for nothing
        self.step("the graph views", ShaleApp::save_changed_graph_views);
        self.step("the configuration", |a| a.save_config_at_exit(settings.as_ref()));
        // the updates of the group lists in closed notes that are left (PPL-057): after everything the person typed, because it may wait for the lock once more, and
        // before the history snapshot. It leaves no buffer unsaved and runs no git; what it cannot do in time is written as text into the recovery folder
        self.step("the group lists in closed notes", |a| {
            a.limit_tree_wait(budget);
            a.groups_finish_at_exit();
        });
    }

    /// How long the saves of the end wait for the lock of the vault's files. A close has the rule of the check of a close ([`ShaleApp::keep_lock_wait`], DATA-037: one try
    /// when every unsaved buffer is already in a file with its bytes of now, else the usual wait); the end of a session keeps its budget.
    fn keep_wait(&self, how: Leave, budget: &Budget) -> Duration {
        let normal = self.tree_wait_now(budget, budget.tree);
        match how {
            // (a chat save that still waits here was neither given up nor copied: it gets the wait a close always had)
            Leave::Closed if self.archive_needs_wait() => normal,
            Leave::Closed => self.keep_lock_wait(false, normal),
            Leave::SessionEnd => normal,
        }
    }

    /// What comes after the saves: the wait until the client has stored the chat messages that were handed over (bounded by the time that is left), and what may
    /// be missing without a loss and only with the time that is left: the history snapshot and the restart of an update (a closed window only), the kept GnuPG home.
    /// The end of a session makes no history snapshot: it runs git, which may be gone or slow, and nothing bounds it (DATA-028).
    fn end_extras(&mut self, how: Leave, budget: &Budget) {
        // everything is saved: this run ends in good order, also when the restart of an update starts the new program below, which must not find the mark (CRASH-010)
        crate::run_mark::end();
        self.step("the wait for the chat queue", |a| a.wait_for_chat_queue(budget));
        // a renewed chat sign-in the system keyring did not take (EXT-171): one more try
        self.step("the chat sign-ins the keyring did not take", |_| crate::extension::chat::session::last_try(budget.wait(Duration::from_secs(5))));
        if budget.spent() {
            eprintln!("shale: no time is left at the end of the session: the GnuPG home is left");
            return;
        }
        if how == Leave::Closed {
            self.step("the history snapshot", ShaleApp::history_flush_now);
            // "Restart now" of an update: the new program starts when everything is saved (UPD-019). The end of a session starts no program (DATA-028).
            self.step("the restart of an update", |a| a.update.start_restart());
        }
        self.step("the kept GnuPG home", |a| a.forget_gnupg_home(budget));
    }

    /// Run one step of the end. A panic in it is told and the steps after it still run.
    fn step(&mut self, what: &str, f: impl FnOnce(&mut ShaleApp)) {
        if let Err(e) = self.catch_step(what, f) {
            eprintln!("shale: the end of the program could not finish {what}: {e}");
        }
    }

    /// Run one step and say whether it panicked (the check of the texts, DATA-037, lists a step that failed as a text that is not kept).
    pub(super) fn catch_step<R>(&mut self, what: &str, f: impl FnOnce(&mut ShaleApp) -> R) -> Result<R, String> {
        crate::jobs::catch(|| {
            #[cfg(test)]
            {
                if let Some(gate) = &self.program_end.gate {
                    gate(what);
                }
            }
            #[cfg(not(test))]
            let _ = what;
            f(self)
        })
    }

    /// No wait for the lock of the vault's files is longer than the end allows (the window's own waits are of 30 seconds): for the end of a session what is left of the
    /// deadline, at most 2 seconds. A closed window keeps its waits, unless the system's request came meanwhile: then the deadline counts from that request.
    fn limit_tree_wait(&mut self, budget: &Budget) {
        let wait = self.tree_wait_now(budget, budget.tree);
        if budget.end.is_none() && wait >= budget.tree {
            return;
        }
        self.sync.tree_wait = Some(self.sync.tree_wait.unwrap_or(self.tree_wait).min(wait));
        self.tree_wait = self.tree_wait.min(wait);
    }

    /// How long a wait that normally takes `normal` may take now: for the end of a session what is left of its budget; for a close the whole of `normal`, unless the
    /// system's request came meanwhile (an error closed the window, then the session ended): then at most the deadline from that request (DATA-038).
    fn tree_wait_now(&self, budget: &Budget, normal: Duration) -> Duration {
        if budget.end.is_some() {
            return budget.wait(normal);
        }
        match self.program_end.source.asked_at() {
            Some(at) => normal.min(self.program_end.deadline.saturating_sub(at.elapsed())),
            None => normal,
        }
    }

    /// The chat messages that are held (CHAT-509) when the program ends without the question of a close (an error ended the window, a macOS logout, the end of a
    /// session): the person pressed Send, so the answer is "Send now": the messages are handed to
    /// the client, which stores them in its send queue. What it did not confirm in time is kept in the plain owner-only file of CHAT-565 (written first). This only hands over and polls once; it does not wait (the client's calls return at once, CHAT-101).
    /// After a normal close nothing is held and nothing happens.
    fn hand_over_chat(&mut self) {
        if self.chat.all_handed_over() {
            return;
        }
        // (the answer writes the file of CHAT-565 first, then hands over)
        self.chat.answer_quit(SESSION_END_HOLD);
        self.chat_tick_once();
    }

    /// One round of what the window does each frame for chat messages that leave.
    fn chat_tick_once(&mut self) {
        self.chat.tick_hold();
        self.chat.tick_files();
        self.chat.poll();
    }

    /// Wait until the client has put every handed-over message in its stored send queue, as long as there is time: for the end of a session what is left, for a
    /// close what is left of the 10 seconds that "Send now" began (`ChatState::leave_by`: one budget for the whole leaving, so a question whose time ran out is not
    /// waited for a second time); a close that asked nothing has the 10 seconds from here. The clock is `scheduler::now`, which a test holds. Then the file of
    /// messages that could not leave is written as it stands (CHAT-565): what is not confirmed stays in it, marked "may have been sent".
    fn wait_for_chat_queue(&mut self, budget: &Budget) {
        let closed_end = self.chat.leave_by.unwrap_or_else(|| crate::scheduler::now() + Duration::from_secs_f64(crate::chat::composer::hold::LEAVE_AFTER));
        let over = |end: Option<Instant>| end.map_or_else(|| crate::scheduler::now() >= closed_end, |e| Instant::now() >= e);
        while !self.chat.all_handed_over() && !over(budget.end) {
            (self.program_end.pause)(Duration::from_millis(20));
            self.chat_tick_once();
        }
        self.chat.finish_undelivered();
    }

    /// Drop the kept throw-away GnuPG home (SEC-063). That stops its agent (`gpgconf --kill all`, up to 10 seconds, and `gpgconf` may be gone): at the end of a
    /// session it runs in a thread that is waited for only as long as there is time.
    fn forget_gnupg_home(&mut self, budget: &Budget) {
        let gnupg = self.mail.gnupg.clone();
        match budget.left() {
            None => gnupg.forget_cached_home(),
            Some(left) => {
                let done = crate::jobs::spawn(move || gnupg.forget_cached_home(), || {});
                let _ = done.recv_timeout(left);
            }
        }
    }
}
