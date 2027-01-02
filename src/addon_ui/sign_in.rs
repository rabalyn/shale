//! The sign-in steps as a dialog (EXT-012, EXT-056, EXT-094, EXT-090): the add-on names a step, the host draws it, collects the
//! answer and sends it with `invoke` of the action `sign_in`; the add-on's result is the next step. The dialog is the entry
//! `<id>/sign_in` of `modal_sources`, opened from an add-on's account in Settings → Add-ons when its manifest has a sign-in flow
//! (capability `oauth`).
//!
//! * An **input** step is a form (a password field masked); the values are checked by `services::sign_in::SignIn::answer_input`.
//! * **A password and the code of the browser step never reach the add-on** (EXT-094): they are kept in the keyring by the host, on a
//!   worker thread, and the add-on is sent `{"stored": true}` in their place. The dialog never logs a password field.
//! * A **browser** step is opened by the host (`opener::open_signin_url`), which listens on the loopback address and waits on a worker
//!   thread; Cancel stops the wait.
//! * A **code**, an **emoji** step and a **QR code** step are shown and confirmed. The QR code is shown as its text for now: Shale has
//!   no QR encoder yet.
//!
//! Nothing here waits on the UI thread: a worker sends the answer and waits for the add-on's next step; the dialog polls its channel
//! every frame.

use crate::app::{Modal, ShaleApp};
use crate::dialog::Dialog;
use crate::extension::app::page::name_of;
use crate::extension::host::{Pending, Requester};
use crate::extension::services::sign_in::{start_request, Answer, SignIn, View};
use crate::modal_sources::ModalSource;
use crate::registry::Key;
use crate::theme;
use eframe::egui::{self, Context, Ui};
use serde_json::{json, Map, Value};
use shale_source_protocol::{methods, FieldKind, FlowAnswer, FlowStep};
use std::any::Any;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::Duration;

/// How long the host waits for the browser's answer.
const BROWSER_WAIT: Duration = Duration::from_secs(300);
/// How long the host waits for the add-on's answer to a step.
const ANSWER_WAIT: Duration = Duration::from_secs(60);

type Reply = Receiver<Result<Value, String>>;

/// What a worker thread is doing for the dialog.
enum Work {
    Idle,
    /// Keeping the secrets and sending the answer; the add-on's result arrives on the channel.
    Sending(Reply),
    /// Waiting for the browser's redirect, then as `Sending`; the flag cancels the wait.
    Browser(Reply, Arc<AtomicBool>),
}

/// The state of an open sign-in dialog.
pub struct SignInDialog {
    addon: String,
    account: String,
    /// The first step is asked for.
    first: Option<Pending>,
    flow: Option<Arc<SignIn>>,
    work: Work,
    failed: Option<String>,
    pub(super) typed: BTreeMap<String, String>,
    ticked: BTreeMap<String, bool>,
    problems: Vec<String>,
}

/// What the person pressed.
enum Act {
    Submit,
    Confirm(bool),
    Close,
}

/// Sends `answer` to the add-on and waits for its next step; the secrets were kept before (the add-on is never sent one).
fn send_answer(flow: &SignIn, requester: &Requester, answer: &FlowAnswer) -> Result<Value, String> {
    // (the answer in the log has its password fields hidden)
    tracing::debug!("sign-in answer: {}", flow.loggable(answer));
    let params = serde_json::to_value(flow.request(answer)).map_err(|e| e.to_string())?;
    match requester.request(methods::INVOKE, params).wait(ANSWER_WAIT) {
        Some(Ok(step)) => Ok(step),
        Some(Err(e)) => Err(e.message),
        None => Err("the add-on did not answer in time".to_string()),
    }
}

impl SignInDialog {
    fn new(addon: &str, account: &str, first: Pending) -> SignInDialog {
        SignInDialog { addon: addon.to_string(), account: account.to_string(), first: Some(first), flow: None, work: Work::Idle, failed: None, typed: BTreeMap::new(), ticked: BTreeMap::new(), problems: Vec::new() }
    }

