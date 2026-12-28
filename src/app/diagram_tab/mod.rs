//! The tab that shows a diagram whose file format an add-on provides (#1438, ADR-0083, EXT-378 to EXT-387). The file is read by the add-on's helper through
//! [`crate::extension::diagram`] and painted by [`crate::diagram`] on the canvas of [`crate::diagram_canvas`]; nothing here writes, renames or removes a file of the vault (the window writes an edited diagram, `src/app/diagram_save.rs`).
//! No add-on is
//! named in this folder.
//!
//! * `DiagramTabs` (this file) is the one sub-state of the window: the tabs by path, the sessions' service and the registry of the formats; the methods of the window are the seam
//!   (`diagram_claims` for `open`, `diagram_view` for the layout) and what the tab asks of the window (`diagram_out`).
//! * `tab` (the state and the stages), `pages` (pages, layers, fit, links, the text for a screen reader), `pictures` (the textures, decoded off the window's thread), `reload` (the
//!   file changed on disk), `view` (the frame), `edit` and `edit_view` (the changes, undo and the drag) and `links` (what a link of the add-on may open).
//!
//! **Opening.** `kind_of` stays a pure function of a name (it is used by the file tree, the quick switcher, links, search and the session restore, which all end in
//! `ShaleApp::open`). The one place that asks the registry is `ShaleApp::open`: a file of the kind `Other` or `Text` that a usable format claims (the longest suffix wins, so `a.boxes.svg` goes to
//! the add-on while it is there and stays the picture it is when it is not), or that an add-on claims and cannot open now (the note of EXT-365), opens in this tab; the built-in kinds
//! keep their own suffixes. Every way of opening a file (the tree, a link, the switcher, a search result, a restored tab) passes there.

mod edit;
mod edit_tools;
mod edit_view;
mod links;
mod new;
mod pages;
mod pictures;
#[cfg(test)]
mod real_addon_tests;
pub(super) mod recover;
mod reload;
mod tab;
mod view;
pub(super) mod written;
mod xml_offer;
#[cfg(test)]
mod xml_tests;

#[cfg(test)]
mod edit_tests;
#[cfg(test)]
mod links_tests;
#[cfg(test)]
mod new_tests;
#[cfg(test)]
mod refused_tests;
#[cfg(test)]
mod tab_tests;
#[cfg(test)]
mod ui_tests;

use super::{Action, ShaleApp, View};
use crate::chat::Waker;
use crate::extension::app::AddonsApp;
use crate::extension::diagram::{DiagramPages, Diagrams, Formats};
use crate::settings::addons::Action as SettingsAction;
use crate::vault::FileKind;
pub(super) use edit::Notice;
use eframe::egui::{Context, Ui};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tab::{DiagramTab, Env, Out};

/// What the registry of the formats was made for: the generation of the installed add-ons, the switched-on ones, and whether the service existed (it holds the add-ons whose helper
/// did not speak the feature).
type Stamp = (u64, Vec<String>, bool);

struct Registry {
    stamp: Stamp,
    formats: Arc<Formats>,
}

/// The question about diagrams whose edits could not be saved (EXT-367).
#[derive(Clone)]
pub(super) struct Question {
    pub rels: Vec<PathBuf>,
    /// Shale is to end, not one tab.
    pub quit: bool,
}

/// The diagram tabs of the window (a sub-state of `ShaleApp`, not more fields on it).
#[derive(Default)]
pub struct DiagramTabs {
    tabs: HashMap<PathBuf, DiagramTab>,
    pub(super) question: Option<Question>,
    /// The person chose to end Shale and keep the edits for recovery.
    pub(super) quit_answered: bool,
    /// The sessions' service, made with the first frame of the window (it needs the window's context to wake it); the tabs, the embeds and the exports share it, so one helper per add-on.
    diagrams: Option<Arc<Diagrams>>,
    registry: Option<Registry>,
    /// The page source of the embeds and the exports (EXT-362), over the same service and registry; the one `diagram_embed::service()` holds.
    pages: Option<Arc<DiagramPages>>,
    /// The registry `pages` was last given.
    given: Option<Arc<Formats>>,
    /// What the person has still to be told: a suffix that two add-ons claim stays with the first (EXT-341).
    notices: Vec<String>,
    /// The page (by its name) a link asked for, for a tab that is not made yet (`[[x.drawio#Page]]`, EXT-388): the tab takes it with its first frame.
    want_pages: HashMap<PathBuf, String>,
    /// The same by the id of the page, for a result of the search or a backlink (EXT-363).
    want_page_ids: HashMap<PathBuf, String>,
    /// The new diagram whose bytes the add-on is making (EXT-513).
    making: Option<new::Making>,
}

