//! The Matrix accounts in the settings (CHAT-104, CHAT-151): the list with Sign out and Forget locally (Remove for
//! the demo account), the sign-in (a user ID or server, the browser, its steps, Cancel, errors in words), and
//! "Sign in again" for an account whose session is over. A build without the Matrix client has the demo account only.
//! Below each account: whether saving its chats into the vault is allowed and which rooms it
//! archives by itself (CHAT-414), and at the end the folder they go into (CHAT-412).

use super::archive::{consent, ui as aui};
use super::signin_ui::{Change, Phase};
use super::state::waiting::{Act, Removal};
use super::state::ChatState;
use super::{fake, ChatAccountEntry};
use crate::theme;
use eframe::egui::{self, Rect, RichText, TextEdit, Ui};

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    AddDemo,
    /// take the account off the list (the demo account; a real one that the client does not have)
    Remove(String),
    SignIn,
    /// the button of the note that the Matrix add-on is not installed or is switched off: open its page in Settings → Add-ons (EXT-186)
    OpenAddon(String),
    CancelSignIn,
    /// end the device on the server and remove the account (CHAT-226)
    SignOut(String),
    /// remove the account here only (CHAT-227)
    Forget(String),
    SignInAgain(String),
    /// "Purge now": the deletions that wait are taken out of the history now (CHAT-447)
    PurgeNow,
    /// show the question about the text below deleted messages (OWN-016)
    ShowQuestions,
    /// "Dismiss": the report of what a purge of the history left is removed (CHAT-571)
    DismissPurgeReport,
    /// "Search again and ask": the one-time search of the history for messages deleted earlier runs again (CHAT-576)
    SearchEarlier,
    /// the sentence was typed for this account
    Allow {
        id: String,
        typed: String,
    },
    /// the consent was withdrawn
    Withdraw(String),
    /// a room is not archived automatically any more
    StopAuto {
        id: String,
        room: String,
    },
    /// the files of the automatic archive that failed are tried again (CHAT-422)
    RetryFiles(String),
}

/// Draw the accounts and the sign-in. Returns what was clicked. `folder`: the archive folder, which is edited in place.
pub fn show(ui: &mut Ui, entries: &[ChatAccountEntry], st: &mut ChatState, archive: &mut ArchiveSettings, rects: &mut Vec<(String, Rect)>) -> Vec<Action> {
    let mut actions = vec![];
    if let Some(note) = st.addon_note.clone() {
        theme::hint(ui, &note.note);
        let button = crate::clickable::pointer(ui.button(&note.button));
        rects.push(("chat-addon-button".into(), button.rect));
        if button.clicked() {
            actions.push(Action::OpenAddon(note.addon));
        }
    }
    if entries.is_empty() {
        theme::hint(ui, "No Matrix account yet.");
    }
    for e in entries {
        account(ui, e, st, rects, &mut actions);
    }
    super::waiting_ui::line(ui, st, rects);
    theme::section_break(ui);
    if st.has_backend() {
        sign_in(ui, st, rects, &mut actions);
        ui.collapsing("Advanced", |ui| {
            let legacy = ui.checkbox(&mut st.signin.legacy, "Sign in with the older single sign-on");
            rects.push(("signin-legacy".into(), legacy.rect));
            theme::hint(ui, "For a server whose account service does not work. The browser opens the server's own login page.");
            demo_button(ui, entries, rects, &mut actions);
        });
    } else {
        demo_button(ui, entries, rects, &mut actions);
        // (the problem is always known here: asking for the client set it when there was none)
        if let Some(problem) = st.backend_problem() {
            theme::hint(ui, problem.to_string());
        }
    }
    if !entries.is_empty() {
        theme::section_break(ui);
        archive_section(ui, entries, st, archive, rects, &mut actions);
    }
    actions
}

