//! The board of an Excalidraw drawing: its devices, ports and cables, found by the labels, the groups and the bindings of arrows only
//! (SHAPE-051, SHAPE-053): never by a port's `boundElements`, by look, text or closeness. This is the only place that knows where the
//! labels are stored: `customData.shale` of an element (SHAPE-065). What the labels hold is [`label`]'s, what every format decides
//! alike is [`board`]'s. Reading changes nothing; writing a label keeps every key it does not know, beside `shale` and inside it.
//!
//! The device group of a body is the innermost of its groups that holds a port or a text of a device. A port or a text belongs to the body
//! whose device group is the innermost of its own groups that is one. What cannot be told is named, never guessed.
//!
//! The work is one pass over the elements plus the groups of the labelled ones.

use super::{Element, Scene};
use crate::shapes::board::{Area, Board, Builder, DeviceAt, Handle, NewPort, NewSlot, Owner, PageAt, Why};
use crate::shapes::label::{self, Field, Fields, Label, TextLabel};
use crate::shapes::makers::Mark;
use serde_json::{json, Map, Value};
use std::collections::HashMap;

const ROOT: &str = "customData";
const OURS: &str = "shale";

struct Stored<'a>(&'a Map<String, Value>);

impl Fields for Stored<'_> {
    fn has(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }

    fn text(&self, key: &str) -> Option<&str> {
        self.0.get(key)?.as_str()
    }

    fn list(&self, key: &str, max: usize) -> Option<Vec<&str>> {
        let list = self.0.get(key)?.as_array()?;
        if list.len() > max {
            return None;
        }
        list.iter().map(Value::as_str).collect()
    }
}

/// The label of an element, if it has a whole and plain one.
pub fn read_label(e: &Element) -> Option<Label> {
    let map = e.extra.get(ROOT)?.as_object()?.get(OURS)?.as_object()?;
    Label::from_fields(&Stored(map))
}

/// What the devices and fitted boards of the drawing say about where they come from (SHAPE-111); deleted elements say nothing.
pub fn maker_marks(scene: &Scene) -> Vec<Mark> {
    let folder = |shape: &str| shape.split('/').next().unwrap_or_default().to_string();
    let mark = |e: &Element| match read_label(e)? {
        Label::Device(d) => Some(Mark { folder: folder(&d.device), origin: d.origin, maker: d.maker, url: d.maker_url }),
        Label::Slot(c) => c.board.map(|b| Mark { folder: folder(&b.board), origin: b.origin, maker: None, url: None }),
        _ => None,
    };
    scene.live().filter_map(mark).collect()
}

/// Puts `label` on the element, beside every key that is not Shale's. An element whose `customData` or `shale` is something else than an
/// object is left as it is: false.
pub fn write_label(e: &mut Element, label: &Label) -> bool {
    let root = e.extra.entry(ROOT).or_insert_with(|| json!({}));
    let Some(root) = root.as_object_mut() else { return false };
    let Some(map) = root.entry(OURS).or_insert_with(|| json!({})).as_object_mut() else { return false };
    for key in label::KEYS {
        map.remove(key);
    }
    for (key, field) in label.fields() {
        let value = match field {
            Field::Text(text) => Value::String(text),
            Field::List(texts) => json!(texts),
        };
        map.insert(key.to_string(), value);
    }
    true
}

/// What only this format knows of a device.
#[derive(Debug, Default, PartialEq)]
pub struct Parts {
    /// the device group
    pub group: String,
    /// the texts of the device, by their labels, with their elements
    pub texts: Vec<(TextLabel, String)>,
}

/// A drawing as a board. It is one page without a name.
#[derive(Debug, PartialEq)]
pub struct Reading {
    pub board: Board,
    /// for each device of the page, in its order
    pub parts: Vec<Parts>,
    /// elements and groups looked at
    pub steps: usize,
}

#[cfg(test)]
impl Reading {
    pub fn page(&self) -> &crate::shapes::board::Page {
        &self.board.pages[0]
    }
}

/// An element keeps at most this many of its groups, from the innermost: a made-up file cannot make the work long.
const MAX_GROUPS: usize = 64;

pub(super) fn groups(e: &Element) -> Vec<&str> {
    e.extra.get("groupIds").and_then(Value::as_array).map(|a| a.iter().take(MAX_GROUPS).filter_map(Value::as_str).collect()).unwrap_or_default()
}

/// The element the end of an arrow is bound to, in any of the three forms of a binding.
fn bound<'a>(e: &'a Element, end: &str) -> Option<&'a str> {
    e.extra.get(end)?.get("elementId")?.as_str()
}

struct Labelled<'a> {
    element: &'a Element,
    groups: Vec<&'a str>,
    label: Label,
}

fn handle(e: &Element) -> Handle {
    Handle::new(e.id.clone())
}

