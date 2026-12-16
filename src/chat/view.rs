//! The chat view: the room list with its filter on the left, and on the right the chosen room's
//! header, its timeline (older items load when the top is reached) and a thread beside it
//! (CHAT-106, CHAT-108, CHAT-109, CHAT-160, CHAT-162).
//! Nothing waits: a timeline that has not arrived shows a
//! spinner, and everything a click asks for is sent to the source after the frame.

use super::archive::search;
use super::archive::state::{Request, Select, Then, What};
use super::archive::ui as aui;
use super::item_ui::{self, Cx, Out};
use super::jump;
use super::media::MediaCache;
use super::notify::NotifyMode;
use super::sidebar_pane;
use super::state::{AccountRt, ChatState};
use super::timeline::TimelineState;
use super::*;
use crate::app::muted;
use crate::theme;
use eframe::egui::{self, RichText, Ui, Vec2};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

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
    /// the timelines that are scrolled to their last message (CHAT-517)
    at_end: HashSet<(String, TimelineId)>,
    /// what is typed in the filter above the rooms (CHAT-160)
    pub(crate) filter: String,
    /// by timeline: the event to scroll to the next time it is drawn (CHAT-419)
    pub(crate) scroll_to: HashMap<(String, TimelineId), String>,
    /// the message that is highlighted, and when it was first drawn (CHAT-419)
    pub(crate) highlight: Option<Highlight>,
}

/// The message a search hit led to, drawn on a background that fades.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Highlight {
    pub(crate) key: (String, TimelineId),
    pub(crate) event: String,
    pub(crate) since: Option<f64>,
}

impl ViewMem {
    /// Scroll to this event and highlight it (CHAT-419).
    pub(crate) fn show_event(&mut self, account: &str, id: &TimelineId, event: &str) {
        let key = (account.to_string(), id.clone());
        self.scroll_to.insert(key.clone(), event.into());
        self.highlight = Some(Highlight { key, event: event.into(), since: None });
    }
}

/// What the tab shows.
pub struct TabCtx<'a> {
    pub chat: Option<ChatRef>,
    /// the open vault, which the `[[` list of the input box reads (CHAT-540)
    pub vault: Option<&'a crate::vault::Vault>,
    /// the account-wide setting for saving attachments (CHAT-420), shown in the rooms' menus (CHAT-461)
    pub account_attachments: bool,
    /// the links of the add-ons for this view (EXT-239, `view.chat`), drawn where the view has no room to show (a page that sets up an account)
    pub links: crate::link_row::Links,
}

/// What the view asks the window for.
#[derive(Debug, PartialEq, Eq)]
pub enum Ask {
    /// the accounts (Settings → Matrix)
    Accounts,
    /// show this room, in this tab or in a new one
    Open { chat: ChatRef, new_tab: bool },
    /// save messages into the vault (CHAT-403)
    Archive(Request),
    /// switch the automatic archive of a room on or off (CHAT-409)
    Auto { chat: ChatRef, on: bool },
    /// set the room's own say on saving attachments: on, off, None as the account (CHAT-461)
    Attachments { chat: ChatRef, value: Option<bool> },
    /// show the room and open the search of its history (CHAT-435, CHAT-461)
    Search(ChatRef),
    /// show this folder of the vault (the room's archive folder, CHAT-461) in the system's file manager
    OpenFolder(PathBuf),
    /// the consent was typed in the prompt (CHAT-400): what goes on after it
    Consent { account: String, typed: String, then: Option<Then> },
    /// change a room's notification mode (CHAT-530)
    Notify { chat: ChatRef, mode: NotifyMode },
    /// mark a room as a favourite (true), or take the mark off (CHAT-543)
    Favourite(ChatRef, bool),
    /// open a note that was written
    OpenNote(PathBuf),
    /// open a note at the header of a message of it that the search of a room found (CHAT-435)
    GotoNote { path: PathBuf, line: usize },
    /// a link of an add-on in the empty view (EXT-239): the window opens the add-on's page
    AddonLink(crate::link_row::Click),
}

fn find<'a>(accounts: &'a [AccountRt], id: &str) -> Option<&'a AccountRt> {
    accounts.iter().find(|a| a.entry.id == id)
}

