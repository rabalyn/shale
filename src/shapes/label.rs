//! The labels of shapes: what Shale keeps with the parts of a device so that they are found again (SHAPE-050, SHAPE-065). The names of
//! the fields, their limits and checks are here, once for every format of a drawing (SHAPE-098); a format only says where it stores
//! the fields, and keeps the fields it does not know. A field is a key with a text or a list of texts.
//!
//! A label never names the id of an item: other programs give new ids. What is read is hostile: a label with a wrong type, a text with a
//! control or direction character, or a text or list over its limit is no label, and the item is an ordinary one (SHAPE-052).

use super::look::shale_text;
use super::{clean, Cables, Dir};
use crate::device_details::{DetailsId, ObjectUrl};
use crate::limits::{MAX_SHAPE_LABEL, MAX_SHAPE_PORT_LIST, MAX_SHAPE_TEXT};

/// The keys Shale writes; all of them are taken away before a label is written. `details` and `object`, the link of a device or port to
/// its details (SHAPE-083), are not among them: writing a label never removes one, also not a broken one.
pub const KEYS: [&str; 16] = ["device", "article", "set", "origin", "maker", "maker_url", "port", "kinds", "dir", "cables", "protocol", "part", "slot", "takes", "board", "label"];
/// The longest shape id and port id (as in the sets).
const MAX_DEVICE: usize = 320;
const MAX_PART: usize = 100;

/// The value of a field as it is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Field {
    Text(String),
    List(Vec<String>),
}

/// The fields of one item as a format stores them. A field of any other type is there ([`Fields::has`]) and is neither.
pub trait Fields {
    fn has(&self, key: &str) -> bool;
    /// the value of `key`, when it is a text
    fn text(&self, key: &str) -> Option<&str>;
    /// the value of `key`, when it is a list of at most `max` texts
    fn list(&self, key: &str, max: usize) -> Option<Vec<&str>>;
}

/// The label of the body of a device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceLabel {
    /// the shape id
    pub device: String,
    pub article: Option<String>,
    /// the version of the set
    pub set: String,
    /// where the set comes from: an add-on's id, or "vault" (two sets may have the same id, SHAPE-002)
    pub origin: Option<String>,
    /// the maker the set named when the device was placed, and its address (SHAPE-111); an empty maker says the set
    /// names none; a broken one is none, the label stays
    pub maker: Option<String>,
    pub maker_url: Option<String>,
    /// the id of its details in the vault (SHAPE-083); a broken one is none, the label stays
    pub details: Option<DetailsId>,
    /// its object in an inventory, the home of the details when both are there; a broken one is none, the label stays
    pub object: Option<ObjectUrl>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortLabel {
    pub port: String,
    /// its full name, whatever text stands beside it (SHAPE-103); none in a file without the key
    pub label: Option<String>,
    /// the kind first, then the further modes
    pub kinds: Vec<String>,
    pub dir: Dir,
    pub cables: Cables,
    pub protocol: Option<String>,
    /// the slot of a frame whose board has this port; none for a port of the device itself (SHAPE-068)
    pub slot: Option<String>,
    /// its object in an inventory; a broken one is none, the label stays
    pub object: Option<ObjectUrl>,
}

/// The board that sits in a slot. Its key is `board`, not `device`, so a cell is never taken for a body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardLabel {
    /// the shape id
    pub board: String,
    pub article: Option<String>,
    /// the version of the set
    pub set: String,
    pub origin: Option<String>,
}

/// The label of the cell of a slot of a frame (SHAPE-068).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotLabel {
    pub slot: String,
    /// the name of the boards the slot takes
    pub takes: String,
    /// none for an empty slot
    pub board: Option<BoardLabel>,
}

/// Which text or stroke of a device an element is, so a replacement can later keep the person's own name (SHAPE-056).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextLabel {
    Name,
    Article,
    /// the text of the port with this id, of the board in `slot`
    Port {
        port: String,
        slot: Option<String>,
    },
    /// the heading of a run of alike ports and its line (SHAPE-102); `port` is the first port of the run
    Run {
        port: String,
        slot: Option<String>,
    },
    /// the name of the cell of this slot
    Slot(String),
    /// a stroke of the picture of the device (SHAPE-110), no text
    Picture,
    /// a stroke of the mark of its place in the signal way
    Mark,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Label {
    Device(DeviceLabel),
    Port(PortLabel),
    Text(TextLabel),
    Slot(SlotLabel),
}

