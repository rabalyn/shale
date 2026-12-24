//! A page of a diagram file for an export (EXT-393): the page as an SVG picture, made from the display list by [`crate::diagram::page_svg`] with `Look::paper`, and the sentence that goes into the
//! report of the export when it cannot be. The exports run on their own thread, so [`for_export`] blocks it, through the same service and cache as an embed (`Service::get_blocking`), and looks at the
//! `cancelled` function of the export. **Without a usable format the answer is [`Exported::Unclaimed`]** and the export does what it does for any file of that kind (an unknown file, or, for
//! `a.x.svg`, the picture it is); a diagram that failed is a sentence for the report, never an empty place and never a failed export. The order and the output are the same every time: the name of
//! the picture is made from a digest of its text.

use super::embed::fitted;
use super::service::{service, Seen, Service};
use super::source::PageSel;
use crate::diagram::{page_layers, page_svg, Layers, Look, SvgOptions, DEFAULT_MAX_BYTES};
use crate::i18n::{tr, tr_args};
use crate::limits::MAX_EXPORT_DIAGRAM_BYTES;
use eframe::egui::Vec2;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

/// How many pixels a unit of a page is drawn with.
const PIXELS_PER_UNIT: f32 = 2.0;

/// A page as a picture for an export.
pub struct Picture {
    /// The SVG text (checked by `svg_safe`).
    pub svg: String,
    /// The size in page units (a point at zoom 1).
    pub width: f32,
    pub height: f32,
    /// A name made from a digest of the SVG: the same page is the same name in every export, and another page another.
    pub name: String,
    /// The page in parts for [`Form::Pixels`]: its pictures of pixels are drawn by us, which the SVG text alone would leave out.
    layers: Option<Layers>,
}

/// What the export does with the picture.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Form {
    /// The SVG text is what is written (a site): the plain web links of the items are kept.
    Site,
    /// Pixels are drawn from it ([`Picture::pixels`]): the PDF and LaTeX exports.
    Pixels,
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

    /// The picture as pixels at `scale` for each unit, for an export that takes only pictures (the built-in PDF, LaTeX); `cancelled` is looked at between its parts.
    pub fn pixels(&self, scale: f32, cancelled: &dyn Fn() -> bool) -> Result<image::RgbaImage, String> {
        match &self.layers {
            Some(layers) => crate::diagram::render_layers(layers, scale, cancelled),
            None => crate::diagram::render(&self.svg, scale),
        }
    }
}

/// A page as the pixels of a PNG, for an export that puts picture files into its document.
pub struct Made {
    /// The size in page units, as [`Picture`] has it.
    pub width: f32,
    pub height: f32,
    pub name: String,
    pub png: Vec<u8>,
}

impl Made {
    /// The size in a column, as [`Picture::size_in`].
    pub fn size_in(&self, width: Option<f32>, height: Option<f32>, max_w: f32) -> Vec2 {
        fitted(Vec2::new(self.width, self.height), (width, height), max_w)
    }
}

/// What [`drawn`] gives.
pub enum Drawn {
    Unclaimed,
    Made(Arc<Made>),
    Failed(String),
}

/// A page that an export needs and does not have yet.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Want {
    rel: PathBuf,
    abs: PathBuf,
    heading: Option<String>,
}

/// What was fetched of one page, and the file it was made from (when it was modified, and its length).
struct Fetched {
    stamp: Option<(SystemTime, u64)>,
    made: Result<Arc<Made>, String>,
}

/// The pages of an export that writes its document on the window's thread and so must not wait for the helper: what was fetched, and what is still to be fetched.
#[derive(Default)]
pub struct Prepared {
    pages: HashMap<Want, Fetched>,
    wanted: Vec<Want>,
}

thread_local! {
    static PREPARED: RefCell<Option<Prepared>> = const { RefCell::new(None) };
}

impl Prepared {
    /// Runs `write`, in which [`drawn`] on this thread takes pages from here only. A page that is not here, or whose file changed since it was fetched, is noted as wanted: what `write`
    /// made is then to be thrown away and made again after [`Prepared::fetch`].
    pub fn during<T>(&mut self, write: impl FnOnce() -> T) -> T {
        PREPARED.with(|p| *p.borrow_mut() = Some(std::mem::take(self)));
        let made = write();
        *self = PREPARED.with(|p| p.borrow_mut().take()).unwrap_or_default();
        made
    }

