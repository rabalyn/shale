//! A device of a file takes over its shape as it is now (SHAPE-017, SHAPE-114 to SHAPE-118): plain data of the device, the shape and
//! a text measure go in, a [`Plan`] comes out. Nothing is written here and no format, view or add-on is known: the caller names each
//! part by a key of its own, finds the shape and carries the plan out.
//!
//! What a person may have made stays: only what is as Shale placed it, also in an earlier version, is replaced. The work is done in
//! the units of the shape (file points divided by the scale, from the top left of the body) and grows with the parts of one device.
//! `places` puts the ports and texts, `picture` the picture and the mark.

mod picture;
mod places;

use super::board::Area;
use super::label::{DeviceLabel, PortLabel, TextLabel};
use super::look::SMALL_SIZE;
use super::scale::{scale_of, Scale};
use super::{Shape, Side};
use crate::limits::MAX_SHAPE_PORTS;
use picture::{corners, picture_changes, picture_covered, with_picture_room};
use places::{draft_clear, Draft, Index, Old};

/// Two places or sizes that differ by less, in file points, are the same.
const SAME_PLACE: f32 = 0.5;
/// A device with more parts than twice what a shape can have is left alone: a made-up file cannot make the work long.
const MOST_PARTS: usize = 2 * MAX_SHAPE_PORTS;
/// As far out as a canvas looks at anything (DRAW-047); a plan that would put something farther is refused.
const REACH: f32 = 1.0e7;

/// A text of the file: its box, what it says and its font size.
#[derive(Clone, Debug)]
pub struct FileText {
    pub key: usize,
    pub area: Area,
    pub text: String,
    pub size: f32,
}

#[derive(Clone, Debug)]
pub struct FileDot {
    pub key: usize,
    pub area: Area,
    pub label: PortLabel,
    /// a connection is tied to it
    pub cabled: bool,
}

/// The parts of one port; either may be missing when a person deleted it.
#[derive(Clone, Debug)]
pub struct FilePort {
    pub id: String,
    pub dot: Option<FileDot>,
    pub text: Option<FileText>,
}

/// The heading of a run and its line, by the first port of the run.
#[derive(Clone, Debug)]
pub struct FileHeading {
    pub port: String,
    pub text: Option<FileText>,
    pub line: Option<(usize, Area)>,
    /// something of the file is tied to its text or line: they are never removed
    pub bound: bool,
}

/// One stroke of a picture or a mark, in file points.
#[derive(Clone, Debug, PartialEq)]
pub enum Form {
    Rect(Area),
    Ellipse(Area),
    Line(Vec<[f32; 2]>),
}

/// How a stroke looks.
#[derive(Clone, Debug, PartialEq)]
pub struct Ink {
    pub stroke: String,
    pub fill: String,
    pub width: f32,
    pub style: String,
}

#[derive(Clone, Debug)]
pub struct FileStroke {
    pub key: usize,
    pub form: Form,
    pub ink: Ink,
    /// something of the file is tied to it: a connection, a text
    pub bound: bool,
}

/// What a file holds of one device. Ports of boards in slots are among `others`: an update leaves them.
#[derive(Clone, Debug)]
pub struct FileDevice {
    /// where the places of this data are told from, on the page
    pub at: [f64; 2],
    pub body: Area,
    pub label: DeviceLabel,
    /// the fill colour of the body
    pub fill: String,
    /// the person has locked the device; an update only passes this on
    pub locked: bool,
    /// a part is turned
    pub turned: bool,
    /// a part has a label of Shale that is not whole
    pub damaged: bool,
    pub name: Option<FileText>,
    pub article: Option<FileText>,
    pub ports: Vec<FilePort>,
    pub headings: Vec<FileHeading>,
    pub picture: Vec<FileStroke>,
    pub mark: Vec<FileStroke>,
    /// everything else in the group: what a person added
    pub others: Vec<Area>,
    /// the box of the frame the device is in
    pub frame: Option<Area>,
}

/// Why a device stays as it is, whatever its shape says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stays {
    Damaged,
    Turned,
    NoScale,
    /// more parts than a device of a shape has
    TooMany,
    /// a place of the device, or one the plan would give, is no number or out of reach
    OutOfReach,
}

/// One change of the file, all places in file points. A new part has no key; the format gives it its id.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// move or size a dot or a line
    Put {
        key: usize,
        area: Area,
    },
    Text {
        key: usize,
        text: String,
        area: Area,
    },
    Relabel {
        key: usize,
        label: PortLabel,
    },
    Draw {
        key: usize,
        form: Form,
    },
    Remove {
        key: usize,
    },
    AddDot {
        area: Area,
        label: PortLabel,
    },
    AddText {
        part: TextLabel,
        text: String,
        area: Area,
        size: f32,
        side: Side,
    },
    AddLine {
        part: TextLabel,
        from: [f32; 2],
        to: [f32; 2],
    },
    /// a stroke of the picture or the mark; without `ink` in the outline colour of the body, as on insert
    AddStroke {
        part: TextLabel,
        form: Form,
        ink: Option<Ink>,
    },
}

