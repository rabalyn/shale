//! Drawing the mail view and its keys (ADR-0007 phase 1b; MAIL-050…MAIL-061).
//!
//! Three panes: accounts and folders, the message list, the reading pane. The list is drawn with
//! `show_rows`: only the rows on screen are laid out, and only their pages are read from the
//! index, so a steady frame costs no query. The reading pane shows plain text only.

use crate::app::muted;
use crate::clickable::CollapsingPointer;
use crate::config::Config;
use crate::fonts::BoldText;
use crate::keys::{Action as KeyAction, Keymap, Scope};
use crate::link_pages::Rest;
use crate::mail::compose::Kind;
use crate::mail::compose_ui::{LocalOut, LocalView};
use crate::mail::db::{MessageSummary, STATE_FULL, STATE_HEADER, STATE_TOO_LARGE};
use crate::mail::display_name;
use crate::mail::imap_sync::{FolderKind, NO_PASSWORD};
use crate::mail::keys::MenuTarget;
use crate::mail::ui::*;
use crate::theme;
use crate::typed_ahead::{self, After, TypedAhead};
use eframe::egui::{self, Align, Color32, CornerRadius, Key, Layout, Modifiers, Pos2, Rect, RichText, Sense, Stroke, Ui, UiBuilder, Vec2};

/// What a button or a menu entry of the phase 2 actions asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    Read,
    Flag,
    Move,
    Delete,
    /// Delete the local copy of mails that are gone from the server (MAIL-238).
    DeleteLocal,
}

fn pending_word(kind: &str) -> &'static str {
    match kind {
        "flags" => "saving…",
        "move" => "moving…",
        "append" => "saving to Sent…",
        _ => "deleting…",
    }
}

/// Height of a message row in the list.
const ROW_H: f32 = 46.0;

/// The height of a row, which grows with the text (CFG-100).
pub fn row_h() -> f32 {
    crate::fonts::px(ROW_H)
}

fn rec(rects: &mut Vec<(String, Rect)>, key: impl Into<String>, r: &egui::Response) {
    rects.push((key.into(), r.rect));
}

/// The least width of the folder pane, the message list and the message (MAIL-225).
const FOLDERS_MIN_W: f32 = 170.0;
const LIST_MIN_W: f32 = 220.0;
const DETAIL_MIN_W: f32 = 280.0;
/// Below this width of the view the panes scroll sideways.
pub(super) const PANES_MIN_W: f32 = FOLDERS_MIN_W + LIST_MIN_W + DETAIL_MIN_W;

/// A line of the head of the open message: the label and its text; nothing for an empty text.
fn head_line(ui: &mut Ui, label: &str, text: &str) {
    if !text.trim().is_empty() {
        ui.horizontal_wrapped(|ui| {
            crate::text_select::label(ui, egui::Label::new(muted(format!("{label}:"))));
            crate::text_select::label(ui, egui::Label::new(RichText::new(text).color(theme::palette().text)));
        });
    }
}

/// A line of addresses of the head: each takes the colour of its person, matched by address, with a dot before the name (PPL-015).
fn people_line(ui: &mut Ui, label: &str, text: &str) {
    use crate::people::colour::{paint, views};
    let list = views::addresses(text);
    if list.iter().all(|a| a.colour.is_none()) {
        return head_line(ui, label, text);
    }
    ui.horizontal_wrapped(|ui| {
        crate::text_select::label(ui, egui::Label::new(muted(format!("{label}:"))));
        for (n, a) in list.iter().enumerate() {
            if n > 0 {
                crate::text_select::label(ui, egui::Label::new(muted(",".to_string())));
            }
            if let Some(s) = views::surface(&a.colour) {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                paint::dot(ui.painter(), r.center(), 4.0, s);
            }
            let colour = views::text(&a.colour).unwrap_or(theme::palette().text);
            crate::text_select::label(ui, egui::Label::new(RichText::new(&a.shown).color(colour)));
        }
    });
}

impl MailView {
    /// Draw the view into the free space of `ui`. `modal_open`: a dialog has the keyboard.
    pub fn show(&mut self, ui: &mut Ui, cfg: &Config, keys: &mut Keymap, modal_open: bool) -> Vec<MailAction> {
        let mut actions = Vec::new();
        let mut rects: Vec<(String, Rect)> = Vec::new();
        self.set_context(ui.ctx());
        self.dialog = modal_open;
        if self.compose.is_some() {
            self.kbd.menu = None;
        }
        self.note_hints(keys);
        self.handle_keys(ui, cfg, keys, modal_open, &mut actions);
        let full = ui.available_rect_before_wrap();
        ui.allocate_rect(full, Sense::hover());
        let bar_bottom = self.bar_ui(ui, cfg, full, &mut actions, &mut rects);
        let mut body = Rect::from_min_max(Pos2::new(full.min.x, bar_bottom), full.max);
        if self.has_sync_line(cfg) {
            let strip = Rect::from_min_size(body.min, Vec2::new(body.width(), 24.0));
            ui.scope_builder(UiBuilder::new().max_rect(strip).layout(Layout::left_to_right(Align::Center)), |ui| {
                ui.set_clip_rect(strip.intersect(ui.clip_rect()));
                self.sync_line(ui, cfg);
            });
            body.min.y = strip.max.y;
        }
        if self.prompt.is_some() {
            let strip = Rect::from_min_size(body.min, Vec2::new(body.width(), 34.0));
            ui.scope_builder(UiBuilder::new().max_rect(strip).layout(Layout::left_to_right(Align::Center)), |ui| self.password_strip(ui, cfg, &mut rects));
            body.min.y = strip.max.y;
        }
        self.answering_strip(ui, &mut body);
        self.problem_strip(ui, &mut body, &mut rects);
        // a mail that waits in the outbox can still be taken back (MAIL-134)
        if let Some((_, _, text)) = crate::mail::compose_ui::queued_text(&self.local_items, crate::time::now(), |i| self.waits_for_person(i)) {
            let strip = Rect::from_min_size(body.min, Vec2::new(body.width(), 30.0));
            let mut undo = false;
            let undo_tip = self.tip("Take the mail back into the editor", KeyAction::MAIL_UNDO_SEND);
            ui.scope_builder(UiBuilder::new().max_rect(strip).layout(Layout::left_to_right(Align::Center)), |ui| {
                ui.set_clip_rect(strip.intersect(ui.clip_rect()));
                ui.add_space(10.0);
                ui.label(RichText::new(text).color(theme::palette().text));
                let r = ui.small_button("Undo send");
                rects.push(("mail:undo-send".into(), r.rect));
                if r.on_hover_text(undo_tip).clicked() {
                    undo = true;
                }
            });
            body.min.y = strip.max.y;
            if undo {
                self.undo_newest();
            }
        }
        self.unsent_strip(ui, &mut body, &mut rects);
        match &self.store {
            StoreState::Failed(e) => {
                let e = e.clone();
                ui.scope_builder(UiBuilder::new().max_rect(body.shrink(20.0)), |ui| {
                    ui.label(RichText::new("The local mail copy could not be opened.").color(theme::palette().link_missing));
                    ui.label(muted(e));
                });
            }
            StoreState::Closed | StoreState::Opening => {
                ui.scope_builder(UiBuilder::new().max_rect(body.shrink(20.0)), |ui| {
                    if !crate::busy::ui::status(ui, &self.busy, &MAIL_INDEX) {
                        ui.label(muted("Opening the local mail copy…"));
                    }
                });
            }
            StoreState::Rebuilding(_) => {
                ui.scope_builder(UiBuilder::new().max_rect(body.shrink(20.0)), |ui| {
                    if !crate::busy::ui::status(ui, &self.busy, &MAIL_REBUILD) {
                        ui.label(muted("Rebuilding the mail index from the message files…"));
                    }
                });
            }
            // with no account but drafts or unsent mails of one that is not in the settings, or a mail being written, the panes show them (MAIL-255)
            StoreState::Ready(_) if cfg.mail_accounts.is_empty() && self.compose.is_none() && self.away_accounts().is_empty() => {
                ui.scope_builder(UiBuilder::new().max_rect(body.shrink(30.0)), |ui| {
                    ui.add_space(40.0);
                    ui.label(RichText::new("No mail account yet").heading().color(theme::palette().text));
                    ui.label(muted("Shale reads your mail from your mail server and keeps a local copy. Syncing never changes anything on the server; only what you do yourself does (mark read, flag, move, delete)."));
                    ui.add_space(8.0);
                    let r = ui.button("Add an account…");
                    rec(&mut rects, "mail:add-account", &r);
                    if r.clicked() {
                        actions.push(MailAction::OpenAccounts);
                    }
                });
            }
            StoreState::Ready(_) if self.compose.is_some() => {
                let out = self.compose_area(ui, cfg, body, &mut rects);
                self.apply_compose_out(cfg, out);
            }
            StoreState::Ready(_) => {
                self.panes(ui, cfg, body, &mut actions, &mut rects);
                self.mover_window(ui, cfg, &mut rects);
                self.forever_window(ui, cfg, &mut rects);
                self.open_ask_window(ui, &mut rects, &mut actions);
                self.local_delete_window(ui, &mut rects);
                self.unsent_window(ui, cfg, &mut rects);
                self.row_menu_window(ui, cfg, &mut rects);
            }
        }
        (self.att_open, self.att_save) = (false, false);
        self.kbd.typing = if self.kbd.elsewhere { self.kbd.typing } else { ui.ctx().text_edit_focused() };
        self.rects = rects;
        actions
    }

