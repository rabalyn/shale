//! The ports, texts and headings of an updated device: which keep their places and which are laid out anew (SHAPE-117). No text the
//! plan writes comes to cover another text, a dot or the outline.

use super::picture::mark_changes;
use super::{around, centre, differs, holds, meets, Back, Change, Choice, Difference, FileDevice, FileDot, FileHeading, FilePort, FileText, Now, Plan};
use crate::shapes::board::Area;
use crate::shapes::label::{port_name, PortLabel, TextLabel};
use crate::shapes::look::{heading_text, look_at_least, shale_text, Heading, Label, Look, PortLook, PORT_SIZE, SMALL_SIZE};
use crate::shapes::model::Port;
use crate::shapes::{kind_name, Shape, Side};
use std::collections::{HashMap, HashSet};

/// How near the middle of a dot is to an edge it sits on, in the units of the shape.
const ON_EDGE: f32 = 1.0;
/// The room a kept dot of a gone port needs from a new one along the left and right, and along the top and bottom.
const APART: [f32; 2] = [24.0, 40.0];
/// The room between the texts of two ports side by side.
const BETWEEN: f32 = 4.0;
/// Boxes that overlap by no more than this, in the units of the shape, do not cover each other.
const TOUCH: f32 = 0.5;

/// The parts of the file found once: ports by their id, headings by their first port.
pub(super) struct Index<'a> {
    pub(super) ports: HashMap<&'a str, &'a FilePort>,
    pub(super) headings: HashMap<&'a str, &'a FileHeading>,
}

/// The device in the units of the shape.
#[derive(Clone, Copy)]
pub(super) struct Old<'a> {
    pub(super) file: &'a FileDevice,
    pub(super) by_id: &'a Index<'a>,
    pub(super) s: f32,
    pub(super) w: f32,
    pub(super) h: f32,
}

impl Old<'_> {
    pub(super) fn units(&self, a: Area) -> Area {
        let round = |v: f32| (v / self.s * 1000.0).round() / 1000.0;
        Area { x: round(a.x - self.file.body.x), y: round(a.y - self.file.body.y), w: round(a.w), h: round(a.h) }
    }

    fn dot(&self, id: &str) -> Option<Area> {
        let port = self.by_id.ports.get(id)?;
        port.dot.as_ref().map(|d| self.units(d.area))
    }

    /// The side a dot sits on; none for one that lies inside.
    fn side_of(&self, dot: Area) -> Option<Side> {
        let [x, y] = centre(dot);
        let near = |a: f32, b: f32| (a - b).abs() < ON_EDGE;
        [(near(x, 0.0), Side::Left), (near(x, self.w), Side::Right), (near(y, 0.0), Side::Top), (near(y, self.h), Side::Bottom)].into_iter().find_map(|(on, side)| on.then_some(side))
    }
}

fn index(side: Side) -> usize {
    match side {
        Side::Left => 0,
        Side::Right => 1,
        Side::Top => 2,
        Side::Bottom => 3,
    }
}

/// Whether `text` is one Shale put at a port with the full name `full`, in this or an earlier version: the name, the name with any
/// of its kinds in brackets, or its number in a run.
fn placed_text(full: &str, kinds: &[String], text: &str) -> bool {
    let bracket = text.strip_prefix(full).and_then(|r| r.strip_prefix(" (")).and_then(|r| r.strip_suffix(')'));
    let of_a_kind = |word: &str| kinds.iter().any(|k| kind_name(k) == word);
    shale_text(full, kinds, text) || bracket.is_some_and(|words| words.split('/').all(of_a_kind))
}

/// Whether the heading `text` is the one Shale put over the run of the port `label`.
fn placed_heading(label: &PortLabel, text: &str) -> bool {
    let (Some(full), Some(kind)) = (&label.label, label.kinds.first()) else { return false };
    let port =
        Port { id: label.port.clone(), kind: kind.clone(), dir: label.dir, side: Side::Left, label: full.clone(), modes: label.kinds[1..].to_vec(), works_with: Vec::new(), protocol: label.protocol.clone(), cables: label.cables, at: None };
    heading_text(&port).is_some_and(|h| h == text)
}

