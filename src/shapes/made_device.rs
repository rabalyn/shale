//! A device of a made-up shape as a file would hold it, and a plan carried out on that data (tests only): the tests of Update shapes
//! and the board in memory use it.

use super::board::Area;
use super::label::{DeviceLabel, PortLabel, TextLabel};
use super::look::{look, tint};
use super::update::*;
use super::{mark, Shape, Stroke, MARK_REACH, NAME_SIZE, PORT_SIZE, SMALL_SIZE};

pub fn measure(text: &str, size: f32) -> f32 {
    text.chars().count() as f32 * size / 2.0
}

pub struct Keys(pub usize);

impl Keys {
    pub fn next(&mut self) -> usize {
        self.0 += 1;
        self.0
    }
}

const INK: &str = "#1e1e1e";

pub fn text(keys: &mut Keys, area: Area, words: &str, size: f32) -> FileText {
    FileText { key: keys.next(), area, text: words.into(), size }
}

pub fn filled(strokes: &[Form], keys: &mut Keys, filled: bool) -> Vec<FileStroke> {
    let ink = Ink { stroke: INK.into(), fill: if filled { INK.into() } else { "transparent".into() }, width: if filled { 1.0 } else { 2.0 }, style: "solid".into() };
    strokes.iter().map(|form| FileStroke { key: keys.next(), form: form.clone(), ink: ink.clone(), bound: false }).collect()
}

/// The strokes as the insert puts them: their box of 100 by 70 at `at`, `k` times as large.
pub fn drawn(strokes: &[Stroke], at: [f32; 2], k: f32) -> Vec<Form> {
    let p = |x: f32, y: f32| [at[0] + x * k, at[1] + y * k];
    let boxed = |x, y, w: f32, h: f32| Area { x: p(x, y)[0], y: p(x, y)[1], w: w * k, h: h * k };
    let of = |s: &Stroke| match *s {
        Stroke::Rect(x, y, w, h) => Form::Rect(boxed(x, y, w, h)),
        Stroke::Ellipse(x, y, w, h) => Form::Ellipse(boxed(x, y, w, h)),
        Stroke::Line(points) => Form::Line(points.iter().map(|&[x, y]| p(x, y)).collect()),
        Stroke::Polygon(points) => Form::Line(points.iter().chain(points.first()).map(|&[x, y]| p(x, y)).collect()),
    };
    strokes.iter().map(of).collect()
}

/// The device of `shape` as the drawing holds it today, its top left corner at (100, 50), `s` times as large.
pub fn placed(shape: &Shape, s: f32) -> FileDevice {
    let look = look(shape, None, &measure);
    let mut keys = Keys(0);
    let at = |x: f32, y: f32| [100.0 + x * s, 50.0 + y * s];
    let area = |x: f32, y: f32, w: f32, h: f32| Area { x: at(x, y)[0], y: at(x, y)[1], w: w * s, h: h * s };
    let label = |l: &super::Label| area(l.x, l.y, l.width, l.height);
    let name = Some(text(&mut keys, label(&look.name), &look.name.text, NAME_SIZE * s));
    let ports = shape.ports.iter().zip(&look.ports).map(|(port, place)| {
        let dot = area(place.x - PORT_SIZE / 2.0, place.y - PORT_SIZE / 2.0, PORT_SIZE, PORT_SIZE);
        let kinds = std::iter::once(&port.kind).chain(&port.modes).cloned().collect();
        let full = (!port.label.is_empty()).then(|| port.label.clone());
        let data = PortLabel { port: port.id.clone(), label: full, kinds, dir: port.dir, cables: port.cables, protocol: port.protocol.clone(), slot: None, object: None };
        FilePort { id: port.id.clone(), dot: Some(FileDot { key: keys.next(), area: dot, label: data, cabled: false }), text: Some(text(&mut keys, label(&place.label), &place.label.text, SMALL_SIZE * s)) }
    });
    let ports: Vec<FilePort> = ports.collect();
    let headings = look.headings.iter().map(|h| {
        let [from, to] = h.line;
        FileHeading { port: h.port.clone(), text: Some(text(&mut keys, label(&h.label), &h.label.text, SMALL_SIZE * s)), line: Some((keys.next(), area(from[0], from[1], to[0] - from[0], 0.0))), bound: false }
    });
    let headings: Vec<FileHeading> = headings.collect();
    let picture = look.picture.map_or(Vec::new(), |[x, y, w]| drawn(shape.picture.strokes, at(x, y), w / 100.0 * s));
    let marks = mark(shape.way).map_or(Vec::new(), |m| drawn(std::slice::from_ref(m), at(-MARK_REACH, -MARK_REACH), s));
    FileDevice {
        at: [0.0, 0.0],
        body: area(0.0, 0.0, look.width, look.height),
        label: DeviceLabel { device: shape.id.clone(), article: None, set: "1".into(), origin: Some("vault".into()), maker: None, maker_url: None, details: None, object: None },
        fill: tint(shape.way).into(),
        locked: false,
        turned: false,
        damaged: false,
        name,
        article: None,
        ports,
        headings,
        picture: filled(&picture, &mut keys, false),
        mark: filled(&marks, &mut keys, true),
        others: Vec::new(),
        frame: None,
    }
}

