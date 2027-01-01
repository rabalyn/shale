//! The window's side of the messages (NOTIF-173 to NOTIF-180): saying one, painting those that show, the bell's part
//! "Messages" and what a click on a link does.

use super::{Action, ShaleApp};
use crate::i18n::{tr, tr_args};
use crate::messages::{body, Link, Message, Target};
use crate::theme;
use eframe::egui::{self, Align2, CornerRadius, Pos2, Stroke, Ui};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// A link that was clicked, and the vault of its message.
pub(crate) type Followed = (Link, Option<PathBuf>);

/// How long a message stays by the settings.
fn stay(cfg: &crate::notify::NotifyConfig) -> Option<std::time::Duration> {
    #[cfg(test)]
    if crate::ui_test_support::timers_extended() {
        return Some(std::time::Duration::from_secs(3600));
    }
    crate::messages::stay(cfg.message_seconds)
}

/// The name of the folder of a vault, as the person knows it.
fn vault_name(root: &Path) -> String {
    root.file_name().map_or_else(|| root.display().to_string(), |n| n.to_string_lossy().into_owned())
}

impl ShaleApp {
    /// Says a message that names something (NOTIF-178); [`ShaleApp::toast`] is the plain one.
    pub(crate) fn say(&mut self, message: Message) {
        self.say_from(message, crate::scheduler::now());
    }

    /// A message about the note, file or folder at `rel`: a click opens it.
    pub(crate) fn toast_note(&mut self, text: impl Into<String>, rel: PathBuf) {
        self.say(Message::new(text).open(Target::Note(rel)));
    }

    /// A message that sends the person to the settings entry `id`.
    pub(crate) fn toast_setting(&mut self, text: impl Into<String>, id: &'static str) {
        self.say(Message::new(text).open(Target::Setting(id)));
    }

    /// [`ShaleApp::say`] with the time of the message counted from `start`.
    pub(super) fn say_from(&mut self, message: Message, start: Instant) {
        let vault = self.vault.as_ref().map(|v| v.root.clone());
        let stay = stay(&self.cfg.notifications);
        self.toasts.add(message, vault, start, stay, crate::scheduler::unix_now());
        // the open list of the bell shows it, so the corner does not, now or after the list is closed (NOTIF-186)
        if self.notify.popup_open {
            self.toasts.list_only();
        }
    }