fn account(ui: &mut Ui, e: &ChatAccountEntry, st: &mut ChatState, rects: &mut Vec<(String, Rect)>, actions: &mut Vec<Action>) {
    let known = e.demo || st.signin.known(&e.id);
    let busy = st.signin.busy(&e.id);
    let broken = st.signin.broken(&e.id).map(str::to_string);
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(&e.display_name).strong());
        let state = if !known {
            "not signed in on this computer".to_string()
        } else if broken.is_some() {
            "signed out".to_string()
        } else {
            st.account(&e.id).map(|a| a.sync().label()).unwrap_or_default()
        };
        theme::hint(ui, format!("{}{} · {}", e.user_id, if e.demo { " (demo)" } else { "" }, state));
        if e.demo || !known {
            let r = ui.button("Remove");
            rects.push((format!("remove:{}", e.id), r.rect));
            if r.clicked() {
                actions.push(Action::Remove(e.id.clone()));
            }
        } else {
            let enabled = !busy;
            let out = ui.add_enabled(enabled, egui::Button::new("Sign out")).on_hover_text("Ends this device on the server and removes the account from this computer");
            rects.push((format!("signout:{}", e.id), out.rect));
            if out.clicked() {
                actions.push(Action::SignOut(e.id.clone()));
            }
            let forget = ui.add_enabled(enabled, egui::Button::new("Forget locally")).on_hover_text("Removes the account from this computer only; the device stays on the server, where its account service can end it");
            rects.push((format!("forget:{}", e.id), forget.rect));
            if forget.clicked() {
                actions.push(Action::Forget(e.id.clone()));
            }
        }
    });
    if let Some(why) = broken {
        theme::problem(ui, why);
        let again = ui.add_enabled(!st.signin.running(), egui::Button::new("Sign in again"));
        rects.push((format!("signin-again:{}", e.id), again.rect));
        if again.clicked() {
            actions.push(Action::SignInAgain(e.id.clone()));
        }
    }
    if known && broken_none(st, &e.id) {
        super::trust_ui::settings(ui, st, e, rects);
    }
    if !known {
        theme::hint(ui, "The sign-in of this account is not on this computer (its data was removed). Sign in again below, or remove it.");
    }
}

/// The account has a session that works (nothing ended it).
fn broken_none(st: &ChatState, id: &str) -> bool {
    st.signin.broken(id).is_none()
}

fn sign_in(ui: &mut Ui, st: &mut ChatState, rects: &mut Vec<(String, Rect)>, actions: &mut Vec<Action>) {
    ui.label(RichText::new("Sign in to a Matrix account").strong());
    let running = st.signin.running();
    ui.horizontal(|ui| {
        let edit = ui.add_enabled(!running, TextEdit::singleline(&mut st.signin.target).hint_text("@you:example.org or example.org").desired_width(280.0));
        rects.push(("signin-target".into(), edit.rect));
        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let go = ui.add_enabled(!running && !st.signin.target.trim().is_empty(), egui::Button::new("Sign in"));
        rects.push(("signin".into(), go.rect));
        if go.clicked() || (enter && !st.signin.target.trim().is_empty() && !running) {
            actions.push(Action::SignIn);
        }
        if running {
            let cancel = ui.button("Cancel");
            rects.push(("signin-cancel".into(), cancel.rect));
            if cancel.clicked() {
                actions.push(Action::CancelSignIn);
            }
        }
    });
    match &st.signin.phase {
        Phase::Idle => {}
        Phase::Starting => {
            theme::hint(ui, "Starting…");
        }
        Phase::Step(step) => {
            ui.horizontal(|ui| {
                ui.spinner();
                theme::hint(ui, step.text());
            });
            if let super::backend::SignInStep::WaitingForBrowser { url } = step {
                theme::hint(ui, "If the browser did not open, open this address yourself:");
                if ui.link(url).clicked() {
                    // the address is the one the account service made for this sign-in
                    let _ = crate::opener::open_url(url);
                }
            }
        }
    }
    if let Some(e) = &st.signin.error {
        theme::problem(ui, e.clone());
    }
    theme::hint(ui, "A browser window opens for the password; Shale never sees it. Server names (example.org) and user IDs (@you:example.org) both work.");
}

fn demo_button(ui: &mut Ui, entries: &[ChatAccountEntry], rects: &mut Vec<(String, Rect)>, actions: &mut Vec<Action>) {
    let demo_here = entries.iter().any(|e| e.id == fake::entry().id);
    let add = ui.add_enabled(!demo_here, egui::Button::new("Add demo account"));
    rects.push(("add-demo".into(), add.rect));
    if add.clicked() {
        actions.push(Action::AddDemo);
    }
}