/// What a person is told, as data. Ports are named by their names.
#[derive(Clone, Debug, PartialEq)]
pub enum Difference {
    PortGone(String),
    PortRenamed {
        from: String,
        to: String,
    },
    /// how many ports move, and how many of them have a cable: it follows, and a straight one may be slanted after
    PortsMoved {
        moved: usize,
        cabled: usize,
    },
    PortData(String),
    /// a text a person wrote stays although the shape says something else
    TextKept(String),
    Headings,
    Tint,
    Mark,
    /// the maker of the library is noted in the label: what the label names (`None` when it has no note), what the library names
    /// (empty for nobody) and its address; `only` when nothing else of the device changes
    Maker {
        from: Option<String>,
        to: String,
        url: Option<String>,
        only: bool,
    },
    PictureChanged,
    PictureKept,
    /// the shape's picture has no room: the old one stays
    PictureNoRoom,
    /// ports or texts now lie over the picture that stays
    PictureCovered,
    /// a text of a port could not be kept clear of the other texts, the dots and the outline; the port by its name
    Crowded(String),
    /// by how much the box grows: left, top, right, bottom
    Larger([f32; 4]),
    /// the items handed to [`new_touches`] that the box newly touches
    Touches(Vec<usize>),
    /// the box grows over the edge of its frame
    LeavesFrame,
}

/// What an update adds that cannot be told from something a person deleted: new, or deleted by hand.
#[derive(Clone, Debug, PartialEq)]
pub enum Back {
    Port(String),
    Picture,
    Mark,
}

/// What a person chose for one device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    pub picture: bool,
    /// add the ports the device does not have
    pub new_ports: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub body: Option<Area>,
    pub fill: Option<&'static str>,
    pub label: Option<DeviceLabel>,
    pub changes: Vec<Change>,
    pub differences: Vec<Difference>,
    pub comes_back: Vec<Back>,
    pub locked: bool,
}

impl Plan {
    /// Nothing would be written. A port that is gone is still named, but it is no change.
    pub fn is_empty(&self) -> bool {
        self.body.is_none() && self.fill.is_none() && self.label.is_none() && self.changes.is_empty()
    }
}

/// The shape as it is now.
pub struct Now<'a> {
    pub shape: &'a Shape,
    /// the version of its set
    pub version: &'a str,
    /// the maker the set names, empty when it names none, and its address (SHAPE-111); `None`: the caller names no maker and the
    /// label's stays
    pub maker: Option<&'a str>,
    pub maker_url: Option<&'a str>,
    pub measure: &'a dyn Fn(&str, f32) -> f32,
}

/// The box, the label of the body and what a person is told about them.
fn finish(mut d: Draft, now: &Now) -> Plan {
    let was = d.old.file.body;
    let body = d.page(Area { x: 0.0, y: 0.0, w: d.a.size[0], h: d.a.size[1] });
    if d.moved > 0 {
        d.plan.differences.push(Difference::PortsMoved { moved: d.moved, cabled: d.cabled });
    }
    if differs(body, was) {
        d.plan.body = Some(body);
        d.plan.differences.push(Difference::Larger([was.x - body.x, was.y - body.y, body.x + body.w - was.x - was.w, body.y + body.h - was.y - was.h]));
    }
    let label = &d.old.file.label;
    let (maker, maker_url) = match now.maker {
        Some(maker) => (Some(maker.to_string()), now.maker_url.map(str::to_string)),
        None => (label.maker.clone(), label.maker_url.clone()),
    };
    let other_maker = maker != label.maker || maker_url != label.maker_url;
    if other_maker {
        let only = d.plan.is_empty() && label.device == now.shape.id;
        d.plan.differences.push(Difference::Maker { from: label.maker.clone(), to: maker.clone().unwrap_or_default(), url: maker_url.clone(), only });
    }
    if !d.plan.is_empty() || label.device != now.shape.id || other_maker {
        let new = DeviceLabel { device: now.shape.id.clone(), set: now.version.to_string(), maker, maker_url, ..label.clone() };
        d.plan.label = Some(new).filter(|new| new != label);
    }
    d.plan
}

/// A box of the page before and after all the updates of one step; the same twice for what is not updated.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub was: Area,
    pub will: Area,
}

/// What the box of one device newly does to the others, each judged as it will be after the step, and to its frame.
pub fn new_touches(mine: Step, others: &[Step], frame: Option<Area>) -> Vec<Difference> {
    let mut found = Vec::new();
    let newly: Vec<usize> = (0..others.len()).filter(|&i| meets(mine.will, others[i].will) && !meets(mine.was, others[i].was)).collect();
    if !newly.is_empty() {
        found.push(Difference::Touches(newly));
    }
    if frame.is_some_and(|f| !holds(f, mine.will) && (holds(f, mine.was) || !holds(mine.was, mine.will))) {
        found.push(Difference::LeavesFrame);
    }
    found
}

