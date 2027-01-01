//! A device of a drawing takes over its shape (#1778, SHAPE-017): what the drawing holds of a device is read into the plain data of
//! [`crate::shapes::update`], and its plan is carried out on the elements. Which element is which is told by the labels and the groups,
//! as the board reads them; a matched element keeps its id, so cables, frames, groups and links hold (SHAPE-116). All devices of a step
//! are planned before the first one is changed, and the step is one undo step or nothing.
//!
//! The plan is made of places told from the corner of the body, so that it has its precision also far from the origin; a place or a
//! size is written only when it differs, and as a difference, so that what stays keeps its very numbers.

use super::board::{groups, read_label, write_label};
use super::*;
use crate::shapes::board::{Area, Handle};
use crate::shapes::board_file::{Edit, Measure, Refused};
use crate::shapes::label::{DeviceLabel, Label, TextLabel};
use crate::shapes::update::{plan, Change, Choice, FileDevice, FileDot, FileHeading, FilePort, FileStroke, FileText, Form, Ink, Now, Plan};
use std::collections::{HashMap, HashSet};

/// The font size of a text element that names none.
const FONT_SIZE: f64 = 20.0;
/// Places and sizes nearer than this are the same: the difference is rounding.
const SAME: f32 = 1e-3;

/// A device with the places of its elements in the scene.
pub(super) struct Held {
    body: usize,
    /// the last element of its group: new parts stand after it
    last: usize,
    pub(super) device: FileDevice,
    /// where the places of `device` are told from
    from: [f64; 2],
    /// the parts found so far, by port id
    ports: HashMap<String, usize>,
    headings: HashMap<String, usize>,
}

/// What a step does to one device.
pub(super) struct Planned {
    held: Held,
    plan: Plan,
}

/// How many elements the plans add.
pub(super) fn adds(planned: &[Planned]) -> usize {
    let adds = |c: &&Change| matches!(c, Change::AddDot { .. } | Change::AddText { .. } | Change::AddLine { .. } | Change::AddStroke { .. });
    planned.iter().map(|p| p.plan.changes.iter().filter(adds).count()).sum()
}

/// What elements of the drawing are tied to.
struct Ties<'a> {
    /// a connection ends on it
    cabled: HashSet<&'a str>,
    /// a connection or a text is tied to it
    bound: HashSet<&'a str>,
}

fn ties(scene: &Scene) -> Ties<'_> {
    let mut ties = Ties { cabled: HashSet::new(), bound: HashSet::new() };
    for e in scene.live() {
        for end in ["startBinding", "endBinding"] {
            if let Some(id) = e.extra.get(end).and_then(|b| b.get("elementId")).and_then(Value::as_str) {
                ties.cabled.insert(id);
                ties.bound.insert(id);
            }
        }
        if let Some(id) = e.extra.get("containerId").and_then(Value::as_str) {
            ties.bound.insert(id);
        }
        // a tie may be written on one of the two elements only
        let named = e.extra.get("boundElements").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        if !named.is_empty() {
            ties.bound.insert(&e.id);
        }
        ties.bound.extend(named.iter().filter_map(|b| b.get("id").and_then(Value::as_str)));
    }
    ties
}

/// The box of an element as x, y, width and height, in the numbers of the file.
fn span(e: &Element) -> [f64; 4] {
    if !e.is_linear() || e.points.is_empty() {
        return [e.x, e.y, e.width, e.height];
    }
    let (mut min, mut max) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for p in &e.points {
        for i in 0..2 {
            (min[i], max[i]) = (min[i].min(p[i]), max[i].max(p[i]));
        }
    }
    [e.x + min[0], e.y + min[1], max[0] - min[0], max[1] - min[1]]
}

/// The box of an element, told from `from`.
fn area(e: &Element, from: [f64; 2]) -> Area {
    let [x, y, w, h] = span(e);
    Area { x: (x - from[0]) as f32, y: (y - from[1]) as f32, w: w as f32, h: h as f32 }
}

fn points_from(e: &Element, from: [f64; 2]) -> Vec<[f32; 2]> {
    e.points.iter().map(|p| [(e.x - from[0] + p[0]) as f32, (e.y - from[1] + p[1]) as f32]).collect()
}