/// Saving chats into the vault: the warning, the consent of each account and its automatic rooms, the folder.
fn archive_section(ui: &mut Ui, entries: &[ChatAccountEntry], st: &mut ChatState, archive: &mut ArchiveSettings, rects: &mut Vec<(String, Rect)>, actions: &mut Vec<Action>) {
    ui.label(RichText::new("Saving chats into the vault").strong());
    theme::hint(ui, "Messages, threads and files are saved as notes from a room's menu and the menu of a message; a room can also be archived automatically, one note per day.");
    aui::banner(ui, rects);
    for e in entries {
        ui.add_space(4.0);
        ui.label(RichText::new(&e.user_id).strong());
        let typed = st.archive.typed.entry(e.id.clone()).or_default();
        match aui::consent_fields(ui, e, typed, rects) {
            Some(aui::Consent::Give) => actions.push(Action::Allow { id: e.id.clone(), typed: std::mem::take(typed) }),
            Some(aui::Consent::Withdraw) => actions.push(Action::Withdraw(e.id.clone())),
            None => {}
        }
        if e.archive_consent.is_some() {
            if e.auto_archive.is_empty() {
                theme::hint(ui, "No room is archived automatically. Choose “Archive this room automatically” in a room's ⋯ menu.");
            }
            for r in &e.auto_archive {
                let name = st.account(&e.id).and_then(|a| a.rooms.get(&r.room)).map(|r| r.name.clone()).unwrap_or_else(|| r.room.clone());
                ui.horizontal(|ui| {
                    ui.label(format!("Archived automatically: {name}"));
                    theme::hint(ui, format!("from {}", crate::import::local_stamp(r.since, true)));
                    let b = ui.small_button("Stop");
                    rects.push((format!("stop-auto:{}:{}", e.id, r.room), b.rect));
                    if b.clicked() {
                        actions.push(Action::StopAuto { id: e.id.clone(), room: r.room.clone() });
                    }
                    if let Some(t) = aui::files_hint(st.archive.files.counts(&e.id, Some(&r.room))) {
                        theme::hint(ui, t);
                    }
                });
            }
            // the files that could not be saved, and the way to try them again (CHAT-422)
            let failures: Vec<String> = st.archive.files.failures(&e.id).into_iter().map(|(_, name, why)| format!("{name}: {why}")).collect();
            if !failures.is_empty() {
                ui.horizontal(|ui| {
                    ui.label(format!("{} not saved", aui::files_text(failures.len())));
                    let b = ui.small_button("Retry");
                    rects.push((format!("retry-files:{}", e.id), b.rect));
                    if b.clicked() {
                        actions.push(Action::RetryFiles(e.id.clone()));
                    }
                });
                for f in failures.iter().take(5) {
                    theme::hint(ui, f.as_str());
                }
            }
        }
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label("Folder for saved chats");
        let r = ui.add(eframe::egui::TextEdit::singleline(&mut archive.folder).desired_width(220.0));
        rects.push(("archive-folder".into(), r.rect));
    });
    if let Err(why) = crate::import::clean_folder(&archive.folder) {
        theme::hint(ui, format!("This is no folder of the vault ({why}): saving stops until it is.")).on_hover_text("Use a name such as Chat or Archive/Chat");
    }
    let check = ui.checkbox(&mut archive.attachments, "Also save attachments of automatically archived rooms");
    rects.push(("archive-attachments".into(), check.rect));
    theme::hint(ui, "Pictures and files go into the media folder of the vault (Settings → Vault) in the background and are linked in their message. Only rooms that are archived automatically, and only with the consent above.");
    if archive.attachments {
        ui.horizontal(|ui| {
            ui.label("Largest file saved by itself");
            let r = ui.add(eframe::egui::DragValue::new(&mut archive.max_file_mb).range(1..=100_000).suffix(" MB"));
            rects.push(("archive-max-file".into(), r.rect));
            theme::hint(ui, "a larger file stays “not saved” and can be saved by hand from its message");
        });
    }
    purge_section(ui, st, archive, rects, actions);
}

