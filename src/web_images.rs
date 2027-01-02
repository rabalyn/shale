//! Images from the web, `![alt](https://…)` alone on a line (#741, EDIT-176, CFG-089).
//!
//! The editor preview and the reading view show such an image from a cache file: the picture is
//! fetched by the loader of the feed (`image_cache::ImageCache`: the system `curl` through the
//! same checked download, no login, a size limit, on worker threads, the window never waits) into
//! the folder of its own cache (USE-027). With the setting off (the default) nothing is
//! fetched: a box says where the image would come from, and a click loads that one image. With
//! the setting on every such image loads when it is shown. The exports keep the link unless their own box "Include images from the web"
//! is ticked: then they fetch it here ([`for_export`], EDIT-186, #793).

use crate::image_cache::ImageCache;
use crate::lists::{find_web_links, WebLink};
use eframe::egui;
use std::collections::HashSet;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// An image of a note: `![alt](https://…)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// the whole `![alt](url)` (bytes of the text)
    pub range: Range<usize>,
    pub url: String,
    pub alt: String,
}

/// What a frame shows of one image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Web {
    /// not loaded and not asked for: a box to click
    Click,
    /// on its way
    Loading,
    /// the file in the cache
    Ready(PathBuf),
    /// it could not be fetched or is no picture
    Failed(String),
}

/// The images of `text` that are written `![alt](http(s)://…)`, not in code.
pub fn images(text: &str) -> Vec<Found> {
    if !text.contains("](http") {
        return Vec::new();
    }
    images_in(text, &find_web_links(text))
}

/// The images among the web links of `text` (as [`find_web_links`] found them, possibly moved by a key typed into plain
/// prose, EDIT-195).
pub fn images_in(text: &str, links: &[WebLink]) -> Vec<Found> {
    links.iter().filter(|w| text.as_bytes()[w.range.start] == b'!' && is_http(&w.url)).map(|w| Found { alt: if w.label == w.url { String::new() } else { w.label.clone() }, url: w.url.clone(), range: w.range.clone() }).collect()
}

/// The image that is all of a line, as the reading view shows it in a block; ranges are in the line.
pub fn alone(line: &str) -> Option<Found> {
    let t = line.trim();
    if !t.starts_with("![") || !t.ends_with(')') {
        return None;
    }
    images(line).into_iter().find(|f| line[f.range.clone()] == *t)
}

fn is_http(url: &str) -> bool {
    let l = url.to_ascii_lowercase();
    l.starts_with("https://") || l.starts_with("http://")
}

/// The host of an address, for the words of the box.
pub fn host_of(url: &str) -> String {
    url.split_once("://").map_or(url, |(_, rest)| rest).split(['/', '?', '#']).next().unwrap_or("").to_string()
}

#[derive(Default)]
struct State {
    /// the global setting CFG-089: every image loads when it is shown
    enabled: bool,
    /// the folder of the cache of pictures from the web (USE-027); None: nothing can be fetched
    dir: Option<PathBuf>,
    /// the addresses a click asked for in this run
    asked: HashSet<String>,
    cache: Option<ImageCache>,
}

type Shared = Arc<Mutex<State>>;

fn shared(ctx: &egui::Context) -> Shared {
    ctx.data_mut(|d| d.get_temp_mut_or_insert_with(egui::Id::unique("shale-web-images"), Shared::default).clone())
}

/// The cache folder as the last frame set it, for the exports, which run on threads that have no window context (EDIT-186).
#[cfg(not(test))]
static JOB_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);
// In a test build every frame of a test window would set the one folder of the process under the tests of the exports, which run
// as threads of one process: a window's folder is one per thread, and a test of an export sets its own (see `testing::set_job_dir`).
#[cfg(test)]
thread_local! {
    static JOB_DIR: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}
#[cfg(test)]
static JOB_DIR_OVERRIDE: Mutex<Option<PathBuf>> = Mutex::new(None);

fn window_dir() -> Option<PathBuf> {
    #[cfg(not(test))]
    return JOB_DIR.lock().unwrap_or_else(|e| e.into_inner()).clone();
    #[cfg(test)]
    return JOB_DIR_OVERRIDE.lock().unwrap_or_else(|e| e.into_inner()).clone().or_else(|| JOB_DIR.with(|d| d.borrow().clone()));
}

