//! Chips for the web addresses of notes that an add-on knows (FRG-206, FRG-207, #1336): the reading view draws such an address as a chip with the state of the thing it names,
//! and the editor's hover card tells what it is. A [`Decorator`] is registered by an add-on that is on; it answers from what the host holds (an index kept in memory), never from the
//! network and never by waiting.
//!
//! * **Only the looks.** The text of the note never changes: a chip is drawn in place of the address (or with the state in front of the words of a link the person wrote), and
//!   copying, searching and exporting still give the address. Nothing here writes a note.
//! * **Only the window.** A chip is for the window the person looks at: [`this_is_the_window`] marks the thread that draws it, and any other thread (the export to PDF or
//!   TeX, which runs on a job of its own, and with it printing and publishing) gets none, so what leaves the app is the same with and without the add-on.
//! * **No add-on, no chip.** With no decorator registered [`chip`] and [`card`] answer at once with none, so the links of a person who does not use such an
//!   add-on look and behave exactly as before.
//! * **Looked up when the line is laid out**, not in a frame of its own: the reading view asks once per link it lays out (the answer is kept by the decorator for as long as its
//!   data is the same), the editor only on the hover and the click. A changed index changes what is asked about, and so the jobs of the texts that name something it knows and
//!   no others.

use crate::theme;
use eframe::egui::{RichText, Ui};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

/// The colour family of a chip: what the state of the thing is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// open, passing
    Good,
    /// merged
    Done,
    /// closed, draft, unknown
    Muted,
    /// pending, running
    Warn,
    /// failing
    Bad,
}

/// What a chip is made of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    /// the glyph of the state, which comes before the words (the state is also in the words, never a colour alone)
    pub icon: &'static str,
    /// the words of a bare address: `shale#1062 Add-on search, open`
    pub bare: String,
    pub tone: Tone,
}

/// What an add-on says about the addresses it knows.
pub trait Decorator: Send + Sync {
    /// The chip of the address `url` (any form of it: it is compared normalised); none when the add-on does not know it.
    fn chip(&self, url: &str) -> Option<Chip>;

    /// The lines of the hover card of the address: the title, the state, the labels, the last change, CI. Empty when it is not known.
    fn card(&self, url: &str) -> Vec<String>;
}

type Decorators = Vec<(String, Arc<dyn Decorator>)>;

fn registry() -> MutexGuard<'static, Decorators> {
    static REGISTRY: OnceLock<Mutex<Decorators>> = OnceLock::new();
    REGISTRY.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether anything is registered: read without the lock by every link of every layout.
static ANY: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// This thread draws the window.
    static WINDOW: Cell<bool> = const { Cell::new(false) };
}

/// The calling thread draws the window: it gets chips and cards. The window says so in every frame; it costs a flag.
pub fn this_is_the_window() {
    WINDOW.with(|w| w.set(true));
}

/// Whether the calling thread is to be given chips: something is registered and it draws the window.
fn wanted() -> bool {
    ANY.load(Ordering::Acquire) && WINDOW.with(Cell::get)
}

/// Registers the decorator of add-on `owner`; one that is registered again takes the place of the old one.
pub fn register(owner: &str, decorator: Arc<dyn Decorator>) {
    let mut reg = registry();
    match reg.iter_mut().find(|(o, _)| o == owner) {
        Some(entry) => entry.1 = decorator,
        None => reg.push((owner.to_string(), decorator)),
    }
    ANY.store(true, Ordering::Release);
}

/// Takes the decorator of `owner` back (the add-on is switched off or removed).
pub fn unregister(owner: &str) {
    let mut reg = registry();
    reg.retain(|(o, _)| o != owner);
    ANY.store(!reg.is_empty(), Ordering::Release);
}

/// The chip of a web address, or none (the plain link of today).
pub fn chip(url: &str) -> Option<Chip> {
    if !wanted() {
        return None;
    }
    let decorators: Vec<Arc<dyn Decorator>> = registry().iter().map(|(_, d)| Arc::clone(d)).collect();
    decorators.iter().find_map(|d| d.chip(url))
}

/// The lines of the hover card of a web address; empty when no add-on knows it.
pub fn card(url: &str) -> Vec<String> {
    if !wanted() {
        return Vec::new();
    }
    let decorators: Vec<Arc<dyn Decorator>> = registry().iter().map(|(_, d)| Arc::clone(d)).collect();
    decorators.iter().map(|d| d.card(url)).find(|c| !c.is_empty()).unwrap_or_default()
}

/// Draws the lines of a hover card (the first of them strong, the others muted) and then the address in the colour of links. Only text is drawn: what a forge said never renders as markup.
pub fn card_ui(ui: &mut Ui, card: &[String], url: &str) {
    for (i, line) in card.iter().enumerate() {
        let text = RichText::new(line);
        ui.label(if i == 0 { text.strong() } else { text.color(theme::palette().muted) });
    }
    ui.label(RichText::new(url).color(theme::palette().link));
}

/// What is `Tone` coloured as: the colour of a chip's state in the reading view.
pub fn colour_of(tone: Tone) -> eframe::egui::Color32 {
    let pal = theme::palette();
    match tone {
        Tone::Good => pal.good,
        Tone::Done => pal.accent,
        Tone::Muted => pal.muted,
        Tone::Warn => pal.warn,
        Tone::Bad => pal.link_missing,
    }
}