fn port_label(port: &Port) -> PortLabel {
    let kinds = std::iter::once(&port.kind).chain(&port.modes).cloned().collect();
    let label = (!port.label.is_empty()).then(|| port.label.clone());
    PortLabel { port: port.id.clone(), label, kinds, dir: port.dir, cables: port.cables, protocol: port.protocol.clone(), slot: None, object: None }
}

/// Which sides keep their dots where they are: no port is new on it, comes or goes to another side, and no heading of a run is
/// missing (SHAPE-117). A port whose dot a person deleted is left out.
fn sides_that_stay(old: &Old, shape: &Shape, new: &Look, how: &How) -> [bool; 4] {
    let choice = how.choice;
    let mut stays = [true; 4];
    for port in shape.ports.iter().filter(|p| p.at.is_none()) {
        match old.by_id.ports.get(port.id.as_str()).copied() {
            None => stays[index(port.side)] &= !choice.new_ports,
            Some(FilePort { dot: Some(dot), .. }) => {
                let was = old.side_of(old.units(dot.area));
                if was != Some(port.side) {
                    stays[index(port.side)] = false;
                    was.into_iter().for_each(|side| stays[index(side)] = false);
                }
            }
            Some(_) => {}
        }
    }
    for heading in &new.headings {
        let missing = !old.by_id.headings.contains_key(heading.port.as_str()) && !numbered(old, new, &heading.port);
        if missing && (choice.new_ports || old.by_id.ports.contains_key(heading.port.as_str())) {
            stays[index(heading.side)] = false;
        }
    }
    std::array::from_fn(|i| stays[i] && !how.force[i])
}

/// Whether the text at this port is already the one it has under a heading: the heading was there and was deleted.
fn numbered(old: &Old, new: &Look, port: &str) -> bool {
    let at = old.by_id.ports.get(port).and_then(|p| p.text.as_ref());
    let number = new.ports.iter().find(|p| p.id == port).map(|p| p.label.text.as_str());
    at.is_some_and(|t| number == Some(t.text.as_str()))
}

/// Where everything goes in a body of one size.
pub(super) struct Arranged {
    pub(super) look: Look,
    /// of the body, in the units of the shape
    pub(super) size: [f32; 2],
    /// sides laid out anew with their texts, because a text would have covered something
    force: [bool; 4],
    /// how far the top left corner moves left and up
    pub(super) shift: [f32; 2],
    stays: [bool; 4],
    /// the dot of each port that has one or gets one: its area
    dots: Vec<(String, Area)>,
}

impl Arranged {
    fn dot(&self, id: &str) -> Option<Area> {
        self.dots.iter().find(|d| d.0 == id).map(|d| d.1)
    }
}

/// A dot that keeps its place: it moves only when its own edge moves.
fn kept(old: &Old, dot: Area, size: [f32; 2], shift: [f32; 2]) -> Area {
    let [mut x, mut y] = centre(dot);
    match old.side_of(dot) {
        Some(Side::Left) => (x, y) = (0.0, y + shift[1]),
        Some(Side::Right) => (x, y) = (size[0], y + shift[1]),
        Some(Side::Top) => (x, y) = (x + shift[0], 0.0),
        Some(Side::Bottom) => (x, y) = (x + shift[0], size[1]),
        None => (x, y) = (x + shift[0], y + shift[1]),
    }
    around([x, y], dot.w, dot.h)
}

/// The sides of a body that growth goes away from: left when only the right has ports, up when only the bottom has.
fn grows_back(shape: &Shape) -> [bool; 2] {
    let has = |side| shape.ports.iter().any(|p| p.side == side);
    [has(Side::Right) && !has(Side::Left), has(Side::Bottom) && !has(Side::Top)]
}

