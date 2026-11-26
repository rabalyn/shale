//! The chat tab: the room's header, its timeline (older items load when the top is reached), a
//! thread beside it, and, before a room is chosen, the room tree (CHAT-106, CHAT-108, CHAT-109).
//! Read-only: there is no composer. Nothing waits: a timeline that has not arrived shows a
//! spinner, and everything a click asks for is sent to the source after the frame.

use super::item_ui::{self, Cx, Out};
use super::media::MediaCache;
use super::sidebar_pane;
use super::state::{AccountRt, ChatState};
use super::timeline::TimelineState;
use super::*;
use crate::app::muted;
use crate::theme;
use eframe::egui::{self, RichText, Ui, Vec2};
use std::collections::HashMap;

/// How far from the visible part an item is drawn rather than kept as an empty space.
const FAR: f32 = 600.0;
/// The scroll offset below which the next page of older items is asked for.
const TOP: f32 = 40.0;

/// What the view remembers between frames.
#[derive(Default)]
pub struct ViewMem {
    /// the height each event had last time and the width it was drawn at, by event id
    heights: HashMap<String, (f32, f32)>,
    /// by timeline: how many prepends it had and how high its content was last frame
    scroll: HashMap<(String, TimelineId), (u32, f32)>,
    /// by timeline: the offset to set in the next frame, after older items were put in front
    adjust: HashMap<(String, TimelineId), f32>,
}

/// What the tab shows.
pub struct TabCtx {
    pub chat: Option<ChatRef>,
}

/// What the view asks the window for.
#[derive(Debug, PartialEq, Eq)]
pub enum Ask {
    /// the accounts (Settings → Matrix)
    Accounts,
    /// show this room, in this tab or in a new one
    Open { chat: ChatRef, new_tab: bool },
}

fn find<'a>(accounts: &'a [AccountRt], id: &str) -> Option<&'a AccountRt> {
    accounts.iter().find(|a| a.entry.id == id)
}

pub fn show(ui: &mut Ui, st: &mut ChatState, entries: &[ChatAccountEntry], tab: &TabCtx) -> Vec<Ask> {
    st.rects.clear();
    st.take_saves(ui.ctx());
    let mut asks = vec![];
    let known = |c: &ChatRef| entries.iter().any(|e| e.id == c.account);
    match tab.chat.as_ref().filter(|c| known(c)) {
        Some(chat) if find(&st.accounts, &chat.account).is_some_and(|a| !a.rooms.loaded || a.rooms.get(&chat.room).is_some()) => room_view(ui, st, chat),
        other => start(ui, st, entries, other.map(|c| c.account.as_str()), &mut asks),
    }
    asks
}

/// No room chosen (or the room is gone): the accounts' rooms to choose from.
fn start(ui: &mut Ui, st: &mut ChatState, entries: &[ChatAccountEntry], account: Option<&str>, asks: &mut Vec<Ask>) {
    ui.add_space(24.0);
    ui.vertical_centered(|ui| {
        ui.set_max_width(520.0);
        ui.heading("Chat");
        if entries.is_empty() {
            ui.add_space(8.0);
            ui.label(muted("No Matrix account yet."));
            let r = ui.button("Add account…");
            st.rects.push(("add-account".into(), r.rect));
            if r.clicked() {
                asks.push(Ask::Accounts);
            }
            return;
        }
        if account.is_some_and(|a| find(&st.accounts, a).is_some_and(|a| a.rooms.loaded)) {
            ui.label(muted("This room is not in the list any more. Choose another."));
        }
        let mut rects = vec![];
        for e in entries {
            let Some(a) = find(&st.accounts, &e.id) else { continue };
            ui.add_space(8.0);
            ui.label(RichText::new(&e.user_id).strong());
            sidebar_pane::status(ui, a);
            if let Some(p) = sidebar_pane::tree(ui, a, None, &mut rects) {
                asks.push(Ask::Open { chat: p.chat, new_tab: p.new_tab });
            }
        }
        st.rects.extend(rects);
    });
}