/// A deleted message goes from everything Shale keeps (CHAT-443…CHAT-450): the wait before the history takes a chat
/// note, the purge of the synced history with its typed consent, what cannot be reached.
fn purge_section(ui: &mut Ui, st: &mut ChatState, archive: &mut ArchiveSettings, rects: &mut Vec<(String, Rect)>, actions: &mut Vec<Action>) {
    ui.add_space(6.0);
    ui.label(RichText::new("Deleted messages").strong());
    theme::hint(ui, "A message that is deleted in Matrix is deleted in its note, its saved file, the undo steps, the trash and the file history of this device, and in the git history that never left it.");
    ui.horizontal(|ui| {
        ui.label("Keep chat notes out of the history for");
        let r = ui.add(eframe::egui::DragValue::new(&mut archive.hold_hours).range(0..=720).suffix(" hours"));
        rects.push(("archive-hold-hours".into(), r.rect));
        theme::hint(ui, "0: off");
    });
    theme::hint(ui, "A note of a chat and its files are not committed by the file history and the git sync until they were unchanged for this long, so most deleted messages never reach a history.");
    if archive.purge_synced {
        let on = ui.checkbox(&mut archive.purge_synced, "Also purge deleted chat messages from the synced history (rewrites history and force-pushes)");
        rects.push(("archive-purge-synced".into(), on.rect));
        theme::hint(ui, "Shale shows what it will rewrite and asks before every run. Your other devices follow when they sync; their unsynced work is kept.");
    } else {
        ui.label("Also purge deleted chat messages from the synced history (rewrites history and force-pushes): off");
        theme::hint(ui, format!("To turn it on type: {}", crate::git::purge::PHRASE));
        ui.horizontal(|ui| {
            let r = ui.add(eframe::egui::TextEdit::singleline(&mut st.archive.purge_typed).desired_width(300.0));
            rects.push(("archive-purge-typed".into(), r.rect));
            let ok = st.archive.purge_typed.trim() == crate::git::purge::PHRASE;
            let b = ui.add_enabled(ok, eframe::egui::Button::new("Turn on"));
            rects.push(("archive-purge-on".into(), b.rect));
            if b.clicked() {
                archive.purge_synced = true;
                st.archive.purge_typed.clear();
            }
        });
    }
    if archive.purge_waiting > 0 {
        ui.horizontal(|ui| {
            ui.label(format!("{} deleted message(s) wait to be taken out of the history", archive.purge_waiting));
            let b = ui.small_button("Purge now");
            rects.push(("archive-purge-now".into(), b.rect));
            if b.clicked() {
                actions.push(Action::PurgeNow);
            }
        });
    }
    if let Some(s) = &archive.purge_status {
        theme::hint(ui, s.as_str());
    }
    if !archive.purge_report.is_empty() {
        ui.label("Not everything of a deleted message could be taken out of the history:");
        for line in &archive.purge_report {
            theme::hint(ui, line.as_str());
        }
        let b = ui.small_button("Dismiss report");
        rects.push(("archive-purge-report-dismiss".into(), b.rect));
        if b.clicked() {
            actions.push(Action::DismissPurgeReport);
        }
    }
    if let Some(line) = &archive.earlier {
        theme::hint(ui, line.as_str());
        if archive.earlier_again {
            let b = ui.small_button(crate::git::purge::earlier_words::SEARCH_AGAIN);
            rects.push(("archive-earlier-again".into(), b.rect));
            if b.clicked() {
                actions.push(Action::SearchEarlier);
            }
        }
    }
    if archive.questions > 0 {
        ui.horizontal(|ui| {
            ui.label(format!("{} deleted messages still have text of yours below them", archive.questions));
            let b = ui.small_button("Show");
            rects.push(("archive-questions-show".into(), b.rect));
            if b.clicked() {
                actions.push(Action::ShowQuestions);
            }
        });
    }
    theme::hint(ui, crate::git::purge::LIMITS);
}

/// What Settings → Matrix edits of the archive: the folder, and the files of the automatic archive (CHAT-420).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveSettings {
    pub folder: String,
    pub attachments: bool,
    pub max_file_mb: u32,
    /// hours a chat note waits before the history takes it in (CHAT-443)
    pub hold_hours: u32,
    /// deleted messages are also purged from the synced history (CHAT-448)
    pub purge_synced: bool,
    /// deletions that wait for the purge of the history, and what the last run said (CHAT-447)
    pub purge_waiting: usize,
    pub purge_status: Option<String>,
    /// the lines of the report of what a purge could not clean, until it is dismissed (CHAT-571)
    pub purge_report: Vec<String>,
    /// deleted messages that still have a block of the person's below them (OWN-016)
    pub questions: usize,
    /// where the one-time search of the history for messages deleted earlier stands, with the numbers (CHAT-576), and whether its button searches again
    pub earlier: Option<String>,
    pub earlier_again: bool,
}