    /// The last thing that was not done, until it is dismissed.
    fn problem_strip(&mut self, ui: &mut Ui, body: &mut Rect, rects: &mut Vec<(String, Rect)>) {
        let Some(last) = self.problems.last().cloned() else { return };
        let strip = Rect::from_min_size(body.min, Vec2::new(body.width(), 30.0));
        ui.scope_builder(UiBuilder::new().max_rect(strip).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.set_clip_rect(strip.intersect(ui.clip_rect()));
            ui.add_space(10.0);
            ui.label(RichText::new(format!("Not done: {last}")).color(theme::palette().link_missing));
            let r = ui.small_button("Dismiss");
            rects.push(("mail:problem-dismiss".into(), r.rect));
            if r.clicked() {
                self.problems.clear();
            }
        });
        body.min.y = strip.max.y;
    }

    // ------------------------------------------------------------ keys

    fn handle_keys(&mut self, ui: &mut Ui, cfg: &Config, keys: &mut Keymap, modal_open: bool, actions: &mut Vec<MailAction>) {
        // another pane has the keys (MAIL-061): what this one would read stays for the pane that has them
        if self.kbd.elsewhere {
            return;
        }
        let ctx = ui.ctx().clone();
        let row_focus = self.kbd.row_focus.take();
        let mut for_the_field = self.esc_left_a_field(&ctx);
        // while a mail is being written the compose window has the keyboard (MAIL-150), and the
        // left sidebar may have it too
        if self.compose.is_some() || self.away {
            return;
        }
        // one key at a time, in the order pressed: what follows one that opened something is not for this view
        let mut over = false;
        typed_ahead::in_order(&ctx, || {
            for_the_field &= !ui.input(|i| i.events.iter().any(crate::mail::keys::is_esc));
            if for_the_field {
                ui.input_mut(|i| TypedAhead::default().take_from(i, 0));
                return After::GoOn;
            }
            if over {
                ui.input_mut(|i| TypedAhead::default().take_typed(i));
                return After::GoOn;
            }
            if self.kbd.answering.is_some() {
                over = self.wait_key(ui, modal_open);
                return After::GoOn;
            }
            let (field, window, asked) = (self.field_due(), self.window_up(), actions.len());
            self.key_in_view(ui, cfg, keys, modal_open, row_focus, actions);
            if self.field_due() && !field {
                return After::Opened;
            }
            over = (self.window_up() && !window) || actions.len() > asked;
            After::GoOn
        });
    }

    /// Something that takes the keyboard is about to be drawn.
    fn field_due(&self) -> bool {
        self.compose.is_some() || self.mover.is_some() || self.focus_search
    }

    /// A menu or a small window of this view is up.
    pub(crate) fn window_up(&self) -> bool {
        self.forever.is_some() || self.open_ask.is_some() || self.local_delete.is_some() || self.unsent_open || self.kbd.menu.is_some()
    }

    fn key_in_view(&mut self, ui: &mut Ui, cfg: &Config, keys: &mut Keymap, modal_open: bool, row_focus: Option<egui::Id>, actions: &mut Vec<MailAction>) {
        let ctx = ui.ctx().clone();
        let search_id = egui::Id::unique("mail-search");
        let in_search = ctx.memory(|m| m.has_focus(search_id));
        if in_search && !modal_open {
            // the field belongs to the list pane; Esc leaves it, ↓ goes into the results (MAIL-061)
            self.pane = Pane::List;
            let (esc, down) = ui.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::Escape), i.consume_key(Modifiers::NONE, Key::ArrowDown)));
            if esc || down {
                ctx.memory_mut(|m| m.surrender_focus(search_id));
            }
            if down && self.list_len() > 0 {
                self.cursor = Some(self.cursor.unwrap_or(0));
                self.scroll_to_cursor = true;
            }
            return;
        }
        // another field (or a dialog) has the keyboard: j and k type, they do not browse; a row of
        // a list that Tab moved to does not take the keys away (MAIL-224)
        let other_focus = ctx.memory(|m| m.focused()).is_some_and(|f| Some(f) != row_focus);
        if modal_open || self.mover.is_some() || self.forever.is_some() || self.open_ask.is_some() || self.local_delete.is_some() || other_focus {
            return;
        }
        let (enter, esc) = ui.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::Enter), i.consume_key(Modifiers::NONE, Key::Escape)));
        let action = ui.input_mut(|i| keys.poll(i, Scope::MAIL_VIEW));
        if action.is_some() {
            // the letter that came with the key must not be typed into the field or window that opens
            ui.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(_))));
        }
        // an open menu of a row and the window of the unsent copies have the keyboard (MAIL-068, MAIL-069)
        if self.kbd.menu.is_some() {
            self.menu_keys(cfg, action, enter, esc);
            return;
        }
        if self.unsent_keys(cfg, action, enter, esc) {
            return;
        }
        self.menu_by_key(ui, keys, self.pane != Pane::Folders);
        self.mail_action(&ctx, cfg, action, actions);
        self.enter_and_esc(enter, esc);
    }

    /// What the action of a key does.
    fn mail_action(&mut self, ctx: &egui::Context, cfg: &Config, action: Option<KeyAction>, actions: &mut Vec<MailAction>) {
        // what works on messages does nothing while the folder pane has the keyboard (MAIL-064)
        let local = self.local_view.is_some();
        let on_messages = self.pane != Pane::Folders && !local;
        let beside_folders = self.pane != Pane::Folders;
        match action {
            Some(a @ (KeyAction::MAIL_NEXT | KeyAction::MAIL_PREV | KeyAction::MAIL_NEXT_FOLDER | KeyAction::MAIL_PREV_FOLDER | KeyAction::MAIL_PANE_OUT | KeyAction::MAIL_PANE_IN)) => self.step_key(ctx, cfg, a),
            Some(KeyAction::MAIL_MARK) if self.pane == Pane::List && !local => {
                if let Some(m) = self.cursor_message() {
                    self.toggle_mark(&m);
                }
            }
            Some(KeyAction::MAIL_SEARCH) => {
                self.pane = Pane::List;
                self.focus_search = true;
            }
            Some(KeyAction::MAIL_SEARCH_SCOPE) => {
                self.search_all = !self.search_all;
                if !self.query.trim().is_empty() {
                    self.search_now();
                }
            }
            Some(KeyAction::MAIL_IMPORT) if on_messages => {
                let t = self.import_targets();
                if !t.is_empty() {
                    actions.push(MailAction::Import(t));
                }
            }
            Some(KeyAction::MAIL_READ) if on_messages => self.toggle_read(cfg),
            Some(KeyAction::MAIL_FLAG) if on_messages => self.toggle_flag(cfg),
            Some(KeyAction::MAIL_DELETE) if on_messages => self.delete_selected(cfg),
            Some(KeyAction::MAIL_DELETE) if beside_folders && local => self.local_discard(),
            Some(KeyAction::MAIL_DELETE_LOCAL) if on_messages => self.delete_local_selected(),
            Some(KeyAction::MAIL_EDIT) if beside_folders && local => self.local_edit(),
            Some(KeyAction::MAIL_RETRY) if beside_folders && local => self.local_retry(),
            Some(KeyAction::MAIL_UNSENT) => self.unsent_show(),
            Some(KeyAction::MAIL_MOVE) if on_messages => self.open_mover(),
            Some(KeyAction::MAIL_COMPOSE) => self.compose_new(cfg),
            Some(KeyAction::MAIL_REPLY) if on_messages => self.start_reply(Kind::Reply),
            Some(KeyAction::MAIL_REPLY_ALL) if on_messages => self.start_reply(Kind::ReplyAll),
            Some(KeyAction::MAIL_FORWARD) if on_messages => self.start_reply(Kind::Forward),
            Some(KeyAction::MAIL_SYNC) => {
                if self.any_sync_running() {
                    self.cancel_syncs();
                } else {
                    self.start_sync_all(cfg);
                }
            }
            Some(KeyAction::MAIL_ACCOUNTS) => actions.push(MailAction::OpenAccounts),
            Some(KeyAction::MAIL_UNDO_SEND) => self.undo_key(),
            Some(KeyAction::MAIL_LOAD) if !local => self.load_from_server(cfg),
            Some(KeyAction::MAIL_ATT_NEXT) if on_messages => {
                if let Some(Body::Ready(l)) = self.open.as_ref().map(|o| &o.body) {
                    let n = l.mail.attachments.len();
                    if n > 0 {
                        self.att_sel = (self.att_sel + 1) % n;
                    }
                }
            }
            Some(KeyAction::MAIL_ATT_OPEN) if on_messages => self.att_open = true,
            Some(KeyAction::MAIL_ATT_SAVE) if on_messages => self.att_save = true,
            Some(a) if crate::mail::keys::BUTTON_KEYS.contains(&a) => self.button_key(cfg, a, actions),
            _ => {}
        }
    }

    fn enter_and_esc(&mut self, enter: bool, esc: bool) {
        let local = self.local_view.is_some();
        if enter {
            match self.pane {
                Pane::Folders => self.pane = Pane::List,
                Pane::List if local => self.local_enter(),
                Pane::List => {
                    if let Some(m) = self.cursor_message() {
                        self.open_message(m);
                    }
                }
                Pane::Message => {}
            }
        }
        if esc {
            if self.open.is_some() {
                self.close_message();
                if self.pane == Pane::Message {
                    self.pane = Pane::List;
                }
            } else if self.results.is_some() || !self.query.is_empty() {
                self.clear_search();
            } else if !self.marked.is_empty() {
                self.marked.clear();
            } else {
                self.problems.clear();
            }
        }
    }

    /// The keys that move: j / k a line of the pane that has the keyboard (MAIL-064), Shift+J / Shift+K a folder, h / l out of / into
    /// the pane, through the folders, the list and the open mail (KEY-079).
    fn step_key(&mut self, ctx: &egui::Context, cfg: &Config, a: KeyAction) {
        match a {
            KeyAction::MAIL_NEXT => self.step_in_pane(cfg, 1),
            KeyAction::MAIL_PREV => self.step_in_pane(cfg, -1),
            KeyAction::MAIL_NEXT_FOLDER => self.step_folder(cfg, 1),
            KeyAction::MAIL_PREV_FOLDER => self.step_folder(cfg, -1),
            KeyAction::MAIL_PANE_OUT | KeyAction::MAIL_PANE_IN => {
                self.step_pane(ctx, cfg, if a == KeyAction::MAIL_PANE_IN { 1 } else { -1 }, false);
            }
            _ => {}
        }
    }

    /// j / k: one step in the pane that has the keyboard (MAIL-064).
    fn step_in_pane(&mut self, cfg: &Config, delta: isize) {
        match self.pane {
            Pane::Folders => self.step_entry(cfg, delta),
            Pane::List if self.local_view.is_some() => self.local_step(delta),
            Pane::List => self.move_cursor(delta),
            Pane::Message => self.read_scroll += delta as f32 * 60.0,
        }
    }

    /// Shift+L: download the open message that is not here, else load the list of a folder that
    /// is not synced again (the buttons "Load this message" and "Refresh", MAIL-055, MAIL-056).
    fn load_from_server(&mut self, cfg: &Config) {
        if let Some(o) = self.open.as_ref().filter(|o| matches!(o.body, Body::NeedsDownload | Body::TooLarge)) {
            let m = o.msg.clone();
            self.load_message(cfg, &m);
        } else if let (None, Some(id)) = (&self.results, self.folder) {
            if matches!(self.paging.listings.get(&id), Some(ListingState::Done(_) | ListingState::Failed(_))) {
                self.list_on_demand(cfg, id, true);
            }
        }
    }

    /// What "Import to vault" takes: the marked messages, else the open one, else the one under
    /// the cursor (MAIL-070).
    pub fn import_targets(&mut self) -> Vec<MessageSummary> {
        if !self.marked.is_empty() {
            return self.marked.values().cloned().collect();
        }
        if let Some(o) = &self.open {
            return vec![o.msg.clone()];
        }
        self.cursor_message().into_iter().collect()
    }

    // ------------------------------------------------------------ top bar

    /// The toolbar at the top of `full`: its controls go on to another row where they do not fit (MAIL-263). Returns where it ends.
    fn bar_ui(&mut self, ui: &mut Ui, cfg: &Config, full: Rect, actions: &mut Vec<MailAction>, rects: &mut Vec<(String, Rect)>) -> f32 {
        const PAD: f32 = 7.0;
        let drawn = ui.scope_builder(UiBuilder::new().max_rect(full), |ui| {
            ui.set_clip_rect(full.intersect(ui.clip_rect()));
            ui.add_space(PAD);
            ui.horizontal_wrapped(|ui| self.top_bar(ui, cfg, actions, rects)).response.rect.bottom()
        });
        (drawn.inner + PAD).max(full.min.y + 38.0).ceil()
    }

    fn top_bar(&mut self, ui: &mut Ui, cfg: &Config, actions: &mut Vec<MailAction>, rects: &mut Vec<(String, Rect)>) {
        ui.add_space(8.0);
        let ready = self.ready_store().is_some() && !cfg.mail_accounts.is_empty();
        if self.any_sync_running() {
            let r = ui.button("Cancel sync");
            rec(rects, "mail:cancel", &r);
            self.button_badge(ui, &r, KeyAction::MAIL_SYNC);
            if r.on_hover_text(self.tip("Stop the running sync", KeyAction::MAIL_SYNC)).clicked() {
                self.cancel_syncs();
            }
        } else {
            let r = ui.add_enabled(ready, egui::Button::new("Sync"));
            rec(rects, "mail:sync", &r);
            self.button_badge(ui, &r, KeyAction::MAIL_SYNC);
            if r.on_hover_text(self.tip("Fetch new mail from the server (read-only)", KeyAction::MAIL_SYNC)).clicked() {
                self.start_sync_all(cfg);
            }
        }
        let r = ui.add_enabled(ready, egui::Button::new("Compose"));
        rec(rects, "mail:compose", &r);
        self.button_badge(ui, &r, KeyAction::MAIL_COMPOSE);
        if r.on_hover_text(self.tip("Write a new mail", KeyAction::MAIL_COMPOSE)).clicked() {
            self.compose_new(cfg);
        }
        let r = ui.button("Accounts…");
        rec(rects, "mail:accounts", &r);
        self.button_badge(ui, &r, KeyAction::MAIL_ACCOUNTS);
        if r.on_hover_text(self.tip("The settings of the mail accounts", KeyAction::MAIL_ACCOUNTS)).clicked() {
            actions.push(MailAction::OpenAccounts);
        }
        ui.add_space(10.0);
        let id = egui::Id::unique("mail-search");
        if std::mem::take(&mut self.focus_search) {
            let mut st = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
            let n = self.query.chars().count();
            st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(n))));
            st.store(ui.ctx(), id);
            ui.ctx().memory_mut(|m| m.request_focus(id));
        }
        let r = ui.add(
            egui::TextEdit::singleline(&mut self.query)
                .id(id)
                .hint_text(format!("Search (from: to: cc: subject: body: \"phrase\" x*){}", self.kbd.hints.get(&KeyAction::MAIL_SEARCH).map(|k| format!("  ·  {k}")).unwrap_or_default()))
                .desired_width(340.0),
        );
        rec(rects, "mail:search", &r);
        if r.changed() {
            self.query_edited();
        }
        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            self.search_now();
            self.to_results = true;
        }
        let before = self.search_all;
        let a = ui.selectable_label(self.search_all, "All folders");
        rec(rects, "mail:scope-all", &a);
        let scope_tip = self.tip("Search all folders or only this one", KeyAction::MAIL_SEARCH_SCOPE);
        let a = a.on_hover_text(scope_tip.as_str());
        if a.clicked() {
            self.search_all = true;
        }
        let b = ui.selectable_label(!self.search_all, "This folder");
        rec(rects, "mail:scope-folder", &b);
        if b.on_hover_text(scope_tip.as_str()).clicked() {
            self.search_all = false;
        }
        if before != self.search_all && !self.query.trim().is_empty() {
            self.search_now();
        }
        ui.add_space(10.0);
        if self.searching || self.search_edited_pending() {
            ui.label(muted("Searching…"));
        } else if let Some(e) = &self.search_error {
            ui.label(RichText::new(format!("Search failed: {e}")).color(theme::palette().link_missing));
        }
    }

    /// Whether the line of the sync state has something to say (MAIL-058).
    fn has_sync_line(&self, cfg: &Config) -> bool {
        self.orphaned_text(cfg).is_some() || self.pending_text(cfg).is_some() || self.status(cfg).is_some() || self.syncs.values().any(|r| !r.running() && (r.finished.is_some() || !r.errors.is_empty()))
    }

    /// The state of the syncs: a line of its own under the toolbar, so that it is not pushed out
    /// of the bar by the search field at the default width with the right sidebar open (#957).
    fn sync_line(&mut self, ui: &mut Ui, cfg: &Config) {
        ui.add_space(10.0);
        let mut errs: Vec<String> = vec![];
        let mut added = 0;
        for r in self.syncs.values().filter(|r| !r.running()) {
            errs.extend(r.errors.iter().cloned());
            if let Some(s) = &r.finished {
                added += s.messages_added;
                for e in &s.errors {
                    if !errs.contains(e) {
                        errs.push(e.clone());
                    }
                }
            }
        }
        if let Some((t, why)) = self.orphaned_text(cfg) {
            ui.label(muted(t)).on_hover_text(why);
        }
        if let Some(t) = self.pending_text(cfg) {
            let why = self.offline.values().next().cloned();
            let l = ui.label(muted(t));
            if let Some(w) = why {
                l.on_hover_text(format!("The server could not be reached: {w}"));
            }
        }
        if let Some(t) = self.status(cfg) {
            ui.label(muted(t));
        } else if !errs.is_empty() {
            let first = errs.first().cloned().unwrap_or_default();
            let short = if first.contains(NO_PASSWORD) {
                "No password for the account".to_string()
            } else if crate::mail::oauth::needs_sign_in(&first) {
                "sign-in expired: open the account settings and sign in again".to_string()
            } else {
                first.chars().take(90).collect()
            };
            ui.label(RichText::new(format!("Sync problem: {short}")).color(theme::palette().link_missing)).on_hover_text(errs.join("\n"));
        } else if self.syncs.values().any(|r| r.finished.as_ref().is_some_and(|s| s.cancelled)) {
            ui.label(muted(format!("Sync stopped · {added} new so far; the next sync goes on from there")));
        } else if self.syncs.values().any(|r| r.finished.is_some()) {
            ui.label(muted(format!("Synced · {added} new")));
        }
    }

    fn password_strip(&mut self, ui: &mut Ui, cfg: &Config, rects: &mut Vec<(String, Rect)>) {
        let Some(name) = self.prompt.as_ref().map(|p| cfg.mail_accounts.iter().find(|a| a.id == p.account).map(|a| if a.name.is_empty() { a.host.clone() } else { a.name.clone() }).unwrap_or_else(|| p.account.clone())) else { return };
        ui.add_space(10.0);
        ui.label(format!("Password for {name} (kept in memory until you quit):"));
        let mut go = false;
        if let Some(p) = self.prompt.as_mut() {
            let r = crate::secrets::password_edit(ui, &mut p.text, "", 200.0);
            rec(rects, "mail:password", &r);
            if std::mem::take(&mut p.focus) {
                r.request_focus();
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                go = true;
            }
        }
        let ok = ui.button("Use it");
        rec(rects, "mail:password-ok", &ok);
        if ok.clicked() || go {
            self.give_password(cfg);
        }
        if ui.button("Not now").clicked() {
            self.prompt = None;
        }
    }

    fn search_edited_pending(&self) -> bool {
        !self.query.trim().is_empty() && self.results.is_none() && self.search_error.is_none() && !self.searching
    }

    // ------------------------------------------------------------ the panes

    fn panes(&mut self, ui: &mut Ui, cfg: &Config, body: Rect, actions: &mut Vec<MailAction>, rects: &mut Vec<(String, Rect)>) {
        rects.push(("mail:body".into(), body));
        if body.width() >= PANES_MIN_W {
            self.kbd.scrolled_to = None;
            self.pane_strip(ui, cfg, body, body, actions, rects);
        } else {
            // narrower than the three minimums: no pane gives way, the strip of panes scrolls sideways (MAIL-225)
            ui.scope_builder(UiBuilder::new().max_rect(body), |ui| {
                egui::ScrollArea::horizontal().id_salt("mail-panes").auto_shrink([false, false]).show(ui, |ui| {
                    let (strip, _) = ui.allocate_exact_size(Vec2::new(PANES_MIN_W, ui.available_height()), Sense::hover());
                    self.pane_strip(ui, cfg, body, strip, actions, rects);
                });
            });
        }
        ui.painter().line_segment([body.left_top(), body.right_top()], Stroke::new(1.0, theme::palette().border));
    }

    /// The three panes side by side in `strip` (as wide as the body, or `PANES_MIN_W` when that is
    /// wider); `body` is the part of it that is on screen.
    fn pane_strip(&mut self, ui: &mut Ui, cfg: &Config, body: Rect, strip: Rect, actions: &mut Vec<MailAction>, rects: &mut Vec<(String, Rect)>) {
        let w = strip.width();
        let left_w = (w * 0.19).clamp(FOLDERS_MIN_W, 260.0);
        let mid_w = (w * 0.36).clamp(300.0, 540.0).min(w - left_w - DETAIL_MIN_W).max(LIST_MIN_W);
        let left = Rect::from_min_size(strip.min, Vec2::new(left_w, strip.height()));
        let mid = Rect::from_min_size(Pos2::new(left.max.x, strip.min.y), Vec2::new(mid_w, strip.height()));
        let right = Rect::from_min_max(Pos2::new(mid.max.x, strip.min.y), strip.max);
        let panes = [("folders", Pane::Folders, left), ("list", Pane::List, mid), ("message", Pane::Message, right)];
        ui.painter().rect_filled(left, 0, theme::palette().bg_secondary);
        ui.painter().line_segment([Pos2::new(left.max.x, left.min.y), Pos2::new(left.max.x, left.max.y)], Stroke::new(1.0, theme::palette().border));
        ui.painter().line_segment([Pos2::new(mid.max.x, mid.min.y), Pos2::new(mid.max.x, mid.max.y)], Stroke::new(1.0, theme::palette().border));
        // a click into a pane gives it the keyboard (choosing a folder then hands it on to the list)
        if let Some(at) = ui.input(|i| i.pointer.primary_pressed().then(|| i.pointer.press_origin()).flatten()).filter(|at| !self.dialog && body.contains(*at)) {
            for (_, pane, r) in panes {
                if r.contains(at) {
                    self.pane = pane;
                }
            }
        }
        // the pane that has the keyboard is brought into view when the keyboard moves (MAIL-225)
        if strip.width() > body.width() && self.kbd.scrolled_to != Some(self.pane) {
            self.kbd.scrolled_to = Some(self.pane);
            if let Some((_, _, r)) = panes.iter().find(|p| p.1 == self.pane) {
                ui.scroll_to_rect(*r, None);
            }
        }
        ui.scope_builder(UiBuilder::new().max_rect(left.shrink2(Vec2::new(8.0, 6.0))), |ui| {
            ui.set_clip_rect(left.intersect(ui.clip_rect()));
            self.folder_pane(ui, cfg, actions, rects);
        });
        ui.scope_builder(UiBuilder::new().max_rect(mid.shrink2(Vec2::new(0.0, 4.0))), |ui| {
            ui.set_clip_rect(mid.intersect(ui.clip_rect()));
            self.list_pane(ui, cfg, actions, rects);
        });
        ui.scope_builder(UiBuilder::new().max_rect(right.shrink2(Vec2::new(14.0, 8.0))), |ui| {
            ui.set_clip_rect(right.intersect(ui.clip_rect()));
            self.reading_pane(ui, cfg, actions, rects);
        });
        for (key, pane, r) in panes {
            rects.push((format!("mail:pane:{key}"), r));
            // the pane that has the keyboard is framed in the accent colour (MAIL-062)
            if self.pane == pane && !self.away {
                ui.painter().rect_stroke(r.shrink(1.0), 0, Stroke::new(2.0, theme::palette().accent), egui::StrokeKind::Inside);
                rects.push(("mail:focus".into(), r));
            }
        }
    }

    fn folder_pane(&mut self, ui: &mut Ui, cfg: &Config, actions: &mut Vec<MailAction>, rects: &mut Vec<(String, Rect)>) {
        let mut chosen: Option<i64> = None;
        let mut chosen_local: Option<LocalView> = None;
        egui::ScrollArea::vertical().id_salt("mail-folders").auto_shrink([false, false]).show(ui, |ui| {
            for a in &cfg.mail_accounts {
                let title = if a.name.is_empty() { a.host.clone() } else { a.name.clone() };
                // a syncing account says so, with its own Cancel (JOB-021)
                crate::busy::ui::status(ui, &self.busy, &MAIL_SYNC.with(&a.id));
                crate::busy::ui::status(ui, &self.busy, &MAIL_SEND.with(&a.id));
                crate::busy::ui::status(ui, &self.busy, &MAIL_SIGNIN.with(&a.id));
                let folders = self.account_folders(&a.id);
                egui::CollapsingHeader::new(RichText::new(title).color(theme::palette().text_strong)).id_salt(("mail-account", a.id.clone())).default_open(true).show_pointer(ui, |ui| {
                    if folders.is_empty() {
                        ui.label(muted("No folders yet. Press Sync, or “Test connection” in the account settings."));
                    }
                    for f in &folders {
                        let (total, unread) = self.counts.get(&f.id).copied().unwrap_or((0, 0));
                        let label = self.tree_entry(f).1;
                        let text = if unread > 0 { RichText::new(format!("{label}  ({unread})")).bold().color(theme::palette().text_strong) } else { RichText::new(label).color(theme::palette().text) };
                        let (depth, _) = self.tree_entry(f);
                        ui.horizontal(|ui| {
                            ui.add_space(depth as f32 * 12.0);
                            let r = ui.selectable_label(self.local_view.is_none() && self.folder == Some(f.id), text);
                            rec(rects, format!("mail:folder:{}", f.id), &r);
                            let kind = crate::mail::imap_sync::kind_of(f);
                            let tip = match kind {
                                FolderKind::Trash | FolderKind::Junk => "Never synced automatically: the list is loaded when you open it, and a message when you open that.",
                                FolderKind::All if !f.sync_enabled => "Never synced automatically (it would copy every message again): loaded when you open it.",
                                _ if !f.sync_enabled => "Not synced (see the account settings).",
                                _ => "",
                            };
                            let r = if tip.is_empty() { r } else { r.on_hover_text(tip) };
                            let _ = total;
                            if r.clicked() {
                                chosen = Some(f.id);
                            }
                        });
                    }
                    // what is being written and what waits to be sent (MAIL-151)
                    self.local_entries(ui, &a.id, rects, &mut chosen_local);
                });
            }
            // accounts that dropped out of the settings keep their drafts and unsent mails: shown here, nothing is sent from them (MAIL-255)
            for a in self.away_accounts() {
                egui::CollapsingHeader::new(RichText::new(format!("Not in the settings: {}", a.title)).color(theme::palette().text_strong)).id_salt(("mail-away", a.id.clone())).default_open(true).show_pointer(ui, |ui| {
                    ui.label(muted("This account is not in Shale's settings. Its drafts and unsent mails stay here; nothing is sent from it."));
                    self.local_entries(ui, &a.id, rects, &mut chosen_local);
                });
            }
            if cfg.mail_accounts.is_empty() {
                ui.add_space(8.0);
                let r = ui.button("Add an account…");
                rec(rects, "mail:add-account", &r);
                if r.clicked() {
                    actions.push(MailAction::OpenAccounts);
                }
            }
        });
        let chosen_local_set = chosen_local.is_some();
        if let Some(id) = chosen {
            self.select_folder(cfg, id);
        }
        if let Some(v) = chosen_local {
            self.select_local(v);
        }
        if chosen.is_some() || chosen_local_set {
            self.pane = Pane::List;
        }
    }

    /// The entries Drafts and Outbox of one account, with their counts (MAIL-151): the same drawing for an account of the settings and for one that is not (MAIL-255).
    fn local_entries(&self, ui: &mut Ui, id: &str, rects: &mut Vec<(String, Rect)>, chosen_local: &mut Option<LocalView>) {
        let drafts = self.drafts_count(id);
        let out = self.outbox_count(id);
        // an entry that cannot be read counts in the number and colours the row (#1516)
        let attention = crate::mail::compose_ui::attention(&self.local_items, id) || self.damage_line("outbox", id).is_some();
        let damaged_drafts = self.damage_line("drafts", id).is_some();
        for (key, label, view, n, warn) in [("drafts", "Drafts", LocalView::Drafts(id.to_string()), drafts, damaged_drafts), ("outbox", "Outbox", LocalView::Outbox(id.to_string()), out, attention)] {
            let text = if n > 0 { format!("{label}  ({n})") } else { label.to_string() };
            let rt = if warn {
                RichText::new(text).color(theme::palette().link_missing).bold()
            } else if n > 0 {
                RichText::new(text).bold().color(theme::palette().text_strong)
            } else {
                RichText::new(text).color(theme::palette().muted)
            };
            let r = ui.selectable_label(self.local_view.as_ref() == Some(&view), rt);
            let r = if self.damage_line(key, id).is_some() { r.on_hover_text("Something here cannot be read. It is counted in the number; open the list to see where it is.") } else { r };
            rec(rects, format!("mail:{key}:{id}"), &r);
            if r.clicked() {
                *chosen_local = Some(view);
            }
        }
    }

    /// What is going on with a folder that is not synced: loading, the error, the refresh button (MAIL-056).
    fn listing_status(&mut self, ui: &mut Ui, cfg: &Config, rects: &mut Vec<(String, Rect)>) {
        let load_tip = self.tip("Load the list of this folder from the server", KeyAction::MAIL_LOAD);
        if let (None, Some(id)) = (&self.results, self.folder) {
            let row = self.folder_row(id).cloned();
            match self.paging.listings.get(&id) {
                Some(ListingState::Loading) => {
                    ui.horizontal(|ui| {
                        ui.add_space(10.0);
                        ui.label(muted("Loading the list from the server…"));
                    });
                }
                Some(ListingState::Failed(e)) => {
                    let e = e.clone();
                    ui.horizontal_wrapped(|ui| {
                        ui.add_space(10.0);
                        ui.label(RichText::new(format!("Could not load the list: {e}")).color(theme::palette().link_missing));
                        let r = ui.small_button("Try again");
                        rec(rects, "mail:retry-list", &r);
                        if r.on_hover_text(load_tip.as_str()).clicked() {
                            self.list_on_demand(cfg, id, true);
                        }
                    });
                }
                Some(ListingState::Done(n)) => {
                    let n = *n;
                    ui.horizontal(|ui| {
                        ui.add_space(10.0);
                        ui.label(muted(format!("Not synced automatically: the list comes from the server when you open the folder ({n} new).")));
                        let r = ui.small_button("Refresh");
                        rec(rects, "mail:refresh-list", &r);
                        if r.on_hover_text(load_tip.as_str()).clicked() {
                            self.list_on_demand(cfg, id, true);
                        }
                    });
                }
                None => {
                    if row.as_ref().is_some_and(|f| !f.sync_enabled && crate::mail::imap_sync::kind_of(f) == FolderKind::Normal) {
                        ui.horizontal(|ui| {
                            ui.add_space(10.0);
                            ui.label(muted("This folder is not synced; tick it in the account settings to fetch it."));
                        });
                    }
                }
            }
        }
    }

    fn list_pane(&mut self, ui: &mut Ui, cfg: &Config, actions: &mut Vec<MailAction>, rects: &mut Vec<(String, Rect)>) {
        if self.local_view.is_some() {
            let mut out = LocalOut::default();
            self.local_list(ui, crate::time::now(), rects, &mut out);
            self.apply_local_out(out);
            return;
        }
        let title = match (&self.results, self.folder.and_then(|f| self.folder_row(f))) {
            (Some(r), _) => format!("{} result{}{}", r.len(), if r.len() == 1 { "" } else { "s" }, if self.paging.hits.more { " (the newest; more below)" } else { "" }),
            (None, Some(f)) => format!("{}  ·  {} message{}", folder_label(f), self.total, if self.total == 1 { "" } else { "s" }),
            (None, None) => "Choose a folder".to_string(),
        };
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            ui.label(RichText::new(title).color(theme::palette().muted));
        });
        self.listing_status(ui, cfg, rects);
        if !self.marked.is_empty() {
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                let n = self.marked.len();
                let r = ui.button(format!("Import {n} to vault"));
                rec(rects, "mail:import-marked", &r);
                if r.on_hover_text(self.tip("Make notes of the marked mails in the Import dialog", KeyAction::MAIL_IMPORT)).clicked() {
                    actions.push(MailAction::Import(self.marked.values().cloned().collect()));
                }
                if ui.small_button("Clear marks").clicked() {
                    self.marked.clear();
                }
            });
            let marked: Vec<MessageSummary> = self.marked.values().cloned().collect();
            let mut act = None;
            ui.horizontal_wrapped(|ui| {
                ui.add_space(10.0);
                let read = if marked.iter().all(|m| m.is_seen()) { "Mark unread" } else { "Mark read" };
                let flag = if marked.iter().all(|m| m.is_flagged()) { "Unflag" } else { "Flag" };
                let del = if marked.iter().all(|m| self.in_trash(m)) { "Delete forever…" } else { "Delete" };
                let mut entries = vec![
                    ("mail:marked-read", read, Act::Read, KeyAction::MAIL_READ),
                    ("mail:marked-flag", flag, Act::Flag, KeyAction::MAIL_FLAG),
                    ("mail:marked-move", "Move…", Act::Move, KeyAction::MAIL_MOVE),
                    ("mail:marked-delete", del, Act::Delete, KeyAction::MAIL_DELETE),
                ];
                if marked.iter().any(crate::mail::ops::local_deletable) {
                    entries.push(("mail:marked-delete-local", "Delete local copy…", Act::DeleteLocal, KeyAction::MAIL_DELETE_LOCAL));
                }
                for (key, label, a, k) in entries {
                    let r = ui.small_button(label);
                    rec(rects, key, &r);
                    if r.on_hover_text(self.tip(label.trim_end_matches('…'), k)).clicked() {
                        act = Some(a);
                    }
                }
            });
            if let Some(a) = act {
                self.run_act(cfg, a, marked);
            }
        }
        ui.add_space(2.0);
        // the last line of a list that has more (MAIL-258, MAIL-260); a key on the last row asks too
        let older = self.tail_rest() != Rest::Unknown || self.unread_count() > 0;
        if std::mem::take(&mut self.paging.wanted) {
            self.load_tail(cfg);
        }
        if self.list_len() == 0 && !older {
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                let t = if self.results.is_some() {
                    "Nothing found."
                } else if self.folder.is_some() {
                    "No messages here."
                } else {
                    ""
                };
                ui.label(muted(t));
            });
            return;
        }
        let n = self.list_len();
        // keep the cursor row on screen when a key moved it
        let mut area = egui::ScrollArea::vertical().id_salt("mail-list").auto_shrink([false, false]);
        if std::mem::take(&mut self.paging.shifted) {
            area = area.vertical_scroll_offset(self.paging.offset);
        }
        if std::mem::take(&mut self.scroll_to_cursor) {
            if let Some(c) = self.cursor {
                let vis = self.visible.clone();
                if vis.is_empty() || c <= vis.start {
                    area = area.vertical_scroll_offset(c as f32 * row_h());
                } else if c + 1 >= vis.end {
                    area = area.vertical_scroll_offset(((c + 1) as f32 * row_h() - self.list_h).max(0.0));
                }
            }
        }
        let mut clicked: Option<(usize, bool)> = None;
        let mut menu_at: Option<(usize, Pos2)> = None;
        let now = crate::time::now();
        ui.spacing_mut().item_spacing.y = 0.0;
        let out = area.show_rows(ui, row_h(), n + usize::from(older), |ui, range| {
            let range = range.start.min(n)..range.end.min(n);
            let last = range.end == n;
            self.ensure_rows(range.clone());
            for i in range.clone() {
                let Some(m) = self.row(i).cloned() else {
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h()), Sense::hover());
                    continue;
                };
                let r = self.paint_row(ui, i, &m, now, rects);
                rec(rects, format!("mail:row:{i}"), &r);
                self.tab_focus(ui, &r, "mail:row-focus", i, rects);
                if r.clicked() {
                    clicked = Some((i, ui.input(|i| i.modifiers.command)));
                }
                if r.secondary_clicked() {
                    menu_at = Some((i, ui.input(|i| i.pointer.interact_pos()).unwrap_or(r.rect.center())));
                }
            }
            if last && older {
                self.older_line(ui, cfg, n, rects);
            }
            range
        });
        self.paging.offset = out.state.clamped_offset().y;
        self.visible = out.inner;
        self.list_h = out.inner_rect.height();
        if let Some((i, at)) = menu_at {
            self.open_menu_at(MenuTarget::Message(i), at);
        }
        if let Some((i, toggle)) = clicked {
            self.cursor = Some(i);
            if let Some(m) = self.row(i).cloned() {
                if toggle {
                    self.toggle_mark(&m);
                } else {
                    self.open_message(m);
                }
            }
        }
    }

    /// What a button, key or menu entry asks for, on these messages.
    pub(crate) fn run_act(&mut self, cfg: &Config, a: Act, t: Vec<MessageSummary>) {
        match a {
            Act::Read => self.toggle_read_on(cfg, t),
            Act::Flag => self.toggle_flag_on(cfg, t),
            Act::Move => self.open_mover_on(t),
            Act::Delete => self.delete_on(cfg, t),
            Act::DeleteLocal => self.delete_local_on(t),
        }
    }

    fn paint_row(&self, ui: &mut Ui, i: usize, m: &MessageSummary, now: i64, rects: &mut Vec<(String, Rect)>) -> egui::Response {
        let state = RowState { cursor: self.cursor == Some(i), opened: self.open.as_ref().is_some_and(|o| o.msg.id == m.id), marked: self.marked.contains_key(&m.id), folder_prefix: self.results.is_some() && self.search_all };
        paint_message_row(ui, i, m, state, now, rects)
    }

    fn reading_pane(&mut self, ui: &mut Ui, cfg: &Config, actions: &mut Vec<MailAction>, rects: &mut Vec<(String, Rect)>) {
        if self.local_view.is_some() || self.open.is_none() {
            self.release_att_audio();
        }
        match &self.local_view {
            Some(LocalView::Outbox(_)) => {
                let mut out = LocalOut::default();
                self.outbox_detail(ui, crate::time::now(), rects, &mut out);
                self.apply_local_out(out);
                return;
            }
            Some(LocalView::Drafts(_)) => {
                ui.add_space(30.0);
                crate::text_select::label(ui, egui::Label::new(muted("Open a draft to go on writing it. Drafts are saved by themselves while you write.")));
                return;
            }
            None => {}
        }
        let Some(open) = self.open.as_ref() else {
            ui.add_space(30.0);
            crate::text_select::label(ui, egui::Label::new(muted("Select a message to read it (Enter opens the one under the cursor).")));
            return;
        };
        let msg = open.msg.clone();
        let mut load = false;
        let mut import = false;
        let mut close = false;
        let mut act: Option<Act> = None;
        let targets: Vec<MessageSummary> = if self.marked.is_empty() { vec![msg.clone()] } else { self.marked.values().cloned().collect() };
        let mut open_att: Option<usize> = None;
        let mut save_att: Option<usize> = None;
        let mut answer: Option<Kind> = None;
        let mut strip = StripOut::default();
        let sel_att = self.att_sel;
        // the audio attachments are played from private temp copies; nothing plays by itself (MAIL-240)
        let audio = self.att_audio_files();
        let scroll = std::mem::take(&mut self.read_scroll);
        // the open message is one thing that Select all and the menu are about (TXT-011)
        let region = egui::Id::unique(("mail-text", &msg.account, &msg.folder, msg.uid));
        let read = egui::ScrollArea::vertical().id_salt("mail-read").auto_shrink([false, false]).show(ui, |ui| {
            crate::text_select::region(ui, region, |ui| {
                if scroll != 0.0 {
                    ui.scroll_with_delta(Vec2::new(0.0, -scroll));
                }
                crate::text_select::label(ui, egui::Label::new(RichText::new(if msg.subject.trim().is_empty() { "(no subject)" } else { msg.subject.as_str() }).heading().color(theme::palette().text_strong)));
                ui.add_space(4.0);
                let (from, to, cc, date) = match &self.open.as_ref().map(|o| &o.body) {
                    Some(Body::Ready(l)) if !l.mail.from.is_empty() || !l.mail.to.is_empty() => (l.mail.from.clone(), l.mail.to.clone(), l.mail.cc.clone(), l.mail.date.map(crate::time::full_date).unwrap_or_else(|| l.mail.date_raw.clone())),
                    _ => (msg.from.clone(), msg.to.clone(), msg.cc.clone(), msg.date.map(crate::time::full_date).unwrap_or_default()),
                };
                people_line(ui, "From", &from);
                people_line(ui, "To", &to);
                people_line(ui, "Cc", &cc);
                head_line(ui, "Date", &date);
                head_line(ui, "Folder", &format!("{} ({})", folder_label_of(&msg.folder), cfg.mail_accounts.iter().find(|a| a.id == msg.account).map(|a| a.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| msg.account.clone())));
                ui.add_space(6.0);
                (import, close, answer) = self.answer_buttons(ui, &msg, rects);
                act = self.action_buttons(ui, &msg, &targets, rects);
                if msg.gone_on_server {
                    ui.add_space(4.0);
                    crate::text_select::label(ui, egui::Label::new(RichText::new("This mail was deleted on the server. This is the copy Shale kept.").color(theme::palette().link_missing)));
                    let n = if self.marked.is_empty() { String::new() } else { format!(" {}", self.marked.len()) };
                    let r = ui.add_enabled(crate::mail::ops::local_deletable(&msg) || !self.marked.is_empty(), egui::Button::new(format!("Delete{n} local copy…")));
                    rec(rects, "mail:delete-local", &r);
                    if r.on_hover_text(self.tip("Remove this copy from Shale after you confirm; the server and notes imported from it are not touched", KeyAction::MAIL_DELETE_LOCAL)).clicked() {
                        act = Some(Act::DeleteLocal);
                    }
                }
                ui.separator();
                match &self.open.as_ref().map(|o| &o.body) {
                    Some(Body::Loading) => {
                        crate::text_select::label(ui, egui::Label::new(muted("Reading the message…")));
                    }
                    Some(Body::Fetching) => {
                        crate::text_select::label(ui, egui::Label::new(muted("Downloading the message from the server…")));
                    }
                    Some(Body::Failed(e)) => {
                        crate::text_select::label(ui, egui::Label::new(RichText::new(e.as_str()).color(theme::palette().link_missing)));
                        if e.contains(NO_PASSWORD) {
                            crate::text_select::label(ui, egui::Label::new(muted("Type the password above, or save one in the account settings.")));
                        } else if crate::mail::oauth::needs_sign_in(e) {
                            crate::text_select::label(ui, egui::Label::new(muted("Open the account settings and sign in again.")));
                        }
                    }
                    Some(Body::NeedsDownload) | Some(Body::TooLarge) => {
                        let why = if matches!(self.open.as_ref().map(|o| &o.body), Some(Body::TooLarge)) {
                            format!("This message is {} and over the limit of {}, so it was not downloaded with the others.", size_text(msg.size), size_text(self.opts.limits.max_message))
                        } else {
                            "Only the headers of this message are here: mail in Trash and Junk is not synced, a message is downloaded when you open it.".to_string()
                        };
                        crate::text_select::label(ui, egui::Label::new(muted(why)));
                        ui.add_space(6.0);
                        let r = ui.button("Load this message");
                        rec(rects, "mail:load", &r);
                        if r.on_hover_text(self.tip("Download this message from the server", KeyAction::MAIL_LOAD)).clicked() {
                            load = true;
                        }
                    }
                    Some(Body::Ready(l)) => {
                        let l = l.clone();
                        security_strip(ui, &l.security, rects, &mut strip);
                        if !l.mail.attachments.is_empty() {
                            crate::text_select::label(ui, egui::Label::new(muted(format!("{} attachment{}", l.mail.attachments.len(), if l.mail.attachments.len() == 1 { "" } else { "s" }))));
                            for (i, a) in l.mail.attachments.iter().enumerate() {
                                ui.horizontal_wrapped(|ui| {
                                    // the attachment the keys o and Shift+O work on (MAIL-065)
                                    // the name as the system reads it: no invisible or direction-changing characters (SEC-034)
                                    let visible = crate::opener::clean_name(&a.name);
                                    let name = if visible.is_empty() { "(unnamed)" } else { visible.as_str() };
                                    if i == sel_att {
                                        crate::text_select::label(ui, egui::Label::new(RichText::new(format!("▸ {name}")).color(theme::palette().accent).strong()));
                                    } else {
                                        crate::text_select::label(ui, egui::Label::new(RichText::new(name).color(theme::palette().text)));
                                    }
                                    crate::text_select::label(ui, egui::Label::new(muted(size_text(a.data.len() as u64))));
                                    let o = ui.small_button("Open");
                                    rec(rects, format!("mail:att-open:{i}"), &o);
                                    if o.on_hover_text(self.tip("Open a temporary copy with the default program", KeyAction::MAIL_ATT_OPEN)).clicked() {
                                        open_att = Some(i);
                                    }
                                    let s = ui.small_button("Save to vault");
                                    rec(rects, format!("mail:att-save:{i}"), &s);
                                    if s.on_hover_text(self.tip("Save the attachment into the vault", KeyAction::MAIL_ATT_SAVE)).clicked() {
                                        save_att = Some(i);
                                    }
                                });
                                // a sound gets the player of the notes (MEDIA-001), under its row (MAIL-240)
                                if let Some(Some(file)) = audio.get(i) {
                                    let card = crate::media::widget::show(ui, &self.media, file, file, None);
                                    rec(rects, format!("mail:att-player:{i}"), &card);
                                }
                            }
                            ui.separator();
                        }
                        body_text(ui, &l.shown, l.cut);
                    }
                    None => {}
                }
            })
        });
        self.read_offset = read.state.clamped_offset().y;
        if std::mem::take(&mut self.att_open) {
            open_att = Some(self.att_sel);
        }
        if std::mem::take(&mut self.att_save) {
            save_att = Some(self.att_sel);
        }
        if strip.cancel {
            self.cancel_crypto();
        }
        if strip.settings {
            actions.push(MailAction::OpenAccounts);
        }
        if let Some(k) = answer {
            self.start_reply(k);
        }
        if load {
            self.load_message(cfg, &msg);
        }
        if let Some(a) = act {
            self.run_act(cfg, a, targets);
        }
        if import {
            let t = self.import_targets();
            if !t.is_empty() {
                actions.push(MailAction::Import(t));
            }
        }
        if close {
            self.close_message();
        }
        if let Some(Body::Ready(l)) = self.open.as_ref().map(|o| &o.body) {
            if let Some(i) = open_att {
                if let Some(a) = l.mail.attachments.get(i) {
                    match crate::opener::judge_attachment(&a.name, &a.data) {
                        // a type that is no document or media type is opened only after the person says yes
                        crate::opener::Opening::Ask(question) => self.open_ask = Some(OpenAsk { name: a.name.clone(), data: a.data.clone(), question }),
                        _ => {
                            if let Err(e) = crate::opener::open_temp_copy(&a.name, &a.data) {
                                actions.push(MailAction::Toast(e));
                            }
                        }
                    }
                }
            }
            if let Some(index) = save_att {
                actions.push(MailAction::SaveAttachment { loaded: l.clone(), index });
            }
        }
    }

    /// Import to vault, Close and the answers of the open mail (MAIL-229): whether Import and Close
    /// were clicked, and the answer.
    fn answer_buttons(&self, ui: &mut Ui, msg: &MessageSummary, rects: &mut Vec<(String, Rect)>) -> (bool, bool, Option<Kind>) {
        let (mut import, mut close, mut answer) = (false, false, None);
        ui.horizontal_wrapped(|ui| {
            let can = msg.state == STATE_FULL;
            let r = ui.add_enabled(can || !self.marked.is_empty(), egui::Button::new("Import to vault"));
            self.button_badge(ui, &r, KeyAction::MAIL_BTN_IMPORT);
            rec(rects, "mail:import", &r);
            let r = if can {
                r.on_hover_text(self.tip("Make a note of this mail (or of the marked ones) in the Import dialog; nothing is written until you press Import there", KeyAction::MAIL_IMPORT))
            } else {
                r.on_disabled_hover_text("Load the message first: it was not downloaded")
            };
            import = r.clicked();
            let r = ui.button("Close");
            self.button_badge(ui, &r, KeyAction::MAIL_BTN_CLOSE);
            close = r.clicked();
            // answering needs the message text (MAIL-126)
            let ready = msg.state == STATE_FULL;
            for (key, label, kind, tip, a) in [
                ("mail:reply", "Reply", Kind::Reply, self.tip("Answer the sender", KeyAction::MAIL_REPLY), KeyAction::MAIL_BTN_REPLY),
                ("mail:reply-all", "Reply all", Kind::ReplyAll, self.tip("Answer everyone", KeyAction::MAIL_REPLY_ALL), KeyAction::MAIL_BTN_REPLY_ALL),
                ("mail:forward", "Forward", Kind::Forward, self.tip("Forward with the attachments", KeyAction::MAIL_FORWARD), KeyAction::MAIL_BTN_FORWARD),
            ] {
                let r = ui.add_enabled(ready, egui::Button::new(label));
                self.button_badge(ui, &r, a);
                rec(rects, key, &r);
                let r = if ready { r.on_hover_text(tip.as_str()) } else { r.on_disabled_hover_text("Load the message first") };
                if r.clicked() {
                    answer = Some(kind);
                }
            }
        });
        (import, close, answer)
    }

    /// Mark read, Flag, Move and Delete of the open mail or the marked ones (`targets`): what was clicked.
    fn action_buttons(&self, ui: &mut Ui, msg: &MessageSummary, targets: &[MessageSummary], rects: &mut Vec<(String, Rect)>) -> Option<Act> {
        let all_read = targets.iter().all(|m| m.is_seen());
        let all_flagged = targets.iter().all(|m| m.is_flagged());
        let all_trash = targets.iter().all(|m| self.in_trash(m));
        let mut act = None;
        ui.horizontal_wrapped(|ui| {
            let n = if self.marked.is_empty() { String::new() } else { format!(" {}", self.marked.len()) };
            let live = !msg.gone_on_server;
            let why = "This mail is gone from the server";
            for (key, label, a, tip, btn) in [
                ("mail:read-toggle", if all_read { format!("Mark{n} unread") } else { format!("Mark{n} read") }, Act::Read, self.tip("Mark as read or unread on the server", KeyAction::MAIL_READ), KeyAction::MAIL_BTN_READ),
                ("mail:flag-toggle", if all_flagged { format!("Unflag{n}") } else { format!("Flag{n}") }, Act::Flag, self.tip("Set or clear the flag on the server", KeyAction::MAIL_FLAG), KeyAction::MAIL_BTN_FLAG),
                ("mail:move", format!("Move{n}…"), Act::Move, self.tip("Move to another folder: type to find it", KeyAction::MAIL_MOVE), KeyAction::MAIL_BTN_MOVE),
                (
                    "mail:delete",
                    if all_trash { format!("Delete{n} forever…") } else { format!("Delete{n}") },
                    Act::Delete,
                    self.tip(if all_trash { "Remove from Trash for good, after you confirm" } else { "Move to Trash" }, KeyAction::MAIL_DELETE),
                    KeyAction::MAIL_BTN_DELETE,
                ),
            ] {
                let r = ui.add_enabled(live, egui::Button::new(label));
                self.button_badge(ui, &r, btn);
                rec(rects, key, &r);
                let r = if live { r.on_hover_text(tip.as_str()) } else { r.on_disabled_hover_text(why) };
                if r.clicked() {
                    act = Some(a);
                }
            }
            if msg.is_flagged() {
                crate::text_select::label(ui, egui::Label::new(RichText::new("Flagged").color(theme::palette().link_missing)));
            }
            if let Some(k) = &msg.pending {
                crate::text_select::label(ui, egui::Label::new(muted(format!("{} waiting for the server", pending_word(k).trim_end_matches('…')))));
            }
        });
        act
    }

    // ------------------------------------------------------------ the folder picker and the confirmation

    /// A key of one of the small windows: read only where the keys are this view's (MAIL-061).
    fn window_key(&self, ui: &Ui, key: Key) -> bool {
        !self.kbd.elsewhere && ui.input_mut(|i| i.consume_key(Modifiers::NONE, key))
    }

    /// `m`: type to find a folder, ↑ ↓ to choose, Enter to move, Esc to leave (MAIL-110).
    fn mover_window(&mut self, ui: &mut Ui, cfg: &Config, rects: &mut Vec<(String, Rect)>) {
        if self.mover.is_none() {
            return;
        }
        let (up, down, enter, esc) = (self.window_key(ui, Key::ArrowUp), self.window_key(ui, Key::ArrowDown), self.window_key(ui, Key::Enter), self.window_key(ui, Key::Escape));
        if esc {
            self.mover = None;
            return;
        }
        let mut cands = self.mover_candidates();
        if let Some(p) = self.mover.as_mut() {
            if down && !cands.is_empty() {
                p.cursor = (p.cursor + 1).min(cands.len() - 1);
            }
            if up {
                p.cursor = p.cursor.saturating_sub(1);
            }
            p.cursor = p.cursor.min(cands.len().saturating_sub(1));
        }
        if enter {
            let at = self.mover.as_ref().map_or(0, |p| p.cursor);
            if let Some(f) = cands.get(at).cloned() {
                self.move_to(cfg, &f);
            }
            return;
        }
        let mut chosen: Option<FolderRowPick> = None;
        let mut cancel = false;
        let count = self.mover.as_ref().map_or(0, |p| p.msgs.len());
        let mut changed = false;
        let title = format!("Move {count} message{} to…", if count == 1 { "" } else { "s" });
        let resp = crate::dialog::Dialog::new("mail-mover", title).width(340.0).non_modal().show(ui.ctx(), |ui| {
            if let Some(p) = self.mover.as_mut() {
                let id = egui::Id::unique("mail-mover-field");
                let r = ui.add(egui::TextEdit::singleline(&mut p.query).id(id).hint_text("Type to find a folder (↑ ↓ Enter, Esc)").desired_width(f32::INFINITY));
                rec(rects, "mail:mover-field", &r);
                if std::mem::take(&mut p.focus) {
                    r.request_focus();
                }
                changed = r.changed();
            }
            ui.add_space(4.0);
            let at = self.mover.as_ref().map_or(0, |p| p.cursor);
            egui::ScrollArea::vertical().max_height(260.0).id_salt("mail-mover-list").show(ui, |ui| {
                if cands.is_empty() {
                    ui.label(muted("No folder of that name."));
                }
                for (k, f) in cands.iter().enumerate() {
                    let label = crate::mail::imap_client::decode_mutf7(&f.name);
                    let r = ui.selectable_label(k == at, label);
                    rec(rects, format!("mail:mover-item:{k}"), &r);
                    if r.clicked() {
                        chosen = Some(FolderRowPick(k));
                    }
                }
            });
            if ui.button("Cancel").clicked() {
                cancel = true;
            }
        });
        cancel |= resp.should_close();
        if changed {
            if let Some(p) = self.mover.as_mut() {
                p.cursor = 0;
            }
        }
        if cancel {
            self.mover = None;
        } else if let Some(FolderRowPick(k)) = chosen {
            if k < cands.len() {
                let f = cands.swap_remove(k);
                self.move_to(cfg, &f);
            }
        }
    }

    /// "Delete the local copy?": nothing happens until the button is pressed (Enter does not confirm).
    fn local_delete_window(&mut self, ui: &mut Ui, rects: &mut Vec<(String, Rect)>) {
        let Some(n) = self.local_delete.as_ref().map(|a| a.msgs.len()) else { return };
        if self.window_key(ui, Key::Escape) {
            self.local_delete = None;
            return;
        }
        let (mut yes, mut no) = (false, false);
        let title = format!("Delete the local copy of {n} message{}?", if n == 1 { "" } else { "s" });
        let resp = crate::dialog::Dialog::new("mail-local-delete", title).width(380.0).non_modal().show(ui.ctx(), |ui| {
            crate::theme::prose(
                ui,
                muted(
                    "These mails were deleted on the server. Shale removes its own copy; the files go to the folder “.trash” of its mail folder, and nothing is brought back from the server. Notes you imported from them stay as they are.",
                ),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let r = ui.button(RichText::new(format!("Delete {n} local cop{}", if n == 1 { "y" } else { "ies" })).color(theme::palette().link_missing));
                rec(rects, "mail:local-delete-confirm", &r);
                if r.clicked() {
                    yes = true;
                }
                let r = ui.button("Cancel");
                rec(rects, "mail:local-delete-cancel", &r);
                if r.clicked() {
                    no = true;
                }
            });
        });
        no |= resp.should_close();
        if yes {
            self.confirm_local_delete();
        } else if no {
            self.local_delete = None;
        }
    }

    /// "Open this attachment?": nothing opens until the button is pressed (Enter does not confirm, Esc and Cancel leave it shut, SEC-034).
    fn open_ask_window(&mut self, ui: &mut Ui, rects: &mut Vec<(String, Rect)>, actions: &mut Vec<MailAction>) {
        let Some(ask) = self.open_ask.as_ref() else { return };
        if self.window_key(ui, Key::Escape) {
            self.open_ask = None;
            return;
        }
        let (mut yes, mut no) = (false, false);
        let question = ask.question.clone();
        let resp = crate::dialog::Dialog::new("mail-open-ask", "Open this attachment?").width(400.0).non_modal().show(ui.ctx(), |ui| {
            crate::theme::prose(ui, muted(question));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let r = ui.button("Cancel");
                rec(rects, "mail:open-ask-cancel", &r);
                if r.clicked() {
                    no = true;
                }
                let r = ui.button(RichText::new("Open anyway").color(theme::palette().link_missing));
                rec(rects, "mail:open-ask-confirm", &r);
                if r.clicked() {
                    yes = true;
                }
            });
        });
        no |= resp.should_close();
        if yes {
            if let Some(ask) = self.open_ask.take() {
                if let Err(e) = crate::opener::open_temp_copy_asked(&ask.name, &ask.data) {
                    actions.push(MailAction::Toast(e));
                }
            }
        } else if no {
            self.open_ask = None;
        }
    }

    /// "Delete forever?": nothing happens until the button is pressed (Enter does not confirm).
    fn forever_window(&mut self, ui: &mut Ui, cfg: &Config, rects: &mut Vec<(String, Rect)>) {
        let Some(n) = self.forever.as_ref().map(|a| a.msgs.len()) else { return };
        if self.window_key(ui, Key::Escape) {
            self.forever = None;
            return;
        }
        let (mut yes, mut no) = (false, false);
        let title = format!("Delete {n} message{} forever?", if n == 1 { "" } else { "s" });
        let resp = crate::dialog::Dialog::new("mail-forever", title).width(380.0).non_modal().show(ui.ctx(), |ui| {
            crate::theme::prose(ui, muted("They are removed from the server and cannot be brought back from there. Shale keeps its own local copy of each, in the folder “.trash” of its mail folder."));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let r = ui.button(RichText::new(format!("Delete {n} forever")).color(theme::palette().link_missing));
                rec(rects, "mail:forever-confirm", &r);
                if r.clicked() {
                    yes = true;
                }
                let r = ui.button("Cancel");
                rec(rects, "mail:forever-cancel", &r);
                if r.clicked() {
                    no = true;
                }
            });
        });
        no |= resp.should_close();
        if yes {
            self.confirm_forever(cfg);
        } else if no {
            self.forever = None;
        }
    }
}