fn room_view(ui: &mut Ui, st: &mut ChatState, chat: &ChatRef) {
    st.open_room(&chat.account, &chat.room);
    let thread = st.open_threads.get(&(chat.account.clone(), chat.room.clone())).cloned();
    let mut out = Out::default();
    let mut close_thread = false;
    let mut want_pages: Vec<TimelineId> = vec![];
    if let Some(root) = &thread {
        let id = TimelineId::thread(&chat.room, root);
        egui::Panel::right("chat-thread").resizable(true).default_size(340.0).size_range(240.0..=640.0).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Thread").strong());
                let close = crate::clickable::pointer(ui.small_button("Close"));
                out.rects.push(("thread-close".into(), close.rect));
                if close.clicked() {
                    close_thread = true;
                }
            });
            ui.separator();
            if let Some(a) = find(&st.accounts, &chat.account) {
                if timeline(ui, a, &id, &st.media, &mut st.view, &mut out, true) {
                    want_pages.push(id.clone());
                }
            }
        });
    }
    let id = TimelineId::room(&chat.room);
    if let Some(a) = find(&st.accounts, &chat.account) {
        if let Some(r) = a.rooms.get(&chat.room) {
            ui.horizontal(|ui| {
                ui.label(RichText::new(&r.name).size(18.0).strong());
                if r.encrypted {
                    ui.label(RichText::new("Encrypted").size(12.0).color(theme::palette().faint)).on_hover_text("End-to-end encrypted");
                }
                if !r.topic.is_empty() {
                    ui.label(muted(&r.topic));
                }
            });
        }
        sidebar_pane::status(ui, a);
        ui.separator();
        if timeline(ui, a, &id, &st.media, &mut st.view, &mut out, false) {
            want_pages.push(id.clone());
        }
    }
    // what the drawing found out, done now that nothing is borrowed
    for k in std::mem::take(&mut out.fetch) {
        st.ask_media(&chat.account, &k);
    }
    for k in std::mem::take(&mut out.download) {
        st.fetch_media(&chat.account, &k);
    }
    for (att, path) in std::mem::take(&mut out.save) {
        st.start_save(ui.ctx(), &chat.account, &att, path);
    }
    if let Some(root) = out.thread.take() {
        st.open_thread(&chat.account, &chat.room, &root);
    }
    if close_thread {
        st.close_thread(&chat.account, &chat.room);
    }
    for id in want_pages {
        st.paginate(&chat.account, &id);
    }
    st.rects.extend(out.rects);
}

/// One timeline in a scroll area. True when its top is reached and older items should be asked for.
fn timeline(ui: &mut Ui, a: &AccountRt, id: &TimelineId, media: &MediaCache, mem: &mut ViewMem, out: &mut Out, in_thread: bool) -> bool {
    let Some(tl) = a.timelines.get(id).filter(|t| t.loaded) else {
        if let Some(why) = &a.problem {
            ui.label(muted(format!("No connection: {why}")));
            return false;
        }
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new());
            ui.label(muted("Loading messages…"));
        });
        return false;
    };
    let width = ui.available_width();
    let mut cx = Cx { account: &a.entry.id, media, in_thread, out };
    let key = (a.entry.id.clone(), id.clone());
    let mut area = egui::ScrollArea::vertical().id_salt(("chat-timeline", &key.0, &id.room, &id.thread)).stick_to_bottom(true).auto_shrink([false, false]);
    if let Some(offset) = mem.adjust.remove(&key) {
        area = area.vertical_scroll_offset(offset);
    }
    let res = area.show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        history_row(ui, tl, &mut cx);
        draw_items(ui, tl, mem, &mut cx, width);
    });
    // older items put in front must not move what was on screen: the offset grows by the new height
    let (height, offset) = (res.content_size.y, res.state.clamped_offset().y);
    if let Some((prepends, before)) = mem.scroll.get(&key).copied() {
        if prepends != tl.prepends && height > before {
            mem.adjust.insert(key.clone(), offset + height - before);
            ui.ctx().request_repaint();
        }
    }
    mem.scroll.insert(key, (tl.prepends, height));
    offset < TOP && tl.pagination == Pagination::Idle
}

fn history_row(ui: &mut Ui, tl: &TimelineState, cx: &mut Cx) {
    match tl.pagination {
        Pagination::Done => {
            ui.label(RichText::new("This is the start of the conversation.").size(12.0).color(theme::palette().faint));
        }
        Pagination::Loading => {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0));
                ui.label(muted("Loading earlier messages…"));
            });
        }
        Pagination::Idle => {
            let r = ui.small_button("Load earlier messages");
            cx.out.rects.push(("load-earlier".into(), r.rect));
        }
    }
}

/// The items; one that was drawn before and is far off screen is only a space of its old height.
fn draw_items(ui: &mut Ui, tl: &TimelineState, mem: &mut ViewMem, cx: &mut Cx, width: f32) {
    let clip = ui.clip_rect();
    for item in &tl.items {
        let TimelineItem::Event(e) = item else {
            item_ui::show(ui, item, cx);
            continue;
        };
        let top = ui.cursor().min.y;
        if let Some((w, h)) = mem.heights.get(&e.event_id).copied().filter(|(w, _)| (w - width).abs() < 0.5) {
            if top + h < clip.min.y - FAR || top > clip.max.y + FAR {
                ui.allocate_space(Vec2::new(w, h));
                continue;
            }
        }
        let r = ui.scope(|ui| item_ui::show(ui, item, cx)).response;
        mem.heights.insert(e.event_id.clone(), (width, r.rect.height()));
    }
}
