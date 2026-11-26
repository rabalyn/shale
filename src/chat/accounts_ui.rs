//! The Matrix accounts in the settings (CHAT-104, CHAT-151): the list with Sign out and Forget locally (Remove for
//! the demo account), the sign-in (a user ID or server, the browser, its steps, Cancel, errors in words), and
//! "Sign in again" for an account whose session is over. A build without the Matrix client has the demo account only.

use super::signin_ui::{Change, Phase};
use super::state::ChatState;
use super::{fake, ChatAccountEntry};
use crate::theme;
use eframe::egui::{self, Rect, RichText, TextEdit, Ui};

/// What the settings say where a sign-in would be, in a build without the client.
pub const NO_SUPPORT: &str = "This build has no Matrix support, so only the demo account can be added. It shows the chat view with made-up rooms and talks to no server.";

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    AddDemo,
    /// take the account off the list (the demo account; a real one that the client does not have)
    Remove(String),
    SignIn,
    CancelSignIn,
    /// end the device on the server and remove the account (CHAT-226)
    SignOut(String),
    /// remove the account here only (CHAT-227)
    Forget(String),
    SignInAgain(String),
}

/// Draw the accounts and the sign-in. Returns what was clicked.
pub fn show(ui: &mut Ui, entries: &[ChatAccountEntry], st: &mut ChatState, rects: &mut Vec<(String, Rect)>) -> Vec<Action> {
    let mut actions = vec![];
    if entries.is_empty() {
        theme::hint(ui, "No Matrix account yet.");
    }
    for e in entries {
        account(ui, e, st, rects, &mut actions);
    }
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
        theme::hint(ui, st.backend_problem().unwrap_or(NO_SUPPORT).to_string());
    }
    actions
}

fn account(ui: &mut Ui, e: &ChatAccountEntry, st: &ChatState, rects: &mut Vec<(String, Rect)>, actions: &mut Vec<Action>) {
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
    if !known {
        theme::hint(ui, "The sign-in of this account is not on this computer (its data was removed). Sign in again below, or remove it.");
    }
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

/// Do what a click asked for. True when the list of accounts (the settings) changed. Commands go to the client
/// through `st`; the list changes when the client has answered (`apply_change`).
pub fn apply(entries: &mut Vec<ChatAccountEntry>, st: &mut ChatState, action: Action) -> bool {
    match action {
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
    }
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
        Change::Remove(id) => {
            let before = entries.len();
            entries.retain(|e| e.id != id);
            (entries.len() != before, None)
        }
        Change::Notice(n) => (false, Some(n)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::backend::AccountRow;

    fn real(n: &str) -> ChatAccountEntry {
        AccountRow { id: format!("id-{n}"), user_id: format!("@{n}:x.org"), device_id: "D".into(), homeserver: "https://x.org".into(), oauth: true }.entry()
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
        assert_eq!(apply_change(&mut list, Change::Remove("id-nobody".into())), (false, None));
        assert_eq!(apply_change(&mut list, Change::Remove("id-ada".into())), (true, None));
        assert!(list.is_empty());
    }
}
