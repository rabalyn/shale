//! The pictures of the page a diagram tab shows (EXT-374, EXT-380). When a page arrives the tab asks for **all** its pictures at once ([`Pictures::start`]); the bytes come from the
//! session's output folder through the worker of the add-on, are decoded **off the window's thread** (`jobs::spawn`, at most [`MAX_DECODING`] at a time, the rest wait their turn) and
//! become textures, at most [`MAX_TEXTURE_BYTES`] of them. A frame only asks [`Pictures::state`] what became of a file. Nothing here writes a file.
//!
//! **Gone.** A picture that the helper no longer has (it was started again, or the diagram was opened again, which empties the session's output folder) answers
//! [`DiagramError::Gone`]: the slot says so ([`Polled::gone`]) and the tab asks for the page again **once**; [`Pictures::start`] then asks for the pictures again and keeps what was
//! on screen until the new picture is there. Only `Gone` keeps an old picture: a new file that does not arrive, decode or fit is `Failed`, never the old picture shown as the new one.
//! A page that is not the one shown holds no textures ([`Pictures::release`]), so a tab never holds more than [`MAX_TEXTURE_BYTES`]. A second `Gone` is [`Pictures::give_up`]: the old picture stays when there is one, else the file is `Failed`, and the tab says so.

use crate::diagram::{decode_picture, PictureState};
use crate::extension::diagram::{DiagramError, Reply, Session};
use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions};
use shale_source_protocol::{DisplayPage, Picture, PictureMedia};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, TryRecvError};

/// The most distinct picture files of one page that are asked for; the rest are painted as failed.
pub(super) const MAX_PICTURES: usize = 256;

/// How many pictures are decoded at the same time.
pub(super) const MAX_DECODING: usize = 3;

/// The most bytes (RGBA) of textures one page holds.
pub(super) const MAX_TEXTURE_BYTES: usize = 128 << 20;

/// A texture and its size in bytes.
struct Held {
    handle: TextureHandle,
    bytes: usize,
}

/// What the picture of one file is now.
enum Slot {
    /// Asked for; `keep` is what was shown before (a reload), which stays on screen until the new picture is there.
    Fetching {
        reply: Reply<Vec<u8>>,
        media: PictureMedia,
        keep: Option<Held>,
    },
    /// The helper no longer has it (`DiagramError::Gone`).
    Gone {
        keep: Option<Held>,
    },
    /// The bytes are there and wait for a free decoder.
    Queued {
        bytes: Vec<u8>,
        media: PictureMedia,
        keep: Option<Held>,
    },
    Decoding {
        rx: Receiver<Result<Result<ColorImage, String>, String>>,
        keep: Option<Held>,
    },
    Ready(Held),
    Failed,
}

impl Slot {
    fn kept(&self) -> Option<&Held> {
        match self {
            Slot::Fetching { keep, .. } | Slot::Gone { keep } | Slot::Queued { keep, .. } | Slot::Decoding { keep, .. } => keep.as_ref(),
            Slot::Ready(held) => Some(held),
            Slot::Failed => None,
        }
    }

    #[cfg(test)]
    fn waiting(&self) -> bool {
        matches!(self, Slot::Fetching { .. } | Slot::Queued { .. } | Slot::Decoding { .. })
    }
}

/// What a poll found.
#[derive(Default)]
pub(super) struct Polled {
    /// Something moved: the window draws again.
    pub changed: bool,
    /// A picture answered `Gone`.
    pub gone: bool,
}

/// The pictures of one page, by file name.
#[derive(Default)]
pub(super) struct Pictures {
    slots: HashMap<String, Slot>,
    /// The pictures of the page were asked for ([`Pictures::start`]): a file with no slot is then one over [`MAX_PICTURES`], which is failed. Before that (a page that was let go and is
    /// asked for again) every picture is still on its way.
    started: bool,
    /// The request for the page failed: its pictures will not come.
    failed: bool,
}

impl Pictures {
    /// Asks the session for every picture of `page` (at most [`MAX_PICTURES`] files). `old` is what the page showed before (a reload or the second ask after `Gone`): a picture it had
    /// stays on screen until its new bytes are decoded.
    pub(super) fn start(page: &DisplayPage, session: &Session, old: Option<Pictures>) -> Pictures {
        let mut old = old.map(|o| o.slots).unwrap_or_default();
        let mut slots: HashMap<String, Slot> = HashMap::new();
        for p in page.items.iter().filter_map(|item| item.picture.as_ref()) {
            if slots.len() >= MAX_PICTURES || slots.contains_key(&p.file) {
                continue;
            }
            let keep = match old.remove(&p.file) {
                Some(Slot::Ready(held)) | Some(Slot::Fetching { keep: Some(held), .. }) | Some(Slot::Gone { keep: Some(held) }) => Some(held),
                Some(Slot::Queued { keep, .. }) | Some(Slot::Decoding { keep, .. }) => keep,
                _ => None,
            };
            slots.insert(p.file.clone(), Slot::Fetching { reply: session.picture(&p.file, p.bytes), media: p.media.clone(), keep });
        }
        Pictures { slots, started: true, failed: false }
    }

