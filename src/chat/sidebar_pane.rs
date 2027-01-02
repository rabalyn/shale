//! Chat as a view of the sidebar (CHAT-109) and the room tree it shares with the start of a chat
//! tab: the accounts, each with its spaces, direct messages and other rooms, with unread counts.
//! A click on a room asks the window to show it in a chat view.

use super::archive::state::ArchiveState;
use super::archive::{consent, ui as aui};
use super::notify::{badge, Badge, NotifyMode};
use super::state::{AccountRt, ChatState};
use super::view::Ask;
use super::{ChatAccountEntry, ChatRef, Encryption, RoomKind, SyncState, TrustState};
use crate::app::muted;
use crate::fonts::BoldText;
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
    /// what is typed in the filter above the rooms (CHAT-160)
    pub filter: String,
    /// controls drawn in the last frame, by name (for the UI tests)
    pub rects: Vec<(String, Rect)>,
    /// what the right-click menu of a room asked for in the last frame (CHAT-461); the window does it
    pub asks: Vec<Ask>,
}

/// What the right-click menu of a room needs and where its asks go (CHAT-461).
pub struct ListCx<'a> {
    /// the accounts as the settings have them: the archive's rooms and their own settings
    pub entries: &'a [ChatAccountEntry],
    /// the account-wide setting for attachments (CHAT-420)
    pub account_attachments: bool,
    pub archive: &'a mut ArchiveState,
    pub asks: &'a mut Vec<Ask>,
}

impl ChatPane {
    pub fn show(&mut self, ui: &mut Ui, st: &mut ChatState, entries: &[ChatAccountEntry], account_attachments: bool) -> Option<Pick> {
        self.rects.clear();
        self.asks.clear();
        if entries.is_empty() {
            ui.label(muted("No chat account yet. Add one in Settings → Add-ons → Matrix."));
            // messages that wait for an account that is not in the settings (CHAT-575)
            super::waiting_ui::line(ui, st, &mut self.rects);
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
        // messages that waited more than a day and ask (CHAT-583)
        super::held_ui::line(ui, st, &mut self.rects);
        let ChatState { accounts, archive, .. } = st;
        let account = accounts.iter().find(|a| a.entry.id == current)?;
        status(ui, account);
        ui.separator();
        let mut rects = std::mem::take(&mut self.rects);
        filter_box(ui, egui::Id::unique("chat-pane-filter"), &mut self.filter, "chatpane:filter", &mut rects);
        // the scroll area has the height that is left, or a long list would just grow
        let (filter, height) = (self.filter.clone(), ui.available_height());
        let pick = egui::ScrollArea::vertical()
            .id_salt("chat-pane-rooms")
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| tree(ui, account, None, &filter, &mut rects, &mut ListCx { entries, account_attachments, archive, asks: &mut self.asks }))
            .inner;
        self.rects = rects;
        pick
    }
}

/// The account's name, where its connection is, and what the device still needs (CHAT-110).
pub fn status(ui: &mut Ui, a: &AccountRt) {
    let pal = theme::palette();
    // what the account has unread by the rooms' settings (CHAT-171)
    let unread = a.rooms.badge();
    let unread = if unread.is_empty() { String::new() } else { format!(" · {} unread", unread.text()) };
    ui.label(RichText::new(format!("{} · {}{unread}", a.info.display_name, a.sync().label())).color(if matches!(a.sync(), SyncState::Error(_)) { pal.link_missing } else { pal.muted }));
    if a.info.trust != TrustState::Verified && a.problem.is_none() {
        ui.add(egui::Label::new(RichText::new(a.info.trust.label()).color(pal.warn)).wrap());
    }
}

/// The field above a list of rooms (CHAT-160). Escape clears it (egui takes the focus away at the start of
/// the frame, so the field says it lost it).
pub fn filter_box(ui: &mut Ui, id: egui::Id, text: &mut String, key: &str, rects: &mut Vec<(String, Rect)>) {
    let r = ui.add(egui::TextEdit::singleline(text).id(id).hint_text("Filter rooms").desired_width(f32::INFINITY));
    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        text.clear();
    }
    rects.push((key.into(), r.rect));
}

/// What follows a room's name (CHAT-171): the unread count (a mention has its own look, the colour of a warning), and
/// for a muted room a crossed-out speaker instead of a count.
fn room_badge(ui: &mut Ui, mode: NotifyMode, b: Badge, rects: &mut Vec<(String, Rect)>, room: &str) {
    let pal = theme::palette();
    if !b.is_empty() {
        let text = RichText::new(b.text()).small();
        ui.label(if b.mentions > 0 { text.color(pal.warn).bold() } else { text.color(pal.muted) });
    }
    if mode == NotifyMode::Mute {
        let r = mute_icon(ui, 12.0, pal.muted).on_hover_text(mode.label());
        rects.push((format!("mute:{room}"), r.rect));
    }
}

/// A speaker with a slash, drawn with lines: no glyph of any font is needed for it.
fn mute_icon(ui: &mut Ui, size: f32, color: egui::Color32) -> egui::Response {
    let (resp, painter) = ui.allocate_painter(egui::vec2(size * 1.3, size), egui::Sense::hover());
    let r = resp.rect;
    let stroke = egui::Stroke::new(1.3, color);
    let (x, y) = (r.left() + 1.0, r.center().y);
    let h = size * 0.22;
    let body =
        vec![egui::pos2(x, y - h * 0.8), egui::pos2(x + size * 0.22, y - h * 0.8), egui::pos2(x + size * 0.55, y - h * 1.9), egui::pos2(x + size * 0.55, y + h * 1.9), egui::pos2(x + size * 0.22, y + h * 0.8), egui::pos2(x, y + h * 0.8)];
    painter.add(egui::Shape::closed_line(body, stroke));
    painter.line_segment([egui::pos2(r.left() + 1.0, r.bottom() - 1.0), egui::pos2(r.right() - 1.0, r.top() + 1.0)], stroke);
    resp
}

