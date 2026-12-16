//! Text typed in an open dialog (DATA-033, VAULT-036, VAULT-037, #1509): leaving a vault is refused while a dialog holds text, the vault that has loaded waits for
//! the dialog, the end of the program and the last net of `drop_vault_state` put the text into the recovery folder, and what is typed in an account dialog is
//! never written. Nothing is timed (DEV-130). Under each test, `break:` names the line whose removal makes it fail. The end of the program is tested in
//! `program_end_tests.rs`, with the dialogs built here.

use super::dialog_text::{DialogText, Kept};
use super::group_update_tests::{swapped, W};
use super::vault_close::{Leave, Remove};
use super::vault_load::After;
use super::{Modal, ShaleApp};
use crate::calendar::dialog::{CalendarDialog, EventDialog};
use crate::calendar::store::{CalendarSource, SourceKind};
use crate::config::MailAccount;
use crate::dms::upload_ui::{default_title, Ask, Form, Request, Stage};
use crate::formula_builder::{FormulaBuilder, Place, Target};
use crate::gitsync::wizard::Wizard;
use crate::mail::dialog::MailDialog;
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

/// The dialogs that hold text, each with something typed: the name its words say, the dialog, and a word of its text.
pub(super) fn dialogs_with_text() -> Vec<(&'static str, Modal, &'static str)> {
    vec![
        ("Capture", capture_modal(CAPTURE_TEXT), CAPTURE_TEXT),
        ("Event", event_modal(EVENT_TITLE), EVENT_TITLE),
        ("Formula builder", formula_modal(FORMULA_TEX), FORMULA_TEX),
        ("Lift headings?", Modal::LiftPaste { text: format!("## {PASTED_TEXT}\n") }, PASTED_TEXT),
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

// spec: DATA-033, VAULT-037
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
