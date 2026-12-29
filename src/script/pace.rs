//! Pacing for recordings a viewer can follow (DEV-140 to DEV-144): how fast the `--keys` script goes,
//! typing one character at a time, a caption in a strip below the picture, and a drawn pointer that glides to its
//! target. Everything counts frames of the app (never the wall clock), so a run is the same on a slow
//! and on a fast machine (DEV-130).
//!
//! | step | what it does |
//! |---|---|
//! | `pace:step=N` | frames between two steps (default 6) |
//! | `pace:type=N` | frames between two characters of a `type:` step (default 3) |
//! | `pace:glide=N` | frames a pointer takes to glide to its target while the pointer is on (default 8; 0: it jumps) |
//! | `type:text` | types the text one character at a time, as `Text` events |
//! | `say:caption` | shows the caption in the strip below the picture until the next `say:`; an empty one removes it |
//! | `pointer:on` `pointer:off` | draws a pointer at the scripted pointer position; while it is on a pointer step glides there first |

use super::{Step, Target};
use eframe::egui::{self, Color32, FontId, Pos2, Stroke};
use std::collections::VecDeque;

/// Frames between two steps when no `pace:step` says otherwise: the pace of all older scripts.
pub const DEFAULT_STEP: u32 = 6;
/// Frames between two typed characters.
pub const DEFAULT_TYPE: u32 = 3;
/// Frames of a gliding pointer.
pub const DEFAULT_GLIDE: u32 = 8;
/// The largest number of frames a pace step takes (20 seconds).
pub const MAX_PACE: u32 = 600;

/// What a `pace:` step sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pace {
    Step,
    Type,
    Glide,
}

/// The `pace:` step `pace:step=N`, `pace:type=N` or `pace:glide=N`.
pub fn parse_pace(raw: &str, arg: &str) -> Result<Step, String> {
    let (what, n) = arg.split_once('=').ok_or_else(|| format!("`{raw}`: pace needs step=N, type=N or glide=N"))?;
    let n: u32 = n.trim().parse().map_err(|_| format!("`{raw}`: `{n}` is not a number of frames"))?;
    let what = match what.trim() {
        "step" => Pace::Step,
        "type" => Pace::Type,
        "glide" => Pace::Glide,
        other => return Err(format!("`{raw}`: `{other}` is not a pace (step, type or glide)")),
    };
    if n > MAX_PACE || (n == 0 && what != Pace::Glide) {
        return Err(format!("`{raw}`: the number of frames is 1 to {MAX_PACE} (glide: 0 to {MAX_PACE})"));
    }
    Ok(Step::Pace(what, n))
}

/// The `pointer:on` and `pointer:off` steps.
pub fn parse_pointer(raw: &str, arg: &str) -> Result<Step, String> {
    match arg {
        "on" => Ok(Step::Pointer(true)),
        "off" => Ok(Step::Pointer(false)),
        _ => Err(format!("`{raw}`: pointer is on or off")),
    }
}

/// The target a pointer step moves the pointer to; the others (a drag is made of these) have none.
pub fn pointer_target(step: &Step) -> Option<&Target> {
    match step {
        Step::Move(t) | Step::Down(t) | Step::Up(t) | Step::Click(t, _) | Step::DoubleClick(t) => Some(t),
        _ => None,
    }
}

/// The pace of a script run and what it is busy with.
pub struct PaceState {
    pub step: u32,
    pub typing: u32,
    pub glide: u32,
    pub pointer: bool,
    pub caption: Option<String>,
    /// the script says something: a strip below the window holds the captions for the whole run (DEV-142)
    pub captions: bool,
    /// the strip of this frame, below the part of the window the program draws in
    pub strip: Option<egui::Rect>,
    /// the characters still to type, and the frame the next one is due
    chars: VecDeque<char>,
    next_char: u32,
    /// the places the pointer still passes on its way, one per frame
    path: VecDeque<Pos2>,
    /// where the scripted pointer is (while the pointer is on)
    at: Option<Pos2>,
    /// the glide to the target of the step at the front of the script is done: the step acts now
    glided: bool,
}

impl Default for PaceState {
    fn default() -> Self {
        Self { step: DEFAULT_STEP, typing: DEFAULT_TYPE, glide: DEFAULT_GLIDE, pointer: false, caption: None, captions: false, strip: None, chars: VecDeque::new(), next_char: 0, path: VecDeque::new(), at: None, glided: false }
    }
}

