//! The one way Shale parses an SVG in its own process (SEC-097, #1281). `usvg::Tree::from_str` allows a DTD, and usvg's default
//! resolver of `<image href>` opens any file path the picture names, so an SVG from outside could read a file of the
//! computer or name a remote address. [`parse`] refuses a DTD, a gzip file and a text over [`MAX_SVG_BYTES`], and
//! [`options`] gives usvg a resolver that takes only a data address and, when the caller names a folder, a file below that
//! folder (a link that leads out of it, an absolute path, `..` out of the folder and every address with a scheme are refused).
//! With no folder (a diagram of Mermaid) only a data address is read.

use resvg::usvg::{self, fontdb, ImageHrefResolver, ImageKind, Options};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

/// The largest SVG text read (the picture is hostile input: usvg builds a tree as large as the text).
pub const MAX_SVG_BYTES: usize = 16 << 20;

/// The most nodes of an SVG document.
const MAX_NODES: u32 = 1_000_000;

/// How many SVGs may be inside each other (an `<image>` with a data address of an SVG that has such an `<image>`...).
const MAX_NESTING: u8 = 2;

/// The options of the SVG reader: the fonts `fontdb`, and a resolver for a picture reference that reads a data address and,
/// with `base` (the folder of the SVG), a file below `base`.
pub fn options(base: Option<&Path>, fontdb: Arc<fontdb::Database>) -> Options<'static> {
    let base = base.map(|b| Arc::new(b.to_path_buf()));
    Options { fontdb, resources_dir: None, image_href_resolver: resolver(base, 0), ..Options::default() }
}

/// Parse `text` as an SVG: no DTD (an entity bomb or an external entity is an error), no gzip, at most [`MAX_SVG_BYTES`], at
/// most [`crate::xml_limits::MAX_DEPTH`] levels deep. `opt` should come from [`options`].
pub fn parse(text: &str, opt: &Options) -> Result<usvg::Tree, String> {
    if text.len() > MAX_SVG_BYTES {
        return Err(format!("the SVG is larger than {} MiB", MAX_SVG_BYTES >> 20));
    }
    crate::xml_limits::check_depth(text)?;
    let xml = usvg::roxmltree::ParsingOptions { allow_dtd: false, nodes_limit: MAX_NODES, ..Default::default() };
    let doc = usvg::roxmltree::Document::parse_with_options(text, xml).map_err(|e| format!("the SVG could not be read: {e}"))?;
    usvg::Tree::from_xmltree(&doc, opt).map_err(|e| format!("the SVG could not be read: {e}"))
}

/// The same for bytes: UTF-8 text only (a gzip file is refused, SVGZ is not read).
pub fn parse_bytes(data: &[u8], opt: &Options) -> Result<usvg::Tree, String> {
    if data.starts_with(&[0x1f, 0x8b]) {
        return Err("a compressed SVG (SVGZ) is not read".to_string());
    }
    parse(std::str::from_utf8(data).map_err(|_| "the SVG is not UTF-8 text".to_string())?, opt)
}

fn resolver(base: Option<Arc<PathBuf>>, depth: u8) -> ImageHrefResolver<'static> {
    ImageHrefResolver {
        resolve_data: Box::new(move |_mime, data, opt| kind_of(data, opt, depth)),
        resolve_string: Box::new(move |href, opt| {
            let data = read_below(base.as_deref()?, href)?;
            kind_of(Arc::new(data), opt, depth)
        }),
    }
}

/// The picture in `data`, told by its bytes and not by what the SVG says it is: a PNG, JPEG, GIF or WebP within the limits
/// of Shale's pictures, or a nested SVG, which reads no file and no further SVG deeper than [`MAX_NESTING`].
fn kind_of(data: Arc<Vec<u8>>, opt: &Options, depth: u8) -> Option<ImageKind> {
    use image::ImageFormat::{Gif, Jpeg, Png, WebP};
    let reader = image::ImageReader::new(std::io::Cursor::new(data.as_slice())).with_guessed_format().ok()?;
    match reader.format() {
        Some(Png | Jpeg | Gif | WebP) => {
            let (w, h) = reader.into_dimensions().ok()?;
            (u64::from(w) * u64::from(h) <= crate::limits::MAX_IMAGE_PIXELS).then_some(())?;
            Some(match image::guess_format(&data).ok()? {
                Png => ImageKind::PNG(data),
                Jpeg => ImageKind::JPEG(data),
                Gif => ImageKind::GIF(data),
                _ => ImageKind::WEBP(data),
            })
        }
        Some(_) => None,
        None if depth < MAX_NESTING => {
            // a nested SVG draws no file (the SVG specification asks for that too) and sits one level deeper
            let nested = Options { fontdb: opt.fontdb.clone(), image_href_resolver: resolver(None, depth + 1), ..Options::default() };
            parse_bytes(&data, &nested).ok().map(ImageKind::SVG)
        }
        None => None,
    }
}

/// The bytes of the file `href` names below `base`, or `None`: an address with a scheme or a drive (any `:`), an absolute path,
/// a `..` that leaves `base`, a link that leads out of `base` (the path is resolved first), something that is no file, a file over
/// [`crate::limits::MAX_DECODED_BYTES`].
fn read_below(base: &Path, href: &str) -> Option<Vec<u8>> {
    if href.contains(':') || href.contains('\0') {
        return None;
    }
    let mut inside = PathBuf::new();
    for part in Path::new(href).components() {
        match part {
            Component::Normal(name) => inside.push(name),
            Component::CurDir => {}
            Component::ParentDir => {
                if !inside.pop() {
                    return None;
                }
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    let base = base.canonicalize().ok()?;
    let file = base.join(inside).canonicalize().ok()?;
    if !file.starts_with(&base) || !file.is_file() {
        return None;
    }
    use std::io::Read;
    let mut bytes = Vec::new();
    let limit = crate::limits::MAX_DECODED_BYTES as u64;
    std::fs::File::open(&file).ok()?.take(limit + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}

#[cfg(test)]
#[path = "svg_safe_tests.rs"]
mod tests;