/// What Settings → Matrix → Sending edits (CHAT-512): the keys of the settings file, as the dialog shows them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendingSettings {
    /// `ctrl_enter` or `enter` (CHAT-508)
    pub send_key: String,
    /// 0 to 30 seconds (CHAT-509)
    pub undo_seconds: u32,
    /// `off`, `private` or `public` (CHAT-517)
    pub read_receipts: String,
    /// CHAT-518
    pub typing_notices: bool,
    /// CHAT-516
    pub exclude_insecure_devices: bool,
    /// CHAT-507
    pub preview: bool,
}

/// The value of `chat_read_receipts` as a word the setting knows; anything else is `off`, the default.
pub fn receipts_value(value: &str) -> &'static str {
    RECEIPTS.iter().map(|r| r.0).find(|v| *v == value).unwrap_or("off")
}

/// The choices of `chat_read_receipts`: the value and its words.
const RECEIPTS: [(&str, &str); 3] = [("off", "Off: nobody sees that I read"), ("private", "Private: only my own devices know"), ("public", "Public: the room sees that I read")];

/// The words of each sending setting: the label and its one line (CHAT-512). The dialog and the user guide say the same.
pub const SENDING_WORDS: [(&str, &str, &str); 6] = [
    ("chat_send_key", "Send a message with", "Ctrl+Enter (Cmd+Enter on macOS) sends and Enter adds a line, or Enter sends and Shift+Enter adds a line. Enter never sends while an input method is composing."),
    ("chat_send_undo_seconds", "Undo window (seconds)", "A sent message waits this long on this computer so that Undo takes it back; 0 sends at once."),
    ("chat_read_receipts", "Read receipts", "Whether other people see that you read a room. Off by default; with it off your own unread counts still reset here, and other clients' counts stay as they were."),
    ("chat_typing_notices", "Tell the room while I type", "Off by default: nothing is sent while you type."),
    ("chat_exclude_insecure_devices", "Exclude insecure devices when sending", "Encrypted messages go only to devices that their owner has signed, and only messages from such devices are read. Off by default, as in Element X."),
    ("chat_preview", "Show a preview below the box", "The box shows the message as other clients will show it; you can switch it off in the box."),
];

/// Settings → Matrix → Sending (CHAT-512): the keys that decide how and to whom a message goes. They apply to every
/// account; the one about devices takes effect when the account has reconnected.
pub fn sending_section(ui: &mut Ui, s: &mut SendingSettings, rects: &mut Vec<(String, Rect)>) {
    ui.label(RichText::new("Sending").strong());
    theme::hint(ui, "These settings apply to every account. A message waits for the undo window on this computer first. Changing the device setting ends the connection of the accounts and builds it again; messages that wait are not lost.");
    let words = |key: &str| SENDING_WORDS.iter().find(|w| w.0 == key).copied().expect("every key has its words");
    let row = |ui: &mut Ui, key: &str, rects: &mut Vec<(String, Rect)>, widget: &mut dyn FnMut(&mut Ui) -> egui::Response| {
        let (_, label, line) = words(key);
        ui.horizontal(|ui| {
            ui.label(label);
            let r = widget(ui);
            rects.push((key.to_string(), r.rect));
        });
        theme::hint(ui, line);
    };
    row(ui, "chat_send_key", rects, &mut |ui| {
        let shown = if super::composer::SendKey::parse(&s.send_key) == super::composer::SendKey::Enter { "Enter" } else { "Ctrl+Enter" };
        egui::ComboBox::from_id_salt("chat-send-key")
            .selected_text(shown)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut s.send_key, "ctrl_enter".to_string(), "Ctrl+Enter");
                ui.selectable_value(&mut s.send_key, "enter".to_string(), "Enter");
            })
            .response
    });
    row(ui, "chat_send_undo_seconds", rects, &mut |ui| ui.add(egui::DragValue::new(&mut s.undo_seconds).range(0..=30).suffix(" s")));
    row(ui, "chat_read_receipts", rects, &mut |ui| {
        let shown = RECEIPTS.iter().find(|r| r.0 == receipts_value(&s.read_receipts)).map_or("", |r| r.1);
        egui::ComboBox::from_id_salt("chat-read-receipts")
            .selected_text(shown)
            .show_ui(ui, |ui| {
                for (value, words) in RECEIPTS {
                    ui.selectable_value(&mut s.read_receipts, value.to_string(), words);
                }
            })
            .response
    });
    row(ui, "chat_typing_notices", rects, &mut |ui| ui.checkbox(&mut s.typing_notices, ""));
    row(ui, "chat_exclude_insecure_devices", rects, &mut |ui| ui.checkbox(&mut s.exclude_insecure_devices, ""));
    row(ui, "chat_preview", rects, &mut |ui| ui.checkbox(&mut s.preview, ""));
}

