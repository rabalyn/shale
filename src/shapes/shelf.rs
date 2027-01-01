//! The window's shape sets: loaded off the UI thread when a vault is open, again when the add-ons that are on change, and looked at again
//! when the window gets the focus back. A look compares names, sizes and times; only a change reads the files (SHAPE-026). A frame in
//! which nothing of this happened costs two comparisons.

use super::load::{self, Package};
use super::makers::Libraries;
use super::model::Catalogue;
use crate::busy::{Busy, Job, Key};
use std::path::{Path, PathBuf};
use std::sync::mpsc::TryRecvError;

/// The task of the load.
const SHAPES: Key = Key::new("shape-sets");

/// What a job brings: nothing when no file changed.
type Loaded = Option<(u64, Catalogue, Libraries)>;

/// The packages of the add-ons: those that are on, for the shapes, and all installed ones, for who made them (SHAPE-113).
pub struct Packages {
    pub on: Vec<Package>,
    pub installed: Vec<Package>,
}

impl From<Vec<Package>> for Packages {
    /// every installed one is on
    fn from(on: Vec<Package>) -> Packages {
        Packages { installed: on.clone(), on }
    }
}

/// What one frame sees of the window.
pub struct Now<'a> {
    pub vault: Option<&'a Path>,
    /// the add-ons that are on, and the generation of the installed ones
    pub enabled: &'a [String],
    pub installed: u64,
    pub focused: bool,
}

#[derive(Default)]
pub struct Shelf {
    /// the vault, the add-ons that are on and the installed set ([`Shelf::tick`]), as the packages were listed for
    asked: Option<(PathBuf, Vec<String>, u64)>,
    packages: Vec<Package>,
    installed: Vec<Package>,
    /// who made the sets of the vault and of every installed add-on
    makers: Libraries,
    job: Option<Job<Loaded>>,
    /// a look is due
    due: bool,
    had_focus: bool,
    /// the stamp of the files the catalogue was read from
    stamp: Option<u64>,
    catalogue: Catalogue,
    /// the sets of this vault were read once
    loaded: bool,
    /// counts every other catalogue, so a view knows when to make its lists again
    revision: u64,
}

impl Shelf {
    /// One step, every frame. `packages` is asked only when the vault, the add-ons that are on or the installed add-ons (their
    /// generation) are others than before.
    pub fn tick<P: Into<Packages>>(&mut self, now: Now, packages: impl FnOnce() -> P, busy: &Busy, notify: impl FnOnce() + Send + 'static) {
        let Now { vault, enabled, installed, focused } = now;
        let gained = focused && !self.had_focus;
        self.had_focus = focused;
        let Some(vault) = vault else {
            if self.asked.is_some() {
                *self = Shelf { had_focus: focused, revision: self.revision + 1, ..Shelf::default() };
            }
            return;
        };
        if !self.asked.as_ref().is_some_and(|(v, e, i)| v == vault && e == enabled && *i == installed) {
            // the sets of another vault are not this one's
            if self.asked.as_ref().is_some_and(|(v, ..)| v != vault) {
                self.catalogue = Catalogue::default();
                self.makers = Libraries::default();
                self.loaded = false;
                self.revision += 1;
            }
            self.asked = Some((vault.to_path_buf(), enabled.to_vec(), installed));
            let Packages { on, installed } = packages().into();
            (self.packages, self.installed) = (on, installed);
            self.stamp = None;
            self.job = None;
            self.due = true;
        }
        self.due |= gained;
        self.take();
        if self.due && self.job.is_none() {
            let (root, packages, installed, known) = (vault.to_path_buf(), self.packages.clone(), self.installed.clone(), self.stamp);
            let look = move || {
                let (listing, all) = (load::scan(&root, &packages), load::scan(&root, &installed));
                // one number for both: a change of either reads them again
                let stamp = listing.stamp().rotate_left(1) ^ all.stamp();
                (known != Some(stamp)).then(|| (stamp, load::read(listing), load::makers(all)))
            };
            // (none: the load of the vault that was left still runs; the next frame tries again)
            self.job = busy.spawn_quiet(SHAPES, "Reading shape libraries…", look, notify);
            self.due = self.job.is_none();
        }
    }

    /// Take in a finished job; what is new is said in the log, a broken file with its place and reason.
    fn take(&mut self) {
        let Some(job) = &self.job else { return };
        let done = match job.try_recv() {
            Ok(Ok(done)) => done,
            // a load that panicked keeps what was there
            Ok(Err(_)) | Err(TryRecvError::Disconnected) => None,
            Err(TryRecvError::Empty) => return,
        };
        self.job = None;
        let Some((stamp, catalogue, makers)) = done else { return };
        self.stamp = Some(stamp);
        self.loaded = true;
        if makers != self.makers || catalogue != self.catalogue {
            self.revision += 1;
        }
        self.makers = makers;
        if catalogue != self.catalogue {
            tracing::info!(sets = catalogue.sets.len(), shapes = catalogue.shapes(), "shape libraries read");
            for problem in &catalogue.problems {
                tracing::warn!(%problem, "shape library");
            }
            self.catalogue = catalogue;
        }
    }

    /// The sets as last read and their revision; none while they are still being read: until the first load of the vault is done,
    /// and while a look or a load is due or runs and there is no set yet. So "there is no library" is said only when that is
    /// settled. A catalogue with sets stays in use during a new read.
    pub fn current(&self) -> Option<(&Catalogue, u64)> {
        let settled = !self.due && self.job.is_none();
        (self.loaded && (settled || !self.catalogue.sets.is_empty())).then_some((&self.catalogue, self.revision))
    }

    /// Who made the sets, as last read, and their revision: for the line below a canvas and its window.
    pub fn makers(&self) -> Option<(&Libraries, u64)> {
        self.loaded.then_some((&self.makers, self.revision))
    }

    /// The same only when no load is due or running: for an export, which else reads them itself.
    pub fn settled_makers(&self) -> Option<&Libraries> {
        (self.loaded && !self.due && self.job.is_none()).then_some(&self.makers)
    }

    /// The catalogue once no load is due or running (tests).
    #[cfg(test)]
    pub fn settled(&self) -> Option<&Catalogue> {
        (self.stamp.is_some() && self.job.is_none() && !self.due).then_some(&self.catalogue)
    }
}
