//! The picture of a shape, without a file format (SHAPE-012, SHAPE-029): the size of the body, the places of the name and the article
//! number, and for each port its centre, side, text and the place of the text. All places are measured from the top left corner of the
//! body, in the units of the drawing at zoom 1.
//!
//! A run of alike ports gets one heading and only their numbers at the ports (SHAPE-102).
//!
//! The caller says how wide a text is, so the picture depends on the fonts and never on the zoom of a view. The same shape, article
//! number and widths give the same picture. `outline` paths are not read from sets yet; every body is one of the four templates.

use super::model::{Body, Port, Shape, Side, Way};
use super::room::{picture_room, LEAST_PICTURE, PICTURE_FORM};

pub const NAME_SIZE: f32 = 20.0;
pub const SMALL_SIZE: f32 = 14.0;
/// The diameter of the dot of a port.
pub const PORT_SIZE: f32 = 12.0;
const NAME_LINE: f32 = 25.0;
const SMALL_LINE: f32 = 18.0;
/// The height of one row of ports on the left and right.
const ROW: f32 = 24.0;
const PAD: f32 = 16.0;
/// From the centre of a port to the start of its text.
const AWAY: f32 = 12.0;
const AWAY_UPRIGHT: f32 = 10.0;
/// Between two port texts that stand side by side.
const GAP: f32 = 12.0;
/// The band above or below the header that the texts of top or bottom ports need.
const BAND: f32 = AWAY_UPRIGHT + SMALL_LINE + 4.0;
/// Between the numbers of a run and its heading, with the line in the middle of it.
const RULE: f32 = 4.0;
/// Between a heading at the top or bottom and what stands beside its band, together with the 4 of every band: about 6.
const CLEAR: f32 = 2.0;
/// The mark of the signal way sits on the top left corner of the body and reaches this far in and out.
pub const MARK_REACH: f32 = 8.0;
/// How much a body grows downward, or sideways, to make room for its picture.
const TALLER: f32 = LEAST_PICTURE * PICTURE_FORM + 16.0;
const WIDER: f32 = LEAST_PICTURE + 16.0;
/// How often the body grows by a quarter until texts at free positions (`at`) stop overlapping.
const GROWTHS: u32 = 16;

/// The quiet background of a box by its place in the signal way (SHAPE-109); one that can be either is plain.
pub fn tint(way: Way) -> &'static str {
    match way {
        Way::Source => "#fff6da",
        Way::Between => "#eceef2",
        Way::Sink => "#d9ebff",
        Way::Support => "#f1e2fa",
        Way::Both => "#ffffff",
    }
}

