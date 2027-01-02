//! The caps for everything Shale decodes or parses that comes from outside (DEV-061): a file in a vault, a mail, a chat
//! media file, a server's answer. Each decoder has an output budget (bytes, items or pixels) and, where it can run long, a
//! time budget, so one hostile or broken input is refused with a message instead of exhausting memory or freezing the
//! window. The numbers live here, named, so a decoder and its test use the same one.

use eframe::egui;
use std::time::{Duration, Instant};

/// Most bytes one decoder may produce from one input (a decompressed drawing, a decoded picture).
pub const MAX_DECODED_BYTES: usize = 64 << 20;

/// Largest file of chat messages that could not leave (CHAT-565, SEC-102) that is read back.
pub const MAX_CHAT_UNDELIVERED_BYTES: usize = 4 << 20;
/// Most messages that such a file may hold when it is read back.
pub const MAX_CHAT_UNDELIVERED_ENTRIES: usize = 500;

/// Largest `.excalidraw.md` file read as a drawing.
pub const MAX_DRAWING_FILE_BYTES: usize = 32 << 20;

/// The most one paste of drawing elements takes (DRAW-045): text, elements, points of lines, pictures and one text.
pub const MAX_PASTE_BYTES: usize = 32 << 20;
pub const MAX_PASTE_ELEMENTS: usize = 10_000;
pub const MAX_PASTE_POINTS: usize = 100_000;
pub const MAX_PASTE_PICTURES: usize = 50;
pub const MAX_PASTE_STRING_BYTES: usize = 1 << 20;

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
/// Largest picture file the Typst export reads into its compile (SEC-087); a larger one is left out with a warning.
pub const MAX_TYPST_PICTURE_BYTES: u64 = 64 << 20;
/// Largest picture a download remakes (EXT-452): a larger one is only saved as it came.
pub const MAX_REMADE_PICTURE_BYTES: usize = 128 << 20;
/// Most bytes of the diagram pictures of one LaTeX export together (EXT-393): a page over it is left out and named.
pub const MAX_EXPORT_DIAGRAM_BYTES: usize = 256 << 20;
/// Most bytes of the colour profile, or of the XMP, that are read from one picture.
pub const MAX_PICTURE_METADATA_BYTES: usize = 8 << 20;
/// Most segments or chunks of one picture file that are walked.
pub const MAX_PICTURE_BLOCKS: usize = 100_000;
/// Largest PDF file opened for viewing or export.
pub const MAX_PDF_FILE_BYTES: u64 = 256 << 20;
/// Longest side of a PDF page in points that is rendered (a 200 inch page).
pub const MAX_PDF_PAGE_POINTS: f32 = 14_400.0;
/// Time one PDF page may take to render before the render is given up.
pub const PDF_RENDER_BUDGET: Duration = Duration::from_secs(20);

/// Largest file of a shape set that is read (SHAPE-025).
pub const MAX_SHAPE_FILE_BYTES: usize = 64 << 10;
/// Most shapes of one shape set (SHAPE-025).
pub const MAX_SHAPES_PER_SET: usize = 5_000;
/// Most bytes of all the files of all shape sets that one load reads.
pub const MAX_SHAPE_TOTAL_BYTES: usize = 64 << 20;
/// Most shape sets of a vault.
pub const MAX_VAULT_SHAPE_SETS: usize = 64;
/// Most entries of one folder of a shape set that are looked at, and most families of a set.
pub const MAX_SHAPE_FOLDER_ENTRIES: usize = 10_000;
pub const MAX_SHAPE_FAMILIES: usize = 512;
/// Most problems of shape files that are kept to be shown.
pub const MAX_SHAPE_PROBLEMS: usize = 200;
/// Most ports and slots of one shape (SHAPE-025).
pub const MAX_SHAPE_PORTS: usize = 256;
pub const MAX_SHAPE_SLOTS: usize = 64;
/// Most keywords of one shape (SHAPE-025).
pub const MAX_SHAPE_KEYWORDS: usize = 64;
/// Most entries of the other lists of a shape: variants and former ids; modes and `works_with` entries of a port.
pub const MAX_SHAPE_LIST: usize = 256;
pub const MAX_SHAPE_PORT_LIST: usize = 16;
/// Longest label and longest other text of a shape, in characters (SHAPE-025).
pub const MAX_SHAPE_LABEL: usize = 200;
pub const MAX_SHAPE_TEXT: usize = 1_000;

