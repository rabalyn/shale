//! The canvas of a diagram view that does not depend on a file format (DRAW-022, #1356): the
//! world to screen view, zoom and pan, the grid, the undo history, the geometry of the selection
//! box and of hit tests, the line patterns and arrowheads, the connection anchors and the automatic
//! arrangement, the view that fits a content, the marks painted over a diagram (selection, marquee,
//! anchors, link mark), the colour helpers and the chrome of floating panels (DRAW-023, #1434).
//! Nothing here names a type of one diagram format, so more than one view can use it;
//! `guard_tests.rs` checks that.

mod chrome;
mod color;
mod geom;
pub mod groups;
mod history;
pub mod layout;
mod marks;
mod route;
mod select;
mod stroke;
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
mod marks_tests;
#[cfg(test)]
mod route_tests;
#[cfg(test)]
mod select_tests;
#[cfg(test)]
mod stroke_tests;
#[cfg(test)]
mod view_tests;

mod snap;
pub use chrome::{blocker, panel_frame, UiRects};
pub use color::{dark_variant, parse_color, with_opacity};
pub use geom::{hit_outline, hit_path, path_midpoint, rotate_about};
pub use history::History;
pub use marks::{link_mark_rect, paint_anchor_markers, paint_corner_handles, paint_line_end_handle, paint_link_mark, paint_marquee, paint_selection_box, paint_snap_marker, ACCENT};
pub use route::move_square_ends;
pub use select::{add as add_to_selection, box_scale, far_corner, marquee_rect, min_scale, pick, resize_corners, selection_box, CORNER_HIT_PX};
pub use snap::{lock_45, snap, SnapShape};
pub use stroke::{head_cut, paint_head, stroke_shapes, takes_dashes, HEADS, STROKE_STYLES};
pub use view::{bounded, canvas_background, fit_rect, keep_move, keep_point, paint_grid, rect_within_reach, within_reach, zoom_controls, Camera, View};
pub use view::{HAND_REACH, REACH};
