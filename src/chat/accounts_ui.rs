//! The Matrix accounts in the settings (CHAT-104): the list with Remove, and Add demo account.
//! Signing in to a real account is the seam #759 fills: this build says it has no Matrix support.
//! Below each account: whether saving its chats into the vault is allowed and which rooms it
//! archives by itself (CHAT-414), and at the end the folder they go into (CHAT-412).

use super::archive::{consent, ui as aui};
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
}

/// Draw the accounts. Returns what was clicked. `folder`: the archive folder, which is edited in place.
pub fn show(ui: &mut Ui, entries: &[ChatAccountEntry], st: &mut ChatState, folder: &mut String, rects: &mut Vec<(String, Rect)>) -> Vec<Action> {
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
    if !entries.is_empty() {
        theme::section_break(ui);
        archive_section(ui, entries, st, folder, rects, &mut actions);
    }
    actions
}

/// Saving chats into the vault: the warning, the consent of each account and its automatic rooms, the folder.
fn archive_section(ui: &mut Ui, entries: &[ChatAccountEntry], st: &mut ChatState, folder: &mut String, rects: &mut Vec<(String, Rect)>, actions: &mut Vec<Action>) {
    ui.label(RichText::new("Saving chats into the vault").strong());
    theme::hint(ui, "Messages, threads and files are saved as notes from a room's menu and the menu of a message; a room can also be archived automatically, one note per month.");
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
                });
            }
        }
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label("Folder for saved chats");
        let r = ui.add(eframe::egui::TextEdit::singleline(folder).desired_width(220.0));
        rects.push(("archive-folder".into(), r.rect));
    });
    if let Err(why) = crate::import::clean_folder(folder) {
        theme::hint(ui, format!("This is no folder of the vault ({why}): saving stops until it is.")).on_hover_text("Use a name such as Chat or Archive/Chat");
    }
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
        Action::Allow { id, typed } => entries.iter_mut().find(|e| e.id == id).is_some_and(|e| consent::give(e, &typed, crate::calendar::time::now())),
        Action::Withdraw(id) => entries.iter_mut().find(|e| e.id == id).is_some_and(|e| {
            let was = consent::given(e);
            consent::withdraw(e);
            was
        }),
        Action::StopAuto { id, room } => entries.iter_mut().find(|e| e.id == id).is_some_and(|e| consent::set_auto(e, &room, false, 0)),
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

    // spec: CHAT-400, CHAT-401
    #[test]
    fn the_sentence_gives_the_consent_withdrawing_it_clears_the_rooms_and_a_wrong_sentence_does_nothing() {
        let mut list = vec![fake::entry()];
        let id = list[0].id.clone();
        assert!(!apply(&mut list, Action::Allow { id: id.clone(), typed: "yes".into() }));
        assert!(!consent::given(&list[0]));
        assert!(!apply(&mut list, Action::Allow { id: "matrix:nobody".into(), typed: consent::phrase().into() }));
        assert!(apply(&mut list, Action::Allow { id: id.clone(), typed: consent::phrase().into() }));
        assert!(consent::set_auto(&mut list[0], "!dev", true, 1_800_000_000));
        assert!(apply(&mut list, Action::StopAuto { id: id.clone(), room: "!dev".into() }));
        assert!(!apply(&mut list, Action::StopAuto { id: id.clone(), room: "!dev".into() }));
        assert!(consent::set_auto(&mut list[0], "!dev", true, 1_800_000_000));
        assert!(apply(&mut list, Action::Withdraw(id.clone())));
        assert!(!consent::given(&list[0]) && list[0].auto_archive.is_empty());
        assert!(!apply(&mut list, Action::Withdraw(id)), "nothing to withdraw");
    }
}