/// The highest key a part of the device has.
fn highest(file: &FileDevice) -> usize {
    let dots = file.ports.iter().filter_map(|p| p.dot.as_ref()).map(|d| d.key);
    let texts = file.ports.iter().filter_map(|p| p.text.as_ref()).chain(file.headings.iter().filter_map(|h| h.text.as_ref()));
    let texts = texts.chain(&file.name).chain(&file.article).map(|t| t.key);
    let lines = file.headings.iter().filter_map(|h| h.line.map(|l| l.0));
    dots.chain(texts).chain(lines).chain(file.picture.iter().chain(&file.mark).map(|s| s.key)).max().unwrap_or(0)
}

/// Carries a plan out on the data of a device, as a format will on its file.
pub fn apply(file: &FileDevice, plan: &Plan) -> FileDevice {
    let mut new = file.clone();
    let mut keys = Keys(1 + highest(file));
    new.body = plan.body.unwrap_or(new.body);
    new.fill = plan.fill.map_or(new.fill, str::to_string);
    new.label = plan.label.clone().unwrap_or(new.label);
    for change in &plan.changes {
        match change.clone() {
            Change::Put { key, area } => {
                let dots = new.ports.iter_mut().filter_map(|p| p.dot.as_mut()).map(|d| (d.key, &mut d.area));
                let lines = new.headings.iter_mut().filter_map(|h| h.line.as_mut()).map(|l| (l.0, &mut l.1));
                *dots.chain(lines).find(|a| a.0 == key).expect("a dot or a line").1 = area;
            }
            Change::Text { key, text, area } => {
                let ports = new.ports.iter_mut().filter_map(|p| p.text.as_mut());
                let heads = new.headings.iter_mut().filter_map(|h| h.text.as_mut());
                let found = ports.chain(heads).chain(new.name.as_mut()).chain(new.article.as_mut()).find(|t| t.key == key).expect("a text");
                (found.text, found.area) = (text, area);
            }
            Change::Relabel { key, label } => new.ports.iter_mut().filter_map(|p| p.dot.as_mut()).find(|d| d.key == key).expect("a dot").label = label,
            Change::Draw { key, form } => new.picture.iter_mut().chain(new.mark.iter_mut()).find(|s| s.key == key).expect("a stroke").form = form,
            Change::Remove { key } => {
                new.picture.retain(|s| s.key != key);
                new.mark.retain(|s| s.key != key);
                for h in &mut new.headings {
                    h.text = h.text.take().filter(|t| t.key != key);
                    h.line = h.line.take().filter(|l| l.0 != key);
                }
                new.headings.retain(|h| h.text.is_some() || h.line.is_some());
            }
            Change::AddDot { area, label } => new.ports.push(FilePort { id: label.port.clone(), dot: Some(FileDot { key: keys.next(), area, label, cabled: false }), text: None }),
            Change::AddText { part: TextLabel::Port { port, .. }, text: words, area, size, .. } => {
                new.ports.iter_mut().find(|p| p.id == port).expect("its dot").text = Some(text(&mut keys, area, &words, size));
            }
            Change::AddText { part: TextLabel::Run { port, .. }, text: words, area, size, .. } => new.headings.push(FileHeading { port, text: Some(text(&mut keys, area, &words, size)), line: None, bound: false }),
            Change::AddLine { part: TextLabel::Run { port, .. }, from, to } => {
                new.headings.iter_mut().find(|h| h.port == port).expect("its heading").line = Some((keys.next(), Area { x: from[0], y: from[1], w: to[0] - from[0], h: 0.0 }));
            }
            Change::AddStroke { part, form, ink } => {
                let marked = part == TextLabel::Mark;
                let mut stroke = filled(&[form], &mut keys, marked).remove(0);
                stroke.ink = ink.unwrap_or(stroke.ink);
                if marked { &mut new.mark } else { &mut new.picture }.push(stroke);
            }
            Change::AddText { .. } | Change::AddLine { .. } => panic!("not a part an update adds: {change:?}"),
        }
    }
    new
}