/// Do what a click asked for. True when the list of accounts (the settings) changed. Commands go to the client
/// through `st`; the list changes when the client has answered (`apply_change`).
pub fn apply(entries: &mut Vec<ChatAccountEntry>, st: &mut ChatState, action: Action) -> bool {
    match action {
        // the window runs the jobs (CHAT-447) and opens the add-on's page: no account changes
        Action::PurgeNow | Action::ShowQuestions | Action::DismissPurgeReport | Action::SearchEarlier | Action::OpenAddon(_) => false,
        Action::AddDemo => {
            let demo = fake::entry();
            if entries.iter().any(|e| e.id == demo.id) {
                return false;
            }
            entries.push(demo);
            true
        }
        Action::Remove(id) => {
            let before = entries.len();
            entries.retain(|e| e.id != id);
            entries.len() != before
        }
        Action::SignIn => {
            if let Some(cmd) = st.signin.start() {
                st.account_cmd(cmd);
            }
            false
        }
        Action::CancelSignIn => {
            if let Some(cmd) = st.signin.cancel() {
                st.account_cmd(cmd);
            }
            false
        }
        Action::SignOut(id) => {
            let cmd = st.signin.end(&id, false);
            st.account_cmd(cmd);
            false
        }
        Action::Forget(id) => {
            let cmd = st.signin.end(&id, true);
            st.account_cmd(cmd);
            false
        }
        Action::SignInAgain(id) => {
            if let Some(user) = entries.iter().find(|e| e.id == id).map(|e| e.user_id.clone()) {
                for cmd in st.signin.start_again(&user, &id) {
                    st.account_cmd(cmd);
                }
            }
            false
        }
        Action::Allow { id, typed } => entries.iter_mut().find(|e| e.id == id).is_some_and(|e| consent::give(e, &typed, crate::time::now())),
        Action::Withdraw(id) => entries.iter_mut().find(|e| e.id == id).is_some_and(|e| {
            let was = consent::given(e);
            consent::withdraw(e);
            was
        }),
        Action::StopAuto { id, room } => entries.iter_mut().find(|e| e.id == id).is_some_and(|e| consent::set_auto(e, &room, false, 0)),
        Action::RetryFiles(id) => {
            st.archive.files.retry(Some(&id));
            false
        }
    }
}

/// What the client said, taken in: the list of accounts changes as `apply_change` says, and a sign-out or forget that the **person asked for** deletes what could not be sent
/// for that account (`ChatState::account_removed`, CHAT-565, CHAT-575). "Sign in again" and an end that nobody asked for delete nothing.
pub fn take_change(entries: &mut Vec<ChatAccountEntry>, st: &mut ChatState, change: Change) -> (bool, Option<String>) {
    let removed = match &change {
        Change::Remove { account, by_person: true } => Some(account.clone()),
        _ => None,
    };
    let out = apply_change(entries, change);
    if let Some(id) = removed {
        st.account_removed(&id, entries.is_empty());
    }
    out
}

/// The act of a click that ends an account, when it is one.
fn ending(action: &Action) -> Option<(String, Act)> {
    match action {
        Action::Remove(id) => Some((id.clone(), Act::Remove)),
        Action::SignOut(id) => Some((id.clone(), Act::SignOut)),
        Action::Forget(id) => Some((id.clone(), Act::Forget)),
        _ => None,
    }
}

