//! A board in memory that is a file of its own (SHAPE-101, tests only): the rules and the common set of tests run on it. Its handles
//! are numbers, so nothing can rely on the look of a format's ids.

use super::board::{seen, Area, Board, Builder, Handle, Link, NewPort, Owner};
use super::board_contract::{self, Rig};
use super::board_file::{Ask, BoardFile, Edit, Measure, PlacedShape, Point, Refused, Step};
use super::label::DeviceLabel;
use super::made_device::{apply, placed};
use super::update::{plan, FileDevice, Now, Plan};
use super::Origin;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Another number for every open file and every change.
fn next_stamp() -> u64 {
    static STAMP: AtomicU64 = AtomicU64::new(1);
    STAMP.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone, Debug, Default)]
struct State {
    pages: Vec<MemPage>,
    /// content a board does not know
    foreign: Vec<String>,
    next: u64,
}

#[derive(Clone, Debug)]
struct MemPage {
    name: Option<String>,
    devices: Vec<MemDevice>,
}

#[derive(Clone, Debug)]
struct MemDevice {
    handle: u64,
    /// its parts, as a format would read them
    file: FileDevice,
    at: Point,
    /// what is left of a label that cannot be read
    damaged: Option<String>,
    /// content beside the label that a board does not know
    note: Option<String>,
}

pub struct MemoryBoard {
    state: State,
    undo: Vec<State>,
    stamp: u64,
    refusal: Option<Refused>,
    /// how many devices the file holds
    room: usize,
    /// a format without a place for details
    no_details: bool,
}

impl MemoryBoard {
    fn of(state: State) -> MemoryBoard {
        MemoryBoard { state, undo: Vec::new(), stamp: next_stamp(), refusal: None, room: usize::MAX, no_details: false }
    }

    fn empty() -> MemoryBoard {
        let page = |name: Option<&str>| MemPage { name: name.map(String::from), devices: Vec::new() };
        MemoryBoard::of(State { pages: vec![page(None), page(Some("Second"))], ..State::default() })
    }

    fn changed(&mut self) {
        self.stamp = next_stamp();
    }

    fn read(&self) -> (Board, usize) {
        let mut builder = Builder::default();
        for (number, page) in self.state.pages.iter().enumerate() {
            let at = builder.page(Handle::new(number.to_string()), page.name.clone());
            for device in &page.devices {
                builder.count(1 + device.file.ports.len());
                let area = Area { x: device.at.x, y: device.at.y, w: 1.0, h: 1.0 };
                let found = match device.damaged {
                    Some(_) => None,
                    None => builder.device(at, Handle::new(device.handle.to_string()), area, &device.file.label),
                };
                for dot in device.file.ports.iter().filter_map(|p| p.dot.as_ref()) {
                    let owner = found.map_or(Owner::None, Owner::One);
                    builder.port(at, owner, NewPort { handle: Handle::new(format!("{}:{}", device.handle, dot.key)), area, label: &dot.label });
                }
                if let (Some(found), Some(name)) = (found, &device.file.name) {
                    builder.name(found, &name.text);
                }
            }
        }
        let (mut board, steps) = builder.finish();
        board.stamp = self.stamp;
        (board, steps)
    }

    fn number(&mut self) -> u64 {
        self.state.next += 1;
        self.state.next
    }

    fn device(&mut self, edit: &PlacedShape, at: Point) -> MemDevice {
        let origin = match &edit.origin {
            Origin::Addon(id) => id.clone(),
            Origin::Vault => "vault".into(),
        };
        let shape = &edit.drawn();
        let mut file = placed(shape, 1.0);
        let (details, object) = Link::keys(edit.link.as_ref());
        file.label = DeviceLabel { device: shape.id.clone(), article: edit.article.clone(), set: edit.version.clone(), origin: Some(origin), maker: edit.maker.clone(), maker_url: edit.maker_url.clone(), details, object };
        MemDevice { handle: self.number(), file, at, damaged: None, note: None }
    }