pub(super) fn area(e: &Element) -> Area {
    let r = e.bounds();
    Area { x: r.min.x, y: r.min.y, w: r.width(), h: r.height() }
}

struct Reader {
    builder: Builder,
    page: PageAt,
    parts: Vec<Parts>,
}

/// The bodies of the drawing with their device groups. Returns, for each device group, its device (or none when two bodies claim it).
fn bodies<'a>(labelled: &[Labelled<'a>], reader: &mut Reader) -> HashMap<&'a str, Option<DeviceAt>> {
    let with_parts: std::collections::HashSet<&str> = labelled.iter().filter(|l| !matches!(l.label, Label::Device(_))).flat_map(|l| l.groups.iter().copied()).collect();
    let device_group = |l: &Labelled<'a>| l.groups.iter().find(|g| with_parts.contains(**g)).or(l.groups.first()).copied();
    let mut claims: HashMap<&str, usize> = HashMap::new();
    for l in labelled.iter().filter(|l| matches!(l.label, Label::Device(_))) {
        reader.builder.count(l.groups.len());
        if let Some(g) = device_group(l) {
            *claims.entry(g).or_default() += 1;
        }
    }
    let mut of_group = HashMap::new();
    for l in labelled {
        let Label::Device(label) = &l.label else { continue };
        match device_group(l) {
            None => reader.builder.loose_body(reader.page, handle(l.element), Why::Alone, label),
            Some(g) if claims[g] > 1 => {
                of_group.insert(g, None);
                reader.builder.loose_body(reader.page, handle(l.element), Why::TwoDevices, label);
            }
            Some(g) => {
                if let Some(at) = reader.builder.device(reader.page, handle(l.element), area(l.element), label) {
                    of_group.insert(g, Some(at));
                    reader.parts.push(Parts { group: g.to_string(), texts: Vec::new() });
                }
            }
        }
    }
    of_group
}

/// The words a person sees on a text element, not broken into the lines of its box.
fn words(e: &Element) -> &str {
    e.extra.get("originalText").and_then(Value::as_str).or(e.text.as_deref()).unwrap_or_default()
}

/// Gives ports, slots and texts to their devices.
fn parts(labelled: &[Labelled], of_group: &HashMap<&str, Option<DeviceAt>>, reader: &mut Reader) {
    for l in labelled {
        if matches!(l.label, Label::Device(_)) {
            continue;
        }
        reader.builder.count(l.groups.len());
        let owner = match l.groups.iter().find_map(|g| of_group.get(g)) {
            Some(Some(device)) => Owner::One(*device),
            Some(None) => Owner::Two,
            None => Owner::None,
        };
        let e = l.element;
        match &l.label {
            Label::Port(label) => reader.builder.port(reader.page, owner, NewPort { handle: handle(e), area: area(e), label }),
            Label::Slot(label) => reader.builder.slot(reader.page, owner, NewSlot { handle: handle(e), area: area(e), label }),
            Label::Text(t) => match owner {
                Owner::One(device) => {
                    match t {
                        TextLabel::Name => reader.builder.name(device, words(e)),
                        TextLabel::Port { port, slot } => reader.builder.port_text(device, slot.clone(), port.clone(), words(e)),
                        TextLabel::Article | TextLabel::Run { .. } | TextLabel::Slot(_) | TextLabel::Picture | TextLabel::Mark => {}
                    }
                    reader.parts[device.index()].texts.push((t.clone(), e.id.clone()));
                }
                Owner::Two => reader.builder.loose(reader.page, handle(e), Why::TwoDevices),
                Owner::None => reader.builder.loose(reader.page, handle(e), Why::NoDevice),
            },
            Label::Device(_) => {}
        }
    }
}

pub fn read_board(scene: &Scene) -> Reading {
    let mut builder = Builder::default();
    let page = builder.page(Handle::new(String::new()), None);
    let mut reader = Reader { builder, page, parts: Vec::new() };
    let mut labelled = Vec::new();
    let mut arrows = Vec::new();
    for e in &scene.elements {
        reader.builder.count(1);
        // of two elements with one id (a made-up file) the first one is the element
        if e.is_deleted || !reader.builder.item(&handle(e)) {
            continue;
        }
        if e.kind == "arrow" {
            arrows.push(e);
        }
        if let Some(label) = read_label(e) {
            labelled.push(Labelled { element: e, groups: groups(e), label });
        }
    }
    let of_group = bodies(&labelled, &mut reader);
    parts(&labelled, &of_group, &mut reader);
    for arrow in arrows {
        let end = |name| bound(arrow, name).map(|id| Handle::new(id.to_string()));
        reader.builder.cable(page, handle(arrow), end("startBinding"), end("endBinding"));
    }
    let (board, steps) = reader.builder.finish();
    Reading { board, parts: reader.parts, steps }
}
