//! The chat view in the app: showing it, its title, opening a room from the sidebar, and the
//! frame's work (CHAT-101, CHAT-109).

use super::{ShaleApp, View};
use crate::chat::view::{self, Ask, TabCtx};
use crate::chat::{fake, ChatRef};
use eframe::egui::{Context, Ui};

impl ShaleApp {
    /// The chat tab on screen: `chat` is the room its view says.
    pub fn chat_view(&mut self, ui: &mut Ui, chat: Option<ChatRef>) {
        let entries = self.cfg.chat_accounts.clone();
        let font = self.fonts.area(crate::fonts::Area::Social);
        let tab = TabCtx { chat, vault: self.vault.as_ref(), account_attachments: self.cfg.chat_archive_attachments, links: self.addon_links(shale_source_protocol::Place::ViewChat) };
        for a in crate::fonts::with_area(ui, &font, |ui| view::show(ui, &mut self.chat, &entries, &tab)) {
            self.chat_ask(a);
        }
    }

    /// Do what the chat view or the sidebar's chat pane asked for.
    pub fn chat_ask(&mut self, a: Ask) {
        match a {
            Ask::Accounts => self.open_settings(super::SettingsTab::Chat),
            Ask::Open { chat, new_tab } => self.open_chat(chat, new_tab),
            Ask::Archive(req) => self.archive_request(req),
            Ask::Auto { chat, on } => self.archive_auto(&chat, on),
            Ask::Attachments { chat, value } => self.archive_attachments(&chat, value),
            Ask::Notify { chat, mode } => self.chat.set_notify_mode(&chat.account, &chat.room, mode),
            Ask::Favourite(chat, on) => self.chat.set_favourite(&chat.account, &chat.room, on),
            Ask::Search(chat) => {
                self.open_chat_room(chat, false);
                self.chat.archive.search_open = true;
                self.chat.archive.search_focus = true;
            }
            Ask::OpenFolder(rel) => self.actions.push(super::Action::RevealInFileBrowser(rel)),
            Ask::Consent { account, typed, then } => self.archive_consent(&account, &typed, then),
            Ask::OpenNote(rel) => self.actions.push(super::Action::Open { rel, new_tab: false }),
            Ask::AddonLink(click) => self.actions.push(super::Action::AddonLink(click)),
            Ask::GotoNote { path, line } => self.actions.push(super::Action::GotoHeading { rel: path, line, entry: None }),
        }
    }

    /// Do what a click of Settings → Matrix asked for, or the answer of the question before an act that ends an account (`confirmed`, CHAT-575): the one place for both, so
    /// the list of accounts, the deleting of what could not be sent and the Chat icon of the ribbon are not done twice. True when the list of accounts changed (the caller saves).
    pub(crate) fn chat_account_action(&mut self, action: crate::chat::accounts_ui::Action, confirmed: bool) -> bool {
        let added = action == crate::chat::accounts_ui::Action::AddDemo;
        let did = crate::chat::accounts_ui::act(&mut self.cfg.chat_accounts, &mut self.chat, action, confirmed);
        // the first account brings the Chat icon to the ribbon (CHAT-109)
        if added && did && self.side.layout.restore(crate::sidebar::Item::CHAT) {
            self.side.layout.store(&mut self.cfg);
        }
        did
    }

    /// Show a room: in this tab (a step in its history) or in a new tab.
    pub fn open_chat(&mut self, chat: ChatRef, new_tab: bool) {
        self.show_view(View::chat(Some(chat)), new_tab);
        self.remember_open_files();
    }

    /// Show a room of the sidebar's Chat pane: in the active tab when it is a chat tab, else in a
    /// chat tab that already shows it, else in a new tab.
    pub fn open_chat_room(&mut self, chat: ChatRef, new_tab: bool) {
        let is_chat = |t: &super::Tab| t.view.is_chat();
        let bar = &self.tabbar;
        let same = bar.tabs.iter().position(|t| t.view == View::chat(Some(chat.clone())));
        match (new_tab, same) {
            (_, Some(i)) => self.tabbar.active = i,
            (false, None) if bar.tabs.get(bar.active).is_some_and(is_chat) => self.open_chat(chat, false),
            _ => self.open_chat(chat, true),
        }
        self.remember_open_files();
    }