    fn find(&self, handle: &Handle) -> Option<(usize, usize)> {
        let pages = self.state.pages.iter().enumerate();
        let mut devices = pages.flat_map(|(p, page)| page.devices.iter().enumerate().map(move |(d, device)| (p, d, device)));
        devices.find(|(_, _, device)| device.damaged.is_none() && handle.raw() == device.handle.to_string()).map(|(p, d, _)| (p, d))
    }
}

/// One change a request of the panel makes to a device.
enum Set {
    Link(Link),
    Name(String),
}

/// Whether the request needs a file that keeps details.
fn needs_details(edit: &Edit) -> bool {
    match edit {
        Edit::SetDetails { .. } | Edit::SetName { .. } => true,
        Edit::Place { shape, .. } => shape.link.is_some(),
        Edit::Update { .. } => false,
    }
}

/// A change of the device at these places (page, device).
type Planned = ((usize, usize), Set);

impl MemoryBoard {
    /// The changes of the requests of the panel; a request for what is there already makes none.
    fn plan_sets(&self, edits: &[Edit]) -> Result<Vec<Planned>, Refused> {
        let mut planned = Vec::new();
        let mut asked = HashSet::new();
        for edit in edits {
            let (device, set) = match edit {
                Edit::SetDetails { device, link } => (device, Set::Link(link.clone())),
                Edit::SetName { device, name } => (device, Set::Name(seen(name).ok_or(Refused::NotStored(Ask::Details))?)),
                Edit::Place { .. } | Edit::Update { .. } => continue,
            };
            let found = self.find(device).ok_or(Refused::Gone)?;
            if !asked.insert((found, matches!(set, Set::Name(_)))) {
                return Err(Refused::Changed);
            }
            let file = &self.state.pages[found.0].devices[found.1].file;
            let there = match &set {
                Set::Link(link) => (file.label.details, file.label.object.clone()) == Link::keys(Some(link)),
                Set::Name(words) => file.name.as_ref().ok_or(Refused::Gone)?.text == *words,
            };
            if !there {
                planned.push((found, set));
            }
        }
        Ok(planned)
    }

    fn set(&mut self, ((page, device), set): ((usize, usize), Set)) {
        let file = &mut self.state.pages[page].devices[device].file;
        match set {
            Set::Link(link) => (file.label.details, file.label.object) = Link::keys(Some(&link)),
            Set::Name(words) => file.name.iter_mut().for_each(|n| n.text.clone_from(&words)),
        }
    }
}

impl BoardFile for MemoryBoard {
    fn board(&self) -> Rc<Board> {
        Rc::new(self.read().0)
    }

    fn stamp(&self) -> u64 {
        self.stamp
    }

    fn refuses(&self, ask: Ask) -> Option<Refused> {
        match ask {
            Ask::Devices => self.refusal,
            Ask::Details => self.refusal.or(self.no_details.then_some(Refused::NotStored(ask))),
        }
    }

    fn parts_of(&self, devices: &[Handle]) -> Vec<Option<FileDevice>> {
        devices.iter().map(|h| self.find(h).map(|(p, d)| self.state.pages[p].devices[d].file.clone())).collect()
    }

    fn apply_step(&mut self, step: &Step, measure: &Measure) -> Result<(), Refused> {
        if step.on != self.stamp {
            return Err(Refused::Changed);
        }
        if let Some(why) = self.refuses(Ask::Devices) {
            return Err(why);
        }
        if step.edits.iter().any(needs_details) {
            if let Some(why) = self.refuses(Ask::Details) {
                return Err(why);
            }
        }
        let mut places = Vec::with_capacity(step.edits.len());
        let sets = self.plan_sets(&step.edits)?;
        let mut updates: Vec<((usize, usize), Plan)> = Vec::new();
        for edit in &step.edits {
            match edit {
                Edit::Place { page, shape, at } => {
                    let number = page.raw().parse::<usize>().ok().filter(|n| *n < self.state.pages.len()).ok_or(Refused::Gone)?;
                    places.push((number, shape, *at));
                }
                Edit::SetDetails { .. } | Edit::SetName { .. } => {}
                Edit::Update { device, shape, choice } => {
                    let found = self.find(device).ok_or(Refused::Gone)?;
                    let file = &self.state.pages[found.0].devices[found.1].file;
                    let now = Now { shape: &shape.shape, version: &shape.version, maker: shape.maker.as_deref(), maker_url: shape.maker_url.as_deref(), measure };
                    let plan = plan(file, &now, *choice).map_err(|_| Refused::Changed)?;
                    if updates.iter().any(|u| u.0 == found) {
                        return Err(Refused::Changed);
                    }
                    if !plan.is_empty() {
                        updates.push((found, plan));
                    }
                }
            }
        }
        let held: usize = self.state.pages.iter().map(|p| p.devices.len()).sum();
        if held + places.len() > self.room {
            return Err(Refused::Full);
        }
        if places.is_empty() && updates.is_empty() && sets.is_empty() {
            return Ok(());
        }
        self.undo.push(self.state.clone());
        for ((page, device), plan) in updates {
            let file = &mut self.state.pages[page].devices[device].file;
            *file = apply(file, &plan);
        }
        for set in sets {
            self.set(set);
        }
        for (page, shape, at) in places {
            let device = self.device(shape, at);
            self.state.pages[page].devices.push(device);
        }
        self.changed();
        Ok(())
    }
}

