//! Pictures and files of messages, in memory only (CHAT-107). The source decrypts them and
//! delivers the bytes (`ChatUpdate::Media`); decrypted content is never written to disk here (it
//! may be stored as plaintext only after the person agreed, #762). The cache is bounded by bytes:
//! the least recently used entries go first, and all of an account's entries go with the account.
//! A picture is decoded on a worker thread and shown as a texture; the window never waits.

use super::{MediaKey, Waker};
use eframe::egui;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// How many bytes of media the cache keeps.
pub const MAX_BYTES: usize = 96 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MediaState {
    /// asked for, not here yet
    Loading,
    Ready,
    Failed(String),
}

enum Slot {
    Loading,
    Failed(String),
    Ready { bytes: Arc<Vec<u8>>, image: Option<egui::ColorImage>, texture: Option<egui::TextureHandle> },
}

#[derive(Default)]
struct Inner {
    slots: HashMap<String, (Slot, u64)>,
    clock: u64,
}

impl Inner {
    fn bytes(&self) -> usize {
        self.slots.values().map(|(s, _)| if let Slot::Ready { bytes, .. } = s { bytes.len() } else { 0 }).sum()
    }

    /// Drop the least recently used files until the bytes fit the limit.
    fn trim(&mut self, limit: usize) {
        while self.bytes() > limit {
            let oldest = self.slots.iter().filter(|(_, (s, _))| matches!(s, Slot::Ready { .. })).min_by_key(|(_, (_, used))| *used).map(|(k, _)| k.clone());
            match oldest {
                Some(k) => self.slots.remove(&k),
                None => return,
            };
        }
    }
}

pub struct MediaCache {
    inner: Arc<Mutex<Inner>>,
    limit: usize,
    wake: Waker,
}

fn slot_id(account: &str, key: &MediaKey) -> String {
    format!("{account}\n{}", key.0)
}

