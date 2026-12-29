//! A close that would lose text is held and the person is asked (DATA-037, #1533; extends DATA-011, DATA-033, CHAT-509).
//!
//! `on_exit` is too late to ask: the window is gone, and on a full disk neither the file nor the recovery folder takes the text. So the window checks **in
//! `logic`** (every pass, also one of a minimised window that gets no frame) when a close is requested, whatever way it came (the window's button, the quit key,
//! "Restart now", any `ViewportCommand::Close`): [`ShaleApp::keep_texts`] saves and rescues what it can and returns what is kept in no place. Nothing unkept: the
//! close goes on. Else `CancelClose` is sent and a question names every text ([`Asking`]); it is drawn by [`ShaleApp::close_hold_ui`] from `pick_tick`, above any open
//! dialog, and is no `Modal` (that gate refuses and replaces dialogs, and the open dialog's text is one of the texts).
//!
//! **The window can always be closed.** "Close without them" asks a second question that names what is lost; its "Close without them" sends `Close` and remembers the
//! ids that were given up ([`Hold::Without`]). Nothing on that path writes, waits for a lock or needs a worker, and the next check compares by id, never by content,
//! so a text that changes by itself does not ask for ever. A check that panics is a question as well, never a window that cannot be closed.
//!
//! **The frames.** A `Close` sent in the ui of pass n is `close_requested` in pass n+1 (egui hands the command to the window system after the pass). The chat may
//! take up to 10 s between (`Quit::Leaving`: after "Send now" it sends `Close` itself when its queue is stored), and then asks its own question. So the given-up ids are
//! kept while the chat's question is open or leaving, and forgotten as soon as the chat is idle again after that (its Cancel), or after [`FORGET_AFTER`] passes with
//! no close request and no chat: the close did not happen, and a stale consent must not close a window later without a question.
//!
//! **Texts first, then the chat.** While a check holds, the chat is not asked in that pass ([`CloseHold::held_now`]) and its question is withdrawn; messages
//! that were handed over stay handed over. When the texts are settled and `Close` comes again, the chat asks. The close that the chat sends after "Send now" is
//! checked again, so text typed in those seconds is saved or asked about.
//!
//! **Files that are moving come first (VAULT-074, #1429).** A close during a move is held for that reason alone, before anything is saved or rescued: that a text could be
//! put into the recovery folder lets no close through. Shale closes itself when the move is done. "Close now" closes during the move, after the same check of the
//! texts as any close.

use super::keep_texts::{why_of, Placed, Unkept};
use super::{sync, ShaleApp};
use crate::chat::composer::hold::Quit;
use crate::chat::state::QuitAnswer;
use crate::dialog::Dialog;
use crate::file_picker::Request;
use crate::i18n::{tr, tr_args};
use eframe::egui::{self, Event, Key, RichText};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The ask of "Save a copy elsewhere…" at the file picker.
pub(super) const PICK_KEY: &str = "close-hold-copy";

/// How many passes with no close request and no question of the chat make the given-up texts count no more.
const FORGET_AFTER: u8 = 2;

/// How often a close that waits for a move looks whether the move is done.
const MOVE_LOOK: Duration = Duration::from_millis(200);

/// What the window keeps of the question of a close.
#[derive(Default)]
pub(crate) struct CloseHold {
    /// Where each text was put (DATA-037): the recovery file or the copy of the person.
    pub(super) placed: Placed,
    state: Hold,
    /// `logic` held the close in this pass: the chat asks nothing in it.
    held_now: bool,
    /// Keys that `logic` took from the input while the question is open (the editor under it must not get them).
    keys: Keys,
    /// "Close now" was pressed: a running move holds this close no more. Counts the passes since with no close request and no chat, as for the given-up texts.
    move_waived: Option<u8>,
}

#[derive(Default, Clone, Copy)]
struct Keys {
    esc: bool,
    enter: bool,
}

#[derive(Default)]
enum Hold {
    #[default]
    Idle,
    /// The question is open.
    Asking(Asking),
    /// The person gave these texts up (their ids) and `Close` was sent; `quiet` counts the passes since with no close request, `chat_busy` says that the chat's
    /// question was open or the chat was leaving since.
    Without { ids: Vec<String>, quiet: u8, chat_busy: bool },
    /// Files are moving (VAULT-074): the close waits for the move.
    Moving,
}

struct Asking {
    list: Vec<Unkept>,
    /// the second question, which names what is lost
    confirm: bool,
    /// the folder picker is open for "Save a copy elsewhere…": the question is not drawn over it
    picking: bool,
}