/// The look, on sides laid out anew wide enough for the words a person wrote at a port.
fn look_for(old: &Old, now: &Now, how: &How, least: [f32; 2]) -> Look {
    let article = old.file.label.article.as_deref();
    let plain = look_at_least(now.shape, article, now.measure, least);
    if how.force == [false; 4] {
        return plain;
    }
    let mut wide: HashMap<&str, f32> = HashMap::new();
    for (port, place) in now.shape.ports.iter().zip(&plain.ports) {
        let Some(text) = old.by_id.ports.get(port.id.as_str()).and_then(|p| p.text.as_ref()) else { continue };
        let width = wide.entry(place.label.text.as_str()).or_insert(0.0);
        *width = width.max(text.area.w / old.s);
    }
    let measure = |text: &str, size: f32| (now.measure)(text, size).max(wide.get(text).copied().unwrap_or(0.0));
    look_at_least(now.shape, article, &measure, least)
}

fn arrange(old: &Old, now: &Now, how: &How, least: [f32; 2]) -> Arranged {
    let choice = how.choice;
    let look = look_for(old, now, how, least);
    let stays = sides_that_stay(old, now.shape, &look, how);
    // room that only a port would take which is not added: the box does not grow for it
    let without = !choice.new_ports && stays == [true; 4] && now.shape.ports.iter().any(|p| !old.by_id.ports.contains_key(p.id.as_str()));
    let size = if without { least } else { [look.width, look.height] };
    let back = grows_back(now.shape);
    let shift = [if back[0] { size[0] - old.w } else { 0.0 }, if back[1] { size[1] - old.h } else { 0.0 }];
    let mut dots = Vec::new();
    for (port, place) in now.shape.ports.iter().zip(&look.ports) {
        let file = old.by_id.ports.get(port.id.as_str());
        let area = match (file, old.dot(&port.id)) {
            (_, Some(dot)) if port.at.is_none() && stays[index(port.side)] => kept(old, dot, size, shift),
            (_, Some(dot)) => around([place.x, place.y], dot.w, dot.h),
            (None, None) if choice.new_ports => around([place.x, place.y], PORT_SIZE, PORT_SIZE),
            // not to be added, or its text is there and its dot is not: a person deleted it
            _ => continue,
        };
        dots.push((port.id.clone(), area));
    }
    Arranged { look, size, force: how.force, shift, stays, dots }
}

/// How wide the words at a port are, the wider of what the file has and what the look puts there, in the units of the shape.
fn text_width(old: &Old, look: &Look, id: &str) -> f32 {
    let file = old.by_id.ports.get(id).and_then(|p| p.text.as_ref()).map_or(0.0, |t| t.area.w / old.s);
    look.ports.iter().filter(|p| p.id == id).fold(file, |wide, p| wide.max(p.label.width))
}

/// The dots of the ports the shape no longer has: where they are, or after the last one of their side when a new one lies there.
fn place_gone(old: &Old, now: &Now, a: &mut Arranged) {
    let gone = old.file.ports.iter().filter(|f| now.shape.ports.iter().all(|p| p.id != f.id));
    // how much lower the name comes on a top laid out anew
    let lower = old.file.name.as_ref().map_or(0.0, |t| (a.look.name.y - old.units(t.area).y).max(0.0));
    for port in gone {
        let Some(dot) = old.dot(&port.id) else { continue };
        let side = old.side_of(dot);
        let mut area = kept(old, dot, a.size, a.shift);
        // the gone ports beside a name that would cover their words move down as far as it does
        if a.force[index(Side::Top)] && matches!(side, Some(Side::Left | Side::Right)) {
            area.y += lower;
        }
        if let Some(side) = side.filter(|&s| !a.stays[index(s)]) {
            let along = usize::from(matches!(side, Side::Top | Side::Bottom));
            let axis = |d: Area| centre(d)[1 - along];
            let on_side = |d: &Area| (centre(*d)[along] - centre(area)[along]).abs() < ON_EDGE;
            // along the top and bottom the texts lie side by side: the dots stand as far apart as half of each needs
            let apart = |id: &str| if along == 0 { APART[0] } else { APART[1].max((text_width(old, &a.look, &port.id) + text_width(old, &a.look, id)) / 2.0 + BETWEEN) };
            let taken: Vec<(f32, f32)> = a.dots.iter().filter(|d| on_side(&d.1)).map(|d| (axis(d.1), apart(&d.0))).collect();
            if taken.iter().any(|&(v, need)| (v - axis(area)).abs() < need) {
                let after = taken.iter().fold(axis(area), |m, &(v, need)| m.max(v + need));
                let mut c = centre(area);
                c[1 - along] = after;
                area = around(c, area.w, area.h);
            }
        }
        a.dots.push((port.id.clone(), area));
    }
}