/// What updating `file` to the shape of `now` would do, as chosen. What a larger box touches is asked of [`new_touches`] when the
/// plans of all chosen devices are made.
pub fn plan(file: &FileDevice, now: &Now, choice: Choice) -> Result<Plan, Stays> {
    let strokes = file.picture.len() + file.mark.len();
    if [file.ports.len(), file.headings.len(), file.others.len(), strokes].into_iter().any(|n| n > MOST_PARTS) {
        return Err(Stays::TooMany);
    }
    if !all_reached(file) {
        return Err(Stays::OutOfReach);
    }
    let by_id = Index { ports: file.ports.iter().map(|p| (p.id.as_str(), p)).collect(), headings: file.headings.iter().map(|h| (h.port.as_str(), h)).collect() };
    // two dots of one port id: which is the port cannot be told
    if file.damaged || by_id.ports.len() < file.ports.len() {
        return Err(Stays::Damaged);
    }
    if file.turned {
        return Err(Stays::Turned);
    }
    let s = scale(file).ok_or(Stays::NoScale)?.factor();
    let units = |v: f32| (v / s * 100.0).round() / 100.0;
    let old = Old { file, by_id: &by_id, s, w: units(file.body.w), h: units(file.body.h) };
    let mut d = if choice.picture { with_picture_room(old, now, choice) } else { draft_clear(old, now, choice, [old.w, old.h]) };
    if choice.picture {
        picture_changes(&mut d, now.shape);
    }
    picture_covered(&mut d);
    let done = finish(d, now);
    if !plan_reached(&done) {
        return Err(Stays::OutOfReach);
    }
    Ok(done)
}

/// The scale of a device of a file (SHAPE-114).
fn scale(file: &FileDevice) -> Option<Scale> {
    let dots: Vec<Area> = file.ports.iter().filter_map(|p| p.dot.as_ref().map(|d| d.area)).collect();
    let name = file.name.iter().map(|t| (t.size, super::NAME_SIZE));
    let texts = name.chain(file.ports.iter().filter_map(|p| p.text.as_ref()).map(|t| (t.size, SMALL_SIZE)));
    scale_of(file.body, &dots, &texts.collect::<Vec<_>>())
}

pub(super) fn centre(a: Area) -> [f32; 2] {
    [a.x + a.w / 2.0, a.y + a.h / 2.0]
}

pub(super) fn around([x, y]: [f32; 2], w: f32, h: f32) -> Area {
    Area { x: x - w / 2.0, y: y - h / 2.0, w, h }
}

pub(super) fn meets(a: Area, b: Area) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

pub(super) fn holds(a: Area, b: Area) -> bool {
    b.x >= a.x - SAME_PLACE && b.y >= a.y - SAME_PLACE && b.x + b.w <= a.x + a.w + SAME_PLACE && b.y + b.h <= a.y + a.h + SAME_PLACE
}

pub(super) fn differs(a: Area, b: Area) -> bool {
    [a.x - b.x, a.y - b.y, a.w - b.w, a.h - b.h].iter().any(|d| d.abs() > SAME_PLACE)
}

/// Whether a box says where it lies and how large it is, within reach (DRAW-047).
fn reached(a: Area) -> bool {
    [a.x, a.y, a.x + a.w, a.y + a.h].iter().all(|v| v.abs() <= REACH) && a.w >= 0.0 && a.h >= 0.0
}

fn all_reached(file: &FileDevice) -> bool {
    let texts = file.ports.iter().filter_map(|p| p.text.as_ref()).chain(file.headings.iter().filter_map(|h| h.text.as_ref()));
    let texts: Vec<&FileText> = texts.chain(&file.name).chain(&file.article).collect();
    let sized = texts.iter().all(|t| (0.0..=REACH).contains(&t.size));
    let areas = texts.iter().map(|t| t.area);
    let dots = file.ports.iter().filter_map(|p| p.dot.as_ref()).map(|d| d.area);
    let lines = file.headings.iter().filter_map(|h| h.line.map(|l| l.1));
    let drawn = file.picture.iter().chain(&file.mark).all(|s| form_reached(&s.form));
    sized && drawn && std::iter::once(file.body).chain(areas).chain(dots).chain(lines).chain(file.others.iter().copied()).all(reached)
}

/// Every corner by itself: a box around them would leave out one that is no number.
fn form_reached(form: &Form) -> bool {
    corners(form).iter().flatten().all(|v| v.abs() <= REACH)
}

fn plan_reached(plan: &Plan) -> bool {
    let drawn = plan.changes.iter().all(|c| match c {
        Change::Draw { form, .. } | Change::AddStroke { form, .. } => form_reached(form),
        _ => true,
    });
    let areas = plan.changes.iter().filter_map(|c| match c {
        Change::Put { area, .. } | Change::Text { area, .. } | Change::AddDot { area, .. } | Change::AddText { area, .. } => Some(*area),
        Change::AddLine { from, to, .. } => Some(Area { x: from[0], y: from[1], w: to[0] - from[0], h: to[1] - from[1] }),
        Change::Draw { .. } | Change::AddStroke { .. } | Change::Relabel { .. } | Change::Remove { .. } => None,
    });
    drawn && plan.body.into_iter().chain(areas).all(reached)
}
