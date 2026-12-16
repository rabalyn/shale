//! A page of a diagram file for an export (EXT-393): the page as an SVG picture, made from the display list by [`crate::diagram::page_svg`] with `Look::paper`, and the sentence that goes into the
//! report of the export when it cannot be. The exports run on their own thread, so [`for_export`] blocks it, through the same service and cache as an embed ([`Service::get_blocking`]), and looks at the
//! `cancelled` function of the export. **Without a usable format the answer is [`Exported::Unclaimed`]** and the export does what it does for any file of that kind (an unknown file, or, for
//! `a.x.svg`, the picture it is); a diagram that failed is a sentence for the report, never an empty place and never a failed export. The order and the output are the same every time: the name of
//! the picture is made from a digest of its text.

use super::embed::fitted;
use super::service::{service, Seen};
use super::source::PageSel;
use crate::diagram::{page_svg, Look, SvgOptions, DEFAULT_MAX_BYTES};
use crate::i18n::{tr, tr_args};
use eframe::egui::Vec2;
use std::path::Path;

/// A page as a picture for an export.
pub struct Picture {
    /// The SVG text (checked by `svg_safe`).
    pub svg: String,
    /// The size in page units (a point at zoom 1).
    pub width: f32,
    pub height: f32,
    /// A name made from a digest of the SVG: the same page is the same name in every export, and another page another.
    pub name: String,
}

/// What an export gets for the embed of a file.
pub enum Exported {
    /// No usable format claims the file, or the add-on is not there: the export treats it as it always did.
    Unclaimed,
    Picture(Picture),
    /// A sentence for the report: which diagram and why it is not in the export.
    Failed(String),
}

impl Picture {
    /// The size the picture takes in a column `max_w` wide, with the width and height the link asks for (`|300x200`), as the editor sizes it.
    pub fn size_in(&self, width: Option<f32>, height: Option<f32>, max_w: f32) -> Vec2 {
        fitted(Vec2::new(self.width, self.height), (width, height), max_w)
    }

    /// The picture as pixels at `scale` for each unit, for an export that takes only pictures (the built-in PDF, LaTeX).
    pub fn pixels(&self, scale: f32) -> Result<image::RgbaImage, String> {
        crate::diagram::render(&self.svg, scale)
    }
}

/// The page of the file `rel` (at `abs`) that the part after `#` of the link names, for an export. `links` keeps the plain web links of items (a site does). Blocks this thread until the page
/// is there or `cancelled` says so.
pub fn for_export(rel: &Path, abs: &Path, heading: Option<&str>, links: bool, cancelled: &dyn Fn() -> bool) -> Exported {
    let name = rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let failed = |why: &str| Exported::Failed(tr_args("diagram-export-failed", &[("name", name.as_str()), ("why", why)]));
    let held = match service().get_blocking(rel, abs, &PageSel::of(heading), cancelled) {
        Seen::Unclaimed | Seen::Unavailable(_) | Seen::Loading => return Exported::Unclaimed,
        Seen::Failed(why) => return failed(&why),
        Seen::Ready(held) => held,
    };
    let pictures = |p: &shale_source_protocol::Picture| held.picture_bytes(p);
    let options = SvgOptions { look: Look::paper(), pictures: &pictures, links, max_bytes: DEFAULT_MAX_BYTES };
    let svg = match page_svg(&held.page, &held.index, &options) {
        Ok(svg) => svg,
        Err(_) => return failed(&tr("diagram-export-too-big")),
    };
    // the SVG goes through the check every SVG of Shale goes through: no DTD, no reference outside it, a depth and a size limit
    let checked = crate::svg_safe::options(None, std::sync::Arc::new(resvg::usvg::fontdb::Database::new()));
    if let Err(why) = crate::svg_safe::parse(&svg.text, &checked) {
        return failed(&why);
    }
    let name = format!("diagram-{}", &crate::digest::sha256_hex(svg.text.as_bytes())[..16]);
    Exported::Picture(Picture { svg: svg.text, width: svg.width, height: svg.height, name })
}
