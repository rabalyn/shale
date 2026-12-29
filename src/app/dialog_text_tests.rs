//! Text typed in an open dialog (DATA-033, VAULT-036, VAULT-037, #1509): leaving a vault is refused while a dialog holds text, the vault that has loaded waits for
//! the dialog, the end of the program and the last net of `drop_vault_state` put the text into the recovery folder, and what is typed in an account dialog is
//! never written. Nothing is timed (DEV-130). Under each test, `break:` names the line whose removal makes it fail. The end of the program is tested in
//! `program_end_tests.rs`, with the dialogs built here.

use super::dialog_text::{DialogText, Kept};
use super::group_update_tests::{swapped, W};
use super::vault_close::{Leave, Remove};
use super::vault_load::After;
use super::{Action, Modal, ShaleApp};
use crate::calendar::dialog::{CalendarDialog, EventDialog};
use crate::calendar::store::{CalendarSource, SourceKind};
use crate::config::MailAccount;
use crate::dms::upload_ui::{default_title, Ask, Form, Request, Stage};
use crate::formula_builder::{FormulaBuilder, Place, Target};
use crate::gitsync::wizard::Wizard;
use crate::mail::dialog::MailDialog;
use crate::palette::{Answer, Flow, Step};
use crate::secret::Secret;
use crate::social::accounts_ui::SocialDialog;
use crate::templates::capture::{Back, Dest, Window};
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// The words that are typed into the dialogs below.
pub(super) const CAPTURE_TEXT: &str = "capture-text-1509";
pub(super) const EVENT_TITLE: &str = "event-title-1509";
pub(super) const FORMULA_TEX: &str = "formula-tex-1509";
pub(super) const PASTED_TEXT: &str = "pasted-text-1509";
/// A user name and a secret that are typed into the account dialogs.
pub(super) const USER_NAME: &str = "user-name-1509";
pub(super) const SECRET: &str = "secret-value-1509";

/// A capture window of a new note, with `typed` added to the text it opened with.
pub(super) fn capture_modal(typed: &str) -> Modal {
    let dest = Dest::NewNote { folder: PathBuf::new(), name: "Idea".to_string(), prefix: false };
    let mut window = Window::new("Todo".to_string(), dest, "start".to_string(), 0, Back { pane: 0, tab: 0, note: None, cursor: None });
    window.text.push_str(typed);
    Modal::Capture(Box::new(window))
}

/// The event dialog of a new event, with `title` typed in (nothing typed: the dialog as it opened).
pub(super) fn event_modal(title: &str) -> Modal {
    let mut dialog = EventDialog::new_at("cal".to_string(), 1_800_000_000);
    dialog.title = title.to_string();
    Modal::event(dialog)
}

/// The formula builder on an empty place, with `tex` typed in.
pub(super) fn formula_modal(tex: &str) -> Modal {
    let mut builder = FormulaBuilder::new(PathBuf::from("Plan.md"), Place::at(Target::Note, "", 0..0));
    builder.tex = tex.to_string();
    Modal::Formula(Box::new(builder))
}

fn path_modal() -> Modal {
    use crate::media::paste_in::{Insert, Question, To};
    let to = To::Note { rel: "Plan.md".into(), text: String::new(), at: 0..0, line: false };
    let text = Insert { before: String::new(), at: 0..0, line: false, links: vec![PASTED_TEXT.to_string()] };
    Modal::PathPaste(Box::new(super::path_paste::PathPaste { question: Question { files: Vec::new(), to, text }, root: PathBuf::new() }))
}

/// The dialogs that hold text, each with something typed: the name its words say, the dialog, and a word of its text.
pub(super) fn dialogs_with_text() -> Vec<(&'static str, Modal, &'static str)> {
    vec![
        ("Capture", capture_modal(CAPTURE_TEXT), CAPTURE_TEXT),
        ("Event", event_modal(EVENT_TITLE), EVENT_TITLE),
        ("Formula builder", formula_modal(FORMULA_TEX), FORMULA_TEX),
        ("Lift headings?", Modal::LiftPaste { text: format!("## {PASTED_TEXT}\n") }, PASTED_TEXT),
        ("Paste a path", path_modal(), PASTED_TEXT),
    ]
}

/// A default value without the pattern that makes `field_reassign_with_default` ask for a struct update (which a type with private fields cannot have).
fn fresh<T: Default>() -> T {
    T::default()
}

/// The dialogs with a password or a token, each with the user name and the secret typed in, and a window whose state they are (the sync wizard is the window's).
pub(super) fn dialogs_with_secrets(app: &mut ShaleApp) -> Vec<(&'static str, Modal)> {
    let caldav = SourceKind::Caldav { url: "https://calendar.example".to_string(), username: USER_NAME.to_string(), password: Secret::new(SECRET) };
    let source = CalendarSource { id: "work".to_string(), name: "Work".to_string(), color: "#336699".to_string(), enabled: true, sync_minutes: 15, kind: caldav };
    let account = MailAccount { id: "mail-1".to_string(), user: USER_NAME.to_string(), ..MailAccount::default() };
    let mut mail = MailDialog::new(vec![account], 5, false);
    mail.passwords.insert("mail-1".to_string(), Secret::new(SECRET));
    let mut social: SocialDialog = fresh();
    social.handle = USER_NAME.to_string();
    social.secret = Secret::new(SECRET);
    let mut wizard: Wizard = fresh();
    wizard.user = USER_NAME.to_string();
    wizard.token = Secret::new(SECRET);
    app.sync.setup.wizard = Some(wizard);
    vec![("Calendars", Modal::calendars(CalendarDialog::new(vec![source], false))), ("Mail accounts", Modal::mail_accounts(mail)), ("Feed accounts", Modal::social(social)), ("Turn on sync", Modal::SyncWizard)]
}