/// Largest media file loaded (and shown) from a chat, 32 MB. The limit for *sending* an attachment is another one
/// (`MAX_CHAT_ATTACHMENT_BYTES`, 25 MB); the two are not merged.
pub const MAX_CHAT_MEDIA_BYTES: usize = 32 << 20;

/// Most bytes of one file that is read to be sent as a chat attachment, whatever upload limit the server states (SEC-056): 25 MB, the
/// owner's decision (#847).
pub const MAX_CHAT_ATTACHMENT_BYTES: u64 = 25 << 20;

/// No side of the small picture of a link source is longer than this before it is shrunk (EXT-459): the size is read from the head of the
/// file, so a larger one is refused before anything is decoded.
pub const MAX_LINK_PICTURE_SIDE: u32 = 2048;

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

/// The most bytes of a text file that are read, edited and kept in the history (EDIT-204, EDIT-315, SYNC-034): a longer one is shown read-only
/// from its start and gets no version.
pub const MAX_TEXT_FILE_BYTES: usize = 2 << 20;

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

/// The picture formats Shale decodes: the ones its `image` build has on purpose. Another format that a dependency might switch
/// on (TIFF through Typst's features) is refused before its decoder runs (SEC-059).
pub fn is_allowed_image_format(format: Option<image::ImageFormat>) -> bool {
    use image::ImageFormat::{Bmp, Gif, Jpeg, Png, WebP};
    matches!(format, Some(Png | Jpeg | WebP | Gif | Bmp))
}

fn decode_with_limits<R: std::io::BufRead + std::io::Seek>(mut reader: image::ImageReader<R>, limits: image::Limits) -> Option<image::DynamicImage> {
    if !is_allowed_image_format(reader.format()) {
        return None;
    }
    reader.limits(limits);
    let img = reader.decode().ok()?;
    (u64::from(img.width()) * u64::from(img.height()) <= MAX_IMAGE_PIXELS).then_some(img)
}

/// Decode a picture from memory the way `image::load_from_memory` does, but a picture with more than
/// [`MAX_IMAGE_PIXELS`] pixels (or one that asks for more memory than that needs) is an error, not an allocation, and so is
/// a format other than PNG, JPEG, WebP, GIF and BMP.
pub fn decode_image(bytes: &[u8]) -> Option<image::DynamicImage> {
    decode_with_limits(image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?, image_limits())
}

/// [`decode_image`] for a picture that is only ever shown small: one with a side above `max_side` is refused from its head.
pub fn decode_small_image(bytes: &[u8], max_side: u32) -> Option<image::DynamicImage> {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(max_side);
    limits.max_image_height = Some(max_side);
    limits.max_alloc = Some(u64::from(max_side) * u64::from(max_side) * 8);
    decode_with_limits(image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?, limits)
}

/// Open a picture file the way `image::open` does, with the same limits and formats as [`decode_image`].
pub fn open_image(path: &std::path::Path) -> Option<image::DynamicImage> {
    decode_with_limits(image::ImageReader::open(path).ok()?.with_guessed_format().ok()?, image_limits())
}

