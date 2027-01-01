//! What a format does with a board (SHAPE-099): it reads its file into a [`Board`] and carries out steps. A step is planned on one
//! state of a file and is one undo step, done whole or not at all. No format and no view is named here.

use super::board::{seen, Board, Handle, Link};
use super::update::{Choice, FileDevice};
use super::{Origin, Set, Shape};
use std::rc::Rc;

/// A place on a page, y down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

/// What a file can be asked to keep.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ask {
    Devices,
    /// the link of a device to its details, and its name set from them; asked before [`Edit::SetDetails`] and [`Edit::SetName`], which only
    /// the panel will send: tests only until then
    #[cfg(test)]
    Details,
}

/// Why nothing was done; the file is as it was. A reason, not a sentence.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refused {
    /// the file is only shown, or cannot keep what a board needs (SHAPE-054)
    ReadOnly,
    /// the file could not be read, so it is never written
    Unreadable,
    /// the file would hold more than is opened
    Full,
    /// a page the step names is not there
    Gone,
    /// the file has changed since the step was planned
    Changed,
    /// the format or the file has no place for this; only the requests of the panel meet it: tests only until then
    #[cfg(test)]
    NotStored(Ask),
}

/// A shape to be put into a file: a copy, with what says where it comes from.
#[derive(Clone, Debug)]
pub struct PlacedShape {
    pub shape: Shape,
    pub origin: Origin,
    /// the version of the set
    pub version: String,
    pub article: Option<String>,
    /// the maker the set names and its address, written with the device (SHAPE-111)
    pub maker: Option<String>,
    pub maker_url: Option<String>,
    /// where the details of the new device are: an inventory's device is placed with its object
    pub link: Option<Link>,
    /// the name written on the new device instead of the shape's
    pub name: Option<String>,
}

impl PlacedShape {
    /// The shape as it is drawn: with the name of the request, when it has one with something to see.
    pub fn drawn(&self) -> Shape {
        let mut shape = self.shape.clone();
        if let Some(name) = self.name.as_deref().and_then(seen) {
            shape.name = name;
        }
        shape
    }

    /// `shape` of `set`: the maker is the set's, empty when it names none, and then there is no address.
    pub fn of(set: &Set, shape: &Shape, article: Option<String>) -> PlacedShape {
        let maker_url = set.maker_url.clone().filter(|_| !set.maker.is_empty());
        PlacedShape { shape: shape.clone(), origin: set.origin.clone(), version: set.version.clone(), article, maker: Some(set.maker.clone()), maker_url, link: None, name: None }
    }
}

/// One request of a step.
#[derive(Clone, Debug)]
pub enum Edit {
    /// the shape with its middle at `at`, as a new device
    Place { page: Handle, shape: PlacedShape, at: Point },
    /// the device takes over `shape`, its shape as it is now (SHAPE-017); its article and place stay
    Update { device: Handle, shape: PlacedShape, choice: Choice },
    /// the device points to these details: the one key is written and the other removed. Sent by the panel: tests only until then
    #[cfg(test)]
    SetDetails { device: Handle, link: Link },
    /// the name text of the device gets these words, nothing else changes; a name with nothing to see is [`Refused::NotStored`]. Sent by
    /// the panel: tests only until then
    #[cfg(test)]
    SetName { device: Handle, name: String },
}

#[derive(Clone, Debug)]
pub struct Step {
    /// the stamp of the board the step was planned on
    pub on: u64,
    pub edits: Vec<Edit>,
}

/// The width of a text of one line at a size, as the file's text is drawn; a format needs it to lay a device out.
pub type Measure<'a> = dyn Fn(&str, f32) -> f32 + 'a;

/// A file that holds a board.
pub trait BoardFile {
    /// The board as the file holds it now.
    fn board(&self) -> Rc<Board>;
    /// Another number after every change of the file, and another one for every open file.
    fn stamp(&self) -> u64;
    /// Why the file cannot keep this, asked before it is offered; none when it can.
    fn refuses(&self, ask: Ask) -> Option<Refused>;
    /// What the file holds of these devices, in their order and read in one pass; none for a handle that is no device.
    fn parts_of(&self, devices: &[Handle]) -> Vec<Option<FileDevice>>;
    /// Carries the step out as one undo step, all of it or nothing, and selects what it placed. A step planned on another state of the
    /// file is refused as [`Refused::Changed`] before anything else of it is looked at.
    fn apply_step(&mut self, step: &Step, measure: &Measure) -> Result<(), Refused>;
}