/// The body in which the dots of gone ports that moved along their side still lie.
fn arrange_all(old: &Old, now: &Now, how: &How, least: [f32; 2]) -> Arranged {
    let mut a = arrange(old, now, how, least);
    place_gone(old, now, &mut a);
    // only a gone port's dot, moved along its side, can lie outside; one on the far edge of an axis is where that edge is.
    // The text of a gone port is centred on a dot at the top or bottom: the body holds its right half too.
    let size = a.size;
    let gone = |id: &str| now.shape.ports.iter().all(|p| p.id != id);
    let side = |id: &str| old.dot(id).and_then(|d| old.side_of(d));
    let upright = |id: &str| matches!(side(id), Some(Side::Top | Side::Bottom));
    let half_text = |id: &str| old.by_id.ports.get(id).and_then(|p| p.text.as_ref()).filter(|_| upright(id)).map_or(0.0, |t| t.area.w / old.s / 2.0);
    let moved = |along: usize| {
        let far = if along == 0 { Side::Right } else { Side::Bottom };
        a.dots.iter().filter(move |d| gone(&d.0) && side(&d.0) != Some(far))
    };
    let half = |id: &str, along: usize| if along == 0 { half_text(id) } else { 0.0 };
    let need = |along: usize| moved(along).map(|(id, d)| centre(*d)[along] + (APART[0] / 2.0 + PORT_SIZE).max(half(id, along))).fold(size[along], f32::max);
    let over = |along: usize| moved(along).any(|(id, d)| centre(*d)[along] + half(id, along) > size[along] + ON_EDGE);
    if !over(0) && !over(1) {
        return a;
    }
    // the ports along the top and bottom are centred, so a dot after them moves only half of what the body grows by in width
    let least = [if over(0) { 2.0 * need(0) - size[0] } else { size[0] }, if over(1) { need(1) } else { size[1] }];
    let mut grown = arrange(old, now, how, least);
    place_gone(old, now, &mut grown);
    grown
}

/// A text, a dot or another thing of the device, where it was and where it is after the plan.
pub(super) struct Item {
    pub(super) was: Option<Area>,
    pub(super) now: Area,
    text: bool,
    side: Option<Side>,
    /// of a port's own text
    port: Option<String>,
}

/// How one draft is made.
struct How {
    choice: Choice,
    force: [bool; 4],
    /// ports whose text keeps its words
    hold: HashSet<String>,
}

/// The plan as it is built, with every part's box in the new body, for the picture to keep clear of.
pub(super) struct Draft<'a> {
    pub(super) old: Old<'a>,
    pub(super) a: Arranged,
    pub(super) plan: Plan,
    pub(super) taken: Vec<Area>,
    pub(super) items: Vec<Item>,
    hold: HashSet<String>,
    choice: Choice,
    pub(super) moved: usize,
    pub(super) cabled: usize,
}

