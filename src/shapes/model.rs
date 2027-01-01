//! What a shape, a family, a set and a catalogue are (SHAPE-002 to SHAPE-010). Every text in these values has been cleaned and bounded
//! by [`super::parse`]; nothing here reads a file.

use super::picture::Picture;
use std::collections::BTreeMap;

/// The roles of a shape (SHAPE-007). A role is added without a new format number and is never renamed or removed.
pub const ROLES: [&str; 33] = [
    "encoder",
    "decoder",
    "transmitter",
    "receiver",
    "matrix",
    "switcher",
    "scaler",
    "player",
    "recorder",
    "amplifier",
    "audio-processor",
    "control-processor",
    "control-panel",
    "display",
    "projector",
    "camera",
    "microphone",
    "loudspeaker",
    "plate",
    "board",
    "manager",
    "switch",
    "router",
    "firewall",
    "access-point",
    "server",
    "storage",
    "rack",
    "patch-panel",
    "virtual-machine",
    "cloud",
    "symbol",
    "other",
];

/// Where a set comes from. It is part of the full key of a set, so a vault set never replaces a shipped one (SHAPE-002). Add-ons sort
/// before the vault.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Origin {
    /// the id of the add-on that carries the set
    Addon(String),
    Vault,
}

impl std::fmt::Display for Origin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Origin::Addon(id) => write!(f, "add-on {id}"),
            Origin::Vault => f.write_str("vault"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Current,
    Retired,
    Unknown,
}

/// The body template (SHAPE-012); an unknown one is a box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Body {
    Box,
    Rack1u,
    Rack2u,
    Wallplate,
}

/// The direction of a port (SHAPE-009). For `usb` `Out` is the host side; for `power` `Out` supplies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    In,
    Out,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

/// How many cables a port takes (SHAPE-036).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cables {
    One,
    Several,
}

/// Another kind or generation a port also works with, and how far (SHAPE-031).
#[derive(Clone, Debug, PartialEq)]
pub struct WorksWith {
    pub kind: String,
    pub note: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Port {
    /// unique in the shape; the file may reorder its ports without changing it (SHAPE-013)
    pub id: String,
    /// the first mode; a kind that Shale does not know keeps its name (SHAPE-005)
    pub kind: String,
    pub dir: Dir,
    pub side: Side,
    pub label: String,
    /// further kinds the same connector can be set to or carries (SHAPE-030)
    pub modes: Vec<String>,
    pub works_with: Vec<WorksWith>,
    /// "NAV", "Dante", "DTP3", … (SHAPE-033)
    pub protocol: Option<String>,
    pub cables: Cables,
    /// a free position, as shares of width and height
    pub at: Option<[f32; 2]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Variant {
    pub article: String,
    pub label: Option<String>,
}

/// A slot of a modular frame: it takes the boards whose `fits` is `takes` (SHAPE-008).
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub id: String,
    pub label: String,
    pub takes: String,
}

/// Where a device stands in the signal way (SHAPE-109).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Source,
    Between,
    Sink,
    /// control, network and power
    Support,
    /// can be either: the cables decide
    Both,
}

impl Way {
    /// What a shape file says after `way`.
    pub fn named(name: &str) -> Option<Way> {
        match name {
            "source" => Some(Way::Source),
            "between" => Some(Way::Between),
            "sink" => Some(Way::Sink),
            "support" => Some(Way::Support),
            "both" => Some(Way::Both),
            _ => None,
        }
    }

    /// The place of a shape that names none: what its role settles, else `both`.
    pub fn of_role(role: &str) -> Way {
        match role {
            "player" | "camera" | "microphone" => Way::Source,
            "encoder" | "decoder" | "transmitter" | "receiver" | "matrix" | "switcher" | "scaler" | "amplifier" | "audio-processor" | "plate" => Way::Between,
            "display" | "projector" | "loudspeaker" => Way::Sink,
            "control-processor" | "control-panel" | "manager" | "switch" | "router" | "firewall" | "access-point" => Way::Support,
            _ => Way::Both,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    /// `<set>/<family>/<shape>`, the path without the extension (SHAPE-004)
    pub id: String,
    pub name: String,
    pub title: String,
    pub description: String,
    /// only `http` or `https`
    pub url: Option<String>,
    /// one of [`ROLES`]
    pub role: &'static str,
    /// the picture of its kind (SHAPE-108)
    pub picture: &'static Picture,
    /// its place in the signal way (SHAPE-109)
    pub way: Way,
    pub status: Status,
    pub keywords: Vec<String>,
    /// former ids
    pub aliases: Vec<String>,
    pub source: String,
    pub body: Body,
    /// only a board: the name a slot takes
    pub fits: Option<String>,
    pub variants: Vec<Variant>,
    pub slots: Vec<Slot>,
    pub ports: Vec<Port>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Family {
    /// the folder name
    pub name: String,
    pub title: String,
    /// lower first, then by title; a family without one comes last
    pub order: i64,
    pub shapes: Vec<Shape>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Set {
    pub origin: Origin,
    /// the folder name, the first part of every shape id of the set
    pub id: String,
    pub name: String,
    pub version: String,
    pub licence: String,
    pub source: String,
    pub description: String,
    /// whose names a library of a maker uses (SHAPE-104); empty when it names none
    pub maker: String,
    /// only `http` or `https`
    pub maker_url: Option<String>,
    /// the notice of the library by language (`en`, `de`)
    pub notice: BTreeMap<String, String>,
    pub families: Vec<Family>,
}

impl Set {
    /// The notice for the language `tag` (`de-AT`), else the English one.
    pub fn notice_in(&self, tag: &str) -> Option<&str> {
        in_language(&self.notice, tag)
    }
}

/// The text of `tag`'s language in a map by language, else the English one.
pub(super) fn in_language<'a>(texts: &'a BTreeMap<String, String>, tag: &str) -> Option<&'a str> {
    let base = tag.split(['-', '_']).next().unwrap_or_default().to_ascii_lowercase();
    texts.get(&base).or_else(|| texts.get("en")).map(String::as_str)
}

/// A file or folder that was not taken in, and why (SHAPE-026). `file` is relative to the folder of the sets, with `/`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Problem {
    pub origin: Origin,
    pub file: String,
    pub line: Option<usize>,
    pub reason: String,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.origin, self.file)?;
        if let Some(line) = self.line {
            write!(f, ", line {line}")?;
        }
        write!(f, ": {}", self.reason)
    }
}

/// Everything that was loaded.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Catalogue {
    pub sets: Vec<Set>,
    pub problems: Vec<Problem>,
}

impl Catalogue {
    pub fn shapes(&self) -> usize {
        self.sets.iter().flat_map(|s| &s.families).map(|f| f.shapes.len()).sum()
    }
}