/// What the dialog of the question confirmed: the click again, without asking.
pub fn action_of(removal: &Removal) -> Action {
    match removal.act {
        Act::Remove => Action::Remove(removal.account.clone()),
        Act::SignOut => Action::SignOut(removal.account.clone()),
        Act::Forget => Action::Forget(removal.account.clone()),
    }
}

/// Do what a click asked for, and **ask first** when it ends an account and something would be deleted with it (CHAT-575): `confirmed` is the answer of that question. The
/// one place that the settings and the dialog both use. True when the list of accounts changed. A sign-out or forget deletes when the client has done it
/// (`take_change`); Remove has no client, so it deletes at once. The held messages of the account go back to their boxes when the act is confirmed, so none goes out while
/// the sign-out runs, and a sign-out that fails leaves the texts in their boxes and in the file.
pub fn act(entries: &mut Vec<ChatAccountEntry>, st: &mut ChatState, action: Action, confirmed: bool) -> bool {
    let Some((id, what)) = ending(&action) else { return apply(entries, st, action) };
    if !confirmed && !st.begin_end(&id, what) {
        return false;
    }
    st.give_back_held(&id);
    let did = apply(entries, st, action);
    if what == Act::Remove {
        st.account_removed(&id, entries.is_empty());
    }
    did
}