impl Draft<'_> {
    fn item(&mut self, was: Option<Area>, now: Area, text: bool, side: Option<Side>, port: Option<&str>) {
        self.items.push(Item { was, now, text, side, port: port.map(str::to_string) });
    }

    fn move_dot(&mut self, dot: &FileDot, to: Area) {
        self.taken.push(to);
        self.item(Some(self.old.units(dot.area)), to, false, None, None);
        let area = self.page(to);
        if differs(area, dot.area) {
            self.moved += 1;
            self.cabled += usize::from(dot.cabled);
            self.plan.changes.push(Change::Put { key: dot.key, area });
        }
    }

    /// A box of the new body in file points.
    pub(super) fn page(&self, u: Area) -> Area {
        let (body, s) = (self.old.file.body, self.old.s);
        Area { x: body.x + (u.x - self.a.shift[0]) * s, y: body.y + (u.y - self.a.shift[1]) * s, w: u.w * s, h: u.h * s }
    }

    /// A box that stays where it is on the page, in the new body.
    pub(super) fn fixed(&self, u: Area) -> Area {
        Area { x: u.x + self.a.shift[0], y: u.y + self.a.shift[1], ..u }
    }

    fn put_text(&mut self, file: &FileText, to: Area, text: &str, side: Option<Side>, port: Option<&str>) {
        self.taken.push(to);
        self.item(Some(self.old.units(file.area)), to, true, side, port);
        let area = self.page(to);
        if text != file.text || differs(area, file.area) {
            self.plan.changes.push(Change::Text { key: file.key, text: text.to_string(), area });
        }
    }

    fn add_text(&mut self, part: TextLabel, label: &Label, side: Side) {
        let u = Area { x: label.x, y: label.y, w: label.width, h: label.height };
        self.taken.push(u);
        self.item(None, u, true, Some(side), None);
        let area = self.page(u);
        self.plan.changes.push(Change::AddText { part, text: label.text.clone(), area, size: SMALL_SIZE * self.old.s, side });
    }
}

/// `was` with another width: the edge it is aligned to stays.
fn widened(was: Area, width: f32, side: Side) -> Area {
    let x = match side {
        Side::Left => was.x,
        Side::Right => was.x + was.w - width,
        _ => was.x + (was.w - width) / 2.0,
    };
    Area { x, w: width, ..was }
}

/// The text at a port that is in the shape: replaced when Shale put it there, moved as its dot moves.
fn port_text_change(d: &mut Draft, port: &Port, place: &PortLook, file: &FileText, label: Option<&PortLabel>) {
    let kinds = port_label(port).kinds;
    let placed = match label.and_then(|l| l.label.as_deref().map(|full| (full, &l.kinds))) {
        Some((full, old_kinds)) => placed_text(full, old_kinds, &file.text),
        None => placed_text(&port.label, &kinds, &file.text),
    };
    let held = placed && d.hold.contains(&port.id) && file.text != place.label.text;
    if held {
        d.plan.differences.push(Difference::TextKept(file.text.clone()));
    }
    let text = if placed && !held { place.label.text.as_str() } else { &file.text };
    let was = d.old.units(file.area);
    let (dot_was, dot_now) = (d.old.dot(&port.id), d.a.dot(&port.id));
    let anew = d.a.force[index(port.side)] || dot_was.is_some_and(|w| d.old.side_of(w).is_some_and(|s| s != port.side));
    let width = if text == file.text { was.w } else { place.label.width };
    let to = match (dot_was, dot_now) {
        (_, Some(now_dot)) if anew => {
            let [x, y] = centre(now_dot);
            let spot = Area { x: x + place.label.x - place.x, y: y + place.label.y - place.y, w: place.label.width, h: was.h };
            widened(spot, width, port.side)
        }
        (Some(was_dot), Some(now_dot)) => widened(Area { x: was.x + centre(now_dot)[0] - centre(was_dot)[0], y: was.y + centre(now_dot)[1] - centre(was_dot)[1], ..was }, width, port.side),
        _ => widened(d.fixed(was), width, port.side),
    };
    d.put_text(file, to, text, Some(port.side), Some(&port.id));
}

