//! The draw.io add-on (#1436, ADR-0083, DIO-001 to DIO-099): the **reader**, the **display list** and the **helper** that serves them, view only. The reader
//! turns the bytes of a `.drawio`, `.dio`, `.drawio.xml`, `.drawio.svg` or `.drawio.png` file into a checked in-memory model. Bytes in, values out: the reader and the
//! scene read no file, write none, open no connection and start no process (a guard in `tests/crate_rules.rs` reads the source), and every input is hostile
//! (DIO-010 to DIO-020). Only [`server`] touches the file system, through `input.rs` (the one file it is asked to read) and `output.rs` (new files in the
//! output folder of a session); nothing in the crate opens a connection or starts a process, and no file of a person is ever written, moved or removed.
//!
//! - [`limits`]: the sizes, counts and depths the reader accepts ([`Limits::STANDARD`]).
//! - [`error`]: the one error type; its text is a plain sentence that never quotes the file.
//! - [`container`]: what the bytes are (mxfile, bare model, `.drawio.svg`, `.drawio.png`), and the pages as text.
//! - [`compress`], [`png`], [`xml`]: the bounded unpacking, the PNG chunk walk and the XML reading that [`container`] and [`model`] stand on.
//! - [`model`]: pages, layers, cells, geometry and wrappers, with a tolerant rule for each defect of the wild ([`Diagram::read`]).
//! - [`style`]: the style string as a map with typed getters, colours and the defaults of the draw.io stylesheet.
//! - [`label`]: HTML and plain labels reduced to runs of text with a look, and placeholders.
//! - [`scene`]: the display list of the protocol crate made from a [`model::Page`] ([`display_page`]): placement, the table of shapes, paint, text,
//!   pictures, and edges with their routes and heads; [`links`] gives the links of an item and the index of a file ([`index`]).
//! - [`geom`]: the plane geometry both of them use.
//!
//! - [`server`]: the helper's side of the protocol (`diagram/open`, `diagram/page`, `diagram/index`, `diagram/close`); the binary `shale-source-drawio`
//!   only serves it on stdio, and Windows serves it in process until the sandboxes are verified (#1046). Its parts: `session` (one open diagram and
//!   the files written for it), `edit` (the changes of a diagram as replacements in its text), `input` (the safe read of the file), `output` (the new files), `answer` (the size of an answer).
//!
//! The seam is [`Diagram`]: the server reads a file with [`Diagram::read`], asks [`display_page`] for each page and [`index`] for the search, and sends
//! [`Diagram::notes`] as the notes of `diagram/open` and the notes of a page (what was shown as a box) as the notes of `diagram/page`. No file of a diagram is written: `diagram/save` answers the file as a new one of the output folder, and the host writes it (#1354).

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
pub mod server;
pub mod style;
pub mod xml;

mod answer;
mod edit;
mod input;
mod output;
mod session;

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
mod edit_tests;
#[cfg(test)]
mod io_tests;
#[cfg(test)]
mod label_tests;
#[cfg(test)]
mod model_tests;
#[cfg(test)]
mod server_tests;
#[cfg(test)]
mod session_tests;
#[cfg(test)]
mod style_tests;
#[cfg(test)]
mod testkit;
#[cfg(test)]
mod xml_tests;