fn set_window_dir(dir: &std::path::Path) {
    #[cfg(not(test))]
    {
        *JOB_DIR.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir.to_path_buf());
    }
    #[cfg(test)]
    JOB_DIR.with(|d| *d.borrow_mut() = Some(dir.to_path_buf()));
}

/// The folder of the cache of pictures from the web, for a job (an export): the window's, else (the command line `shale export-site`) the default place of the cache.
pub fn job_dir() -> PathBuf {
    window_dir().unwrap_or_else(|| crate::userdirs::cache_dir().unwrap_or_else(crate::userdirs::no_home_dir).join("shale").join("web-pictures"))
}

/// What an export makes of the web images of a text (EDIT-186).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Included {
    /// the text with each image that was downloaded written as a picture of the cache's file
    pub text: String,
    /// one line for each image that could not be had: it was written as a link instead
    pub warnings: Vec<String>,
    /// the `file://` address of each picture that was written (the exact text of the destination): the pictures the export may take
    /// from outside the vault, and no others (DOCX-023)
    pub files: Vec<String>,
}

/// Whether `path` is a file of the folder the web images of the exports are downloaded into ([`job_dir`]).
pub fn is_cache_file(path: &std::path::Path) -> bool {
    let canon = |p: &std::path::Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    canon(path).starts_with(canon(&job_dir()))
}

/// The `file://` address of a file, for a link destination in `<…>`.
pub fn file_address(path: &std::path::Path) -> String {
    let p: String = path.to_string_lossy().replace('\\', "/").chars().flat_map(|c| if matches!(c, ' ' | '%' | '<' | '>' | '#' | '(' | ')') { format!("%{:02X}", c as u32).chars().collect::<Vec<_>>() } else { vec![c] }).collect();
    if p.starts_with('/') {
        format!("file://{p}")
    } else {
        format!("file:///{p}")
    }
}

/// The web images of `text` for an export (EDIT-186, #793). `include` is the box of the export dialog: off, the text is
/// returned as it is (the images stay links). On, each image `![alt](https://…)` is fetched into the cache folder `dir` (None:
/// the folder of the window, [`job_dir`]) and written as a picture of a file outside the vault, `![alt](<file://…>)`, which every export
/// prints (MEDIA-016); one that cannot be had (offline, too big, refused, no picture) is written as the link `[alt](https://…)`
/// and named in `warnings`. Blocking: for the thread of an export, never for a frame.
pub fn for_export(text: &str, include: bool, dir: Option<&std::path::Path>) -> Included {
    let found = if include { images(text) } else { Vec::new() };
    if found.is_empty() {
        return Included { text: text.to_string(), warnings: Vec::new(), files: Vec::new() };
    }
    let dir = dir.map(std::path::Path::to_path_buf).unwrap_or_else(job_dir);
    let mut fetched: std::collections::HashMap<String, Result<PathBuf, String>> = std::collections::HashMap::new();
    let mut out = text.to_string();
    let mut warnings: Vec<String> = Vec::new();
    let mut files: Vec<String> = Vec::new();
    // from the end, so that the ranges before stay right
    for f in found.iter().rev() {
        let got = fetched.entry(f.url.clone()).or_insert_with(|| crate::image_cache::fetch(&dir, &f.url));
        let written = match got {
            Ok(path) => {
                let address = file_address(path);
                if !files.contains(&address) {
                    files.push(address.clone());
                }
                format!("![{}](<{}>)", f.alt, address)
            }
            Err(e) => {
                let w = format!("The image {} could not be included ({e}): it is a link", f.url);
                if !warnings.contains(&w) {
                    warnings.push(w);
                }
                format!("[{}]({})", if f.alt.is_empty() { &f.url } else { &f.alt }, f.url)
            }
        };
        out.replace_range(f.range.clone(), &written);
    }
    warnings.reverse();
    Included { text: out, warnings, files }
}

/// Word: the web images of a text as plain links, so that pandoc, which would fetch them itself, does not (EDIT-186; the box is off).
pub fn as_links(text: &str) -> String {
    let mut out = text.to_string();
    for f in images(text).iter().rev() {
        out.replace_range(f.range.clone(), &format!("[{}]({})", if f.alt.is_empty() { &f.url } else { &f.alt }, f.url));
    }
    out
}

