//! Which ports fit (SHAPE-010, SHAPE-011, SHAPE-030 to SHAPE-036). A fit means plausible: it promises nothing about resolution, length or
//! power, and it only steers what is offered.

use super::model::Dir;
#[cfg(test)]
use super::model::{Port, Shape};

/// The port kinds (SHAPE-010). A kind is added without a new format number and is never renamed or removed.
pub const KINDS: [&str; 23] =
    ["hdmi", "displayport", "dvi", "vga", "sdi", "usb", "ethernet", "fibre-mm", "fibre-sm", "xtp", "dtp", "hdbaset", "audio-analog", "audio-digital", "speaker", "rs232", "ir", "relay", "contact", "power", "dmx", "knx", "other"];

/// The kinds that carry a network, where the protocol must not contradict (SHAPE-033).
const NETWORK: [&str; 3] = ["ethernet", "fibre-mm", "fibre-sm"];

/// Pairs that fit with an adapter (SHAPE-032).
const ADAPTERS: [(&str, &str); 1] = [("hdmi", "dvi")];

/// How two ports fit; the note is that of a `works_with` entry (SHAPE-031).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    Direct,
    DirectWithNote(String),
    Adapter,
}

/// A kind that can be offered: a known one that is not `other`.
pub fn offered(kind: &str) -> bool {
    kind != "other" && KINDS.contains(&kind)
}

/// What of a port decides what fits it: a shape's port and a port on a board alike.
pub struct Plug<'a> {
    pub dir: Dir,
    /// the kinds it meets others with, each with the note of a `works_with` entry
    pub kinds: Vec<(&'a str, Option<&'a str>)>,
    pub protocol: Option<&'a str>,
}

/// Why two ports do not fit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// both send or both receive
    Direction,
    Kind,
    /// the same network kind with two protocols (SHAPE-033)
    Protocol,
}

/// An `out` with an `in`, and `both` with any.
fn cable_allowed(a: Dir, b: Dir) -> bool {
    a == Dir::Both || b == Dir::Both || a != b
}

fn same_protocol(a: &Plug, b: &Plug) -> Option<bool> {
    Some(a.protocol?.eq_ignore_ascii_case(b.protocol?))
}

/// The fit of two ports, the best one when they meet in several ways.
pub fn plugs_fit(a: &Plug, b: &Plug) -> Result<Fit, Why> {
    if !cable_allowed(a.dir, b.dir) {
        return Err(Why::Direction);
    }
    let same = same_protocol(a, b);
    let mut best: Option<Fit> = None;
    let mut contradicted = false;
    for &(ka, note_a) in &a.kinds {
        for &(kb, note_b) in &b.kinds {
            let found = if ka == kb {
                if NETWORK.contains(&ka) && same == Some(false) {
                    contradicted = true;
                    continue;
                }
                // two ports of the same protocol are of one generation: the note does not concern them
                match note_a.or(note_b).filter(|n| !n.is_empty() && same != Some(true)) {
                    Some(note) => Fit::DirectWithNote(note.to_string()),
                    None => Fit::Direct,
                }
            } else if ADAPTERS.iter().any(|&(x, y)| (ka, kb) == (x, y) || (ka, kb) == (y, x)) {
                Fit::Adapter
            } else {
                continue;
            };
            if best.as_ref().is_none_or(|b| found < *b) {
                best = Some(found);
            }
        }
    }
    best.ok_or(if contradicted { Why::Protocol } else { Why::Kind })
}

/// The kinds a port meets others with: its modes, and what it also works with. A `works_with` note on one of its own kinds says how far
/// that kind goes (another generation).
#[cfg(test)]
fn plug(port: &Port) -> Plug<'_> {
    let own = || std::iter::once(&port.kind).chain(&port.modes).map(String::as_str);
    let note = |kind: &str| port.works_with.iter().find(|w| w.kind == kind).map(|w| w.note.as_str());
    let also = port.works_with.iter().filter(move |w| own().all(|k| k != w.kind)).map(|w| (w.kind.as_str(), Some(w.note.as_str())));
    let kinds = own().map(|k| (k, note(k))).chain(also).filter(|(k, _)| offered(k)).collect();
    Plug { dir: port.dir, kinds, protocol: port.protocol.as_deref() }
}

/// The fit of two ports of shapes.
#[cfg(test)]
pub fn ports_fit(a: &Port, b: &Port) -> Option<Fit> {
    plugs_fit(&plug(a), &plug(b)).ok()
}

/// The ports of `shape` that fit `port`: direct ones first, then in file order (SHAPE-032).
#[cfg(test)]
pub fn fitting_ports<'a>(shape: &'a Shape, port: &Port) -> Vec<(&'a Port, Fit)> {
    let mut found: Vec<(&Port, Fit)> = shape.ports.iter().filter_map(|p| ports_fit(port, p).map(|f| (p, f))).collect();
    found.sort_by_key(|(_, f)| f.clone());
    found
}

/// The best fit of any port of `shape` with `port`.
#[cfg(test)]
pub fn shape_fits_port(shape: &Shape, port: &Port) -> Option<Fit> {
    shape.ports.iter().filter_map(|p| ports_fit(port, p)).min()
}