/// `to - was`, when they are not the same.
fn step(was: f32, to: f32) -> Option<f64> {
    ((to - was).abs() > SAME).then(|| f64::from(to) - f64::from(was))
}

pub(super) fn locked(e: &Element) -> bool {
    e.extra.get("locked").and_then(Value::as_bool).unwrap_or(false)
}

/// The plugin's `rawText`, when it says something: a plain drawing it exported has an empty one beside the words.
fn raw_text(e: &Element) -> Option<&str> {
    e.extra.get("rawText").and_then(Value::as_str).filter(|raw| !raw.is_empty())
}

/// The words of a text as they were typed, `rawText` first as `## Text Elements` is written from it: one that says something else
/// than what is shown (a link a person made of the text) is then no text of Shale's and stays (SHAPE-115).
fn words(e: &Element) -> &str {
    raw_text(e).or_else(|| e.extra.get("originalText").and_then(Value::as_str)).or(e.text.as_deref()).unwrap_or_default()
}

fn file_text(key: usize, e: &Element, from: [f64; 2]) -> FileText {
    FileText { key, area: area(e, from), text: words(e).to_string(), size: e.font_size.unwrap_or(FONT_SIZE) as f32 }
}

/// An element as a stroke of a picture or a mark, when it is of a kind Shale draws them with.
fn stroke(key: usize, e: &Element, from: [f64; 2], ties: &Ties) -> Option<FileStroke> {
    let form = match e.kind.as_str() {
        "rectangle" => Form::Rect(area(e, from)),
        "ellipse" => Form::Ellipse(area(e, from)),
        "line" => Form::Line(points_from(e, from)),
        _ => return None,
    };
    let ink = Ink { stroke: e.stroke_color.clone(), fill: e.background_color.clone(), width: e.stroke_width as f32, style: e.stroke_style.clone() };
    Some(FileStroke { key, form, ink, bound: ties.bound.contains(e.id.as_str()) })
}

impl Held {
    fn new(body: usize, e: &Element, label: DeviceLabel, frame: Option<Area>) -> Held {
        let device = FileDevice {
            at: [e.x, e.y],
            body: area(e, [e.x, e.y]),
            label,
            fill: e.background_color.clone(),
            locked: locked(e),
            turned: e.angle != 0.0,
            damaged: false,
            name: None,
            article: None,
            ports: Vec::new(),
            headings: Vec::new(),
            picture: Vec::new(),
            mark: Vec::new(),
            others: Vec::new(),
            frame,
        };
        Held { body, last: body, device, from: [e.x, e.y], ports: HashMap::new(), headings: HashMap::new() }
    }

    fn port(&mut self, id: &str) -> &mut FilePort {
        let ports = &mut self.device.ports;
        let at = *self.ports.entry(id.to_string()).or_insert_with(|| {
            ports.push(FilePort { id: id.to_string(), dot: None, text: None });
            ports.len() - 1
        });
        &mut ports[at]
    }

    fn heading(&mut self, port: &str) -> &mut FileHeading {
        let headings = &mut self.device.headings;
        let at = *self.headings.entry(port.to_string()).or_insert_with(|| {
            headings.push(FileHeading { port: port.to_string(), text: None, line: None, bound: false });
            headings.len() - 1
        });
        &mut headings[at]
    }

    /// Takes one element of the device's group. What has no place among the parts is what a person added.
    fn take(&mut self, key: usize, e: &Element, ties: &Ties) {
        self.last = self.last.max(key);
        let from = self.from;
        self.device.locked |= locked(e);
        let label = read_label(e);
        // a Shale map that is no whole label: which part this is cannot be told
        self.device.damaged |= label.is_none() && e.extra.get("customData").and_then(|c| c.get("shale")).is_some();
        let is_text = e.kind == "text" && e.extra.get("containerId").is_none_or(Value::is_null);
        let taken = match label {
            Some(Label::Port(l)) if l.slot.is_none() && e.kind != "text" => {
                let dot = FileDot { key, area: area(e, from), label: l.clone(), cabled: ties.cabled.contains(e.id.as_str()) };
                let port = self.port(&l.port);
                if port.dot.is_none() {
                    port.dot = Some(dot);
                } else {
                    // two dots of one port: the plan refuses the device
                    let second = FilePort { id: l.port.clone(), dot: Some(dot), text: None };
                    self.device.ports.push(second);
                }
                true
            }
            Some(Label::Text(part)) => self.take_text(key, e, part, is_text, ties),
            _ => false,
        };
        if taken {
            self.device.turned |= e.angle != 0.0;
        } else {
            self.device.others.push(area(e, from));
        }
    }