fn root_of(w: &W) -> PathBuf {
    w.app.vault.as_ref().unwrap().root.clone()
}

fn is_open(app: &ShaleApp, dir: &Path) -> bool {
    app.vault.as_ref().is_some_and(|v| crate::known_vaults::canonical(&v.root) == crate::known_vaults::canonical(dir))
}

/// A second vault with a note.
fn other_vault(tag: &str) -> test_dir::TestDir {
    let d = test_dir::TestDir::new(&format!("dialog-text-other-{tag}"));
    std::fs::write(d.join("Meeting.md"), "# Meeting\n").unwrap();
    d
}

/// How many messages say that a vault is not left (or not taken in) because of a dialog.
fn told(app: &ShaleApp, part: &str) -> usize {
    app.toasts.iter().filter(|(t, _)| t.contains(part)).count()
}

const NOT_LEFT: &str = "is open with text in it, so the vault is not left";

/// The capture window is open and still holds what was typed.
fn capture_kept(app: &ShaleApp) -> bool {
    matches!(&app.modal, Some(Modal::Capture(c)) if c.text == format!("start{CAPTURE_TEXT}"))
}

// spec: DATA-033, VAULT-036, VAULT-037
#[test]
fn data_033_a_switch_a_close_and_the_start_screen_are_refused_with_capture_text_open_and_the_same_leave_works_when_it_is_gone() {
    let mut w = W::new("refuse");
    let (a, other) = (root_of(&w), other_vault("refuse"));
    w.app.modal = Some(capture_modal(CAPTURE_TEXT));
    // a switch
    w.app.open_vault_in_background(&other, After::Nothing);
    // break: in `leave_ready` (vault_close.rs) take out the test `self.dialog_holds_leave()`
    assert!(w.app.pending_leave.is_none() && !w.app.vault_load.is_loading(), "no wait and no load starts");
    assert_eq!(told(&w.app, NOT_LEFT), 1, "{:?}", w.app.toasts);
    assert!(told(&w.app, "Capture “Todo”") == 1, "the message names the dialog: {:?}", w.app.toasts);
    assert!(capture_kept(&w.app) && is_open(&w.app, &a));
    // a close of the open vault
    w.app.close_vault(&a, Remove::default());
    assert_eq!(told(&w.app, NOT_LEFT), 2, "{:?}", w.app.toasts);
    assert!(w.app.pending_leave.is_none() && capture_kept(&w.app) && is_open(&w.app, &a));
    assert!(w.app.cfg.vaults.contains(&a), "the vault stays in the list");
    // back to the start screen
    assert!(!w.app.leave_open_vault());
    assert_eq!(told(&w.app, NOT_LEFT), 3, "{:?}", w.app.toasts);
    assert!(w.app.pending_leave.is_none() && capture_kept(&w.app) && is_open(&w.app, &a));
    // a frame says nothing more: the message is told with the leave, never per frame
    w.hl.frames(&mut w.app, 3);
    assert_eq!(told(&w.app, NOT_LEFT), 3, "{:?}", w.app.toasts);
    // the dialog is gone: the same leave works
    w.app.modal = None;
    assert!(w.app.leave_open_vault());
    assert!(w.app.vault.is_none());
}

// spec: VAULT-036, DATA-033, VAULT-037
#[test]
fn data_033_a_leave_that_waited_for_the_update_is_refused_once_when_a_dialog_with_text_was_opened_meanwhile() {
    let mut w = W::new("waited");
    let (a, other) = (root_of(&w), other_vault("waited"));
    w.quiet_edit("Adressbuch/Team A.md", swapped);
    w.app.open_vault_in_background(&other, After::Nothing);
    assert!(w.app.pending_leave.is_some(), "it waits for the update of the group lists");
    // the dialog is opened while it waits (`shale capture` from outside, say)
    w.app.modal = Some(capture_modal(CAPTURE_TEXT));
    let ctx = egui::Context::default();
    crate::ui_test_support::poll_until("the wait is over", || {
        w.app.groups_tick(&ctx);
        w.app.vault_leave_tick();
        w.app.pending_leave.is_none()
    });
    // break: in `leave_ready` take out the test `self.dialog_holds_leave()` (the wait goes on to open the other vault)
    assert_eq!(told(&w.app, NOT_LEFT), 1, "{:?}", w.app.toasts);
    assert!(capture_kept(&w.app) && is_open(&w.app, &a) && !w.app.vault_load.is_loading());
    for _ in 0..3 {
        w.app.vault_leave_tick();
        w.app.vault_load_tick(&ctx);
    }
    assert_eq!(told(&w.app, NOT_LEFT), 1, "it is over: told once");
}