impl DiagramTabs {
    /// The registry of the formats, made again only when the installed add-ons, the switched-on list or the service changed (the manifests are read when an add-on is installed or
    /// removed, not per frame, EXT-155).
    fn formats(&mut self, addons: &AddonsApp, enabled: &[String]) -> Arc<Formats> {
        let (generation, service) = (addons.installed_generation(), self.diagrams.is_some());
        // (compared in place: this runs every frame, and a list is not made to look at it)
        if let Some(r) = self.registry.as_ref().filter(|r| r.stamp.0 == generation && r.stamp.1 == enabled && r.stamp.2 == service) {
            return Arc::clone(&r.formats);
        }
        let stamp: Stamp = (generation, enabled.to_vec(), service);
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

    /// A link asks for the page named `name` of the diagram `rel` (EXT-388): a tab that is open shows it, another takes it with its first frame. The tab looks for the name when the diagram
    /// is open; a name that is not there is said in words and the first page stays.
    pub(crate) fn ask_page(&mut self, rel: &Path, name: &str) {
        match self.tabs.get_mut(rel) {
            Some(tab) => tab.want_page = Some(name.to_string()),
            None => {
                self.want_pages.insert(rel.to_path_buf(), name.to_string());
            }
        }
    }

    /// A result asks for the page with the id `id` of the diagram `rel`: as [`DiagramTabs::ask_page`], by the id the index carries beside the line (EXT-363).
    pub(crate) fn ask_page_id(&mut self, rel: &Path, id: &str) {
        match self.tabs.get_mut(rel) {
            Some(tab) => tab.want_page_id = Some(id.to_string()),
            None => {
                self.want_page_ids.insert(rel.to_path_buf(), id.to_string());
            }
        }
    }

    /// The id of the page asked for `rel` that its tab has not taken yet, for a test.
    #[cfg(test)]
    pub(crate) fn page_id_asked(&self, rel: &Path) -> Option<&str> {
        self.want_page_ids.get(rel).map(String::as_str).or_else(|| self.tabs.get(rel).and_then(|t| t.want_page_id.as_deref()))
    }

    pub(super) fn tab_mut(&mut self, rel: &Path) -> Option<&mut DiagramTab> {
        self.tabs.get_mut(rel)
    }

    pub(super) fn all_mut(&mut self) -> impl Iterator<Item = &mut DiagramTab> {
        self.tabs.values_mut()
    }

    /// The diagrams with edits that are not written, by path.
    pub(super) fn dirty(&self) -> impl Iterator<Item = (&PathBuf, &DiagramTab)> {
        self.tabs.iter().filter(|(_, t)| t.dirty())
    }

    /// The diagrams whose save is on its way.
    pub(super) fn saving(&self) -> impl Iterator<Item = &PathBuf> {
        self.tabs.iter().filter(|(_, t)| t.doc.as_ref().is_some_and(edit::Doc::saving)).map(|(r, _)| r)
    }

    pub(super) fn get(&self, rel: &Path) -> Option<&DiagramTab> {
        self.tabs.get(rel)
    }

    /// When each diagram that waits for a save is due (not one whose answer is on its way: that wakes the window).
    pub(super) fn due(&self, wait: Duration, limit: Duration) -> impl Iterator<Item = (PathBuf, Instant)> + '_ {
        self.dirty().filter_map(move |(rel, t)| t.doc.as_ref().filter(|d| d.changed() && !d.waits()).map(|d| (rel.clone(), if d.save_wanted() { d.last_edit } else { d.retry.due(d.last_edit, wait, limit) })))
    }

    /// The tab of `rel` is made anew with its next frame, from the file on disk.
    pub(super) fn forget(&mut self, rel: &Path) {
        self.tabs.remove(rel);
    }

