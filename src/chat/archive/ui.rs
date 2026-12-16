//! The controls of the archive (CHAT-414): the menu of a message, the bar of a selection, the line
//! that says where the last save went, the room's menu (archive automatically, search), the search
//! box, the consent prompt, and the archive's part of Settings → Matrix. They only draw and say what
//! was clicked; the window does it (`app/chat_archive.rs`).

use super::consent;
use super::search;
use super::state::Then;
use crate::app::muted;
use crate::chat::notify::NotifyMode;
use crate::chat::notify_ui;
use crate::chat::state::ChatState;
use crate::chat::{ChatAccountEntry, ChatRef, EventItem};
use crate::theme;
use eframe::egui::{self, Color32, Rect, RichText, Ui};
use std::collections::HashSet;
use std::path::PathBuf;

/// What a click on a message asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    /// save this message
    Save { event: String, in_thread: bool },
    /// save the selected messages (CHAT-161)
    SaveSelection,
    /// save the file of this message (with the message)
    Attachment { event: String, in_thread: bool },
    /// save the thread of this root
    Thread { root: String },
    /// the selection starts here
    From(String),
    /// the selection ends here
    To(String),
    /// a click with Shift: the start when there is none, else the end
    Extend(String),
    /// the menu of this message is open: the window works out its link (CHAT-437)
    MenuOpen(String),
    /// save this message, then copy the link to it (CHAT-437)
    SaveAndLink { event: String, in_thread: bool },
}

/// What "Save to vault" of a message's menu says, and whether it saves the selection (CHAT-161):
/// inside a selection it saves the selection, outside it the message alone and says so.
pub fn save_entry(event: &str, selected: &HashSet<String>) -> (String, bool) {
    match selected.len() {
        0 => ("Save to vault".into(), false),
        n if selected.contains(event) => (format!("Save {n} selected {} to vault", if n == 1 { "message" } else { "messages" }), true),
        _ => ("Save only this message to vault".into(), false),
    }
}

/// What the menu of a message knows: the message the selection starts at, the messages of the finished
/// selection, and the links of the archived messages (CHAT-437).
pub struct MenuCx<'a> {
    pub start: Option<&'a str>,
    pub selected: &'a HashSet<String>,
    pub links: &'a std::collections::HashMap<String, String>,
}

/// The menu of a message (a right click). `start`: the message the selection starts at, when it does;
/// `selected`: the messages of the finished selection.
pub fn message_menu(ui: &mut Ui, e: &EventItem, in_thread: bool, menu: &MenuCx, acts: &mut Vec<Act>, rects: &mut Vec<(String, Rect)>) {
    let (start, selected, links) = (menu.start, menu.selected, menu.links);
    acts.push(Act::MenuOpen(e.event_id.clone()));
    let mut item = |ui: &mut Ui, name: &str, label: &str| -> bool {
        let r = crate::clickable::pointer(ui.button(label));
        rects.push((format!("{name}:{}", e.event_id), r.rect));
        if r.clicked() {
            ui.close();
        }
        r.clicked()
    };
    if matches!(e.content, crate::chat::Content::State(_)) {
        ui.label(muted("Room changes are not saved"));
        return;
    }
    let (label, whole) = if in_thread { ("Save to vault".to_string(), false) } else { save_entry(&e.event_id, selected) };
    if item(ui, "menu-save", &label) {
        acts.push(if whole { Act::SaveSelection } else { Act::Save { event: e.event_id.clone(), in_thread } });
    }
    if let Some(a) = super::save::attachment_of(e) {
        if item(ui, "menu-attachment", &format!("Save {} to vault", crate::ui_text::short(&a.name, 30))) {
            acts.push(Act::Attachment { event: e.event_id.clone(), in_thread });
        }
    }
    if let crate::chat::Content::Message(m) = &e.content {
        let text = if m.body.is_empty() { super::save::attachment_of(e).map(|a| a.name.clone()).unwrap_or_default() } else { m.body.clone() };
        if !text.is_empty() && item(ui, "menu-copy", "Copy text") {
            ui.ctx().copy_text(text);
        }
    }
    match links.get(&e.event_id) {
        Some(link) => {
            if item(ui, "menu-link", "Copy link to message") {
                ui.ctx().copy_text(link.clone());
            }
        }
        None => {
            if item(ui, "menu-link", "Save to vault and copy link") {
                acts.push(Act::SaveAndLink { event: e.event_id.clone(), in_thread });
            }
        }
    }
    let root = e.thread.as_ref().map(|_| e.event_id.clone()).or_else(|| e.thread_root.clone());
    if let Some(root) = root {
        if item(ui, "menu-thread", "Save thread to vault") {
            acts.push(Act::Thread { root });
        }
    }
    if !in_thread {
        ui.separator();
        if item(ui, "menu-from", "Select from here") {
            acts.push(Act::From(e.event_id.clone()));
        }
        if start.is_some_and(|s| s != e.event_id) && item(ui, "menu-to", "Select up to here") {
            acts.push(Act::To(e.event_id.clone()));
        }
    }
}

