//! Showing PDF files inside notes: pages are rendered with the pure-Rust `hayro` renderer on a
//! background thread and kept as textures (re-rendered when the file changes).

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

/// Pages rendered to plain images (sRGB, opaque white background).
pub struct Rendered {
    pub images: Vec<ColorImage>,
    /// Page count of the whole document (may be more than rendered).
    pub total: usize,
    /// The 0-based number of the first page in `images` (a request past the end gives the last page).
    pub first: usize,
}

/// Render up to `max_pages` pages of a PDF at `scale` (1.0 = 72 dpi).
pub fn render_pages(data: Vec<u8>, max_pages: usize, scale: f32) -> Result<Rendered, String> {
    render_window(data, 0, max_pages, scale, crate::limits::PDF_RENDER_BUDGET)
}

/// [`render_pages`] with the time each page may take.
#[cfg(test)]
fn render_pages_within(data: Vec<u8>, max_pages: usize, scale: f32, budget: std::time::Duration) -> Result<Rendered, String> {
    render_window(data, 0, max_pages, scale, budget)
}

/// Render `take` pages from page `skip` on (PDF-045: a `#page=N` embed is `skip` N-1 and `take` 1, so no page before it is drawn).
fn render_window(data: Vec<u8>, skip: usize, take: usize, scale: f32, budget: std::time::Duration) -> Result<Rendered, String> {
    let mut images = Vec::new();
    let total = render_each(data, skip, take, scale, budget, |_, _, img| {
        images.push(img);
        true
    })?;
    Ok(Rendered { images, total, first: skip.min(total.saturating_sub(1)) })
}

/// The bytes of a PDF file: a file over [`crate::limits::MAX_PDF_FILE_BYTES`] is refused before it is read (SEC-059).
pub fn read_pdf(path: &std::path::Path) -> Result<Vec<u8>, String> {
    crate::limits::read_capped(path, crate::limits::MAX_PDF_FILE_BYTES).map_err(|e| if e.kind() == std::io::ErrorKind::InvalidData { "the PDF file is too large to show".to_string() } else { e.to_string() })
}

/// Render `take` pages from page `skip` on (a `skip` past the end is the last page), one at a time: `each(n, count, image)`
/// gets each page as it is drawn, and `false` from it stops. Gives the page count of the document. A page that is
/// too big, has no usable size or takes longer than `budget` is an `Err`, with the pages before it already given.
pub fn render_each(data: Vec<u8>, skip: usize, take: usize, scale: f32, budget: std::time::Duration, mut each: impl FnMut(usize, usize, ColorImage) -> bool) -> Result<usize, String> {
    use hayro::hayro_syntax::Pdf;
    if data.len() as u64 > crate::limits::MAX_PDF_FILE_BYTES {
        return Err("the PDF file is too large to show".to_string());
    }
    let pdf = Pdf::new(data).map_err(|e| format!("not a readable PDF ({e:?})"))?;
    let cache = hayro::RenderCache::new();
    let pages = pdf.pages();
    let total = pages.len();
    let skip = skip.min(total.saturating_sub(1));
    let count = take.min(total - skip);
    for (n, page) in pages.iter().skip(skip).take(take).enumerate() {
        let scale = page_scale(page.render_dimensions(), scale).ok_or_else(|| format!("page {} has a size that cannot be shown", skip + n + 1))?;
        // the interpreter gives up at the deadline, so a page that draws itself over and over ends
        let started = std::time::Instant::now();
        hayro::hayro_interpret::set_deadline(Some(started + budget));
        let pm = hayro::render(page, &cache, &Default::default(), &Default::default(), &hayro::PixmapSettings { x_scale: scale, y_scale: scale, bg_color: hayro::vello_cpu::color::palette::css::WHITE });
        hayro::hayro_interpret::set_deadline(None);
        if started.elapsed() >= budget {
            return Err(format!("page {} takes too long to draw", skip + n + 1));
        }
        let size = [pm.width() as usize, pm.height() as usize];
        if !each(n, count, ColorImage::from_rgba_premultiplied(size, pm.data_as_u8_slice())) {
            break;
        }
    }
    Ok(total)
}