/// Whether a bitmap from the clipboard (`width` × `height` pixels, four bytes each, `len` bytes in all) may be taken in
/// (DEV-061). It reads only the numbers, so nothing has been allocated for the picture when it refuses: more than
/// [`MAX_IMAGE_PIXELS`] pixels, a size that overflows, and a buffer that does not match its size are all errors with a
/// sentence to show.
pub fn check_bitmap(width: usize, height: usize, len: usize) -> Result<(), String> {
    let pixels = (width as u64).checked_mul(height as u64).filter(|p| *p <= MAX_IMAGE_PIXELS);
    let Some(pixels) = pixels else {
        return Err(format!("The picture on the clipboard is too big ({width} x {height} pixels; at most {MAX_IMAGE_PIXELS} pixels are taken)."));
    };
    if pixels.checked_mul(4) != u64::try_from(len).ok() {
        return Err("The picture on the clipboard does not match its size.".into());
    }
    Ok(())
}

/// `ctx.load_texture` for an image from outside: every texture of the program is made here, so none is too big.
pub fn load_texture(ctx: &egui::Context, name: impl Into<String>, image: egui::ColorImage, options: egui::TextureOptions) -> egui::TextureHandle {
    ctx.load_texture(name, texture_fit(image), options)
}

// SEC-059: every import is read within a budget.

/// Most bytes of one Word file that is looked at or imported.
pub const MAX_DOCX_FILE_BYTES: u64 = 256 << 20;
/// Most bytes of one iCalendar file or answer that is parsed: the cap of the reader in the protocol crate (`ical`, EXT-190), which
/// also caps the events of a text and the `RDATE` and `EXDATE` values of one event (the rest are dropped, SEC-059).
pub use shale_ical::MAX_ICS_FILE_BYTES;
/// Most bytes of one `.canvas` file that is opened.
pub const MAX_CANVAS_FILE_BYTES: usize = 32 << 20;
/// Most elements (a canvas's nodes and edges, a drawing's elements) one drawing file has.
pub const MAX_DRAWING_ELEMENTS: usize = 100_000;
/// Most bytes of one message that is read from a Thunderbird folder.
#[cfg(target_os = "linux")]
pub const MAX_TB_MESSAGE_BYTES: u64 = 200 << 20;
/// Most bytes of a mailbox file that is searched for a message.
#[cfg(target_os = "linux")]
pub const MAX_TB_MBOX_BYTES: u64 = 16 << 30;
/// Most bytes of one line of a mailbox file (a longer line is read in pieces).
#[cfg(target_os = "linux")]
pub const MAX_TB_LINE_BYTES: u64 = 1 << 20;
/// Most bytes of the headers of one message that are looked at.
#[cfg(target_os = "linux")]
pub const MAX_TB_HEADER_BYTES: usize = 1 << 20;
/// Most messages, and most bytes of them, one search of a Thunderbird folder keeps.
#[cfg(target_os = "linux")]
pub const MAX_TB_FOUND: usize = 1_000;
#[cfg(target_os = "linux")]
pub const MAX_TB_FOUND_BYTES: usize = 256 << 20;
/// Most files of a maildir folder one search looks at.
#[cfg(target_os = "linux")]
pub const MAX_TB_MAILDIR_FILES: usize = 200_000;
/// Most bytes of a folder index (`.msf`) that is read, and most rows it gives.
#[cfg(target_os = "linux")]
pub const MAX_TB_INDEX_BYTES: u64 = 256 << 20;
#[cfg(target_os = "linux")]
pub const MAX_TB_INDEX_ROWS: usize = 2_000_000;

/// The biggest text file the personal-data check reads (SITE-099); a bigger one is a finding of its own, because it was not looked into.
pub const MAX_PERSONAL_FILE_BYTES: u64 = 4 << 20;

/// The longest stretch of a line the personal-data check looks at in one piece (SITE-099): a longer line is cut into pieces of
/// this size, so no single line makes the check slow.
pub const MAX_PERSONAL_LINE_BYTES: usize = 64 << 10;

/// How far neighbouring pieces of a long line overlap (SITE-099): more than the longest thing the check looks for (an
/// e-mail address is at most 254 bytes, a postal address or a contact's name is shorter than this), so nothing is lost at a cut.
pub const MAX_PERSONAL_PIECE_OVERLAP: usize = 2048;