struct Memory;

impl Rig for Memory {
    type File = MemoryBoard;

    fn empty(&self) -> MemoryBoard {
        MemoryBoard::empty()
    }

    fn foreign(&self) -> MemoryBoard {
        let mut file = MemoryBoard::empty();
        file.state.foreign.push("foreign-content".into());
        file
    }

    fn refusing(&self) -> Vec<(MemoryBoard, Refused)> {
        [Refused::ReadOnly, Refused::Unreadable].map(|why| (MemoryBoard { refusal: Some(why), ..MemoryBoard::empty() }, why)).into()
    }

    fn nearly_full(&self) -> MemoryBoard {
        MemoryBoard { room: 1, ..MemoryBoard::empty() }
    }

    fn bytes(&self, file: &MemoryBoard) -> String {
        format!("{:?}", file.state)
    }

    fn holds(&self, file: &MemoryBoard, text: &str) -> bool {
        self.bytes(file).contains(text)
    }

    fn reopen(&self, file: &MemoryBoard) -> MemoryBoard {
        MemoryBoard::of(file.state.clone())
    }

    fn undo(&self, file: &mut MemoryBoard) {
        if let Some(state) = file.undo.pop() {
            file.state = state;
            file.changed();
        }
    }

    fn undo_depth(&self, file: &MemoryBoard) -> usize {
        file.undo.len()
    }

    fn change_by_hand(&self, file: &mut MemoryBoard) {
        file.undo.push(file.state.clone());
        for device in file.state.pages.iter_mut().flat_map(|p| &mut p.devices) {
            device.at.x += 7.0;
        }
        file.changed();
    }

    fn damage(&self, file: &mut MemoryBoard, device: &Handle) {
        let number: u64 = device.raw().parse().unwrap();
        let found = file.state.pages.iter_mut().flat_map(|p| &mut p.devices).find(|d| d.handle == number).unwrap();
        found.damaged = Some("damaged-but-kept".into());
        file.changed();
    }

    fn note(&self, file: &mut MemoryBoard, device: &Handle) {
        let number: u64 = device.raw().parse().unwrap();
        let found = file.state.pages.iter_mut().flat_map(|p| &mut p.devices).find(|d| d.handle == number).unwrap();
        found.note = Some("foreign-note".into());
        file.changed();
    }

    fn second_page(&self, file: &MemoryBoard) -> Option<Handle> {
        file.board().pages.get(1).map(|p| p.handle.clone())
    }

    fn measure(&self) -> Box<Measure<'static>> {
        Box::new(|text: &str, size: f32| text.chars().count() as f32 * size / 2.0)
    }

    fn work(&self, file: &MemoryBoard) -> usize {
        file.read().1
    }
}

// spec: SHAPE-099, SHAPE-101
#[test]
fn shape_101_the_board_in_memory_passes_the_common_set() {
    board_contract::check_format(&Memory);
}

// spec: SHAPE-099
#[test]
fn shape_099_a_file_without_a_place_for_details_refuses_what_needs_one() {
    let mut file = MemoryBoard { no_details: true, ..MemoryBoard::empty() };
    board_contract::check_not_stored(&Memory, &mut file);
}