impl MediaCache {
    /// `wake` is called whenever a file has arrived or a fetch failed.
    pub fn new(limit: usize, wake: Waker) -> MediaCache {
        MediaCache { inner: Arc::default(), limit, wake }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn state_of(slot: &Slot) -> MediaState {
        match slot {
            Slot::Loading => MediaState::Loading,
            Slot::Failed(e) => MediaState::Failed(e.clone()),
            Slot::Ready { .. } => MediaState::Ready,
        }
    }

    /// Where this media file is. The second value is true the first time it is not here (or it was
    /// pushed out of the cache): the caller asks the source for it, once.
    pub fn lookup(&self, account: &str, key: &MediaKey) -> (MediaState, bool) {
        let id = slot_id(account, key);
        let mut g = self.lock();
        g.clock += 1;
        let now = g.clock;
        if let Some((s, used)) = g.slots.get_mut(&id) {
            *used = now;
            return (Self::state_of(s), false);
        }
        g.slots.insert(id, (Slot::Loading, now));
        (MediaState::Loading, true)
    }

    /// Where this media file is without asking for it: None when it is not here and not on its way.
    pub fn peek(&self, account: &str, key: &MediaKey) -> Option<MediaState> {
        self.lock().slots.get(&slot_id(account, key)).map(|(s, _)| Self::state_of(s))
    }

    /// The source's answer: a picture is decoded on a worker thread, then the file is here.
    pub fn store(&self, account: &str, key: &MediaKey, result: Result<Vec<u8>, String>) {
        let id = slot_id(account, key);
        let (inner, wake, limit) = (self.inner.clone(), self.wake.clone(), self.limit);
        let done = move |slot: Slot| {
            let mut g = inner.lock().unwrap_or_else(|e| e.into_inner());
            g.clock += 1;
            let now = g.clock;
            // an account that was removed meanwhile leaves no slot to fill
            if let Some(entry) = g.slots.get_mut(&id) {
                *entry = (slot, now);
                g.trim(limit);
            }
            drop(g);
            wake();
        };
        // the size the sender claims is no limit: what arrived is measured (SEC-046)
        let result = result.and_then(|bytes| if bytes.len() > crate::limits::MAX_CHAT_MEDIA_BYTES { Err("The file is too large to open here.".to_string()) } else { Ok(bytes) });
        match result {
            Ok(bytes) => crate::jobs::run(
                move || {
                    let image = crate::media::cover::decode(&bytes);
                    Slot::Ready { bytes: Arc::new(bytes), image, texture: None }
                },
                move |r| done(r.unwrap_or_else(Slot::Failed)),
            ),
            Err(e) => done(Slot::Failed(e)),
        }
    }

    /// Forget a failure, so that the next look asks again.
    pub fn retry(&self, account: &str, key: &MediaKey) {
        let id = slot_id(account, key);
        let mut g = self.lock();
        if matches!(g.slots.get(&id), Some((Slot::Failed(_), _))) {
            g.slots.remove(&id);
        }
    }

    /// The bytes of a file that is here (to save them).
    pub fn bytes(&self, account: &str, key: &MediaKey) -> Option<Arc<Vec<u8>>> {
        match self.lock().slots.get(&slot_id(account, key)) {
            Some((Slot::Ready { bytes, .. }, _)) => Some(bytes.clone()),
            _ => None,
        }
    }

    /// The texture of a picture that is here; None for a file that is no picture.
    pub fn texture(&self, ctx: &egui::Context, account: &str, key: &MediaKey) -> Option<egui::TextureHandle> {
        let id = slot_id(account, key);
        let mut g = self.lock();
        let Some((Slot::Ready { image, texture, .. }, _)) = g.slots.get_mut(&id) else { return None };
        if texture.is_none() {
            *texture = image.take().map(|i| crate::limits::load_texture(ctx, format!("chat:{id}"), i, egui::TextureOptions::LINEAR));
        }
        texture.clone()
    }

    /// Drop everything of an account (it was removed).
    pub fn forget_account(&self, account: &str) {
        let prefix = format!("{account}\n");
        self.lock().slots.retain(|k, _| !k.starts_with(&prefix));
    }

    /// The bytes kept now.
    #[cfg(test)]
    pub fn size(&self) -> usize {
        self.lock().bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{Duration, Instant};

    fn cache(limit: usize) -> (MediaCache, Arc<AtomicU32>) {
        let woken = Arc::new(AtomicU32::new(0));
        let w = woken.clone();
        (
            MediaCache::new(
                limit,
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

    fn put(c: &MediaCache, account: &str, key: &MediaKey, bytes: Vec<u8>) {
        c.lookup(account, key);
        c.store(account, key, Ok(bytes));
        assert_eq!(wait_for(c, account, key), MediaState::Ready);
    }

    // spec: CHAT-107
    #[test]
    fn a_media_file_is_asked_for_once_kept_in_memory_and_a_picture_has_a_texture() {
        let (c, woken) = cache(MAX_BYTES);
        let key = MediaKey("mxc://x/pic".into());
        assert_eq!(c.peek("a", &key), None, "a look that does not ask");
        assert_eq!(c.lookup("a", &key), (MediaState::Loading, true), "the first look asks");
        assert_eq!(c.lookup("a", &key), (MediaState::Loading, false), "the second does not");
        assert!(c.bytes("a", &key).is_none());
        let png = crate::chat::fake::picture("k");
        c.store("a", &key, Ok(png.clone()));
        assert_eq!(wait_for(&c, "a", &key), MediaState::Ready);
        assert_eq!(c.bytes("a", &key).as_deref(), Some(&png));
        assert!(woken.load(Ordering::SeqCst) >= 1, "the window is woken");
        let ctx = egui::Context::default();
        assert!(c.texture(&ctx, "a", &key).is_some(), "a picture shows");
        assert!(c.texture(&ctx, "a", &key).is_some(), "again from the same texture");
        // another account's file of the same address is another file
        assert_eq!(c.lookup("b", &key), (MediaState::Loading, true));
    }

    // spec: CHAT-107
    #[test]
    fn a_file_that_is_no_picture_has_bytes_and_no_texture_and_a_failure_can_be_retried() {
        let (c, _) = cache(MAX_BYTES);
        let (pdf, bad) = (MediaKey("mxc://x/pdf".into()), MediaKey("mxc://x/bad".into()));
        put(&c, "a", &pdf, b"%PDF-1.7".to_vec());
        assert!(c.texture(&egui::Context::default(), "a", &pdf).is_none());
        assert_eq!(c.bytes("a", &pdf).as_deref().map(Vec::as_slice), Some(&b"%PDF-1.7"[..]));
        c.lookup("a", &bad);
        c.store("a", &bad, Err("no such media".into()));
        assert_eq!(wait_for(&c, "a", &bad), MediaState::Failed("no such media".into()));
        c.retry("a", &pdf);
        assert_eq!(c.peek("a", &pdf), Some(MediaState::Ready), "a file that is here stays");
        c.retry("a", &bad);
        assert_eq!(c.lookup("a", &bad), (MediaState::Loading, true), "after a retry the next look asks again");
    }

    // spec: SEC-045
    #[test]
    fn sec_045_a_file_over_the_byte_cap_is_a_failure_whatever_size_the_sender_named() {
        let (c, _) = cache(usize::MAX / 2);
        let key = MediaKey("mxc://x/huge".into());
        c.lookup("a", &key);
        c.store("a", &key, Ok(vec![0; crate::limits::MAX_CHAT_MEDIA_BYTES + 1]));
        assert!(matches!(wait_for(&c, "a", &key), MediaState::Failed(m) if m.contains("too large")));
        assert!(c.bytes("a", &key).is_none());
    }

    // spec: CHAT-107
    #[test]
    fn the_cache_is_bounded_by_bytes_the_least_recently_used_goes_first_and_an_account_takes_its_files_along() {
        let (c, _) = cache(25);
        let key = |n: u8| MediaKey(format!("mxc://x/{n}"));
        put(&c, "a", &key(1), vec![1; 10]);
        put(&c, "a", &key(2), vec![2; 10]);
        c.lookup("a", &key(1));
        put(&c, "a", &key(3), vec![3; 10]);
        assert_eq!(c.size(), 20);
        assert_eq!(c.peek("a", &key(2)), None, "the one used least is gone");
        assert!(c.peek("a", &key(1)).is_some() && c.peek("a", &key(3)).is_some());
        assert_eq!(c.lookup("a", &key(2)), (MediaState::Loading, true), "a file that was pushed out is asked for again");
        put(&c, "b", &key(1), vec![9; 5]);
        c.forget_account("a");
        assert_eq!((c.size(), c.peek("a", &key(1)), c.peek("b", &key(1))), (5, None, Some(MediaState::Ready)));
        // an answer that comes after the account went is dropped
        c.store("a", &key(7), Ok(vec![7; 5]));
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(c.size(), 5);
    }
}
