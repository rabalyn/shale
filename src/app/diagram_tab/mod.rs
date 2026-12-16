//! The tab that shows a diagram whose file format an add-on provides (#1438, ADR-0083, EXT-378 to EXT-387). **View only**: the file is read by the add-on's helper through
//! [`crate::extension::diagram`] and painted by [`crate::diagram`] on the canvas of [`crate::diagram_canvas`]; nothing here writes, renames or removes a file of the vault. No add-on is
//! named in this folder.
//!
//! * `DiagramTabs` (this file) is the one sub-state of the window: the tabs by path, the sessions' service and the registry of the formats; the methods of the window are the seam
//!   (`diagram_claims` for `open`, `diagram_view` for the layout) and what the tab asks of the window (`diagram_out`).
//! * `tab` (the state and the stages), `pages` (pages, layers, fit, links, the text for a screen reader), `pictures` (the textures, decoded off the window's thread), `reload` (the
//!   file changed on disk), `view` (the frame) and `links` (what a link of the add-on may open).
//!
//! **Opening.** `kind_of` stays a pure function of a name (it is used by the file tree, the quick switcher, links, search and the session restore, which all end in
//! `ShaleApp::open`). The one place that asks the registry is `ShaleApp::open`: a file of the kind `Other` or `Text` that a usable format claims (the longest suffix wins, so `a.boxes.svg` goes to
//! the add-on while it is there and stays the picture it is when it is not), or that an add-on claims and cannot open now (the note of EXT-365), opens in this tab; the built-in kinds
//! keep their own suffixes. Every way of opening a file (the tree, a link, the switcher, a search result, a restored tab) passes there.

mod links;
mod pages;
mod pictures;
mod reload;
mod tab;
mod view;

#[cfg(test)]
mod links_tests;
#[cfg(test)]
mod tab_tests;
#[cfg(test)]
mod ui_tests;

use super::{Action, ShaleApp, View};
use crate::chat::Waker;
use crate::extension::app::AddonsApp;
use crate::extension::diagram::{Diagrams, Formats};
use crate::settings::addons::Action as SettingsAction;
use crate::vault::FileKind;
use eframe::egui::{Context, Ui};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tab::{DiagramTab, Env, Out};

/// What the registry of the formats was made for: the generation of the installed add-ons, the switched-on ones, and whether the service existed (it holds the add-ons whose helper
/// did not speak the feature).
type Stamp = (u64, Vec<String>, bool);

struct Registry {
    stamp: Stamp,
    formats: Arc<Formats>,
}

/// The diagram tabs of the window (a sub-state of `ShaleApp`, not more fields on it).
#[derive(Default)]
pub struct DiagramTabs {
    tabs: HashMap<PathBuf, DiagramTab>,
    /// The sessions' service, made with the first diagram that is shown (it needs the window's context to wake it).
    diagrams: Option<Diagrams>,
    registry: Option<Registry>,
    /// What the person has still to be told: a suffix that two add-ons claim stays with the first (EXT-341).
    notices: Vec<String>,
}

impl DiagramTabs {
    /// The registry of the formats, made again only when the installed add-ons, the switched-on list or the service changed (the manifests are read when an add-on is installed or
    /// removed, not per frame, EXT-155).
    fn formats(&mut self, addons: &AddonsApp, enabled: &[String]) -> Arc<Formats> {
        let stamp: Stamp = (addons.installed_generation(), enabled.to_vec(), self.diagrams.is_some());
        if let Some(r) = self.registry.as_ref().filter(|r| r.stamp == stamp) {
            return Arc::clone(&r.formats);
        }
        let disabled = self.diagrams.as_ref().map(|d| d.disabled().clone()).unwrap_or_default();
        let formats = Arc::new(addons.file_formats(enabled, &disabled));
        self.notices.extend(formats.refusals().iter().cloned());
        self.registry = Some(Registry { stamp, formats: Arc::clone(&formats) });
        formats
    }

    /// The messages the person has not been told yet.
    fn take_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notices)
    }

    /// The tabs of files at or below `rel` are gone (the file went to the trash): their sessions end.
    pub(crate) fn drop_below(&mut self, rel: &Path) {
        self.tabs.retain(|k, _| !k.starts_with(rel));
    }

    /// Every tab is gone (the vault is left): every session ends.
    pub(crate) fn clear(&mut self) {
        self.tabs.clear();
    }

    /// A file or folder moved: the tab goes with its file and keeps its session, page, view and layers.
    pub(crate) fn moved(&mut self, remap: &dyn Fn(&Path) -> Option<PathBuf>) {
        for k in self.tabs.keys().cloned().collect::<Vec<_>>() {
            let Some(to) = remap(&k) else { continue };
            if let Some(mut tab) = self.tabs.remove(&k) {
                tab.rel = to.clone();
                self.tabs.insert(to, tab);
            }
        }
    }

    /// The service of a test: the sessions run over a test helper.
    #[cfg(test)]
    pub(crate) fn use_diagrams(&mut self, diagrams: Diagrams) {
        self.diagrams = Some(diagrams);
        self.registry = None;
    }

    /// How many tabs hold a session, for a test.
    #[cfg(test)]
    pub(crate) fn open_tabs(&self) -> usize {
        self.tabs.len()
    }
}