/// What the bar of a selection asked for.
#[derive(Debug, PartialEq, Eq)]
pub enum Bar {
    Save,
    Clear,
}

/// The bar above the timeline while a selection is going on. `count`: the messages in it (0: only its
/// start is chosen).
pub fn selection_bar(ui: &mut Ui, count: usize, rects: &mut Vec<(String, Rect)>) -> Option<Bar> {
    let mut out = None;
    egui::Frame::new().fill(theme::palette().highlight_bg).corner_radius(egui::CornerRadius::same(4)).inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
        ui.horizontal(|ui| {
            if count == 0 {
                ui.label("Selection started. Shift-click the last message, or right-click it and choose “Select up to here”.");
            } else {
                ui.label(format!("{count} {} selected", if count == 1 { "message" } else { "messages" }));
                let r = crate::clickable::pointer(ui.button("Save to vault"));
                rects.push(("selection-save".into(), r.rect));
                if r.clicked() {
                    out = Some(Bar::Save);
                }
            }
            let r = crate::clickable::pointer(ui.small_button("Clear"));
            rects.push(("selection-clear".into(), r.rect));
            if r.clicked() {
                out = Some(Bar::Clear);
            }
        });
    });
    out
}

/// What the line about the last save asked for.
#[derive(Debug, PartialEq, Eq)]
pub enum Strip {
    Open(PathBuf),
    Dismiss,
}

/// "Saved … as <note>   Open   ×": the toast of a save that stays until it is dismissed, with a link to the note.
pub fn saved_strip(ui: &mut Ui, saved: &(PathBuf, String), rects: &mut Vec<(String, Rect)>) -> Option<Strip> {
    let mut out = None;
    ui.horizontal(|ui| {
        ui.label(RichText::new(&saved.1).size(12.5).color(theme::palette().muted));
        let name = crate::markdown::strip_md_ext(&saved.0.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).to_string();
        let r = crate::clickable::pointer(ui.add(egui::Button::new(RichText::new(format!("Open {name}")).size(12.5).color(theme::palette().link)).frame(false)));
        rects.push(("saved-open".into(), r.rect));
        if r.clicked() {
            out = Some(Strip::Open(saved.0.clone()));
        }
        let r = crate::clickable::pointer(ui.small_button("×"));
        rects.push(("saved-dismiss".into(), r.rect));
        if r.clicked() {
            out = Some(Strip::Dismiss);
        }
    });
    out
}

/// The lines above the timeline about saves: the one of the last save, and one for each save of this room that waits, with its Cancel (CHAT-414, CHAT-580). The note that
/// was asked to be opened is returned.
pub fn strips(ui: &mut Ui, st: &mut ChatState, chat: &ChatRef, rects: &mut Vec<(String, Rect)>) -> Option<PathBuf> {
    let mut open = None;
    if let Some(saved) = st.archive.saved.clone() {
        match saved_strip(ui, &saved, rects) {
            Some(Strip::Open(p)) => open = Some(p),
            Some(Strip::Dismiss) => st.archive.saved = None,
            None => {}
        }
    }
    let waiting: Vec<(usize, String)> = st.archive.pending.iter().enumerate().filter(|(_, p)| p.req.chat == *chat).map(|(i, p)| (i, p.line())).collect();
    for (i, line) in waiting {
        if waiting_strip(ui, &line, rects) {
            st.archive.cancel(i);
            break;
        }
    }
    open
}