/// The label of a dot takes the data of the port as the shape has it; a text a person wrote stays beside it.
fn relabel(d: &mut Draft, port: &Port, key: usize, label: &PortLabel, at: &str) {
    // the link of the port is the person's, not the shape's
    let new = PortLabel { object: label.object.clone(), ..port_label(port) };
    if new == *label {
        return;
    }
    let full = label.label.as_deref();
    let kinds = if full.is_some() { &label.kinds } else { &new.kinds };
    let ours = at.is_empty() || placed_text(full.unwrap_or(&port.label), kinds, at);
    if full != Some(port.label.as_str()) {
        match full {
            _ if !ours => d.plan.differences.push(Difference::TextKept(at.to_string())),
            Some(from) => d.plan.differences.push(Difference::PortRenamed { from: from.to_string(), to: port.label.clone() }),
            None => {}
        }
    }
    if (PortLabel { label: label.label.clone(), ..new.clone() }) != *label {
        d.plan.differences.push(Difference::PortData(port.label.clone()));
    }
    d.plan.changes.push(Change::Relabel { key, label: new });
}

fn port_dot_change(d: &mut Draft, port: &Port, file: &FilePort) {
    let Some(dot) = &file.dot else { return };
    let Some(to) = d.a.dot(&port.id) else { return };
    relabel(d, port, dot.key, &dot.label, file.text.as_ref().map_or("", |t| t.text.as_str()));
    d.move_dot(dot, to);
}

fn port_changes(d: &mut Draft, shape: &Shape) {
    let places = d.a.look.ports.clone();
    for (port, place) in shape.ports.iter().zip(&places) {
        let Some(found) = d.old.by_id.ports.get(port.id.as_str()).copied() else {
            if !d.choice.new_ports {
                continue;
            }
            let to = around([place.x, place.y], PORT_SIZE, PORT_SIZE);
            d.taken.push(to);
            d.item(None, to, false, None, None);
            let area = d.page(to);
            d.plan.changes.push(Change::AddDot { area, label: port_label(port) });
            d.add_text(TextLabel::Port { port: port.id.clone(), slot: None }, &place.label, place.side);
            d.plan.comes_back.push(Back::Port(port.label.clone()));
            continue;
        };
        if let Some(text) = &found.text {
            port_text_change(d, port, place, text, found.dot.as_ref().map(|x| &x.label));
        }
        port_dot_change(d, port, found);
    }
}

/// A port the shape no longer has keeps its dot, its text and its label.
fn gone_changes(d: &mut Draft, shape: &Shape) {
    let file = d.old.file;
    for port in file.ports.iter().filter(|f| shape.ports.iter().all(|p| p.id != f.id)) {
        let at = port.text.as_ref().map_or("", |t| t.text.as_str());
        let full = port.dot.as_ref().and_then(|x| x.label.label.as_deref());
        let name = port.dot.as_ref().map_or(at, |x| port_name(full, &x.label.kinds, at));
        d.plan.differences.push(Difference::PortGone(name.to_string()));
        let mut moved_by = [d.a.shift[0], d.a.shift[1]];
        if let Some(dot) = &port.dot {
            let (was, Some(to)) = (d.old.units(dot.area), d.a.dot(&port.id)) else { continue };
            moved_by = [to.x - was.x, to.y - was.y];
            d.move_dot(dot, to);
        }
        if let Some(text) = &port.text {
            let was = d.old.units(text.area);
            let side = port.dot.as_ref().and_then(|dot| d.old.side_of(d.old.units(dot.area)));
            d.put_text(text, Area { x: was.x + moved_by[0], y: was.y + moved_by[1], ..was }, &text.text, side, Some(&port.id));
        }
    }
}