    pub fn wants(&self) -> usize {
        self.wanted.len()
    }

    /// Fetches what is wanted, each once. It blocks, so it is for a job; false when `cancelled` said so.
    pub fn fetch(&mut self, service: &Service, cancelled: &dyn Fn() -> bool) -> bool {
        self.fetch_within(service, cancelled, MAX_EXPORT_DIAGRAM_BYTES)
    }

    /// [`Prepared::fetch`] that keeps at most `limit` bytes of pictures: a page over it counts as failed.
    fn fetch_within(&mut self, service: &Service, cancelled: &dyn Fn() -> bool, limit: usize) -> bool {
        for want in std::mem::take(&mut self.wanted) {
            let stamp = stamp(&want.abs);
            let made = match made(service, &want.rel, &want.abs, want.heading.as_deref(), cancelled) {
                Drawn::Made(made) => Ok(made),
                Drawn::Failed(why) => Err(why),
                Drawn::Unclaimed => continue,
            };
            if cancelled() {
                return false;
            }
            self.pages.remove(&want);
            let kept: usize = self.pages.values().filter_map(|f| f.made.as_ref().ok()).map(|m| m.png.len()).sum();
            let made = match made {
                Ok(made) if made.png.len() > limit.saturating_sub(kept) => {
                    let name = want.rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    Err(tr_args("diagram-export-failed", &[("name", name.as_str()), ("why", &tr("diagram-export-too-much"))]))
                }
                other => other,
            };
            self.pages.insert(want, Fetched { stamp, made });
        }
        !cancelled()
    }