    fn take_text(&mut self, key: usize, e: &Element, part: TextLabel, is_text: bool, ties: &Ties) -> bool {
        let (bound, from) = (ties.bound.contains(e.id.as_str()), self.from);
        let second = match part {
            TextLabel::Name if is_text => self.device.name.replace(file_text(key, e, from)).is_some(),
            TextLabel::Article if is_text => self.device.article.replace(file_text(key, e, from)).is_some(),
            TextLabel::Port { port, slot: None } if is_text => self.port(&port).text.replace(file_text(key, e, from)).is_some(),
            TextLabel::Run { port, slot: None } if is_text => {
                let heading = self.heading(&port);
                heading.bound |= bound;
                heading.text.replace(file_text(key, e, from)).is_some()
            }
            TextLabel::Run { port, slot: None } if e.kind == "line" => {
                let heading = self.heading(&port);
                heading.bound |= bound;
                heading.line.replace((key, area(e, from))).is_some()
            }
            TextLabel::Picture => return stroke(key, e, from, ties).map(|s| self.device.picture.push(s)).is_some(),
            TextLabel::Mark => return stroke(key, e, from, ties).map(|s| self.device.mark.push(s)).is_some(),
            _ => return false,
        };
        self.device.damaged |= second;
        true
    }
}

/// Puts a box, told from `from`, on an element; a line keeps its shape and is stretched into it.
fn put(e: &mut Element, from: [f64; 2], to: Area) {
    let (was, now) = (area(e, from), span(e));
    let (dx, dy) = (step(was.x, to.x).unwrap_or(0.0), step(was.y, to.y).unwrap_or(0.0));
    let (w, h) = (step(was.w, to.w).map(|_| f64::from(to.w)), step(was.h, to.h).map(|_| f64::from(to.h)));
    if dx != 0.0 {
        e.x += dx;
    }
    if dy != 0.0 {
        e.y += dy;
    }
    if w.is_none() && h.is_none() {
        return;
    }
    if e.is_linear() && !e.points.is_empty() {
        let factor = |to: Option<f64>, old: f64| to.filter(|_| old > 0.0).map_or(1.0, |to| to / old);
        let k = [factor(w, now[2]), factor(h, now[3])];
        // the box of the points stays where the move has put it
        e.x += (now[0] - (e.x - dx)) * (1.0 - k[0]);
        e.y += (now[1] - (e.y - dy)) * (1.0 - k[1]);
        e.points = e.points.iter().map(|p| [p[0] * k[0], p[1] * k[1]]).collect();
    }
    e.width = w.unwrap_or(e.width);
    e.height = h.unwrap_or(e.height);
}

/// Gives a line these points, told from `from`; one that is only moved keeps its `points`.
fn draw(e: &mut Element, from: [f64; 2], points: &[[f32; 2]]) {
    let was = points_from(e, from);
    if let (Some(old), Some(new)) = (was.first(), points.first()) {
        let (dx, dy) = (new[0] - old[0], new[1] - old[1]);
        if was.len() == points.len() && was.iter().zip(points).all(|(o, n)| (n[0] - o[0] - dx).abs() <= SAME && (n[1] - o[1] - dy).abs() <= SAME) {
            e.x += step(old[0], new[0]).unwrap_or(0.0);
            e.y += step(old[1], new[1]).unwrap_or(0.0);
            return;
        }
    }
    let Some(&[x, y]) = points.first() else { return };
    (e.x, e.y) = (from[0] + f64::from(x), from[1] + f64::from(y));
    e.points = points.iter().map(|p| [f64::from(p[0] - x), f64::from(p[1] - y)]).collect();
    let [_, _, w, h] = span(e);
    (e.width, e.height) = (w, h);
}

