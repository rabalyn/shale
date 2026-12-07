//! The release notes of the program, read-only in a tab (UPD-031 to UPD-039, #1095): after an
//! update the tab opens by itself with the notes of every version since the last one that ran
//! here, Settings → Updates has "Open release notes" at any time, and an overview lists every
//! version with the day it ran here or the word skipped.
//!
//! - `changelog`: the `CHANGELOG.md` of the build, packed into the program, unpacked and cut into
//!   its versions only when it is shown.
//! - `store`: the versions that ran on this computer, in Shale's data folder (not a vault's).
//! - `plan`: which versions open by themselves, and the lines of the overview.
//! - `page`: the markdown the reading view shows.
//! - `ui`: the tab, the start screen's page and the app's part of it.
//!
//! The tab belongs to no vault and works with none open: it is [`crate::app::View::ReleaseNotes`],
//! which has no path, so no index, search, sync, backlinks or recent files ever see it.

pub mod changelog;
pub mod page;
pub mod plan;
pub mod store;
mod ui;

#[cfg(test)]
mod ui_tests;

use crate::vault::Vault;
use changelog::Section;
use std::path::PathBuf;

/// What the tab shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Page {
    /// Every version, each linked to its notes.
    Overview,
    /// The notes of these versions (names of sections, newest first).
    Versions(Vec<String>),
}

/// The state of the release notes in the window.
pub struct ReleaseNotes {
    /// The list of installed versions; none in tests and pictures, which never touch the person's file.
    path: Option<PathBuf>,
    saved: store::Saved,
    /// The list may be written (it was not made by a newer Shale).
    writable: bool,
    /// The version that runs.
    pub running: String,
    pub page: Page,
    /// The versions to open the tab with, decided at the start and not shown yet.
    pub pending: Option<Vec<String>>,
    /// The notes are on the start screen, because no vault is open.
    pub on_start_screen: bool,
    /// Something of the stored list the person should hear of.
    pub problem: Option<String>,
    /// The changelog cut into versions, read when the notes are first shown and dropped when they are not shown any more.
    sections: Option<Vec<Section>>,
    /// What the reading view shows for `page`, with the page it was made for.
    shown: Option<(Page, String)>,
    /// The reading view wants a vault; the notes are in none, so it gets an empty one.
    empty_vault: Vault,
}

impl Default for ReleaseNotes {
    /// The state of a window that touches no file of the machine and opens nothing by itself (tests, pictures).
    fn default() -> Self {
        ReleaseNotes {
            path: None,
            saved: store::Saved::default(),
            writable: false,
            running: crate::update::CURRENT.to_string(),
            page: Page::Overview,
            pending: None,
            on_start_screen: false,
            problem: None,
            sections: None,
            shown: None,
            empty_vault: Vault::default(),
        }
    }
}

impl ReleaseNotes {
    /// The start of the program `running`: the list of `path` is read, the versions to open the tab with are decided
    /// (UPD-033; none when `open_after_update` is off, UPD-037), and `running` is put in the list, which is written
    /// again (UPD-032). `fresh`: this is the first start of a new install.
    pub fn start(path: PathBuf, running: &str, fresh: bool, open_after_update: bool, now: i64) -> ReleaseNotes {
        let loaded = store::load(&path);
        let mut notes = ReleaseNotes { path: Some(path), saved: loaded.value, writable: loaded.writable, running: running.to_string(), problem: loaded.problem, ..ReleaseNotes::default() };
        // the usual start, the same version again, shows nothing and does not even unpack the changelog
        if open_after_update && plan::may_show(&notes.saved, running, fresh) {
            let sections = changelog::sections(&changelog::text());
            let versions = plan::to_show(&notes.saved, running, fresh, &plan::names(&sections));
            notes.pending = Some(versions).filter(|v| !v.is_empty());
        }
        notes.saved.ran(running, now);
        notes.save();
        notes
    }

    fn save(&mut self) {
        if let Some(path) = &self.path {
            if let Err(e) = store::save(path, &self.saved, self.writable) {
                self.problem.get_or_insert(format!("The list of installed versions could not be saved: {e}"));
            }
        }
    }

    /// The changelog in versions (read now when it was not).
    fn sections(&mut self) -> &[Section] {
        self.sections.get_or_insert_with(|| changelog::sections(&changelog::text()))
    }

    /// The overview of every version with its mark.
    pub fn overview(&mut self) -> Vec<plan::Line> {
        let (saved, running) = (self.saved.clone(), self.running.clone());
        plan::overview(self.sections(), &saved, &running)
    }

    /// Make the markdown of the current page, once for each page; it is then `shown`.
    fn prepare(&mut self) {
        let Page::Versions(versions) = self.page.clone() else { return };
        if self.shown.as_ref().is_none_or(|(p, _)| *p != self.page) {
            let lines = self.overview();
            let text = page::markdown(self.sections(), &versions, &lines);
            self.shown = Some((self.page.clone(), text));
        }
    }

    /// The notes are not shown any more: the unpacked changelog and the page made of it go.
    pub fn release_memory(&mut self) {
        self.sections = None;
        self.shown = None;
    }

    /// Whether the changelog is unpacked now.
    pub fn is_loaded(&self) -> bool {
        self.sections.is_some()
    }

    /// Show the overview.
    pub fn show_overview(&mut self) {
        self.page = Page::Overview;
    }

    /// Show the notes of `versions`.
    pub fn show_versions(&mut self, versions: Vec<String>) {
        self.page = Page::Versions(versions);
    }
}