/// The index of the folder clicked in the picker.
struct FolderRowPick(usize);

/// A tiny paper clip, drawn with lines (the default fonts have no such symbol).
/// What the status strip asked for.
#[derive(Default)]
struct StripOut {
    cancel: bool,
    settings: bool,
}

/// The status strip above a signed or encrypted mail (MAIL-174): built from GnuPG's verdicts only, in its own widget and colours,
/// never from anything in the mail. Each line is a framed label; a body text can not be drawn in here.
/// What a message row shows besides the message itself.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RowState {
    /// the row of the cursor (the selected message)
    pub cursor: bool,
    /// the message is the open one
    pub opened: bool,
    pub marked: bool,
    /// the subject is prefixed with its folder (a search over all folders)
    pub folder_prefix: bool,
}

/// The font of the words of a message row, bold when unread (CFG-039), and whether bold has to be
/// imitated by drawing the words twice a little apart (a chosen font without a bold face).
fn row_font(size: f32, unread: bool) -> (egui::FontId, bool) {
    let mut font = crate::fonts::font(size);
    if !unread {
        return (font, false);
    }
    let bold = crate::fonts::styled(true, false);
    font.family = bold.family;
    (font, bold.fake_bold)
}

/// Draw one row of a message list; the same row is the sidebar's (LAY-030).
pub(crate) fn paint_message_row(ui: &mut Ui, i: usize, m: &MessageSummary, state: RowState, now: i64, rects: &mut Vec<(String, Rect)>) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h()), Sense::click());
    let resp = crate::clickable::ringed(ui, resp);
    let p = ui.painter_at(rect);
    let RowState { cursor, opened, marked, folder_prefix } = state;
    if cursor {
        p.rect_filled(rect, 0, theme::palette().accent.gamma_multiply(0.25));
    } else if opened {
        p.rect_filled(rect, 0, theme::palette().bg_active);
    } else if resp.hovered() {
        p.rect_filled(rect, 0, theme::palette().bg_hover);
    }
    if marked {
        p.rect_filled(Rect::from_min_size(rect.min, Vec2::new(4.0, rect.height())), 0, theme::palette().accent);
    }
    p.line_segment([Pos2::new(rect.min.x, rect.max.y), Pos2::new(rect.max.x, rect.max.y)], Stroke::new(1.0, theme::palette().border));
    let leaving = m.pending.as_deref().is_some_and(|k| k != "flags" && k != "append");
    let dim = if m.gone_on_server || leaving { 0.45 } else { 1.0 };
    let unread = !m.is_seen() && m.state != STATE_TOO_LARGE;
    let strong = |c: Color32| c.gamma_multiply(dim);
    let from = if m.from.trim().is_empty() { "(unknown sender)".to_string() } else { display_name(&m.from) };
    let date = list_date(m.date, now);
    let date_g = p.layout_no_wrap(date, theme::body_font(), strong(theme::palette().muted));
    let x0 = rect.min.x + 16.0;
    let date_x = rect.max.x - 10.0 - date_g.size().x;
    if unread {
        p.circle_filled(Pos2::new(rect.min.x + 8.0, rect.min.y + crate::fonts::px(14.0)), 3.0, theme::palette().accent);
        rects.push((format!("mail:unread:{i}"), Rect::from_center_size(Pos2::new(rect.min.x + 8.0, rect.min.y + crate::fonts::px(14.0)), Vec2::splat(8.0))));
    }
    if m.is_flagged() {
        // a small flag: a pole and a pennant
        let (x, y) = (rect.min.x + 5.0, rect.min.y + crate::fonts::px(28.0));
        let c = strong(theme::palette().link_missing);
        p.line_segment([Pos2::new(x, y), Pos2::new(x, y + 12.0)], Stroke::new(1.4, c));
        p.add(egui::Shape::convex_polygon(vec![Pos2::new(x, y), Pos2::new(x + 8.0, y + 3.0), Pos2::new(x, y + 6.0)], c, Stroke::NONE));
        rects.push((format!("mail:flag-mark:{i}"), Rect::from_min_size(Pos2::new(x - 2.0, y), Vec2::new(11.0, 12.0))));
    }
    p.galley(Pos2::new(date_x, rect.min.y + crate::fonts::px(7.0)), date_g, Color32::WHITE);
    // the person of the sender, matched by address (PPL-015): a dot before the name, and the name in the colour of the person; the row of
    // the cursor keeps the text colour of every row, so that the name reads on its accent fill (CFG-082)
    let who = crate::people::colour::views::of_first_address(&m.from);
    let who_dot = crate::people::colour::views::surface(&who);
    let who_text = if cursor { None } else { crate::people::colour::views::text(&who) };
    let name_x = if who_dot.is_some() { x0 + 11.0 } else { x0 };
    let (from_font, twice) = row_font(14.0, unread);
    let from_g = p.layout_no_wrap(from, from_font, strong(who_text.unwrap_or(if unread { theme::palette().text_strong } else { theme::palette().text })));
    let from_clip = p.with_clip_rect(Rect::from_min_max(Pos2::new(x0, rect.min.y), Pos2::new(date_x - 8.0, rect.max.y)));
    if let Some(s) = who_dot {
        let at = Pos2::new(x0 + 3.5, rect.min.y + crate::fonts::px(14.0));
        let dim_surface = |c: Color32| c.gamma_multiply(dim);
        crate::people::colour::paint::dot(
            &from_clip,
            at,
            3.5,
            match s {
                crate::people::colour::Surface::One(c) => crate::people::colour::Surface::One(dim_surface(c)),
                crate::people::colour::Surface::Split { left, right } => crate::people::colour::Surface::Split { left: dim_surface(left), right: dim_surface(right) },
            },
        );
        rects.push((format!("mail:sender-dot:{i}"), Rect::from_center_size(at, Vec2::splat(8.0))));
    }
    from_clip.galley(Pos2::new(name_x, rect.min.y + crate::fonts::px(6.0)), from_g.clone(), Color32::WHITE);
    if twice {
        from_clip.galley(Pos2::new(name_x + 0.7, rect.min.y + crate::fonts::px(6.0)), from_g, Color32::WHITE);
    }
    let mut subject = if m.subject.trim().is_empty() { "(no subject)".to_string() } else { m.subject.clone() };
    if folder_prefix {
        subject = format!("[{}] {subject}", crate::mail::ui::folder_label_of(&m.folder));
    }
    let mut right_edge = rect.max.x - 10.0;
    if m.has_attachments {
        paint_clip(&p, Pos2::new(right_edge - 6.0, rect.min.y + crate::fonts::px(33.0)), strong(theme::palette().muted));
        right_edge -= 18.0;
    }
    if m.state == STATE_HEADER || m.state == STATE_TOO_LARGE {
        let g = p.layout_no_wrap("not downloaded".into(), theme::mark_font(), strong(theme::palette().faint));
        right_edge -= g.size().x;
        p.galley(Pos2::new(right_edge, rect.min.y + crate::fonts::px(26.0)), g, Color32::WHITE);
        right_edge -= 8.0;
    }
    if let Some(kind) = &m.pending {
        let g = p.layout_no_wrap(pending_word(kind).into(), theme::mark_font(), strong(theme::palette().accent));
        right_edge -= g.size().x;
        let at = Pos2::new(right_edge, rect.min.y + crate::fonts::px(26.0));
        rects.push((format!("mail:pending-mark:{i}"), Rect::from_min_size(at, g.size())));
        p.galley(at, g, Color32::WHITE);
        right_edge -= 8.0;
    }
    let subj_g = p.layout_no_wrap(subject, row_font(14.0, unread).0, strong(if unread { theme::palette().text } else { theme::palette().muted }));
    let subj_clip = p.with_clip_rect(Rect::from_min_max(Pos2::new(x0, rect.min.y), Pos2::new(right_edge, rect.max.y)));
    subj_clip.galley(Pos2::new(x0, rect.min.y + crate::fonts::px(25.0)), subj_g.clone(), Color32::WHITE);
    if twice {
        subj_clip.galley(Pos2::new(x0 + 0.6, rect.min.y + crate::fonts::px(25.0)), subj_g, Color32::WHITE);
    }
    resp
}