pub fn show(ui: &mut Ui, st: &mut ChatState, entries: &[ChatAccountEntry], tab: &TabCtx<'_>) -> Vec<Ask> {
    st.rects.clear();
    st.composer.focused = false;
    st.archive.search_for = None;
    if let Some(text) = st.archive.copy.take() {
        ui.ctx().copy_text(text);
    }
    st.take_saves(ui.ctx(), tab.vault.map(|v| v.root.as_path()));
    let mut asks = vec![];
    let known = |c: &ChatRef| entries.iter().any(|e| e.id == c.account);
    let chat = tab.chat.as_ref().filter(|c| known(c));
    let shown = chat.filter(|c| find(&st.accounts, &c.account).is_some_and(|a| !a.rooms.loaded || a.rooms.get(&c.room).is_some()));
    if entries.is_empty() {
        no_account(ui, st, &tab.links, &mut asks);
    } else {
        // the room list on the left, the chosen room on the right (CHAT-162)
        let width = ui.available_width();
        rooms_panel(ui, st, entries, shown, width, tab.account_attachments, &mut asks);
        // the thread is a panel of the view, next to the list: the room is what is left of both
        let side = shown.map(|c| thread_panel(ui, st, c, tab.vault, width));
        let mut rect = ui.available_rect_before_wrap();
        // (a panel on the right only moves the cursor's edge, the room must not reach under it)
        rect.max.x = ui.cursor().max.x.min(rect.max.x);
        rect.min.x = (rect.min.x + 8.0).min(rect.max.x);
        ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
            ui.set_clip_rect(rect.intersect(ui.clip_rect()));
            match (shown, side) {
                (Some(chat), Some(side)) => room_view(ui, st, entries, chat, tab.vault, &mut asks, side),
                _ => none_chosen(ui, st, chat, &tab.links, &mut asks),
            }
        });
    }
    if let Some((account, typed, then, aui::PromptAsk::Allow)) = aui::prompt(ui.ctx(), st, entries) {
        asks.push(Ask::Consent { account, typed, then });
    }
    asks
}

/// Without an account: it says so and offers to add one.
fn no_account(ui: &mut Ui, st: &mut ChatState, links: &crate::link_row::Links, asks: &mut Vec<Ask>) {
    ui.add_space(24.0);
    ui.vertical_centered(|ui| {
        ui.heading("Chat");
        ui.add_space(8.0);
        ui.label(muted("No Matrix account yet."));
        let r = ui.button("Add account…");
        st.rects.push(("add-account".into(), r.rect));
        if r.clicked() {
            asks.push(Ask::Accounts);
        }
        asks.extend(crate::link_row::show(ui, links).map(Ask::AddonLink));
    });
}

/// No room chosen, or the room is gone: the right side says so.
fn none_chosen(ui: &mut Ui, st: &ChatState, gone: Option<&ChatRef>, links: &crate::link_row::Links, asks: &mut Vec<Ask>) {
    ui.add_space(24.0);
    ui.vertical_centered(|ui| {
        ui.heading("Chat");
        if gone.is_some_and(|c| find(&st.accounts, &c.account).is_some_and(|a| a.rooms.loaded)) {
            ui.label(muted("This room is not in the list any more. Choose another."));
        } else {
            ui.label(muted("Choose a room."));
        }
        asks.extend(crate::link_row::show(ui, links).map(Ask::AddonLink));
    });
}

/// The rooms of every account, with the filter above (CHAT-160); a click shows the room in this view.
/// `/` focuses the filter while nothing else has the keyboard.
fn rooms_panel(ui: &mut Ui, st: &mut ChatState, entries: &[ChatAccountEntry], shown: Option<&ChatRef>, width: f32, account_attachments: bool, asks: &mut Vec<Ask>) {
    // a quarter of the view, never more than 30 %: the room keeps its width
    egui::Panel::left("chat-rooms").resizable(true).default_size((width * 0.25).clamp(150.0, 280.0)).size_range(150.0..=(width * 0.3).max(150.0)).show(ui, |ui| {
        let id = egui::Id::unique("chat-room-filter");
        if ui.memory(|m| m.focused().is_none()) && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Slash)) {
            // the key's own text must not land in the field
            ui.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(t) if t == "/")));
            ui.memory_mut(|m| m.request_focus(id));
        }
        let mut rects = vec![];
        sidebar_pane::filter_box(ui, id, &mut st.view.filter, "rooms-filter", &mut rects);
        let filter = st.view.filter.clone();
        egui::ScrollArea::vertical().id_salt("chat-view-rooms").auto_shrink([false, false]).show(ui, |ui| {
            let mut menu_asks = vec![];
            for e in entries {
                let Some(a) = find(&st.accounts, &e.id) else { continue };
                ui.add_space(8.0);
                ui.label(RichText::new(&e.user_id).strong());
                sidebar_pane::status(ui, a);
                let selected = shown.filter(|c| c.account == e.id).map(|c| c.room.as_str());
                if let Some(p) = sidebar_pane::tree(ui, a, selected, &filter, &mut rects, &mut sidebar_pane::ListCx { entries, account_attachments, archive: &mut st.archive, asks: &mut menu_asks }) {
                    asks.push(Ask::Open { chat: p.chat, new_tab: p.new_tab });
                }
            }
            asks.extend(menu_asks);
        });
        st.rects.extend(rects);
    });
}

