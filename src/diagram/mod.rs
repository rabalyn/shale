//! The painter of a diagram's display list (#1437, ADR-0083 decision 3, EXT-368 to EXT-375): from one validated page
//! (`shale_source_protocol::DisplayPage`, which an add-on returned as plain data) to egui shapes, and from a point to the item
//! under it. It is pure: it names no add-on, no session, no tab and no vault, and reads no global (the colours come in a
//! [`Look`]), so the tab of a diagram, an embed and an export can call the same functions (EXT-362).
//!
//! The entry points: [`PageIndex::new`] (once per page: the boxes of the items for culling and hit tests, the page bounds, the
//! curve detail), the shapes and [`paint_page`] (the shapes of the visible items in paint order), [`hit_test`] (the topmost
//! item under a point, with its link and tooltip), [`fit_page`] (the view that shows the page), [`decode_picture`] (the bytes of a
//! picture file to an image for a texture) and the colour sets [`Look::paper`] (print and export) and
//! [`Look::from_palette`] (the screen).
//!
//! The parts: `colors` (roles, opacity, gradients), `path` (commands to polylines, rotation, the caps), `fill` (the inside of a path
//! as a mesh), `stroke` (lines, dashes), `heads` (the heads of an edge and the cut of the line behind a hollow one), `text` (a text box as a galley), `pictures` (pictures and their placeholders), `index`
//! (the boxes), `paint` (the page), `hit`, and `svg` with `svg_text` (the page as SVG text for the exports, EXT-392).

mod colors;
mod fill;
mod heads;
mod hit;
mod index;
mod paint;
mod path;
mod pictures;
mod raster;
mod stroke;
mod svg;
mod svg_text;
mod text;

#[cfg(test)]
mod fill_tests;
#[cfg(test)]
mod hit_tests;
#[cfg(test)]
mod paint_tests;
#[cfg(test)]
mod path_tests;
#[cfg(test)]
mod pictures_tests;
#[cfg(test)]
mod raster_tests;
#[cfg(test)]
mod svg_tests;
#[cfg(test)]
mod test_pages;
#[cfg(test)]
mod text_tests;

pub use colors::Look;
pub use fill::solid_polygon;
pub use hit::hit_test;
pub use index::{fit_page, PageIndex};
#[cfg(test)]
#[cfg(test)]
pub use paint::page_shapes;
pub use paint::{paint_page, PageView};
pub use pictures::{decode_picture, PictureState};
pub use raster::{png, render, render_layers};
pub use svg::{page_layers, page_svg, Layers, SvgOptions, DEFAULT_MAX_BYTES};
#[cfg(test)]
pub use svg::{plain_web_link, TooBig};
