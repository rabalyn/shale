//! Showing PDF files inside notes: pages are rendered with the pure-Rust `hayro` renderer on a
//! background thread and kept as textures (re-rendered when the file changes).

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use super::render_limits::{self, DocBudget, Stop};

/// Pages rendered to plain images (sRGB, opaque white background).
pub struct Rendered {
    pub images: Vec<ColorImage>,
    /// Page count of the whole document (may be more than rendered).
    pub total: usize,
    /// The 0-based number of the first page in `images` (a request past the end gives the last page).
    pub first: usize,
    /// Why pages after the last one in `images` were not drawn: the limits of one document (PDF-048).
    pub stopped: Option<Stop>,
}

/// Render up to `max_pages` pages of a PDF at `scale` (1.0 = 72 dpi).
#[cfg(any(test, feature = "bench"))]
pub fn render_pages(data: Vec<u8>, max_pages: usize, scale: f32) -> Result<Rendered, String> {
    render_window(data, 0, max_pages, scale, &mut DocBudget::viewing())
}

/// [`render_pages`] with the time each page may take.
#[cfg(test)]
fn render_pages_within(data: Vec<u8>, max_pages: usize, scale: f32, budget: std::time::Duration) -> Result<Rendered, String> {
    render_window(data, 0, max_pages, scale, &mut DocBudget::viewing().with_page_time(budget))
}

/// Render `take` pages from page `skip` on (PDF-045: a `#page=N` embed is `skip` N-1 and `take` 1, so no page before it is drawn).
fn render_window(data: Vec<u8>, skip: usize, take: usize, scale: f32, doc: &mut DocBudget) -> Result<Rendered, String> {
    let mut images = Vec::new();
    let total = render_each(data, skip, take, scale, doc, |_, _, img| {
        images.push(img);
        true
    })?;
    Ok(Rendered { images, total, first: skip.min(total.saturating_sub(1)), stopped: doc.stopped() })
}

/// The bytes of a PDF file: a file over [`crate::limits::MAX_PDF_FILE_BYTES`] is refused before it is read (SEC-059).
pub fn read_pdf(path: &std::path::Path) -> Result<Vec<u8>, String> {
    crate::limits::read_capped(path, crate::limits::MAX_PDF_FILE_BYTES).map_err(|e| if e.kind() == std::io::ErrorKind::InvalidData { "the PDF file is too large to show".to_string() } else { e.to_string() })
}