/// The heading of a run of the new look, over the one the file has.
fn heading_change(d: &mut Draft, heading: &Heading) {
    let part = TextLabel::Run { port: heading.port.clone(), slot: None };
    let [from, to] = heading.line;
    let Some(found) = d.old.by_id.headings.get(heading.port.as_str()).copied() else {
        let added = d.choice.new_ports || d.old.by_id.ports.contains_key(heading.port.as_str());
        if added && !d.a.stays[index(heading.side)] && !numbered(&d.old, &d.a.look, &heading.port) {
            d.add_text(part.clone(), &heading.label, heading.side);
            let line = d.page(Area { x: from[0], y: from[1], w: to[0] - from[0], h: 0.0 });
            d.taken.push(Area { x: from[0], y: from[1], w: to[0] - from[0], h: 1.0 });
            d.plan.changes.push(Change::AddLine { part, from: [line.x, line.y], to: [line.x + line.w, line.y] });
            d.plan.differences.push(Difference::Headings);
        }
        return;
    };
    let stays = d.a.stays[index(heading.side)];
    let by = match (d.old.dot(&heading.port), d.a.dot(&heading.port)) {
        (Some(was), Some(now)) => [now.x - was.x, now.y - was.y],
        _ => d.a.shift,
    };
    let label = d.old.by_id.ports.get(heading.port.as_str()).and_then(|p| p.dot.as_ref()).map(|x| &x.label);
    if let Some(text) = &found.text {
        let was = d.old.units(text.area);
        let new = if label.is_some_and(|l| placed_heading(l, &text.text)) { &heading.label.text } else { &text.text };
        let width = if *new == text.text { was.w } else { heading.label.width };
        let to = if stays { widened(Area { x: was.x + by[0], y: was.y + by[1], ..was }, width, heading.side) } else { Area { x: heading.label.x, y: heading.label.y, w: width, h: was.h } };
        d.put_text(text, to, new, Some(heading.side), None);
    }
    if let Some((key, area)) = found.line {
        let was = d.old.units(area);
        let to_line = if stays { Area { x: was.x + by[0], y: was.y + by[1], ..was } } else { Area { x: from[0], y: from[1], w: to[0] - from[0], h: was.h } };
        d.taken.push(Area { h: to_line.h.max(1.0), ..to_line });
        let page = d.page(to_line);
        if differs(page, area) {
            d.plan.changes.push(Change::Put { key, area: page });
        }
    }
}

/// A run that is gone takes its heading and line with it, when Shale's heading still stands there.
fn old_heading_changes(d: &mut Draft) {
    let file = d.old.file;
    for found in &file.headings {
        if d.a.look.headings.iter().any(|h| h.port == found.port) {
            continue;
        }
        let label = d.old.by_id.ports.get(found.port.as_str()).and_then(|p| p.dot.as_ref()).map(|x| &x.label);
        let ours = !found.bound && found.text.as_ref().is_some_and(|t| label.is_some_and(|l| placed_heading(l, &t.text)));
        if ours {
            let keys = found.text.iter().map(|t| t.key).chain(found.line.map(|l| l.0));
            d.plan.changes.extend(keys.map(|key| Change::Remove { key }));
            d.plan.differences.push(Difference::Headings);
        } else {
            let areas = found.text.iter().map(|t| t.area).chain(found.line.map(|l| l.1));
            let fixed: Vec<Area> = areas.map(|a| d.fixed(d.old.units(a))).collect();
            d.taken.extend(fixed);
        }
    }
}

/// The name and the article stay in the middle of the box, as far from it as they were; a top laid out anew takes its new height.
fn title_changes(d: &mut Draft) {
    let file = d.old.file;
    let new_y = [Some(d.a.look.name.y), d.a.look.article.as_ref().map(|a| a.y)];
    for (text, y) in [&file.name, &file.article].into_iter().zip(new_y) {
        let Some(text) = text else { continue };
        let was = d.old.units(text.area);
        let y = y.filter(|_| !d.a.stays[index(Side::Top)]).unwrap_or(was.y);
        let to = Area { x: was.x + (d.a.size[0] - d.old.w) / 2.0, y, ..was };
        d.put_text(text, to, &text.text, Some(Side::Top), None);
    }
}