impl PaceState {
    /// Take the strip of the captions off the bottom of the window the program is given (`screen`), so a caption
    /// covers nothing and the picture keeps the size of the window.
    pub fn reserve_strip(&mut self, screen: &mut Option<egui::Rect>) {
        let Some(rect) = screen.as_mut().filter(|_| self.captions) else { return };
        let below = strip_height(rect.height());
        self.strip = Some(egui::Rect::from_min_max(egui::pos2(rect.min.x, rect.max.y - below), rect.max));
        rect.max.y -= below;
    }

    /// Whether a step of the script is due in this frame (frames are counted from the start of the run).
    pub fn due(&self, frame: u32) -> bool {
        frame.is_multiple_of(self.step)
    }

    /// Typing or gliding goes on: the script waits for it.
    pub fn busy(&self) -> bool {
        !self.chars.is_empty() || !self.path.is_empty()
    }

    /// Carry out a pace, caption or pointer step.
    pub fn apply(&mut self, step: &Step) {
        match step {
            Step::Pace(Pace::Step, n) => self.step = *n,
            Step::Pace(Pace::Type, n) => self.typing = *n,
            Step::Pace(Pace::Glide, n) => self.glide = *n,
            Step::Say(text) => self.caption = Some(text.clone()).filter(|t| !t.is_empty()),
            Step::Pointer(on) => {
                self.pointer = *on;
                self.at = None;
            }
            _ => {}
        }
    }

    /// Start typing `text`: its first character is due now.
    pub fn start_typing(&mut self, text: &str, frame: u32) {
        self.chars = text.chars().collect();
        self.next_char = frame;
    }

    /// The events of this frame for what the run is busy with: the next place of a gliding pointer, or the next
    /// typed character when it is due. Whether the run is busy.
    pub fn tick(&mut self, frame: u32, events: &mut Vec<egui::Event>) -> bool {
        if let Some(pos) = self.path.pop_front() {
            events.push(egui::Event::PointerMoved(pos));
        } else if self.chars.front().is_some() && frame >= self.next_char {
            let c = self.chars.pop_front().expect("a character is there");
            events.push(egui::Event::Text(c.to_string()));
            self.next_char = frame + self.typing;
        }
        self.busy()
    }

    /// A pointer step is about to act at `to`: with the pointer on, plan the glide there from where it was and say
    /// so (`true`: the step waits and comes again after the glide). The first place of the pointer is not glided to.
    pub fn glide_to(&mut self, to: Pos2) -> bool {
        if !self.pointer {
            return false;
        }
        if std::mem::take(&mut self.glided) {
            return false;
        }
        let from = self.at.replace(to);
        match from {
            Some(from) if from != to && self.glide > 0 => {
                let n = self.glide;
                self.path = (1..=n).map(|i| if i == n { to } else { from.lerp(to, smooth(i as f32 / n as f32)) }).collect();
                self.glided = true;
                true
            }
            _ => false,
        }
    }
}

/// The size of the caption text in a window this high: readable at 1080p (35 points).
fn caption_size(window: f32) -> f32 {
    (window * 0.032).max(20.0)
}

/// The height of the strip below the picture: two lines of caption text and room around them, an even number.
pub fn strip_height(window: f32) -> f32 {
    (caption_size(window) * 1.7).ceil() * 2.0
}

/// Slow start and stop: the pointer of a person does not move at one speed.
fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// Draw what a recording shows besides the window: the strip with the caption below it and the pointer, above everything.
pub fn paint(ctx: &egui::Context, pace: &PaceState) {
    let screen = ctx.content_rect();
    let mut painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Debug, egui::Id::unique("shale-recording")));
    if let Some(strip) = pace.strip {
        let window = painter.clip_rect();
        painter.set_clip_rect(strip);
        paint_strip(&painter, strip, screen.height() + strip.height(), pace.caption.as_deref());
        painter.set_clip_rect(window);
    }
    if pace.pointer {
        if let Some(tip) = ctx.input(|i| i.pointer.latest_pos()) {
            paint_arrow(&painter, tip, (screen.height() / 720.0).max(1.0));
        }
    }
}

/// The strip below the picture (black, the same in every theme) and the caption in the middle of it, made smaller
/// until a long one fits.
fn paint_strip(painter: &egui::Painter, strip: egui::Rect, window: f32, caption: Option<&str>) {
    painter.rect_filled(strip, 0.0, Color32::BLACK);
    let Some(caption) = caption else { return };
    let mut size = caption_size(window);
    let mut galley = painter.layout(caption.to_owned(), FontId::proportional(size), Color32::WHITE, strip.width() * 0.92);
    for _ in 0..10 {
        if galley.size().y <= strip.height() {
            break;
        }
        size *= 0.9;
        galley = painter.layout(caption.to_owned(), FontId::proportional(size), Color32::WHITE, strip.width() * 0.92);
    }
    painter.galley(strip.center() - galley.size() * 0.5, galley, Color32::WHITE);
}