/// The scale a page of `size` points is drawn at: `wanted`, less when a side would be over the texture limit; `None` for a
/// size that is not finite, empty or longer than a page may be.
pub fn page_scale(size: (f32, f32), wanted: f32) -> Option<f32> {
    let (w, h) = size;
    let longest = w.max(h);
    if !w.is_finite() || !h.is_finite() || !wanted.is_finite() || wanted <= 0.0 || w < 1.0 || h < 1.0 || longest > crate::limits::MAX_PDF_PAGE_POINTS {
        return None;
    }
    Some(wanted.min(crate::limits::MAX_TEXTURE_SIDE as f32 / longest))
}

pub enum PdfState {
    Loading,
    /// The textures of the pages asked for; `first` is the 0-based number of the first of them.
    Ready { pages: Vec<TextureHandle>, first: usize, total: usize },
    Failed(String),
}

enum Job {
    Running,
    Done(Result<Rendered, String>),
}

/// Which pages of a PDF are wanted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Which {
    /// The first `n` pages.
    First(usize),
    /// Page `n` (1-based) alone, the last page when the file has fewer (PDF-045).
    Page(usize),
}

impl Which {
    /// The page of `#page=N` if the link asks for one, else the first `n` pages.
    pub fn of(page: Option<usize>, n: usize) -> Which {
        page.map_or(Which::First(n), Which::Page)
    }

    /// The first page to draw (0-based) and how many.
    fn window(self) -> (usize, usize) {
        match self {
            Which::First(n) => (0, n),
            Which::Page(p) => (p.saturating_sub(1), 1),
        }
    }
}

type Key = (PathBuf, Option<SystemTime>, Which);
type Stored = Result<(Vec<TextureHandle>, usize, usize), String>;

fn jobs() -> &'static Mutex<HashMap<Key, Arc<Mutex<Job>>>> {
    static JOBS: OnceLock<Mutex<HashMap<Key, Arc<Mutex<Job>>>>> = OnceLock::new();
    JOBS.get_or_init(Default::default)
}

/// The pages `which` of a PDF as textures: only those are rendered. Starts rendering in the background on
/// the first call and returns `Loading` until it is done (the UI is asked to repaint then).
pub fn pdf_pages(ctx: &egui::Context, abs: &Path, which: Which) -> PdfState {
    let mtime = std::fs::metadata(abs).and_then(|m| m.modified()).ok();
    let key: Key = (abs.to_path_buf(), mtime, which);
    let tex_id = egui::Id::unique(("shale-pdf", key.clone()));
    if let Some(done) = ctx.data(|d| d.get_temp::<Arc<Stored>>(tex_id)) {
        return match &*done {
            Ok((pages, first, total)) => PdfState::Ready { pages: pages.clone(), first: *first, total: *total },
            Err(e) => PdfState::Failed(e.clone()),
        };
    }
    let job = {
        let mut map = jobs().lock().unwrap();
        if let Some(j) = map.get(&key) {
            j.clone()
        } else {
            let j = Arc::new(Mutex::new(Job::Running));
            map.insert(key.clone(), j.clone());
            let (path, jc, ctx2) = (abs.to_path_buf(), j.clone(), ctx.clone());
            // a panic in the renderer (a malformed PDF) ends as an error, not an endless spinner
            crate::jobs::run(
                move || {
                    let (skip, take) = which.window();
                    read_pdf(&path).and_then(|d| render_window(d, skip, take, 1.5, crate::limits::PDF_RENDER_BUDGET))
                },
                move |result| {
                    *jc.lock().unwrap() = Job::Done(result.and_then(|r| r));
                    ctx2.request_repaint();
                },
            );
            j
        }
    };
    let mut guard = job.lock().unwrap();
    match std::mem::replace(&mut *guard, Job::Running) {
        Job::Running => PdfState::Loading,
        Job::Done(result) => {
            let stored: Stored = result.map(|r| {
                let first = r.first;
                let pages = r.images.into_iter().enumerate().map(|(i, img)| crate::limits::load_texture(ctx, format!("{}#{}", abs.display(), first + i), img, TextureOptions::LINEAR)).collect();
                (pages, r.first, r.total)
            });
            ctx.data_mut(|d| d.insert_temp(tex_id, Arc::new(stored.clone_ok())));
            jobs().lock().unwrap().remove(&key);
            match stored {
                Ok((pages, first, total)) => PdfState::Ready { pages, first, total },
                Err(e) => PdfState::Failed(e),
            }
        }
    }
}