/// Everything but the picture, in a body at least `least` large.
fn draft<'a>(old: Old<'a>, now: &Now, how: &How, least: [f32; 2]) -> Draft<'a> {
    let a = arrange_all(&old, now, how, least);
    let plan = Plan { locked: old.file.locked, ..Plan::default() };
    let mut d = Draft { old, a, plan, taken: Vec::new(), items: Vec::new(), hold: how.hold.clone(), choice: how.choice, moved: 0, cabled: 0 };
    for &other in &d.old.file.others {
        let was = d.old.units(other);
        let to = d.fixed(was);
        d.taken.push(to);
        d.item(Some(was), to, false, None, None);
    }
    port_changes(&mut d, now.shape);
    gone_changes(&mut d, now.shape);
    let headings = d.a.look.headings.clone();
    headings.iter().for_each(|h| heading_change(&mut d, h));
    old_heading_changes(&mut d);
    title_changes(&mut d);
    mark_changes(&mut d, now.shape);
    d
}

fn shrunk(a: Area) -> Area {
    Area { x: a.x + TOUCH, y: a.y + TOUCH, w: a.w - 2.0 * TOUCH, h: a.h - 2.0 * TOUCH }
}

fn overlap(a: Area, b: Area) -> bool {
    meets(shrunk(a), shrunk(b))
}

/// The texts that newly cover another text, a dot or a thing of the person's, or newly leave the body.
fn covering<'d>(d: &'d Draft) -> Vec<&'d Item> {
    let body = Area { x: 0.0, y: 0.0, w: d.a.size[0], h: d.a.size[1] };
    let body_was = Area { x: 0.0, y: 0.0, w: d.old.w, h: d.old.h };
    // what covered each other before stays excused only while the two move together: a side laid out anew makes room
    let by = |t: &Item, was: Area| [t.now.x - was.x, t.now.y - was.y];
    let together = |a: &Item, b: &Item| matches!((a.was, b.was), (Some(x), Some(y)) if overlap(x, y) && by(a, x).iter().zip(by(b, y)).all(|(p, q)| (p - q).abs() <= TOUCH));
    let bad = |i: usize, t: &Item| {
        let left = !holds(body, t.now) && t.was.is_none_or(|w| holds(body_was, w));
        let newly = |(j, o): (usize, &Item)| j != i && overlap(t.now, o.now) && !together(t, o);
        left || d.items.iter().enumerate().any(newly)
    };
    d.items.iter().enumerate().filter(|(i, t)| t.text && bad(*i, t)).map(|(_, t)| t).collect()
}

/// A port by its name (SHAPE-103): what a person wrote at it, else its full name, as the shape has it or, gone from it, the file.
fn name_of(old: &Old, shape: &Shape, id: &str) -> Option<String> {
    let found = old.by_id.ports.get(id);
    let at = found.and_then(|p| p.text.as_ref()).map_or("", |t| t.text.as_str());
    if let Some(port) = shape.ports.iter().find(|p| p.id == id) {
        return Some(port_name(Some(&port.label), &port_label(port).kinds, at).to_string());
    }
    let dot = found?.dot.as_ref();
    Some(dot.map_or(at, |x| port_name(x.label.label.as_deref(), &x.label.kinds, at)).to_string())
}

/// The draft in which no text covers anything: the sides it happens on are laid out anew, then all sides, then the words of the ports
/// stay; what still covers is said.
pub(super) fn draft_clear<'a>(old: Old<'a>, now: &Now, choice: Choice, least: [f32; 2]) -> Draft<'a> {
    let mut how = How { choice, force: [false; 4], hold: HashSet::new() };
    let mut d = draft(old, now, &how, least);
    for step in 0..3 {
        let bad = covering(&d);
        if bad.is_empty() {
            return d;
        }
        match step {
            0 => bad.iter().filter_map(|t| t.side).for_each(|side| how.force[index(side)] = true),
            1 => how.force = [true; 4],
            _ => how.hold.extend(bad.iter().filter_map(|t| t.port.clone())),
        }
        d = draft(old, now, &how, least);
    }
    let ids: Vec<String> = covering(&d).iter().filter_map(|t| t.port.clone()).collect();
    let names: Vec<String> = ids.iter().filter_map(|id| name_of(&d.old, now.shape, id)).collect();
    for name in names {
        d.plan.differences.push(Difference::Crowded(name));
    }
    d
}