/// "Saving 3 messages waits for the sync to finish   Cancel": the line of a save that waits (CHAT-580). True: Cancel was clicked.
pub fn waiting_strip(ui: &mut Ui, line: &str, rects: &mut Vec<(String, Rect)>) -> bool {
    let mut cancel = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new(line).size(12.5).color(theme::palette().muted));
        let r = crate::clickable::pointer(ui.small_button("Cancel"));
        rects.push(("waiting-cancel".into(), r.rect));
        cancel = r.clicked();
    });
    cancel
}

/// What the person chose in the window that waits for a chat save before the program closes (CHAT-581).
#[derive(Debug, PartialEq, Eq)]
pub enum CloseAnswer {
    /// the save stays where it is and the window stays open
    Stay,
    /// the saves that wait are given up and the window closes
    CloseWithoutSaving,
}

/// "Shale closes when your chat is saved": the window of a close that waits for a save (CHAT-581), with the reason (what it waits for, or why a save failed), "Close without
/// saving" and "Stay".
pub fn closing_window(ctx: &egui::Context, text: &str, rects: &mut Vec<(String, Rect)>) -> Option<CloseAnswer> {
    let mut answer = None;
    egui::Window::new("Shale closes when your chat is saved").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ctx, |ui| {
        ui.set_max_width(420.0);
        ui.label(text);
        ui.horizontal(|ui| {
            for (name, label, a) in [("closing-discard", "Close without saving", CloseAnswer::CloseWithoutSaving), ("closing-stay", "Stay", CloseAnswer::Stay)] {
                let b = ui.button(label);
                rects.push((name.into(), b.rect));
                if b.clicked() {
                    answer = Some(a);
                }
            }
        });
    });
    answer
}

/// "1 file" or "3 files".
pub fn files_text(n: usize) -> String {
    format!("{n} {}", if n == 1 { "file" } else { "files" })
}

/// What a room says of the files of its automatic archive (CHAT-422): how many wait and how many failed.
pub fn files_hint(c: super::files::Counts) -> Option<String> {
    match (c.waiting, c.failed) {
        (0, 0) => None,
        (w, 0) => Some(format!("saving {}…", files_text(w))),
        (0, f) => Some(format!("{} not saved", files_text(f))),
        (w, f) => Some(format!("saving {}…, {} not saved", files_text(w), files_text(f))),
    }
}

/// What the room's menu asked for.
#[derive(Debug, PartialEq, Eq)]
pub enum Menu {
    ToggleAuto,
    ToggleSearch,
    /// the room's notification mode (CHAT-530)
    Notify(NotifyMode),
    /// mark the room as a favourite (true) or take the mark off (CHAT-543)
    Favourite(bool),
}

/// Whether a room is a favourite and whether that is being saved (CHAT-543). A space has none: its menus show no entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Favourite {
    pub on: bool,
    pub saving: bool,
}

/// The favourite entry of a menu (CHAT-543): "Add to favourites", or "Remove from favourites" when the room is one, and
/// "Saving…" instead of a second click while the change is on its way. Returns what was picked now (the new state).
fn favourite_item(ui: &mut Ui, f: Favourite, place: &str, rects: &mut Vec<(String, Rect)>) -> Option<bool> {
    let mut picked = None;
    ui.separator();
    let r = crate::clickable::pointer(ui.add_enabled(!f.saving, egui::Button::new(if f.on { "Remove from favourites" } else { "Add to favourites" })));
    rects.push((format!("fav:{place}"), r.rect));
    if r.clicked() {
        picked = Some(!f.on);
        ui.close();
    }
    if f.saving {
        let r = ui.label(muted("Saving…"));
        rects.push((format!("fav-saving:{place}"), r.rect));
    }
    picked
}