/// A text and the box it takes.
#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Label {
    fn overlaps(&self, o: &Label) -> bool {
        self.x < o.x + o.width && o.x < self.x + self.width && self.y < o.y + o.height && o.y < self.y + self.height
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PortLook {
    pub id: String,
    /// the centre of the dot
    pub x: f32,
    pub y: f32,
    pub side: Side,
    pub label: Label,
}

/// The heading of a run of alike ports (SHAPE-102).
#[derive(Clone, Debug, PartialEq)]
pub struct Heading {
    /// the first port of the run
    pub port: String,
    pub side: Side,
    pub label: Label,
    /// between the heading and the numbers: its two ends, as wide as the run at the top and bottom and as the heading at the sides
    pub line: [[f32; 2]; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub width: f32,
    pub height: f32,
    pub body: Body,
    pub name: Label,
    pub article: Option<Label>,
    /// in the order of the file
    pub ports: Vec<PortLook>,
    pub headings: Vec<Heading>,
    /// where the picture of the device goes: its left, top and width; none when no body has room for it (SHAPE-110)
    pub picture: Option<[f32; 3]>,
}

/// The name a person reads for a kind of port, and other words that say it too. `other` has none.
fn kind_words(kind: &str) -> (&str, &[&str]) {
    match kind {
        "hdmi" => ("HDMI", &[]),
        "displayport" => ("DisplayPort", &["dp"]),
        "dvi" => ("DVI", &[]),
        "vga" => ("VGA", &[]),
        "sdi" => ("SDI", &[]),
        "usb" => ("USB", &[]),
        "ethernet" => ("Ethernet", &["lan"]),
        "fibre-mm" => ("Fibre MM", &["multimode"]),
        "fibre-sm" => ("Fibre SM", &["singlemode"]),
        "xtp" => ("XTP", &[]),
        "dtp" => ("DTP", &["dtp2", "dtp3"]),
        "hdbaset" => ("HDBaseT", &["hdbt"]),
        "audio-analog" => ("Audio", &[]),
        "audio-digital" => ("Digital audio", &["spdif", "aes3"]),
        "speaker" => ("Speaker", &[]),
        "rs232" => ("RS232", &[]),
        "ir" => ("IR", &[]),
        "relay" => ("Relay", &[]),
        "contact" => ("Contact", &[]),
        "power" => ("Power", &[]),
        "dmx" => ("DMX", &[]),
        "knx" => ("KNX", &[]),
        "other" => ("", &[]),
        unknown => (unknown, &[]),
    }
}

/// The name a person reads for a kind of port; empty for `other`, the kind itself when Shale does not know it.
pub fn kind_name(kind: &str) -> &str {
    kind_words(kind).0
}

/// The words that find a kind of port in the search: its name and the other words for it (`lan` for ethernet).
pub fn kind_search_words(kind: &str) -> impl Iterator<Item = &str> {
    let (name, also) = kind_words(kind);
    std::iter::once(name).chain(also.iter().copied())
}

/// The words of a text in lower case; a hyphen joins (`RS-232` is the one word `rs232`). A number at the end of a word is also cut off (`HDMI1`).
fn words(text: &str) -> Vec<String> {
    let lower = text.to_lowercase().replace('-', "");
    let all = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
    all.flat_map(|w| [w.to_string(), w.trim_end_matches(|c: char| c.is_ascii_digit()).to_string()]).collect()
}

/// `label`, followed in brackets by those of the kinds that it does not say (SHAPE-029).
fn said<'a>(label: &str, kinds: impl Iterator<Item = &'a str>) -> String {
    let words_of_label = words(label);
    let says = |name: &str| words(name).iter().all(|w| words_of_label.contains(w));
    let mut missing: Vec<&str> = Vec::new();
    for kind in kinds {
        let (name, also) = kind_words(kind);
        if !name.is_empty() && !says(name) && !also.iter().any(|a| says(a)) && !missing.contains(&name) {
            missing.push(name);
        }
    }
    if missing.is_empty() {
        label.to_string()
    } else {
        format!("{label} ({})", missing.join("/"))
    }
}

/// The kind of a port and its further modes.
fn kinds_of(port: &Port) -> impl Iterator<Item = &str> {
    std::iter::once(&port.kind).chain(&port.modes).map(String::as_str)
}

/// What stands at a port that is in no run: its label, and the kinds of its connector that the label does not say (SHAPE-029).
pub fn port_text(port: &Port) -> String {
    said(&port.label, kinds_of(port))
}

/// A number of a port: `3`, `3A`, `1-2`.
fn is_number(token: &str) -> bool {
    let one = |part: &str| {
        let letters = part.trim_start_matches(|c: char| c.is_ascii_digit());
        letters.len() < part.len() && letters.len() <= 1 && letters.chars().all(|c| c.is_ascii_alphabetic())
    };
    token.split('-').count() <= 2 && token.split('-').all(one)
}

/// A port's label as the words before its number, the number, and a common part in brackets after it: `LAN 1 (PoE out)` is `LAN`,
/// `1` and `(PoE out)`. None for a label without a number there.
fn split_number(label: &str) -> Option<(&str, &str, &str)> {
    let (rest, bracket) = match label.ends_with(')').then(|| label.rfind(" (")).flatten() {
        Some(at) => (&label[..at], &label[at + 1..]),
        None => (label, ""),
    };
    let (stem, number) = rest.rsplit_once(' ').unwrap_or(("", rest));
    is_number(number).then(|| (stem.trim_end(), number, bracket))
}

/// Whether `text` is one Shale puts at a port with the full name `label`: the name, the name with its kinds, or its number in a run.
pub fn shale_text(label: &str, kinds: &[String], text: &str) -> bool {
    text == label || text == said(label, kinds.iter().map(String::as_str)) || split_number(label).is_some_and(|(_, number, _)| text == number)
}

/// Whether two neighbours on one side belong to one run (SHAPE-102).
fn alike(a: &Port, b: &Port) -> bool {
    let common = |p: &Port| split_number(&p.label).map(|(stem, _, bracket)| (stem.to_string(), bracket.to_string()));
    a.kind == b.kind && a.modes == b.modes && a.dir == b.dir && a.protocol == b.protocol && common(a).is_some() && common(a) == common(b)
}

/// The heading of a run that starts with `port`; none when it has no words and its kind no name.
pub(super) fn heading_text(port: &Port) -> Option<String> {
    let (stem, _, bracket) = split_number(&port.label)?;
    let name = if stem.is_empty() { kind_name(&port.kind) } else { stem };
    let label = if bracket.is_empty() { name.to_string() } else { format!("{name} {bracket}") };
    (!name.is_empty()).then(|| said(&label, kinds_of(port)))
}

/// The least width of a body template.
fn least_width(body: Body) -> f32 {
    match body {
        Body::Box => 160.0,
        Body::Rack1u | Body::Rack2u => 360.0,
        Body::Wallplate => 120.0,
    }
}

/// The texts of the ports of one side that have no free position: indexes into the ports of the shape.
fn on_side(shape: &Shape, side: Side) -> Vec<usize> {
    (0..shape.ports.len()).filter(|&i| shape.ports[i].side == side && shape.ports[i].at.is_none()).collect()
}

/// A run of alike ports and its heading with its width.
struct Run {
    side: Side,
    /// two or more indexes into the ports of the shape, neighbours on their side
    ports: Vec<usize>,
    heading: (String, f32),
}

/// The runs of the ports along the sides, one pass over each side.
fn runs(shape: &Shape, measure: &dyn Fn(&str, f32) -> f32) -> Vec<Run> {
    let mut runs = Vec::new();
    for side in [Side::Left, Side::Right, Side::Top, Side::Bottom] {
        for ports in on_side(shape, side).chunk_by(|&a, &b| alike(&shape.ports[a], &shape.ports[b])) {
            let Some(text) = heading_text(&shape.ports[ports[0]]).filter(|_| ports.len() > 1) else { continue };
            let width = measure(&text, SMALL_SIZE).ceil();
            runs.push(Run { side, ports: ports.to_vec(), heading: (text, width) });
        }
    }
    runs
}

/// What is measured once: the shape's texts with their widths.
struct Texts<'a> {
    shape: &'a Shape,
    name: (String, f32),
    article: Option<(String, f32)>,
    /// what stands at each port: its number in a run
    ports: Vec<(String, f32)>,
    runs: Vec<Run>,
    /// by port: what its column is wider by, so that the run is as wide as its heading
    extra: Vec<f32>,
}