/// The name of a port (SHAPE-103), where `full` is what its label keeps and `at` the text that stands at it: what a person wrote
/// there, when that is something else than what Shale put there; else the full name; else, in a label without it, the text as it stands.
pub fn port_name<'a>(full: Option<&'a str>, kinds: &[String], at: &'a str) -> &'a str {
    match full {
        Some(full) if at.is_empty() || shale_text(full, kinds, at) => full,
        _ => at,
    }
}

fn dir_word(d: Dir) -> &'static str {
    match d {
        Dir::In => "in",
        Dir::Out => "out",
        Dir::Both => "both",
    }
}

/// A plain text of 1 to `max` characters that needs no cleaning.
fn plain(s: &str, max: usize) -> Option<String> {
    // the length in bytes bounds the work of the checks below
    (!s.is_empty() && s.len() <= max * 4 && s.chars().count() <= max && clean(s) == s).then(|| s.to_string())
}

fn text(map: &dyn Fields, key: &str, max: usize) -> Option<String> {
    plain(map.text(key)?, max)
}

fn object(map: &dyn Fields) -> Option<ObjectUrl> {
    map.text("object").and_then(ObjectUrl::parse)
}

/// The maker of a label: empty is kept, it says that the library names nobody (SHAPE-111).
fn maker(map: &dyn Fields) -> Option<String> {
    match map.text("maker") {
        Some("") => Some(String::new()),
        _ => text(map, "maker", MAX_SHAPE_LABEL),
    }
}

/// An optional text: `None` when the key is there and is not a plain text.
fn optional(map: &dyn Fields, key: &str, max: usize) -> Option<Option<String>> {
    if map.has(key) {
        text(map, key, max).map(Some)
    } else {
        Some(None)
    }
}