/// An arrow with its tip at `tip`: two convex pieces, black behind white, so it shows on any background.
fn paint_arrow(painter: &egui::Painter, tip: Pos2, scale: f32) {
    let at = |x: f32, y: f32| tip + egui::vec2(x, y) * scale * 1.4;
    let head = vec![at(0.0, 0.0), at(0.0, 16.0), at(11.5, 11.5)];
    let tail = vec![at(4.5, 12.0), at(8.0, 19.5), at(11.0, 18.0), at(7.5, 10.5)];
    for piece in [&head, &tail] {
        painter.add(egui::Shape::convex_polygon(piece.clone(), Color32::BLACK, Stroke::new(3.0 * scale, Color32::BLACK)));
    }
    for piece in [head, tail] {
        painter.add(egui::Shape::convex_polygon(piece, Color32::WHITE, Stroke::NONE));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: DEV-140
    #[test]
    fn dev_140_the_pace_steps_parse_and_a_wrong_one_is_an_error() {
        assert_eq!(parse_pace("pace:step=15", "step=15"), Ok(Step::Pace(Pace::Step, 15)));
        assert_eq!(parse_pace("pace:type=2", "type=2"), Ok(Step::Pace(Pace::Type, 2)));
        assert_eq!(parse_pace("pace:glide=0", "glide=0"), Ok(Step::Pace(Pace::Glide, 0)));
        for bad in ["step", "step=x", "step=0", "type=0", "glide=601", "speed=3", "step=-1"] {
            assert!(parse_pace("pace", bad).is_err(), "{bad}");
        }
    }

    // spec: DEV-143
    #[test]
    fn dev_143_the_pointer_steps_are_on_and_off() {
        assert_eq!(parse_pointer("pointer:on", "on"), Ok(Step::Pointer(true)));
        assert_eq!(parse_pointer("pointer:off", "off"), Ok(Step::Pointer(false)));
        assert!(parse_pointer("pointer:up", "up").is_err());
    }

    fn events_of(pace: &mut PaceState, frames: std::ops::Range<u32>) -> Vec<(u32, egui::Event)> {
        let mut out = vec![];
        for f in frames {
            let mut ev = vec![];
            pace.tick(f, &mut ev);
            out.extend(ev.into_iter().map(|e| (f, e)));
        }
        out
    }

    // spec: DEV-141
    #[test]
    fn dev_141_typing_gives_one_text_event_per_character_and_pace_type_frames() {
        let mut pace = PaceState::default();
        pace.start_typing("héy", 60);
        assert!(pace.busy());
        let got = events_of(&mut pace, 60..80);
        let want: Vec<(u32, egui::Event)> = vec![(60, egui::Event::Text("h".into())), (63, egui::Event::Text("é".into())), (66, egui::Event::Text("y".into()))];
        assert_eq!(got, want);
        assert!(!pace.busy());
        pace.apply(&Step::Pace(Pace::Type, 5));
        pace.start_typing("ab", 100);
        let frames: Vec<u32> = events_of(&mut pace, 100..120).iter().map(|(f, _)| *f).collect();
        assert_eq!(frames, vec![100, 105]);
    }

    // spec: DEV-143
    #[test]
    fn dev_143_a_glide_has_one_pointer_event_per_frame_and_ends_on_the_target() {
        let mut pace = PaceState::default();
        assert!(!pace.glide_to(egui::pos2(10.0, 10.0)), "off: the pointer jumps");
        pace.apply(&Step::Pointer(true));
        assert!(!pace.glide_to(egui::pos2(10.0, 10.0)), "the first place is not glided to");
        assert!(pace.glide_to(egui::pos2(110.0, 10.0)));
        let got = events_of(&mut pace, 40..60);
        assert_eq!(got.len(), DEFAULT_GLIDE as usize, "one event per frame of the glide");
        assert_eq!(got.iter().map(|(f, _)| *f).collect::<Vec<_>>(), (40..40 + DEFAULT_GLIDE).collect::<Vec<_>>());
        let xs: Vec<f32> = got.iter().map(|(_, e)| if let egui::Event::PointerMoved(p) = e { p.x } else { panic!("{e:?}") }).collect();
        assert!(xs.windows(2).all(|w| w[0] < w[1]) && xs[0] > 10.0 && xs.last() == Some(&110.0), "{xs:?}");
        assert!(!pace.glide_to(egui::pos2(110.0, 10.0)), "after the glide the step acts");
        assert!(!pace.glide_to(egui::pos2(110.0, 10.0)), "and a pointer that is there does not move");
        pace.apply(&Step::Pace(Pace::Glide, 0));
        assert!(!pace.glide_to(egui::pos2(300.0, 10.0)), "glide=0: it jumps");
    }

    // spec: DEV-142
    #[test]
    fn dev_142_a_caption_stays_until_the_next_say_and_an_empty_one_removes_it() {
        let mut pace = PaceState::default();
        pace.apply(&Step::Say("First".into()));
        assert_eq!(pace.caption.as_deref(), Some("First"));
        pace.apply(&Step::Say("Second".into()));
        assert_eq!(pace.caption.as_deref(), Some("Second"));
        pace.apply(&Step::Say(String::new()));
        assert_eq!(pace.caption, None);
    }

    // spec: DEV-140
    #[test]
    fn dev_140_the_default_pace_is_that_of_the_older_scripts() {
        let pace = PaceState::default();
        assert!((0..60).filter(|f| pace.due(*f)).eq([0, 6, 12, 18, 24, 30, 36, 42, 48, 54]));
        assert!(!pace.busy());
    }

    // spec: DEV-142
    #[test]
    fn dev_142_the_caption_and_the_pointer_are_drawn_in_the_window() {
        let ctx = egui::Context::default();
        let strip = egui::Rect::from_min_max(egui::pos2(0.0, 962.0), egui::pos2(1920.0, 1080.0));
        let mut pace = PaceState { pointer: true, strip: Some(strip), caption: Some("Link completion".into()), ..Default::default() };
        let shapes = |pace: &PaceState| {
            let mut raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(1920.0, 1080.0))), ..Default::default() };
            raw.events.push(egui::Event::PointerMoved(egui::pos2(300.0, 300.0)));
            let mut out = ctx.run_ui(raw, |ui| paint(ui.ctx(), pace));
            // no renderer here: drop the font texture upload on purpose (debug builds assert)
            out.textures_delta.clear();
            out.shapes.len()
        };
        let both = shapes(&pace);
        pace.caption = None;
        let pointer_only = shapes(&pace);
        pace.pointer = false;
        let none = shapes(&pace);
        assert!(both > pointer_only && pointer_only > none, "{both} {pointer_only} {none}");
    }

    // spec: DEV-142
    #[test]
    fn dev_142_the_strip_is_taken_off_the_window_and_only_for_a_script_that_says_something() {
        let full = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(1920.0, 1080.0));
        let mut pace = PaceState::default();
        let mut screen = Some(full);
        pace.reserve_strip(&mut screen);
        assert_eq!((screen, pace.strip), (Some(full), None), "no `say:`, no strip");
        pace.captions = true;
        pace.reserve_strip(&mut screen);
        let (above, strip) = (screen.unwrap(), pace.strip.unwrap());
        assert_eq!(above.min, full.min, "what is drawn keeps its places");
        assert_eq!((above.max.y, strip.max), (strip.min.y, full.max), "the two parts make the window, nothing is covered");
        assert_eq!(strip.height(), strip_height(1080.0));
        assert!(strip.height() >= 2.0 * caption_size(1080.0) * 1.25 && strip.height() % 2.0 == 0.0, "two lines fit: {}", strip.height());
    }

    // spec: DEV-142
    #[test]
    fn dev_142_every_caption_is_drawn_inside_the_strip_also_a_very_long_one() {
        let ctx = egui::Context::default();
        let long = "a caption that goes on and on ".repeat(30);
        for text in ["Short", long.as_str()] {
            let mut pace = PaceState { captions: true, caption: Some(text.into()), ..Default::default() };
            let mut screen = Some(egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(1920.0, 1080.0)));
            pace.reserve_strip(&mut screen);
            let strip = pace.strip.unwrap();
            let raw = egui::RawInput { screen_rect: screen, ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| paint(ui.ctx(), &pace));
            out.textures_delta.clear();
            let drawn: Vec<egui::Rect> = out.shapes.iter().filter_map(|c| if let egui::Shape::Text(t) = &c.shape { Some(t.galley.rect.translate(t.pos.to_vec2())) } else { None }).collect();
            assert_eq!(drawn.len(), 1, "{text}");
            assert!(strip.expand(1.0).contains_rect(drawn[0]), "{:?} is not in {strip:?}", drawn[0]);
        }
    }
}
