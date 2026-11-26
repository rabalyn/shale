//! Chat as a view of the sidebar (CHAT-109) and the room tree it shares with the start of a chat
//! tab: the accounts, each with its spaces, direct messages and other rooms, with unread counts.
//! A click on a room asks the window to open it in a chat tab.

use super::state::{AccountRt, ChatState};
use super::{ChatAccountEntry, ChatRef, RoomKind, SyncState, TrustState};
use crate::app::muted;
use crate::theme;
use eframe::egui::{self, Rect, RichText, Ui};

/// What a click on a room asks for.
pub struct Pick {
    pub chat: ChatRef,
    /// Shift or middle click: a tab of its own
    pub new_tab: bool,
}

/// The state of the pane. It is not saved: a new window shows the first account.
#[derive(Default)]
pub struct ChatPane {
    /// the chosen account (an id); None: the first one
    pub account: Option<String>,
    /// controls drawn in the last frame, by name (for the UI tests)
    pub rects: Vec<(String, Rect)>,
}

impl ChatPane {
    pub fn show(&mut self, ui: &mut Ui, st: &ChatState, entries: &[ChatAccountEntry]) -> Option<Pick> {
        self.rects.clear();
        if entries.is_empty() {
            ui.label(muted("No chat account yet. Add one in Settings → Matrix."));
            return None;
        }
        let current = self.account.clone().filter(|id| entries.iter().any(|e| e.id == *id)).unwrap_or_else(|| entries[0].id.clone());
        if entries.len() > 1 {
            ui.horizontal_wrapped(|ui| {
                for e in entries {
                    let r = ui.selectable_label(e.id == current, &e.display_name);
                    self.rects.push((format!("chatpane:account:{}", e.id), r.rect));
                    if r.clicked() {
                        self.account = Some(e.id.clone());
                    }
                }
            });
        }
        let account = st.account(&current)?;
        status(ui, account);
        ui.separator();
        let mut rects = std::mem::take(&mut self.rects);
        let pick = egui::ScrollArea::vertical().id_salt("chat-pane-rooms").auto_shrink([false, false]).show(ui, |ui| tree(ui, account, None, &mut rects)).inner;
        self.rects = rects;
        pick
    }
}

/// The account's name, where its connection is, and what the device still needs (CHAT-110).
pub fn status(ui: &mut Ui, a: &AccountRt) {
    let pal = theme::palette();
    ui.label(RichText::new(format!("{} · {}", a.info.display_name, a.sync().label())).size(12.0).color(if matches!(a.sync(), SyncState::Error(_)) { pal.link_missing } else { pal.muted }));
    if a.info.trust != TrustState::Verified && a.problem.is_none() {
        ui.add(egui::Label::new(RichText::new(a.info.trust.label()).size(12.0).color(pal.warn)).wrap());
    }
}

/// The rooms of an account in groups. `selected` is the room shown in the tab.
pub fn tree(ui: &mut Ui, a: &AccountRt, selected: Option<&str>, rects: &mut Vec<(String, Rect)>) -> Option<Pick> {
    if !a.rooms.loaded {
        ui.label(muted(if a.problem.is_some() { "No connection." } else { "Loading the rooms…" }));
        return None;
    }
    let groups = a.rooms.tree();
    if groups.is_empty() {
        ui.label(muted("No rooms yet."));
        return None;
    }
    let mut pick = None;
    for g in groups {
        let title = if g.unread > 0 { format!("{}  ({})", g.title, g.unread) } else { g.title.clone() };
        egui::CollapsingHeader::new(RichText::new(title).strong()).id_salt(("chat-group", &a.entry.id, &g.title)).default_open(true).show(ui, |ui| {
            if g.rooms.is_empty() {
                ui.label(muted("No rooms here."));
            }
            for id in &g.rooms {
                let Some(r) = a.rooms.get(id) else { continue };
                let label = RichText::new(format!("{}{}", if r.kind == RoomKind::Direct { "@ " } else { "# " }, r.name));
                let resp = ui.horizontal(|ui| {
                    let resp = ui.selectable_label(selected == Some(r.id.as_str()), if r.unread > 0 { label.strong() } else { label });
                    if r.unread > 0 {
                        ui.label(RichText::new(r.unread.to_string()).size(11.5).color(if r.mentions > 0 { theme::palette().warn } else { theme::palette().muted }));
                    }
                    resp
                });
                let resp = crate::clickable::pointer(if r.encrypted { resp.inner.on_hover_text("End-to-end encrypted") } else { resp.inner });
                rects.push((format!("room:{}", r.id), resp.rect));
                if resp.clicked() || resp.middle_clicked() {
                    pick = Some(Pick { chat: ChatRef { account: a.entry.id.clone(), room: r.id.clone() }, new_tab: resp.middle_clicked() || ui.input(|i| i.modifiers.shift) });
                }
            }
        });
    }
    pick
}