    /// The tabs of files at or below `rel` are gone (the file went to the trash): their sessions end.
    pub(crate) fn drop_below(&mut self, rel: &Path) {
        self.tabs.retain(|k, _| !k.starts_with(rel));
        self.want_pages.retain(|k, _| !k.starts_with(rel));
        self.want_page_ids.retain(|k, _| !k.starts_with(rel));
    }

    /// Every tab is gone (the vault is left): every session ends, and so do the jobs of the embeds (EXT-470).
    pub(crate) fn clear(&mut self) {
        self.tabs.clear();
        // (a page a link asked for belongs to the vault that was left: a file of the same name in the next one must not jump to it)
        self.want_pages.clear();
        self.want_page_ids.clear();
        self.drop_making();
        crate::diagram_embed::service().cancel_all();
    }

    /// The sessions' service, made when there is none.
    fn ensure_diagrams(&mut self, data_root: &Path, ctx: &Context) {
        if self.diagrams.is_none() {
            let wake = ctx.clone();
            let waker: Waker = Arc::new(move || wake.request_repaint());
            self.diagrams = Some(Arc::new(Diagrams::system(data_root, waker)));
        }
    }

    /// Gives the embeds and the exports their source of pages and the registry as it is now (EXT-362): the source is made once over the sessions' service, and told again only when the
    /// registry was made again. A helper that turned out not to speak the feature makes the registry old.
    fn give_pages(&mut self, formats: &Arc<Formats>) {
        let Some(diagrams) = self.diagrams.as_ref() else { return };
        let pages = self.pages.get_or_insert_with(|| {
            let pages = Arc::new(DiagramPages::new(Arc::clone(diagrams), Arc::clone(formats)));
            crate::diagram_embed::service().set_source(Some(pages.clone()));
            pages
        });
        if self.given.as_ref().is_none_or(|g| !Arc::ptr_eq(g, formats)) {
            pages.set_formats(Arc::clone(formats));
            self.given = Some(Arc::clone(formats));
        }
        if pages.take_stale() {
            self.registry = None;
        }
    }

    /// A file or folder moved: the tab goes with its file and keeps its session, page, view and layers.
    pub(crate) fn paths(&self) -> impl Iterator<Item = &PathBuf> {
        self.tabs.keys()
    }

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
        self.diagrams = Some(Arc::new(diagrams));
        self.registry = None;
    }

    /// How many tabs hold a session, for a test.
    #[cfg(test)]
    pub(crate) fn open_tabs(&self) -> usize {
        self.tabs.len()
    }
}

impl ShaleApp {
    /// Each frame: the embeds and the exports are given their source of pages and the registry of the formats (EXT-362). Cheap when nothing changed: the registry is looked at in place.
    pub(crate) fn diagram_embed_tick(&mut self, ctx: &Context) {
        self.diagram_tabs.ensure_diagrams(self.addons_app.data_root(), ctx);
        let formats = self.diagram_formats();
        self.diagram_tabs.give_pages(&formats);
        // (the icon of the ribbon and the command show only while a new file can be made, EXT-513)
        self.side.new_diagram = formats.creatable().next().is_some();
        self.diagram_new_tick();
    }

    /// The registry of the file formats of the installed add-ons.
    fn diagram_formats(&mut self) -> Arc<Formats> {
        let formats = self.diagram_tabs.formats(&self.addons_app, &self.cfg.enabled_addons);
        for notice in self.diagram_tabs.take_notices() {
            self.toast(notice);
        }
        formats
    }

    /// Make diagram items of the dropped or chosen files that a format claims (EXT-519).
    pub(crate) fn diagram_import_items(&mut self, items: &mut Vec<crate::import::Item>) {
        let formats = self.diagram_formats();
        crate::import::diagram_items(items, &|p| formats.format_for(p).map(|m| m.suffix.to_string()));
    }

    /// Whether `rel`, a file of the kind `kind`, opens in the diagram tab (EXT-378, EXT-365): a usable format claims it, or an add-on claims it, cannot open it now and the file has no
    /// meaning of its own (then the tab shows the note). A file that is a picture, a PDF, a sound or a video by its last suffix (`a.boxes.png`) stays that when no add-on opens it, and
    /// a text file (`a.boxes.txt`) stays a text file. The one question `open` asks the registry; `kind_of` is not touched.
    pub(crate) fn diagram_claims(&mut self, rel: &Path, kind: FileKind) -> bool {
        let formats = self.diagram_formats();
        formats.format_for(rel).is_some() || (kind == FileKind::Other && crate::media::media_kind(rel).is_none() && formats.unavailable_for(rel).is_some())
    }

