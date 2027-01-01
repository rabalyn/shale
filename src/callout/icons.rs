//! The icons of the callout types: Shale's own shapes, once, as path data on a grid of 24 by 24
//! (EDIT-161, ADR-0044). The painter draws them in the window; the exports read the same data
//! (PDF path operators, TikZ, inline SVG). The reader and painter are [`crate::path_data`].

use super::Kind;
use crate::path_data::{self, Poly};
use eframe::egui::{self, Color32, Rect};

pub use crate::path_data::{segments, Seg, GRID};

/// The width of the stroke on the grid.
pub const STROKE: f32 = 1.75;

/// A circle of radius 9 round the middle of the grid, as four curves.
macro_rules! circle {
    () => {
        "M3 12 C3 7.03 7.03 3 12 3 C16.97 3 21 7.03 21 12 C21 16.97 16.97 21 12 21 C7.03 21 3 16.97 3 12 Z "
    };
}

/// The path data of the icon of `kind`: the commands `M`, `L`, `H`, `V`, `C` and `Z` (absolute,
/// as in SVG), each followed by its numbers.
pub fn path(kind: Kind) -> &'static str {
    match kind.shape() {
        // a pencil
        Kind::Note => "M4 20 L5 15 L16 4 L20 8 L9 19 Z M14 6 L18 10",
        // a sheet with lines on a clipboard
        Kind::Abstract => "M6 5 H18 V21 H6 Z M9 3 H15 V7 H9 Z M9 12 H15 M9 16 H15",
        Kind::Info => concat!(circle!(), "M12 11 V17 M12 7.5 V7.6"),
        Kind::Todo => concat!(circle!(), "M8 12.5 L11 15.5 L16 9"),
        // a light bulb
        Kind::Tip => "M9 18 H15 M10 21 H14 M12 3 C7 3 5 7 7.5 11 C9 13 9 14 9 15 H15 C15 14 15 13 16.5 11 C19 7 17 3 12 3 Z",
        Kind::Success => "M4 12.5 L9.5 18 L20 6",
        Kind::Question => concat!(circle!(), "M9.5 9.5 C9.5 6.5 14.5 6.5 14.5 9.5 C14.5 11.5 12 11.5 12 14 M12 17 V17.1"),
        // a triangle with a mark
        Kind::Warning => "M12 3 L22 20 H2 Z M12 10 V14 M12 17 V17.1",
        Kind::Failure => "M6 6 L18 18 M18 6 L6 18",
        // a flash
        Kind::Danger => "M13 2 L4 14 H11 L10 22 L20 9 H13 Z",
        // a beetle
        Kind::Bug => "M12 8 C9 8 8 10 8 13 C8 17 10 20 12 20 C14 20 16 17 16 13 C16 10 15 8 12 8 Z M12 8 V20 M8 13 H4 M16 13 H20 M9 5 L10.5 8 M15 5 L13.5 8 M8.5 16.5 L5 19 M15.5 16.5 L19 19",
        // a list
        Kind::Example => "M9 6 H20 M9 12 H20 M9 18 H20 M4 6 V6.1 M4 12 V12.1 M4 18 V18.1",
        // two quotation marks
        Kind::Quote => "M10 17 H5 V11 C5 8 7 6 10 6 M19 17 H14 V11 C14 8 16 6 19 6",
        // a picture
        Kind::Carousel => "M3 6 H21 V18 H3 Z M3 15 L9 10 L14 15 L17 12 L21 16",
        // two people
        Kind::Attendees | Kind::Group => "M5.5 8 C5.5 6.07 7.07 4.5 9 4.5 C10.93 4.5 12.5 6.07 12.5 8 C12.5 9.93 10.93 11.5 9 11.5 C7.07 11.5 5.5 9.93 5.5 8 Z M3 20 C3 16.5 5.5 14.5 9 14.5 C12.5 14.5 15 16.5 15 20 M15 4.8 C17 5 18.5 6.3 18.5 8 C18.5 9.7 17 11 15 11.2 M17 14.8 C19.5 15.5 21 17.3 21 20",
        // `shape` never gives a custom type
        Kind::Custom(_) => unreachable!("shape() resolves a custom type"),
    }
}

/// The shape of `kind` as straight lines on the grid.
pub fn polylines(kind: Kind) -> Vec<Poly> {
    path_data::cut(&segments(path(kind)))
}

/// Draws the icon of `kind` in `rect` (the grid is scaled to its smaller side and centred) with a
/// round-ish stroke of `colour`.
pub fn paint(painter: &egui::Painter, rect: Rect, kind: Kind, colour: Color32) {
    path_data::paint_lines(&polylines(kind), painter, rect, STROKE, colour);
}