    /// The flow is at `step` now: its form starts empty, and a browser step is opened and waited for.
    fn entered(&mut self, requester: Option<&Requester>) {
        self.typed.clear();
        self.ticked.clear();
        self.problems.clear();
        let Some(flow) = self.flow.clone() else { return };
        let View::Browser { url } = flow.view() else { return };
        if let Err(why) = crate::opener::open_signin_url(&url, false) {
            self.failed = Some(why);
            return;
        }
        let Some(requester) = requester.cloned() else {
            self.failed = Some("the add-on is not running".to_string());
            return;
        };
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&cancel);
        let spawned = std::thread::Builder::new().name("addon-sign-in".into()).spawn(move || {
            let result = flow.wait_redirect(&stop, BROWSER_WAIT).map_err(|e| e.to_string()).and_then(|answer| {
                flow.keep(&answer.secrets)?;
                send_answer(&flow, &requester, &answer.send)
            });
            // (the worker lets go of the flow before the dialog hears of the result, so the dialog may change it)
            drop(flow);
            let _ = tx.send(result);
        });
        match spawned {
            Ok(_) => self.work = Work::Browser(rx, cancel),
            Err(e) => self.failed = Some(format!("could not wait for the browser: {e}")),
        }
    }

    /// Takes the add-on's result in as the next step.
    fn take_step(&mut self, result: &Value, stored: bool, session_secret: bool) -> Result<(), String> {
        match self.flow.as_mut() {
            Some(flow) => Arc::get_mut(flow).ok_or_else(|| "the sign-in is still busy".to_string())?.advance(result),
            None => {
                let step: FlowStep = serde_json::from_value(result.clone()).map_err(|e| format!("the add-on's answer is not a sign-in step: {e}"))?;
                self.flow = Some(Arc::new(SignIn::start_with(&self.addon, &self.account, step, stored, session_secret)?));
                Ok(())
            }
        }
    }

    /// Every frame, without waiting: the add-on's answer to the last request, if it has come.
    fn poll(&mut self, stored: bool, session_secret: bool, requester: Option<&Requester>) {
        let mut arrived = None;
        if let Some(p) = &self.first {
            if let Some(answer) = p.wait(Duration::ZERO) {
                arrived = Some(answer.map_err(|e| e.message));
            }
        } else if let Work::Sending(rx) | Work::Browser(rx, _) = &self.work {
            arrived = match rx.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Err("the sign-in stopped".to_string())),
            };
        }
        let Some(result) = arrived else { return };
        self.first = None;
        self.work = Work::Idle;
        match result.and_then(|v| self.take_step(&v, stored, session_secret)) {
            Ok(()) => self.entered(requester),
            Err(why) => self.failed = Some(why),
        }
    }

    fn busy(&self) -> bool {
        self.first.is_some() || !matches!(self.work, Work::Idle)
    }

    /// Stops what waits (the browser step's listener).
    fn cancel(&mut self) {
        if let Work::Browser(_, cancel) = &self.work {
            cancel.store(true, Ordering::SeqCst);
        }
    }

    /// Keeps the secrets of `answer` in the keyring and sends the rest to the add-on, on a worker thread.
    fn send(&mut self, answer: Answer, requester: Option<&Requester>) {
        let (Some(flow), Some(requester)) = (self.flow.clone(), requester.cloned()) else {
            self.failed = Some("the add-on is not running".to_string());
            return;
        };
        let (tx, rx) = channel();
        let spawned = std::thread::Builder::new().name("addon-sign-in".into()).spawn(move || {
            let result = flow.keep(&answer.secrets).and_then(|()| send_answer(&flow, &requester, &answer.send));
            drop(flow);
            let _ = tx.send(result);
        });
        match spawned {
            Ok(_) => self.work = Work::Sending(rx),
            Err(e) => self.failed = Some(format!("could not send the answer: {e}")),
        }
    }

    /// The person pressed Continue on a form: the values are checked, and what is kept goes to the keyring, not to the add-on.
    fn submit(&mut self, requester: Option<&Requester>) {
        let Some(flow) = self.flow.clone() else { return };
        let View::Form(fields) = flow.view() else { return };
        let mut values = Map::new();
        for f in &fields {
            let v = match f.kind {
                FieldKind::Checkbox => json!(self.ticked.get(&f.id).copied().unwrap_or(false)),
                _ => json!(self.typed.get(&f.id).cloned().unwrap_or_default()),
            };
            values.insert(f.id.clone(), v);
        }
        match flow.answer_input(&Value::Object(values)) {
            Ok(answer) => {
                self.typed.clear();
                self.problems.clear();
                self.send(answer, requester);
            }
            Err(problems) => self.problems = problems,
        }
    }
}

fn form(ui: &mut Ui, d: &mut SignInDialog, fields: &[shale_source_protocol::FlowField], acts: &mut Vec<Act>) {
    for f in fields {
        let label = if f.required { format!("{} *", f.label) } else { f.label.clone() };
        match f.kind {
            FieldKind::Checkbox => {
                let on = d.ticked.entry(f.id.clone()).or_default();
                crate::clickable::pointer(ui.checkbox(on, &label));
            }
            _ => {
                let text = d.typed.entry(f.id.clone()).or_default();
                ui.horizontal(|ui| {
                    ui.label(&label);
                    // a password is typed masked (EXT-094)
                    ui.add(egui::TextEdit::singleline(text).password(f.kind == FieldKind::Password).id_salt(("addon-sign-in", &f.id)));
                });
            }
        }
    }
    for p in &d.problems {
        theme::problem(ui, p);
    }
    if crate::clickable::pointer(ui.add_enabled(!d.busy(), egui::Button::new("Continue"))).clicked() {
        acts.push(Act::Submit);
    }
}

fn confirm(ui: &mut Ui, busy: bool, yes: &str, no: Option<&str>, acts: &mut Vec<Act>) {
    ui.horizontal(|ui| {
        if crate::clickable::pointer(ui.add_enabled(!busy, egui::Button::new(yes))).clicked() {
            acts.push(Act::Confirm(true));
        }
        if let Some(no) = no {
            if crate::clickable::pointer(ui.add_enabled(!busy, egui::Button::new(no))).clicked() {
                acts.push(Act::Confirm(false));
            }
        }
    });
}