/// The ⋯ menu of a room's header: with the room's notification mode (CHAT-530) and the mode that is being saved, if any, and
/// the favourite mark (CHAT-543; None for a space).
pub fn room_menu(ui: &mut Ui, auto_on: bool, notify: (NotifyMode, Option<NotifyMode>), favourite: Option<Favourite>, rects: &mut Vec<(String, Rect)>) -> Option<Menu> {
    let mut out = None;
    let r = ui.menu_button(RichText::new("⋯").size(16.0).color(theme::palette().muted), |ui| {
        let auto = crate::clickable::pointer(ui.button(if auto_on { "✓ Archive this room automatically" } else { "Archive this room automatically" }));
        rects.push(("menu-auto".into(), auto.rect));
        if auto.clicked() {
            out = Some(Menu::ToggleAuto);
            ui.close();
        }
        let find = crate::clickable::pointer(ui.add(egui::Button::new("Search this room's history").shortcut_text(ui.ctx().format_shortcut(&SEARCH_KEY))));
        rects.push(("menu-search".into(), find.rect));
        if find.clicked() {
            out = Some(Menu::ToggleSearch);
            ui.close();
        }
        if let Some(mode) = notify_ui::items(ui, notify.0, notify.1, "menu", rects) {
            out = Some(Menu::Notify(mode));
        }
        if let Some(on) = favourite.and_then(|f| favourite_item(ui, f, "menu", rects)) {
            out = Some(Menu::Favourite(on));
        }
    });
    rects.push(("room-menu".into(), r.response.rect));
    out
}

/// What the right-click menu of a room in a list shows (CHAT-461).
pub struct ListFacts {
    /// the room is archived automatically (CHAT-409)
    pub auto_on: bool,
    /// the room's own setting for attachments (CHAT-461): None as the account
    pub attachments: Option<bool>,
    /// the account-wide setting (CHAT-420), shown after "As the account"
    pub account_attachments: bool,
    /// the room has an archive folder (CHAT-412)
    pub folder: bool,
    /// the room's notification mode, and the one that is being saved (CHAT-530)
    pub notify: NotifyMode,
    pub saving: Option<NotifyMode>,
    /// the favourite mark (CHAT-543); None for a space
    pub favourite: Option<Favourite>,
}

/// What the room's right-click menu in a list asked for (CHAT-461).
#[derive(Debug, PartialEq, Eq)]
pub enum ListMenu {
    ToggleAuto,
    Attachments(Option<bool>),
    Search,
    OpenFolder,
    Settings,
    Notify(NotifyMode),
    /// mark as a favourite (true) or take the mark off (CHAT-543)
    Favourite(bool),
}

/// The right-click menu of a room in the room list, in the tab and in the sidebar (CHAT-461): the entries of the
/// room's ⋯ menu, the room's own setting for attachments, the room's archive folder and the archive's settings.
pub fn list_menu(ui: &mut Ui, f: &ListFacts, room: &str, rects: &mut Vec<(String, Rect)>) -> Option<ListMenu> {
    let mut out = None;
    let mut entry = |ui: &mut Ui, key: &str, text: String, ask: ListMenu| {
        let r = crate::clickable::pointer(ui.button(text));
        rects.push((format!("{key}:{room}"), r.rect));
        if r.clicked() {
            out = Some(ask);
            ui.close();
        }
    };
    entry(ui, "ctx-auto", format!("{}Archive this room automatically", if f.auto_on { "✓ " } else { "" }), ListMenu::ToggleAuto);
    ui.separator();
    ui.label(muted("Save attachments").size(12.0));
    let account = format!("As the account ({})", if f.account_attachments { "on" } else { "off" });
    // the setting is kept with the room's automatic archive, so a room that is not archived has none to set
    ui.add_enabled_ui(f.auto_on, |ui| {
        for (key, text, value) in [("ctx-att-on", "On".to_string(), Some(true)), ("ctx-att-off", "Off".to_string(), Some(false)), ("ctx-att-account", account, None)] {
            entry(ui, key, format!("{}{text}", if f.attachments == value { "✓ " } else { "    " }), ListMenu::Attachments(value));
        }
    })
    .response
    .on_disabled_hover_text("Switch on “Archive this room automatically” first: the setting is kept with it");
    ui.separator();
    entry(ui, "ctx-search", "Search this room's history".into(), ListMenu::Search);
    if f.folder {
        entry(ui, "ctx-folder", "Open the room's archive folder".into(), ListMenu::OpenFolder);
    }
    entry(ui, "ctx-settings", "Archive settings…".into(), ListMenu::Settings);
    if let Some(mode) = notify_ui::items(ui, f.notify, f.saving, room, rects) {
        out = Some(ListMenu::Notify(mode));
    }
    if let Some(on) = f.favourite.and_then(|fav| favourite_item(ui, fav, room, rects)) {
        out = Some(ListMenu::Favourite(on));
    }
    out
}