// spec: DATA-033, VAULT-037
#[test]
fn data_033_a_vault_that_has_loaded_is_not_taken_in_while_a_dialog_with_text_is_open_and_is_when_it_is_gone() {
    let mut w = W::new("loaded");
    let (a, other) = (root_of(&w), other_vault("loaded"));
    // the worker wakes the window after it has sent what it read: from then on one tick would take the vault in
    let (load_ctx, arrived) = (egui::Context::default(), Arc::new(AtomicBool::new(false)));
    let seen = arrived.clone();
    load_ctx.set_request_repaint_callback(move |_| seen.store(true, Ordering::SeqCst));
    let ctx_before = w.app.ctx.replace(load_ctx);
    w.app.open_vault_in_background(&other, After::Nothing);
    w.app.ctx = ctx_before;
    assert!(w.app.vault_load.is_loading());
    // the dialog is opened during the load
    w.app.modal = Some(capture_modal(CAPTURE_TEXT));
    crate::ui_test_support::poll_until("the other vault has been read", || arrived.load(Ordering::SeqCst));
    let ctx = egui::Context::default();
    for _ in 0..3 {
        w.app.vault_load_tick(&ctx);
    }
    // break: in `vault_load_tick` take out the block with `self.vault_load.arrived()`
    assert!(is_open(&w.app, &a), "the loaded vault waits");
    assert!(w.app.vault_load.is_loading() && capture_kept(&w.app));
    assert_eq!(told(&w.app, "the dialog “Capture “Todo”” is open with text in it"), 1, "told once per load: {:?}", w.app.toasts);
    w.app.modal = None;
    w.app.vault_load_tick(&ctx);
    assert!(is_open(&w.app, &other), "taken in after the dialog was closed");
}

// spec: DATA-033, VAULT-037
#[test]
fn data_033_cancel_of_a_load_works_while_a_dialog_with_text_is_open() {
    let mut w = W::new("cancel-load");
    let (a, other) = (root_of(&w), other_vault("cancel-load"));
    w.app.open_vault_in_background(&other, After::Nothing);
    w.app.modal = Some(capture_modal(CAPTURE_TEXT));
    w.app.vault_load.cancel();
    assert!(!w.app.vault_load.is_loading());
    w.app.vault_load_tick(&egui::Context::default());
    assert!(is_open(&w.app, &a) && capture_kept(&w.app));
}

// spec: DATA-033
#[test]
fn data_033_a_dialog_that_is_as_it_opened_and_the_ways_to_leave_a_vault_do_not_block() {
    let mut w = W::new("untouched");
    let other = other_vault("untouched");
    let rename = Modal::Rename { rel: PathBuf::from("Plan.md"), name: w.app.rename_start_name(Path::new("Plan.md")), error: None };
    let free: Vec<(&str, Modal)> = vec![
        ("capture", capture_modal("")),
        ("event", event_modal("")),
        ("formula", formula_modal("")),
        ("rename", rename),
        ("new folder", Modal::NewFolder { parent: PathBuf::new(), name: String::new() }),
        ("palette", Modal::Palette),
        ("quick switch", Modal::QuickSwitch { query: "typed".to_string(), sel: 0 }),
        ("vault menu", Modal::Vaults(Box::new(crate::vault_menu::VaultModal::Menu { sel: 0 }))),
        ("data usage", Modal::DataUsage),
    ];
    for (name, modal) in free {
        w.app.modal = Some(modal);
        assert_eq!(w.app.open_dialog_text(), DialogText::Nothing, "{name}");
    }
    // Settings is the way to "Close this vault"
    w.app.open_settings(super::SettingsTab::Vault);
    assert_eq!(w.app.open_dialog_text(), DialogText::Nothing);
    // a switch goes on with the vault menu open
    w.app.modal = Some(Modal::Vaults(Box::new(crate::vault_menu::VaultModal::Menu { sel: 0 })));
    w.app.open_vault_in_background(&other, After::Nothing);
    // break: in `dialog_text_of` give `Modal::Vaults(_)` the kind `DialogText::unwritten("Vaults")`
    assert!(w.app.vault_load.is_loading());
    assert_eq!(told(&w.app, NOT_LEFT), 0, "{:?}", w.app.toasts);
}