/// What a button of the question says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Act {
    TryAgain,
    Save,
    Without,
    Cancel,
    Close,
    Back,
}

impl CloseHold {
    /// The question is open (shortcuts and the keys of the editor are held back).
    pub(super) fn asking(&self) -> bool {
        matches!(self.state, Hold::Asking(_) | Hold::Moving)
    }

    /// Did the person give the text `id` up ("Close without them")? It counts as long as that close is under way (CHAT-581).
    pub(crate) fn given_up(&self, id: &str) -> bool {
        matches!(&self.state, Hold::Without { ids, .. } if ids.iter().any(|i| i == id))
    }

    /// `logic` held the close in this pass.
    pub(crate) fn held_now(&self) -> bool {
        self.held_now
    }

    /// The question is open and nothing else (no folder picker) needs the keys.
    fn takes_keys(&self) -> bool {
        matches!(&self.state, Hold::Asking(Asking { picking: false, .. }) | Hold::Moving)
    }

    /// A pass with no close request: the given-up texts are forgotten when the close did not happen. The chat's question that was open and is gone (its Cancel) ends it
    /// at once; with no chat in it, two such passes do.
    fn rest(&mut self, chat_idle: bool) {
        self.move_waived = self.move_waived.and_then(|quiet| if chat_idle { Some(quiet + 1).filter(|q| *q < FORGET_AFTER) } else { Some(0) });
        let Hold::Without { quiet, chat_busy, .. } = &mut self.state else { return };
        if !chat_idle {
            (*quiet, *chat_busy) = (0, true);
        } else if *chat_busy {
            self.state = Hold::Idle;
        } else {
            *quiet = quiet.saturating_add(1);
            if *quiet >= FORGET_AFTER {
                self.state = Hold::Idle;
            }
        }
    }
}

/// Do these two lists name the same texts?
fn same_texts(a: &[Unkept], b: &[Unkept]) -> bool {
    a.len() == b.len() && a.iter().all(|x| b.iter().any(|y| y.id == x.id))
}