impl<'a> Texts<'a> {
    fn new(shape: &'a Shape, article: Option<&str>, measure: &dyn Fn(&str, f32) -> f32) -> Self {
        let sized = |text: &str, size| (text.to_string(), measure(text, size).ceil());
        let runs = runs(shape, measure);
        let mut at_port: Vec<String> = shape.ports.iter().map(port_text).collect();
        for &i in runs.iter().flat_map(|r| &r.ports) {
            at_port[i] = split_number(&shape.ports[i].label).map_or_else(String::new, |(_, number, _)| number.to_string());
        }
        let article = article.filter(|a| !a.is_empty()).map(|a| sized(a, SMALL_SIZE));
        let ports = at_port.iter().map(|t| sized(t, SMALL_SIZE)).collect();
        let mut texts = Texts { shape, name: sized(&shape.name, NAME_SIZE), article, ports, runs, extra: vec![0.0; shape.ports.len()] };
        for run in texts.runs.iter().filter(|r| matches!(r.side, Side::Top | Side::Bottom)) {
            let narrow: f32 = run.ports.iter().map(|&i| texts.column(i)).sum();
            let more = (run.heading.1 + GAP - narrow).max(0.0) / run.ports.len() as f32;
            run.ports.iter().for_each(|&i| texts.extra[i] = more);
        }
        texts
    }

