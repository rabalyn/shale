//! The devices, ports, slots and cables of a board as plain data (SHAPE-097), and [`Builder`], which puts a board together. A format
//! says what its file holds: which item is a device, which device a port belongs to, at which items a cable ends. The builder decides
//! what every format must decide alike: which of two equal ports counts, equal handles, which ends are ports, the order, the limits of
//! the texts a person sees and the count of the work.
//!
//! What a format calls an item is a [`Handle`]. It is compared and handed back: never looked into, shown, kept or sent. Everything that
//! leaves a board uses port ids and the two ends of a cable.

use super::label::{port_name, DeviceLabel, PortLabel, SlotLabel};
use super::{clean, Cables, Dir, Origin};
use crate::device_details::{DetailsId, ObjectUrl};
use crate::limits::MAX_SHAPE_LABEL;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

/// What the format calls an item. Only the format that made it reads it ([`Handle::raw`]); it has no way to be written out.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Handle(String);

impl Handle {
    pub fn new(raw: String) -> Handle {
        Handle(raw)
    }

    /// For the format that made the handle only.
    pub fn raw(&self) -> &str {
        &self.0
    }
}

/// A box on a page, y down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// The one name of a port.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PortId {
    /// the slot of a frame whose board has this port; none for a port of the device itself (SHAPE-068)
    pub slot: Option<String>,
    pub port: String,
}

/// Which shape a thing is a copy of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShapeRef {
    pub shape: String,
    pub article: Option<String>,
    /// the version of the set
    pub set: String,
    /// two sets may have the same id (SHAPE-002); none when the label does not say
    pub origin: Option<Origin>,
}

impl ShapeRef {
    fn new(shape: &str, article: &Option<String>, set: &str, origin: &Option<String>) -> ShapeRef {
        let origin = origin.as_ref().map(|o| if o == "vault" { Origin::Vault } else { Origin::Addon(o.clone()) });
        ShapeRef { shape: shape.to_string(), article: article.clone(), set: set.to_string(), origin }
    }
}

/// Where the details of a device are (SHAPE-083): kept in the vault, or an object of an inventory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Link {
    Details(DetailsId),
    Object(ObjectUrl),
}

impl Link {
    /// What a label says; the object is the home when both are there.
    fn of(label: &DeviceLabel) -> Option<Link> {
        label.object.clone().map(Link::Object).or_else(|| label.details.map(Link::Details))
    }

    /// The `details` and `object` of a label that says this.
    pub fn keys(link: Option<&Link>) -> (Option<DetailsId>, Option<ObjectUrl>) {
        match link {
            Some(Link::Details(id)) => (Some(*id), None),
            Some(Link::Object(url)) => (None, Some(url.clone())),
            None => (None, None),
        }
    }
}

/// All of a file.
#[derive(Debug, Default, PartialEq)]
pub struct Board {
    /// the state of the file it was read from; a step is planned on it (SHAPE-099)
    pub stamp: u64,
    /// in the order of the file
    pub pages: Vec<Page>,
}

#[derive(Debug, PartialEq)]
pub struct Page {
    pub handle: Handle,
    /// what a person sees, not an id: two pages may have the same
    pub name: Option<String>,
    /// in the order the format gave them: that of the file
    pub devices: Vec<Device>,
    pub cables: Vec<Cable>,
    pub loose: Vec<Loose>,
    /// the shape of every body, also of a loose one, in the order of the file
    pub shapes: Vec<ShapeRef>,
}

#[derive(Debug, PartialEq)]
pub struct Device {
    pub handle: Handle,
    pub area: Area,
    pub shape: ShapeRef,
    /// the text a person sees on the shape
    pub name: Option<String>,
    /// where its details are; none for a device without them
    pub link: Option<Link>,
    pub ports: Vec<BoardPort>,
    /// a port of a board names its slot, also when the slot has no cell here
    pub slots: Vec<BoardSlot>,
}

#[derive(Debug, PartialEq)]
pub struct BoardPort {
    pub handle: Handle,
    pub area: Area,
    pub id: PortId,
    /// the port's name (SHAPE-103): what a person wrote at it, else its full name
    pub label: Option<String>,
    /// the kind first, then the further modes
    pub kinds: Vec<String>,
    pub dir: Dir,
    pub cables: Cables,
    pub protocol: Option<String>,
    /// its object in an inventory
    pub object: Option<ObjectUrl>,
    /// false for a second port with the same slot and id in one device (a port was copied): the first one in the order of the file,
    /// which is the lower one in the drawing, stands for the port in the data
    pub counts: bool,
}