fn set_text(e: &mut Element, from: [f64; 2], text: String, to: Area) {
    if words(e) != text {
        // else `## Text Elements` would keep the old words, and the plugin takes those
        if raw_text(e).is_some() {
            e.extra.insert("rawText".into(), json!(text));
        }
        e.extra.insert("originalText".into(), json!(text));
        e.text = Some(text);
    }
    put(e, from, to);
}

/// What new parts of a device take over from the parts that are there.
struct Look {
    groups: Value,
    frame: Value,
    locked: bool,
    opacity: f64,
    /// of the outline of the body
    ink: String,
    /// colour and font of the name
    text: Option<(String, Option<Value>)>,
}

impl Look {
    fn of(scene: &Scene, held: &Held) -> Look {
        let body = &scene.elements[held.body];
        let part = |key: &str| body.extra.get(key).cloned();
        let name = held.device.name.as_ref().map(|t| &scene.elements[t.key]);
        Look {
            groups: part("groupIds").unwrap_or_else(|| json!([])),
            frame: part("frameId").unwrap_or(Value::Null),
            locked: locked(body),
            opacity: body.opacity,
            ink: body.stroke_color.clone(),
            text: name.map(|e| (e.stroke_color.clone(), e.extra.get("fontFamily").cloned())),
        }
    }

    fn give(&self, e: &mut Element) {
        e.extra.insert("groupIds".into(), self.groups.clone());
        e.extra.insert("frameId".into(), self.frame.clone());
        if self.locked {
            e.extra.insert("locked".into(), json!(true));
        }
        e.opacity = self.opacity;
    }

    fn write(&self, e: &mut Element) {
        if let Some((colour, font)) = &self.text {
            e.stroke_color = colour.clone();
            if let Some(font) = font.clone().filter(|_| e.kind == "text") {
                e.extra.insert("fontFamily".into(), font);
            }
        }
    }
}

impl DrawingDoc {
    /// The devices of these handles with their elements, in one pass over the scene; none for a handle that is no device.
    pub(super) fn held_devices(&self, handles: &[Handle]) -> Vec<Option<Held>> {
        let reading = self.reading();
        let wanted: HashMap<&str, usize> = handles.iter().enumerate().map(|(i, h)| (h.raw(), i)).collect();
        let devices = reading.board.pages.first().map_or(&[][..], |p| &p.devices);
        let group_of: HashMap<&str, Option<usize>> = devices.iter().zip(&reading.parts).map(|(d, p)| (p.group.as_str(), wanted.get(d.handle.raw()).copied())).collect();
        let group_of_device: HashMap<&str, &str> = devices.iter().zip(&reading.parts).map(|(d, p)| (d.handle.raw(), p.group.as_str())).collect();
        let elements = &self.scene.elements;
        let mut at: HashMap<&str, usize> = HashMap::new();
        for (key, e) in elements.iter().enumerate().filter(|(_, e)| !e.is_deleted) {
            at.entry(e.id.as_str()).or_insert(key);
        }
        let mut found: Vec<Option<Held>> = handles.iter().map(|_| None).collect();
        for (i, handle) in handles.iter().enumerate() {
            let is_device = group_of_device.get(handle.raw()).is_some_and(|g| group_of.get(g) == Some(&Some(i)));
            let body = at.get(handle.raw()).copied().filter(|_| is_device);
            let label = body.and_then(|b| match read_label(&elements[b]) {
                Some(Label::Device(label)) => Some((b, label)),
                _ => None,
            });
            found[i] = label.map(|(b, label)| {
                let frame = elements[b].extra.get("frameId").and_then(Value::as_str).and_then(|f| at.get(f)).map(|&f| area(&elements[f], [elements[b].x, elements[b].y]));
                Held::new(b, &elements[b], label, frame)
            });
        }
        let ties = ties(&self.scene);
        for (key, e) in elements.iter().enumerate() {
            // of two elements with one id (a made-up file) the first one is the element
            if e.is_deleted || at.get(e.id.as_str()) != Some(&key) {
                continue;
            }
            let Some(Some(i)) = groups(e).into_iter().find_map(|g| group_of.get(g)) else { continue };
            if let Some(held) = found[*i].as_mut().filter(|held| held.body != key) {
                held.take(key, e, &ties);
            }
        }
        found
    }