/// The key that opens the search of the room (CHAT-435) while the room is shown.
pub const SEARCH_KEY: egui::KeyboardShortcut = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::F);

/// "2026-11-20 14:05" as a person reads a time in a list: the day and the time, or only the time for today.
fn when_text(stamp: &str) -> String {
    let today = crate::import::local_stamp(crate::time::now(), true);
    match stamp.split_once(' ') {
        Some((day, time)) if day == today => time.to_string(),
        _ => stamp.to_string(),
    }
}

/// The search box of a room and its hits (CHAT-435): the messages the window has loaded, and the messages of
/// the room's archive notes. A click on a hit returns it.
pub fn search_panel(ui: &mut Ui, st: &mut ChatState, chat: &ChatRef, rects: &mut Vec<(String, Rect)>) -> Option<search::RoomHit> {
    let mut clicked = None;
    st.archive.search_for = Some(chat.clone());
    ui.horizontal(|ui| {
        let r = ui.add(egui::TextEdit::singleline(&mut st.archive.search).desired_width(300.0).hint_text("Search this room's history (from:)"));
        if std::mem::take(&mut st.archive.search_focus) {
            r.request_focus();
        }
        rects.push(("search-box".into(), r.rect));
        let r = crate::clickable::pointer(ui.small_button("Close"));
        rects.push(("search-close".into(), r.rect));
        if r.clicked() {
            st.archive.search_open = false;
        }
    });
    let from_notes: Vec<search::NoteHit> = st.archive.note_query.as_ref().filter(|q| q.0 == *chat).map(|_| st.archive.note_hits.clone()).unwrap_or_default();
    let loaded = search::search(st, &st.archive.search, Some(chat));
    let counts = (loaded.len(), from_notes.len());
    let hits = search::room_hits(loaded, &from_notes);
    if !st.archive.search.trim().is_empty() {
        ui.label(muted(format!("{} found: {} in the messages loaded in this window, {} in the saved notes of this room", hits.len(), counts.0, counts.1)).size(12.0));
    }
    egui::ScrollArea::vertical().max_height(180.0).id_salt(("chat-search", &chat.account)).show(ui, |ui| {
        for h in &hits {
            let (stamp, _) = h.when();
            let (who, snippet, key) = match h {
                search::RoomHit::Loaded(h) => (h.sender.clone(), h.snippet.clone(), format!("hit:{}", h.event_id)),
                search::RoomHit::Note(n) => (n.sender.clone(), n.snippet.clone(), format!("note-hit:{}:{}", n.path.display(), n.anchor)),
            };
            ui.horizontal(|ui| {
                let label = match h {
                    search::RoomHit::Loaded(h) => format!("{} · {}", super::super::item_ui::stamp(h.ts), who),
                    search::RoomHit::Note(_) => format!("{} · {} · note", when_text(&stamp), who),
                };
                ui.label(RichText::new(label).size(12.0).color(theme::palette().muted));
                let r = crate::clickable::pointer(ui.add(egui::Button::new(RichText::new(&snippet).size(13.0).color(theme::palette().link)).frame(false)));
                rects.push((key, r.rect));
                if r.clicked() {
                    clicked = Some(h.clone());
                }
            });
        }
    });
    ui.separator();
    clicked
}