/// The most findings the personal-data check lists for one file (SITE-099); the file then counts as "not checked to the end".
pub const MAX_PERSONAL_FINDINGS_PER_FILE: usize = 200;

/// The most names and addresses of known contacts the personal-data check holds (SITE-100); the rest is not looked for, and the dialog says so.
pub const MAX_PERSONAL_KNOWN_PHRASES: usize = 200_000;

/// Read a file of at most `max` bytes: its size is asked first, and the read itself stops one byte past `max`, so a file that
/// grows while it is read, or a file with no size (a pipe), is not read whole either. A longer file is an `InvalidData`
/// error that says so, nothing is read into memory for it.
pub fn read_capped(path: &std::path::Path, max: u64) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let too_large = || std::io::Error::new(std::io::ErrorKind::InvalidData, format!("it is larger than {} MB", max >> 20));
    let file = crate::fsutil::open_read(path)?;
    if file.metadata().is_ok_and(|m| m.len() > max) {
        return Err(too_large());
    }
    let mut out = Vec::new();
    file.take(max + 1).read_to_end(&mut out)?;
    if out.len() as u64 > max {
        return Err(too_large());
    }
    Ok(out)
}

/// [`read_capped`] as UTF-8 text (invalid text is an `InvalidData` error).
pub fn read_capped_to_string(path: &std::path::Path, max: u64) -> std::io::Result<String> {
    String::from_utf8(read_capped(path, max)?).map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, format!("{} is not valid UTF-8 text", path.display())))
}

