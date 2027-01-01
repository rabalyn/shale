//! The canvas of a diagram view that does not depend on a file format (DRAW-022, #1356): the
//! world to screen view, zoom and pan, the grid, the undo history, the geometry of the selection
//! box and of hit tests, the line patterns and arrowheads, the connection anchors and the automatic
//! arrangement, the view that fits a content, the marks painted over a diagram (selection, marquee,
//! anchors, link mark), the curve through the points of a line, the colour helpers and the chrome of floating panels (DRAW-023, #1434).
//! Nothing here names a type of one diagram format, so more than one view can use it;
//! `guard_tests.rs` checks that.

// the rules of arranging a diagram with devices (DRAW-038) and of tidying its lines
pub mod arrange;
mod chrome;
mod color;
pub mod curve;
mod geom;
pub mod groups;
mod history;
pub mod layout;
mod marks;
pub mod points;
mod route;
mod select;
mod stroke;
mod view;

#[cfg(test)]
mod chrome_tests;
#[cfg(test)]
mod color_tests;
#[cfg(test)]
mod curve_tests;
#[cfg(test)]
mod geom_tests;
#[cfg(test)]
mod guard_tests;
#[cfg(test)]
mod history_tests;
#[cfg(test)]
mod marks_tests;
#[cfg(test)]
mod points_tests;
#[cfg(test)]
mod route_tests;
#[cfg(test)]
mod select_tests;
#[cfg(test)]
mod stroke_tests;
#[cfg(test)]
mod view_tests;

mod snap;
mod straight;
pub use chrome::{blocker, canvas_ink, panel_frame, panel_warning, UiRects};
pub use color::{dark_variant, parse_color, with_opacity};
pub use geom::{dist_to_segment, hit_outline, hit_path, path_midpoint, rotate_about};
pub use history::History;
pub use marks::{link_mark_rect, paint_anchor_markers, paint_corner_handles, paint_line_end_handle, paint_link_mark, paint_marquee, paint_middle_mark, paint_point_mark, paint_selection_box, paint_snap_marker, paint_straight_guide, ACCENT};
pub use route::move_square_ends;
pub use select::{add as add_to_selection, far_corner, marquee_rect, pick, resize_corners, resize_factors, selection_box, Keep, CORNER_HIT_PX};
pub use snap::{lock_45, snap, SnapShape, SNAP_REACH_PX};
pub use straight::{straight_after, straighten, straightest, Cable, Locks, Room};
pub use stroke::{head_cut, head_reach, paint_head, stroke_reach, stroke_shapes, takes_dashes, HEADS, STROKE_STYLES};
pub use view::{bounded, canvas_background, fit_rect, keep_move, keep_point, paint_grid, rect_within_reach, within_reach, zoom_buttons, Camera, View};
pub use view::{HAND_REACH, REACH};