    /// Opens what a link of a message points at (NOTIF-178, NOTIF-179). Nothing is ever made for one that is gone.
    pub(crate) fn follow_message(&mut self, (link, vault): Followed, new_tab: bool) {
        let here = self.vault.as_ref().map(|v| v.root.as_path());
        if link.target.in_vault() && vault.as_deref() != here {
            let name = vault.as_deref().map(vault_name).unwrap_or_default();
            return self.toast(tr_args("message-other-vault", &[("vault", &name)]));
        }
        match link.target {
            Target::Note(rel) => {
                let meta = self.vault.as_ref().and_then(|v| std::fs::symlink_metadata(v.abs(&rel)).ok());
                match meta {
                    None => self.say_gone(&crate::vault::rel_to_string(&rel)),
                    Some(m) if m.is_dir() => self.actions.push(Action::RevealInFileBrowser(rel)),
                    Some(_) => self.actions.push(Action::Open { rel, new_tab }),
                }
            }
            Target::Exported(path) => {
                if !path.is_file() {
                    return self.say_gone(&vault_name(&path));
                }
                let docx = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("docx"));
                let opened = if docx { crate::opener::open_exported_docx(&path) } else { crate::opener::open_exported_pdf(&path) };
                if let Err(e) = opened {
                    self.toast(e);
                }
            }
            Target::Web(url) => self.actions.push(Action::OpenUrl(url)),
            Target::Setting(id) => self.open_setting(id),
            Target::Tick { rel, at, line } => self.tick_listed(&rel, at, &line),
            Target::Restore { trash_rel, orig } => {
                if self.vault.as_ref().is_some_and(|v| std::fs::symlink_metadata(v.abs(&trash_rel)).is_ok()) {
                    self.start_restore(&trash_rel, &orig, false);
                } else {
                    self.say_gone(&crate::vault::rel_to_string(&orig));
                }
            }
        }
    }

    fn say_gone(&mut self, name: &str) {
        self.toast(tr_args("message-gone", &[("name", name)]));
    }

    /// The messages in the bottom right corner, each by its real height (NOTIF-176, NOTIF-177). Answers a link that was
    /// clicked, for the caller to follow.
    pub(super) fn paint_toasts(&mut self, ui: &mut Ui) -> Option<Followed> {
        let now = crate::scheduler::now();
        self.toasts.expire(now);
        self.toasts.top = None;
        if self.toasts.is_empty() {
            return None;
        }
        let ctx = ui.ctx().clone();
        let screen = ctx.content_rect();
        let pointer = ctx.pointer_hover_pos();
        let mut bottom = screen.max.y - 40.0;
        let (mut closed, mut followed) = (None, None);
        let mut hovered = vec![];
        let mut top = None;
        for group in self.toasts.groups() {
            let (text, entry) = (group.text, group.entry);
            // the oldest wait until there is room: together they never take the whole window
            if bottom < screen.min.y + screen.height() * 0.3 {
                break;
            }
            let area = egui::Area::new(egui::Id::unique(("toast", group.first))).order(egui::Order::Tooltip).pivot(Align2::RIGHT_BOTTOM).fixed_pos(Pos2::new(screen.max.x - 16.0, bottom)).show(&ctx, |ui| {
                egui::Frame::new().fill(theme::palette().banner_notice_bg).stroke(Stroke::new(1.0, theme::palette().accent.gamma_multiply(0.6))).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::symmetric(12, 8)).show(
                    ui,
                    |ui| {
                        ui.horizontal_top(|ui| {
                            ui.vertical(|ui| {
                                ui.set_width(280.0);
                                if group.count > 1 {
                                    ui.label(format!("×{}", group.count));
                                }
                                egui::ScrollArea::vertical().id_salt(("toast-text", group.first)).max_height(screen.height() * 0.25).show(ui, |ui| {
                                    if let Some(i) = body(ui, text, &entry.links, false) {
                                        followed = entry.links.get(i).map(|l| (l.clone(), entry.vault.clone()));
                                        closed = Some(entry.id);
                                    }
                                });
                            });
                            let close = tr("message-close");
                            let cross = crate::clickable::pointer(ui.small_button("×"));
                            cross.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, close.clone()));
                            if cross.on_hover_text(close.clone()).clicked() {
                                closed = Some(entry.id);
                            }
                        });
                    },
                );
            });
            let rect = area.response.rect;
            hovered.push((entry.id, pointer.is_some_and(|p| rect.contains(p))));
            top = Some(rect.min.y);
            bottom = rect.min.y - 6.0;
        }
        self.toasts.top = top;
        for (id, on) in hovered {
            self.toasts.hold(id, on, now);
        }
        if let Some(id) = closed {
            self.toasts.close(id);
        }
        // one wake-up, when the next message ends (PERF-092)
        if let Some(wait) = self.toasts.next_end(now) {
            ctx.request_repaint_after(wait);
        }
        followed
    }

    /// The part "Messages" of the bell's window, newest first (NOTIF-173). Answers a link that was clicked.
    pub(crate) fn messages_section(&self, ui: &mut Ui) -> Option<Followed> {
        ui.label(egui::RichText::new(tr("messages-heading")).strong());
        let mut followed = None;
        if self.toasts.kept().next().is_none() {
            theme::hint(ui, tr("messages-none"));
        }
        let here = self.vault.as_ref().map(|v| v.root.as_path());
        // the rest of the window's height (NOTIF-026)
        let height = ui.available_height().max(24.0);
        egui::ScrollArea::vertical().id_salt("messages").max_height(height).min_scrolled_height(24.0).auto_shrink([false, true]).show(ui, |ui| {
            for kept in self.toasts.kept() {
                let mut line = crate::notify::when(i64::try_from(kept.time).unwrap_or(i64::MAX));
                if kept.count > 1 {
                    line = format!("{line} · ×{}", kept.count);
                }
                if let Some(other) = kept.vault.as_deref().filter(|v| Some(*v) != here) {
                    line = format!("{line} · {}", vault_name(other));
                }
                ui.label(egui::RichText::new(line).color(theme::palette().muted));
                ui.push_id(("message", kept.id), |ui| {
                    if let Some(i) = body(ui, &kept.text, &kept.links, true) {
                        followed = kept.links.get(i).map(|l| (l.clone(), kept.vault.clone()));
                    }
                });
                ui.add_space(4.0);
            }
        });
        followed
    }
}

#[cfg(test)]
mod say_tests;