    /// Takes in what came since the last frame: bytes become decode jobs, decoded images become textures. Never waits.
    pub(super) fn poll(&mut self, ctx: &Context) -> Polled {
        let mut out = Polled::default();
        let mut decoding = self.slots.values().filter(|s| matches!(s, Slot::Decoding { .. })).count();
        let mut held: usize = self.slots.values().filter_map(Slot::kept).map(|h| h.bytes).sum();
        for (name, slot) in self.slots.iter_mut() {
            let (next, changed, gone) = step(std::mem::replace(slot, Slot::Failed), name, ctx, &mut decoding, &mut held);
            *slot = next;
            out.changed |= changed;
            out.gone |= gone;
        }
        out
    }

    /// What became of the file of `pic` (EXT-374): the texture, or still on its way, or failed.
    pub(super) fn state(&self, pic: &Picture) -> PictureState {
        match self.slots.get(&pic.file) {
            Some(slot) => slot.kept().map(|h| PictureState::Ready(h.handle.id())).unwrap_or(if matches!(slot, Slot::Failed) { PictureState::Failed } else { PictureState::Loading }),
            None if self.started || self.failed => PictureState::Failed,
            None => PictureState::Loading,
        }
    }

    /// The request for the page whose pictures these are failed: until it is asked for again they are failed, not loading. A page whose pictures were asked for is left alone.
    pub(super) fn request_failed(&mut self) {
        self.failed = !self.started;
    }

    /// Whether some picture is still on its way (asked for, waiting for a decoder, or being decoded).
    #[cfg(test)]
    pub(super) fn waiting(&self) -> bool {
        self.slots.values().any(Slot::waiting)
    }

    /// Whether some picture answered `Gone` and is not settled.
    pub(super) fn has_gone(&self) -> bool {
        self.slots.values().any(|s| matches!(s, Slot::Gone { .. }))
    }

    /// Lets every texture and every request go (the page is no longer the one shown, EXT-380): the pictures come back when the page is asked for again.
    /// True when there was something.
    pub(super) fn release(&mut self) -> bool {
        let any = !self.slots.is_empty();
        self.slots.clear();
        self.started = false;
        self.failed = false;
        any
    }

    /// The second `Gone`: a picture the helper does not have stays as it was on screen, or is failed. True when there was one.
    pub(super) fn give_up(&mut self) -> bool {
        let mut any = false;
        for slot in self.slots.values_mut() {
            if let Slot::Gone { .. } = slot {
                any = true;
                *slot = match std::mem::replace(slot, Slot::Failed) {
                    Slot::Gone { keep: Some(held) } => Slot::Ready(held),
                    _ => Slot::Failed,
                };
            }
        }
        any
    }

    /// The texture ids that are shown now, for a test.
    #[cfg(test)]
    pub(super) fn textures(&self) -> Vec<eframe::egui::TextureId> {
        let mut ids: Vec<eframe::egui::TextureId> = self.slots.values().filter_map(Slot::kept).map(|h| h.handle.id()).collect();
        ids.sort_by_key(|id| format!("{id:?}"));
        ids
    }
}

/// One step of one slot.
fn step(slot: Slot, name: &str, ctx: &Context, decoding: &mut usize, held: &mut usize) -> (Slot, bool, bool) {
    match slot {
        Slot::Fetching { mut reply, media, keep } => match reply.poll() {
            None => (Slot::Fetching { reply, media, keep }, false, false),
            Some(Ok(bytes)) => (Slot::Queued { bytes, media, keep }, true, false),
            Some(Err(DiagramError::Gone(_))) => (Slot::Gone { keep }, true, true),
            // (only `Gone` keeps the old picture: the file changed, so another failure must not show the old one as if it were the new)
            Some(Err(_)) => (Slot::Failed, true, false),
        },
        Slot::Queued { bytes, media, keep } if *decoding < MAX_DECODING => {
            *decoding += 1;
            let wake = ctx.clone();
            let rx = crate::jobs::spawn(move || decode_picture(&bytes, &media), move || wake.request_repaint());
            (Slot::Decoding { rx, keep }, true, false)
        }
        Slot::Decoding { rx, keep } => match rx.try_recv() {
            Err(TryRecvError::Empty) => (Slot::Decoding { rx, keep }, false, false),
            Ok(Ok(Ok(image))) => {
                // the picture that is being replaced is let go first: its bytes do not count against the new one
                *held = held.saturating_sub(keep.as_ref().map_or(0, |k| k.bytes));
                drop(keep);
                (texture(ctx, name, image, held).map_or(Slot::Failed, Slot::Ready), true, false)
            }
            Err(TryRecvError::Disconnected) | Ok(Ok(Err(_))) | Ok(Err(_)) => (Slot::Failed, true, false),
        },
        other => (other, false, false),
    }
}

/// The texture of a decoded image, when it fits the budget of the page.
fn texture(ctx: &Context, name: &str, image: ColorImage, held: &mut usize) -> Option<Held> {
    let bytes = image.size[0].saturating_mul(image.size[1]).saturating_mul(4);
    if held.saturating_add(bytes) > MAX_TEXTURE_BYTES {
        return None;
    }
    *held += bytes;
    Some(Held { handle: crate::limits::load_texture(ctx, format!("diagram-picture-{name}"), image, TextureOptions::LINEAR), bytes })
}