impl ShaleApp {
    /// Every pass of the window (`logic`): a close request that would lose text is held (see the module). Not for the end of a session (its request is the system's, DATA-038)
    /// and not for a screenshot or script run, which must end.
    pub(crate) fn close_hold_tick(&mut self, ctx: &egui::Context) {
        self.close_hold.held_now = false;
        if self.program_end.source.requested() || self.program_end.ended_by_system() || self.shot.path.is_some() {
            return;
        }
        if self.close_hold.takes_keys() {
            self.close_hold_keys(ctx);
        }
        if matches!(self.close_hold.state, Hold::Moving) && !self.files_are_moving() {
            // the move is done: close, and check the texts as for any close
            self.close_hold.state = Hold::Idle;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if matches!(self.close_hold.state, Hold::Moving) {
            ctx.request_repaint_after(MOVE_LOOK);
        }
        if !ctx.input(|i| i.raw.viewports.get(&i.raw.viewport_id).is_some_and(|v| v.close_requested())) {
            self.close_hold.rest(self.chat.quit == Quit::No);
            return;
        }
        // before anything is saved or rescued (VAULT-074)
        if self.close_hold.move_waived.is_none() && self.files_are_moving() {
            if !matches!(self.close_hold.state, Hold::Moving) {
                self.close_hold_take_keyboard(ctx);
            }
            self.close_hold_stop(ctx);
            self.close_hold.state = Hold::Moving;
            return;
        }
        self.close_hold.move_waived = self.close_hold.move_waived.map(|_| 0);
        // a new question: what ended unwritten in an earlier one was answered with it (CHAT-581)
        if matches!(self.close_hold.state, Hold::Idle) {
            self.chat.archive.ended.clear();
        }
        let unkept = self.close_check();
        let state = std::mem::take(&mut self.close_hold.state);
        self.close_hold.state = match state {
            // given up, and nothing new: the close goes on (the chat may ask next)
            Hold::Without { ids, chat_busy, .. } if unkept.iter().all(|u| ids.contains(&u.id)) => Hold::Without { ids, quiet: 0, chat_busy },
            _ if unkept.is_empty() => Hold::Idle,
            prev => self.close_hold_begin(ctx, prev, unkept),
        };
        if matches!(self.close_hold.state, Hold::Idle) {
            self.close_hold.held_now = self.diagrams_hold_the_close(ctx);
        }
    }

    /// Whether a job is moving files of the vault. A run that has ended is followed here first, so a window that draws no frame sees its end too.
    fn files_are_moving(&mut self) -> bool {
        // a rename or move that only waits for the lock has changed nothing: the close goes on without it
        self.cancel_waiting_move();
        if self.move_job.holds_tree() {
            // a time of 0: the clock only counts while the move waits for the lock
            self.move_job_poll(0.0);
        }
        self.move_job.running() || (self.addons_move.running() && self.addons_move_poll())
    }

    /// How long the check waits for the lock of the vault's files: what a close always waited (the window's 30 seconds), but never after "Close without them", and one
    /// try when every unsaved buffer is already in a file (the rule is `keep_lock_wait`, the same as at the end of the program).
    pub(crate) fn close_check_wait(&self) -> Duration {
        // after "Close now" the move may have the lock for a long time: no wait for it, the texts go to the recovery folder
        self.keep_lock_wait(matches!(self.close_hold.state, Hold::Without { .. }) || self.close_hold.move_waived.is_some(), sync::TREE_WAIT)
    }

    /// The check of a close: the same function as the end of the program, which saves, rescues and says what is kept nowhere. A panic is a question too.
    fn close_check(&mut self) -> Vec<Unkept> {
        let wait = self.close_check_wait();
        match crate::jobs::catch(|| self.keep_texts(wait)) {
            Ok(list) => list,
            Err(e) => {
                eprintln!("shale: the check of the texts could not finish: {e}");
                vec![Unkept::new("check", tr("keep-name-check"), tr("keep-why-failed"), PathBuf::new(), None)]
            }
        }
    }

    /// The close is held: it is cancelled, the window is brought to the front and the question is open with `list`.
    fn close_hold_begin(&mut self, ctx: &egui::Context, prev: Hold, list: Vec<Unkept>) -> Hold {
        let (confirm, picking) = match &prev {
            Hold::Asking(a) => (a.confirm && same_texts(&a.list, &list), a.picking),
            _ => (false, false),
        };
        if !matches!(prev, Hold::Asking(_)) {
            self.close_hold_take_keyboard(ctx);
        }
        self.close_hold_stop(ctx);
        Hold::Asking(Asking { list, confirm, picking })
    }

    /// A question of the close opens: what had the keyboard (a note, a text box) does not keep it under the question, and an Esc or Enter left from an earlier
    /// question must not answer this one.
    fn close_hold_take_keyboard(&mut self, ctx: &egui::Context) {
        ctx.memory_mut(|m| m.stop_text_input());
        self.close_hold.keys = Keys::default();
    }

    /// This close is not let through: it is cancelled and the window is brought to the front.
    fn close_hold_stop(&mut self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        ctx.request_repaint();
        self.close_hold.held_now = true;
        // texts first: the chat's question is withdrawn and asked again when this one is settled; handed-over messages stay handed over
        if self.chat.quit != Quit::No {
            self.chat.answer_quit(QuitAnswer::Cancel);
        }
    }

    /// While the question is open the keys are its own: Esc and Enter are told to the question, and nothing else reaches what is under it.
    fn close_hold_keys(&mut self, ctx: &egui::Context) {
        let (esc, enter) = ctx.input_mut(|i| {
            let pressed = |k: Key| i.events.iter().any(|e| matches!(e, Event::Key { key, pressed: true, .. } if *key == k));
            let seen = (pressed(Key::Escape), pressed(Key::Enter));
            i.events.retain(|e| !matches!(e, Event::Key { .. } | Event::Text(_) | Event::Paste(_) | Event::PasteImage(_) | Event::MiddleClickPaste { .. } | Event::Copy | Event::Cut | Event::Ime(_)));
            seen
        });
        self.close_hold.keys.esc |= esc;
        self.close_hold.keys.enter |= enter;
    }

    /// The question, when it is open (a frame, from `pick_tick`).
    pub(crate) fn close_hold_ui(&mut self, ctx: &egui::Context) {
        if !self.close_hold.asking() {
            return;
        }
        self.close_hold.state = match std::mem::take(&mut self.close_hold.state) {
            Hold::Asking(asking) => self.close_hold_step(ctx, asking),
            Hold::Moving => self.close_hold_moving(ctx),
            other => other,
        };
    }

    /// One frame of the question: draw it, or wait for the folder picker, and carry out what was pressed.
    fn close_hold_step(&mut self, ctx: &egui::Context, mut asking: Asking) -> Hold {
        if asking.picking {
            return self.close_hold_picking(ctx, asking);
        }
        // a chat save that waited may be written by now; with nothing else in the list the window closes by itself (CHAT-581)
        let before: Vec<String> = asking.list.iter().map(|u| u.id.clone()).collect();
        self.archive_follow_question(&mut asking.list);
        if asking.list.is_empty() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return Hold::Idle;
        }
        // (a text that is gone from the list keeps the second question; a new one asks from the start)
        asking.confirm = asking.confirm && asking.list.iter().all(|u| before.contains(&u.id));
        let keys = std::mem::take(&mut self.close_hold.keys);
        let act = draw(ctx, &asking).or(if keys.esc {
            Some(if asking.confirm { Act::Back } else { Act::Cancel })
        } else if keys.enter {
            // Enter never gives anything up: it asks again, or goes back
            Some(if asking.confirm { Act::Back } else { Act::TryAgain })
        } else {
            None
        });
        match act {
            Some(act) => self.close_hold_act(ctx, asking, act),
            None => Hold::Asking(asking),
        }
    }