/// What the thread's panel found out while it was drawn; the room's drawing adds to it.
#[derive(Default)]
struct Side {
    out: Out,
    close_thread: bool,
    want_pages: Vec<TimelineId>,
}

/// The thread beside the room: a panel of the whole view (drawn before the room's own space, which
/// is what is left of it), when the room has a thread open.
fn thread_panel(ui: &mut Ui, st: &mut ChatState, chat: &ChatRef, vault: Option<&crate::vault::Vault>, width: f32) -> Side {
    st.open_room(&chat.account, &chat.room);
    let mut side = Side::default();
    let Some(root) = st.open_threads.get(&(chat.account.clone(), chat.room.clone())).cloned() else { return side };
    let no_ids = HashSet::new();
    let id = TimelineId::thread(&chat.room, &root);
    // about a third of the view at first, never more than half of it
    egui::Panel::right("chat-thread").resizable(true).default_size((width * 0.33).clamp(220.0, 420.0)).size_range(200.0..=(width * 0.5).max(200.0)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Thread").strong());
            let close = crate::clickable::pointer(ui.small_button("Close"));
            side.out.rects.push(("thread-close".into(), close.rect));
            if close.clicked() {
                side.close_thread = true;
            }
        });
        ui.separator();
        // the thread's box (CHAT-536): a panel at the bottom of the thread's, the timeline takes what is left
        let b = super::composer::BoxRef::thread(chat, &root);
        let mut box_rects = vec![];
        let ask = super::composer::ui::show(ui, st, &b, vault, &mut box_rects);
        // (the controls of this box are named apart from the room's box: `in-thread-composer-send`)
        side.out.rects.extend(box_rects.into_iter().map(|(name, rect)| (format!("in-thread-{name}"), rect)));
        if ask {
            st.send_message(&b);
        }
        let mut above = ui.available_rect_before_wrap();
        above.max.y = ui.cursor().max.y.min(above.max.y);
        if let Some(a) = find(&st.accounts, &chat.account) {
            let reached = ui
                .scope_builder(egui::UiBuilder::new().max_rect(above), |ui| {
                    timeline(ui, a, &id, &st.media, &mut st.view, &mut side.out, Sel { ids: &no_ids, start: None, in_thread: true, links: &st.archive.links, deleting: &st.composer.deleting, picker: &mut st.composer.picker })
                })
                .inner;
            if reached {
                side.want_pages.push(id.clone());
            }
        }
    });
    side
}

