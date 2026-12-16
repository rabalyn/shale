//! The section "Forges" of the sidebar (FRG-132): the accounts, under each the followed repositories with Issues, Pull requests, Commits and Actions and their
//! counts, a red marker with words where the latest run failed, and "All repos…", a fuzzy picker over the account's repositories. A click shows the list in a
//! forge tab. Nothing waits: the repositories and the runs are asked for when an account is open and arrive in a later frame.

use super::list::ci_chip;
use super::state::{AccountRt, ForgeState};
use super::*;
use crate::theme;
use eframe::egui::{self, Rect, RichText, Ui};
use std::collections::HashSet;

/// What a click on an entry asks for.
pub struct Pick {
    pub r: ForgeRef,
    /// Shift or middle click: a tab of its own
    pub new_tab: bool,
}

/// What the pane asks of the window.
#[derive(Default)]
pub struct PaneOut {
    pub pick: Option<Pick>,
    /// The id of the add-on whose page the button of the note opens.
    pub open_addon: Option<String>,
}

/// The picker over the repositories of one account.
#[derive(Clone, Debug, Default)]
pub struct Picker {
    pub account: String,
    pub text: String,
}

/// The state of the pane. It is not saved: a new window shows every account open.
#[derive(Default)]
pub struct ForgePane {
    /// The accounts the person closed (their ids).
    pub closed: HashSet<String>,
    pub picker: Option<Picker>,
    /// Controls drawn in the last frame, by name (for the UI tests).
    pub rects: Vec<(String, Rect)>,
}

/// The most repositories the picker lists.
const PICKER_ROWS: usize = 12;

impl ForgePane {
    pub fn show(&mut self, ui: &mut Ui, st: &mut ForgeState) -> PaneOut {
        self.rects.clear();
        let mut out = PaneOut::default();
        let pal = theme::palette();
        if let Some(n) = st.addon_note.clone() {
            ui.add(egui::Label::new(RichText::new(n.note).color(pal.warn)).wrap());
            let b = ui.button(n.button);
            self.rects.push(("forgepane:addon-button".into(), b.rect));
            if b.clicked() {
                out.open_addon = Some(n.addon);
            }
            return out;
        }
        if st.accounts.is_empty() {
            ui.label(RichText::new(crate::i18n::tr("forge-no-account")).color(pal.muted));
            let b = ui.button(crate::i18n::tr("forge-add-account"));
            self.rects.push(("forgepane:add-account".into(), b.rect));
            if b.clicked() {
                out.open_addon = Some(ADDON.into());
            }
            return out;
        }
        if !st.running {
            ui.label(RichText::new(crate::i18n::tr("forge-not-running")).color(pal.warn).size(12.0));
        }
        egui::ScrollArea::vertical().id_salt("forge-pane").auto_shrink([false, false]).show(ui, |ui| {
            let ids: Vec<String> = st.accounts.iter().map(|a| a.entry.id.clone()).collect();
            for id in ids {
                if let Some(pick) = self.account(ui, st, &id) {
                    out.pick = Some(pick);
                }
            }
        });
        out
    }

    /// One account: its header, and while it is open its repositories.
    fn account(&mut self, ui: &mut Ui, st: &mut ForgeState, id: &str) -> Option<Pick> {
        let pal = theme::palette();
        let a = st.account(id)?.clone();
        let open = !self.closed.contains(id);
        let snapshot = super::index::current();
        let failed = a.followed().iter().any(|r| st.ci_in(snapshot.as_deref(), id, r) == Ci::Failed);
        let mut pick = None;
        ui.horizontal(|ui| {
            let head = ui.selectable_label(false, format!("{} {} ({})", if open { "▾" } else { "▸" }, a.entry.name, a.entry.kind.label())).on_hover_text(a.entry.url.as_str());
            self.rects.push((format!("forgepane:account:{id}"), head.rect));
            if head.clicked() && !self.closed.remove(id) {
                self.closed.insert(id.to_string());
            }
            if failed {
                ui.label(RichText::new("●").color(pal.link_missing)).on_hover_text(crate::i18n::tr("forge-ci-failed-marker"));
            }
        });
        if !open {
            return None;
        }
        st.want_repos(id);
        for repo in a.followed() {
            st.want_head_ci(id, &repo);
            pick = pick.or(self.repo(ui, st, &a, &repo));
        }
        let all = ui.small_button(crate::i18n::tr("forge-all-repos"));
        self.rects.push((format!("forgepane:all-repos:{id}"), all.rect));
        if all.clicked() {
            self.picker = Some(Picker { account: id.to_string(), text: String::new() });
        }
        if self.picker.as_ref().is_some_and(|p| p.account == id) {
            pick = pick.or(self.picker_view(ui, &a));
        }
        pick
    }

