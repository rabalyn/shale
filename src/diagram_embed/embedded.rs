//! One page of a diagram file as an embed or an export holds it (EXT-362, EXT-388): the display list, the index made once, and the pictures the items name, **checked**. A picture that
//! does not pass `diagram::decode_picture` (the bytes are not the kind they say, too many pixels, an SVG that names anything outside itself) is left out, so it is painted as failed and
//! never reaches an export. The decoded images are kept up to [`MAX_IMAGE_BYTES`] for the textures; a picture over that is kept as bytes only (an export still has it) and the embed paints
//! it as failed. Textures are made on the window's thread when the page is painted ([`Embedded::state`]), from images that were decoded on the job's thread.

use super::source::Fetched;
use crate::diagram::{decode_picture, PageIndex, PictureState};
use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions};
use shale_source_protocol::{DisplayPage, Picture};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// The most bytes (RGBA) of decoded pictures one page keeps for its textures.
pub const MAX_IMAGE_BYTES: usize = 64 << 20;

/// The most distinct picture files of one page that are kept.
pub const MAX_PICTURES: usize = 256;

/// A checked picture of a page.
struct Pic {
    /// The bytes as the helper left them: they passed `decode_picture`.
    bytes: Arc<Vec<u8>>,
    /// The decoded image for a texture; none when the page holds more than [`MAX_IMAGE_BYTES`] of them.
    image: Option<Arc<ColorImage>>,
}

/// What a page costs the cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cost {
    pub items: usize,
    pub bytes: usize,
}

/// A page, its index and its checked pictures.
pub struct Embedded {
    pub page: DisplayPage,
    pub index: PageIndex,
    pictures: HashMap<String, Pic>,
    /// The textures made so far, by file; they go with the page.
    textures: Mutex<HashMap<String, TextureHandle>>,
    cost: Cost,
}

/// A rough size of one item in memory, for the bound of the cache.
const ITEM_BYTES: usize = 600;

impl Embedded {
    /// The page with its pictures checked. Blocking work (decoding): for a job's thread.
    pub fn new(fetched: Fetched) -> Embedded {
        let Fetched { page, mut pictures } = fetched;
        pictures.sort_by(|a, b| a.0.cmp(&b.0));
        pictures.dedup_by(|a, b| a.0 == b.0);
        let mut kept: HashMap<String, Pic> = HashMap::new();
        let mut image_bytes = 0usize;
        let mut bytes = 0usize;
        for (file, media, data) in pictures.into_iter().take(MAX_PICTURES) {
            let Ok(image) = decode_picture(&data, &media) else { continue };
            let size = image.size[0].saturating_mul(image.size[1]).saturating_mul(4);
            let image = (image_bytes.saturating_add(size) <= MAX_IMAGE_BYTES).then(|| {
                image_bytes += size;
                Arc::new(image)
            });
            bytes = bytes.saturating_add(data.len()).saturating_add(if image.is_some() { size } else { 0 });
            kept.insert(file, Pic { bytes: Arc::new(data), image });
        }
        let index = PageIndex::new(&page);
        // the items as structures, and what they hold (the commands, the texts) as long as the list is
        let held = page.items.len().saturating_mul(ITEM_BYTES).saturating_add(list_bytes(&page));
        let cost = Cost { items: page.items.len(), bytes: held.saturating_add(bytes) };
        Embedded { page, index, pictures: kept, textures: Mutex::new(HashMap::new()), cost }
    }

    pub fn cost(&self) -> Cost {
        self.cost
    }

    /// The checked bytes of the file of `pic`, for an export.
    pub fn picture_bytes(&self, pic: &Picture) -> Option<Arc<Vec<u8>>> {
        self.pictures.get(&pic.file).map(|p| Arc::clone(&p.bytes))
    }

    /// What the painter is told about `pic` (EXT-374): its texture, made now when it is the first time, or failed (it did not pass the checks, or the page holds too many).
    pub fn state(&self, ctx: &Context, pic: &Picture) -> PictureState {
        let Some(held) = self.pictures.get(&pic.file) else { return PictureState::Failed };
        let Some(image) = &held.image else { return PictureState::Failed };
        let mut textures = self.textures.lock().unwrap_or_else(|e| e.into_inner());
        let handle = textures.entry(pic.file.clone()).or_insert_with(|| crate::limits::load_texture(ctx, format!("diagram-embed-{}", pic.file), (**image).clone(), TextureOptions::LINEAR));
        PictureState::Ready(handle.id())
    }
}

/// The bytes of the display list of `page`, written out and counted, not kept.
fn list_bytes(page: &DisplayPage) -> usize {
    struct Count(usize);
    impl std::io::Write for Count {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0 = self.0.saturating_add(buf.len());
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut count = Count(0);
    // (a page was read from this form; were it not writable it would count as what was written)
    let _ = serde_json::to_writer(&mut count, page);
    count.0
}