/// Render `take` pages from page `skip` on (a `skip` past the end is the last page), one at a time: `each(n, count, image)`
/// gets each page as it is drawn, and `false` from it stops. Gives the page count of the document. A page that is
/// too big, has no usable size or takes longer than the page time of `doc` is an `Err`, with the pages before it already
/// given. The render waits for a free place among [`render_limits::MAX_PARALLEL_DOCUMENTS`] and gives it back when it
/// ends or panics; a page that `doc` refuses (its pixels or its time are spent, PDF-048) ends the loop, `doc.stopped()` says why.
pub fn render_each(data: Vec<u8>, skip: usize, take: usize, scale: f32, doc: &mut DocBudget, mut each: impl FnMut(usize, usize, ColorImage) -> bool) -> Result<usize, String> {
    use hayro::hayro_syntax::Pdf;
    if data.len() as u64 > crate::limits::MAX_PDF_FILE_BYTES {
        return Err("the PDF file is too large to show".to_string());
    }
    let _slot = render_limits::documents().acquire();
    // the embed that asked may be gone by now: then nothing is read or drawn
    if !doc.start() {
        return Err(render_limits::DROPPED.to_string());
    }
    let pdf = Pdf::new(data).map_err(|e| format!("not a readable PDF ({e:?})"))?;
    let cache = hayro::RenderCache::new();
    let pages = pdf.pages();
    let total = pages.len();
    let skip = skip.min(total.saturating_sub(1));
    let count = take.min(total - skip);
    for (n, page) in pages.iter().skip(skip).take(take).enumerate() {
        let scale = page_scale(page.render_dimensions(), scale).ok_or_else(|| format!("page {} has a size that cannot be shown", skip + n + 1))?;
        let (w, h) = page.render_dimensions();
        if !doc.admit((w * scale).ceil() as u64, (h * scale).ceil() as u64) {
            break;
        }
        // the interpreter gives up at the deadline, so a page that draws itself over and over ends
        let budget = doc.page_time();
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
    /// `stopped` says why the pages after the last one were not drawn (PDF-048).
    Ready {
        pages: Vec<TextureHandle>,
        first: usize,
        total: usize,
        stopped: Option<Stop>,
    },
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
/// A render in the background and the sign that somebody still asks for it.
type Entry = (Arc<Mutex<Job>>, Arc<render_limits::Wanted>);
/// The textures of a finished render.
#[derive(Clone)]
struct Shown {
    pages: Vec<TextureHandle>,
    first: usize,
    total: usize,
    stopped: Option<Stop>,
}

type Stored = Result<Shown, String>;

fn jobs() -> &'static Mutex<HashMap<Key, Entry>> {
    static JOBS: OnceLock<Mutex<HashMap<Key, Entry>>> = OnceLock::new();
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
            Ok(s) => PdfState::Ready { pages: s.pages.clone(), first: s.first, total: s.total, stopped: s.stopped },
            Err(e) => PdfState::Failed(e.clone()),
        };
    }
    let job = {
        let mut map = jobs().lock().unwrap();
        if let Some((j, wanted)) = map.get(&key) {
            wanted.touch();
            j.clone()
        } else {
            let j = Arc::new(Mutex::new(Job::Running));
            let wanted = Arc::new(render_limits::Wanted::new(render_limits::WANTED_WITHIN));
            map.insert(key.clone(), (j.clone(), wanted.clone()));
            let (path, jc, ctx2, key2) = (abs.to_path_buf(), j.clone(), ctx.clone(), key.clone());
            // a panic in the renderer (a malformed PDF) ends as an error, not an endless spinner
            crate::jobs::run(
                move || {
                    let (skip, take) = which.window();
                    read_pdf(&path).and_then(|d| render_window(d, skip, take, 1.5, &mut DocBudget::viewing().with_wanted(wanted)))
                },
                move |result| {
                    let result = result.and_then(|r| r);
                    // dropped at its turn: forget it, so the next embed that asks starts a new render
                    if result.as_ref().is_err_and(|e| e == render_limits::DROPPED) {
                        jobs().lock().unwrap().remove(&key2);
                        return;
                    }
                    *jc.lock().unwrap() = Job::Done(result);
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
                Shown { pages, first: r.first, total: r.total, stopped: r.stopped }
            });
            ctx.data_mut(|d| d.insert_temp(tex_id, Arc::new(stored.clone())));
            jobs().lock().unwrap().remove(&key);
            match stored {
                Ok(s) => PdfState::Ready { pages: s.pages, first: s.first, total: s.total, stopped: s.stopped },
                Err(e) => PdfState::Failed(e),
            }
        }
    }
}