// spec: DATA-033
#[test]
fn data_033_each_dialog_says_what_it_holds_and_what_it_holds_is_the_text_to_keep() {
    let mut w = W::new("kinds");
    let name = w.app.rename_start_name(Path::new("Plan.md"));
    let mut paperless = Ask { request: Request { rel: PathBuf::from("Scan.pdf"), abs: PathBuf::from("Scan.pdf"), local: None }, stage: Stage::Details(Box::new(Form::new(&default_title(Path::new("Scan.pdf"))))) };
    assert!(paperless.typed_details().is_none(), "the details as they opened");
    if let Stage::Details(form) = &mut paperless.stage {
        form.title.push_str("-changed");
    }
    let text_of = |m: Modal, w: &mut W| {
        w.app.modal = Some(m);
        w.app.open_dialog_text()
    };
    let rename = |name: String| Modal::Rename { rel: PathBuf::from("Plan.md"), name, error: None };
    for (modal, dialog, word) in [
        (capture_modal(CAPTURE_TEXT), "Capture “Todo”", CAPTURE_TEXT),
        (event_modal(EVENT_TITLE), "Event", EVENT_TITLE),
        (formula_modal(FORMULA_TEX), "Formula builder", FORMULA_TEX),
        (Modal::LiftPaste { text: PASTED_TEXT.to_string() }, "Lift headings?", PASTED_TEXT),
        (path_modal(), "Paste a path", PASTED_TEXT),
        (rename(format!("{name}-new")), "Rename Plan.md", "-new"),
        (Modal::NewFolder { parent: PathBuf::new(), name: "Ideas".to_string() }, "New folder in ", "Ideas"),
        (Modal::PaperlessUpload(Box::new(paperless)), "Paperless upload", "-changed"),
    ] {
        match text_of(modal, &mut w) {
            DialogText::Text { dialog: d, text } => assert!(d.starts_with(dialog) && text.contains(word), "{dialog}: {d}: {text}"),
            other => panic!("{dialog}: {other:?}"),
        }
    }
    assert_eq!(text_of(rename(String::new()), &mut w), DialogText::Nothing, "an emptied name holds nothing");
    assert_eq!(text_of(Modal::NewFolder { parent: PathBuf::new(), name: "  ".to_string() }, &mut w), DialogText::Nothing);
    // the capture text names where it goes, and a new note's front matter is written in front of the text, as Done does
    let mut window = match capture_modal(CAPTURE_TEXT) {
        Modal::Capture(c) => c,
        _ => unreachable!(),
    };
    window.front = "---\ntag: x\n---\n".to_string();
    w.app.modal = Some(Modal::Capture(window));
    match w.app.open_dialog_text() {
        DialogText::Text { text, .. } => assert!(text.contains("Into a new note “Idea”") && text.contains("---\ntag: x\n---\nstart"), "{text}"),
        other => panic!("{other:?}"),
    }
}

// spec: DATA-033
#[test]
fn data_033_the_dialogs_with_a_password_or_a_token_are_named_and_hold_input_that_is_never_written() {
    let mut w = W::new("secret-names");
    let dialogs = dialogs_with_secrets(&mut w.app);
    for (dialog, modal) in dialogs {
        w.app.modal = Some(modal);
        // break: in `dialog_text_of` or in the entry of the dialog let it be `Nothing`
        assert_eq!(w.app.open_dialog_text(), DialogText::unwritten(dialog), "{dialog}");
        assert!(w.app.dialog_holds_leave(), "{dialog} blocks a leave");
    }
}

fn says_text(_: &dyn std::any::Any) -> DialogText {
    DialogText::text("Odd", "typed")
}

// spec: DATA-033
#[test]
fn data_033_a_registered_dialog_with_a_password_field_is_never_text_whatever_its_function_says() {
    let desc = |secret_input| crate::modal_sources::ModalDesc { key: crate::registry::Key::new("zammad-extra", "odd").unwrap(), draw: |_, _, _| true, secret_input, held: says_text };
    // break: in `ModalDesc::held_in` (modal_sources.rs) take out the arm for `secret_input`
    assert_eq!(desc(true).held_in(&()), DialogText::unwritten("Odd"));
    assert_eq!(desc(false).held_in(&()), DialogText::text("Odd", "typed"));
    for (key, d) in crate::modal_sources::sources().iter() {
        if d.secret_input {
            assert!(!matches!(d.held_in(&()), DialogText::Text { .. }), "{key}");
        }
    }
}

// spec: DATA-033
#[test]
fn data_033_the_last_net_of_dropping_the_vault_puts_the_text_aside_and_says_where() {
    let mut w = W::new("net");
    let recovery = test_dir::TestDir::new("dialog-text-net");
    w.app.recovery.root = recovery.to_path_buf();
    w.app.modal = Some(capture_modal(CAPTURE_TEXT));
    w.app.drop_vault_state();
    // break: in `drop_vault_state` take out the call of `keep_dialog_text_when_dropped`
    let file = recovery.join(crate::today::today_string()).join("open-dialog.txt");
    let text = std::fs::read_to_string(&file).expect("the text is in the recovery folder");
    assert!(text.contains(CAPTURE_TEXT) && text.contains("Capture “Todo”") && text.contains(&root_of(&w).display().to_string()), "{text}");
    assert!(w.app.modal.is_none());
    assert_eq!(told(&w.app, "recovery folder"), 1, "{:?}", w.app.toasts);
    assert!(told(&w.app, &file.display().to_string()) == 1, "the message says where: {:?}", w.app.toasts);
}

// spec: DATA-033
#[test]
fn data_033_the_last_net_names_a_dialog_with_input_that_is_not_kept_and_writes_nothing_of_it() {
    let mut w = W::new("net-unwritten");
    let recovery = test_dir::TestDir::new("dialog-text-net-unwritten");
    w.app.recovery.root = recovery.to_path_buf();
    let mut dialogs = dialogs_with_secrets(&mut w.app);
    let (name, modal) = dialogs.remove(1);
    w.app.modal = Some(modal);
    w.app.drop_vault_state();
    assert_eq!(told(&w.app, name), 1, "{:?}", w.app.toasts);
    assert!(!recovery.join(crate::today::today_string()).exists(), "nothing was written");
}

