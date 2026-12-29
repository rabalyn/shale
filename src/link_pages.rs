//! A list of hits that a server gives page by page (#1614, EXT-460 to EXT-463): where one search goes on ([`Feed`]), what the last line of the list says
//! ([`Rest`]), and the drawn part of a long list, which asks for more only when the person moved near its end ([`Scroll`]). Nothing here asks anyone and
//! nothing knows an add-on, so that every list of a server's search can use it.

use crate::i18n::tr;
use eframe::egui;
use std::ops::Range;

/// The next page is asked for when the person is this many rows from the last one that is here.
pub const NEAR: usize = 4;

/// Movements of the wheel, the finger or the scroll bar that are no further apart than this (seconds of egui's clock) are one gesture: a wheel that
/// glides on and a flick move the list over many frames.
const GESTURE_GAP: f64 = 0.3;

/// The movements of the person towards the end, so that one gesture does not ask again and again while nothing comes of it (EXT-461).
#[derive(Default)]
pub struct Gesture {
    moved: Option<f64>,
    /// how many rows there were when this gesture asked
    asked: Option<usize>,
}

impl Gesture {
    /// The person moved at `now` over a list of `rows` rows; `wanted`: near the end, and there is something to ask for. Whether to ask: once in a
    /// gesture, and again in it only when more rows have come since. A page with nothing new, and one that failed, wait for the next gesture.
    pub fn ask(&mut self, now: f64, rows: usize, wanted: bool) -> bool {
        if self.moved.replace(now).is_none_or(|moved| now - moved > GESTURE_GAP) {
            self.asked = None;
        }
        if !wanted || self.asked == Some(rows) {
            return false;
        }
        self.asked = Some(rows);
        true
    }
}

/// Whether row `at` of `rows` is near the last one.
pub fn near_end(at: usize, rows: usize) -> bool {
    at + NEAR >= rows
}

/// What there is after the rows of a list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rest {
    /// The source gives one page: nothing is said, and the list is as it was before (EXT-431).
    #[default]
    Unknown,
    /// Pages are given, but there is nothing to say now (the first one is not all here).
    Waiting,
    More,
    Loading,
    All,
    /// The server has more and does not give it.
    Capped,
    /// There is more, and the list holds no more rows than it has (#1616).
    Full,
    Failed,
}

impl Rest {
    /// Whether moving near the end asks for something.
    pub fn can_ask(self) -> bool {
        matches!(self, Rest::More | Rest::Failed)
    }

    /// Draws the muted last line; one that can be asked for is a button. True when it was pressed.
    pub fn show(self, ui: &mut egui::Ui) -> bool {
        let Some(line) = self.line() else { return false };
        let words = egui::RichText::new(line).small().color(crate::theme::palette().muted);
        if !self.can_ask() {
            ui.label(words);
            return false;
        }
        ui.add(egui::Button::new(words).frame(false)).clicked()
    }

    /// The muted last line of the list.
    pub fn line(self) -> Option<String> {
        match self {
            Rest::Unknown | Rest::Waiting => None,
            Rest::More => Some(tr("link-pages-more")),
            Rest::Loading => Some(tr("link-pages-loading")),
            Rest::All => Some(tr("link-pages-all")),
            Rest::Capped => Some(tr("link-pages-capped")),
            Rest::Full => Some(tr("link-pages-full")),
            Rest::Failed => Some(tr("link-pages-failed")),
        }
    }
}

/// Where one search goes on. The cursor is the source's own: it is handed back and never read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Feed {
    next: Option<String>,
    capped: bool,
    failed: bool,
}

impl Feed {
    /// After the first page.
    pub fn first(next: Option<String>, capped: bool) -> Feed {
        Feed { next, capped, failed: false }
    }

    /// The cursor of the next page; none when there is none.
    pub fn next(&self) -> Option<&str> {
        self.next.as_deref()
    }

    /// The page asked for with `sent` came, with `new` rows that were not listed yet. A page without a new row that leaves the cursor where it was ends the
    /// search: asking again would bring the same.
    pub fn answered(&mut self, sent: &str, next: Option<String>, capped: bool, new: usize) {
        let stuck = new == 0 && next.as_deref() == Some(sent);
        self.next = next.filter(|_| !stuck);
        self.capped |= capped || stuck;
        self.failed = false;
    }

    /// The page did not come; it is asked for again when the person moves to the end again.
    pub fn fail(&mut self) {
        self.failed = true;
    }

    pub fn retry(&mut self) {
        self.failed = false;
    }

    /// What there is after the rows of all of `feeds`.
    pub fn rest<'a>(feeds: impl Iterator<Item = &'a Feed> + Clone) -> Rest {
        if feeds.clone().any(|f| f.failed) {
            Rest::Failed
        } else if feeds.clone().any(|f| f.next.is_some()) {
            Rest::More
        } else if feeds.clone().any(|f| f.capped) {
            Rest::Capped
        } else {
            Rest::All
        }
    }
}

