//! Pictures and files of messages. The source decrypts them and delivers the bytes
//! (`ChatUpdate::Media`); this cache keeps them in a folder (`~/.cache/shale/chat/<hash>.<ext>`)
//! and the view shows pictures from the file as a texture (`media::texture`), like the pictures
//! of the feeds (`social/images.rs`, CHAT-107). Nothing here waits: an address that is not here is
//! reported as loading, and asked for once.

use super::{MediaKey, Waker};
use crate::social::images::{fnv, sniff};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MediaState {
    /// asked for, not here yet
    Loading,
    Ready(PathBuf),
    Failed(String),
}

type Slots = Arc<Mutex<HashMap<String, MediaState>>>;

pub struct MediaCache {
    dir: PathBuf,
    slots: Slots,
    wake: Waker,
}

/// The file types the cache writes: the pictures it can show, and `bin` for anything else.
const EXTS: [&str; 6] = ["png", "jpg", "webp", "bmp", "gif", "bin"];

fn slot_id(account: &str, key: &MediaKey) -> String {
    format!("{account}\n{}", key.0)
}

impl MediaCache {
    /// `wake` is called whenever a file is written or a fetch failed.
    pub fn new(dir: PathBuf, wake: Waker) -> MediaCache {
        MediaCache { dir, slots: Slots::default(), wake }
    }

    /// Where this media file is. The second value is true the first time it is not here: the
    /// caller asks the source for it (once). A file left in the folder by an earlier run is here.
    pub fn lookup(&self, account: &str, key: &MediaKey) -> (MediaState, bool) {
        let id = slot_id(account, key);
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = slots.get(&id) {
            return (s.clone(), false);
        }
        if let Some(p) = self.on_disk(&id) {
            slots.insert(id, MediaState::Ready(p.clone()));
            return (MediaState::Ready(p), false);
        }
        slots.insert(id, MediaState::Loading);
        (MediaState::Loading, true)
    }

    /// Where this media file is without asking for it: None when it is not here and not on its way.
    pub fn peek(&self, account: &str, key: &MediaKey) -> Option<MediaState> {
        let id = slot_id(account, key);
        let slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        slots.get(&id).cloned().or_else(|| self.on_disk(&id).map(MediaState::Ready))
    }

    fn on_disk(&self, id: &str) -> Option<PathBuf> {
        let stem = format!("{:016x}", fnv(id));
        EXTS.iter().map(|e| self.dir.join(format!("{stem}.{e}"))).find(|p| p.is_file())
    }

    /// The source's answer: write the bytes into the folder on a worker thread, then the file is here.
    pub fn store(&self, account: &str, key: &MediaKey, result: Result<Vec<u8>, String>) {
        let id = slot_id(account, key);
        let (slots, wake, dir) = (self.slots.clone(), self.wake.clone(), self.dir.clone());
        let write = move |bytes: Vec<u8>| -> Result<PathBuf, String> {
            let path = dir.join(format!("{:016x}.{}", fnv(&id), sniff(&bytes).unwrap_or("bin")));
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            crate::fsutil::write_atomic(&path, &bytes).map_err(|e| e.to_string())?;
            Ok(path)
        };
        let id = slot_id(account, key);
        let done = move |r: Result<PathBuf, String>| {
            slots.lock().unwrap_or_else(|e| e.into_inner()).insert(id, r.map(MediaState::Ready).unwrap_or_else(MediaState::Failed));
            wake();
        };
        match result {
            Ok(bytes) => crate::jobs::run(move || write(bytes), move |r| done(r.and_then(|r| r))),
            Err(e) => done(Err(e)),
        }
    }

    /// Forget a failure, so that the next look asks again.
    pub fn retry(&self, account: &str, key: &MediaKey) {
        let id = slot_id(account, key);
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(slots.get(&id), Some(MediaState::Failed(_))) {
            slots.remove(&id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{Duration, Instant};

    fn cache(dir: &Path) -> (MediaCache, Arc<AtomicU32>) {
        let woken = Arc::new(AtomicU32::new(0));
        let w = woken.clone();
        (
            MediaCache::new(
                dir.to_path_buf(),
                Arc::new(move || {
                    w.fetch_add(1, Ordering::SeqCst);
                }),
            ),
            woken,
        )
    }

    fn wait_for(c: &MediaCache, account: &str, key: &MediaKey) -> MediaState {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            let (s, _) = c.lookup(account, key);
            if s != MediaState::Loading || Instant::now() > end {
                return s;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    // spec: CHAT-107
    #[test]
    fn a_media_file_is_asked_for_once_stored_on_disk_and_found_by_a_new_cache() {
        let dir = test_dir::TestDir::new("chat-media");
        let (c, woken) = cache(&dir);
        let key = MediaKey("mxc://x/pic".into());
        assert_eq!(c.lookup("a", &key), (MediaState::Loading, true), "the first look asks");
        assert_eq!(c.lookup("a", &key), (MediaState::Loading, false), "the second does not");
        c.store("a", &key, Ok(b"\x89PNG-pretend".to_vec()));
        let MediaState::Ready(path) = wait_for(&c, "a", &key) else { panic!("not stored") };
        assert!(path.extension().is_some_and(|e| e == "png"), "{path:?}");
        assert_eq!(std::fs::read(&path).unwrap(), b"\x89PNG-pretend");
        assert!(woken.load(Ordering::SeqCst) >= 1, "the window is woken");
        // another account's file of the same address is another file
        assert_eq!(c.lookup("b", &key), (MediaState::Loading, true));
        // a new run finds the file without asking
        let (again, _) = cache(&dir);
        assert_eq!(again.lookup("a", &key), (MediaState::Ready(path), false));
    }

    // spec: CHAT-107
    #[test]
    fn a_file_that_is_no_picture_is_kept_as_bin_and_a_failure_can_be_retried() {
        let dir = test_dir::TestDir::new("chat-media-bin");
        let (c, _) = cache(&dir);
        let (pdf, bad) = (MediaKey("mxc://x/pdf".into()), MediaKey("mxc://x/bad".into()));
        assert_eq!(c.peek("a", &pdf), None, "a look that does not ask");
        assert_eq!(c.peek("a", &pdf), None);
        c.lookup("a", &pdf);
        assert_eq!(c.peek("a", &pdf), Some(MediaState::Loading));
        c.store("a", &pdf, Ok(b"%PDF-1.7".to_vec()));
        let MediaState::Ready(p) = wait_for(&c, "a", &pdf) else { panic!("not stored") };
        assert!(p.extension().is_some_and(|e| e == "bin"));
        c.lookup("a", &bad);
        c.store("a", &bad, Err("no such media".into()));
        assert_eq!(wait_for(&c, "a", &bad), MediaState::Failed("no such media".into()));
        c.retry("a", &pdf);
        assert!(matches!(c.lookup("a", &pdf).0, MediaState::Ready(_)), "a file that is here is not asked for again");
        c.retry("a", &bad);
        assert_eq!(c.lookup("a", &bad), (MediaState::Loading, true), "after a retry the next look asks again");
    }
}