/// The rooms of an account in groups, only those whose name has `filter` in it. `selected` is the
/// room shown in the tab.
pub fn tree(ui: &mut Ui, a: &AccountRt, selected: Option<&str>, filter: &str, rects: &mut Vec<(String, Rect)>, cx: &mut ListCx) -> Option<Pick> {
    if !a.rooms.loaded {
        ui.label(muted(if a.problem.is_some() { "No connection." } else { "Loading the rooms…" }));
        return None;
    }
    let groups = a.rooms.tree(filter);
    if groups.is_empty() {
        ui.label(muted(if filter.trim().is_empty() { "No rooms yet." } else { "No room matches." }));
        return None;
    }
    let mut pick = None;
    for g in groups {
        let title = if g.badge.is_empty() { g.title.clone() } else { format!("{}  ({})", g.title, g.badge.text()) };
        let mut header = egui::CollapsingHeader::new(RichText::new(title).strong()).id_salt(("chat-group", &a.entry.id, &g.title)).default_open(true);
        if !filter.trim().is_empty() {
            // a group with a match is open, whatever it was left at
            header = header.open(Some(true));
        }
        header.show(ui, |ui| {
            if g.rooms.is_empty() {
                ui.label(muted("No rooms here."));
            }
            for id in &g.rooms {
                let Some(r) = a.rooms.get(id) else { continue };
                let label = RichText::new(format!("{}{}", if r.kind == RoomKind::Direct { "@ " } else { "# " }, r.name));
                let b = badge(r);
                let resp = ui.horizontal(|ui| {
                    let resp = ui.selectable_label(selected == Some(r.id.as_str()), if b.is_empty() { label } else { label.bold() });
                    room_badge(ui, r.notify, b, rects, &r.id);
                    if a.notify_saving.contains_key(&r.id) || a.favourite_saving.contains_key(&r.id) {
                        let saving = ui.label(muted("Saving…"));
                        rects.push((format!("saving:{}", r.id), saving.rect));
                    }
                    let when = super::item_ui::activity(r.last_activity);
                    if !when.is_empty() {
                        ui.label(RichText::new(when).color(theme::palette().faint));
                    }
                    resp
                });
                let resp = crate::clickable::pointer(if r.encryption == Encryption::Encrypted { resp.inner.on_hover_text("End-to-end encrypted") } else { resp.inner });
                rects.push((format!("room:{}", r.id), resp.rect));
                let favourite = aui::Favourite { on: r.favourite, saving: a.favourite_saving.contains_key(&r.id) };
                room_menu(&resp, &ChatRef { account: a.entry.id.clone(), room: r.id.clone() }, (r.notify, a.notify_saving.get(&r.id).copied()), favourite, rects, cx);
                if resp.clicked() || resp.middle_clicked() {
                    pick = Some(Pick { chat: ChatRef { account: a.entry.id.clone(), room: r.id.clone() }, new_tab: resp.middle_clicked() || ui.input(|i| i.modifiers.shift) });
                }
            }
        });
    }
    pick
}

/// The right-click menu of a room (CHAT-461), in the tab's list and in the sidebar: what it asks for goes to `cx.asks`.
fn room_menu(resp: &egui::Response, chat: &ChatRef, notify: (NotifyMode, Option<NotifyMode>), favourite: aui::Favourite, rects: &mut Vec<(String, Rect)>, cx: &mut ListCx) {
    crate::clickable::menu_key::context_menu(resp, false, |ui| {
        let entry = cx.entries.iter().find(|e| e.id == chat.account);
        let folder = cx.archive.room_dir(chat);
        let facts = aui::ListFacts {
            auto_on: entry.is_some_and(|e| consent::auto_since(e, &chat.room).is_some()),
            attachments: entry.and_then(|e| consent::attachments_override(e, &chat.room)),
            account_attachments: cx.account_attachments,
            folder: folder.is_some(),
            notify: notify.0,
            saving: notify.1,
            // (the list holds rooms and direct messages; a space is a heading and has no menu)
            favourite: Some(favourite),
        };
        let asked = aui::list_menu(ui, &facts, &chat.room, rects);
        if crate::text_select::more_entries(ui) {
            ui.close();
        }
        let Some(asked) = asked else { return };
        cx.asks.push(match asked {
            aui::ListMenu::ToggleAuto => Ask::Auto { chat: chat.clone(), on: !facts.auto_on },
            aui::ListMenu::Attachments(value) => Ask::Attachments { chat: chat.clone(), value },
            aui::ListMenu::Search => Ask::Search(chat.clone()),
            // the room's notification mode (CHAT-530)
            aui::ListMenu::Notify(mode) => Ask::Notify { chat: chat.clone(), mode },
            // the favourite mark (CHAT-543)
            aui::ListMenu::Favourite(on) => Ask::Favourite(chat.clone(), on),
            aui::ListMenu::OpenFolder => match folder {
                Some(dir) => Ask::OpenFolder(dir),
                None => return,
            },
            // Settings → Add-ons → Matrix, at the account: the settings have no anchor for one room
            aui::ListMenu::Settings => Ask::Accounts,
        });
    });
}
