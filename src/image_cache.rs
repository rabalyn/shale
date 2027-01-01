//! Pictures of the feed, of the chat and of web notes (avatars, previews): downloaded by a few worker threads into a cache
//! folder, then shown from the file (`media::texture`). The window never waits for the network.
//!
//! Each address is asked for once (`get` queues it); a file already in the cache folder is used
//! without a download. An absolute file path instead of an address is used only when it lies in the
//! cache folder or in the demo pictures' folder; any other path (a server may send one, and on
//! Windows it may name another computer) is refused (SEC-036). Core service, EXT-040: the social feeds,
//! the chat and the editor's web pictures share it.

use crate::digest::fnv;
use eframe::egui;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};

const WORKERS: usize = 4;
const EXTS: [&str; 5] = ["png", "jpg", "webp", "bmp", "gif"];
/// The file types a clip is kept as (`video::sniff` names the type from the first bytes); the cache
/// folder holds them too (SOC-076).
pub const VIDEO_EXTS: [&str; 4] = ["mp4", "mov", "webm", "mpeg"];

/// The folder of the demo pictures: the only place outside the cache folder a picture of the feed may be a local file (SEC-036).
pub(crate) fn demo_picture_dir() -> PathBuf {
    crate::userdirs::temp_dir().join("shale-social-demo")
}

#[derive(Clone, Debug, PartialEq)]
enum Slot {
    Pending,
    Ready(PathBuf),
    Failed,
}

type Slots = Arc<Mutex<HashMap<String, Slot>>>;

pub struct ImageCache {
    dir: PathBuf,
    slots: Slots,
    queue: Sender<String>,
}

/// The picture type by its first bytes (the file name extension decides how it is opened).
pub(crate) fn sniff(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"\x89PNG") {
        Some("png")
    } else if data.starts_with(&[0xFF, 0xD8]) {
        Some("jpg")
    } else if data.len() > 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        Some("webp")
    } else if data.starts_with(b"GIF8") {
        Some("gif")
    } else if data.starts_with(b"BM") {
        Some("bmp")
    } else {
        None
    }
}

fn cached(dir: &Path, url: &str) -> Option<PathBuf> {
    let stem = format!("{:016x}", fnv(url));
    EXTS.iter().map(|e| dir.join(format!("{stem}.{e}"))).find(|p| p.is_file())
}

/// Whether `path` is a file of one of the folders `roots`, by its name alone (no `..`, no network or
/// device form): the picture loader never opens a path a server named (SEC-036).
fn own_file(path: &Path, roots: &[&Path]) -> bool {
    crate::media::outside::network_host(path).is_none() && !path.components().any(|c| matches!(c, std::path::Component::ParentDir)) && roots.iter().any(|r| path.starts_with(r))
}

