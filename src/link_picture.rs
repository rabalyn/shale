//! The small pictures of link sources (EXT-458, EXT-459): the rows after `[[` and the link cards show them, one store for both. It is
//! kept in memory only, at most [`MAX_PICTURES`] of them. What is drawn notes a wish ([`Pictures::want`]); the window takes the wishes
//! ([`Pictures::take_due`]), asks the add-on and hands the answer back ([`Pictures::answered`]). Nothing here asks anything itself.

use crate::jobs;
use crate::limits::{decode_small_image, load_texture, MAX_LINK_PICTURE_SIDE};
use crate::link_card::Key;
use eframe::egui;
use shale_source_protocol::MAX_LINK_PICTURE;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};

/// The most requests out for one add-on, a picture being decoded counting as out.
pub const MAX_OUT: usize = 2;
/// The most pictures kept; the least recently used goes first.
pub const MAX_PICTURES: usize = 48;
/// How long a picture that failed is not asked again.
pub const RETRY_SECS: i64 = 300;
/// The longest side of a kept picture.
const KEPT_SIDE: u32 = 512;

/// Where a picture is drawn: a row of the list waits until the list came to rest, a card does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum At {
    Row,
    Card,
}

/// What to draw for a picture.
pub enum Shown {
    /// There is none: it failed, the key may not, or the source has none.
    Nothing,
    /// It is not here yet.
    Space,
    Here(egui::TextureHandle),
}

/// Why there are no bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    Failed,
    /// The key of the account lacks the permission: no picture of it is asked again.
    Forbidden,
}

enum State {
    /// Out, or being decoded, under this number.
    Asked(u64),
    Decoded(egui::ColorImage),
    Texture(egui::TextureHandle),
    /// Since when (the caller's clock).
    Failed(i64),
}

struct Entry {
    state: State,
    used: u64,
}

#[derive(Default)]
struct Inner {
    entries: HashMap<Key, Entry>,
    /// Add-on and account whose key may not.
    denied: HashSet<(String, String)>,
    /// What was drawn since the last take, in the order drawn.
    wished: Vec<(Key, At)>,
    /// What the take before found wished: a wish that stays asks for no further frame.
    before: HashSet<Key>,
    clock: u64,
    numbers: u64,
}

impl Inner {
    fn out(&self, addon: &str) -> usize {
        self.entries.iter().filter(|(k, e)| k.addon == addon && matches!(e.state, State::Asked(_))).count()
    }

    fn trim(&mut self) {
        while self.entries.len() > MAX_PICTURES {
            let oldest = self.entries.iter().filter(|(_, e)| !matches!(e.state, State::Asked(_))).min_by_key(|(_, e)| e.used).map(|(k, _)| k.clone());
            let Some(key) = oldest else { return };
            self.entries.remove(&key);
        }
    }

    /// Notes a wish; true when it is a new reason for another frame.
    fn wish(&mut self, key: &Key, at: At) -> bool {
        if self.wished.iter().any(|(k, a)| k == key && *a == at) {
            return false;
        }
        self.wished.push((key.clone(), at));
        !self.before.contains(key)
    }

    /// Whether the request `number` for `key` is still the one that is awaited.
    fn awaited(&mut self, key: &Key, number: u64) -> Option<&mut Entry> {
        self.entries.get_mut(key).filter(|e| matches!(e.state, State::Asked(n) if n == number))
    }
}

/// The size of `texture` fitted into `within`, its aspect kept.
pub fn fitted(texture: &egui::TextureHandle, within: egui::Vec2) -> egui::Vec2 {
    let size = texture.size_vec2();
    size * (within.x / size.x).min(within.y / size.y)
}

/// The store; a cheap handle, the clones share it.
#[derive(Clone, Default)]
pub struct Pictures(Arc<Mutex<Inner>>);

impl Pictures {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What to draw for the picture `key`, which is shown now; a missing one is wished for. `now` is the caller's clock in seconds.
    pub fn want(&self, ctx: &egui::Context, key: &Key, at: At, now: i64) -> Shown {
        let (shown, wake) = {
            let mut inner = self.lock();
            if inner.denied.contains(&(key.addon.clone(), key.account.clone())) {
                return Shown::Nothing;
            }
            inner.clock += 1;
            let used = inner.clock;
            let Some(entry) = inner.entries.get_mut(key) else {
                let wake = inner.wish(key, at);
                drop(inner);
                if wake {
                    ctx.request_repaint();
                }
                return Shown::Space;
            };
            entry.used = used;
            if let State::Decoded(image) = &mut entry.state {
                let image = std::mem::replace(image, egui::ColorImage::new([1, 1], vec![egui::Color32::TRANSPARENT]));
                entry.state = State::Texture(load_texture(ctx, "link-picture", image, egui::TextureOptions::LINEAR));
            }
            if matches!(entry.state, State::Failed(since) if now.saturating_sub(since) >= RETRY_SECS) {
                (Shown::Nothing, inner.wish(key, at))
            } else {
                match &entry.state {
                    State::Texture(texture) => (Shown::Here(texture.clone()), false),
                    State::Failed(_) => (Shown::Nothing, false),
                    State::Asked(_) | State::Decoded(_) => (Shown::Space, false),
                }
            }
        };
        if wake {
            ctx.request_repaint();
        }
        shown
    }

