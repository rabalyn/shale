//! The menus of the graph views (LINK-070 to LINK-045): the name with New graph view and Save now, Sync with the other views (pull and
//! push), and Open with the saved views and the history of this one. They are drawn in the line above the graph of the graph tab and in the
//! right-click menu of the compact graph; each gives back what a click asks for, and nothing is worked out while a menu is closed.
//!
//! Every visible text of the feature is a message of `i18n/` (`graph-view-…`).

use super::views::{self, GraphId, Roster, Version};
use super::GraphClick;
use eframe::egui::{self, Ui};

/// What the menus of one view need to know: its id, its history and the lists of the views.
#[derive(Clone, Copy)]
pub(super) struct Own<'a> {
    pub id: &'a GraphId,
    pub history: &'a [Version],
    pub roster: Roster<'a>,
}

/// The button with the name of the view: the name to edit, **New graph view** and **Save now**. A change of the name is `Renamed`.
pub(super) fn name_menu(ui: &mut Ui, name: &mut String) -> Option<GraphClick> {
    let mut out = None;
    let title = crate::i18n::tr_args("graph-view-title", &[("name", views::shown(name))]);
    ui.menu_button(title, |ui| {
        ui.label(egui::RichText::new(crate::i18n::tr("graph-view-name")).color(crate::theme::palette().muted));
        if ui.add(egui::TextEdit::singleline(name).char_limit(views::NAME_MAX).desired_width(200.0)).changed() {
            out = Some(GraphClick::Renamed);
        }
        if ui.button(crate::i18n::tr("graph-view-new")).clicked() {
            out = Some(GraphClick::NewView);
            ui.close();
        }
        if ui.button(crate::i18n::tr("graph-view-save-now")).clicked() {
            out = Some(GraphClick::SaveNow);
            ui.close();
        }
    });
    out
}

/// **Sync**: the other views that are open, by name, each with **Pull** and **Push** (LINK-071).
pub(super) fn sync_menu(ui: &mut Ui, own: &Own) -> Option<GraphClick> {
    let mut out = None;
    ui.menu_button(crate::i18n::tr("graph-view-sync"), |ui| {
        let mut any = false;
        for e in own.roster.live.iter().filter(|e| e.id != *own.id) {
            any = true;
            ui.horizontal(|ui| {
                ui.label(e.name.as_str());
                if ui.button(crate::i18n::tr("graph-view-pull")).on_hover_text(crate::i18n::tr("graph-view-pull-tip")).clicked() {
                    out = Some(GraphClick::Pull(e.id.clone()));
                    ui.close();
                }
                if ui.button(crate::i18n::tr("graph-view-push")).on_hover_text(crate::i18n::tr("graph-view-push-tip")).clicked() {
                    out = Some(GraphClick::Push(e.id.clone()));
                    ui.close();
                }
            });
        }
        if !any {
            ui.label(egui::RichText::new(crate::i18n::tr("graph-view-no-other")).color(crate::theme::palette().muted));
        }
    });
    out
}

/// **Open**: the saved views, each with **Forget**, and the **History** of this view (LINK-045). The saved views are read again when the
/// menu is opened, once (`RefreshSaved`), not while it stays open.
pub(super) fn open_menu(ui: &mut Ui, own: &Own) -> Option<GraphClick> {
    let mut out = None;
    let shown = ui.menu_button(crate::i18n::tr("graph-view-open"), |ui| {
        if own.roster.saved.is_empty() {
            ui.label(egui::RichText::new(crate::i18n::tr("graph-view-no-saved")).color(crate::theme::palette().muted));
        }
        for e in own.roster.saved {
            ui.horizontal(|ui| {
                let mut row = ui.button(e.name.as_str());
                if e.at > 0 {
                    row = row.on_hover_text(crate::time::full_date(e.at as i64));
                }
                if row.clicked() {
                    out = Some(GraphClick::OpenSaved(e.id.clone()));
                    ui.close();
                }
                if ui.small_button(crate::i18n::tr("graph-view-forget")).on_hover_text(crate::i18n::tr("graph-view-forget-tip")).clicked() {
                    out = Some(GraphClick::Forget(e.id.clone()));
                }
            });
        }
        ui.separator();
        ui.menu_button(crate::i18n::tr("graph-view-history"), |ui| {
            if own.history.is_empty() {
                ui.label(egui::RichText::new(crate::i18n::tr("graph-view-no-history")).color(crate::theme::palette().muted));
            }
            for (i, v) in own.history.iter().enumerate() {
                let text = format!("{}  {}", crate::time::full_date(v.at as i64), views::shown(&v.name));
                if ui.button(text).on_hover_text(crate::i18n::tr("graph-view-restore-tip")).clicked() {
                    out = Some(GraphClick::Restore(i));
                    ui.close();
                }
            }
        });
    });
    // the edge of "opened": one read of the folder when the menu opens
    let id = ui.scope_id().with("graph-open-menu");
    let open = shown.inner.is_some();
    let was = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    if open != was {
        ui.data_mut(|d| d.insert_temp(id, open));
    }
    if open && !was {
        out = out.or(Some(GraphClick::RefreshSaved));
    }
    out
}