    fn column(&self, i: usize) -> f32 {
        self.ports[i].1.max(PORT_SIZE) + GAP + self.extra[i]
    }

    fn runs_on(&self, side: Side) -> impl Iterator<Item = &Run> {
        self.runs.iter().filter(move |r| r.side == side)
    }

    /// How far below the start of the rows the centre of each port of the left or right side is, and how far the side reaches. A run
    /// has a row for its heading above it, and half a row of room between it and what stands above or follows on that side.
    fn rows(&self, side: Side) -> (Vec<(usize, f32)>, f32) {
        let mut below = 0.0;
        let mut ended = false;
        let mine = on_side(self.shape, side).into_iter().map(|i| {
            let run = self.runs_on(side).find(|r| r.ports.contains(&i));
            let starts = run.is_some_and(|r| r.ports[0] == i);
            if ended || (starts && below > 0.0) {
                below += ROW / 2.0;
            }
            if starts {
                below += ROW;
            }
            ended = run.is_some_and(|r| r.ports.last() == Some(&i));
            below += ROW;
            (i, below - ROW / 2.0)
        });
        let mine: Vec<_> = mine.collect();
        (mine, below)
    }

    /// The width and height that the texts and the ports along the sides need.
    fn size(&self) -> (f32, f32) {
        let widest = |side| {
            let ports = on_side(self.shape, side).into_iter().map(|i| self.ports[i].1);
            ports.chain(self.runs_on(side).map(|r| r.heading.1)).fold(0.0, f32::max)
        };
        let row_of = |side| on_side(self.shape, side).iter().map(|&i| self.column(i)).sum::<f32>();
        let header = self.name.1.max(self.article.as_ref().map_or(0.0, |a| a.1));
        let sides = widest(Side::Left) + widest(Side::Right) + 2.0 * AWAY + 2.0 * GAP;
        let width = [header + 2.0 * PAD, sides, row_of(Side::Top) + 2.0 * PAD, row_of(Side::Bottom) + 2.0 * PAD, least_width(self.shape.body)].into_iter().fold(0.0, f32::max).ceil();
        let rows = self.rows(Side::Left).1.max(self.rows(Side::Right).1);
        let height = self.rows_start() + rows + self.band(Side::Bottom);
        (width, height.ceil())
    }

    fn band(&self, side: Side) -> f32 {
        if on_side(self.shape, side).is_empty() {
            PAD
        } else if self.runs_on(side).next().is_some() {
            BAND + SMALL_LINE + RULE + CLEAR
        } else {
            BAND
        }
    }

    fn rows_start(&self) -> f32 {
        self.band(Side::Top) + NAME_LINE + if self.article.is_some() { SMALL_LINE } else { 0.0 } + 8.0
    }

    /// The centres of the dots of the ports without a free position.
    fn centres(&self, width: f32, height: f32) -> Vec<(f32, f32)> {
        let mut centres = vec![(0.0, 0.0); self.shape.ports.len()];
        for side in [Side::Left, Side::Right] {
            let x = if side == Side::Left { 0.0 } else { width };
            for (i, below) in self.rows(side).0 {
                centres[i] = (x, self.rows_start() + below);
            }
        }
        for side in [Side::Top, Side::Bottom] {
            let y = if side == Side::Top { 0.0 } else { height };
            let mine = on_side(self.shape, side);
            let mut x = (width - mine.iter().map(|&i| self.column(i)).sum::<f32>()) / 2.0;
            for i in mine {
                centres[i] = (x + self.column(i) / 2.0, y);
                x += self.column(i);
            }
        }
        centres
    }