/// Text for the nested `$serde_json::private::RawValue` payload of RUSTSEC-2026-0650 (DEV-061): every layer wraps the
/// previous one in 120 brackets and escapes it, so the text grows with the depth. 150 layers (about 1 MB) overflowed a
/// 1 MiB stack with serde_json 1.0.154, in a debug and in a release build.
#[cfg(test)]
pub(crate) fn raw_value_nesting(layers: usize) -> String {
    let mut nested = "1".to_string();
    for _ in 0..layers {
        let text = format!("{}{nested}{}", "[".repeat(120), "]".repeat(120)).replace('\\', "\\u005c").replace('"', "\\u0022");
        nested = format!(r#"{{"$serde_json::private::RawValue":"{text}"}}"#);
    }
    nested
}

/// Runs `parse` on the hostile payload of [`raw_value_nesting`] in a child process that runs this one test again
/// (`test` is its path below the crate, as `--exact` takes it), on a thread with a stack of 1 MiB. A stack overflow
/// aborts the process: in the child it kills the child, here it is a failed assertion and not the end of the whole test
/// run. In the child (the variable is set) it only runs `parse`.
#[cfg(test)]
pub(crate) fn hostile_json_in_child(test: &str, parse: impl FnOnce(String) + Send + 'static) {
    const CHILD: &str = "SHALE_HOSTILE_JSON_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let payload = raw_value_nesting(150);
        std::thread::Builder::new().stack_size(1024 * 1024).spawn(move || parse(payload)).unwrap().join().expect("the parser must not panic on hostile input");
        return;
    }
    let out = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", test, "--nocapture", "--test-threads=1"]).env(CHILD, "1").output().unwrap();
    let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "the hostile JSON crashed the child ({}): {}", out.status, stderr.lines().last().unwrap_or(""));
    assert!(stdout.contains("1 passed") || stdout.contains("1 test"), "the child did not run the test {test}: {stdout}");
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

    // spec: DEV-061
    #[test]
    fn dev_061_hostile_json_nested_through_raw_value_is_parsed_without_overflowing_the_stack() {
        hostile_json_in_child("limits::tests::dev_061_hostile_json_nested_through_raw_value_is_parsed_without_overflowing_the_stack", |payload| {
            // A refusal or a value are both fine; the point is that the parser returns at all.
            let _ = serde_json::from_str::<serde_json::Value>(&payload);
        });
    }

    fn tiny_png(width: u32, height: u32) -> Vec<u8> {
        let mut out = Vec::new();
        image::DynamicImage::new_luma8(width, height).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
        out
    }

    // spec: SEC-059, SEC-062
    #[test]
    fn sec_059_a_file_over_the_cap_is_refused_before_it_is_read_and_a_file_at_the_cap_is_read() {
        let dir = test_dir::TestDir::new("limits-read-capped");
        let path = dir.join("big.bin");
        // a sparse file: its size is asked first, nothing is read into memory
        std::fs::File::create(&path).unwrap().set_len(3 << 30).unwrap();
        let err = read_capped(&path, 1 << 20).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
        assert!(err.to_string().contains("larger than 1 MB"), "{err}");
        let small = dir.join("small.txt");
        std::fs::write(&small, "12345").unwrap();
        assert_eq!(read_capped(&small, 5).unwrap(), b"12345");
        assert!(read_capped(&small, 4).is_err());
        assert_eq!(read_capped_to_string(&small, 5).unwrap(), "12345");
        std::fs::write(&small, [0xff, 0xfe]).unwrap();
        assert_eq!(read_capped_to_string(&small, 5).unwrap_err().kind(), std::io::ErrorKind::InvalidData);
        assert_eq!(read_capped(&dir.join("nothing"), 5).unwrap_err().kind(), std::io::ErrorKind::NotFound);
    }

    // spec: SEC-059
    #[test]
    fn sec_059_a_picture_bomb_is_refused_by_the_decoders_every_caller_now_uses() {
        let dir = test_dir::TestDir::new("limits-bomb");
        let wide = tiny_png(20_000, 1);
        assert!(decode_image(&wide).is_none());
        let path = dir.join("wide.png");
        std::fs::write(&path, &wide).unwrap();
        assert!(open_image(&path).is_none());
        let ok = dir.join("ok.png");
        std::fs::write(&ok, tiny_png(8, 8)).unwrap();
        assert!(open_image(&ok).is_some());
    }

    #[test]
    fn ext_459_a_small_picture_has_at_most_the_allowed_sides_and_one_of_the_allowed_formats() {
        let side = MAX_LINK_PICTURE_SIDE;
        assert!(decode_small_image(&tiny_png(side + 1, 1), side).is_none());
        assert!(decode_small_image(&tiny_png(1, side + 1), side).is_none());
        assert_eq!(decode_small_image(&tiny_png(side, 2), side).map(|i| (i.width(), i.height())), Some((side, 2)));
        assert!(decode_small_image(b"II*\0\x08\0\0\0\0\0\0\0\0\0\0\0", side).is_none());
        assert!(decode_small_image(b"no picture at all", side).is_none());
    }

    // spec: SEC-059
    #[test]
    fn sec_059_only_png_jpeg_webp_gif_and_bmp_are_decoded() {
        use image::ImageFormat;
        for ok in [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::WebP, ImageFormat::Gif, ImageFormat::Bmp] {
            assert!(is_allowed_image_format(Some(ok)), "{ok:?}");
        }
        for no in [ImageFormat::Tiff, ImageFormat::Ico, ImageFormat::Tga, ImageFormat::Avif, ImageFormat::Pnm] {
            assert!(!is_allowed_image_format(Some(no)), "{no:?}");
        }
        assert!(!is_allowed_image_format(None));
        // a TIFF (little endian header) never reaches a decoder, from memory or from a file
        let tiff: Vec<u8> = b"II*\0\x08\0\0\0\0\0\0\0\0\0\0\0".to_vec();
        assert!(decode_image(&tiff).is_none());
        let dir = test_dir::TestDir::new("limits-format");
        let path = dir.join("a.tiff");
        std::fs::write(&path, &tiff).unwrap();
        assert!(open_image(&path).is_none());
        assert!(decode_image(&tiny_png(4, 4)).is_some());
    }
}