// spec: DATA-033
#[test]
fn data_033_a_leave_that_a_dialog_refuses_saves_and_drops_nothing() {
    let mut w = W::new("nothing-dropped");
    w.dirty_edit(Path::new("Plan.md"), |t| format!("{t}\ntyped\n"));
    let before = w.app.notes[Path::new("Plan.md")].text.to_string();
    w.app.modal = Some(capture_modal(CAPTURE_TEXT));
    assert!(!w.app.leave_ready(&Leave::Start));
    // break: in `leave_ready` put the test of the dialog after `prepare_vault_switch` (the flush saves the note)
    assert!(w.app.notes[Path::new("Plan.md")].dirty, "nothing was saved");
    assert_eq!(w.app.notes[Path::new("Plan.md")].text.to_string(), before);
    assert!(w.app.vault.is_some() && !w.app.tabbar.tabs.is_empty());
}

// spec: DATA-033
#[test]
fn data_033_a_text_that_cannot_be_put_aside_is_told_without_the_text() {
    let mut w = W::new("fail");
    let place = test_dir::TestDir::new("dialog-text-fail");
    // the recovery folder cannot be made: a file is in its place
    let blocked = place.join("blocked");
    std::fs::write(&blocked, b"x").unwrap();
    w.app.recovery.root = blocked;
    w.app.modal = Some(capture_modal(CAPTURE_TEXT));
    match w.app.rescue_open_dialog() {
        // break: in `rescue_open_dialog` put the text into the `why` of `Kept::Failed`
        Kept::Failed { dialog, why } => assert!(dialog.contains("Capture") && !why.contains(CAPTURE_TEXT), "{why}"),
        _ => panic!("the write failed"),
    }
    // the dialog is still open with its text, and the end of the program goes on
    w.app.keep_dialog_text_at_exit();
    assert!(capture_kept(&w.app));
}

// spec: DATA-033, VAULT-037
#[test]
fn data_033_a_load_that_failed_is_not_held_for_a_dialog_and_the_error_is_shown() {
    let mut w = W::new("failed-load");
    let (a, other) = (root_of(&w), other_vault("failed-load"));
    w.app.vault_load.with_opener(|_| Err("the folder is broken".to_string()));
    let (load_ctx, arrived) = (egui::Context::default(), Arc::new(AtomicBool::new(false)));
    let seen = arrived.clone();
    load_ctx.set_request_repaint_callback(move |_| seen.store(true, Ordering::SeqCst));
    let ctx_before = w.app.ctx.replace(load_ctx);
    w.app.open_vault_in_background(&other, After::Nothing);
    w.app.ctx = ctx_before;
    w.app.modal = Some(capture_modal(CAPTURE_TEXT));
    crate::ui_test_support::poll_until("the worker has answered", || arrived.load(Ordering::SeqCst));
    w.app.vault_load_tick(&egui::Context::default());
    // break: in `VaultLoad::arrived` (vault_load.rs) let a failed result count too (`f.ready.is_some()`)
    assert_eq!(told(&w.app, "has been read"), 0, "{:?}", w.app.toasts);
    assert!(told(&w.app, "the folder is broken") >= 1, "the error is shown: {:?}", w.app.toasts);
    assert!(!w.app.vault_load.is_loading() && w.app.vault_load.error.is_some());
    assert!(capture_kept(&w.app) && is_open(&w.app, &a), "the dialog and the open vault stay");
}

/// The palette asks "Name of the note" (Ctrl+N).
fn palette_asks_a_name(w: &mut W, ctx: &egui::Context) {
    w.app.new_note_flow(ctx);
    assert!(w.app.palette.is_open() && matches!(w.app.modal, Some(Modal::Palette)));
}

/// The box is shut while a handler runs, as `palette::ui::show` leaves it; `answers` were given and the handler runs again.
fn palette_answered(w: &mut W, ctx: &egui::Context, answers: Vec<Answer>) {
    w.app.palette.open = None;
    let mut flow = Flow::new("shale", "note.new", w.app.palette_context(ctx));
    flow.answers = answers;
    w.app.run_palette_command(ctx, flow);
}

