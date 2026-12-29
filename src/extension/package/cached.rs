//! What the window knows of the installed add-ons, kept (EXT-155, #1200): the list of what is installed and the manifest of each add-on are
//! read from the installer **once** and handed out from memory, so the work of every frame (the sinks, the marks, the note bar, the settings
//! pages) reads no add-on file. The installed set changes only through the app's own install path (and at start), so that path calls
//! [`Cached::invalidate`]; nothing reads the disk to find out whether something changed.

#[cfg(test)]
use super::installer::Request;
use super::installer::{Installer, Kind, Shipped};
#[cfg(test)]
use super::store::{Installed, Outcome, Staged};
use shale_source_protocol::Manifest;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

/// The installer `inner` with its list and its manifests kept.
pub struct Cached {
    inner: Box<dyn Installer>,
    installed: RefCell<Option<Vec<Shipped>>>,
    manifests: RefCell<HashMap<String, Option<Manifest>>>,
    generation: Cell<u64>,
}

impl Cached {
    pub fn new(inner: Box<dyn Installer>) -> Rc<Cached> {
        Rc::new(Cached { inner, installed: RefCell::new(None), manifests: RefCell::new(HashMap::new()), generation: Cell::new(0) })
    }

    /// A number that changes whenever what was kept is dropped: what is derived from the list or the manifests is built again when it does.
    pub fn generation(&self) -> u64 {
        self.generation.get()
    }

    /// Drop what was kept: the installed set changed (an install, a removal, an update).
    #[cfg(test)]
    pub fn invalidate(&self) {
        *self.installed.borrow_mut() = None;
        self.manifests.borrow_mut().clear();
        self.generation.set(self.generation.get() + 1);
    }
}

/// The links of a manifest that were refused are logged once, when the manifest is read (EXT-240); the add-on loads all the same.
fn log_refused_links(id: &str, manifest: &Manifest) {
    let links = manifest.read_links();
    for refused in links.refused.iter().chain(&links.dropped_labels) {
        tracing::warn!(extension = %id, "a link is not shown: {}: {}", refused.name, refused.reason);
    }
}

impl Installer for Rc<Cached> {
    fn kind(&self) -> Kind {
        self.inner.kind()
    }

    #[cfg(test)]
    fn install(&self, request: &Request) -> Result<Outcome, String> {
        let out = self.inner.install(request);
        self.invalidate();
        out
    }

    #[cfg(test)]
    fn confirm(&self, staged: Staged) -> Result<Installed, String> {
        let out = self.inner.confirm(staged);
        self.invalidate();
        out
    }

    #[cfg(test)]
    fn cancel(&self, staged: Staged) {
        self.inner.cancel(staged);
    }

    fn installed(&self) -> Vec<Shipped> {
        self.installed.borrow_mut().get_or_insert_with(|| self.inner.installed()).clone()
    }

    fn helper(&self, id: &str) -> Option<PathBuf> {
        self.inner.helper(id)
    }

    fn ships(&self, id: &str) -> bool {
        self.inner.ships(id)
    }

    fn manifest(&self, id: &str) -> Option<Manifest> {
        self.manifests.borrow_mut().entry(id.to_string()).or_insert_with(|| self.inner.manifest(id).inspect(|m| log_refused_links(id, m))).clone()
    }
}