/// Whether the person turned the wheel towards the end over `rect` in this frame.
fn wheeled_down(ctx: &egui::Context, rect: egui::Rect) -> bool {
    ctx.input(|i| {
        let over = i.pointer.hover_pos().is_some_and(|p| rect.contains(p));
        over && i.raw.events.iter().any(|e| matches!(e, egui::Event::MouseWheel { delta, .. } if delta.y < 0.0))
    })
}

/// The line after the rows of a list that is drawn as a whole (not by [`Scroll`]): what there is after them. Returns where it was drawn and whether the next
/// page is to be asked for: it was clicked, or it is in sight while the person turns the wheel towards the end (once in a gesture). `rows`: how many rows there
/// are.
pub fn rest_line(ui: &mut egui::Ui, gesture: &mut Gesture, rest: Rest, rows: usize) -> (Option<egui::Rect>, bool) {
    let Some(text) = rest.line() else { return (None, false) };
    let shown = ui.add(egui::Button::new(egui::RichText::new(text).weak()).frame(false));
    let reached = ui.is_rect_visible(shown.rect) && wheeled_down(ui.ctx(), ui.clip_rect()) && gesture.ask(ui.input(|i| i.time), rows, rest.can_ask());
    (Some(shown.rect), rest.can_ask() && (shown.clicked() || reached))
}

/// The part of a long list that is drawn: the rows in sight, each of the same height.
#[derive(Default)]
pub struct Scroll {
    offset: f32,
    /// the row a key went to, to be brought into sight
    reveal: Option<usize>,
    reset: bool,
    gesture: Gesture,
}

/// The height of every row of a list that scrolls by counting them (EXT-465): the row is drawn at least this high (its button's
/// `min_size`), and a drawn row is no higher.
pub(crate) fn row_height(ui: &egui::Ui) -> f32 {
    let s = ui.spacing();
    // (in whole points: a font's own height has fractions, which the painted text is rounded up from)
    s.interact_size.y.max(ui.text_style_height(&egui::TextStyle::Body) + 2.0 * s.button_padding.y).ceil()
}

impl Scroll {
    /// Another list starts at its first row.
    pub fn top(&mut self) {
        (self.reset, self.reveal, self.gesture) = (true, None, Gesture::default());
    }

    /// Brings row `at` into sight with the next frame.
    pub fn reveal(&mut self, at: usize) {
        self.reveal = Some(at);
    }

    /// The offset this frame has to have, when something but the person moves the list.
    fn forced(&mut self, step: f32, height: f32, view: f32) -> Option<f32> {
        let reveal = self.reveal.take();
        if std::mem::take(&mut self.reset) && reveal.is_none() {
            return Some(0.0);
        }
        let top = reveal? as f32 * step;
        Some(if top < self.offset { top } else { self.offset.max(top + height - view) })
    }

    /// The wheel over a list of `rows` rows that is too short to scroll. True when the next page is to be asked for.
    pub fn wheel(&mut self, ctx: &egui::Context, rect: egui::Rect, rows: usize, can_ask: bool) -> bool {
        wheeled_down(ctx, rect) && self.gesture.ask(ctx.input(|i| i.time), rows, can_ask)
    }

    /// Draws `shown` of `rows` rows of `height` at a time; `draw` gets the range that is in sight. True when the person scrolled near the end and the
    /// next page is to be asked for (`can_ask`: there is something to ask for).
    pub fn show(&mut self, ui: &mut egui::Ui, (rows, shown, height, can_ask): (usize, usize, f32, bool), mut draw: impl FnMut(&mut egui::Ui, Range<usize>)) -> bool {
        let spacing = ui.spacing().item_spacing.y;
        let step = height + spacing;
        let view = step * shown as f32 - spacing;
        let forced = self.forced(step, height, view);
        let mut area = egui::ScrollArea::vertical().id_salt("link-pages").max_height(view).min_scrolled_height(view).auto_shrink([false, true]);
        if let Some(offset) = forced {
            area = area.vertical_scroll_offset(offset);
        }
        let mut last = 0;
        let out = area.show_rows(ui, height, rows, |ui, range| {
            last = range.end;
            draw(ui, range);
        });
        let offset = out.state.clamped_offset().y;
        let moved = forced.is_none() && offset > self.offset + 0.5;
        self.offset = offset;
        let wanted = can_ask && near_end(last.saturating_sub(1), rows);
        (moved || wheeled_down(ui.ctx(), out.inner_rect)) && self.gesture.ask(ui.input(|i| i.time), rows, wanted)
    }
}

#[cfg(test)]
#[path = "link_pages_tests.rs"]
mod tests;
