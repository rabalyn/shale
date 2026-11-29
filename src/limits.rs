//! The caps for everything Shale decodes or parses that comes from outside (DEV-061): a file in a vault, a mail, a chat
//! media file, a server's answer. Each decoder has an output budget (bytes, items or pixels) and, where it can run long, a
//! time budget, so one hostile or broken input is refused with a message instead of exhausting memory or freezing the
//! window. The numbers live here, named, so a decoder and its test use the same one.

use eframe::egui;
use std::time::{Duration, Instant};

/// Most bytes one decoder may produce from one input (a decompressed drawing, a decoded picture).
pub const MAX_DECODED_BYTES: usize = 64 << 20;

/// Largest `.excalidraw.md` file read as a drawing.
pub const MAX_DRAWING_FILE_BYTES: usize = 32 << 20;

/// Largest `.bib` file read as a bibliography.
pub const MAX_BIB_FILE_BYTES: usize = 32 << 20;
/// Longest text one `@string` may expand to.
pub const MAX_BIB_STRING_BYTES: u64 = 1 << 20;
/// Longest text all `@string` expansions of one file may add up to.
pub const MAX_BIB_STRING_TOTAL: u64 = 16 << 20;
/// Deepest `{}` nesting of a `.bib` file.
pub const MAX_BIB_BRACE_DEPTH: usize = 256;

/// No side of a texture handed to the GPU is longer than this (8192 is the smallest limit of common GPUs, 4096 keeps
/// a page at a quarter of the memory).
pub const MAX_TEXTURE_SIDE: usize = 4096;
/// Most pixels of a picture decoded from a file (a PDF export, the focus timer's picture).
pub const MAX_IMAGE_PIXELS: u64 = 64_000_000;
/// Largest PDF file opened for viewing or export.
pub const MAX_PDF_FILE_BYTES: u64 = 256 << 20;
/// Longest side of a PDF page in points that is rendered (a 200 inch page).
pub const MAX_PDF_PAGE_POINTS: f32 = 14_400.0;
/// Time one PDF page may take to render before the render is given up.
pub const PDF_RENDER_BUDGET: Duration = Duration::from_secs(20);

/// Largest media file loaded into memory from a chat.
pub const MAX_CHAT_MEDIA_BYTES: usize = 32 << 20;

/// Largest mail body (HTML or text) the reader parses into text.
pub const MAX_MAIL_PARSE_BYTES: usize = 4 << 20;
/// Deepest quote nesting of a mail that is shown with `> ` prefixes.
pub const MAX_MAIL_QUOTE_DEPTH: usize = 32;
/// Most bytes of the lines of one IMAP response (its literals have a budget of their own).
pub const MAX_IMAP_RESPONSE_BYTES: usize = 64 << 20;
/// Most lines of one IMAP response, a line that announces a literal counting each (a server cannot keep a client reading `{0}` lines).
pub const MAX_IMAP_RESPONSE_LINES: usize = 100_000;
/// Time one IMAP command may take to be answered, however slowly the server sends.
pub const IMAP_COMMAND_BUDGET: Duration = Duration::from_secs(1800);

/// A code block of more bytes than this is not highlighted on the GUI thread, whatever its number of lines.
pub const MAX_HIGHLIGHT_SYNC_BYTES: usize = 4096;
/// A line longer than this ends the highlighting of its block: the rest stays plain.
pub const MAX_HIGHLIGHT_LINE_BYTES: usize = 2_000;
/// Time the highlighter may use for one block before it stops and leaves the rest plain.
pub const HIGHLIGHT_BUDGET: Duration = Duration::from_secs(2);

/// A point in time after which a loop gives up (a time budget).
#[derive(Clone, Copy, Debug)]
pub struct Deadline(Instant);

impl Deadline {
    /// A deadline `budget` from now.
    pub fn after(budget: Duration) -> Self {
        Deadline(Instant::now() + budget)
    }

    /// True once the budget is used.
    pub fn passed(&self) -> bool {
        Instant::now() >= self.0
    }
}

/// Scale a size in pixels so no side is longer than [`MAX_TEXTURE_SIDE`], keeping the ratio; a non-finite or too small
/// size is `None`. The result has at least 1 px on each side.
pub fn texture_safe(width: f32, height: f32) -> Option<[usize; 2]> {
    if !width.is_finite() || !height.is_finite() || width < 1.0 || height < 1.0 {
        return None;
    }
    let scale = (MAX_TEXTURE_SIDE as f32 / width.max(height)).min(1.0);
    Some([((width * scale).round() as usize).clamp(1, MAX_TEXTURE_SIDE), ((height * scale).round() as usize).clamp(1, MAX_TEXTURE_SIDE)])
}

/// The image with no side longer than [`MAX_TEXTURE_SIDE`]: a bigger one is sampled down (a texture over the GPU's limit
/// panics the frame).
pub fn texture_fit(image: egui::ColorImage) -> egui::ColorImage {
    let [w, h] = image.size;
    let Some([nw, nh]) = texture_safe(w as f32, h as f32) else {
        return egui::ColorImage::new([1, 1], vec![egui::Color32::TRANSPARENT]);
    };
    if [nw, nh] == [w, h] {
        return image;
    }
    let mut pixels = Vec::with_capacity(nw * nh);
    for y in 0..nh {
        let sy = (y * h / nh).min(h - 1);
        for x in 0..nw {
            pixels.push(image.pixels[sy * w + (x * w / nw).min(w - 1)]);
        }
    }
    egui::ColorImage { size: [nw, nh], source_size: egui::vec2(nw as f32, nh as f32), pixels }
}