fn port_id(map: &dyn Fields, key: &str) -> Option<String> {
    text(map, key, MAX_PART).filter(|s| s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_'))
}

/// An optional slot id: `None` when the key is there and is not one.
fn optional_slot(map: &dyn Fields) -> Option<Option<String>> {
    if map.has("slot") {
        port_id(map, "slot").map(Some)
    } else {
        Some(None)
    }
}

fn port(map: &dyn Fields) -> Option<PortLabel> {
    let list = map.list("kinds", MAX_SHAPE_PORT_LIST + 1)?;
    if list.is_empty() {
        return None;
    }
    let kinds = list.into_iter().map(|k| plain(k, MAX_PART)).collect::<Option<Vec<_>>>()?;
    let dir = match map.text("dir")? {
        "in" => Dir::In,
        "out" => Dir::Out,
        "both" => Dir::Both,
        _ => return None,
    };
    let cables = match map.text("cables")? {
        "one" => Cables::One,
        "several" => Cables::Several,
        _ => return None,
    };
    Some(PortLabel { port: port_id(map, "port")?, label: optional(map, "label", MAX_SHAPE_LABEL)?, kinds, dir, cables, protocol: optional(map, "protocol", MAX_SHAPE_LABEL)?, slot: optional_slot(map)?, object: object(map) })
}

fn text_label(map: &dyn Fields) -> Option<TextLabel> {
    match map.text("part")? {
        "name" => Some(TextLabel::Name),
        "article" => Some(TextLabel::Article),
        "port" => Some(TextLabel::Port { port: port_id(map, "port")?, slot: optional_slot(map)? }),
        "run" => Some(TextLabel::Run { port: port_id(map, "port")?, slot: optional_slot(map)? }),
        "slot-name" => Some(TextLabel::Slot(port_id(map, "slot")?)),
        "picture" => Some(TextLabel::Picture),
        "mark" => Some(TextLabel::Mark),
        _ => None,
    }
}

fn cell(map: &dyn Fields) -> Option<SlotLabel> {
    let board = if map.has("board") {
        Some(BoardLabel { board: text(map, "board", MAX_DEVICE)?, article: optional(map, "article", MAX_SHAPE_LABEL)?, set: text(map, "set", MAX_SHAPE_LABEL)?, origin: optional(map, "origin", MAX_PART)? })
    } else if ["article", "set", "origin"].iter().any(|k| map.has(k)) {
        // what only a board has, without one, is broken
        return None;
    } else {
        None
    };
    Some(SlotLabel { slot: port_id(map, "slot")?, takes: text(map, "takes", MAX_PART)?, board })
}

fn device(map: &dyn Fields) -> Option<DeviceLabel> {
    Some(DeviceLabel {
        device: text(map, "device", MAX_DEVICE)?,
        article: optional(map, "article", MAX_SHAPE_LABEL)?,
        set: text(map, "set", MAX_SHAPE_LABEL)?,
        origin: optional(map, "origin", MAX_PART)?,
        maker: maker(map),
        maker_url: text(map, "maker_url", MAX_SHAPE_TEXT),
        details: map.text("details").and_then(DetailsId::parse),
        object: object(map),
    })
}

impl Label {
    /// The label the fields of an item make, if they are a whole and plain one.
    pub fn from_fields(map: &dyn Fields) -> Option<Label> {
        if map.has("part") {
            if map.text("part") == Some("slot") {
                return cell(map).map(Label::Slot);
            }
            return text_label(map).map(Label::Text);
        }
        match (map.has("device"), map.has("port")) {
            (true, false) => device(map).map(Label::Device),
            (false, true) => port(map).map(Label::Port),
            _ => None,
        }
    }

    /// The fields of this label, in the order they are written.
    pub fn fields(&self) -> Vec<(&'static str, Field)> {
        let mut fields = Vec::new();
        let mut put = |key: &'static str, value: &str| fields.push((key, Field::Text(value.to_string())));
        match self {
            Label::Device(b) => {
                put("device", &b.device);
                b.article.iter().for_each(|a| put("article", a));
                put("set", &b.set);
                b.origin.iter().for_each(|o| put("origin", o));
                b.maker.iter().for_each(|m| put("maker", m));
                b.maker_url.iter().for_each(|u| put("maker_url", u));
                b.details.iter().for_each(|d| put("details", &d.as_hex()));
                b.object.iter().for_each(|o| put("object", o.as_str()));
            }
            Label::Port(p) => return port_fields(p),
            Label::Text(t) => match t {
                TextLabel::Name => put("part", "name"),
                TextLabel::Article => put("part", "article"),
                TextLabel::Picture => put("part", "picture"),
                TextLabel::Mark => put("part", "mark"),
                TextLabel::Port { port, slot } => {
                    put("part", "port");
                    put("port", port);
                    slot.iter().for_each(|s| put("slot", s));
                }
                TextLabel::Run { port, slot } => {
                    put("part", "run");
                    put("port", port);
                    slot.iter().for_each(|s| put("slot", s));
                }
                TextLabel::Slot(slot) => {
                    put("part", "slot-name");
                    put("slot", slot);
                }
            },
            Label::Slot(c) => {
                put("part", "slot");
                put("slot", &c.slot);
                put("takes", &c.takes);
                if let Some(b) = &c.board {
                    put("board", &b.board);
                    b.article.iter().for_each(|a| put("article", a));
                    put("set", &b.set);
                    b.origin.iter().for_each(|o| put("origin", o));
                }
            }
        }
        fields
    }
}

fn port_fields(p: &PortLabel) -> Vec<(&'static str, Field)> {
    let text = |value: &str| Field::Text(value.to_string());
    let mut fields = vec![("port", text(&p.port))];
    fields.extend(p.label.iter().map(|v| ("label", text(v))));
    fields.extend([("kinds", Field::List(p.kinds.clone())), ("dir", text(dir_word(p.dir)))]);
    fields.push(("cables", text(if p.cables == Cables::Several { "several" } else { "one" })));
    fields.extend(p.protocol.iter().map(|v| ("protocol", text(v))));
    fields.extend(p.slot.iter().map(|s| ("slot", text(s))));
    fields.extend(p.object.iter().map(|o| ("object", text(o.as_str()))));
    fields
}
