//! The Matrix accounts in the settings (CHAT-104): the list with Remove, and Add demo account.
//! Signing in to a real account is the seam #759 fills: this build says it has no Matrix support.

use super::state::ChatState;
use super::{fake, ChatAccountEntry};
use crate::theme;
use eframe::egui::{Rect, RichText, Ui};

/// What the settings say where a sign-in button will be.
pub const NO_SUPPORT: &str = "This build has no Matrix support, so only the demo account can be added. It shows the chat view with made-up rooms and talks to no server.";

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    AddDemo,
    Remove(String),
}

/// Draw the accounts. Returns what was clicked.
pub fn show(ui: &mut Ui, entries: &[ChatAccountEntry], st: &ChatState, rects: &mut Vec<(String, Rect)>) -> Vec<Action> {
    let mut actions = vec![];
    if entries.is_empty() {
        theme::hint(ui, "No Matrix account yet.");
    }
    for e in entries {
        ui.horizontal(|ui| {
            ui.label(RichText::new(&e.display_name).strong());
            let state = st.account(&e.id).map(|a| a.sync().label()).unwrap_or_default();
            theme::hint(ui, format!("{}{} · {}", e.user_id, if e.demo { " (demo)" } else { "" }, state));
            let r = ui.button("Remove");
            rects.push((format!("remove:{}", e.id), r.rect));
            if r.clicked() {
                actions.push(Action::Remove(e.id.clone()));
            }
        });
    }
    let demo_here = entries.iter().any(|e| e.id == fake::entry().id);
    let add = ui.add_enabled(!demo_here, eframe::egui::Button::new("Add demo account"));
    rects.push(("add-demo".into(), add.rect));
    if add.clicked() {
        actions.push(Action::AddDemo);
    }
    theme::hint(ui, NO_SUPPORT);
    actions
}

/// Do what a click asked for. True when the accounts changed (the settings are saved).
pub fn apply(entries: &mut Vec<ChatAccountEntry>, action: Action) -> bool {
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: CHAT-104
    #[test]
    fn adding_the_demo_account_twice_adds_it_once_and_remove_forgets_an_account() {
        let mut list = vec![];
        assert!(apply(&mut list, Action::AddDemo));
        assert!(!apply(&mut list, Action::AddDemo), "once");
        assert_eq!(list.len(), 1);
        assert!(list[0].demo);
        assert!(!apply(&mut list, Action::Remove("matrix:nobody".into())));
        let id = list[0].id.clone();
        assert!(apply(&mut list, Action::Remove(id)));
        assert!(list.is_empty());
    }
}
