//! The forge tab: one repository's list of issues, pull requests, commits or runs, with the detail of the chosen item in a split on the right, or in the place of
//! the list on a narrow window (FRG-133, FRG-135). Without an account, or without the add-on, it says so in words and offers the way to set it up (FRG-026).
//! What a click asks of the window comes back as [`Ask`]s, done after the frame.

use super::detail;
use super::list;
use super::state::ForgeState;
use super::text::line;
use super::*;
use crate::i18n::{tr, tr_args};
use crate::theme;
use eframe::egui::{self, RichText, Ui};

/// A window narrower than this shows the detail in the place of the list.
const NARROW: f32 = 760.0;

/// What the view asks the window for.
#[derive(Debug, PartialEq, Eq)]
pub enum Ask {
    /// show this list, in this tab or in a new one
    Open { r: ForgeRef, new_tab: bool },
    /// open an address in the browser: it passed `check_url`
    OpenUrl(String),
    /// the page of an add-on in the settings, to install or switch it on
    OpenAddon(String),
    /// open the note that Follow made of an item (FRG-203): its vault-relative path
    OpenNote(std::path::PathBuf),
}

/// The title of a forge tab.
pub fn title(r: Option<&ForgeRef>) -> String {
    match r {
        Some(r) => format!("{} · {}", r.repo, r.kind.title()),
        None => crate::i18n::tr("forge-title"),
    }
}

/// The tab of list `r` (none: not chosen yet).
pub fn show(ui: &mut Ui, st: &mut ForgeState, r: Option<&ForgeRef>) -> Vec<Ask> {
    st.rects.clear();
    let mut asks = Vec::new();
    let chosen = r.filter(|r| st.account(&r.account).is_some());
    match chosen {
        Some(r) => with_account(ui, st, r, &mut asks),
        None => none_chosen(ui, st, &mut asks),
    }
    asks
}

/// The note of a missing or switched-off add-on and its button, or the way to add an account.
fn setup_note(ui: &mut Ui, st: &mut ForgeState, asks: &mut Vec<Ask>) {
    let pal = theme::palette();
    match st.addon_note.clone() {
        Some(n) => {
            ui.label(RichText::new(n.note).color(pal.warn));
            let b = ui.button(n.button);
            st.rects.push(("forge:addon-button".into(), b.rect));
            if b.clicked() {
                asks.push(Ask::OpenAddon(n.addon));
            }
        }
        None => {
            if st.accounts.is_empty() {
                ui.label(RichText::new(crate::i18n::tr("forge-no-account")).color(pal.muted));
                let b = ui.button(crate::i18n::tr("forge-add-account"));
                st.rects.push(("forge:add-account".into(), b.rect));
                if b.clicked() {
                    asks.push(Ask::OpenAddon(ADDON.into()));
                }
            } else {
                ui.label(RichText::new(crate::i18n::tr("forge-choose")).color(pal.muted));
            }
        }
    }
}

fn none_chosen(ui: &mut Ui, st: &mut ForgeState, asks: &mut Vec<Ask>) {
    ui.add_space(24.0);
    ui.vertical_centered(|ui| {
        ui.heading(crate::i18n::tr("forge-title"));
        setup_note(ui, st, asks);
    });
}

