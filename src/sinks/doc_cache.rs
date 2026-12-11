//! The trees of notes kept between two plans (EXT-149, XWIKI-098): the marks of the file list work out the hash of every chosen note's plan entry, which is
//! the hash of the note's tree as JSON, so a pass would parse every note again. A tree is kept by the note's key, its size and its modified time and the
//! fingerprint of what the tree may name (the notes and files of the plan, the diagrams that were drawn): a pass builds only the trees of the notes
//! that changed, and says how many it built, so a test counts work and never time (DEV-130).

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::SystemTime;

/// One tree and what it was made from.
struct Cached {
    size: u64,
    modified: SystemTime,
    fingerprint: u64,
    json: Vec<u8>,
    warnings: Vec<String>,
}

/// The kept trees, by the key of the note.
#[derive(Default)]
pub struct DocCache {
    entries: Mutex<HashMap<String, Cached>>,
    builds: AtomicUsize,
}

impl DocCache {
    /// The tree of the note `key` whose file is `file`: the kept one when the file has the size and modified time it had and `fingerprint` is the same,
    /// else `make` builds it and it is kept. A file whose size or time cannot be read is built each time.
    pub fn get(&self, key: &str, file: &Path, fingerprint: u64, make: impl FnOnce() -> (Vec<u8>, Vec<String>)) -> (Vec<u8>, Vec<String>) {
        let stamp = std::fs::metadata(file).ok().and_then(|m| m.modified().ok().map(|t| (m.len(), t)));
        if let Some((size, modified)) = stamp {
            let kept = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(c) = kept.get(key).filter(|c| c.size == size && c.modified == modified && c.fingerprint == fingerprint) {
                return (c.json.clone(), c.warnings.clone());
            }
        }
        let (json, warnings) = make();
        self.builds.fetch_add(1, Ordering::SeqCst);
        if let Some((size, modified)) = stamp {
            self.entries.lock().unwrap_or_else(|e| e.into_inner()).insert(key.to_string(), Cached { size, modified, fingerprint, json: json.clone(), warnings: warnings.clone() });
        }
        (json, warnings)
    }

    /// How many trees were built, not taken from the cache (what a test counts, DEV-130).
    #[cfg(test)]
    pub fn builds(&self) -> usize {
        self.builds.load(Ordering::SeqCst)
    }
}

/// A fingerprint of a list of words, in the order given.
pub fn fingerprint<'a>(words: impl IntoIterator<Item = &'a str>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for w in words {
        w.hash(&mut h);
    }
    h.finish()
}

#[cfg(test)]
#[path = "doc_cache_tests.rs"]
mod tests;
