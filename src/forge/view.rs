//! The forge tab (FRG-296): the tree of what the accounts hold on the left ([`super::nav`]), and beside it the chosen repository's list of issues, pull
//! requests, commits or runs, with the detail of the chosen item in a split on the right, or in the place of the list in a narrow tab (FRG-133, FRG-135).
//! In a tab too narrow for both, the tree or the list is shown. Without an account, or without the add-on, it says so in words and offers the way to set
//! it up (FRG-026).
//! What a click asks of the window comes back as [`Ask`]s, done after the frame.

use super::detail;
use super::list;
use super::nav;
use super::state::ForgeState;
use super::text::line;
use super::*;
use crate::clickable::ComboBoxPointer;
use crate::i18n::tr;
use crate::theme;
use crate::tree_kit;
use eframe::egui::{self, RichText, Ui};
use std::collections::BTreeMap;
use std::path::Path;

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
    /// the search over everything with these words after the forges' prefix (FRG-202)
    Search(String),
    /// make a repository a favourite of its account, or take it off (FRG-294, FRG-298)
    Favourite { account: String, repo: String, on: bool },
}

/// Where a forge view is drawn: two panes may show one at the same time, and each has its own ids and keys (FRG-315).
#[derive(Debug, Clone, Copy)]
pub struct Place {
    /// The number of the pane.
    pub pane: usize,
    /// Is it the pane with the focus: only that one reads the keys of the list and of a command that leads here.
    pub focused: bool,
}

impl Place {
    /// The only view of a window.
    pub const ONLY: Place = Place { pane: 0, focused: true };
}

/// What the view reads and keeps of the window.
pub struct Env<'a> {
    pub place: Place,
    /// The open vault: the folds are its own.
    pub vault: Option<&'a Path>,
    /// The folds of the trees of the vault (EXT-122).
    pub folds: &'a mut BTreeMap<String, Vec<String>>,
    /// The width of the tree, shared with the ticket tree.
    pub width: &'a mut Option<u32>,
}

/// The title of a forge tab.
pub fn title(r: Option<&ForgeRef>) -> String {
    match r {
        Some(r) => format!("{} · {}", r.repo, r.kind.title()),
        None => crate::i18n::tr("forge-title"),
    }
}

/// The tab of list `r` (none: not chosen yet).
pub fn show(ui: &mut Ui, st: &mut ForgeState, r: Option<&ForgeRef>, env: &mut Env) -> Vec<Ask> {
    st.rects.clear();
    st.place = env.place;
    let mut asks = Vec::new();
    let chosen = r.filter(|r| st.account(&r.account).is_some());
    if st.accounts.is_empty() {
        none_chosen(ui, st, &mut asks);
        return asks;
    }
    // (taken out for the frame: the tree is drawn from the state and writes its own)
    let mut nav = std::mem::take(&mut st.nav);
    if st.addon_note.is_some() {
        setup_note(ui, st, &mut asks);
    }
    if ui.available_width() < tree_kit::NARROW_BELOW {
        match chosen {
            Some(r) if !nav.tree_shown => {
                let back = ui.button(tr("forge-back-tree"));
                st.rects.push(("forge:back-tree".into(), back.rect));
                if back.clicked() {
                    nav.tree_shown = true;
                }
                with_account(ui, st, r, &mut asks);
            }
            _ => {
                nav::show(ui, st, &mut nav, chosen, env.vault, env.folds, &mut asks);
            }
        }
    } else {
        let mut dragging = nav.dragging;
        let gap = ui.spacing().item_spacing.x;
        tree_kit::split(ui, &mut dragging, env.width, |ui, tree| {
            // the split puts its columns side by side without a gap, and they would inherit that for their own rows
            ui.spacing_mut().item_spacing.x = gap;
            if tree {
                nav::show(ui, st, &mut nav, chosen, env.vault, env.folds, &mut asks);
                return;
            }
            egui::Frame::NONE.inner_margin(egui::Margin::symmetric(6, 0)).show(ui, |ui| match chosen {
                Some(r) => with_account(ui, st, r, &mut asks),
                None => {
                    theme::hint(ui, tr("forge-choose"));
                }
            });
        });
        nav.dragging = dragging;
    }
    st.nav = nav;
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
        let heading = ui.label(RichText::new(title(Some(r))).strong().size(theme::subheading_size()));
        st.rects.push(("forge:heading".into(), heading.rect));
        let whose = ui.label(RichText::new(format!("{} ({})", account.0, account.1.label())).color(pal.muted));
        st.rects.push(("forge:heading-account".into(), whose.rect));
    });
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
            let pane = egui::Panel::right(egui::Id::unique(("forge-detail-pane", st.place.pane, r.account.as_str(), r.repo.as_str(), r.kind))).resizable(true).default_size(width * 0.45).size_range(280.0..=(width * 0.7)).show(ui, |ui| {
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
        let picker = egui::ComboBox::from_id_salt(("forge-branch", r)).width(210.0).truncate().selected_text(&current).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show_pointer_staying_open(ui, |ui| {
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
    if let Some(line) = st.failure_line(&cmd) {
        // (one row, as high as the button it takes the place of: the open list keeps the size it was opened with, and a second row would be cut off)
        let retry = ui
            .horizontal(|ui| {
                ui.label(RichText::new(line).color(theme::palette().link_missing));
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