    /// Show a message a search found: its room as a click on the room does (this tab when it is a chat
    /// tab), then the timeline scrolls to it and highlights it; a reply opens its thread (CHAT-419).
    pub fn open_chat_message(&mut self, chat: ChatRef, event: &str, thread: Option<&str>) {
        self.open_chat_room(chat.clone(), false);
        self.chat.jump_to(&chat, event, thread);
    }

    /// The title of a chat tab: the name of its room, "Chat" while it is not known.
    pub fn chat_title(&self, chat: Option<&ChatRef>) -> String {
        chat.and_then(|c| self.chat.account(&c.account)?.rooms.get(&c.room)).map(|r| r.name.clone()).unwrap_or_else(|| "Chat".into())
    }

    /// Every frame: the accounts of the settings, and what the sources delivered; their messages
    /// are shown as toasts.
    pub fn chat_tick(&mut self, ctx: &Context) {
        self.chat.set_ctx(ctx);
        // the Matrix add-on that is not installed or is switched off is told in the settings, with a button to its page (EXT-186)
        self.chat.addon_note = matrix_note(self.addons_app.runner().down(crate::extension::chat::MATRIX));
        // the client is told how to send before an account starts, and again when a setting that decides who learns what
        // changes (CHAT-516, CHAT-517)
        let receipts = crate::chat::ReceiptMode::parse(&self.cfg.chat_read_receipts);
        self.chat.set_policy(crate::chat::SendPolicy { exclude_insecure: self.cfg.chat_exclude_insecure_devices, receipts });
        // what the Matrix client said about the accounts (CHAT-151): the list in the settings follows it
        let mut changed = false;
        for change in self.chat.pump_accounts() {
            if let crate::chat::signin_ui::Change::MediaCleared { account, result } = change {
                self.usage_matrix_cleared(&account, result);
                continue;
            }
            // a sign-out or a forget that the person asked for and the client did deletes the messages of the account that could not be sent (CHAT-565, CHAT-575).
            // "Sign in again" and an end that nobody asked for delete nothing: the messages wait for the account.
            let (did, notice) = crate::chat::accounts_ui::take_change(&mut self.cfg.chat_accounts, &mut self.chat, change);
            changed |= did;
            if let Some(n) = notice {
                self.toast(n);
            }
        }
        if changed {
            // the first account brings the Chat icon to the ribbon (CHAT-109)
            if !self.cfg.chat_accounts.is_empty() && self.side.layout.restore(crate::sidebar::Item::CHAT) {
                self.side.layout.store(&mut self.cfg);
            }
            self.save_config();
        }
        self.chat.sync_accounts(&self.cfg.chat_accounts);
        self.chat.window_focused = ctx.input(|i| i.focused);
        // what the settings say of the input box and of sending (CHAT-507 to CHAT-509, CHAT-516 to CHAT-518)
        self.chat.composer.settings = crate::chat::composer::Settings {
            send_key: crate::chat::composer::SendKey::parse(&self.cfg.chat_send_key),
            preview: self.cfg.chat_preview,
            undo_seconds: self.cfg.chat_send_undo_seconds.min(crate::chat::composer::hold::MAX_SECONDS),
            typing: self.cfg.chat_typing_notices,
            receipts,
            exclude_insecure: self.cfg.chat_exclude_insecure_devices,
        };
        // how the keymap names the keys of the bar's buttons, for their tooltips (CHAT-522)
        self.chat.composer.shortcuts = crate::chat::composer::bar::Button::ALL.into_iter().filter_map(|b| Some((b, self.keymap.hint(b.action()?)?))).collect();
        self.chat.clock = ctx.input(|i| i.time);
        self.chat_files_env();
        // a box or a room that was not drawn in the last frame ends its typing notice and its receipt timer (CHAT-517, CHAT-518)
        if !std::mem::take(&mut self.chat.typing_drawn) {
            self.chat.typing_tick(None);
        }
        if !std::mem::take(&mut self.chat.receipt_drawn) {
            self.chat.receipt_tick(None, false);
        }
        if self.chat.poll() {
            ctx.request_repaint();
        }
        // the messages whose hold is over are handed to their account (CHAT-509), after what the sources said (the room's
        // encryption is the state of the moment)
        self.chat.tick_hold();
        // the files of the boxes: the check behind the dialog, the reads after a confirmation, the files that go after their text,
        // and the progress of those on their way (CHAT-525, CHAT-528, CHAT-529)
        self.chat.tick_files();
        if !self.chat.hold.is_empty() || !self.chat.files.idle() {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        // the messages and files that wait for the add-on's answer about their ID (EXT-414): asked now and then, and settled at the limit; the frame wakes for the next
        // question or the limit and never repaints all the time
        self.chat.tick_unconfirmed();
        if let Some(after) = self.chat.unconfirmed_wake_in() {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(after.max(0.1)));
        }
        // the dialog of the file that is first in line; a note that the person wants to look at opens in a tab (CHAT-526)
        if let Some(rel) = crate::chat::composer::confirm_ui::dialog(ctx, &mut self.chat) {
            self.actions.push(super::Action::Open { rel: std::path::PathBuf::from(rel), new_tab: true });
        }
        crate::chat::composer::ui::identity_dialog(ctx, &mut self.chat);
        crate::chat::composer::edit::delete_dialog(ctx, &mut self.chat);
        // closing the window while messages are held asks first (CHAT-509); the answer closes it, or not. Texts come first (DATA-037): a close that the check of the texts
        // held in `logic` of this pass asks nothing about the messages yet; it asks when the texts are settled and the close comes again
        if ctx.input(|i| i.viewport().close_requested()) && !self.close_hold.held_now() && !self.chat.close_requested() {
            ctx.send_viewport_cmd(eframe::egui::ViewportCommand::CancelClose);
        }
        let asked = self.chat.quit == crate::chat::composer::hold::Quit::Asking;
        crate::chat::composer::ui::quit_dialog(ctx, &mut self.chat);
        if asked && self.chat.quit == crate::chat::composer::hold::Quit::No {
            // Cancel: the close that "Restart now" began is over, and a later close starts no new Shale
            self.update.cancel_restart();
        }
        // the windows of messages that wait for their account, and the question before an act that ends an account deletes them (CHAT-575)
        if let Some(removal) = crate::chat::waiting_ui::dialogs(ctx, &mut self.chat) {
            if self.chat_account_action(crate::chat::accounts_ui::action_of(&removal), true) {
                self.save_config();
            }
        }
        if matches!(self.chat.quit, crate::chat::composer::hold::Quit::Leaving(_)) {
            // the window closes when the client said that the messages are in its stored send queue, or at the latest at the deadline
            if self.chat.may_close() {
                ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Close);
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        // the verification and recovery dialogs, and an incoming request of another device (CHAT-303)
        crate::chat::trust_ui::dialogs(ctx, &mut self.chat);
        for m in std::mem::take(&mut self.chat.messages) {
            self.toast(m);
        }
        self.archive_tick(ctx);
    }

    /// What the files of the chat boxes need from the app each frame (CHAT-524 to CHAT-526): the busy registry, the vault they are
    /// read from, how its personal data is told apart, and the links of every draft resolved against the vault (a link names a
    /// file only when exactly one file of the vault has that name; with no vault open, none does).
    fn chat_files_env(&mut self) {
        use crate::chat::composer::attach;
        let private_folders: Vec<String> = crate::publish_rules::rules::private_folders(&self.vdata.settings).into_iter().map(|(dir, _)| dir).collect();
        // the chat folder is below the addons folder (ADDON-002, ADDON-039): the setting never names an old vault folder
        let archive_folder = match self.vault.as_ref().map(|v| crate::addons::source_path(&v.root, &self.vdata.settings, crate::source_folders::Source::Chat, &self.cfg.chat_archive_folder)) {
            Some(Ok(p)) => crate::vault::rel_to_string(p.as_path()),
            _ => String::new(),
        };
        self.chat.files.env = crate::chat::state::files::Env { busy: self.busy.clone(), root: self.vault.as_ref().map(|v| v.root.clone()), check: attach::CheckEnv { private_folders, archive_folder }, unsaved: self.dirty_buffers() };
        let vault = self.vault.as_ref();
        // the notes that the check of a file looks for contacts in: taken only on the frame a check is about to start (CHAT-526)
        let settings = &self.vdata.settings;
        self.chat.files.offer_contacts(|| vault.map(|v| crate::personal_data::KnownSource::of_vault(v, settings)));
        self.chat.composer.refresh_links(&|text| attach::resolve_or_refuse(vault, text));
    }

    /// `--view chat-settings`: Settings → Matrix with the made-up client (`chat::fake::DemoBackend`, CHAT-151): three
    /// accounts that come back at start (one fine, one that cannot be restored, one whose session the server ended)
    /// and a sign-in that can be tried.
    pub(crate) fn show_chat_settings_demo(&mut self) {
        self.chat = crate::chat::state::ChatState::new().with_demo_client();
        self.open_settings(super::SettingsTab::Chat);
    }

    /// `--view chat…`: the made-up account, its rooms (`chat-rooms`), a room (`chat`), or a room
    /// with a thread beside it (`chat-thread`); `chat-verify` and `chat-recovery` show the room of a device that is
    /// not verified (the recipes click "Verify this device…" and "Enter recovery key…", CHAT-301).
    pub(crate) fn show_chat_demo(&mut self, view: &str) {
        self.chat.demo_unverified = matches!(view, "chat-verify" | "chat-recovery");
        self.chat.demo_incoming = view == "chat-incoming";
        self.cfg.chat_accounts = vec![fake::entry()];
        self.chat.sync_accounts(&self.cfg.chat_accounts);
        self.side.layout.restore(crate::sidebar::Item::CHAT);
        let id = fake::entry().id;
        if view == "chat-verify" || view == "chat-recovery" {
            self.chat.open_room(&id, "!design:demo.test");
            self.show_view(View::chat(Some(ChatRef { account: id, room: "!design:demo.test".into() })), false);
            return;
        }
        if view == "chat-compose" {
            // the input box with a draft in it and its preview (CHAT-507, CHAT-531): a callout, a table, an embed and a link that is no link
            let chat = ChatRef { account: id.clone(), room: fake::DEV.into() };
            self.chat.composer.draft(&chat).text =
                "> [!note] Release\n> The plan is [[Release plan]], see ![[Plan diagram]].\n\n| Step | Who |\n|---|---|\n| Build | **Ben** |\n| Review | Carla |\n\n[not a link](javascript:alert(1))".into();
            self.show_view(View::chat(Some(chat)), false);
            return;
        }
        if view == "chat-edit" || view == "chat-delete" {
            // an own message of the room, edited in the box (CHAT-533) or asked to be deleted (CHAT-534)
            let chat = ChatRef { account: id.clone(), room: fake::DEV.into() };
            let data = fake::FakeData::demo(crate::time::now());
            let mine = data.events[fake::DEV].iter().find(|e| e.own && matches!(&e.content, crate::chat::Content::Message(m) if m.body == "Back from lunch.")).expect("an own message in the demo room");
            if view == "chat-edit" {
                self.chat.composer.begin_edit(&chat, crate::chat::composer::edit::EditOf { event: mine.event_id.clone(), original: "Back from lunch.".into() });
            } else {
                self.chat.ask_delete(&chat, &mine.event_id);
            }
            self.show_view(View::chat(Some(chat)), false);
            return;
        }
        if view == "chat-reply" || view == "chat-thread-box" {
            // a reply being written to a message of Ben's, under the room's timeline (CHAT-535), or the box of a thread's panel with a
            // reply to the thread's first answer (CHAT-536)
            let chat = ChatRef { account: id.clone(), room: fake::DEV.into() };
            let data = fake::FakeData::demo(crate::time::now());
            let said = |e: &&crate::chat::EventItem, start: &str| matches!(&e.content, crate::chat::Content::Message(m) if m.body.starts_with(start));
            let reply_of = |e: &crate::chat::EventItem| match &e.content {
                crate::chat::Content::Message(m) => crate::chat::composer::reply::ReplyOf { event: e.event_id.clone(), sender: e.sender.name.clone(), preview: crate::chat::composer::reply::first_line(&m.body) },
                _ => unreachable!("a message"),
            };
            if view == "chat-reply" {
                let plan = data.events[fake::DEV].iter().find(|e| said(e, "Release plan")).expect("the release plan in the demo room");
                self.chat.begin_reply(&crate::chat::composer::BoxRef::from(&chat), reply_of(plan));
                self.chat.composer.draft(&chat).text = "Yes, **I will review it** this afternoon.".into();
            } else {
                let first = data.events[fake::DEV].iter().find(|e| e.thread_root.as_deref() == Some(fake::THREAD_ROOT)).expect("a reply in the demo thread");
                let thread = crate::chat::composer::BoxRef::thread(&chat, fake::THREAD_ROOT);
                self.chat.begin_reply(&thread, reply_of(first));
                self.chat.composer.draft(&thread).text = "Thanks, I can also check the cache keys.".into();
                self.chat.open_room(&id, fake::DEV);
                self.chat.open_thread(&id, fake::DEV, fake::THREAD_ROOT);
            }
            self.show_view(View::chat(Some(chat)), false);
            return;
        }
        if view == "chat-emoji" {
            // the input box with a short draft; the recipe clicks the emoji button, which opens the picker (CHAT-519, CHAT-531)
            let chat = ChatRef { account: id.clone(), room: fake::DEV.into() };
            self.chat.composer.draft(&chat).text = "Shipping it today ".into();
            self.show_view(View::chat(Some(chat)), false);
            return;
        }
        if view == "chat-confirm" {
            // the question about a file (CHAT-525, CHAT-526, CHAT-531): a note with an address in it, linked in the box; the
            // dialog names the room, that it is encrypted, who receives the file and what the check found, and asks to open it first
            use crate::chat::composer::attach::{Candidate, Link, Links, Prepared, Resolved};
            let chat = ChatRef { account: id.clone(), room: fake::DEV.into() };
            let text = "Notes for the review: [[Release notes]]";
            let start = text.find("[[").unwrap_or(0);
            let cand = Candidate { rel: "Releases/Release notes.md".into(), name: "Release notes.md".into(), mime: "text/markdown".into(), size: 4300, note: true, links_out: 3 };
            let draft = self.chat.composer.draft(&chat);
            draft.text = text.into();
            draft.links = Links { text: text.into(), items: vec![Resolved { range: start..text.len(), link: Link::Attach(cand.clone()) }] };
            let finding = crate::personal_data::Finding { path: cand.rel.clone(), kind: crate::personal_data::Kind::Email, line: 12, preview: "Questions to anna.beispiel@example.org".into(), id: "email:demo".into(), stamp: 0 };
            self.chat.files.demo(&chat, cand, Prepared { size: 4300, hash: 0, findings: vec![finding], guarded: None, scanned: true, private: Default::default() });
            self.show_view(View::chat(Some(chat)), false);
            return;
        }
        if view == "chat-incoming" {
            self.show_view(View::chat(Some(ChatRef { account: id, room: fake::DEV.into() })), false);
            return;
        }
        if view == "chat-rooms" {
            self.show_view(View::chat(None), false);
            return;
        }
        if view == "chat-thread" {
            self.chat.open_room(&id, fake::DEV);
            self.chat.open_thread(&id, fake::DEV, fake::THREAD_ROOT);
        }
        self.show_view(View::chat(Some(ChatRef { account: id, room: fake::DEV.into() })), false);
    }
}

/// The note and the button for the Matrix add-on when it cannot be used (EXT-186, EXT-187): none when it can.
pub(crate) fn matrix_note(down: Option<crate::extension::app::runs::Down>) -> Option<crate::chat::state::AddonNote> {
    use crate::extension::app::runs::Down;
    let name = crate::extension::app::page::name_of(crate::extension::chat::MATRIX);
    let args = [("name", name.as_str())];
    let (note, button) = match down? {
        Down::NotInstalled => (crate::i18n::tr_args("chat-addon-missing", &args), crate::i18n::tr_args("addon-page-missing-button", &args)),
        Down::Off => (crate::i18n::tr_args("chat-addon-off", &args), crate::i18n::tr_args("addon-page-off-button", &args)),
    };
    Some(crate::chat::state::AddonNote { note, button, addon: crate::extension::chat::MATRIX.to_string() })
}

#[cfg(test)]
mod matrix_note_tests {
    use super::*;
    use crate::extension::app::runs::Down;

    // spec: EXT-186
    #[test]
    fn ext_186_the_note_names_the_missing_or_switched_off_add_on_and_has_the_button_that_opens_its_page() {
        assert_eq!(matrix_note(None), None, "nothing is shown while the add-on can be used");
        let missing = matrix_note(Some(Down::NotInstalled)).unwrap();
        assert!(missing.note.contains("not installed") && missing.note.contains("Matrix") && missing.button.contains("install"), "{missing:?}");
        assert_eq!(missing.addon, "matrix");
        let off = matrix_note(Some(Down::Off)).unwrap();
        assert!(off.note.contains("switched off") && off.button.contains("enable"), "{off:?}");
    }
}
