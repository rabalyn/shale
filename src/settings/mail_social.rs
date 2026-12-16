//! The Mail tab and the Feeds tab: the simple settings, and a button to each account dialog.

use super::anchor::anchor;
use super::Asks;
use crate::app::ShaleApp;
use crate::clickable::ComboBoxPointer;
use eframe::egui::{self, Ui};

impl ShaleApp {
    pub(super) fn mail_tab(&mut self, ui: &mut Ui, asks: &mut Asks) -> bool {
        let mut changed = false;
        anchor(ui, "mail.accounts", |ui| {
            ui.horizontal(|ui| {
                if ui.button("Mail accounts…").on_hover_text("Add IMAP accounts, sending, encryption").clicked() {
                    asks.mail = true;
                }
                crate::theme::hint(ui, format!("{} configured", self.cfg.mail_accounts.len()));
            });
        });
        crate::theme::section(ui, "Reading");
        anchor(ui, "mail.sync_minutes", |ui| {
            ui.horizontal(|ui| {
                ui.label("Fetch new mail every");
                changed |= ui.add(egui::DragValue::new(&mut self.cfg.mail_sync_minutes).range(0..=1440)).changed();
                ui.label("minutes (0: only with the Sync button)");
            });
        });
        changed |= anchor(ui, "mail.mark_read", |ui| crate::clickable::pointer(ui.checkbox(&mut self.cfg.mail_mark_read, "Opening a message marks it read on the server")).changed());
        ui.add_enabled_ui(self.cfg.mail_mark_read, |ui| {
            anchor(ui, "mail.mark_read_secs", |ui| {
                ui.horizontal(|ui| {
                    ui.label("after");
                    changed |= ui.add(egui::DragValue::new(&mut self.cfg.mail_mark_read_secs).range(0..=60)).changed();
                    ui.label("seconds (0: at once)");
                });
            });
        });
        changed
    }

    pub(super) fn social_tab(&mut self, ui: &mut Ui, asks: &mut Asks) -> bool {
        let mut changed = false;
        anchor(ui, "social.accounts", |ui| {
            ui.horizontal(|ui| {
                if ui.button("Feed accounts…").on_hover_text("Mastodon and Bluesky accounts").clicked() {
                    asks.social = true;
                }
                crate::theme::hint(ui, format!("{} configured", self.cfg.social_accounts.len()));
            });
        });
        anchor(ui, "social.check_minutes", |ui| {
            ui.horizontal(|ui| {
                ui.label("Look for new posts every");
                changed |= ui.add(egui::DragValue::new(&mut self.cfg.social_check_minutes).range(0..=1440)).changed();
                ui.label("minutes (0: never)");
            });
        });
        anchor(ui, "social.post_language", |ui| {
            ui.horizontal(|ui| {
                ui.label("Post language");
                let shown = crate::social::language::name(&self.cfg.social_post_language);
                egui::ComboBox::from_id_salt("social-post-language").selected_text(shown).show_pointer(ui, |ui| {
                    changed |= crate::clickable::pointer(ui.selectable_value(&mut self.cfg.social_post_language, String::new(), crate::social::language::name(""))).changed();
                    for (code, _) in crate::social::language::LANGUAGES {
                        changed |= crate::clickable::pointer(ui.selectable_value(&mut self.cfg.social_post_language, code.to_string(), crate::social::language::name(code))).changed();
                    }
                });
                crate::theme::hint(ui, "a new post starts with it");
            });
        });
        crate::theme::section_break(ui);
        anchor(ui, "social.index", |ui| self.post_index_settings(ui));
        changed
    }

    pub(crate) fn chat_tab(&mut self, ui: &mut Ui) -> bool {
        let mut rects = vec![];
        let mut archive = crate::chat::accounts_ui::ArchiveSettings {
            folder: self.cfg.chat_archive_folder.clone(),
            attachments: self.cfg.chat_archive_attachments,
            max_file_mb: self.cfg.chat_archive_max_file_mb,
            hold_hours: self.cfg.chat_hold_hours,
            purge_synced: self.cfg.chat_purge_synced,
            purge_waiting: self.sync.purge.waiting,
            purge_status: self.sync.purge.status.clone(),
            purge_report: self.sync.purge.report.clone(),
            questions: self.chat.archive.questions_total,
            earlier: self.sync.purge.earlier.line.clone(),
            earlier_again: self.sync.purge.earlier.again,
        };
        let before = archive.clone();
        let actions = anchor(ui, "chat.accounts", |ui| crate::chat::accounts_ui::show(ui, &self.cfg.chat_accounts, &mut self.chat, &mut archive, &mut rects));
        self.chat.rects = rects;
        let mut changed = archive != before;
        (self.cfg.chat_archive_folder, self.cfg.chat_archive_attachments, self.cfg.chat_archive_max_file_mb) = (archive.folder, archive.attachments, archive.max_file_mb);
        (self.cfg.chat_hold_hours, self.cfg.chat_purge_synced) = (archive.hold_hours, archive.purge_synced);
        // Sending (CHAT-512): the keys of the box and of what is sent from it
        let mut sending = crate::chat::accounts_ui::SendingSettings {
            send_key: self.cfg.chat_send_key.clone(),
            undo_seconds: self.cfg.chat_send_undo_seconds,
            read_receipts: self.cfg.chat_read_receipts.clone(),
            typing_notices: self.cfg.chat_typing_notices,
            exclude_insecure_devices: self.cfg.chat_exclude_insecure_devices,
            preview: self.cfg.chat_preview,
        };
        let before = sending.clone();
        let mut sending_rects = vec![];
        crate::theme::section_break(ui);
        anchor(ui, "chat.sending", |ui| crate::chat::accounts_ui::sending_section(ui, &mut sending, &mut sending_rects));
        self.chat.rects.extend(sending_rects);
        changed |= sending != before;
        (self.cfg.chat_send_key, self.cfg.chat_send_undo_seconds, self.cfg.chat_read_receipts) = (sending.send_key, sending.undo_seconds, sending.read_receipts);
        (self.cfg.chat_typing_notices, self.cfg.chat_exclude_insecure_devices, self.cfg.chat_preview) = (sending.typing_notices, sending.exclude_insecure_devices, sending.preview);
        for a in actions {
            if a == crate::chat::accounts_ui::Action::PurgeNow {
                self.sync.purge.now = true;
                continue;
            }
            if a == crate::chat::accounts_ui::Action::SearchEarlier {
                self.sync.purge.earlier.search_now = true;
                self.sync.purge.look_soon();
                continue;
            }
            if a == crate::chat::accounts_ui::Action::DismissPurgeReport {
                self.purge_dismiss_report();
                continue;
            }
            if a == crate::chat::accounts_ui::Action::ShowQuestions {
                self.chat.archive.questions_show = true;
                continue;
            }
            if let crate::chat::accounts_ui::Action::OpenAddon(id) = a {
                self.open_addon_page(&id, None);
                continue;
            }
            let added = a == crate::chat::accounts_ui::Action::AddDemo;
            let did = crate::chat::accounts_ui::apply(&mut self.cfg.chat_accounts, &mut self.chat, a);
            // the first account brings the Chat icon to the ribbon (CHAT-109)
            if added && did && self.side.layout.restore(crate::sidebar::Item::CHAT) {
                self.side.layout.store(&mut self.cfg);
            }
            changed |= did;
        }
        changed
    }
}