/// The text of the open message, and the note below a very long one.
fn body_text(ui: &mut Ui, shown: &str, cut: bool) {
    crate::text_select::label(ui, egui::Label::new(RichText::new(shown).color(theme::palette().text)));
    if cut {
        ui.add_space(6.0);
        crate::text_select::label(ui, egui::Label::new(muted("The text is very long and is cut here. Import the mail to get all of it.")));
    }
}

fn security_strip(ui: &mut Ui, sec: &crate::mail::crypto::Security, rects: &mut Vec<(String, Rect)>, out: &mut StripOut) {
    use crate::mail::crypto::{Encryption, Level};
    if sec.is_empty() {
        return;
    }
    for (i, (level, text)) in sec.describe().into_iter().enumerate() {
        let (color, fill) = match level {
            Level::Good => (theme::palette().good, theme::palette().good_bg),
            Level::Warn => (theme::palette().warn, theme::palette().warn_bg),
            Level::Bad => (theme::palette().link_missing, theme::palette().bad_bg),
            Level::Info => (theme::palette().muted, theme::palette().bg_secondary),
        };
        let r = egui::Frame::new().fill(fill).stroke(Stroke::new(1.0, color)).corner_radius(CornerRadius::same(4)).inner_margin(egui::Margin::symmetric(8, 5)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            crate::text_select::label(ui, egui::Label::new(RichText::new(text).color(color)));
        });
        rects.push((format!("mail:sec:{i}"), r.response.rect));
        ui.add_space(3.0);
    }
    ui.horizontal(|ui| {
        if sec.working.is_some() {
            let b = ui.button("Cancel");
            rec(rects, "mail:sec:cancel", &b);
            if b.on_hover_text("Stop waiting for GnuPG (a passphrase dialog may still be open)").clicked() {
                out.cancel = true;
            }
        }
        if sec.encryption == Encryption::NeedsConsent {
            let b = ui.button("Encryption settings…");
            rec(rects, "mail:sec:settings", &b);
            if b.clicked() {
                out.settings = true;
            }
        }
    });
    ui.add_space(4.0);
}

fn paint_clip(p: &egui::Painter, c: Pos2, color: Color32) {
    let s = Stroke::new(1.2, color);
    let r = Rect::from_center_size(c, Vec2::new(7.0, 13.0));
    p.rect_stroke(r, CornerRadius::same(3), s, egui::StrokeKind::Middle);
    p.line_segment([Pos2::new(c.x, c.y - 3.0), Pos2::new(c.x, c.y + 3.0)], s);
}
