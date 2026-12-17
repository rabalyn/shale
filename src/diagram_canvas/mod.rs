//! The canvas of a diagram view that does not depend on a file format (DRAW-022, #1356): the
//! world to screen view, zoom and pan, the grid, the undo history, the geometry of the selection
//! box and of hit tests, the colour helpers and the chrome of floating panels. Nothing here names
//! a type of one diagram format, so more than one view can use it; `guard_tests.rs` checks that.

mod chrome;
mod color;
mod geom;
mod history;
mod select;
mod view;

#[cfg(test)]
mod chrome_tests;
#[cfg(test)]
mod color_tests;
#[cfg(test)]
mod geom_tests;
#[cfg(test)]
mod guard_tests;
#[cfg(test)]
mod history_tests;
#[cfg(test)]
mod select_tests;
#[cfg(test)]
mod view_tests;

pub use chrome::{blocker, panel_frame, UiRects};
pub use color::{dark_variant, parse_color, with_opacity};
pub use geom::{dist_to_segment, point_in_poly, rotate_about};
pub use history::History;
pub use select::{box_scale, far_corner, marquee_rect, min_scale, resize_corners, selection_box, CORNER_HIT_PX};
pub use view::{paint_grid, zoom_controls, Camera, View};