/// Tell the loader the setting and the cache folder (every frame; cheap).
pub fn configure(ctx: &egui::Context, enabled: bool, dir: PathBuf) {
    set_window_dir(&dir);
    let shared = shared(ctx);
    let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
    st.enabled = enabled;
    if st.dir.as_ref() != Some(&dir) {
        st.dir = Some(dir);
        st.cache = None;
    }
}

/// The pictures of the cache were cleared or pruned: each is fetched again when it is shown next (USE-027).
pub fn forget(ctx: &egui::Context) {
    if let Some(cache) = &shared(ctx).lock().unwrap_or_else(|e| e.into_inner()).cache {
        cache.forget_all();
    }
}

/// A click on the box of `url`: it loads from now on, this run.
pub fn allow(ctx: &egui::Context, url: &str) {
    shared(ctx).lock().unwrap_or_else(|e| e.into_inner()).asked.insert(url.to_string());
    ctx.request_repaint();
}

/// What to show for `url` now. Never waits: the first ask of a loadable address starts its fetch.
pub fn look(ctx: &egui::Context, url: &str) -> Web {
    let shared = shared(ctx);
    let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
    if !(st.enabled || st.asked.contains(url)) {
        return Web::Click;
    }
    let Some(dir) = st.dir.clone() else { return Web::Failed("There is no folder for pictures from the web".into()) };
    let cache = st.cache.get_or_insert_with(|| ImageCache::new(ctx, dir));
    match cache.get(url) {
        Some(path) => Web::Ready(path),
        None if cache.failed(url) => Web::Failed(format!("The image could not be loaded: {}", host_of(url))),
        None => Web::Loading,
    }
}

