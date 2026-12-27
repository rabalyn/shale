//! The card beside the open list of a link source (#1625, EXT-466 to EXT-468): the list says which row is highlighted and where it
//! stands ([`report`]), [`Beside`] says when the add-on is asked for that row's card, and [`place`] says where the card stands. Nothing
//! here draws or asks: the window does (`crate::app`), with the cards' own cache and drawing.

use crate::link_card::{Cards, Key};
use eframe::egui::{self, pos2, Rect};
use std::collections::HashSet;

/// How long the highlight rests on a row before its card is asked for, in seconds of egui's clock.
pub const REST: f64 = 0.3;
/// The least width of the card, in points.
const MIN_WIDTH: f32 = 220.0;
/// The most width of the card, also where the link preview is set wider: a card of a few short values hides little of the note.
const MAX_WIDTH: f32 = 380.0;
/// The least height worth showing, in points.
const MIN_HEIGHT: f32 = 80.0;
/// The room between the card and the list or the line, and to the window's edge.
const GAP: f32 = 4.0;
const MARGIN: f32 = 8.0;

/// What an open list says of itself, in every frame it is drawn.
#[derive(Clone, Debug)]
pub struct Report {
    /// The address of the highlighted row, when its link is a web link.
    pub url: Option<String>,
    pub list: Rect,
    /// The line being written.
    pub line: Rect,
}

fn report_id() -> egui::Id {
    egui::Id::unique("link-beside-report")
}

pub fn report(ctx: &egui::Context, report: Report) {
    ctx.data_mut(|d| d.insert_temp::<Option<Report>>(report_id(), Some(report)));
}

/// The report of the list that was drawn in this frame, once; none when no list was.
pub fn take(ctx: &egui::Context) -> Option<Report> {
    ctx.data_mut(|d| d.remove_temp::<Option<Report>>(report_id()).flatten())
}

/// The address of the web link `[label](address)` (as `link_prefix::markdown_link` makes it); none for any other link.
pub fn address(link: &str) -> Option<&str> {
    let inner = link.strip_prefix('[')?.strip_suffix(')')?;
    inner.split_once("](").map(|(_, url)| url)
}

/// What the window does for the highlighted row.
#[derive(Debug, PartialEq)]
pub enum Step {
    Nothing,
    /// The highlight has not rested long enough: again in this many seconds.
    Wait(f64),
    /// Open the card, which asks the add-on when there is no fresh one.
    Ask,
}

/// Which card the highlight is on, since when, and what was asked for the list.
#[derive(Default)]
pub struct Beside {
    on: Option<(Key, f64)>,
    /// The request of the list that is out.
    asked: Option<Key>,
    /// Failed while this list is open: not asked again.
    failed: HashSet<Key>,
    /// A list was drawn in this frame.
    pub list_open: bool,
    /// How high the card drawn last is when nothing cuts it, and which card it was.
    tall: Option<(Key, f32)>,
}

impl Beside {
    /// The list is gone. A request that is out stays the one until its answer is there.
    pub fn close(&mut self) {
        self.on = None;
        self.failed.clear();
        self.list_open = false;
        self.tall = None;
    }

    /// How high the card `key` was when last drawn.
    pub fn height(&self, key: &Key) -> Option<f32> {
        self.tall.as_ref().filter(|(k, _)| k == key).map(|(_, height)| *height)
    }

    /// The card `key` is `height` points high; whether that is news, and it wants another frame to stand there.
    pub fn measured(&mut self, key: &Key, height: f32) -> bool {
        let news = self.height(key).is_none_or(|old| (old - height).abs() > 0.5);
        self.tall = Some((key.clone(), height));
        news
    }

    /// The card `key` is highlighted at `now` (egui's clock).
    pub fn follow(&mut self, cards: &Cards, key: Option<&Key>, now: f64) -> Step {
        self.list_open = true;
        if let Some(asked) = &self.asked {
            let view = cards.view(asked, 0);
            if !view.asking {
                if view.why.is_some() {
                    self.failed.insert(asked.clone());
                }
                self.asked = None;
            }
        }
        let Some(key) = key else {
            self.on = None;
            return Step::Nothing;
        };
        let since = match &self.on {
            Some((on, since)) if on == key => *since,
            _ => now,
        };
        self.on = Some((key.clone(), since));
        if self.asked.is_some() || self.failed.contains(key) {
            Step::Nothing
        } else if now - since < REST {
            Step::Wait(REST - (now - since))
        } else {
            Step::Ask
        }
    }

    /// The request for `key` was sent.
    pub fn sent(&mut self, key: &Key) {
        self.asked = Some(key.clone());
    }
}

/// The most room of the card beside `list`: right of it, else left of it, else none; at most `width` and [`MAX_WIDTH`] wide, its top at the list's top,
/// and never over the list or `line`.
pub fn place(screen: Rect, list: Rect, line: Rect, width: f32) -> Option<Rect> {
    let inner = screen.shrink(MARGIN);
    let width = width.clamp(MIN_WIDTH, MAX_WIDTH);
    // (a list partly outside the window must not take the card out with it)
    let after = (list.right() + GAP).max(inner.left());
    let before = (list.left() - GAP).min(inner.right());
    let right = inner.right() - after;
    let left = before - inner.left();
    let (x, w) = if right >= MIN_WIDTH {
        (after, right.min(width))
    } else if left >= MIN_WIDTH {
        let w = left.min(width);
        (before - w, w)
    } else {
        return None;
    };
    let mut top = list.top().max(inner.top());
    let mut bottom = inner.bottom();
    if top < line.top() {
        bottom = bottom.min(line.top() - GAP);
    } else if top < line.bottom() + GAP {
        top = line.bottom() + GAP;
    }
    (bottom - top >= MIN_HEIGHT).then(|| Rect::from_min_max(pos2(x, top), pos2(x + w, bottom)))
}