/// The red warning of the consent, as mail shows it (MAIL-180).
pub fn banner(ui: &mut Ui, rects: &mut Vec<(String, Rect)>) {
    let red = Color32::from_rgb(200, 40, 40);
    let r = egui::Frame::new().fill(Color32::from_rgb(90, 20, 20)).stroke(egui::Stroke::new(2.0, red)).corner_radius(egui::CornerRadius::same(4)).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("SAVED CHATS ARE STORED AS PLAIN TEXT IN YOUR VAULT").strong().size(15.0).color(Color32::from_rgb(255, 150, 150)));
        ui.label(RichText::new("End-to-end encrypted messages are decrypted when they are saved: the notes hold their text unencrypted, in the vault, in its sync, history and backups, and in everything that reads the vault (the search, a published site). Full-disk encryption is what protects them. Nothing is saved before you agree, and withdrawing the consent stops the automatic archive but deletes no note.").color(theme::palette().text).size(12.5));
    });
    rects.push(("archive-banner".into(), r.response.rect));
}

/// What the consent fields asked for.
#[derive(Debug, PartialEq, Eq)]
pub enum Consent {
    Give,
    Withdraw,
}

/// The consent of an account: its state, and the field to type it in. `typed` is what is typed.
pub fn consent_fields(ui: &mut Ui, e: &ChatAccountEntry, typed: &mut String, rects: &mut Vec<(String, Rect)>) -> Option<Consent> {
    let mut out = None;
    if let Some(when) = &e.archive_consent {
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Saving chats into the vault is allowed (agreed {when}).")).color(theme::palette().tag));
            let r = crate::clickable::pointer(ui.small_button("Withdraw consent"));
            rects.push((format!("consent-withdraw:{}", e.id), r.rect));
            if r.clicked() {
                out = Some(Consent::Withdraw);
            }
        });
    } else {
        ui.label("To allow saving chats into the vault, type exactly:");
        ui.label(RichText::new(consent::phrase()).strong().color(theme::palette().text_strong));
        ui.horizontal(|ui| {
            let r = ui.add(egui::TextEdit::singleline(typed).desired_width(300.0).hint_text("type the sentence above"));
            rects.push((format!("consent-phrase:{}", e.id), r.rect));
            let r = ui.add_enabled(consent::typed_ok(typed), egui::Button::new("Allow"));
            rects.push((format!("consent-give:{}", e.id), r.rect));
            if r.clicked() {
                out = Some(Consent::Give);
            }
        });
    }
    out
}

/// What the consent prompt of a save asked for.
#[derive(Debug, PartialEq, Eq)]
pub enum PromptAsk {
    Allow,
    Cancel,
}

/// The window that asks for the consent when something is saved before it was given.
pub fn prompt(ctx: &egui::Context, st: &mut ChatState, entries: &[ChatAccountEntry]) -> Option<(String, String, Option<Then>, PromptAsk)> {
    let p = st.archive.prompt.as_mut()?;
    let name = entries.iter().find(|e| e.id == p.account).map(|e| e.user_id.clone()).unwrap_or_default();
    let mut rects = vec![];
    let mut ask = None;
    egui::Window::new("Save chats into the vault?").id(egui::Id::unique(("chat", "archive-consent"))).order(egui::Order::Foreground).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
        ui.set_max_width(480.0);
        ui.label(format!("{name} has not allowed this yet."));
        banner(ui, &mut rects);
        ui.add_space(6.0);
        ui.label("Type exactly:");
        ui.label(RichText::new(consent::phrase()).strong().color(theme::palette().text_strong));
        let r = ui.add(egui::TextEdit::singleline(&mut p.typed).desired_width(320.0).hint_text("type the sentence above"));
        rects.push(("prompt-phrase".into(), r.rect));
        ui.horizontal(|ui| {
            let r = ui.add_enabled(consent::typed_ok(&p.typed), egui::Button::new("Allow"));
            rects.push(("prompt-allow".into(), r.rect));
            if r.clicked() {
                ask = Some(PromptAsk::Allow);
            }
            let r = ui.button("Cancel");
            rects.push(("prompt-cancel".into(), r.rect));
            if r.clicked() {
                ask = Some(PromptAsk::Cancel);
            }
        });
    });
    st.rects.extend(rects);
    let p = st.archive.prompt.as_ref()?;
    let (account, typed) = (p.account.clone(), p.typed.clone());
    ask.map(|a| (account, typed, st.archive.prompt.take().and_then(|p| p.then), a))
}