/// True when an address holds a character that curl reads as a range or a set (`[1-9]`, `{a,b}`) outside the brackets of an
/// IPv6 host: with those, one address stands for as many requests as the range names. curl is also started with `-g`.
pub fn url_has_glob(url: &str) -> bool {
    let after_scheme = url.split_once("://").map_or(url, |(_, rest)| rest);
    let (authority, rest) = after_scheme.split_at(after_scheme.find(['/', '?', '#']).unwrap_or(after_scheme.len()));
    let host_ok = match authority.rsplit_once('@').map_or(authority, |(_, h)| h) {
        host if host.starts_with('[') => host.find(']').is_some_and(|end| !host[end + 1..].contains(['[', ']']) && !host[1..end].contains(['[', '{', '}'])),
        host => !host.contains(['[', ']']),
    };
    !host_ok || authority.contains(['{', '}']) || rest.contains(['[', ']', '{', '}'])
}

fn image_limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    // four bytes a pixel, with room for the decoder's own copy
    limits.max_alloc = Some(MAX_IMAGE_PIXELS * 8);
    limits
}

/// Decode a picture from memory the way `image::load_from_memory` does, but a picture with more than
/// [`MAX_IMAGE_PIXELS`] pixels (or one that asks for more memory than that needs) is an error, not an allocation.
pub fn decode_image(bytes: &[u8]) -> Option<image::DynamicImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    reader.limits(image_limits());
    let img = reader.decode().ok()?;
    (u64::from(img.width()) * u64::from(img.height()) <= MAX_IMAGE_PIXELS).then_some(img)
}

/// Open a picture file the way `image::open` does, with the same limits as [`decode_image`].
pub fn open_image(path: &std::path::Path) -> Option<image::DynamicImage> {
    let mut reader = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    reader.limits(image_limits());
    let img = reader.decode().ok()?;
    (u64::from(img.width()) * u64::from(img.height()) <= MAX_IMAGE_PIXELS).then_some(img)
}

/// `ctx.load_texture` for an image from outside: every texture of the program is made here, so none is too big.
pub fn load_texture(ctx: &egui::Context, name: impl Into<String>, image: egui::ColorImage, options: egui::TextureOptions) -> egui::TextureHandle {
    ctx.load_texture(name, texture_fit(image), options)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: DEV-061
    #[test]
    fn dev_061_texture_fit_samples_a_big_image_down_and_keeps_a_small_one() {
        let big = egui::ColorImage::new([5000, 10], vec![egui::Color32::RED; 50_000]);
        let fit = texture_fit(big);
        assert_eq!(fit.size, [4096, 8]);
        assert_eq!(fit.pixels.len(), 4096 * 8);
        let small = egui::ColorImage::new([3, 2], vec![egui::Color32::BLUE; 6]);
        assert_eq!(texture_fit(small).size, [3, 2]);
        assert_eq!(texture_fit(egui::ColorImage::new([0, 0], Vec::new())).size, [1, 1]);
    }

    // spec: DEV-061
    #[test]
    fn dev_061_texture_safe_caps_every_side_and_refuses_odd_sizes() {
        assert_eq!(texture_safe(100.0, 50.0), Some([100, 50]));
        assert_eq!(texture_safe(8192.0, 4096.0), Some([4096, 2048]));
        assert_eq!(texture_safe(1.0, 100_000.0), Some([1, 4096]));
        assert_eq!(texture_safe(f32::NAN, 10.0), None);
        assert_eq!(texture_safe(f32::INFINITY, 10.0), None);
        assert_eq!(texture_safe(0.0, 10.0), None);
        assert_eq!(texture_safe(-5.0, 10.0), None);
    }

    // spec: SEC-045
    #[test]
    fn sec_045_an_address_with_a_range_or_a_set_is_refused_and_an_ipv6_host_is_not() {
        assert!(url_has_glob("https://example.org/x[1-999999999].jpg"));
        assert!(url_has_glob("https://example.org/{a,b}.jpg"));
        assert!(url_has_glob("https://example.org/a?b=[1-9]"));
        assert!(url_has_glob("https://exa[1-9]mple.org/"));
        assert!(!url_has_glob("https://example.org/a%5B1%5D.jpg?q=1#top"));
        assert!(!url_has_glob("http://[::1]:8080/a/b"));
        assert!(!url_has_glob("https://user:pw@[2001:db8::1]/a"));
        assert!(url_has_glob("http://[::1]:8080/a[1-3]"));
    }

    // spec: DEV-061
    #[test]
    fn dev_061_a_deadline_passes_when_its_budget_is_used() {
        assert!(!Deadline::after(Duration::from_secs(3600)).passed());
        assert!(Deadline::after(Duration::ZERO).passed());
    }
}