fn step(ui: &mut Ui, d: &mut SignInDialog, view: View, acts: &mut Vec<Act>) {
    let busy = d.busy();
    match view {
        View::Form(fields) => form(ui, d, &fields, acts),
        View::Browser { .. } => {
            theme::paragraph(ui, "Continue in your browser. Shale opened the sign-in page and waits for the answer here.");
        }
        View::Code { code, hint } => {
            ui.label(egui::RichText::new(code).monospace().size(theme::title_size()));
            if let Some(h) = hint {
                theme::hint(ui, h);
            }
            confirm(ui, busy, "Continue", None, acts);
        }
        View::Qr(data) => {
            theme::hint(ui, "Shale cannot draw a QR code yet. This is what it holds:");
            ui.label(egui::RichText::new(data).monospace());
            confirm(ui, busy, "Continue", None, acts);
        }
        View::Emoji(emoji) => {
            theme::paragraph(ui, "Do these match what the other device shows?");
            ui.label(egui::RichText::new(emoji.join(" ")).size(32.0));
            confirm(ui, busy, "They match", Some("They differ"), acts);
        }
        View::Done => {
            theme::paragraph(ui, "You are signed in.");
        }
        View::Failed(why) => {
            theme::problem(ui, why);
        }
    }
}

/// Draws the dialog and does what it asks for; false closes it (the entry `<id>/sign_in` of `modal_sources`).
pub fn draw(app: &mut ShaleApp, ctx: &Context, state: &mut dyn Any) -> bool {
    let Some(d) = state.downcast_mut::<SignInDialog>() else { return true };
    let requester = app.addons_app.requester(&d.addon);
    // (an add-on that is handed its own session gets the code of a redirect once, EXT-168, EXT-171)
    d.poll(app.addons_app.keeps_secrets(&d.addon), app.addons_app.hands_session(&d.addon), requester.as_ref());
    if d.busy() {
        ctx.request_repaint_after(Duration::from_millis(100));
    }
    let mut acts: Vec<Act> = Vec::new();
    let title = format!("Sign in to {}", name_of(&d.addon));
    let resp = Dialog::new(("addon-sign-in", d.addon.clone()), title).width(480.0).show(ctx, |ui| {
        if let Some(why) = d.failed.clone() {
            theme::problem(ui, why);
        } else if d.flow.is_none() {
            ui.label(crate::app::muted("Asking the add-on for the first step…"));
        } else if let Some(view) = d.flow.as_ref().map(|f| f.view()) {
            step(ui, d, view, &mut acts);
            if d.busy() {
                ui.label(crate::app::muted("Waiting…"));
            }
        }
        let finished = d.failed.is_some() || d.flow.as_ref().is_some_and(|f| f.finished());
        if crate::clickable::pointer(ui.button(if finished { "Close" } else { "Cancel" })).clicked() {
            acts.push(Act::Close);
        }
    });
    let mut keep = !resp.should_close();
    for act in acts {
        match act {
            Act::Submit => d.submit(requester.as_ref()),
            Act::Confirm(yes) => {
                if let Some(flow) = d.flow.clone() {
                    let answer = Answer { send: flow.answer_confirm(yes), secrets: Vec::new() };
                    d.send(answer, requester.as_ref());
                }
            }
            Act::Close => keep = false,
        }
    }
    if !keep {
        d.cancel();
    }
    keep
}

impl ShaleApp {
    /// Opens the sign-in dialog of `account` of add-on `addon` (Settings → Add-ons): the add-on is asked for the first step
    /// (EXT-012). Refused, in words, for an add-on that has no sign-in flow or is not switched on.
    pub(crate) fn addon_sign_in(&mut self, ctx: &Context, addon: &str, account: &str) {
        // the add-on is not asked for a first step while a dialog that holds something is in the way (#1519)
        if self.refuse_for_dialog() {
            return;
        }
        let Some(source) = Key::new(addon, super::register::SIGN_IN).ok().and_then(|k| ModalSource::of_key(&k)) else {
            self.toast(format!("{} has no sign-in, or is switched off.", name_of(addon)));
            return;
        };
        match self.addon_invoke(ctx, addon, &start_request(account)) {
            Ok(first) => self.open_modal(Modal::of_source(source, SignInDialog::new(addon, account, first))),
            Err(why) => self.toast(why),
        }
    }
}

#[cfg(test)]
impl SignInDialog {
    /// What the dialog draws now, once the add-on has named a step.
    pub(super) fn view(&self) -> Option<View> {
        self.flow.as_ref().map(|f| f.view())
    }

    /// Why the sign-in stopped, if it did.
    pub(super) fn failure(&self) -> Option<&str> {
        self.failed.as_deref()
    }
}

/// The open sign-in dialog of the window, if there is one.
#[cfg(test)]
pub(super) fn open_dialog(modal: &mut Option<Modal>) -> Option<&mut SignInDialog> {
    match modal {
        Some(Modal::Source(m)) => m.state.downcast_mut::<SignInDialog>(),
        _ => None,
    }
}