/// Put what the client said into the list of accounts. Returns whether the list changed and the sentences for the
/// person; the first real account brings the Chat icon (the caller does that).
pub fn apply_change(entries: &mut Vec<ChatAccountEntry>, change: Change) -> (bool, Option<String>) {
    match change {
        Change::Add(e) => {
            if entries.iter().any(|x| x.id == e.id) {
                return (false, None);
            }
            entries.push(e);
            (true, None)
        }
        Change::Remove { account, .. } => {
            let before = entries.len();
            entries.retain(|e| e.id != account);
            (entries.len() != before, None)
        }
        Change::Notice(n) => (false, Some(n)),
        // Data usage's (CHAT-426), taken out before this is called
        Change::MediaCleared { .. } => (false, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::backend::AccountRow;

    fn real(n: &str) -> ChatAccountEntry {
        AccountRow { id: format!("id-{n}"), user_id: format!("@{n}:x.org"), device_id: "D".into(), homeserver: "https://x.org".into(), oauth: true }.entry()
    }

    // spec: EXT-186
    #[test]
    fn ext_186_the_button_of_the_add_on_note_changes_no_account() {
        let mut entries = vec![real("a")];
        let mut st = ChatState::new();
        assert!(!apply(&mut entries, &mut st, Action::OpenAddon("matrix".into())), "the window opens the page, no account changes");
        assert_eq!(entries.len(), 1);
    }

    // spec: CHAT-512
    #[test]
    fn chat_512_the_sending_settings_have_their_defaults_and_words() {
        let cfg = crate::config::Config::default();
        let mut s = SendingSettings {
            send_key: cfg.chat_send_key.clone(),
            undo_seconds: cfg.chat_send_undo_seconds,
            read_receipts: cfg.chat_read_receipts.clone(),
            typing_notices: cfg.chat_typing_notices,
            exclude_insecure_devices: cfg.chat_exclude_insecure_devices,
            preview: cfg.chat_preview,
        };
        // the defaults: what decides who learns what (receipts, typing, devices) is off; the key is Ctrl+Enter, the undo window 5 s
        assert_eq!((s.send_key.as_str(), s.undo_seconds, s.read_receipts.as_str(), s.typing_notices, s.exclude_insecure_devices, s.preview), ("ctrl_enter", 5, "off", false, false, true));
        assert_eq!((receipts_value("public"), receipts_value("private"), receipts_value("off"), receipts_value("all"), receipts_value("")), ("public", "private", "off", "off", "off"));
        // every key has one line of words, and the keys are the six of the settings file, each with its description there
        let keys: Vec<&str> = SENDING_WORDS.iter().map(|w| w.0).collect();
        assert_eq!(keys, ["chat_send_key", "chat_send_undo_seconds", "chat_read_receipts", "chat_typing_notices", "chat_exclude_insecure_devices", "chat_preview"]);
        let described = crate::config::text::described_keys();
        for (key, label, line) in SENDING_WORDS {
            assert!(described.contains(&key), "{key} is described in the settings file");
            assert!(!label.is_empty() && !line.is_empty() && !line.contains('\n'), "{key}: one line");
        }
        // drawn: each label and its line, and a control for each key
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut rects = vec![];
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(900.0, 900.0))), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| sending_section(ui, &mut s, &mut rects));
        });
        out.textures_delta.clear();
        let mut drawn = vec![];
        fn collect(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| collect(s, out)),
                _ => {}
            }
        }
        out.shapes.iter().for_each(|sh| collect(&sh.shape, &mut drawn));
        for (key, label, line) in SENDING_WORDS {
            assert!(drawn.iter().any(|t| t == label), "{label} is drawn: {drawn:?}");
            assert!(drawn.iter().any(|t| t == line), "{line} is drawn");
            assert!(rects.iter().any(|r| r.0 == key), "a control for {key}");
        }
        assert!(drawn.iter().any(|t| t == "Ctrl+Enter") && drawn.iter().any(|t| t.starts_with("Off")), "the choices shown are the current ones: {drawn:?}");
        assert!(drawn.iter().any(|t| t.contains("apply to every account")), "it says what the section is");
    }

    // spec: CHAT-104
    #[test]
    fn adding_the_demo_account_twice_adds_it_once_and_remove_forgets_an_account() {
        let mut list = vec![];
        let mut st = ChatState::new();
        assert!(apply(&mut list, &mut st, Action::AddDemo));
        assert!(!apply(&mut list, &mut st, Action::AddDemo), "once");
        assert_eq!(list.len(), 1);
        assert!(list[0].demo);
        assert!(!apply(&mut list, &mut st, Action::Remove("matrix:nobody".into())));
        let id = list[0].id.clone();
        assert!(apply(&mut list, &mut st, Action::Remove(id)));
        assert!(list.is_empty());
    }

    // spec: CHAT-151
    #[test]
    fn the_clients_answers_add_and_remove_accounts_and_the_list_keeps_each_once() {
        let mut list = vec![];
        assert_eq!(apply_change(&mut list, Change::Add(real("ada"))), (true, None));
        assert_eq!(apply_change(&mut list, Change::Add(real("ada"))), (false, None), "once");
        assert_eq!(apply_change(&mut list, Change::Notice("hi".into())), (false, Some("hi".into())));
        assert_eq!(apply_change(&mut list, Change::Remove { account: "id-nobody".into(), by_person: true }), (false, None));
        assert_eq!(apply_change(&mut list, Change::Remove { account: "id-ada".into(), by_person: false }), (true, None));
        assert!(list.is_empty());
    }

    // spec: CHAT-400, CHAT-401
    #[test]
    fn the_sentence_gives_the_consent_withdrawing_it_clears_the_rooms_and_a_wrong_sentence_does_nothing() {
        let mut list = vec![fake::entry()];
        let mut st = ChatState::new();
        let id = list[0].id.clone();
        assert!(!apply(&mut list, &mut st, Action::Allow { id: id.clone(), typed: "yes".into() }));
        assert!(!consent::given(&list[0]));
        assert!(!apply(&mut list, &mut st, Action::Allow { id: "matrix:nobody".into(), typed: consent::phrase().into() }));
        assert!(apply(&mut list, &mut st, Action::Allow { id: id.clone(), typed: consent::phrase().into() }));
        assert!(consent::set_auto(&mut list[0], "!dev", true, 1_800_000_000));
        assert!(apply(&mut list, &mut st, Action::StopAuto { id: id.clone(), room: "!dev".into() }));
        assert!(!apply(&mut list, &mut st, Action::StopAuto { id: id.clone(), room: "!dev".into() }));
        assert!(consent::set_auto(&mut list[0], "!dev", true, 1_800_000_000));
        assert!(apply(&mut list, &mut st, Action::Withdraw(id.clone())));
        assert!(!consent::given(&list[0]) && list[0].auto_archive.is_empty());
        assert!(!apply(&mut list, &mut st, Action::Withdraw(id)), "nothing to withdraw");
    }
}