    fn headings(&self, centres: &[(f32, f32)], width: f32, height: f32) -> Vec<Heading> {
        // from the edge of the top or bottom to the far end of the numbers
        let numbers = AWAY_UPRIGHT + SMALL_LINE;
        let heading = |run: &Run| {
            let (first, last) = (run.ports[0], run.ports[run.ports.len() - 1]);
            let (text, w) = run.heading.clone();
            let (from, to) = (centres[first].0 - self.column(first) / 2.0, centres[last].0 + self.column(last) / 2.0);
            let above_row = centres[first].1 - ROW - SMALL_LINE / 2.0;
            let (x, y) = match run.side {
                Side::Left => (AWAY, above_row),
                Side::Right => (width - AWAY - w, above_row),
                Side::Top => ((from + to - w) / 2.0, numbers + RULE),
                Side::Bottom => ((from + to - w) / 2.0, height - numbers - RULE - SMALL_LINE),
            };
            // the line is in the middle of what is left between the heading and the first number
            let (from, to, line) = match run.side {
                Side::Left | Side::Right => (x, x + w, (y + SMALL_LINE + centres[first].1 - SMALL_LINE / 2.0) / 2.0),
                Side::Top => (from + GAP / 2.0, to - GAP / 2.0, (numbers + y) / 2.0),
                Side::Bottom => (from + GAP / 2.0, to - GAP / 2.0, (y + SMALL_LINE + height - numbers) / 2.0),
            };
            Heading { port: self.shape.ports[first].id.clone(), side: run.side, label: Label { text, x, y, width: w, height: SMALL_LINE }, line: [[from, line], [to, line]] }
        };
        self.runs.iter().map(heading).collect()
    }

    /// The picture for a body of this size.
    fn place(&self, width: f32, height: f32) -> Look {
        let centred = |(text, w): &(String, f32), y, line| Label { text: text.clone(), x: (width - w) / 2.0, y, width: *w, height: line };
        let name = centred(&self.name, self.band(Side::Top), NAME_LINE);
        let article = self.article.as_ref().map(|a| centred(a, self.band(Side::Top) + NAME_LINE, SMALL_LINE));
        let centres = self.centres(width, height);
        let ports = self.shape.ports.iter().enumerate().map(|(i, p)| {
            let (x, y) = p.at.map_or(centres[i], |[ax, ay]| (ax * width, ay * height));
            let (text, w) = self.ports[i].clone();
            let (lx, ly) = match p.side {
                Side::Left => (x + AWAY, y - SMALL_LINE / 2.0),
                Side::Right => (x - AWAY - w, y - SMALL_LINE / 2.0),
                Side::Top => (x - w / 2.0, y + AWAY_UPRIGHT),
                Side::Bottom => (x - w / 2.0, y - AWAY_UPRIGHT - SMALL_LINE),
            };
            PortLook { id: p.id.clone(), x, y, side: p.side, label: Label { text, x: lx, y: ly, width: w, height: SMALL_LINE } }
        });
        let mut look = Look { width, height, body: self.shape.body, name, article, ports: ports.collect(), headings: self.headings(&centres, width, height), picture: None };
        look.picture = picture_room(width, height, &taken(&look, self.shape.way));
        look
    }
}

/// The boxes `[left, top, right, bottom]` that a picture keeps clear of: the dots, the texts, the lines of headings and the mark.
fn taken(look: &Look, way: Way) -> Vec<[f32; 4]> {
    let of = |l: &Label| [l.x, l.y, l.x + l.width, l.y + l.height];
    let half = PORT_SIZE / 2.0;
    let dots = look.ports.iter().map(|p| [p.x - half, p.y - half, p.x + half, p.y + half]);
    let header = std::iter::once(&look.name).chain(&look.article);
    let texts = header.chain(look.ports.iter().map(|p| &p.label)).chain(look.headings.iter().map(|h| &h.label)).map(of);
    let lines = look.headings.iter().map(|h| [h.line[0][0], h.line[0][1], h.line[1][0], h.line[1][1]]);
    let mark = (way != Way::Both).then_some([0.0, 0.0, MARK_REACH, MARK_REACH]);
    dots.chain(texts).chain(lines).chain(mark).collect()
}

