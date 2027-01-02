//! What the window knows of the installed add-ons, kept (EXT-155, #1200): the list of what is installed and the manifest of each add-on are
//! read from the installer **once** and handed out from memory, so the work of every frame (the sinks, the marks, the note bar, the settings
//! pages) reads no add-on file. The installed set changes only through the app's own install path (and at start), so that path calls
//! [`Cached::invalidate`]; nothing reads the disk to find out whether something changed.

#[cfg(test)]
use super::installer::Request;
use super::installer::{Installer, Kind, Shipped};
#[cfg(test)]
use super::store::{Installed, Outcome, Staged};
use crate::extension::texts;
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
    /// the manifests with texts of their own in English, read when a search first asks (LANG-028)
    english: RefCell<HashMap<String, Option<Manifest>>>,
    generation: Cell<u64>,
    /// the language the kept manifests were read in
    language: Cell<u64>,
    /// the generation and the switched-on add-ons the text spaces were last kept for
    followed: RefCell<Option<(u64, Vec<String>)>>,
}

impl Cached {
    pub fn new(inner: Box<dyn Installer>) -> Rc<Cached> {
        Rc::new(Cached { inner, installed: RefCell::new(None), manifests: RefCell::new(HashMap::new()), english: RefCell::new(HashMap::new()), generation: Cell::new(0), language: Cell::new(0), followed: RefCell::new(None) })
    }

    /// A number that changes whenever what was kept is dropped: what is derived from the list or the manifests is built again when it does.
    pub fn generation(&self) -> u64 {
        self.follow_language();
        self.generation.get()
    }

    /// Manifests with texts of their own are read again after a change of the language (LANG-028).
    fn follow_language(&self) {
        let now = crate::i18n::language_generation();
        if self.language.replace(now) != now && self.manifests.borrow().values().flatten().any(|m| !m.languages.is_empty()) {
            self.manifests.borrow_mut().clear();
            self.english.borrow_mut().clear();
            self.generation.set(self.generation.get() + 1);
        }
    }

    fn kept_installed(&self) -> Vec<Shipped> {
        self.installed.borrow_mut().get_or_insert_with(|| self.inner.installed()).clone()
    }

    fn kept_manifest(&self, id: &str) -> Option<Manifest> {
        self.follow_language();
        self.manifests.borrow_mut().entry(id.to_string()).or_insert_with(|| self.inner.manifest(id).inspect(|m| log_refused_links(id, m))).clone()
    }

    fn kept_english(&self, id: &str) -> Option<Manifest> {
        // (an add-on without texts of its own is not read again)
        if self.kept_manifest(id)?.languages.is_empty() {
            return None;
        }
        self.english.borrow_mut().entry(id.to_string()).or_insert_with(|| self.inner.english_manifest(id)).clone()
    }

    /// Every frame: the text spaces are those of the add-ons that are installed and switched on (#1230). True when an add-on
    /// has texts of its own and its manifest is to be read anew (another language, another installed set): what was made of
    /// the manifests is made again. It reads nothing while neither the generation nor the switches change.
    pub fn follow_texts(&self, enabled: &[String]) -> bool {
        let now = self.generation();
        if self.followed.borrow().as_ref().is_some_and(|(seen, on)| *seen == now && on == enabled) {
            return false;
        }
        let anew = self.followed.borrow().as_ref().is_none_or(|(seen, _)| *seen != now);
        let (mut on, mut installed, mut speaking) = (Vec::new(), Vec::new(), false);
        for shipped in self.kept_installed() {
            let languages = self.kept_manifest(&shipped.id).map(|m| m.languages).unwrap_or_default();
            if !languages.is_empty() {
                speaking = true;
                if enabled.contains(&shipped.id) {
                    on.extend(texts::package_of(self.inner.as_ref(), &shipped.id).map(|package| (package, languages)));
                }
            }
            installed.push(shipped.id);
        }
        texts::keep(&on, &installed);
        *self.followed.borrow_mut() = Some((now, enabled.to_vec()));
        anew && speaking
    }

    /// Drop what was kept: the installed set changed (an install, a removal, an update).
    #[cfg(test)]
    pub fn invalidate(&self) {
        *self.installed.borrow_mut() = None;
        self.manifests.borrow_mut().clear();
        self.english.borrow_mut().clear();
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
        self.kept_installed()
    }

    fn helper(&self, id: &str) -> Option<PathBuf> {
        self.inner.helper(id)
    }

    fn ships(&self, id: &str) -> bool {
        self.inner.ships(id)
    }

    fn manifest(&self, id: &str) -> Option<Manifest> {
        self.kept_manifest(id)
    }

    fn english_manifest(&self, id: &str) -> Option<Manifest> {
        self.kept_english(id)
    }
}