    /// The plans of the updates of a step, or why one of them cannot be done. Nothing is changed.
    pub(super) fn plan_updates(&self, edits: &[Edit], measure: &Measure) -> Result<Vec<Planned>, Refused> {
        let updates: Vec<(&Handle, &crate::shapes::board_file::PlacedShape, Choice)> = edits
            .iter()
            .filter_map(|edit| match edit {
                Edit::Update { device, shape, choice } => Some((device, shape, *choice)),
                _ => None,
            })
            .collect();
        if updates.is_empty() {
            return Ok(Vec::new());
        }
        // a second update of one device would be planned on what the first one has not done yet
        if updates.iter().map(|u| u.0.raw()).collect::<HashSet<_>>().len() < updates.len() {
            return Err(Refused::Changed);
        }
        let handles: Vec<Handle> = updates.iter().map(|u| u.0.clone()).collect();
        let mut planned = Vec::with_capacity(updates.len());
        for (held, (_, placed, choice)) in self.held_devices(&handles).into_iter().zip(updates) {
            let held = held.ok_or(Refused::Gone)?;
            let now = Now { shape: &placed.shape, version: &placed.version, maker: placed.maker.as_deref(), maker_url: placed.maker_url.as_deref(), measure };
            // a device that cannot be updated is never offered: the step was planned on something else
            let plan = plan(&held.device, &now, choice).map_err(|_| Refused::Changed)?;
            if !plan.is_empty() {
                planned.push(Planned { held, plan });
            }
        }
        Ok(planned)
    }

    /// Carries the plans out on the elements; the caller has taken the undo snapshot and checked the room. Returns the ids of what
    /// connections may end on and was changed.
    pub(super) fn apply_updates(&mut self, planned: Vec<Planned>) -> Vec<String> {
        let mut after: HashMap<usize, Vec<Element>> = HashMap::new();
        let mut touched: HashSet<usize> = HashSet::new();
        for Planned { held, plan } in planned {
            let look = Look::of(&self.scene, &held);
            self.update_body(&held, &plan, &mut touched);
            let mut new = Vec::new();
            for change in plan.changes {
                if let Some(add) = self.change_element(change, held.from, &mut touched) {
                    new.extend(self.added_element(add, &look).map(|mut e| {
                        (e.x, e.y) = (e.x + held.from[0], e.y + held.from[1]);
                        e
                    }));
                }
            }
            if !new.is_empty() {
                after.entry(held.last).or_default().append(&mut new);
            }
        }
        let mut changed = Vec::with_capacity(touched.len());
        for key in touched {
            let e = &mut self.scene.elements[key];
            e.touch(&mut self.rng);
            changed.push(e.id.clone());
        }
        // all places of `after` are of the list as it was read, so it is built anew once, before anything else is appended
        if !after.is_empty() {
            let old = std::mem::take(&mut self.scene.elements);
            for (key, e) in old.into_iter().enumerate() {
                self.scene.elements.push(e);
                self.scene.elements.extend(after.remove(&key).into_iter().flatten());
            }
        }
        changed
    }

    /// The cables follow the dots as after a drag: their ends move, what moved gets a new version, and the text on a cable goes
    /// with it.
    pub(super) fn follow_cables(&mut self, moved: &[String]) {
        // where a cable starts, its points and the middle of its text
        type Lay = (f64, f64, Vec<[f64; 2]>, Pos2);
        let was: HashMap<String, Lay> = self.scene.live().filter(|e| is_connector(e) && !e.points.is_empty()).map(|e| (e.id.clone(), (e.x, e.y, e.points.clone(), label_center(e)))).collect();
        self.update_bindings();
        self.tidy_connections(moved);
        let mut by: HashMap<String, Vec2> = HashMap::new();
        for e in self.scene.elements.iter_mut().filter(|e| !e.is_deleted) {
            let Some((x, y, points, centre)) = was.get(&e.id) else { continue };
            if (e.x, e.y, &e.points) != (*x, *y, points) {
                by.insert(e.id.clone(), label_center(e) - *centre);
                e.touch(&mut self.rng);
            }
        }
        for e in self.scene.elements.iter_mut().filter(|e| !e.is_deleted && e.kind == "text") {
            let Some(shift) = container_of(e).and_then(|c| by.get(&c).copied()).filter(|s| *s != Vec2::ZERO) else { continue };
            (e.x, e.y) = (e.x + f64::from(shift.x), e.y + f64::from(shift.y));
            e.touch(&mut self.rng);
        }
    }