/// The cell of a slot of a frame.
#[derive(Debug, PartialEq)]
pub struct BoardSlot {
    pub handle: Handle,
    pub area: Area,
    pub slot: String,
    /// the name of the boards the slot takes
    pub takes: String,
    /// none for an empty slot
    pub board: Option<ShapeRef>,
    /// false for a second cell of the same slot in one device: the first one in the order of the file counts
    pub counts: bool,
}

/// One end of a cable.
#[derive(Clone, Debug, PartialEq)]
pub enum End {
    /// the port `devices[device].ports[port]` of the same page
    Port {
        device: usize,
        port: usize,
    },
    /// another item of the file
    Other(Handle),
    Free,
}

/// A connection with at least one end on a port of a device.
#[derive(Debug, PartialEq)]
pub struct Cable {
    pub handle: Handle,
    pub from: End,
    pub to: End,
}

/// Why a labelled item belongs to no device. It stays an ordinary item.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why {
    /// a body that nothing holds together with its parts
    Alone,
    /// a body that shares its parts with another body, and those parts
    TwoDevices,
    /// a port, a slot or a text without a body
    NoDevice,
}

#[derive(Debug, PartialEq)]
pub struct Loose {
    pub handle: Handle,
    pub why: Why,
}

/// A page of the board being built.
#[derive(Clone, Copy, Debug)]
pub struct PageAt(usize);

/// A device of the board being built.
#[derive(Clone, Copy, Debug)]
pub struct DeviceAt {
    page: usize,
    device: usize,
}

impl DeviceAt {
    /// Its place in the devices of its page.
    pub fn index(self) -> usize {
        self.device
    }
}

/// The device the format found for a part.
#[derive(Clone, Copy, Debug)]
pub enum Owner {
    One(DeviceAt),
    /// two devices claim the part
    Two,
    None,
}

pub struct NewPort<'a> {
    pub handle: Handle,
    pub area: Area,
    pub label: &'a PortLabel,
}

pub struct NewSlot<'a> {
    pub handle: Handle,
    pub area: Area,
    pub label: &'a SlotLabel,
}

/// What a handle is so far.
#[derive(Clone, Copy)]
enum Role {
    /// an item of a page that is nothing of a device
    Item,
    Taken,
    Port {
        at: DeviceAt,
        port: usize,
    },
}

struct Ends {
    page: usize,
    handle: Handle,
    from: Option<Handle>,
    to: Option<Handle>,
}

/// Puts a [`Board`] together. A handle is a device, a slot, a port or loose once: what comes again under it is left out.
#[derive(Default)]
pub struct Builder {
    board: Board,
    roles: HashMap<Handle, Role>,
    port_ids: HashSet<(usize, usize, PortId)>,
    slot_ids: HashSet<(usize, usize, String)>,
    port_texts: HashMap<(usize, usize, PortId), String>,
    cables: Vec<Ends>,
    steps: usize,
}

/// A text of a file as a person sees it: one plain line of at most [`MAX_SHAPE_LABEL`] characters. Every format compares names by it.
pub fn seen(text: &str) -> Option<String> {
    let text: String = clean(text).chars().take(MAX_SHAPE_LABEL).collect();
    (!text.is_empty()).then_some(text)
}

impl Builder {
    pub fn page(&mut self, handle: Handle, name: Option<String>) -> PageAt {
        let name = name.as_deref().and_then(seen);
        self.board.pages.push(Page { handle, name, devices: Vec::new(), cables: Vec::new(), loose: Vec::new(), shapes: Vec::new() });
        PageAt(self.board.pages.len() - 1)
    }

    /// Work the format did: items and whatever else it looked at.
    pub fn count(&mut self, steps: usize) {
        self.steps += steps;
    }

    /// An item of the file, of any kind: a cable can end at it. False when the handle is known already.
    pub fn item(&mut self, handle: &Handle) -> bool {
        match self.roles.entry(handle.clone()) {
            Entry::Occupied(_) => false,
            Entry::Vacant(free) => {
                free.insert(Role::Item);
                true
            }
        }
    }

    /// Takes the handle for a part of a board; false when it is one already.
    fn take(&mut self, handle: &Handle, role: Role) -> bool {
        if !matches!(self.roles.get(handle), None | Some(Role::Item)) {
            return false;
        }
        self.roles.insert(handle.clone(), role);
        true
    }

    pub fn device(&mut self, page: PageAt, handle: Handle, area: Area, label: &DeviceLabel) -> Option<DeviceAt> {
        if !self.take(&handle, Role::Taken) {
            return None;
        }
        let shape = ShapeRef::new(&label.device, &label.article, &label.set, &label.origin);
        self.board.pages[page.0].shapes.push(shape.clone());
        let devices = &mut self.board.pages[page.0].devices;
        devices.push(Device { handle, area, shape, name: None, link: Link::of(label), ports: Vec::new(), slots: Vec::new() });
        Some(DeviceAt { page: page.0, device: devices.len() - 1 })
    }