impl ShaleApp {
    /// The registry of the file formats of the installed add-ons.
    fn diagram_formats(&mut self) -> Arc<Formats> {
        let formats = self.diagram_tabs.formats(&self.addons_app, &self.cfg.enabled_addons);
        for notice in self.diagram_tabs.take_notices() {
            self.toast(notice);
        }
        formats
    }

    /// Whether `rel`, a file of the kind `kind`, opens in the diagram tab (EXT-378, EXT-365): a usable format claims it, or an add-on claims it, cannot open it now and the file has no
    /// meaning of its own (then the tab shows the note). A file that is a picture, a PDF, a sound or a video by its last suffix (`a.boxes.png`) stays that when no add-on opens it, and
    /// a text file (`a.boxes.txt`) stays a text file. The one question `open` asks the registry; `kind_of` is not touched.
    pub(crate) fn diagram_claims(&mut self, rel: &Path, kind: FileKind) -> bool {
        let formats = self.diagram_formats();
        formats.format_for(rel).is_some() || (kind == FileKind::Other && crate::media::media_kind(rel).is_none() && formats.unavailable_for(rel).is_some())
    }

    /// A diagram tab that comes back (a restored tab, a reopened closed tab, a tab opened in a split): it is a diagram tab again whatever the registry says (it then shows the
    /// diagram, the note of EXT-365 or that no add-on opens the file) and **never** starts the system's program, which `open` does for a file nobody claims (EXT-378).
    pub(crate) fn reopen_diagram(&mut self, rel: &Path, new_tab: bool) {
        self.show_view(View::Diagram(rel.to_path_buf()), new_tab);
        self.remember_open_files();
    }

    /// The tab of the diagram `rel` (a frame of the layout). The session starts here, with the first frame the tab is shown in: a restored tab that is never shown starts no helper.
    pub(crate) fn diagram_view(&mut self, ui: &mut Ui, rel: PathBuf) {
        let Some(vault) = &self.vault else { return };
        let abs = vault.abs(&rel);
        let indexed = vault.file(&rel).and_then(|f| f.modified);
        let ctx = ui.ctx().clone();
        if self.diagram_tabs.diagrams.is_none() {
            let wake = ctx.clone();
            let waker: Waker = Arc::new(move || wake.request_repaint());
            self.diagram_tabs.diagrams = Some(Diagrams::system(self.addons_app.data_root(), waker));
        }
        let formats = self.diagram_formats();
        // (only the focused pane reads the keys: with two panes side by side, plus and Page down change one diagram)
        let keys_ok = self.modal.is_none() && self.panes.drawn() == self.panes.focused && ctx.memory(|m| m.focused().is_none());
        let tabs = &mut self.diagram_tabs;
        let Some(diagrams) = tabs.diagrams.as_ref() else { return };
        let tab = tabs.tabs.entry(rel.clone()).or_insert_with(|| DiagramTab::new(rel.clone(), indexed));
        let env = Env { formats: &formats, diagrams, abs: &abs, indexed, ctx: &ctx };
        let stale = tab.tick(&env);
        let outs = tab.ui(ui, &env, keys_ok);
        if stale {
            tabs.registry = None;
        }
        for out in outs {
            self.diagram_out(out, &rel, &abs, &ctx);
        }
    }

    /// What the tab asked for, done by the window's own functions with their own checks.
    fn diagram_out(&mut self, out: Out, rel: &Path, abs: &Path, ctx: &Context) {
        match out {
            Out::Url(url) => self.actions.push(Action::OpenUrl(url)),
            Out::Note { target, heading } => self.actions.push(Action::OpenLink { target, heading, at: None, from: Some(rel.to_path_buf()), new_tab: false }),
            Out::Toast(text) => self.toast(text),
            Out::OpenInProgram => self.open_in_program(abs),
            Out::Enable(id) => {
                if self.addons_apply(ctx, SettingsAction::Enable(id, true)) {
                    self.save_config();
                }
            }
            Out::AddonPage(id) => self.open_addon_page(&id, None),
        }
    }

    /// The last tab of a diagram was closed: its session ends (the state is dropped, which closes it).
    pub(crate) fn diagram_tab_closed(&mut self, view: &View) {
        if let View::Diagram(rel) = view {
            if !self.all_tabs().any(|t| t.view == *view) {
                self.diagram_tabs.tabs.remove(rel);
            }
        }
    }
}