/// The window with the question about the text below deleted messages (OWN-016): one window for the whole batch, each message with its note and the person's text as it
/// is in the note now, and Keep or Delete for each. Closing it, or Later, answers nothing: it is never Delete, and what was shown is put off (by note and block id, not by
/// number). What was answered is returned with the note and the block id it was asked for, never an index of a list that may have changed.
pub fn questions_window(ctx: &egui::Context, st: &mut super::state::ArchiveState) -> Vec<(PathBuf, String, super::questions::Reply)> {
    use super::questions::Reply;
    if !st.questions_open {
        return vec![];
    }
    let (mut replies, mut later, mut open) = (vec![], false, true);
    egui::Window::new("Your text below deleted messages")
        .id(egui::Id::unique(("chat", "archive-questions")))
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .open(&mut open)
        .show(ctx, |ui| {
            ui.set_max_width(520.0);
            ui.label("This message was deleted. Your text below it may contain parts of it. Delete your text too?");
            theme::hint(ui, super::questions::WHAT_DELETE_DOES);
            for q in &st.questions {
                ui.push_id((q.note.clone(), q.anchor.clone()), |ui| {
                    ui.separator();
                    ui.label(RichText::new(crate::vault::rel_to_string(&q.note)).strong());
                    for b in &q.blocks {
                        ui.add(egui::Label::new(RichText::new(b.as_str()).monospace()).wrap());
                    }
                    // an answer that waits for the sync to be done: the entry says so and takes no second answer
                    if let Some(a) = st.answers.iter().find(|a| a.question.note == q.note && a.question.anchor == q.anchor) {
                        ui.label(muted(if a.reply == Reply::Keep { "Keep: waiting until the sync is done" } else { "Delete: waiting until the sync is done" }));
                        return;
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Keep").clicked() {
                            replies.push((q.note.clone(), q.anchor.clone(), Reply::Keep));
                        }
                        if ui.button("Delete").clicked() {
                            replies.push((q.note.clone(), q.anchor.clone(), Reply::Delete));
                        }
                    });
                });
            }
            ui.separator();
            if ui.button("Later").clicked() {
                later = true;
            }
        });
    if later || !open {
        st.questions_open = false;
        let put_off: Vec<(PathBuf, String)> = st.questions.iter().filter(|q| !q.kept).map(|q| (q.note.clone(), q.anchor.clone())).collect();
        st.questions_later.extend(put_off);
    }
    replies
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::archive::render::tests::demo_event;

    fn run(f: impl FnMut(&mut Ui)) {
        let ctx = egui::Context::default();
        let mut f = f;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| f(ui));
        out.textures_delta.clear();
    }

    // spec: CHAT-161
    #[test]
    fn save_to_vault_in_a_selection_saves_the_selection_and_outside_it_the_message_alone() {
        let none = HashSet::new();
        assert_eq!(save_entry("$a", &none), ("Save to vault".to_string(), false));
        let sel: HashSet<String> = ["$a", "$b", "$c"].iter().map(|s| s.to_string()).collect();
        assert_eq!(save_entry("$b", &sel), ("Save 3 selected messages to vault".to_string(), true));
        assert_eq!(save_entry("$z", &sel), ("Save only this message to vault".to_string(), false));
        let one: HashSet<String> = ["$a".to_string()].into();
        assert_eq!(save_entry("$a", &one).0, "Save 1 selected message to vault");
    }

    // spec: CHAT-414, CHAT-403, CHAT-437
    #[test]
    fn the_menu_of_a_message_offers_what_the_message_has_and_a_room_change_offers_nothing() {
        let mut names = vec![];
        let mut acts = vec![];
        run(|ui| {
            let mut rects = vec![];
            message_menu(ui, &demo_event("report.pdf"), false, &MenuCx { start: None, selected: &HashSet::new(), links: &Default::default() }, &mut acts, &mut rects);
            names = rects.iter().map(|r| r.0.split(':').next().unwrap().to_string()).collect();
        });
        assert_eq!(names, ["menu-save", "menu-attachment", "menu-copy", "menu-link", "menu-from"], "a file, no thread, no start yet");
        let mut names = vec![];
        run(|ui| {
            let mut rects = vec![];
            let root = crate::chat::fake::FakeData::demo(1_800_000_000).events[crate::chat::fake::DEV].iter().find(|e| e.event_id == crate::chat::fake::THREAD_ROOT).unwrap().clone();
            message_menu(ui, &root, false, &MenuCx { start: Some("$start"), selected: &HashSet::new(), links: &Default::default() }, &mut acts, &mut rects);
            names = rects.iter().map(|r| r.0.split(':').next().unwrap().to_string()).collect();
        });
        assert_eq!(names, ["menu-save", "menu-copy", "menu-link", "menu-thread", "menu-from", "menu-to"]);
        let mut names = vec![];
        run(|ui| {
            let mut rects = vec![];
            message_menu(ui, &demo_event("Back from lunch"), true, &MenuCx { start: Some("$start"), selected: &HashSet::new(), links: &Default::default() }, &mut acts, &mut rects);
            names = rects.iter().map(|r| r.0.split(':').next().unwrap().to_string()).collect();
        });
        assert_eq!(names, ["menu-save", "menu-copy", "menu-link"], "in a thread panel there is no selection");
        assert!(acts.iter().all(|a| matches!(a, Act::MenuOpen(_))), "nothing was clicked");
    }

    // spec: CHAT-435
    #[test]
    fn a_hit_of_today_shows_its_time_and_an_older_one_its_day_too() {
        let now = crate::import::local_stamp(crate::time::now(), false);
        let (day, time) = now.split_once(' ').unwrap();
        assert_eq!(when_text(&now), time);
        assert_eq!(when_text("2001-01-01 09:30"), "2001-01-01 09:30");
        assert_eq!(when_text(&format!("{day}x")), format!("{day}x"), "a text that is no stamp is left as it is");
    }

    // spec: CHAT-422
    #[test]
    fn a_room_says_how_many_files_wait_and_how_many_failed() {
        use super::super::files::Counts;
        let hint = |waiting, failed| files_hint(Counts { waiting, failed });
        assert_eq!(hint(0, 0), None);
        assert_eq!(hint(1, 0).as_deref(), Some("saving 1 file…"));
        assert_eq!(hint(3, 0).as_deref(), Some("saving 3 files…"));
        assert_eq!(hint(0, 1).as_deref(), Some("1 file not saved"));
        assert_eq!(hint(2, 4).as_deref(), Some("saving 2 files…, 4 files not saved"));
    }

    // spec: CHAT-414
    #[test]
    fn the_bar_shows_the_count_and_the_consent_fields_follow_the_state() {
        let mut got = (None, None, None, None);
        run(|ui| {
            let mut rects = vec![];
            selection_bar(ui, 0, &mut rects);
            got.0 = Some(rects.iter().map(|r| r.0.clone()).collect::<Vec<_>>());
            let mut rects = vec![];
            selection_bar(ui, 3, &mut rects);
            got.1 = Some(rects.iter().map(|r| r.0.clone()).collect::<Vec<_>>());
            let mut rects = vec![];
            let mut typed = String::new();
            consent_fields(ui, &crate::chat::fake::entry(), &mut typed, &mut rects);
            got.2 = Some(rects.iter().map(|r| r.0.clone()).collect::<Vec<_>>());
            let mut e = crate::chat::fake::entry();
            e.archive_consent = Some("2026-11-20 10:00".into());
            let mut rects = vec![];
            consent_fields(ui, &e, &mut typed, &mut rects);
            got.3 = Some(rects.iter().map(|r| r.0.clone()).collect::<Vec<_>>());
        });
        assert_eq!(got.0.unwrap(), ["selection-clear"]);
        assert_eq!(got.1.unwrap(), ["selection-save", "selection-clear"]);
        let a = crate::chat::fake::entry().id;
        assert_eq!(got.2.unwrap(), [format!("consent-phrase:{a}"), format!("consent-give:{a}")]);
        assert_eq!(got.3.unwrap(), [format!("consent-withdraw:{a}")]);
    }
}
