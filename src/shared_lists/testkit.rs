//! Draws the view without a window and presses keys.

use super::act::Ask;
use super::fake::Fake;
use super::keys::ListKeys;
use super::state::{Form, ListsState};
use super::view;
use eframe::egui::{self, vec2, Event, Key, Modifiers, Pos2, Rect};

/// What a keyboard sends for `text` when all of it arrives in one frame: each key with its character.
pub fn typing(text: &str) -> Vec<Event> {
    let key = |c: char| Key::from_name(&c.to_ascii_uppercase().to_string()).expect("a key for each character of a test");
    text.chars().flat_map(|c| [Event::Key { key: key(c), physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }, Event::Text(c.to_string())]).collect()
}

pub struct Harness {
    ctx: egui::Context,
    pub st: ListsState,
    pub fake: Fake,
    pub keys: ListKeys,
    pub form: Form,
    pub minimised: bool,
    time: f64,
    /// the width of the window
    pub width: f32,
    /// what the last frame drew
    pub text: String,
    pub outlines: usize,
}

impl Harness {
    pub fn new(fake: Fake, form: Form) -> Harness {
        crate::i18n::select("en");
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut h = Harness { ctx, st: ListsState::new("lists"), fake, keys: ListKeys::defaults(true), form, minimised: false, time: 0.0, width: 1200.0, text: String::new(), outlines: 0 };
        h.frame(Vec::new());
        h.frame(Vec::new());
        h
    }

    fn run(&mut self, events: Vec<Event>, show: bool) -> Vec<Ask> {
        self.time += 0.1;
        self.fake.seen.clear();
        let mut raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(self.width, 800.0))), time: Some(self.time), events, ..Default::default() };
        raw.viewports.entry(egui::ViewportId::ROOT).or_default().minimized = Some(self.minimised);
        let (st, fake, keys, form) = (&mut self.st, &mut self.fake, &self.keys, self.form);
        let mut asks = Vec::new();
        let mut out = self.ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                if show {
                    asks.extend(view::show(ui, st, fake, keys, form, true));
                }
            });
        });
        out.textures_delta.clear();
        self.st.end_frame(&self.ctx, &mut self.fake);
        let words: Vec<String> = crate::reader::tests::shapes_text(&out.shapes).into_iter().map(|(t, _)| t).collect();
        self.text = words.join("\n");
        self.outlines = out.shapes.iter().filter(|s| matches!(&s.shape, egui::Shape::Rect(r) if r.stroke.width == 2.0)).count();
        asks
    }

    pub fn frame(&mut self, events: Vec<Event>) -> Vec<Ask> {
        self.run(events, true)
    }

    /// A frame in which the view is not shown.
    pub fn hidden(&mut self) {
        self.run(Vec::new(), false);
    }

    pub fn press_with(&mut self, modifiers: Modifiers, key: Key) -> Vec<Ask> {
        let mut asks = self.frame(vec![Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers }]);
        // the next frame shows what the press changed
        asks.extend(self.frame(Vec::new()));
        asks
    }

    pub fn press(&mut self, key: Key) -> Vec<Ask> {
        self.press_with(Modifiers::NONE, key)
    }

    pub fn type_text(&mut self, text: &str) {
        self.frame(vec![Event::Text(text.to_string())]);
        self.frame(Vec::new());
    }

    /// How many controls with this beginning of their name were drawn.
    pub fn drawn(&self, prefix: &str) -> usize {
        self.st.rects.iter().filter(|(n, _)| n.starts_with(prefix)).count()
    }

    pub fn has(&self, words: &str) -> bool {
        self.text.contains(words)
    }
}