/// Where a card that is `height` points high stands, when `room` (of [`place`]) is too low for it: moved up as far as needed, inside the
/// window and clear of `line`. A card beside the line moves freely; one across it stays below or above it, and goes to the other side
/// where that one has more room. It keeps the sides of `room`, so it never covers the list.
pub fn fit(screen: Rect, line: Rect, room: Rect, height: f32) -> Rect {
    if height <= room.height() {
        return room;
    }
    let inner = screen.shrink(MARGIN);
    let whole = (inner.top(), inner.bottom());
    let (top, bottom) = if room.right() <= line.left() || room.left() >= line.right() {
        whole
    } else {
        let above = (inner.top(), line.top() - GAP);
        let below = (line.bottom() + GAP, inner.bottom());
        let (own, other) = if room.top() < line.top() { (above, below) } else { (below, above) };
        let (own_height, other_height) = (own.1 - own.0, other.1 - other.0);
        if own_height >= height || own_height >= other_height {
            own
        } else {
            other
        }
    };
    let height = height.min(bottom - top);
    let from = room.top().min(bottom - height).max(top);
    Rect::from_min_max(pos2(room.left(), from), pos2(room.right(), from + height))
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::vec2;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(pos2(x, y), vec2(w, h))
    }

    // spec: EXT-468
    #[test]
    fn ext_468_the_card_stands_right_of_the_list_else_left_else_nowhere() {
        let screen = rect(0.0, 0.0, 1200.0, 800.0);
        let line = rect(100.0, 80.0, 800.0, 16.0);
        let right = place(screen, rect(100.0, 100.0, 420.0, 300.0), line, 400.0).expect("room on the right");
        assert_eq!((right.left(), right.width(), right.top(), right.bottom()), (524.0, 380.0, 100.0, 792.0));
        let left = place(screen, rect(700.0, 100.0, 420.0, 300.0), line, 400.0).expect("room on the left");
        assert_eq!((left.right(), left.width()), (696.0, 380.0));
        let cut = place(screen, rect(400.0, 100.0, 420.0, 300.0), line, 640.0).expect("less than it wants");
        assert_eq!((cut.left(), cut.right()), (824.0, 1192.0));
        assert_eq!(place(rect(0.0, 0.0, 800.0, 800.0), rect(200.0, 100.0, 420.0, 300.0), line, 400.0), None);
    }

    // spec: EXT-468
    #[test]
    fn ext_468_the_card_is_at_most_380_points_wide_and_no_wider_than_the_preview() {
        let screen = rect(0.0, 0.0, 1600.0, 800.0);
        let (list, line) = (rect(100.0, 100.0, 420.0, 300.0), rect(100.0, 80.0, 800.0, 16.0));
        for (preview, width) in [(640.0, 380.0), (1200.0, 380.0), (300.0, 300.0), (100.0, MIN_WIDTH)] {
            let card = place(screen, list, line, preview).expect("room for it");
            assert_eq!(card.width(), width, "preview set to {preview}");
        }
    }

    // spec: EXT-468
    #[test]
    fn ext_468_the_card_never_covers_the_list_or_the_line() {
        let steps = |from: u32, to: u32, by: u32| (from..to).step_by(by as usize).map(|v| v as f32);
        let mut shown = 0;
        for (w, h) in steps(300, 2000, 170).flat_map(|w| steps(200, 1200, 130).map(move |h| (w, h))) {
            let screen = rect(0.0, 0.0, w, h);
            // (the list below the line, above it, and pushed over it by the window's edge)
            for (x, y) in steps(0, 1500, 110).flat_map(|x| steps(0, 1000, 37).map(move |y| (x, y))) {
                let (list, line) = (rect(x, y, 420.0, 200.0), rect(40.0, 400.0, 900.0, 18.0));
                let Some(card) = place(screen, list, line, 640.0) else { continue };
                shown += 1;
                assert!(!card.intersects(list), "{screen:?} {list:?} {card:?}");
                assert!(!card.intersects(line), "{screen:?} {list:?} {card:?}");
                assert!(card.width() >= MIN_WIDTH && screen.contains_rect(card), "{screen:?} {card:?}");
            }
        }
        assert!(shown > 1000, "the sweep has places to check: {shown}");
    }

    // spec: EXT-531
    #[test]
    fn ext_531_a_card_too_high_for_its_room_moves_up_and_stays_inside_and_clear() {
        let screen = rect(0.0, 0.0, 1200.0, 800.0);
        let inner = screen.shrink(MARGIN);
        for (line_at, list_at) in [(600.0, 620.0), (700.0, 488.0), (40.0, 60.0)] {
            for line in [rect(100.0, line_at, 800.0, 18.0), rect(100.0, line_at, 300.0, 18.0)] {
                let list = rect(100.0, list_at, 420.0, 170.0);
                let room = place(screen, list, line, 380.0).unwrap_or(rect(524.0, list_at, 380.0, 100.0));
                for height in [120.0, 400.0, 2000.0] {
                    let card = fit(screen, line, room, height);
                    assert!(inner.contains_rect(card), "{card:?} for {height} at {line:?}");
                    assert!(!card.intersects(list) && !card.intersects(line), "{card:?} {list:?} {line:?}");
                    // (the whole card wherever one side of the line holds it)
                    if height <= 400.0 && (line_at >= 440.0 || line_at <= 300.0) {
                        assert!(card.height() >= height, "{card:?} for {height} at {line:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn only_a_web_link_has_an_address() {
        assert_eq!(address("[a (b)](https://x.example/1/)"), Some("https://x.example/1/"));
        assert_eq!(address("[[a note]]"), None);
        assert_eq!(address("plain"), None);
    }
}
