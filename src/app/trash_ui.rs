//! The Trash view (VAULT-056, VAULT-057) and the automatic emptying of the trash (VAULT-058).
//! The trash itself (what is in it, what is old) is `trash.rs`.

use super::{Modal, ShaleApp};
use crate::calendar::time;
use crate::theme;
use crate::trash::{self, Emptied, Item, View};
use crate::vault::rel_to_string;
use eframe::egui::{self, Ui};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};

/// What the automatic emptying did last: for which vault, day and setting, and the job that runs now.
#[derive(Default)]
pub(super) struct Auto {
    pub(super) checked: Option<(PathBuf, i64, u32)>,
    pub(super) job: Option<Receiver<Result<Emptied, String>>>,
}

impl ShaleApp {
    /// Open the Trash view: the items of the dated trash of the open vault (VAULT-056).
    pub(crate) fn open_trash(&mut self) {
        let Some(v) = &self.vault else { return };
        self.trash_view = View::default();
        self.trash_view.refresh(&v.root);
        self.modal = Some(Modal::Trash);
    }

    /// Draw the Trash view and do what was clicked; false: close it.
    pub(crate) fn trash_dialog(&mut self, ctx: &egui::Context) -> bool {
        let keep = self.vdata.settings.trash_empty_days;
        let today = time::today();
        let mut view = std::mem::take(&mut self.trash_view);
        view.rects.clear();
        let mut asked: Option<PathBuf> = None;
        let resp = crate::dialog::Dialog::new("trash", "Trash").width(640.0).show(ctx, |ui| {
            asked = trash_body(ui, &mut view, keep, today);
        });
        self.trash_view = view;
        if let Some(rel) = asked {
            self.restore_from_trash(&rel);
        }
        !resp.should_close()
    }

    /// Put `trash_rel` (an entry of `.trash/<date>/`) back at its original path (VAULT-057): never over something that is
    /// there; the message says so in the view and the item stays.
    pub(crate) fn restore_from_trash(&mut self, trash_rel: &Path) {
        let Some(_tree) = self.hold_sync_tree() else { return };
        let Some(v) = self.vault.as_mut() else { return };
        match v.restore(trash_rel) {
            Ok(back) => {
                self.trashed.retain(|t| t != trash_rel);
                let linking = v.backlinks(&back).len();
                let again = match linking {
                    0 => String::new(),
                    1 => ". 1 note links to it again".to_string(),
                    n => format!(". {n} notes link to it again"),
                };
                self.trash_view.error = None;
                self.toast(format!("Restored “{}”{again}", rel_to_string(&back)));
            }
            Err(e) => self.trash_view.error = Some(format!("Could not restore: {e}")),
        }
        if let Some(v) = &self.vault {
            self.trash_view.refresh(&v.root);
        }
    }

    /// Every frame: once a day, and when the vault or its setting changed, empty the date folders of the trash that are
    /// older than the setting `trash_empty_days`, on a thread of their own (VAULT-058).
    pub(crate) fn trash_tick(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.trash_auto.job {
            match rx.try_recv() {
                Ok(r) => {
                    self.trash_auto.job = None;
                    self.trash_emptied(r);
                }
                Err(TryRecvError::Disconnected) => self.trash_auto.job = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        let Some(v) = &self.vault else { return };
        let (keep, today) = (self.vdata.settings.trash_empty_days, time::today());
        let key = (v.root.clone(), today, keep);
        if self.trash_auto.checked.as_ref() == Some(&key) || self.trash_auto.job.is_some() {
            return;
        }
        self.trash_auto.checked = Some(key);
        if keep == 0 {
            return;
        }
        let root = v.root.clone();
        let ctx = ctx.clone();
        self.trash_auto.job = Some(crate::jobs::spawn(move || trash::empty_old(&root, keep, today), move || ctx.request_repaint()));
    }

    /// The emptying ended: say what it removed, or why it could not remove something.
    fn trash_emptied(&mut self, r: Result<Emptied, String>) {
        let keep = self.vdata.settings.trash_empty_days;
        match r {
            Ok(done) => {
                if let Some(first) = done.days.last().zip(done.days.first()) {
                    let what = if done.days.len() == 1 { format!("the day {}", first.0) } else { format!("{} days of it ({} to {})", done.days.len(), first.0, first.1) };
                    self.toast(format!("Emptied {what} from the trash: it was older than {keep} days"));
                }
                if let Some(e) = done.error {
                    self.toast(format!("Could not empty all of the old trash: {e}"));
                }
            }
            Err(e) => self.toast(format!("Could not empty the old trash: {e}")),
        }
        if matches!(self.modal, Some(Modal::Trash)) {
            if let Some(v) = &self.vault {
                self.trash_view.refresh(&v.root);
            }
        }
    }
}

/// The content of the view; the trash path of the item whose Restore was clicked.
fn trash_body(ui: &mut Ui, view: &mut View, keep: u32, today: i64) -> Option<PathBuf> {
    let mut asked = None;
    theme::hint(
        ui,
        match keep {
            0 => "The trash is not emptied by itself (Settings → Vault → Trash).".to_string(),
            1 => "Days older than 1 day are emptied for good (Settings → Vault → Trash).".to_string(),
            n => format!("Days older than {n} days are emptied for good (Settings → Vault → Trash)."),
        },
    );
    if let Some(e) = &view.error {
        ui.label(egui::RichText::new(e).color(theme::palette().link_missing));
    }
    if view.items.is_empty() {
        theme::hint(ui, "The trash is empty.");
    }
    egui::ScrollArea::vertical().max_height(360.0).auto_shrink([false, true]).show(ui, |ui| {
        for (i, item) in view.items.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(rel_to_string(&item.orig) + if item.is_dir { "/" } else { "" });
                ui.label(egui::RichText::new(when(item, keep, today)).color(theme::palette().muted).size(12.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let b = crate::clickable::pointer(ui.add(egui::Button::new("Restore")));
                    view.rects.push((format!("restore-trash-{i}"), b.rect));
                    if b.clicked() {
                        asked = Some(item.rel.clone());
                    }
                });
            });
        }
    });
    asked
}

/// "moved to the trash 3 days ago, emptied in 27 days" (VAULT-056).
fn when(item: &Item, keep: u32, today: i64) -> String {
    let ago = match today - item.day {
        ..=0 => "today".to_string(),
        1 => "yesterday".to_string(),
        n => format!("{n} days ago"),
    };
    let left = match trash::days_left(item.day, keep, today) {
        None => String::new(),
        Some(0) => ", emptied today".to_string(),
        Some(1) => ", emptied in 1 day".to_string(),
        Some(n) => format!(", emptied in {n} days"),
    };
    format!("moved to the trash {ago}{left}")
}
