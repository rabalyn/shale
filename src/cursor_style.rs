//! The text cursor of the note editor (EDIT-039…EDIT-041): its shape, the rectangle a shape
//! paints for the character at the cursor, and the blink phase.

use crate::theme;
use eframe::egui::{Context, Event, Id, Painter, Pos2, Rect, Vec2};
use serde::{Deserialize, Serialize};
use std::time::Instant;

/// How the cursor looks. Written in the settings file as `bar`, `bar_after`, `block`, `underline`.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum CursorShape {
    /// A thin bar at the left edge of the character at the cursor.
    #[default]
    Bar,
    /// A thin bar at the right edge of the character at the cursor.
    BarAfter,
    /// A translucent block over the character at the cursor.
    Block,
    /// A line under the character at the cursor.
    Underline,
}

/// The thickness of a bar or an underline in points.
const THICKNESS: f32 = 2.0;

impl CursorShape {
    pub const ALL: [CursorShape; 4] = [CursorShape::Bar, CursorShape::BarAfter, CursorShape::Block, CursorShape::Underline];

    pub fn label(self) -> &'static str {
        match self {
            CursorShape::Bar => "Bar before the character",
            CursorShape::BarAfter => "Bar after the character",
            CursorShape::Block => "Block",
            CursorShape::Underline => "Underline",
        }
    }

    /// The rectangle this shape paints for the character whose box is `ch`.
    pub fn rect(self, ch: Rect) -> Rect {
        match self {
            CursorShape::Bar => Rect::from_min_size(ch.min, Vec2::new(THICKNESS, ch.height())),
            CursorShape::BarAfter => Rect::from_min_size(Pos2::new(ch.max.x - THICKNESS, ch.min.y), Vec2::new(THICKNESS, ch.height())),
            CursorShape::Block => ch,
            CursorShape::Underline => Rect::from_min_size(Pos2::new(ch.min.x, ch.max.y - THICKNESS), Vec2::new(ch.width(), THICKNESS)),
        }
    }

    /// Paint the cursor over the character whose box is `ch`.
    pub fn paint(self, painter: &Painter, ch: Rect) {
        let colour = if self == CursorShape::Block { theme::palette().accent.gamma_multiply(0.45) } else { theme::palette().accent };
        painter.rect_filled(self.rect(ch), 1.0, colour);
    }
}

/// The cursor settings the editor draws with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorStyle {
    /// typing, vim insert and visual mode
    pub shape: CursorShape,
    /// vim normal mode
    pub normal_shape: CursorShape,
    pub blink: bool,
}

impl Default for CursorStyle {
    fn default() -> Self {
        CursorStyle { shape: CursorShape::Bar, normal_shape: CursorShape::Block, blink: true }
    }
}

/// Whether a blinking cursor is shown `since` seconds after it last moved (shown at once after
/// a move), and how many seconds until that changes. A steady cursor is always shown.
pub fn blink_phase(blink: bool, since: f64, on: f32, off: f32) -> (bool, Option<f64>) {
    let (on, off) = (f64::from(on), f64::from(off));
    if !blink || on <= 0.0 || off <= 0.0 {
        return (true, None);
    }
    let t = since.max(0.0) % (on + off);
    if t < on {
        (true, Some(on - t))
    } else {
        (false, Some(on + off - t))
    }
}

/// After this many seconds without input the text cursor stops blinking and stays shown (EDIT-041, PERF-020):
/// the blink is a frame twice a second, which is all a resting window with the cursor in a note still costs.
pub const REST_AFTER: f64 = 10.0;

/// Whether this event is input that makes a resting cursor blink again: a key, text, an IME event, a click, the wheel
/// and the window getting the focus. A bare pointer move is not.
pub fn is_input(e: &Event) -> bool {
    matches!(e, Event::Key { .. } | Event::Text(_) | Event::Ime(_) | Event::Paste(_) | Event::Copy | Event::Cut | Event::PointerButton { .. } | Event::MouseWheel { .. } | Event::WindowFocused(true))
}

/// Whether a text cursor blinks `since` seconds after the last input, with the setting (and no screenshot) saying `allowed`.
pub fn blinks(allowed: bool, since: f64) -> bool {
    allowed && since < REST_AFTER
}

/// Seconds until a blinking cursor rests, `since` seconds after the last input (none: it does not blink).
pub fn rests_in(allowed: bool, since: f64) -> Option<f64> {
    blinks(allowed, since).then(|| REST_AFTER - since.max(0.0))
}

