//! Shape sets (ADR-0082, `docs/spec/shapes.md`): the data model of a shape, the reading and checking of the sets as hostile input, the
//! catalogue with its search, the rules for which ports fit, and the window's state that loads them in the background.
//!
//! The model names no file format and no editor: both drawing editors can use it. The caller says which add-on packages ship sets
//! ([`Package`]); this module names no add-on.

pub mod board;
#[cfg(test)]
pub mod board_contract;
pub mod board_file;
#[cfg(test)]
mod board_tests;
mod cable_choices;
mod cable_colours;
mod cable_hues;
// the order of the lists that connect by keyboard (DRAW-071)
mod connect_list;
pub mod label;
mod load;
#[cfg(test)]
mod made_device;
pub mod makers;
#[cfg(test)]
mod memory_board;
mod model;
mod parse;
mod picture;
#[cfg(test)]
mod picture_tests;
// the scale of a placed device and the update of one from its shape (#1778)
mod scale;
pub mod update;
#[cfg(test)]
mod update_tests;
// the free room of a device for its picture (SHAPE-110)
mod room;
mod shelf;

// the far view of a device (DRAW-057)
mod far;
// what of the fit rules works on the ports of shapes is compiled for tests only, until the shape panel calls it (#1642)
mod fit;
#[cfg(test)]
mod guard_tests;
// the picture and what inserting a shape needs, until the panel calls the drawing editor's insert (#1642)
mod look;
#[cfg(test)]
mod look_tests;
mod search;
#[cfg(test)]
mod shipped_tests;
mod signal;
// where the end of a cable goes (DRAW-037)
pub mod snap;
#[cfg(test)]
mod snap_tests;
#[cfg(test)]
pub use shipped_tests::shipped;
#[cfg(test)]
mod tests;

pub use cable_choices::{alike_groups, cable_bases, ChosenHue, COLOUR_NAMES};
pub use cable_colours::{assign as assign_cable_colours, CableLine, PortPlace};
#[cfg(test)]
pub use cable_hues::palettes_made;
pub use cable_hues::{cable_group, cable_palette, group_at, hue_places, HueGroup, GROUPS, HUE_DEFAULTS, OWN_PLACES};
pub use connect_list::{device_name, goals, port_name, ports_of, tell_apart, words, At, Goal, Ranked, Verdict};
pub use far::{holds as far_holds, lay_out as far_layout, FarDevice, FAR_MARK};
pub use fit::{Fit, Why};
pub use load::Package;
pub use look::{kind_name, look, tint, Label, Look, MARK_REACH, NAME_SIZE, PORT_SIZE, SMALL_SIZE};
pub use model::{Body, Cables, Catalogue, Dir, Origin, Set, Shape, Side, Way};
#[cfg(test)]
pub use model::{Family, Problem, ROLES};
pub use parse::clean;
#[cfg(test)]
pub use parse::shape_file;
#[cfg(test)]
pub use picture::named as picture_named;
pub use picture::{mark, Stroke};
pub use search::{lookup, name_rank, search, typed_article, Query};
pub use shelf::{Now, Packages, Shelf};
pub use signal::by_cables;