/// `plain`, made larger when its picture has no room (SHAPE-110), never with smaller texts: downward when the top or bottom has no
/// port, else sideways when the left or right has none, else across the longer sides, whose ports then stay where they are along them.
/// The other way and both are tried next; when none of them gives room, the device stays as it is, without a picture.
fn with_room(texts: &Texts, plain: Look) -> Look {
    if plain.picture.is_some() {
        return plain;
    }
    let was_crowded = crowded(texts.shape, &plain);
    let larger = larger_bodies(texts.shape, plain.width, plain.height).into_iter().map(|(w, h)| texts.place(w, h));
    larger.into_iter().find(|l| l.picture.is_some() && (was_crowded || !crowded(texts.shape, l))).unwrap_or(plain)
}

/// The sizes tried, in this order, for a body without room for its picture: on a side without ports first, then both.
pub(super) fn larger_bodies(shape: &Shape, width: f32, height: f32) -> [(f32, f32); 3] {
    let none = |side| shape.ports.iter().all(|p| p.side != side);
    let taller = (width, (height + TALLER).ceil());
    let wider = (width + WIDER, height);
    let downward = none(Side::Top) || none(Side::Bottom) || (!none(Side::Left) && !none(Side::Right) && width >= height);
    let [first, second] = if downward { [taller, wider] } else { [wider, taller] };
    [first, second, (wider.0, taller.1)]
}

/// Where the ports, texts and headings of a body lie that is at least `least` (width, height) large, before it grows for a picture.
pub(super) fn look_at_least(shape: &Shape, article: Option<&str>, measure: &dyn Fn(&str, f32) -> f32, least: [f32; 2]) -> Look {
    let texts = Texts::new(shape, article, measure);
    let natural = uncrowded(&texts);
    texts.place(natural.width.max(least[0]), natural.height.max(least[1]))
}

/// Whether a text of a port at a free position covers another text or leaves the body.
fn crowded(shape: &Shape, look: &Look) -> bool {
    let free = shape.ports.iter().zip(&look.ports).filter(|(p, _)| p.at.is_some()).map(|(_, l)| &l.label);
    let header = std::iter::once(&look.name).chain(&look.article);
    let all: Vec<&Label> = header.chain(look.ports.iter().map(|p| &p.label)).chain(look.headings.iter().map(|h| &h.label)).collect();
    free.into_iter().any(|f| f.x < 0.0 || f.x + f.width > look.width || all.iter().any(|o| !std::ptr::eq(*o, f) && o.overlaps(f)))
}

/// The picture of `shape` with the article number `article` of one of its variants, or none. `measure` gives the width of a text of one
/// line at a font size.
pub fn look(shape: &Shape, article: Option<&str>, measure: &dyn Fn(&str, f32) -> f32) -> Look {
    let texts = Texts::new(shape, article, measure);
    with_room(&texts, uncrowded(&texts))
}

/// [`look`] before the body has grown for its picture.
#[cfg(test)]
pub fn look_before_room(shape: &Shape, article: Option<&str>, measure: &dyn Fn(&str, f32) -> f32) -> Look {
    uncrowded(&Texts::new(shape, article, measure))
}

/// The body as large as its ports and texts ask, grown while a text at a free position covers another.
fn uncrowded(texts: &Texts) -> Look {
    let shape = texts.shape;
    let (width, height) = texts.size();
    let plain = texts.place(width, height);
    if shape.ports.iter().all(|p| p.at.is_none()) || !crowded(shape, &plain) {
        return plain;
    }
    // two ports at the same free position stay on each other however large the body is: then the plain size is kept
    let grown = (1..=GROWTHS).map(|n| 1.25f32.powi(n as i32)).map(|f| texts.place((width * f).ceil(), (height * f).ceil()));
    grown.into_iter().find(|look| !crowded(shape, look)).unwrap_or(plain)
}