/// The scheduler's time of the last input of the window, kept in the context so that the editor and the frame see the same.
fn last_input(ctx: &Context) -> Instant {
    ctx.data(|d| d.get_temp::<Instant>(Id::unique("shale-last-input"))).unwrap_or_else(crate::scheduler::now)
}

/// Seconds since the last input, without looking at this frame's events.
pub fn since_input(ctx: &Context) -> f64 {
    crate::scheduler::now().saturating_duration_since(last_input(ctx)).as_secs_f64()
}

/// Look at the input of the frame: input starts the time again. Returns the seconds since the last input.
pub fn note_input(ctx: &Context) -> f64 {
    let now = crate::scheduler::now();
    let last = if ctx.input(|i| i.events.iter().any(is_input)) { now } else { last_input(ctx) };
    ctx.data_mut(|d| d.insert_temp(Id::unique("shale-last-input"), last));
    now.saturating_duration_since(last).as_secs_f64()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch() -> Rect {
        Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(8.0, 16.0))
    }

    // spec: EDIT-039
    #[test]
    fn edit_039_each_shape_paints_its_part_of_the_character_box() {
        assert_eq!(CursorShape::Bar.rect(ch()), Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(2.0, 16.0)));
        assert_eq!(CursorShape::BarAfter.rect(ch()), Rect::from_min_size(Pos2::new(16.0, 20.0), Vec2::new(2.0, 16.0)));
        assert_eq!(CursorShape::Block.rect(ch()), ch());
        assert_eq!(CursorShape::Underline.rect(ch()), Rect::from_min_size(Pos2::new(10.0, 34.0), Vec2::new(8.0, 2.0)));
    }

    // spec: EDIT-039
    #[test]
    fn edit_039_the_shapes_are_written_as_lowercase_words_and_default_to_bar_and_block() {
        let words: Vec<String> = CursorShape::ALL.iter().map(|s| serde_json::to_string(s).unwrap()).collect();
        assert_eq!(words, ["\"bar\"", "\"bar_after\"", "\"block\"", "\"underline\""]);
        let d = CursorStyle::default();
        assert_eq!((d.shape, d.normal_shape, d.blink), (CursorShape::Bar, CursorShape::Block, true));
    }

    // spec: EDIT-041
    #[test]
    fn edit_041_a_blinking_cursor_is_on_after_a_move_then_off_then_on() {
        assert_eq!(blink_phase(true, 0.0, 0.5, 0.5), (true, Some(0.5)));
        assert_eq!(blink_phase(true, 0.25, 0.5, 0.5), (true, Some(0.25)));
        assert_eq!(blink_phase(true, 0.75, 0.5, 0.5), (false, Some(0.25)));
        assert_eq!(blink_phase(true, 1.25, 0.5, 0.5), (true, Some(0.25)));
    }

    // spec: EDIT-041
    #[test]
    fn edit_041_the_cursor_rests_after_ten_seconds_without_input_and_input_is_key_text_click_wheel_or_focus() {
        assert!(blinks(true, 0.0) && blinks(true, 9.9) && !blinks(true, 10.0) && !blinks(true, 600.0));
        assert!(!blinks(false, 0.0), "a steady cursor never blinks");
        assert_eq!(rests_in(true, 4.0), Some(6.0));
        assert_eq!((rests_in(true, 10.0), rests_in(false, 1.0)), (None, None));
        let key = Event::Key { key: eframe::egui::Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
        let click = Event::PointerButton { pos: Pos2::ZERO, button: eframe::egui::PointerButton::Primary, pressed: true, modifiers: Default::default() };
        let wheel = Event::MouseWheel { unit: eframe::egui::MouseWheelUnit::Line, delta: Vec2::Y, phase: eframe::egui::TouchPhase::Move, modifiers: Default::default(), source: eframe::egui::MouseWheelSource::Wheel };
        for e in [key, Event::Text("a".into()), click, Event::WindowFocused(true), wheel] {
            assert!(is_input(&e), "{e:?}");
        }
        for e in [Event::PointerMoved(Pos2::ZERO), Event::PointerGone, Event::WindowFocused(false)] {
            assert!(!is_input(&e), "{e:?}");
        }
    }

    // spec: EDIT-041
    #[test]
    fn edit_041_a_steady_cursor_is_always_shown() {
        assert_eq!(blink_phase(false, 0.75, 0.5, 0.5), (true, None));
    }
}