fn with_account(ui: &mut Ui, st: &mut ForgeState, r: &ForgeRef, asks: &mut Vec<Ask>) {
    let pal = theme::palette();
    let account = st.account(&r.account).map(|a| (a.entry.name.clone(), a.entry.kind)).unwrap_or_default();
    ui.horizontal(|ui| {
        ui.label(RichText::new(title(Some(r))).strong().size(15.0));
        ui.label(RichText::new(format!("{} ({})", account.0, account.1.label())).color(pal.muted).size(12.5));
    });
    if st.addon_note.is_some() {
        setup_note(ui, st, asks);
    }
    if r.kind == ItemKind::Commit {
        branch_picker(ui, st, r);
    }
    let sel = st.ui_of(r).sel.clone().map(|id| ItemKey { r: r.clone(), id });
    let width = ui.available_width();
    match sel {
        Some(key) if width < NARROW => {
            let back = ui.button(crate::i18n::tr("forge-back"));
            st.rects.push(("forge:back".into(), back.rect));
            if back.clicked() {
                st.ui_of(r).sel = None;
            }
            detail::show(ui, st, &key, asks);
        }
        Some(key) => {
            let pane = egui::Panel::right(egui::Id::unique(("forge-detail-pane", r.account.as_str(), r.repo.as_str(), r.kind))).resizable(true).default_size(width * 0.45).size_range(280.0..=(width * 0.7)).show(ui, |ui| {
                // Reserve the panel's allotted space and clip overflow without propagating the child's minimum size.
                let area = ui.available_rect_before_wrap();
                let mut content = ui.new_child(egui::UiBuilder::new().max_rect(area));
                content.shrink_clip_rect(area);
                let close = content.small_button("×").on_hover_text(crate::i18n::tr("forge-close"));
                st.rects.push(("forge:close".into(), close.rect));
                if close.clicked() {
                    st.ui_of(r).sel = None;
                }
                detail::show(&mut content, st, &key, asks);
                ui.advance_cursor_after_rect(area);
            });
            st.rects.push(("forge:detail-pane".into(), pane.response.rect));
            list::show(ui, st, r);
        }
        None => list::show(ui, st, r),
    }
    super::composer::new_dialog(ui, st);
}

fn branch_picker(ui: &mut Ui, st: &mut ForgeState, r: &ForgeRef) {
    let active = st.ui_of(r).filter.branch.clone();
    let default = tr("forge-branch-default");
    let current = active.as_deref().map_or_else(|| default.clone(), line);
    ui.horizontal(|ui| {
        let label = ui.label(tr("forge-branch-label"));
        let picker = egui::ComboBox::from_id_salt(("forge-branch", r)).width(210.0).truncate().selected_text(&current).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show_ui(ui, |ui| {
            let option = ui.selectable_label(active.is_none(), &default);
            st.rects.push(("forge:branch:default".into(), option.rect));
            if option.clicked() {
                ui.close();
                return Some(None);
            }
            if let Some(data) = st.branches.get(r) {
                for name in &data.names {
                    let label = line(name);
                    let option = ui.add(egui::Button::selectable(active.as_ref() == Some(name), &label).truncate()).on_hover_text(label);
                    st.rects.push((format!("forge:branch:name:{name}"), option.rect));
                    if option.clicked() {
                        ui.close();
                        return Some(Some(name.clone()));
                    }
                }
            }
            branch_pages(ui, st, r);
            None
        });
        let button = picker.response.labelled_by(label.id).on_hover_text(current);
        st.rects.push(("forge:branch".into(), button.rect));
        if let Some(Some(branch)) = picker.inner {
            st.ui_of(r).select_branch(branch);
        }
    });
}

fn branch_pages(ui: &mut Ui, st: &mut ForgeState, r: &ForgeRef) {
    if !st.has_source() {
        return;
    }
    let Some(page) = st.branches.get(r).map_or(Some(1), |data| data.next_page) else { return };
    let cmd = ForgeCommand::Branches { account: r.account.clone(), repo: r.repo.clone(), page };
    if let Some(why) = st.failure(&cmd) {
        // (one row, as high as the button it takes the place of: the open list keeps the size it was opened with, and a second row would be cut off)
        let retry = ui
            .horizontal(|ui| {
                ui.label(RichText::new(tr_args("forge-failed", &[("why", why)])).color(theme::palette().link_missing));
                ui.button(tr("forge-retry"))
            })
            .inner;
        st.rects.push(("forge:branch:retry".into(), retry.rect));
        if retry.clicked() {
            st.retry(cmd);
        }
    } else if page == 1 || st.pending(&cmd) {
        ui.label(RichText::new(tr("forge-loading")).color(theme::palette().muted));
        st.ask(cmd);
    } else {
        let more = ui.button(tr("forge-branch-more"));
        st.rects.push(("forge:branch:more".into(), more.rect));
        if more.clicked() {
            st.ask(cmd);
        }
    }
}