    /// A link `[[x.drawio#Page name]]` to `rel`, which is already open or opening: when a usable format or an add-on claims the file, its tab is asked for the page and this says so (the
    /// caller then has nothing more to do); any other file is not a diagram and keeps the rules of its kind.
    pub(crate) fn diagram_goto(&mut self, rel: &Path, page: &str) -> bool {
        let kind = self.vault.as_ref().and_then(|v| v.file(rel)).map(|f| f.kind);
        let diagram = matches!(kind, Some(FileKind::Text | FileKind::Other)) && kind.is_some_and(|k| self.diagram_claims(rel, k));
        if diagram {
            self.diagram_tabs.ask_page(rel, page.trim());
        }
        diagram
    }

    /// A diagram tab that comes back (a restored tab, a reopened closed tab, a tab opened in a split): it is a diagram tab again whatever the registry says (it then shows the
    /// diagram, the note of EXT-365 or that no add-on opens the file) and **never** starts the system's program, which `open` does for a file nobody claims (EXT-378).
    pub(crate) fn reopen_diagram(&mut self, rel: &Path, new_tab: bool) {
        self.show_view(View::Diagram(rel.to_path_buf()), new_tab);
        self.remember_open_files();
    }

    /// The tab of the diagram `rel` (a frame of the layout). The session starts here, with the first frame the tab is shown in: a restored tab that is never shown starts no helper.
    pub(crate) fn diagram_view(&mut self, ui: &mut Ui, rel: PathBuf) {
        self.unplaced_bar(ui, &rel);
        let Some(vault) = &*self.vault else { return };
        let abs = vault.abs(&rel);
        let indexed = vault.file(&rel).and_then(|f| f.modified);
        let ctx = ui.ctx().clone();
        self.diagram_tabs.ensure_diagrams(self.addons_app.data_root(), &ctx);
        let formats = self.diagram_formats();
        // (only the focused pane reads the keys: with two panes side by side, plus and Page down change one diagram)
        let keys_ok = self.modal.is_none() && self.panes.drawn() == self.panes.focused && ctx.memory(|m| m.focused().is_none());
        let tabs = &mut self.diagram_tabs;
        let Some(diagrams) = tabs.diagrams.as_ref() else { return };
        let tab = tabs.tabs.entry(rel.clone()).or_insert_with(|| DiagramTab::new(rel.clone(), indexed));
        if let Some(name) = tabs.want_pages.remove(&rel) {
            tab.want_page = Some(name);
        }
        if let Some(id) = tabs.want_page_ids.remove(&rel) {
            tab.want_page_id = Some(id);
        }
        let env = Env { formats: &formats, diagrams, data: self.addons_app.data_root(), recovery: &self.recovery.root, abs: &abs, indexed, ctx: &ctx };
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
            Out::Save => {
                if let Some(tree) = self.hold_sync_tree_following() {
                    tree.own_save();
                    self.save_diagram(&tree, rel);
                } else {
                    self.toast(crate::i18n::tr("flush-busy"));
                }
            }
            Out::SaveSeparately => self.save_diagram_separately(rel),
            Out::Enable(id) => {
                if self.addons_apply(ctx, SettingsAction::Enable(id, true)) {
                    self.save_config();
                }
            }
            Out::AddonPage(id) => self.open_addon_page(&id, None),
        }
    }

    /// The last tab of a diagram was closed: its session ends (the state is dropped, which closes it). A diagram with edits that could not be written keeps them and its session.
    pub(crate) fn diagram_tab_closed(&mut self, view: &View) {
        if let View::Diagram(rel) = view {
            if !self.all_tabs().any(|t| t.view == *view) {
                // (edits keep the tab until they are written; `look_at_diagrams` asks about a save that did not work)
                if !self.is_dirty_at(rel) {
                    self.diagram_tabs.forget(rel);
                }
            }
        }
    }
}