    /// One frame of the question of a close during a move: "Close now" or stay open. Enter does nothing: it must not close during a move.
    fn close_hold_moving(&mut self, ctx: &egui::Context) -> Hold {
        let esc = std::mem::take(&mut self.close_hold.keys).esc;
        let (from, to) = self.move_job.names().unwrap_or_default();
        match draw_moving(ctx, &from, &to).or(esc.then_some(Act::Cancel)) {
            Some(Act::Close) => {
                self.close_hold.move_waived = Some(0);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                Hold::Idle
            }
            Some(_) => {
                self.quit_called_off();
                Hold::Idle
            }
            None => Hold::Moving,
        }
    }

    /// What a button does.
    fn close_hold_act(&mut self, ctx: &egui::Context, mut asking: Asking, act: Act) -> Hold {
        match act {
            Act::TryAgain => {
                let list = self.close_check();
                if list.is_empty() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    return Hold::Idle;
                }
                asking.confirm = asking.confirm && same_texts(&asking.list, &list);
                asking.list = list;
            }
            Act::Save => {
                let req = Request::folder(&tr("close-hold-pick-title")).button(&tr("close-hold-pick-button"));
                self.pick.ask(PICK_KEY, req);
                asking.picking = true;
            }
            Act::Without => asking.confirm = true,
            Act::Back => asking.confirm = false,
            Act::Cancel => {
                // the close that "Restart now" began is over: a later close starts no new Shale
                self.quit_called_off();
                return Hold::Idle;
            }
            Act::Close => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return Hold::Without { ids: asking.list.iter().map(|u| u.id.clone()).collect(), quiet: 0, chat_busy: false };
            }
        }
        Hold::Asking(asking)
    }

    /// The folder picker is open: its answer makes the copy; a cancelled picker (no answer, and no ask left) brings the question back.
    fn close_hold_picking(&mut self, ctx: &egui::Context, mut asking: Asking) -> Hold {
        if let Some(picked) = self.pick.take(PICK_KEY) {
            asking.picking = false;
            return match picked.paths.first() {
                Some(dir) => self.close_hold_copy(ctx, dir),
                None => Hold::Asking(asking),
            };
        }
        if !self.pick.pending(PICK_KEY) {
            asking.picking = false;
        }
        Hold::Asking(asking)
    }

    /// "Save a copy elsewhere…": each text that is kept nowhere (with the bytes of now) goes into a new folder below `dir`. Everything kept: the window closes. What
    /// failed stays in the question, with the reason.
    fn close_hold_copy(&mut self, ctx: &egui::Context, dir: &Path) -> Hold {
        let now = self.close_check();
        if now.is_empty() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return Hold::Idle;
        }
        let (left, copies) = match new_folder(dir) {
            Ok(folder) => write_copies(&folder, now),
            Err(why) => (now.into_iter().map(|u| if u.bytes.is_some() { Unkept { why: why.clone(), ..u } } else { u }).collect(), Vec::new()),
        };
        for (id, file) in copies {
            self.close_hold.placed.remember_copy(&id, file);
        }
        if left.is_empty() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return Hold::Idle;
        }
        Hold::Asking(Asking { list: left, confirm: false, picking: false })
    }
}

/// The new folder for a copy below `dir`: `Shale unsaved text <day>`, numbered when the name is taken. Always made new (`create_dir`): a folder that is there is never used.
fn new_folder(dir: &Path) -> Result<PathBuf, String> {
    let base = format!("Shale unsaved text {}", crate::today::today_string());
    for n in 1..1000u32 {
        let path = dir.join(if n == 1 { base.clone() } else { format!("{base} ({n})") });
        match std::fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(why_of(&e)),
        }
    }
    Err(tr("close-hold-folder-taken"))
}

