//! The notice of a vault whose folder is gone or is another one now (DATA-050): one for all buffers, in the stack of the window's notices.
//! It stays until it is dismissed or the vault is there again; where another folder is at the vault's place and something is not saved it cannot be dismissed. What was dismissed or asked is kept in egui's memory: it is of no use after
//! the run.

use super::ShaleApp;
use crate::i18n::{tr, tr_args};
use crate::notice_stack::{self, Look};
use crate::theme;
use crate::vault::place;
use eframe::egui;
use std::path::{Path, PathBuf};

impl ShaleApp {
    /// Draw the notice while the last look at the folder of the open vault refused it. No look at the disk in a frame; "Open this folder
    /// again" looks once, on the person's click.
    pub(crate) fn paint_gone_notice(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let (dismissed, asked) = (egui::Id::unique("vault-gone-dismissed"), egui::Id::unique("vault-reopen-asked"));
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()).filter(|r| place::was_refused(r)) else {
            // gone once, dismissed, back and gone again: told again
            ctx.data_mut(|d| {
                d.remove::<(PathBuf, Option<bool>)>(dismissed);
                d.remove::<(PathBuf, bool)>(asked);
            });
            return;
        };
        let shown = (root.clone(), place::replaced(&root));
        // in the place of the vault is another folder, and only this notice takes it: with typing that is not saved it stays, also one that was dismissed before
        let holds = shown.1.is_some() && self.first_dirty_buffer(Path::new("")).is_some();
        if !holds && ctx.data(|d| d.get_temp::<(PathBuf, Option<bool>)>(dismissed)).as_ref() == Some(&shown) {
            return;
        }
        // (the question, and whether "Cancel" still has to get the keyboard)
        let question = ctx.data(|d| d.get_temp::<(PathBuf, bool)>(asked)).filter(|(at, _)| *at == root);
        let mut open = false;
        notice_stack::notice(&ctx, "vault-gone", Look::Error, |ui| {
            let folder = root.display().to_string();
            let words = match shown.1 {
                None => tr_args("vault-gone-notice", &[("folder", &folder)]),
                Some(false) => tr_args("vault-replaced-notice", &[("folder", &folder)]),
                Some(true) => tr_args("vault-empty-notice", &[("folder", &folder)]),
            };
            ui.label(egui::RichText::new(words).color(theme::palette().text));
            match (&question, shown.1) {
                (Some((_, focus)), Some(empty)) => {
                    ui.label(if empty { tr("vault-reopen-ask-empty") } else { tr("vault-reopen-ask") });
                    let cancel = ui.button(tr("vault-reopen-cancel"));
                    if *focus {
                        cancel.request_focus();
                        ui.ctx().data_mut(|d| d.insert_temp(asked, (root.clone(), false)));
                    }
                    if cancel.clicked() {
                        ui.ctx().data_mut(|d| d.remove::<(PathBuf, bool)>(asked));
                    }
                    open = ui.button(tr("vault-reopen-yes")).clicked();
                }
                (_, other) => {
                    if other.is_some() && ui.button(tr("vault-reopen")).clicked() {
                        ui.ctx().data_mut(|d| d.insert_temp(asked, (root.clone(), true)));
                    }
                    if !holds && ui.button(tr("vault-gone-dismiss")).clicked() {
                        ui.ctx().data_mut(|d| d.insert_temp(dismissed, shown.clone()));
                    }
                }
            }
        });
        if open {
            ctx.data_mut(|d| d.remove::<(PathBuf, bool)>(asked));
            place::note(&root);
            self.rescan.due_now();
        }
    }
}