    /// The file of the first page that is wanted, for a message.
    pub fn first_wanted(&self) -> String {
        self.wanted.first().and_then(|w| w.rel.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    fn take(&mut self, want: Want) -> Drawn {
        match self.pages.get(&want).filter(|f| f.stamp == stamp(&want.abs)) {
            Some(Fetched { made: Ok(made), .. }) => Drawn::Made(Arc::clone(made)),
            Some(Fetched { made: Err(why), .. }) => Drawn::Failed(why.clone()),
            None => {
                if !self.wanted.contains(&want) {
                    self.wanted.push(want);
                }
                Drawn::Failed(String::new())
            }
        }
    }
}

fn stamp(abs: &Path) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(abs).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

fn made(service: &Service, rel: &Path, abs: &Path, heading: Option<&str>, cancelled: &dyn Fn() -> bool) -> Drawn {
    match for_export_from(service, rel, abs, heading, Form::Pixels, cancelled) {
        Exported::Unclaimed => Drawn::Unclaimed,
        Exported::Failed(why) => Drawn::Failed(why),
        Exported::Picture(p) => match p.pixels(PIXELS_PER_UNIT, cancelled).and_then(|img| crate::diagram::png(&img)) {
            Ok(png) => Drawn::Made(Arc::new(Made { width: p.width, height: p.height, name: p.name, png })),
            Err(why) => Drawn::Failed(why),
        },
    }
}

/// The page as a PNG. Inside [`Prepared::during`] it never waits for the helper; else it blocks as [`for_export`] does.
pub fn drawn(rel: &Path, abs: &Path, heading: Option<&str>) -> Drawn {
    PREPARED.with(|p| match p.borrow_mut().as_mut() {
        None => made(&service(), rel, abs, heading, &|| false),
        Some(_) if !service().claims(rel) => Drawn::Unclaimed,
        // (spacing after `#` names no other page: one entry, one fetch)
        Some(prepared) => prepared.take(Want { rel: rel.to_path_buf(), abs: abs.to_path_buf(), heading: heading.map(str::trim).filter(|h| !h.is_empty()).map(str::to_string) }),
    })
}

/// The page of the file `rel` (at `abs`) that the part after `#` of the link names, for an export. `form` says whether the plain web links of items are kept (a site) or pixels are drawn (the PDF and LaTeX exports). Blocks this thread until the page
/// is there or `cancelled` says so.
pub fn for_export(rel: &Path, abs: &Path, heading: Option<&str>, form: Form, cancelled: &dyn Fn() -> bool) -> Exported {
    for_export_from(&service(), rel, abs, heading, form, cancelled)
}

/// [`for_export`] with the service of the caller: a job of an export takes the one of the thread that started it.
fn for_export_from(service: &Service, rel: &Path, abs: &Path, heading: Option<&str>, form: Form, cancelled: &dyn Fn() -> bool) -> Exported {
    let name = rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let failed = |why: &str| Exported::Failed(tr_args("diagram-export-failed", &[("name", name.as_str()), ("why", why)]));
    let held = match service.get_blocking(rel, abs, &PageSel::of(heading), cancelled) {
        Seen::Unclaimed | Seen::Unavailable(_) | Seen::Loading => return Exported::Unclaimed,
        Seen::Failed(why) => return failed(&why),
        Seen::Ready(held) => held,
    };
    let pictures = |p: &shale_source_protocol::Picture| held.picture_bytes(p);
    let options = SvgOptions { look: Look::paper(), pictures: &pictures, links: form == Form::Site, max_bytes: DEFAULT_MAX_BYTES };
    let svg = match page_svg(&held.page, &held.index, &options) {
        Ok(svg) => svg,
        Err(_) => return failed(&tr("diagram-export-too-big")),
    };
    // the SVG goes through the check every SVG of Shale goes through: no DTD, no reference outside it, a depth and a size limit
    let checked = crate::svg_safe::options(None, std::sync::Arc::new(resvg::usvg::fontdb::Database::new()));
    if let Err(why) = crate::svg_safe::parse(&svg.text, &checked) {
        return failed(&why);
    }
    let layers = match form {
        Form::Pixels => match page_layers(&held.page, &held.index, &options) {
            Ok(layers) => Some(layers),
            Err(_) => return failed(&tr("diagram-export-too-big")),
        },
        Form::Site => None,
    };
    let name = format!("diagram-{}", &crate::digest::sha256_hex(svg.text.as_bytes())[..16]);
    Exported::Picture(Picture { svg: svg.text, width: svg.width, height: svg.height, name, layers })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagram_embed::test_source::FakeSource;
    use crate::diagram_embed::{use_service, Bounds, Limits};
    use test_dir::TestDir;

    // spec: EXT-393
    #[test]
    fn ext_393_the_pictures_of_one_export_have_a_total_limit_and_a_page_over_it_is_named() {
        let dir = TestDir::new("export-limit");
        let service = Service::new(Bounds::STANDARD, Limits::STANDARD);
        service.set_source(Some(FakeSource::new()));
        let _own = use_service(service.clone());
        let mut prepared = Prepared::default();
        for name in ["one.fake", "two.fake"] {
            std::fs::write(dir.join(name), b"page").unwrap();
        }
        let ask = |p: &mut Prepared, name: &str, heading: Option<&str>| p.during(|| drawn(Path::new(name), &dir.join(name), heading));
        ask(&mut prepared, "one.fake", None);
        ask(&mut prepared, "two.fake", None);
        assert!(prepared.fetch_within(&service, &|| false, usize::MAX));
        let Drawn::Made(one) = ask(&mut prepared, "one.fake", None) else { panic!("made") };
        let mut prepared = Prepared::default();
        ask(&mut prepared, "one.fake", None);
        ask(&mut prepared, "two.fake", None);
        // break: no look at the bytes kept in `fetch_within`
        assert!(prepared.fetch_within(&service, &|| false, one.png.len()));
        assert!(matches!(ask(&mut prepared, "one.fake", None), Drawn::Made(_)));
        match ask(&mut prepared, "two.fake", None) {
            Drawn::Failed(why) => assert!(why.contains("two.fake") && why.contains("too large together"), "{why}"),
            _ => panic!("over the limit"),
        }
        assert_eq!(prepared.wants(), 0, "the page over the limit is not asked for again");
    }

    // spec: EXT-393
    #[test]
    fn ext_393_spacing_after_the_hash_names_one_page() {
        let dir = TestDir::new("export-spacing");
        let service = Service::new(Bounds::STANDARD, Limits::STANDARD);
        service.set_source(Some(FakeSource::new()));
        let _own = use_service(service);
        std::fs::write(dir.join("one.fake"), b"page").unwrap();
        let mut prepared = Prepared::default();
        for heading in [Some("Second"), Some(" Second "), Some("Second  "), None, Some("  ")] {
            prepared.during(|| drawn(Path::new("one.fake"), &dir.join("one.fake"), heading));
        }
        // break: `drawn` keeping the text after `#` as it is written
        assert_eq!(prepared.wants(), 2);
    }
}
