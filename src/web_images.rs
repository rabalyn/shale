//! Images from the web, `![alt](https://…)` alone on a line (#741, EDIT-176, CFG-089).
//!
//! The editor preview and the reading view show such an image from a cache file: the picture is
//! fetched by the loader of the feed (`social::images::ImageCache`: the system `curl` through the
//! same checked download, no login, a size limit, on worker threads, the window never waits) into
//! the folder of its own cache (USE-027). With the setting off (the default) nothing is
//! fetched: a box says where the image would come from, and a click loads that one image. With
//! the setting on every such image loads when it is shown. The exports keep the link.

use crate::lists::find_web_links;
use crate::social::images::ImageCache;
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
    find_web_links(text).into_iter().filter(|w| text.as_bytes()[w.range.start] == b'!' && is_http(&w.url)).map(|w| Found { alt: if w.label == w.url { String::new() } else { w.label.clone() }, url: w.url, range: w.range }).collect()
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

/// Tell the loader the setting and the cache folder (every frame; cheap).
pub fn configure(ctx: &egui::Context, enabled: bool, dir: PathBuf) {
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

#[cfg(test)]
mod tests {
    use super::*;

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
        for _ in 0..500 {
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
        let file = pictures.join(format!("{:016x}.png", crate::social::images::fnv("https://example.invalid/d.png")));
        std::fs::write(&file, b"\x89PNG").unwrap();
        // the worker finds the file of the cache by its name; the window never waits for it
        let mut got = look(&ctx, "https://example.invalid/d.png");
        for _ in 0..500 {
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
