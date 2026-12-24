//! A made-up [`PageSource`] for the tests of the embeds and the exports: files that end in `.fake` or `.x.svg` are claimed, a page has as many items as the file has bytes, and what it was asked is counted.
#![cfg(test)]

use super::source::{Ask, Claim, Fetched, PageSel, PageSource, Usable};
use shale_source_protocol::{DisplayItem, DisplayLayer, DisplayPage, ItemKind, Picture, PictureMedia};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// What the source says about a `.fake` file.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Usable,
    /// The add-on is switched off.
    Off,
    /// An add-on claims nothing.
    Absent,
    /// Every fetch fails.
    Broken,
}

pub struct FakeSource {
    pub mode: Mutex<Mode>,
    pub version: Mutex<String>,
    pub fetches: AtomicUsize,
    pub claims: AtomicUsize,
    /// A fetch waits while this is set (and ends when it is cancelled).
    pub hold: AtomicBool,
    pub saw_cancel: AtomicUsize,
    /// A file that grows by a byte at every fetch: one that is written while it is read.
    pub grows: Mutex<Option<std::path::PathBuf>>,
    /// The pictures every page names: (file, media, bytes).
    pub pictures: Mutex<Vec<(String, PictureMedia, Vec<u8>)>>,
}

impl FakeSource {
    pub fn new() -> Arc<FakeSource> {
        Arc::new(FakeSource {
            mode: Mutex::new(Mode::Usable),
            version: Mutex::new("1.0.0".to_string()),
            fetches: AtomicUsize::new(0),
            claims: AtomicUsize::new(0),
            hold: AtomicBool::new(false),
            saw_cancel: AtomicUsize::new(0),
            grows: Mutex::new(None),
            pictures: Mutex::new(Vec::new()),
        })
    }

    pub fn set(&self, mode: Mode) {
        *self.mode.lock().unwrap() = mode;
    }

    pub fn fetched(&self) -> usize {
        self.fetches.load(Ordering::SeqCst)
    }
}

/// A page of `n` boxes.
pub fn page_of(id: &str, name: &str, n: usize) -> DisplayPage {
    DisplayPage {
        version: 1,
        id: id.to_string(),
        name: name.to_string(),
        size: [100.0, 50.0],
        background: None,
        layers: vec![DisplayLayer::new("l1", "Layer")],
        items: (0..n).map(|i| DisplayItem::new(&format!("i{i}"), "l1", ItemKind::Placeholder, [0.0, 0.0, 10.0, 10.0])).collect(),
    }
}

impl PageSource for FakeSource {
    fn claim(&self, rel: &Path) -> Claim {
        self.claims.fetch_add(1, Ordering::SeqCst);
        let name = rel.to_string_lossy().to_ascii_lowercase();
        if !(name.ends_with(".fake") || name.ends_with(".x.svg")) {
            return Claim::Unclaimed;
        }
        match *self.mode.lock().unwrap() {
            Mode::Usable | Mode::Broken => Claim::Usable(Usable { addon: "fake".into(), version: self.version.lock().unwrap().clone(), max_bytes: 1 << 20 }),
            Mode::Off => Claim::Unavailable("The add-on Fake is switched off.".into()),
            Mode::Absent => Claim::Unclaimed,
        }
    }

    fn fetch(&self, ask: &Ask, cancelled: &dyn Fn() -> bool) -> Result<Fetched, String> {
        self.fetches.fetch_add(1, Ordering::SeqCst);
        while self.hold.load(Ordering::SeqCst) {
            if cancelled() {
                self.saw_cancel.fetch_add(1, Ordering::SeqCst);
                return Err("cancelled".into());
            }
            std::thread::yield_now();
        }
        if let Some(file) = self.grows.lock().unwrap().as_ref() {
            let mut bytes = std::fs::read(file).unwrap_or_default();
            bytes.push(b'.');
            std::fs::write(file, bytes).unwrap();
        }
        if *self.mode.lock().unwrap() == Mode::Broken {
            return Err("The file is damaged.".into());
        }
        let n = ask.bytes.len();
        let mut page = match &ask.page {
            PageSel::First => page_of("p1", "First", n),
            PageSel::Named(name) if name == "Second" => page_of("p2", "Second", n + 1),
            PageSel::Named(name) => return Err(format!("There is no page named {name}.")),
        };
        let pictures = self.pictures.lock().unwrap().clone();
        // (a page that has pictures shows the first one, stretched over the whole page)
        if let Some((file, media, data)) = pictures.first() {
            let mut item = DisplayItem::new("pic", "l1", ItemKind::Picture, [0.0, 0.0, 100.0, 50.0]);
            item.picture = Some(Picture { file: file.clone(), bytes: data.len() as u64, media: media.clone(), rect: None });
            page.items.push(item);
        }
        Ok(Fetched { page, pictures })
    }
}
