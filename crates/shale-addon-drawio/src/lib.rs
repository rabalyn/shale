//! The draw.io add-on (#1436, ADR-0083, DIO-001 to DIO-089): the **reader** and the **display list**. The reader turns the bytes of a `.drawio`, `.dio`,
//! `.drawio.svg` or `.drawio.png` file into a checked in-memory model. Bytes in, values out: nothing in this crate reads or writes a file,
//! opens a connection or starts a process (a guard in `tests/crate_rules.rs` reads the source), and every input is hostile (DIO-010 to DIO-020).
//!
//! - [`limits`]: the sizes, counts and depths the reader accepts ([`Limits::STANDARD`]).
//! - [`error`]: the one error type; its text is a plain sentence that never quotes the file.
//! - [`container`]: what the bytes are (mxfile, bare model, `.drawio.svg`, `.drawio.png`), and the pages as text.
//! - [`compress`], [`png`], [`xml`]: the bounded unpacking, the PNG chunk walk and the XML reading that [`container`] and [`model`] stand on.
//! - [`model`]: pages, layers, cells, geometry and wrappers, with a tolerant rule for each defect of the wild ([`Diagram::read`]).
//! - [`style`]: the style string as a map with typed getters, colours and the defaults of the draw.io stylesheet.
//! - [`label`]: HTML and plain labels reduced to runs of text with a look, and placeholders.
//!
//! - [`scene`]: the display list of the protocol crate made from a [`model::Page`] ([`display_page`]): placement, the table of shapes, paint, text,
//!   pictures, and edges with their routes and heads; [`links`] gives the links of an item and the index of a file ([`index`]).
//! - [`geom`]: the plane geometry both of them use.
//!
//! The protocol server with the binary `shale-source-drawio`, the manifest and the release wiring come after (#1436). The seam is [`Diagram`]: the
//! server reads a file with [`Diagram::read`], asks [`display_page`] for each page and [`index`] for the search, and sends [`Diagram::notes`] and
//! the notes of the page as the notes of `diagram/open`. Nothing is written yet (#1354).

pub mod compress;
pub mod container;
pub mod error;
pub mod geom;
pub mod label;
pub mod limits;
pub mod links;
pub mod model;
pub mod png;
pub mod scene;
pub mod style;
pub mod xml;

pub use container::Kind;
pub use error::Error;
pub use limits::Limits;
pub use links::index;
pub use model::Diagram;
pub use scene::{display_page, PictureBlob, Rendered};

#[cfg(test)]
mod compress_tests;
#[cfg(test)]
mod container_tests;
#[cfg(test)]
mod label_tests;
#[cfg(test)]
mod model_tests;
#[cfg(test)]
mod style_tests;
#[cfg(test)]
mod testkit;
#[cfg(test)]
mod xml_tests;