fn room_view(ui: &mut Ui, st: &mut ChatState, entries: &[ChatAccountEntry], chat: &ChatRef, vault: Option<&crate::vault::Vault>, asks: &mut Vec<Ask>, side: Side) {
    let (selected, start) = (super::archive::state::selected_ids(st, chat), st.archive.selection.get(chat).filter(|s| s.to.is_none()).map(|s| s.from.clone()));
    let auto_on = entries.iter().find(|e| e.id == chat.account).is_some_and(|e| super::archive::consent::auto_since(e, &chat.room).is_some());
    let thread = st.open_threads.get(&(chat.account.clone(), chat.room.clone())).cloned();
    let Side { mut out, close_thread, mut want_pages } = side;
    let id = TimelineId::room(&chat.room);
    let mut notify = None;
    if let Some(a) = find(&st.accounts, &chat.account) {
        if let Some(r) = a.rooms.get(&chat.room) {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&r.name).size(18.0).strong());
                if r.encryption == super::Encryption::Encrypted {
                    ui.label(RichText::new("Encrypted").size(12.0).color(theme::palette().faint)).on_hover_text("End-to-end encrypted");
                }
                if !r.topic.is_empty() {
                    ui.label(muted(&r.topic));
                }
                let saving = a.notify_saving.get(&chat.room).copied();
                let favourite = (r.kind != RoomKind::Space).then(|| aui::Favourite { on: r.favourite, saving: a.favourite_saving.contains_key(&chat.room) });
                let menu = aui::room_menu(ui, auto_on, (r.notify, saving), favourite, &mut out.rects);
                if saving.is_some() {
                    let saving = ui.label(muted("Saving…"));
                    out.rects.push(("notify-saving".into(), saving.rect));
                }
                match menu {
                    Some(aui::Menu::Notify(mode)) => notify = Some(mode),
                    Some(aui::Menu::Favourite(on)) => asks.push(Ask::Favourite(chat.clone(), on)),
                    Some(aui::Menu::ToggleAuto) => asks.push(Ask::Auto { chat: chat.clone(), on: !auto_on }),
                    Some(aui::Menu::ToggleSearch) => {
                        st.archive.search_open = !st.archive.search_open;
                        st.archive.search_focus = st.archive.search_open;
                    }
                    None => {}
                }
                if auto_on {
                    if let Some(t) = aui::files_hint(st.archive.files.counts(&chat.account, Some(&chat.room))) {
                        ui.label(muted(&t));
                    }
                }
            });
        }
        sidebar_pane::status(ui, a);
        ui.separator();
    }
    if let Some(mode) = notify {
        st.set_notify_mode(&chat.account, &chat.room, mode);
    }
    super::trust_ui::banner(ui, st, &chat.account);
    // the archive's line, the bar of a selection and the search (CHAT-414)
    if let Some(saved) = st.archive.saved.clone() {
        match aui::saved_strip(ui, &saved, &mut out.rects) {
            Some(aui::Strip::Open(p)) => asks.push(Ask::OpenNote(p)),
            Some(aui::Strip::Dismiss) => st.archive.saved = None,
            None => {}
        }
    }
    // the saves of this room that wait: what they wait for, with Cancel (CHAT-580)
    let waiting: Vec<(usize, String)> = st.archive.pending.iter().enumerate().filter(|(_, p)| p.req.chat == *chat).map(|(i, p)| (i, p.line())).collect();
    for (i, line) in waiting {
        if aui::waiting_strip(ui, &line, &mut out.rects) {
            st.archive.cancel(i);
            break;
        }
    }
    if let Some(sel) = st.archive.selection.get(chat).cloned() {
        match aui::selection_bar(ui, selected.len(), &mut out.rects) {
            Some(aui::Bar::Save) => {
                if let Some(to) = sel.to {
                    asks.push(Ask::Archive(Request { chat: chat.clone(), in_thread: None, what: What::Range { from: sel.from, to } }));
                }
            }
            Some(aui::Bar::Clear) => {
                st.archive.selection.remove(chat);
            }
            None => {}
        }
    }
    if ui.input_mut(|i| i.consume_shortcut(&aui::SEARCH_KEY)) {
        st.archive.search_open = true;
        st.archive.search_focus = true;
    }
    if st.archive.search_open {
        match aui::search_panel(ui, st, chat, &mut out.rects) {
            Some(search::RoomHit::Loaded(hit)) => {
                st.jump_to(&hit.chat, &hit.event_id, hit.thread.as_deref());
                asks.push(Ask::Open { chat: hit.chat, new_tab: false });
            }
            Some(search::RoomHit::Note(hit)) => asks.push(Ask::GotoNote { path: hit.path, line: hit.line }),
            None => {}
        }
    }
    // the input box is a panel under the timeline (CHAT-502): drawn first, the timeline takes what is left
    if super::composer::ui::show(ui, st, &super::composer::BoxRef::from(chat), vault, &mut out.rects) {
        st.send_box(chat);
    }
    // (a panel at the bottom only moves the cursor's edge: the timeline gets what is above it, and must not reach under the box)
    let mut above = ui.available_rect_before_wrap();
    above.max.y = ui.cursor().max.y.min(above.max.y);
    if let Some(a) = find(&st.accounts, &chat.account) {
        let top_reached = ui
            .scope_builder(egui::UiBuilder::new().max_rect(above), |ui| {
                timeline(ui, a, &id, &st.media, &mut st.view, &mut out, Sel { ids: &selected, start: start.as_deref(), in_thread: false, links: &st.archive.links, deleting: &st.composer.deleting, picker: &mut st.composer.picker })
            })
            .inner;
        if top_reached {
            want_pages.push(id.clone());
        }
    }
    // the read receipt of the room that is in front (CHAT-517): the window decides when, `chat_send.rs` sends
    st.receipt_drawn = true;
    let at_end = st.view.at_end.contains(&(chat.account.clone(), id.clone()));
    st.receipt_tick(Some(chat), at_end);
    // what the drawing found out, done now that nothing is borrowed
    for item in std::mem::take(&mut out.cancel) {
        st.cancel_message(&chat.account, &chat.room, &item);
    }
    for item in std::mem::take(&mut out.retry) {
        st.retry_message(&chat.account, &chat.room, &item);
    }
    // Retry and Discard of an edit or a deletion that the send queue gave up on (#863)
    for (tid, item, kind, discard) in std::mem::take(&mut out.change) {
        if discard {
            st.discard_change(&chat.account, &tid, &item, kind);
        } else {
            st.retry_change(&chat.account, &tid, &item, kind);
        }
    }
    // Edit and Delete of the menu of a message (CHAT-533, CHAT-534)
    if let Some((tid, of)) = out.edit.take() {
        st.begin_edit(&composer::BoxRef { chat: chat.clone(), thread: tid.thread }, of);
    }
    if let Some(event) = out.delete.take() {
        st.ask_delete(chat, &event);
    }
    // Reply and Reply in thread of the menu, the chips and the quick row (CHAT-535 to CHAT-537)
    if let Some((tid, of)) = out.asked.reply.take() {
        st.begin_reply(&composer::BoxRef { chat: chat.clone(), thread: tid.thread }, of);
    }
    if let Some(root) = out.asked.thread.take() {
        st.reply_in_thread(chat, &root);
    }
    for (tid, event, key) in std::mem::take(&mut out.react) {
        st.react(&tid, &chat.account, &event, &key);
    }
    if let Some((user, action)) = out.identity.take() {
        st.identity_ask = Some((chat.account.clone(), user, action));
    }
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
    if let Some(help) = out.help.take() {
        st.open_trust_dialog(
            &chat.account,
            match help {
                UtdHelp::RecoveryKey => trust::Dialog::Recovery,
                UtdHelp::Verify => trust::Dialog::Choose,
            },
        );
    }
    if close_thread {
        st.close_thread(&chat.account, &chat.room);
    }
    for id in want_pages {
        st.paginate(&chat.account, &id);
    }
    for act in std::mem::take(&mut out.archive) {
        let request = |what: What, in_thread: bool| Request { chat: chat.clone(), in_thread: thread.clone().filter(|_| in_thread), what };
        match act {
            aui::Act::From(id) => {
                st.archive.selection.insert(chat.clone(), Select { from: id, to: None });
            }
            aui::Act::To(id) => {
                if let Some(s) = st.archive.selection.get_mut(chat) {
                    s.to = Some(id);
                }
            }
            aui::Act::Extend(id) => match st.archive.selection.get_mut(chat) {
                Some(s) => s.to = Some(id),
                None => {
                    st.archive.selection.insert(chat.clone(), Select { from: id, to: None });
                }
            },
            aui::Act::SaveSelection => {
                if let Some(Select { from, to: Some(to) }) = st.archive.selection.get(chat).cloned() {
                    asks.push(Ask::Archive(request(What::Range { from, to }, false)));
                }
            }
            aui::Act::Save { event, in_thread } => asks.push(Ask::Archive(request(What::Range { from: event.clone(), to: event }, in_thread))),
            aui::Act::Attachment { event, in_thread } => asks.push(Ask::Archive(request(What::Attachment { event }, in_thread))),
            aui::Act::Thread { root } => asks.push(Ask::Archive(request(What::Thread { root }, false))),
            aui::Act::MenuOpen(id) => st.archive.want_link = Some((chat.clone(), id)),
            aui::Act::SaveAndLink { event, in_thread } => {
                st.archive.link_after_save = Some(event.clone());
                asks.push(Ask::Archive(request(What::Range { from: event.clone(), to: event }, in_thread)));
            }
        }
    }
    st.rects.extend(out.rects);
}