// spec: DATA-033
#[test]
fn data_033_a_question_of_the_palette_with_typed_text_or_an_answer_refuses_a_leave_and_stays_open_and_answerable() {
    let mut w = W::new("palette-text");
    let other = other_vault("palette-text");
    let ctx = egui::Context::default();
    palette_asks_a_name(&mut w, &ctx);
    assert_eq!(w.app.open_dialog_text(), DialogText::Nothing, "nothing typed yet");
    w.app.palette.open.as_mut().unwrap().text = "name-typed-1509".to_string();
    // break: in `dialog_text_of` (dialog_text.rs) give `Modal::Palette` the kind `DialogText::Nothing`
    match w.app.open_dialog_text() {
        DialogText::Text { dialog, text } => assert!(dialog == "Command palette" && text == "Name of the note: name-typed-1509", "{dialog}: {text}"),
        other => panic!("{other:?}"),
    }
    w.app.open_vault_in_background(&other, After::Nothing);
    assert!(!w.app.vault_load.is_loading() && told(&w.app, NOT_LEFT) == 1, "{:?}", w.app.toasts);
    assert!(w.app.palette.is_open() && w.app.palette.open.as_ref().unwrap().text == "name-typed-1509", "the question is still open with its text");
    // the name is answered and the next question (the folder) is open: the answer is only in the flow
    palette_answered(&mut w, &ctx, vec![Answer::Text("answered-1509".to_string())]);
    assert!(matches!(&w.app.palette.open.as_ref().expect("the folder is asked").step.as_ref().unwrap().step, Step::Folder { .. }));
    match w.app.open_dialog_text() {
        DialogText::Text { text, .. } => assert_eq!(text, "answered-1509"),
        other => panic!("{other:?}"),
    }
    w.app.open_vault_in_background(&other, After::Nothing);
    assert!(!w.app.vault_load.is_loading() && told(&w.app, NOT_LEFT) == 2, "{:?}", w.app.toasts);
    assert_eq!(w.app.palette.flow.as_ref().unwrap().answers.len(), 1, "the answers are kept");
    assert!(w.app.palette.is_open(), "the question can still be answered");
}

// spec: DATA-033
#[test]
fn data_033_the_list_of_commands_with_typed_search_text_and_a_choice_do_not_block() {
    let mut w = W::new("palette-list");
    let other = other_vault("palette-list");
    let ctx = egui::Context::default();
    w.app.open_palette(&ctx);
    w.app.palette.open.as_mut().unwrap().text = "rename".to_string();
    assert_eq!(w.app.open_dialog_text(), DialogText::Nothing);
    // a choice with a search text, after a choice answer
    w.app.palette.open = None;
    let flow = Flow::new("shale", "settings.tab", w.app.palette_context(&ctx));
    w.app.run_palette_command(&ctx, flow);
    w.app.palette.open.as_mut().unwrap().text = "sync".to_string();
    // break: in `Palette::typed_text` (palette/steps.rs) count the field of a choice step too
    assert_eq!(w.app.open_dialog_text(), DialogText::Nothing);
    w.app.open_vault_in_background(&other, After::Nothing);
    assert!(w.app.vault_load.is_loading(), "{:?}", w.app.toasts);
}

// spec: DATA-033
#[test]
fn data_033_a_palette_command_that_leaves_the_vault_is_not_blocked_by_its_own_answers() {
    let mut w = W::new("palette-leave");
    let ctx = egui::Context::default();
    w.app.register_palette_handler(
        "test-leave",
        Arc::new(|app: &mut ShaleApp, flow: &Flow| {
            if flow.text(0).is_none() {
                app.palette.ask(Step::Text { label: "Say it".to_string(), default: String::new(), links: false });
            } else {
                app.leave_open_vault();
            }
        }),
    );
    w.app.run_palette_command(&ctx, Flow::new("test-leave", "go", w.app.palette_context(&ctx)));
    assert!(w.app.palette.is_open());
    // the box is shut while the handler of the answer runs
    w.app.palette.open = None;
    let mut flow = Flow::new("test-leave", "go", w.app.palette_context(&ctx));
    flow.answers = vec![Answer::Text("answer-1509".to_string())];
    w.app.run_palette_command(&ctx, flow);
    // break: in `Palette::typed_text` (palette/steps.rs) take out the test of `self.open` (the answers of the flow are read while the handler runs)
    assert!(w.app.vault.is_none(), "the command left the vault: {:?}", w.app.toasts);
    assert_eq!(told(&w.app, "is open with text in it"), 0, "{:?}", w.app.toasts);
}

// spec: DATA-033
#[test]
fn data_033_an_answer_is_still_held_when_other_questions_go_on_in_the_same_box() {
    let mut w = W::new("palette-goes-on");
    let ctx = egui::Context::default();
    // as the questions about differing properties go on from the questions of a template
    w.app.register_palette_handler(
        "test-first",
        Arc::new(|app: &mut ShaleApp, flow: &Flow| {
            app.palette.begin(Flow::new("test-second", "go", flow.context.clone()));
            app.palette.ask(Step::Choice { label: "Keep it?".to_string(), options: vec!["Yes".to_string()], header: String::new(), footer: String::new() });
        }),
    );
    let mut flow = Flow::new("test-first", "go", w.app.palette_context(&ctx));
    flow.answers = vec![Answer::Text("first-answer-1509".to_string())];
    w.app.run_palette_command(&ctx, flow);
    // break: in `Palette::begin` (palette/steps.rs) take out the `carried.extend` of the flow before
    assert_eq!(w.app.open_dialog_text(), DialogText::text("Command palette", "first-answer-1509"));
    // the box is closed: nothing of it is left for the next one
    w.app.palette.close(&ctx);
    palette_asks_a_name(&mut w, &ctx);
    assert_eq!(w.app.open_dialog_text(), DialogText::Nothing);
}

// ---- a dialog that holds text is not replaced by another one (DATA-033, #1519)