/// The line that tells the reader that `rest` pages of a PDF are not shown, and why (PDF-048).
pub fn stopped_line(why: Stop, rest: usize) -> String {
    match why {
        Stop::Pixels => crate::i18n::tr_count("pdf-rest-not-shown-memory", rest),
        Stop::Time => crate::i18n::tr_count("pdf-rest-not-shown-time", rest),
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
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        while std::time::Instant::now() < end {
            if !matches!(state, PdfState::Loading) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            state = pdf_pages(&ctx, &f, Which::First(5));
        }
        match state {
            PdfState::Ready { pages, first, total, stopped } => {
                assert_eq!((first, total, stopped), (0, 3, None));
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
        let total = render_each(sample_pdf(), 2, 1, 1.0, &mut DocBudget::viewing(), |n, count, _| {
            drawn.push((n, count));
            true
        })
        .unwrap();
        assert_eq!((total, drawn), (3, vec![(0, 1)]), "page 3 of 3 is the only page drawn");
        // a page past the end is the last page, still one page
        let r = render_window(sample_pdf(), 199, 1, 1.0, &mut DocBudget::viewing()).unwrap();
        assert_eq!((r.images.len(), r.first, r.total), (1, 2, 3));
        let r = render_window(sample_pdf(), 1, 1, 1.0, &mut DocBudget::viewing()).unwrap();
        assert_eq!((r.images.len(), r.first), (1, 1));
        assert_eq!(Which::of(Some(3), 50).window(), (2, 1));
        assert_eq!(Which::of(None, 50).window(), (0, 50));
    }

    // spec: PDF-048
    #[test]
    fn pdf_048_pages_over_the_pixel_budget_are_not_drawn_and_the_rest_is_counted() {
        // a page of the sample is 300 × 200 pixels at scale 1: 240 000 bytes; the budget holds two of the three
        let mut doc = DocBudget::new(crate::limits::PDF_RENDER_BUDGET, render_limits::DOCUMENT_TIME_BUDGET, 2 * 240_000 + 1);
        let r = render_window(sample_pdf(), 0, 50, 1.0, &mut doc).unwrap();
        assert_eq!((r.images.len(), r.total, r.stopped), (2, 3, Some(Stop::Pixels)));
        // with room for all of them nothing is stopped
        let r = render_window(sample_pdf(), 0, 50, 1.0, &mut DocBudget::viewing()).unwrap();
        assert_eq!((r.images.len(), r.stopped), (3, None));
    }

    // spec: PDF-048
    #[test]
    fn pdf_048_a_document_whose_time_is_spent_starts_no_page() {
        let mut doc = DocBudget::new(crate::limits::PDF_RENDER_BUDGET, std::time::Duration::ZERO, render_limits::DOCUMENT_PIXEL_BYTES);
        let mut started = 0;
        let total = render_each(sample_pdf(), 0, 50, 1.0, &mut doc, |_, _, _| {
            started += 1;
            true
        })
        .unwrap();
        assert_eq!((started, total, doc.stopped()), (0, 3, Some(Stop::Time)));
    }

    // spec: PDF-048
    #[test]
    fn pdf_048_a_queued_render_whose_embed_is_gone_draws_and_reads_no_page() {
        // the bytes are not a PDF: a render that parsed them would say so, this one is dropped before
        let gone = std::sync::Arc::new(render_limits::Wanted::new(std::time::Duration::ZERO));
        let mut pages = 0;
        let r = render_each(b"not a pdf".to_vec(), 0, 50, 1.0, &mut DocBudget::viewing().with_wanted(gone), |_, _, _| {
            pages += 1;
            true
        });
        assert_eq!((r, pages), (Err(render_limits::DROPPED.to_string()), 0));
        // (other tests render beside this one: the places of the process are theirs too, so the test looks at its own thread's)
        assert_eq!(render_limits::held_here(), 0, "its slot is free again");
    }

    // spec: PDF-048
    #[test]
    fn pdf_048_renders_started_together_never_hold_more_than_two_places() {
        // each render says how many places its thread still holds when it has ended: none (the process-wide count of places
        // includes the renders of other tests that run beside this one, so it is not looked at)
        let threads: Vec<_> = (0..6).map(|_| std::thread::spawn(|| (render_pages(sample_pdf(), 3, 1.0).map(|r| r.images.len()), render_limits::held_here()))).collect();
        for t in threads {
            assert_eq!(t.join().unwrap(), (Ok(3), 0));
        }
        assert!(render_limits::documents().peak() <= render_limits::MAX_PARALLEL_DOCUMENTS, "{}", render_limits::documents().peak());
    }

    // spec: PDF-045
    #[test]
    fn pdf_045_the_background_job_of_a_page_embed_keeps_one_texture() {
        let dir = test_dir::TestDir::new("pdfview-page");
        let f = dir.join("s.pdf");
        std::fs::write(&f, sample_pdf()).unwrap();
        let ctx = egui::Context::default();
        let mut state = pdf_pages(&ctx, &f, Which::Page(2));
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        while std::time::Instant::now() < end {
            if !matches!(state, PdfState::Loading) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            state = pdf_pages(&ctx, &f, Which::Page(2));
        }
        match state {
            PdfState::Ready { pages, first, total, .. } => assert_eq!((pages.len(), first, total), (1, 1, 3)),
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