    fn update_body(&mut self, held: &Held, plan: &Plan, touched: &mut HashSet<usize>) {
        let body = &mut self.scene.elements[held.body];
        if let Some(to) = plan.body {
            put(body, held.from, to);
        }
        if let Some(fill) = plan.fill {
            body.background_color = fill.into();
        }
        if let Some(label) = &plan.label {
            write_label(body, &Label::Device(label.clone()));
        }
        if plan.body.is_some() || plan.fill.is_some() || plan.label.is_some() {
            touched.insert(held.body);
        }
    }

    /// Carries out a change of an element that is there; a change that adds one is handed back.
    fn change_element(&mut self, change: Change, from: [f64; 2], touched: &mut HashSet<usize>) -> Option<Change> {
        let key = match change {
            Change::Put { key, area } => {
                put(&mut self.scene.elements[key], from, area);
                key
            }
            Change::Text { key, text, area } => {
                set_text(&mut self.scene.elements[key], from, text, area);
                key
            }
            Change::Relabel { key, label } => {
                write_label(&mut self.scene.elements[key], &Label::Port(label));
                key
            }
            Change::Draw { key, form: Form::Line(points) } => {
                draw(&mut self.scene.elements[key], from, &points);
                key
            }
            Change::Draw { key, form: Form::Rect(to) | Form::Ellipse(to) } => {
                put(&mut self.scene.elements[key], from, to);
                key
            }
            Change::Remove { key } => {
                self.scene.elements[key].is_deleted = true;
                key
            }
            add => return Some(add),
        };
        touched.insert(key);
        None
    }

    /// The element of a change that adds a part.
    fn added_element(&mut self, change: Change, look: &Look) -> Option<Element> {
        let mut e = match change {
            Change::AddDot { area, label } => {
                let mut dot = self.dot_element(Pos2::new(area.x, area.y), &look.ink);
                (dot.width, dot.height) = (f64::from(area.w), f64::from(area.h));
                write_label(&mut dot, &Label::Port(label));
                dot
            }
            Change::AddText { part, text, area, size, side } => {
                let label = crate::shapes::Label { text, x: area.x, y: area.y, width: area.w, height: area.h };
                let mut e = self.text_element(&label, size, shape_insert::align_of(side), Pos2::ZERO, part);
                look.write(&mut e);
                e
            }
            Change::AddLine { part, from, to } => {
                let mut e = self.run_line(Pos2::ZERO, [from, to], part);
                look.write(&mut e);
                e
            }
            Change::AddStroke { part, form, ink } => self.added_stroke(part, form, ink, &look.ink),
            _ => return None,
        };
        look.give(&mut e);
        Some(e)
    }

    /// A stroke of a picture or a mark: with the ink of the strokes it joins, else as the insert draws it.
    fn added_stroke(&mut self, part: TextLabel, form: Form, ink: Option<Ink>, outline: &str) -> Element {
        let mut e = match &form {
            Form::Rect(a) | Form::Ellipse(a) => {
                let kind = if matches!(form, Form::Rect(_)) { "rectangle" } else { "ellipse" };
                let mut e = self.new_element(kind, Pos2::new(a.x, a.y));
                (e.width, e.height) = (f64::from(a.w), f64::from(a.h));
                e
            }
            Form::Line(points) => {
                let mut e = self.new_element("line", Pos2::ZERO);
                set_abs_points(&mut e, &points.iter().map(|&[x, y]| Pos2::new(x, y)).collect::<Vec<_>>());
                e
            }
        };
        let ink = ink.unwrap_or_else(|| shape_insert::ink_of(outline, part == TextLabel::Mark));
        shape_insert::style_stroke(&mut e, &ink);
        write_label(&mut e, &Label::Text(part));
        e
    }
}