    /// The wishes noted since the last take that `may` allows, at most [`MAX_OUT`] out for one add-on: each is out now, under the number
    /// given. The others are dropped; the next frame that draws them notes them again.
    pub fn take_due(&self, may: impl Fn(&Key, At) -> bool) -> Vec<(Key, u64)> {
        let mut inner = self.lock();
        let wished = std::mem::take(&mut inner.wished);
        inner.before = wished.iter().map(|(k, _)| k.clone()).collect();
        let mut due = Vec::new();
        for (key, at) in wished {
            let asked = matches!(inner.entries.get(&key).map(|e| &e.state), Some(State::Asked(_) | State::Decoded(_) | State::Texture(_)));
            if asked || inner.denied.contains(&(key.addon.clone(), key.account.clone())) || !may(&key, at) || inner.out(&key.addon) >= MAX_OUT {
                continue;
            }
            inner.numbers += 1;
            inner.clock += 1;
            let (number, used) = (inner.numbers, inner.clock);
            inner.entries.insert(key.clone(), Entry { state: State::Asked(number), used });
            due.push((key, number));
        }
        inner.trim();
        due
    }

    /// The answer of the request `number`. The bytes are decoded off the window's thread, then `wake` is called; an answer for a
    /// request that was forgotten meanwhile is dropped.
    pub fn answered(&self, key: &Key, number: u64, result: Result<Vec<u8>, Refused>, now: i64, wake: impl FnOnce() + Send + 'static) {
        let bytes = {
            let mut inner = self.lock();
            if inner.awaited(key, number).is_none() {
                return;
            }
            match result {
                Ok(bytes) => Some(bytes),
                Err(Refused::Failed) => {
                    if let Some(entry) = inner.awaited(key, number) {
                        entry.state = State::Failed(now);
                    }
                    None
                }
                Err(Refused::Forbidden) => {
                    inner.entries.remove(key);
                    inner.denied.insert((key.addon.clone(), key.account.clone()));
                    None
                }
            }
        };
        let Some(bytes) = bytes else {
            wake();
            return;
        };
        let (store, key) = (self.clone(), key.clone());
        jobs::run(
            move || decode(&bytes),
            move |decoded| {
                if let Some(entry) = store.lock().awaited(&key, number) {
                    entry.state = decoded.ok().flatten().map_or(State::Failed(now), State::Decoded);
                }
                wake();
            },
        );
    }

    fn keep(&self, keep: impl Fn(&str, &str) -> bool) {
        let mut inner = self.lock();
        inner.entries.retain(|k, _| keep(&k.addon, &k.account));
        inner.wished.retain(|(k, _)| keep(&k.addon, &k.account));
        inner.before.retain(|k| keep(&k.addon, &k.account));
        inner.denied.retain(|(addon, account)| keep(addon, account));
    }

    /// Drops everything of an account.
    pub fn forget_account(&self, addon: &str, account: &str) {
        self.keep(|a, id| a != addon || id != account);
    }

    /// Drops everything of an add-on.
    pub fn forget_addon(&self, addon: &str) {
        self.keep(|a, _| a != addon);
    }

    /// Drops everything; the numbers of the requests go on, so a late answer matches none.
    pub fn clear(&self) {
        self.keep(|_, _| false);
    }
}

fn decode(bytes: &[u8]) -> Option<egui::ColorImage> {
    if bytes.len() > MAX_LINK_PICTURE {
        return None;
    }
    let image = decode_small_image(bytes, MAX_LINK_PICTURE_SIDE)?;
    let image = if image.width() > KEPT_SIDE || image.height() > KEPT_SIDE { image.thumbnail(KEPT_SIDE, KEPT_SIDE) } else { image };
    let rgba = image.to_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw()))
}

#[cfg(test)]
#[path = "link_picture_tests.rs"]
mod tests;