    /// A followed repository with its four entries.
    fn repo(&mut self, ui: &mut Ui, st: &ForgeState, a: &AccountRt, repo: &str) -> Option<Pick> {
        let pal = theme::palette();
        let id = a.entry.id.as_str();
        ui.label(RichText::new(format!("★ {}", crate::forge::text::line(repo))).strong().size(12.5));
        let mut pick = None;
        for kind in ItemKind::ALL {
            let count = match (kind, a.repo(repo)) {
                (ItemKind::Issue, Some(r)) => r.open_issues,
                (ItemKind::Pull, Some(r)) => r.open_pulls,
                _ => None,
            };
            ui.horizontal(|ui| {
                ui.add_space(14.0);
                let resp = ui.selectable_label(false, kind.title());
                self.rects.push((format!("forgepane:{}:{repo}:{id}", kind.key_word()), resp.rect));
                if let Some(n) = count {
                    ui.label(RichText::new(n.to_string()).color(pal.muted).size(12.0));
                }
                if kind == ItemKind::Run {
                    if let Some((words, fg, _)) = ci_chip(st.ci_of(id, repo)).filter(|_| st.ci_of(id, repo) == Ci::Failed) {
                        ui.label(RichText::new(words).color(fg).size(12.0));
                    }
                }
                let new_tab = resp.middle_clicked() || (resp.clicked() && ui.input(|i| i.modifiers.shift));
                if resp.clicked() || resp.middle_clicked() {
                    pick = Some(Pick { r: ForgeRef::new(id, repo, kind), new_tab });
                }
            });
        }
        pick
    }

    /// The fuzzy picker over an account's repositories; a click shows the repository's issues and closes the picker.
    fn picker_view(&mut self, ui: &mut Ui, a: &AccountRt) -> Option<Pick> {
        let pal = theme::palette();
        let mut pick = None;
        let mut close = false;
        if let Some(p) = self.picker.as_mut() {
            let field = ui.add(egui::TextEdit::singleline(&mut p.text).hint_text(crate::i18n::tr("forge-picker-hint")).desired_width(f32::INFINITY));
            self.rects.push(("forgepane:picker".into(), field.rect));
            let mut scored: Vec<(i32, &Repo)> = a.repos.iter().filter_map(|r| crate::markdown::fuzzy_score(&p.text, &r.full_name).map(|s| (s, r))).collect();
            scored.sort_by(|x, y| y.0.cmp(&x.0).then_with(|| x.1.full_name.cmp(&y.1.full_name)));
            if scored.is_empty() {
                ui.label(RichText::new(crate::i18n::tr("forge-no-match")).color(pal.muted).size(12.0));
            }
            for (_, r) in scored.into_iter().take(PICKER_ROWS) {
                let resp = ui.selectable_label(false, r.full_name.as_str()).on_hover_text(r.description.as_str());
                self.rects.push((format!("forgepane:pick:{}", r.full_name), resp.rect));
                if resp.clicked() {
                    pick = Some(Pick { r: ForgeRef::new(&a.entry.id, &r.full_name, ItemKind::Issue), new_tab: false });
                    close = true;
                }
            }
        }
        if close {
            self.picker = None;
        }
        pick
    }
}