/// One timeline in a scroll area. True when its top is reached and older items should be asked for.
/// What a timeline is drawn with: the selection, and whether it is a thread's panel.
struct Sel<'a> {
    ids: &'a HashSet<String>,
    start: Option<&'a str>,
    in_thread: bool,
    links: &'a std::collections::HashMap<String, String>,
    /// the messages whose deletion was asked for (CHAT-534)
    deleting: &'a std::collections::HashMap<String, f64>,
    /// the emoji picker of the hover bar and of React… (CHAT-537)
    picker: &'a mut composer::emoji::Picker,
}

fn timeline(ui: &mut Ui, a: &AccountRt, id: &TimelineId, media: &MediaCache, mem: &mut ViewMem, out: &mut Out, sel: Sel) -> bool {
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
    let mut cx = Cx { account: &a.entry.id, trust: a.info.trust, media, timeline: id, picker: sel.picker, in_thread: sel.in_thread, selected: sel.ids, start: sel.start, links: sel.links, deleting: sel.deleting, out };
    let key = (a.entry.id.clone(), id.clone());
    let mut area = egui::ScrollArea::vertical().id_salt(("chat-timeline", &key.0, &id.room, &id.thread)).stick_to_bottom(true).auto_shrink([false, false]);
    if let Some(offset) = mem.adjust.remove(&key) {
        area = area.vertical_scroll_offset(offset);
    }
    let mut scrolled = false;
    let res = area.show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        history_row(ui, tl, &mut cx);
        scrolled = draw_items(ui, tl, mem, &mut cx, width, &key);
    });
    // older items put in front must not move what was on screen: the offset grows by the new height
    let (height, offset) = (res.content_size.y, res.state.clamped_offset().y);
    if let Some((prepends, before)) = mem.scroll.get(&key).copied() {
        // (a scroll to a message is not undone by the older items that were put in front of it)
        if prepends != tl.prepends && height > before && !scrolled {
            mem.adjust.insert(key.clone(), offset + height - before);
            ui.ctx().request_repaint();
        }
    }
    // at the end: the bottom of the content is within a few points of the bottom of the visible part (CHAT-517)
    if offset + res.inner_rect.height() >= height - 8.0 {
        mem.at_end.insert(key.clone());
    } else {
        mem.at_end.remove(&key);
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

/// The items; one that was drawn before and is far off screen is only a space of its old height,
/// except the one a search hit leads to: it is drawn, scrolled to (CHAT-419) and highlighted while
/// it fades. True when the scroll was done in this frame.
fn draw_items(ui: &mut Ui, tl: &TimelineState, mem: &mut ViewMem, cx: &mut Cx, width: f32, key: &(String, TimelineId)) -> bool {
    let clip = ui.clip_rect();
    let mut scrolled = false;
    for item in &tl.items {
        let TimelineItem::Event(e) = item else {
            item_ui::show(ui, item, cx);
            continue;
        };
        let target = mem.scroll_to.get(key).is_some_and(|t| *t == e.event_id);
        let top = ui.cursor().min.y;
        if let Some((w, h)) = mem.heights.get(&e.event_id).copied().filter(|(w, _)| (w - width).abs() < 0.5) {
            if !target && (top + h < clip.min.y - FAR || top > clip.max.y + FAR) {
                ui.allocate_space(Vec2::new(w, h));
                continue;
            }
        }
        let shade = ui.painter().add(egui::Shape::Noop);
        let r = ui.scope(|ui| item_ui::show(ui, item, cx)).response;
        mem.heights.insert(e.event_id.clone(), (width, r.rect.height()));
        if target {
            ui.scroll_to_rect(r.rect, Some(egui::Align::Center));
            mem.scroll_to.remove(key);
            scrolled = true;
        }
        if let Some(h) = mem.highlight.as_mut().filter(|h| h.key == *key && h.event == e.event_id) {
            let now = ui.input(|i| i.time);
            let strength = jump::highlight_strength(now - *h.since.get_or_insert(now));
            if strength > 0.0 {
                let fill = theme::palette().accent.gamma_multiply(0.3 * strength);
                ui.painter().set(shade, egui::Shape::rect_filled(r.rect.expand(2.0), 4.0, fill));
                ui.ctx().request_repaint();
            } else {
                mem.highlight = None;
            }
        }
    }
    scrolled
}