/// Write each text below `folder` under its safe relative path, never over a file (a taken name is numbered). What could not be written is returned with its reason; the
/// other value is the files that were written, by the id of their text. A text with nothing to copy stays as it is.
fn write_copies(folder: &Path, list: Vec<Unkept>) -> (Vec<Unkept>, Vec<(String, PathBuf)>) {
    let (mut left, mut copies) = (Vec::new(), Vec::new());
    for mut text in list {
        let Some(bytes) = text.bytes.as_deref() else {
            left.push(text);
            continue;
        };
        let target = folder.join(crate::recovery::safe_rel(&text.rel));
        let made = target.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| crate::recovery::create_numbered(&target, bytes));
        match made {
            Ok(file) => copies.push((text.id, file)),
            Err(e) => {
                text.why = why_of(&e);
                left.push(text);
            }
        }
    }
    (left, copies)
}

/// What the buttons of the question are.
struct View {
    act: Option<Act>,
}

/// Draw the question of a close during a move (VAULT-074).
fn draw_moving(ctx: &egui::Context, from: &str, to: &str) -> Option<Act> {
    let mut view = View { act: None };
    let shown = Dialog::new("close-hold-moving", tr("close-hold-moving-title")).width(420.0).show_with_footer(
        ctx,
        &mut view,
        |ui, _| {
            ui.label(tr_args("close-hold-moving-body", &[("from", from), ("to", to)]));
        },
        |ui, view| {
            ui.horizontal_wrapped(|ui| {
                for (text, act) in [(tr("close-hold-moving-now"), Act::Close), (tr("close-hold-cancel"), Act::Cancel)] {
                    if ui.button(text).clicked() {
                        view.act = Some(act);
                    }
                }
            });
        },
    );
    view.act.or(shown.should_close().then_some(Act::Cancel))
}

/// Draw the question: the texts, each with its reason, and the choices. Esc is the caller's (the keys are taken in `logic`); the close button and a click beside are the
/// same as Esc.
fn draw(ctx: &egui::Context, asking: &Asking) -> Option<Act> {
    let confirm = asking.confirm;
    // a chat save that only waits is not lost yet, and the words do not say so (CHAT-581)
    let waits = asking.list.iter().filter(|u| u.waits).count();
    let (title, lead) = if confirm {
        (tr("close-hold-confirm-title"), tr("close-hold-lost"))
    } else if waits == asking.list.len() {
        (tr("close-hold-wait-title"), tr("close-hold-wait-body"))
    } else {
        (tr("close-hold-title"), tr("close-hold-body"))
    };
    let muted = crate::theme::palette().muted;
    let mut view = View { act: None };
    let list = &asking.list;
    let shown = Dialog::new("close-hold", title).width(480.0).show_with_footer(
        ctx,
        &mut view,
        |ui, _| {
            ui.label(lead);
            ui.add_space(6.0);
            for text in list {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&text.name).strong());
                    ui.label(RichText::new(&text.why).color(muted));
                });
            }
            if !confirm && waits > 0 && waits < list.len() {
                ui.add_space(6.0);
                ui.label(RichText::new(tr("close-hold-wait-hint")).color(muted));
            }
        },
        |ui, view| {
            ui.horizontal_wrapped(|ui| {
                let choices = if confirm {
                    vec![(tr("close-hold-without"), Act::Close), (tr("close-hold-back"), Act::Back)]
                } else {
                    vec![(tr("close-hold-try"), Act::TryAgain), (tr("close-hold-copy"), Act::Save), (tr("close-hold-without"), Act::Without), (tr("close-hold-cancel"), Act::Cancel)]
                };
                for (text, act) in choices {
                    if ui.button(text).clicked() {
                        view.act = Some(act);
                    }
                }
            });
        },
    );
    view.act.or(shown.should_close().then_some(if confirm { Act::Back } else { Act::Cancel }))
}

/// The texts that the open question lists (tests).
#[cfg(test)]
pub(crate) fn listed(hold: &CloseHold) -> Vec<Unkept> {
    match &hold.state {
        Hold::Asking(a) => a.list.clone(),
        _ => Vec::new(),
    }
}

/// The question is the second one (the one that names what is lost).
#[cfg(test)]
pub(crate) fn confirming(hold: &CloseHold) -> bool {
    matches!(&hold.state, Hold::Asking(a) if a.confirm)
}