const BUSY: &str = "another dialog was not opened";

/// A window with the capture text open (and the note `Meeting.md` open, for the commands that need one).
fn with_capture(tag: &str) -> W {
    let mut w = W::new(tag);
    w.app.open(Path::new("Meeting.md"), false);
    w.hl.frames(&mut w.app, 2);
    w.app.modal = Some(capture_modal(CAPTURE_TEXT));
    w
}

type Opener = Box<dyn Fn(&mut ShaleApp, &egui::Context)>;

fn op(f: impl Fn(&mut ShaleApp, &egui::Context) + 'static) -> Opener {
    Box::new(f)
}

/// Everything a person can ask for that opens a dialog, each as the function that does it (a click, a command, a file opened, an action of the queue).
fn openers() -> Vec<(&'static str, Opener)> {
    let queued = |action: fn() -> Action| {
        op(move |app, _| {
            app.actions.push(action());
            app.process_actions();
        })
    };
    vec![
        ("settings", op(|app, _| app.open_settings(super::SettingsTab::Vault))),
        ("data usage", op(|app, _| app.open_data_usage())),
        ("vault menu", op(|app, _| app.open_vault_menu())),
        ("calendar settings", op(|app, _| app.open_calendar_settings())),
        ("feed accounts", op(|app, _| app.open_social_accounts())),
        ("sync wizard", op(|app, _| app.open_sync_wizard())),
        ("headings", op(|app, _| app.open_headings())),
        ("palette", op(|app, ctx| app.open_palette(ctx))),
        ("new note", op(|app, ctx| app.new_note_flow(ctx))),
        ("rename", queued(|| Action::Rename(PathBuf::from("Meeting.md")))),
        ("new folder", queued(|| Action::NewFolder(PathBuf::new()))),
        ("trash", queued(|| Action::Trash(PathBuf::from("Meeting.md")))),
    ]
}

// spec: DATA-036
#[test]
fn data_036_a_dialog_with_text_is_not_replaced_by_a_click_a_command_or_an_action_and_the_same_request_works_when_it_is_gone() {
    let ctx = egui::Context::default();
    for (name, open) in openers() {
        let mut w = with_capture("replaced");
        open(&mut w.app, &ctx);
        // break: in `ShaleApp::open_modal` (dialog_text.rs) take out the test `refuse_for_dialog`, or in the opener `open_modal` becomes a plain assignment
        assert!(capture_kept(&w.app), "{name}: the text is still in the window");
        assert_eq!(told(&w.app, BUSY), 1, "{name}: told once: {:?}", w.app.toasts);
        assert!(told(&w.app, "Capture “Todo”") == 1, "{name}: the message names the dialog");
        assert!(!w.app.palette.is_open() && w.app.sync.setup.wizard.is_none(), "{name}: nothing of the opener was started");
        // a frame says nothing more
        w.hl.frames(&mut w.app, 2);
        assert_eq!(told(&w.app, BUSY), 1, "{name}: not told again: {:?}", w.app.toasts);
        // the dialog is gone: the same request works
        w.app.modal = None;
        open(&mut w.app, &ctx);
        assert!(w.app.modal.is_some() && !matches!(w.app.modal, Some(Modal::Capture(_))), "{name}: it opens now");
    }
}

// spec: DATA-036
#[test]
fn data_036_a_dialog_that_is_as_it_opened_is_replaced_as_before() {
    let ctx = egui::Context::default();
    for (name, open) in openers() {
        let mut w = with_capture("untouched-replaced");
        w.app.modal = Some(capture_modal(""));
        open(&mut w.app, &ctx);
        assert_eq!(told(&w.app, BUSY), 0, "{name}: {:?}", w.app.toasts);
        assert!(!matches!(w.app.modal, Some(Modal::Capture(_))), "{name}: the window made way");
    }
}

// spec: DATA-036
#[test]
fn data_036_dropped_files_are_refused_with_a_message_that_nothing_was_imported_and_an_import_dialog_that_is_open_takes_more() {
    let mut w = with_capture("import");
    let files = test_dir::TestDir::new("dialog-text-import-files");
    for name in ["one.md", "two.md"] {
        std::fs::write(files.join(name), "# note\n").unwrap();
    }
    let paths = |name: &str| vec![files.join(name)];
    let (items, notes) = crate::import::items_from_paths(&paths("one.md"));
    w.app.open_import(items, notes, None);
    // break: in `open_import` (drops.rs) take out the test `refuse_import_for_dialog`
    assert!(capture_kept(&w.app), "the capture window stays");
    assert_eq!(told(&w.app, "so nothing was imported"), 1, "{:?}", w.app.toasts);
    // the same drop works when the dialog is gone, and a second drop is added to the dialog that is open
    w.app.modal = None;
    let (items, notes) = crate::import::items_from_paths(&paths("one.md"));
    w.app.open_import(items, notes, None);
    let (items, notes) = crate::import::items_from_paths(&paths("two.md"));
    // break: in `refuse_import_for_dialog` take out the test of `Modal::Import` (the dialog would refuse more files for itself)
    w.app.open_import(items, notes, None);
    match &w.app.modal {
        Some(Modal::Import(d)) => assert_eq!(d.items.len(), 2, "the second drop was added"),
        _ => panic!("the Import dialog is open"),
    }
    assert_eq!(told(&w.app, "so nothing was imported"), 1, "no new message: {:?}", w.app.toasts);
}