    pub fn loose(&mut self, page: PageAt, handle: Handle, why: Why) {
        if self.take(&handle, Role::Taken) {
            self.board.pages[page.0].loose.push(Loose { handle, why });
        }
    }

    /// A body that is no device; its shape still lies on the page.
    pub fn loose_body(&mut self, page: PageAt, handle: Handle, why: Why, label: &DeviceLabel) {
        if self.take(&handle, Role::Taken) {
            let shape = ShapeRef::new(&label.device, &label.article, &label.set, &label.origin);
            self.board.pages[page.0].shapes.push(shape);
            self.board.pages[page.0].loose.push(Loose { handle, why });
        }
    }

    /// The device of a part, or the part is loose.
    fn owner(&mut self, page: PageAt, owner: Owner, handle: &Handle) -> Option<DeviceAt> {
        let why = match owner {
            Owner::One(at) => return Some(at),
            Owner::Two => Why::TwoDevices,
            Owner::None => Why::NoDevice,
        };
        self.loose(page, handle.clone(), why);
        None
    }

    pub fn port(&mut self, page: PageAt, owner: Owner, new: NewPort) {
        let Some(at) = self.owner(page, owner, &new.handle) else { return };
        let next = self.board.pages[at.page].devices[at.device].ports.len();
        if !self.take(&new.handle, Role::Port { at, port: next }) {
            return;
        }
        let label = new.label;
        let id = PortId { slot: label.slot.clone(), port: label.port.clone() };
        let counts = self.port_ids.insert((at.page, at.device, id.clone()));
        let port = BoardPort { handle: new.handle, area: new.area, id, label: label.label.clone(), kinds: label.kinds.clone(), dir: label.dir, cables: label.cables, protocol: label.protocol.clone(), object: label.object.clone(), counts };
        self.board.pages[at.page].devices[at.device].ports.push(port);
    }

    pub fn slot(&mut self, page: PageAt, owner: Owner, new: NewSlot) {
        let Some(at) = self.owner(page, owner, &new.handle) else { return };
        if !self.take(&new.handle, Role::Taken) {
            return;
        }
        let label = new.label;
        let counts = self.slot_ids.insert((at.page, at.device, label.slot.clone()));
        let board = label.board.as_ref().map(|b| ShapeRef::new(&b.board, &b.article, &b.set, &b.origin));
        let slot = BoardSlot { handle: new.handle, area: new.area, slot: label.slot.clone(), takes: label.takes.clone(), board, counts };
        self.board.pages[at.page].devices[at.device].slots.push(slot);
    }

    /// The name on a device; the first one with something to see counts.
    pub fn name(&mut self, at: DeviceAt, text: &str) {
        let name = &mut self.board.pages[at.page].devices[at.device].name;
        if name.is_none() {
            *name = seen(text);
        }
    }

    /// The text at the ports with this id; the first one with something to see counts.
    pub fn port_text(&mut self, at: DeviceAt, slot: Option<String>, port: String, text: &str) {
        // whole, so it can be told from the text Shale put there; the name is cut
        let text = clean(text);
        if !text.is_empty() {
            self.port_texts.entry((at.page, at.device, PortId { slot, port })).or_insert(text);
        }
    }

    /// A connection between two items, or from or to nothing. It is a cable when one end is a port of its page.
    pub fn cable(&mut self, page: PageAt, handle: Handle, from: Option<Handle>, to: Option<Handle>) {
        self.steps += 1;
        self.cables.push(Ends { page: page.0, handle, from, to });
    }

    fn end(&self, page: usize, item: Option<Handle>) -> End {
        let Some(item) = item else { return End::Free };
        match self.roles.get(&item) {
            Some(&Role::Port { at, port }) if at.page == page => End::Port { device: at.device, port },
            Some(_) => End::Other(item),
            None => End::Free,
        }
    }

    /// The board, and the work it took.
    pub fn finish(mut self) -> (Board, usize) {
        for ends in std::mem::take(&mut self.cables) {
            let (from, to) = (self.end(ends.page, ends.from), self.end(ends.page, ends.to));
            if matches!(from, End::Port { .. }) || matches!(to, End::Port { .. }) {
                self.board.pages[ends.page].cables.push(Cable { handle: ends.handle, from, to });
            }
        }
        for (p, page) in self.board.pages.iter_mut().enumerate() {
            for (d, device) in page.devices.iter_mut().enumerate() {
                for port in &mut device.ports {
                    let at = self.port_texts.get(&(p, d, port.id.clone())).map_or("", String::as_str);
                    port.label = seen(port_name(port.label.as_deref(), &port.kinds, at));
                }
            }
        }
        (self.board, self.steps)
    }
}