/// Tests of the exports: the cache folder a job (an export) uses, and a picture in it for an address (what a download would have made).
#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    /// Holds the cache folder of the jobs of one test; the next test that sets one waits for this to be dropped.
    pub struct JobDirGuard {
        _serial: std::sync::MutexGuard<'static, ()>,
    }

    impl Drop for JobDirGuard {
        fn drop(&mut self) {
            *JOB_DIR_OVERRIDE.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
    }

    /// `dir` is the cache folder of every export (on any thread) until the guard is dropped.
    #[must_use = "the folder is the jobs' only while the guard lives"]
    pub fn set_job_dir(dir: &std::path::Path) -> JobDirGuard {
        static SERIAL: Mutex<()> = Mutex::new(());
        let serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        *JOB_DIR_OVERRIDE.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir.to_path_buf());
        JobDirGuard { _serial: serial }
    }

    /// A real PNG of 40 by 30 pixels in the cache `dir` as the file of `url`, so that no download is made.
    pub fn cache_picture(dir: &std::path::Path, url: &str) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let file = dir.join(format!("{:016x}.png", crate::digest::fnv(url)));
        image::RgbaImage::from_pixel(40, 30, image::Rgba([20, 20, 230, 255])).save(&file).unwrap();
        file
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EDIT-186
    #[test]
    fn edit_186_with_the_box_off_the_text_is_as_it_was_and_word_gets_plain_links() {
        let text = "a ![Sea](https://example.invalid/a.png) b\n\n![](https://example.invalid/b.png)\n";
        assert_eq!(for_export(text, false, None), Included { text: text.to_string(), warnings: vec![], files: vec![] });
        assert_eq!(as_links(text), "a [Sea](https://example.invalid/a.png) b\n\n[https://example.invalid/b.png](https://example.invalid/b.png)\n");
        assert_eq!(as_links("![local](pic.png) and `![c](https://e.org/d.png)`\n"), "![local](pic.png) and `![c](https://e.org/d.png)`\n", "a picture of the vault and code are left alone");
    }

    // spec: EDIT-186
    #[test]
    fn edit_186_a_picture_of_the_cache_is_written_as_a_file_and_one_that_fails_as_a_link_with_a_warning() {
        let dir = test_dir::TestDir::new("web-images-export");
        let cache = dir.join("pictures");
        let (hit, miss) = ("https://example.invalid/hit.png", "https://example.invalid/miss.png");
        let file = testing::cache_picture(&cache, hit);
        let text = format!("![Sea]({hit}) and ![Gone]({miss}) and ![]({miss}) and ![Sea again]({hit})\n");
        let got = for_export(&text, true, Some(&cache));
        let address = file_address(&file);
        assert_eq!(got.text, format!("![Sea](<{address}>) and [Gone]({miss}) and [{miss}]({miss}) and ![Sea again](<{address}>)\n"));
        // one line for the address, though it was in the text twice; the export goes on
        assert_eq!(got.warnings.len(), 1, "{:?}", got.warnings);
        assert!(got.warnings[0].starts_with(&format!("The image {miss} could not be included")) && got.warnings[0].ends_with(": it is a link"), "{:?}", got.warnings);
        // the address of a file is one that the media links read back, spaces and brackets included
        let odd = std::path::Path::new("/tmp/a b/c(1)#.png");
        assert_eq!(crate::media::file_uri_path(&file_address(odd)), Some(odd.to_path_buf()));
    }

    // spec: EDIT-176
    #[test]
    fn edit_176_an_image_from_the_web_is_found_with_its_alt_text_and_not_in_code() {
        let text = "![Sea](https://e.org/a.png) and ![](http://e.org/b.jpg) [no](https://e.org/c.png) ![local](pic.png) `![c](https://e.org/d.png)`\n";
        let found = images(text);
        assert_eq!(found.iter().map(|f| (&text[f.range.clone()], f.url.as_str(), f.alt.as_str())).collect::<Vec<_>>(), [("![Sea](https://e.org/a.png)", "https://e.org/a.png", "Sea"), ("![](http://e.org/b.jpg)", "http://e.org/b.jpg", "")]);
        assert_eq!(alone("  ![Sea](https://e.org/a.png)  ").map(|f| f.url), Some("https://e.org/a.png".to_string()));
        assert_eq!(alone("text ![Sea](https://e.org/a.png)"), None, "inside a line it stays a link");
        assert_eq!(alone("![local](pic.png)"), None);
        assert_eq!(host_of("https://img.example.org:8080/a/b.png?x=1"), "img.example.org:8080");
    }

    // spec: EDIT-176, CFG-089
    #[test]
    fn edit_176_with_the_setting_off_a_box_asks_and_a_click_loads_that_one_image() {
        let ctx = egui::Context::default();
        let dir = test_dir::TestDir::new("web-images");
        configure(&ctx, false, dir.join("pictures"));
        let (a, b) = ("https://example.invalid/a.png", "https://example.invalid/b.png");
        assert_eq!(look(&ctx, a), Web::Click, "off: nothing is fetched");
        assert_eq!(look(&ctx, b), Web::Click);
        allow(&ctx, a);
        assert_ne!(look(&ctx, a), Web::Click, "the click loads this image");
        assert_eq!(look(&ctx, b), Web::Click, "and no other");
        // the address does not exist here: the fetch fails without waiting
        let mut last = look(&ctx, a);
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        while std::time::Instant::now() < end {
            if matches!(last, Web::Failed(_)) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            last = look(&ctx, a);
        }
        assert!(matches!(last, Web::Failed(_)), "{last:?}");
    }

    // spec: EDIT-176, CFG-089
    #[test]
    fn edit_176_with_the_setting_on_every_image_loads_and_a_cached_one_is_ready() {
        let ctx = egui::Context::default();
        let dir = test_dir::TestDir::new("web-images-on");
        let pictures = dir.join("pictures");
        configure(&ctx, true, pictures.clone());
        let url = "https://example.invalid/c.png";
        assert_ne!(look(&ctx, url), Web::Click, "on: it loads when it is shown");
        // a file of the cache is used without a request
        std::fs::create_dir_all(&pictures).unwrap();
        let file = pictures.join(format!("{:016x}.png", crate::digest::fnv("https://example.invalid/d.png")));
        std::fs::write(&file, b"\x89PNG").unwrap();
        // the worker finds the file of the cache by its name; the window never waits for it
        let mut got = look(&ctx, "https://example.invalid/d.png");
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        while std::time::Instant::now() < end {
            if got == Web::Ready(file.clone()) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            got = look(&ctx, "https://example.invalid/d.png");
        }
        assert_eq!(got, Web::Ready(file));
        // no folder, no fetch
        let none = egui::Context::default();
        let state = shared(&none);
        state.lock().unwrap().enabled = true;
        assert!(matches!(look(&none, url), Web::Failed(_)));
    }
}