// spec: DATA-036
#[test]
fn data_036_a_paste_that_asks_a_question_is_refused_with_a_message_that_nothing_was_pasted() {
    let mut w = with_capture("paste");
    w.app.actions.push(Action::AskLiftHeadings("## pasted".to_string()));
    w.app.process_actions();
    // break: in the arm of `AskLiftHeadings` (app.rs) call `open_modal` without the test `refuse_paste_for_dialog`: the message is the generic one
    assert!(capture_kept(&w.app));
    assert_eq!(told(&w.app, "so nothing was pasted"), 1, "{:?}", w.app.toasts);
    w.app.modal = None;
    w.app.actions.push(Action::AskLiftHeadings("## pasted".to_string()));
    w.app.process_actions();
    assert!(matches!(&w.app.modal, Some(Modal::LiftPaste { text }) if text == "## pasted"));
}

// spec: DATA-036
#[test]
fn data_036_the_end_of_modals_keeps_the_dialog_that_was_taken_out_when_another_one_was_shown_in_the_frame() {
    let mut w = with_capture("put-back");
    let held = w.app.modal.take().unwrap();
    // something showed a dialog while the capture window was drawn
    w.app.modal = Some(Modal::DataUsage);
    // break: in `put_back_modal` (dialog_text.rs) let it return after `self.modal.is_none()`
    w.app.put_back_modal(held, true);
    assert!(capture_kept(&w.app), "the window that holds text stays");
    assert_eq!(told(&w.app, BUSY), 1, "{:?}", w.app.toasts);
    // a window that holds nothing makes way, as before; and a window that closes itself leaves its successor
    w.app.modal = Some(Modal::DataUsage);
    w.app.put_back_modal(capture_modal(""), true);
    assert!(matches!(w.app.modal, Some(Modal::DataUsage)));
    w.app.put_back_modal(capture_modal(CAPTURE_TEXT), false);
    assert!(matches!(w.app.modal, Some(Modal::DataUsage)), "the dialog closed itself and its successor stays");
    assert_eq!(told(&w.app, BUSY), 1);
}

// spec: DATA-036
#[test]
fn data_036_a_palette_that_the_end_of_modals_drops_is_closed_and_opens_afresh_later() {
    let ctx = egui::Context::default();
    let mut w = with_capture("put-back-palette");
    let held = w.app.modal.take().unwrap();
    // the capture window is out for its frame, so the palette opens with a question
    w.app.new_note_flow(&ctx);
    assert!(w.app.palette.is_open() && matches!(w.app.modal, Some(Modal::Palette)));
    // break: in `put_back_modal` (dialog_text.rs) take out the call of `palette.close`
    w.app.put_back_modal(held, true);
    assert!(capture_kept(&w.app) && !w.app.palette.is_open() && w.app.palette.flow.is_none(), "the box is shut with its dialog");
    w.app.modal = None;
    w.app.open_palette(&ctx);
    assert!(w.app.palette.open.as_ref().is_some_and(|o| o.step.is_none()), "the list of commands, not the old question");
}

// spec: DATA-036
#[test]
fn data_036_the_button_of_an_add_on_link_in_the_import_dialog_closes_it_and_opens_the_page() {
    let mut w = W::new("import-link");
    w.app.open_import(vec![], vec![], None);
    let mut d = w.app.take_import_dialog().expect("the Import dialog is open");
    let closes = w.app.import_action(&mut d, crate::import::dialog::ImportAction::AddonLink(crate::link_row::Click::More));
    // break: in `import_action` (drops.rs) let `ImportAction::AddonLink` return false: the dialog stays and the page is refused
    assert!(closes, "the dialog the person chose to leave closes");
    w.app.process_actions();
    assert!(matches!(w.app.modal, Some(Modal::Settings { .. })), "the page of the add-ons opened");
    assert_eq!(told(&w.app, BUSY), 0, "{:?}", w.app.toasts);
}

// spec: DATA-036
#[test]
fn data_036_a_question_that_waits_for_a_free_window_waits_silently_while_a_dialog_holds_text() {
    let mut w = with_capture("waits");
    let ask = Ask { request: Request { rel: PathBuf::from("Meeting.md"), abs: w.dir.join("Meeting.md"), local: None }, stage: Stage::Consent { details: false } };
    w.app.dms.asks.push(ask);
    let ctx = egui::Context::default();
    for _ in 0..3 {
        w.app.dms_upload_tick(&ctx);
    }
    // break: in `dms_upload_tick` take out the test `self.modal.is_none()`
    assert_eq!(w.app.dms.asks.len(), 1, "the question is kept");
    assert!(capture_kept(&w.app) && told(&w.app, BUSY) == 0, "{:?}", w.app.toasts);
    w.app.modal = None;
    w.app.dms_upload_tick(&ctx);
    assert!(matches!(w.app.modal, Some(Modal::PaperlessUpload(_))) && w.app.dms.asks.is_empty());
}
