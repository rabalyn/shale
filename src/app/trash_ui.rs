//! The Trash tab (VAULT-056, VAULT-057, VAULT-059, VAULT-060) and the automatic emptying of the trash (VAULT-058).
//! The trash itself (what is in it, what is old) is `trash.rs`.

use super::{ShaleApp, View as AppView};
use crate::data_usage::human_bytes;
use crate::theme;
use crate::time;
use crate::trash::{self, Confirm, Emptied, Item, Totals, View};
use crate::vault::rel_to_string;
use eframe::egui::{self, Ui};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};

/// What the automatic emptying did last: for which vault, day and setting, and the job that runs now.
#[derive(Default)]
pub(super) struct Auto {
    pub(super) checked: Option<(PathBuf, i64, u32)>,
    pub(super) job: Option<Receiver<Result<Emptied, String>>>,
    /// "Empty trash now" (VAULT-060): the job and what it was told to remove
    pub(super) manual: Option<(Receiver<Result<Emptied, String>>, Totals)>,
    /// Said when the vault is left: the jobs above stop at the next date folder (SYNC-146).
    pub(super) left: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Auto {
    /// The vault was left: the running jobs stop, and the next vault has a flag of its own.
    pub(super) fn leave(&mut self) {
        self.left.store(true, std::sync::atomic::Ordering::SeqCst);
        self.left = Default::default();
    }
}

impl ShaleApp {
    /// Open the Trash tab: the items of the dated trash of the open vault (VAULT-056).
    pub(crate) fn open_trash(&mut self) {
        if self.vault.is_some() {
            self.show_view(AppView::Trash, false);
        }
    }

    /// Draw the Trash tab and do what was clicked (VAULT-056, VAULT-059, VAULT-060).
    pub(crate) fn trash_tab(&mut self, ui: &mut Ui) {
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        if !self.trash_view.loaded {
            self.trash_view.refresh(&root);
        }
        let mut view = std::mem::take(&mut self.trash_view);
        view.rects.clear();
        if let Confirm::Counting(rx) = &view.confirm {
            match rx.try_recv() {
                Ok(Ok(t)) => view.confirm = Confirm::Asking(t),
                Ok(Err(e)) => {
                    view.error = Some(format!("Could not count the trash: {e}"));
                    view.confirm = Confirm::Idle;
                }
                Err(TryRecvError::Disconnected) => view.confirm = Confirm::Idle,
                Err(TryRecvError::Empty) => {}
            }
        }
        let acts = trash_body(ui, &mut view, self.vdata.settings.trash_empty_days, time::today(), self.trash_auto.manual.is_some());
        let ctx = ui.ctx().clone();
        match acts.empty {
            Some(Empty::Ask) => {
                let (r, c) = (root.clone(), ctx.clone());
                view.confirm = Confirm::Counting(crate::jobs::spawn(move || trash::totals(&r), move || c.request_repaint()));
            }
            Some(Empty::Cancel) => view.confirm = Confirm::Idle,
            Some(Empty::Go(totals)) => {
                view.confirm = Confirm::Idle;
                let (c, tree, left) = (ctx.clone(), self.sync.tree.clone(), self.trash_auto.left.clone());
                self.trash_auto.manual = Some((crate::jobs::spawn(move || trash::empty_all(&root, &tree, &left), move || c.request_repaint()), totals));
            }
            None => {}
        }
        self.trash_view = view;
        if let Some((rel, orig)) = acts.restore {
            self.restore_from_trash(&rel, &orig);
        }
    }

