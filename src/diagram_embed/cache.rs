//! The cache of pages by the digest of the file and the version of the add-on (EXT-362, EXT-388): the display list of a page and the bytes of its pictures, **in memory only**, never in the
//! vault and never on disk. Plain LRU, bounded by the number of pages, the items they hold and their bytes ([`Bounds`]); a page is never evicted by its own insert. The same file at the same
//! digest, add-on and version is the same page, so a second embed, an export, or the same embed after a restart of the window opens no second session.

use super::embedded::Embedded;
use super::source::PageSel;
use std::sync::Arc;

/// What a cached page is for: the bytes of the file (their SHA-256), the add-on that read it and its version, and the page.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PageKey {
    pub digest: String,
    pub addon: String,
    pub version: String,
    pub page: PageSel,
}

/// How much the cache keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    pub pages: usize,
    pub items: usize,
    pub bytes: usize,
}

impl Bounds {
    /// What the window keeps: 32 pages, 100,000 items, 256 MiB.
    pub const STANDARD: Bounds = Bounds { pages: 32, items: 100_000, bytes: 256 << 20 };
}

/// The pages, the one used longest ago first.
pub struct PageCache {
    bounds: Bounds,
    entries: Vec<(PageKey, Arc<Embedded>)>,
}

impl PageCache {
    pub fn new(bounds: Bounds) -> PageCache {
        PageCache { bounds, entries: Vec::new() }
    }

    /// The page, which becomes the one used last.
    pub fn get(&mut self, key: &PageKey) -> Option<Arc<Embedded>> {
        let at = self.entries.iter().position(|(k, _)| k == key)?;
        let entry = self.entries.remove(at);
        let page = Arc::clone(&entry.1);
        self.entries.push(entry);
        Some(page)
    }

    /// Keeps `page` as the one used last (a page of the same key is replaced) and lets the oldest go while the bounds are over; `page` itself stays.
    pub fn insert(&mut self, key: PageKey, page: Arc<Embedded>) {
        self.entries.retain(|(k, _)| *k != key);
        self.entries.push((key, page));
        while self.entries.len() > 1 && self.over() {
            self.entries.remove(0);
        }
    }

    /// The pages that are in the cache.
    pub fn pages(&self) -> impl Iterator<Item = &Arc<Embedded>> {
        self.entries.iter().map(|(_, e)| e)
    }

    /// Whether this very page (not a copy) is in the cache.
    pub fn holds(&self, page: &Arc<Embedded>) -> bool {
        self.pages().any(|e| Arc::ptr_eq(e, page))
    }

    fn over(&self) -> bool {
        let (items, bytes) = self.entries.iter().fold((0usize, 0usize), |(i, b), (_, e)| (i.saturating_add(e.cost().items), b.saturating_add(e.cost().bytes)));
        self.entries.len() > self.bounds.pages || items > self.bounds.items || bytes > self.bounds.bytes
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// The keys, the one used longest ago first, for a test.
    #[cfg(test)]
    pub fn keys(&self) -> Vec<PageKey> {
        self.entries.iter().map(|(k, _)| k.clone()).collect()
    }
}