trait CloneOk {
    fn clone_ok(&self) -> Self;
}
impl CloneOk for Stored {
    fn clone_ok(&self) -> Self {
        match self {
            Ok((p, f, t)) => Ok((p.clone(), *f, *t)),
            Err(e) => Err(e.clone()),
        }
    }
}

pub fn is_pdf(p: &Path) -> bool {
    p.extension().map(|e| e.eq_ignore_ascii_case("pdf")).unwrap_or(false)
}

#[cfg(test)]
pub(crate) fn sample_pdf() -> Vec<u8> {
    let mut d = crate::pdf::write::Doc::new("sample");
    for i in 0..3 {
        let p = d.add_page(300.0, 200.0);
        d.page(p).rect(20.0, 20.0, 260.0, 160.0, Some(crate::pdf::write::Rgba(40, 90, 200, 255)), None);
        d.page(p).text(crate::pdf::write::TextStyle::plain(crate::pdf::write::FontKind::Sans, 24.0, crate::pdf::write::Rgba(255, 255, 255, 255)), 40.0, 110.0, &format!("Page {}", i + 1));
    }
    d.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: PDF-002
    #[test]
    fn renders_pages() {
        let r = render_pages(sample_pdf(), 2, 1.0).unwrap();
        assert_eq!(r.total, 3);
        assert_eq!(r.images.len(), 2);
        assert_eq!(r.images[0].size, [300, 200]);
        assert!(render_pages(b"not a pdf".to_vec(), 1, 1.0).is_err());
    }

    /// A small PDF made by hand: `objects[i]` is object `i + 1` (the page tree is 1 and 2, the first page 3).
    fn raw_pdf(media_box: &str, objects: &[String]) -> Vec<u8> {
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        let all = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [{media_box}] /Contents 4 0 R /Resources << /XObject << /F0 5 0 R >> >> >>"),
        ];
        for (i, body) in all.iter().chain(objects).enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", i + 1).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes());
        for o in &offsets {
            out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", offsets.len() + 1).as_bytes());
        out
    }

    fn stream(content: &str, dict: &str) -> String {
        format!("<< /Length {} {dict} >>\nstream\n{content}\nendstream", content.len())
    }

    // spec: SEC-045
    #[test]
    fn sec_045_a_page_is_drawn_no_wider_than_the_texture_limit_and_a_huge_or_odd_page_is_refused() {
        let content = stream("0 0 1 rg 0 0 100 100 re f", "");
        let wide = raw_pdf("0 0 6000 100", &[content.clone(), stream("", "/Type /XObject /Subtype /Form /BBox [0 0 1 1]")]);
        let r = render_pages(wide, 1, 2.0).unwrap();
        assert!(r.images[0].size[0] <= crate::limits::MAX_TEXTURE_SIDE && r.images[0].size[0] >= 4000, "{:?}", r.images[0].size);
        let huge = raw_pdf("0 0 100000 10", &[content.clone(), stream("", "/Type /XObject /Subtype /Form /BBox [0 0 1 1]")]);
        assert!(render_pages(huge, 1, 1.0).err().unwrap().contains("cannot be shown"));
        assert_eq!(page_scale((300.0, 200.0), 1.5), Some(1.5));
        assert_eq!(page_scale((f32::NAN, 200.0), 1.5), None);
        assert_eq!(page_scale((f32::INFINITY, 200.0), 1.5), None);
        assert_eq!(page_scale((0.0, 200.0), 1.5), None);
    }

    // spec: SEC-045
    #[test]
    fn sec_045_a_page_that_draws_forms_inside_forms_without_end_stops_at_its_time_budget() {
        // 26 forms, each draws the next twice: 2^26 draws
        let mut objects = vec![stream("/F0 Do", "")];
        for n in 0..26 {
            let next = if n == 25 { String::new() } else { "/F1 Do /F1 Do".to_string() };
            let res = format!("/Resources << /XObject << /F1 {} 0 R >> >>", 6 + n);
            objects.push(stream(&next, &format!("/Type /XObject /Subtype /Form /BBox [0 0 100 100] {res}")));
        }
        let started = std::time::Instant::now();
        let err = render_pages_within(raw_pdf("0 0 100 100", &objects), 1, 1.0, std::time::Duration::from_millis(300)).err();
        assert!(err.is_some_and(|e| e.contains("takes too long")));
        assert!(started.elapsed() < std::time::Duration::from_secs(30), "the render ended at its budget");
    }

    // spec: SEC-045
    #[test]
    fn sec_045_a_pdf_file_over_the_size_cap_is_refused_before_it_is_read() {
        let big = vec![b'%'; crate::limits::MAX_PDF_FILE_BYTES as usize + 1];
        assert!(render_pages(big, 1, 1.0).err().unwrap().contains("too large"));
    }

    // spec: JOB-001, PDF-002
    #[test]
    fn background_rendering_becomes_ready() {
        let dir = test_dir::TestDir::new("pdfview");
        let f = dir.join("s.pdf");
        std::fs::write(&f, sample_pdf()).unwrap();
        let ctx = egui::Context::default();
        let mut state = pdf_pages(&ctx, &f, Which::First(5));
        for _ in 0..200 {
            if !matches!(state, PdfState::Loading) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            state = pdf_pages(&ctx, &f, Which::First(5));
        }
        match state {
            PdfState::Ready { pages, first, total } => {
                assert_eq!((first, total), (0, 3));
                assert_eq!(pages.len(), 3);
            }
            _ => panic!("PDF should render"),
        }
    }

    // spec: PDF-045
    #[test]
    fn pdf_045_an_embed_with_a_page_renders_that_page_alone() {
        // the pages drawn are counted by the callback of the renderer, not timed (DEV-130)
        let mut drawn = Vec::new();
        let total = render_each(sample_pdf(), 2, 1, 1.0, crate::limits::PDF_RENDER_BUDGET, |n, count, _| {
            drawn.push((n, count));
            true
        })
        .unwrap();
        assert_eq!((total, drawn), (3, vec![(0, 1)]), "page 3 of 3 is the only page drawn");
        // a page past the end is the last page, still one page
        let r = render_window(sample_pdf(), 199, 1, 1.0, crate::limits::PDF_RENDER_BUDGET).unwrap();
        assert_eq!((r.images.len(), r.first, r.total), (1, 2, 3));
        let r = render_window(sample_pdf(), 1, 1, 1.0, crate::limits::PDF_RENDER_BUDGET).unwrap();
        assert_eq!((r.images.len(), r.first), (1, 1));
        assert_eq!(Which::of(Some(3), 50).window(), (2, 1));
        assert_eq!(Which::of(None, 50).window(), (0, 50));
    }

    // spec: PDF-045
    #[test]
    fn pdf_045_the_background_job_of_a_page_embed_keeps_one_texture() {
        let dir = test_dir::TestDir::new("pdfview-page");
        let f = dir.join("s.pdf");
        std::fs::write(&f, sample_pdf()).unwrap();
        let ctx = egui::Context::default();
        let mut state = pdf_pages(&ctx, &f, Which::Page(2));
        for _ in 0..200 {
            if !matches!(state, PdfState::Loading) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            state = pdf_pages(&ctx, &f, Which::Page(2));
        }
        match state {
            PdfState::Ready { pages, first, total } => assert_eq!((pages.len(), first, total), (1, 1, 3)),
            _ => panic!("PDF should render"),
        }
    }

    // spec: SEC-059
    #[test]
    fn sec_059_a_pdf_file_over_the_cap_is_refused_before_it_is_read() {
        let dir = test_dir::TestDir::new("pdfview-cap");
        let big = dir.join("big.pdf");
        std::fs::File::create(&big).unwrap().set_len(crate::limits::MAX_PDF_FILE_BYTES + 1).unwrap();
        assert_eq!(read_pdf(&big).unwrap_err(), "the PDF file is too large to show");
        let ok = dir.join("ok.pdf");
        std::fs::write(&ok, sample_pdf()).unwrap();
        assert_eq!(read_pdf(&ok).unwrap(), sample_pdf());
        assert!(read_pdf(&dir.join("none.pdf")).is_err());
    }
}