    /// Put `trash_rel` (an entry of `.trash/<date>/`, a folder moved whole included) back at `orig`, its original path
    /// (VAULT-057, VAULT-059): never over something that is there; the message says so in the view and the item stays.
    pub(crate) fn restore_from_trash(&mut self, trash_rel: &Path, orig: &Path) {
        let Some(tree) = self.hold_sync_tree() else { return };
        let Some(v) = self.vault.as_mut() else { return };
        match v.restore_to(&tree, trash_rel, orig) {
            Ok(back) => {
                tree.moved();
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
        self.trash_view.loaded = false;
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
        if let Some((rx, totals)) = &self.trash_auto.manual {
            match rx.try_recv() {
                Ok(r) => {
                    let totals = *totals;
                    self.trash_auto.manual = None;
                    self.trash_emptied_now(r, totals);
                }
                Err(TryRecvError::Disconnected) => self.trash_auto.manual = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        let Some(v) = self.vault.as_ref() else { return };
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
        let (ctx, tree, left) = (ctx.clone(), self.sync.tree.clone(), self.trash_auto.left.clone());
        self.trash_auto.job = Some(crate::jobs::spawn(move || trash::empty_old(&root, keep, today, &tree, &left), move || ctx.request_repaint()));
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
        self.trash_view.loaded = false;
    }

    /// "Empty trash now" ended (VAULT-060): say what it removed, or why it could not remove something.
    fn trash_emptied_now(&mut self, r: Result<Emptied, String>, totals: Totals) {
        match r {
            Ok(done) => match done.error {
                None => self.toast(format!("Emptied the trash: {} removed for good ({})", items_label(totals.items), human_bytes(totals.bytes))),
                Some(e) => self.toast(format!("Could not empty all of the trash: {e}")),
            },
            Err(e) => self.toast(format!("Could not empty the trash: {e}")),
        }
        self.trash_view.loaded = false;
    }
}

/// What a click in the tab asks for besides a restore (VAULT-060).
enum Empty {
    /// "Empty trash now": count what is in it and ask
    Ask,
    /// The question was answered with Cancel
    Cancel,
    /// The question was answered with Delete forever (with what was shown)
    Go(Totals),
}

/// What was clicked in the tab.
#[derive(Default)]
struct Acts {
    /// The trash path and the original path of the item whose Restore was clicked
    restore: Option<(PathBuf, PathBuf)>,
    empty: Option<Empty>,
}

/// What the rows of the list need while they are drawn.
struct Rows<'a> {
    open: &'a mut std::collections::HashSet<PathBuf>,
    rects: &'a mut Vec<(String, egui::Rect)>,
    acts: &'a mut Acts,
    keep: u32,
    today: i64,
}

/// "1 item", "5 items"
fn items_label(n: usize) -> String {
    if n == 1 {
        "1 item".to_string()
    } else {
        format!("{n} items")
    }
}

/// The content of the tab: what was clicked (VAULT-056, VAULT-059, VAULT-060). `emptying`: "Empty trash now" is running.
fn trash_body(ui: &mut Ui, view: &mut View, keep: u32, today: i64, emptying: bool) -> Acts {
    let mut acts = Acts::default();
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let full = ui.available_width();
        let col = (full - 32.0).clamp(240.0, 860.0);
        let pad = ((full - col) / 2.0).max(16.0);
        ui.horizontal_top(|ui| {
            ui.add_space(pad);
            ui.vertical(|ui| {
                ui.set_width(col - 16.0);
                ui.add_space(14.0);
                ui.label(egui::RichText::new("Trash").size(28.0).color(theme::palette().text_strong));
                theme::hint(
                    ui,
                    match keep {
                        0 => "The trash is not emptied by itself (Settings → Vault → Trash).".to_string(),
                        1 => "Days older than 1 day are emptied for good (Settings → Vault → Trash).".to_string(),
                        n => format!("Days older than {n} days are emptied for good (Settings → Vault → Trash)."),
                    },
                );
                ui.add_space(6.0);
                empty_row(ui, view, &mut acts, emptying);
                if let Some(e) = &view.error {
                    ui.label(egui::RichText::new(e).color(theme::palette().link_missing));
                }
                if view.items.is_empty() {
                    theme::hint(ui, "The trash is empty.");
                }
                ui.add_space(6.0);
                let mut rows = Rows { open: &mut view.open, rects: &mut view.rects, acts: &mut acts, keep, today };
                for (i, item) in view.items.iter().enumerate() {
                    item_row(ui, &mut rows, item, i.to_string());
                }
            });
        });
    });
    acts
}

/// "Empty trash now" and, once clicked, the question with what would go (VAULT-060).
fn empty_row(ui: &mut Ui, view: &mut View, acts: &mut Acts, emptying: bool) {
    match &view.confirm {
        Confirm::Idle => {
            let can = !view.items.is_empty() && !emptying;
            ui.horizontal(|ui| {
                let r = crate::clickable::pointer(ui.add_enabled(can, egui::Button::new("Empty trash now…"))).on_hover_text("Remove everything in the trash for good, after a question");
                view.rects.push(("empty-trash".into(), r.rect));
                if r.clicked() {
                    acts.empty = Some(Empty::Ask);
                }
                if emptying {
                    ui.spinner();
                    theme::hint(ui, "Emptying the trash…");
                }
            });
        }
        Confirm::Counting(_) => {
            ui.horizontal(|ui| {
                ui.spinner();
                theme::hint(ui, "Counting what is in the trash…");
            });
        }
        Confirm::Asking(totals) => {
            let totals = *totals;
            ui.label(egui::RichText::new(format!("Remove {} ({}) from the trash for good? This cannot be undone.", items_label(totals.items), human_bytes(totals.bytes))).color(theme::palette().link_missing));
            ui.horizontal(|ui| {
                let go = crate::clickable::pointer(ui.add(egui::Button::new("Delete forever")));
                view.rects.push(("empty-trash-confirm".into(), go.rect));
                if go.clicked() {
                    acts.empty = Some(Empty::Go(totals));
                }
                let cancel = crate::clickable::pointer(ui.add(egui::Button::new("Cancel")));
                view.rects.push(("empty-trash-cancel".into(), cancel.rect));
                if cancel.clicked() {
                    acts.empty = Some(Empty::Cancel);
                }
            });
        }
    }
}

/// One row of the list, and under a folder that was moved whole, what is in it when it is open (VAULT-059). `name`
/// names the Restore button for the tests.
fn item_row(ui: &mut Ui, rows: &mut Rows, item: &Item, name: String) {
    ui.horizontal(|ui| {
        match &item.whole {
            Some(w) => {
                let is_open = rows.open.contains(&item.rel);
                let arrow = crate::clickable::pointer(ui.add(egui::Button::new(if is_open { "▾" } else { "▸" }).frame(false)));
                rows.rects.push((format!("open-trash-{name}"), arrow.rect));
                if arrow.clicked() && !rows.open.remove(&item.rel) {
                    rows.open.insert(item.rel.clone());
                }
                ui.label(egui::RichText::new(rel_to_string(&item.orig) + "/").strong());
                ui.label(egui::RichText::new(format!("{}, {}", items_label(w.count), human_bytes(w.bytes))).color(theme::palette().muted).size(12.0));
            }
            None => {
                ui.label(rel_to_string(&item.orig) + if item.is_dir { "/" } else { "" });
                if !item.is_dir {
                    ui.label(egui::RichText::new(human_bytes(item.bytes)).color(theme::palette().muted).size(12.0));
                }
            }
        }
        ui.label(egui::RichText::new(when(item, rows.keep, rows.today)).color(theme::palette().muted).size(12.0));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let b = crate::clickable::pointer(ui.add(egui::Button::new(if item.whole.is_some() { "Restore folder" } else { "Restore" })));
            rows.rects.push((format!("restore-trash-{name}"), b.rect));
            if b.clicked() {
                rows.acts.restore = Some((item.rel.clone(), item.orig.clone()));
            }
        });
    });
    if let Some(w) = item.whole.as_ref().filter(|_| rows.open.contains(&item.rel)) {
        ui.indent(("trash-whole", &item.rel), |ui| {
            for (j, child) in w.children.iter().enumerate() {
                item_row(ui, rows, child, format!("{name}-{j}"));
            }
        });
    }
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