/// Fetch one address into the cache folder (blocking).
pub(crate) fn fetch(dir: &Path, url: &str) -> Result<PathBuf, String> {
    if let Some(p) = cached(dir, url) {
        return Ok(p);
    }
    let (data, _) = crate::media_download::download(url)?;
    let ext = sniff(&data).ok_or("not a picture")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{:016x}.{ext}", fnv(url)));
    crate::fsutil::write_atomic_follow(&path, &data).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Whether a file name is one of the cache's own (`<16 hex digits>.<picture or video type>`).
fn is_cache_file(name: &str) -> bool {
    name.split_once('.').is_some_and(|(stem, ext)| stem.len() == 16 && stem.bytes().all(|b| b.is_ascii_hexdigit()) && (EXTS.contains(&ext) || VIDEO_EXTS.contains(&ext)))
}

/// The picture files in the cache folder, oldest fetch first (USE-010).
pub fn cache_files(dir: &Path) -> Vec<crate::data_usage::files::FileEntry> {
    crate::data_usage::files::entries(dir, is_cache_file)
}

impl ImageCache {
    /// `ctx` is asked to repaint whenever a picture arrives.
    pub fn new(ctx: &egui::Context, dir: PathBuf) -> ImageCache {
        let own_dir = dir.clone();
        let slots: Slots = Arc::default();
        let (tx, rx) = channel::<String>();
        let rx = Arc::new(Mutex::new(rx));
        for _ in 0..WORKERS {
            let (rx, slots, ctx, dir) = (rx.clone(), slots.clone(), ctx.clone(), dir.clone());
            crate::jobs::run(
                move || loop {
                    // one worker waits for the next address; the lock is let go before the download
                    let next = rx.lock().unwrap_or_else(|e| e.into_inner()).recv();
                    let Ok(url) = next else { return };
                    let r = crate::jobs::catch(|| fetch(&dir, &url)).and_then(|r| r);
                    slots.lock().unwrap_or_else(|e| e.into_inner()).insert(url, r.map(Slot::Ready).unwrap_or(Slot::Failed));
                    ctx.request_repaint();
                },
                |_| {},
            );
        }
        ImageCache { dir: own_dir, slots, queue: tx }
    }

    /// The file of this picture, once it is here. The first call for an address starts the download.
    pub fn get(&self, url: &str) -> Option<PathBuf> {
        if url.is_empty() {
            return None;
        }
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        if url.starts_with(['/', '\\']) || Path::new(url).is_absolute() {
            let path = PathBuf::from(url);
            if own_file(&path, &[&self.dir, &demo_picture_dir()]) {
                return Some(path);
            }
            slots.insert(url.to_string(), Slot::Failed);
            return None;
        }
        match slots.get(url) {
            Some(Slot::Ready(p)) => Some(p.clone()),
            Some(_) => None,
            None => {
                slots.insert(url.to_string(), Slot::Pending);
                let _ = self.queue.send(url.to_string());
                None
            }
        }
    }

    /// Tests: an address that is on its way and never arrives (the loading state).
    #[cfg(test)]
    pub fn hold(&self, url: &str) {
        self.slots.lock().unwrap_or_else(|e| e.into_inner()).insert(url.to_string(), Slot::Pending);
    }

    /// Whether this address could not be fetched (show a placeholder instead of waiting).
    pub fn failed(&self, url: &str) -> bool {
        self.slots.lock().unwrap_or_else(|e| e.into_inner()).get(url) == Some(&Slot::Failed)
    }

    /// Forget the pictures found so far (after the files were cleared or pruned): each one is
    /// fetched again when it is shown next (USE-010).
    pub fn forget_all(&self) {
        self.slots.lock().unwrap_or_else(|e| e.into_inner()).retain(|_, s| *s == Slot::Pending);
    }

    /// How many pictures are still on their way.
    pub fn pending(&self) -> usize {
        self.slots.lock().unwrap_or_else(|e| e.into_inner()).values().filter(|s| **s == Slot::Pending).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: SOC-015
    // spec: SOC-013
    #[test]
    fn names_are_stable_and_an_address_that_is_not_allowed_fails_once() {
        let ctx = egui::Context::default();
        let dir = test_dir::TestDir::new("img");
        let c = ImageCache::new(&ctx, dir.to_path_buf());
        assert_eq!(c.get(""), None);
        assert_eq!(sniff(b"\x89PNG\r\n"), Some("png"));
        assert_eq!(sniff(b"<html>"), None);
        // an address that is not allowed fails by itself (no network needed) and is asked only once
        assert_eq!(c.get("http://example.invalid/x.png"), None);
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        while std::time::Instant::now() < end {
            if c.failed("http://example.invalid/x.png") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(c.failed("http://example.invalid/x.png"));
        assert_eq!(c.pending(), 0);
    }

    // spec: SEC-036
    #[test]
    fn a_path_a_server_names_is_refused_and_only_files_of_the_cache_and_the_demo_folder_are_used() {
        let ctx = egui::Context::default();
        let dir = test_dir::TestDir::new("img-paths");
        let c = ImageCache::new(&ctx, dir.to_path_buf());
        let own = dir.join("0123456789abcdef.png");
        assert_eq!(c.get(&own.to_string_lossy()), Some(own.clone()), "a file of the cache folder");
        let demo = demo_picture_dir().join("demo-a.png");
        assert_eq!(c.get(&demo.to_string_lossy()), Some(demo));
        let outside = std::env::temp_dir().join("other-folder").join("x.png");
        for bad in [outside.to_string_lossy().into_owned(), format!("{}/../x.png", dir.display()), r"\\nas\share\x.png".to_string(), "/net/nas/x.png".to_string(), r"\\?\C:\x.png".to_string(), "/etc/passwd".to_string()] {
            assert_eq!(c.get(&bad), None, "{bad}");
            assert!(c.failed(&bad), "{bad}: a placeholder, not a wait");
        }
        assert_eq!(c.pending(), 0, "nothing is fetched for a path");
    }

    // spec: SOC-013
    #[test]
    fn a_picture_is_fetched_once_without_a_login_into_a_file_named_by_its_address_and_the_second_ask_is_free() {
        if !crate::test_net::curl_usable() {
            return;
        }
        let (base, handle) = crate::http_curl::tests::mock_http(1, |_, _, headers, _| {
            assert!(!headers.to_ascii_lowercase().contains("authorization"), "no login: {headers}");
            (200, "GIF89a-pretend-picture".into())
        });
        let dir = test_dir::TestDir::new("img-fetch");
        let c = ImageCache::new(&egui::Context::default(), dir.to_path_buf());
        let url = format!("{base}/a.gif");
        assert_eq!(c.get(&url), None, "the window never waits: the first ask only queues it");
        assert_eq!(c.get(&url), None);
        let mut got = None;
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        while std::time::Instant::now() < end {
            got = c.get(&url);
            if got.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(got, Some(dir.join(format!("{:016x}.gif", fnv(&url)))));
        assert_eq!(std::fs::read(got.unwrap()).unwrap(), b"GIF89a-pretend-picture");
        assert_eq!(handle.join().unwrap().len(), 1, "one request for any number of asks");
    }

    // spec: USE-010
    #[test]
    fn only_picture_files_of_the_cache_are_its_own_and_forgetting_fetches_again() {
        assert!(is_cache_file("0123456789abcdef.png"));
        assert!(is_cache_file("0123456789abcdef.mp4") && is_cache_file("0123456789abcdef.webm"), "videos of posts are in the cache too (SOC-076)");
        assert!(!is_cache_file("0123456789abcdef.txt"));
        assert!(!is_cache_file("short.png"));
        assert!(!is_cache_file("notes.md"));
        let d = test_dir::TestDir::new("img-forget");
        std::fs::write(d.join("0123456789abcdef.png"), b"\x89PNG").unwrap();
        std::fs::write(d.join("other.txt"), b"x").unwrap();
        assert_eq!(cache_files(&d).len(), 1);
        let ctx = egui::Context::default();
        let c = ImageCache::new(&ctx, d.to_path_buf());
        c.slots.lock().unwrap().insert("https://a.test/x.png".into(), Slot::Ready(d.join("0123456789abcdef.png")));
        c.slots.lock().unwrap().insert("https://a.test/y.png".into(), Slot::Failed);
        c.forget_all();
        assert!(c.slots.lock().unwrap().is_empty(), "known and failed pictures are asked for again");
    }
}
