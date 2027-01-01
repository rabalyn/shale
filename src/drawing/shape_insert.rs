//! A shape of a library put into a drawing (SHAPE-015, SHAPE-016): one group of ordinary elements, the body first, then its texts, then
//! one small ellipse per port, so that a port lies on top and an arrow binds to it. The labels are those of [`crate::shapes::label`]. The
//! result is a copy: nothing in the drawing asks the library again. The file is written by the drawing's own save. A step of the board
//! (SHAPE-099) is carried out here.

use super::board::write_label;
use super::*;
use crate::limits::MAX_DRAWING_ELEMENTS;
use crate::shapes::board::Link;
use crate::shapes::board_file::{Ask, BoardFile, Edit, Measure, PlacedShape, Refused, Step};
use crate::shapes::label::{DeviceLabel, Label, PortLabel, TextLabel};
use crate::shapes::update::Ink;
#[cfg(test)]
use crate::shapes::Origin;
use crate::shapes::Shape as LibraryShape;
use crate::shapes::{look, mark, tint, Body, Look, Side, Stroke as Drawn, MARK_REACH, NAME_SIZE, PORT_SIZE, SMALL_SIZE};

/// The set a shape comes from.
#[cfg(test)]
pub struct SetRef<'a> {
    pub origin: &'a Origin,
    pub version: &'a str,
}

/// A device that a step places, laid out and not yet put.
struct Laid<'a> {
    shape: &'a PlacedShape,
    picture: Look,
    corner: Pos2,
}

/// The elements the device of a shape takes when it looks like `picture`.
fn elements_of(shape: &LibraryShape, picture: &Look) -> usize {
    let strokes = picture.picture.map_or(0, |_| shape.picture.strokes.len()) + usize::from(mark(shape.way).is_some());
    1 + 1 + usize::from(picture.article.is_some()) + 2 * picture.ports.len() + 2 * picture.headings.len() + strokes
}

/// The side of a port's text that stays where it is when the text changes.
pub(super) fn align_of(side: Side) -> &'static str {
    match side {
        Side::Left => "left",
        Side::Right => "right",
        _ => "center",
    }
}

/// Only an `http` or `https` address becomes the link of the body.
fn device_page(url: Option<&str>) -> Option<&str> {
    url.filter(|u| u.starts_with("http://") || u.starts_with("https://"))
}

/// The width of a text of one line in the font `family`, at zoom 1.
pub(super) fn width_of(ctx: &egui::Context, family: u64, text: &str, size: f32) -> f32 {
    let font = font_id_for(family, size);
    ctx.fonts_mut(|f| f.layout_no_wrap(text.to_string(), font, Color32::WHITE)).size().x
}

/// How a new stroke of a picture looks, or of a mark, which is filled.
pub(super) fn ink_of(colour: &str, filled: bool) -> Ink {
    Ink { stroke: colour.into(), fill: if filled { colour.into() } else { "transparent".into() }, width: if filled { 1.0 } else { 2.0 }, style: "solid".into() }
}

pub(super) fn style_stroke(e: &mut Element, ink: &Ink) {
    e.stroke_color = ink.stroke.clone();
    e.background_color = ink.fill.clone();
    e.fill_style = "solid".into();
    e.stroke_width = f64::from(ink.width);
    e.stroke_style = ink.style.clone();
    e.roughness = 0.0;
    e.extra.insert("roundness".into(), Value::Null);
}

impl DrawingDoc {
    /// The width of a text of one line in the font new texts get, at zoom 1.
    pub(super) fn text_width(&self, ctx: &egui::Context, text: &str, size: f32) -> f32 {
        width_of(ctx, self.ed.style.font_family, text, size)
    }

    /// Puts `shape` into the drawing with its middle at `at`, as a step of its own.
    #[cfg(test)]
    pub fn insert_shape(&mut self, ctx: &egui::Context, shape: &LibraryShape, set: &SetRef, article: Option<&str>, at: Pos2) -> Result<(), Refused> {
        let shape = PlacedShape { shape: shape.clone(), origin: set.origin.clone(), version: set.version.to_string(), article: article.map(str::to_string), maker: None, maker_url: None, link: None, name: None };
        let page = crate::shapes::board::Handle::new(String::new());
        let step = Step { on: self.stamp(), edits: vec![Edit::Place { page, shape, at: crate::shapes::board_file::Point { x: at.x, y: at.y } }] };
        let (ctx, family) = (ctx.clone(), self.ed.style.font_family);
        self.apply_step(&step, &move |text: &str, size: f32| width_of(&ctx, family, text, size))
    }

    /// The devices of the step as they will lie, or why one of them cannot be put.
    fn lay_out<'a>(&self, edits: &'a [Edit], measure: &Measure) -> Result<Vec<Laid<'a>>, Refused> {
        let mut laid = Vec::with_capacity(edits.len());
        for edit in edits {
            let Edit::Place { page, shape, at } = edit else { continue };
            // the drawing is one page without a name
            if !page.raw().is_empty() {
                return Err(Refused::Gone);
            }
            let picture = look(&shape.drawn(), shape.article.as_deref(), measure);
            let corner = Pos2::new((at.x - picture.width / 2.0).round(), (at.y - picture.height / 2.0).round());
            laid.push(Laid { shape, picture, corner });
        }
        Ok(laid)
    }

    /// [`BoardFile::apply_step`] of a drawing: each device is one group, and the placed devices are selected.
    pub(super) fn carry_out(&mut self, step: &Step, measure: &Measure) -> Result<(), Refused> {
        if step.on != self.stamp() {
            return Err(Refused::Changed);
        }
        if let Some(why) = self.refuses(Ask::Devices) {
            return Err(why);
        }
        let laid = self.lay_out(&step.edits, measure)?;
        // an update reads the texts: what is being typed goes in first, and then the step was planned on something else
        if step.edits.iter().any(|edit| !matches!(edit, Edit::Place { .. })) && self.ed.editing_text.is_some() {
            self.put_typed_text_in_scene();
            self.drop_box();
            if step.on != self.stamp() {
                return Err(Refused::Changed);
            }
        }
        let updates = self.plan_updates(&step.edits, measure)?;
        // what only the panel sends (`shape_set`, tests only until it does): planned here, carried out below
        #[cfg(test)]
        let sets = self.plan_sets(&step.edits)?;
        let count: usize = laid.iter().map(|l| elements_of(&l.shape.shape, &l.picture)).sum();
        if self.scene.elements.len() + count + shape_update::adds(&updates) > MAX_DRAWING_ELEMENTS {
            return Err(Refused::Full);
        }
        let nothing = laid.is_empty() && updates.is_empty();
        #[cfg(test)]
        let nothing = nothing && sets.is_empty();
        if nothing {
            return Ok(());
        }
        // what was typed into an open box stays, as when the box is closed
        self.put_typed_text_in_scene();
        self.drop_box();
        self.snapshot();
        let moved = self.apply_updates(updates);
        let mut placed = Vec::with_capacity(count);
        for device in &laid {
            let group = new_id(&mut self.rng);
            let mut new = self.shape_elements(device.shape, &device.picture, device.corner);
            for e in &mut new {
                e.extra.insert("groupIds".into(), json!([group]));
            }
            placed.append(&mut new);
        }
        // an update leaves the selection as it is
        if !placed.is_empty() {
            self.ed.selection = placed.iter().map(|e| e.id.clone()).collect();
            self.entered = None;
            self.ed.tool = Tool::Select;
            self.scene.elements.append(&mut placed);
        }
        // the cables follow the dots that moved (SHAPE-116), before anything reads the drawing again
        if !moved.is_empty() {
            self.follow_cables(&moved);
        }
        #[cfg(test)]
        self.apply_sets(sets, measure);
        self.changed();
        Ok(())
    }

    fn shape_elements(&mut self, placed: &PlacedShape, picture: &Look, corner: Pos2) -> Vec<Element> {
        let shape = &placed.shape;
        let mut body = self.new_element("rectangle", corner);
        body.width = picture.width as f64;
        body.height = picture.height as f64;
        // opaque: a click inside selects the device (Excalidraw takes a click inside a transparent shape as beside it), and a cable
        // behind it does not shine through; the dark theme shows white as nearly black
        body.background_color = tint(shape.way).into();
        body.fill_style = "solid".into();
        body.extra.insert("roundness".into(), if picture.body == Body::Wallplate { json!({"type": 3}) } else { Value::Null });
        if let Some(url) = device_page(shape.url.as_deref()) {
            body.extra.insert("link".into(), json!(url));
        }
        let origin = placed.origin.word().to_string();
        let article = placed.article.clone().filter(|a| !a.is_empty());
        let (details, object) = Link::keys(placed.link.as_ref());
        write_label(&mut body, &Label::Device(DeviceLabel { device: shape.id.clone(), article, set: placed.version.clone(), origin: Some(origin), maker: placed.maker.clone(), maker_url: placed.maker_url.clone(), details, object }));
        let mut texts = vec![self.text_element(&picture.name, NAME_SIZE, "center", corner, TextLabel::Name)];
        if let Some(a) = &picture.article {
            texts.push(self.text_element(a, SMALL_SIZE, "center", corner, TextLabel::Article));
        }
        let mut dots = Vec::with_capacity(picture.ports.len());
        for (port, place) in shape.ports.iter().zip(&picture.ports) {
            texts.push(self.text_element(&place.label, SMALL_SIZE, align_of(place.side), corner, TextLabel::Port { port: port.id.clone(), slot: None }));
            let ink = self.ed.style.stroke.clone();
            let mut dot = self.dot_element(corner + Vec2::new(place.x - PORT_SIZE / 2.0, place.y - PORT_SIZE / 2.0), &ink);
            let kinds = std::iter::once(&port.kind).chain(&port.modes).cloned().collect();
            let label = (!port.label.is_empty()).then(|| port.label.clone());
            write_label(&mut dot, &Label::Port(PortLabel { port: port.id.clone(), label, kinds, dir: port.dir, cables: port.cables, protocol: port.protocol.clone(), slot: None, object: None }));
            dots.push(dot);
        }
        let mut lines = Vec::new();
        for heading in &picture.headings {
            let run = TextLabel::Run { port: heading.port.clone(), slot: None };
            texts.push(self.text_element(&heading.label, SMALL_SIZE, align_of(heading.side), corner, run.clone()));
            lines.push(self.run_line(corner, heading.line, run));
        }
        let ink = body.stroke_color.clone();
        let mut strokes = Vec::new();
        if let Some([x, y, width]) = picture.picture {
            let at = corner + Vec2::new(x, y);
            strokes.extend(shape.picture.strokes.iter().map(|s| self.stroke_element(s, at, width / 100.0, &ink, TextLabel::Picture)));
        }
        strokes.extend(mark(shape.way).map(|s| self.stroke_element(s, corner - Vec2::splat(MARK_REACH), 1.0, &ink, TextLabel::Mark)));
        std::iter::once(body).chain(texts).chain(lines).chain(dots).chain(strokes).collect()
    }

    /// The dot of a port, one unit of the shape for each point; the caller sets another size.
    pub(super) fn dot_element(&mut self, at: Pos2, ink: &str) -> Element {
        let mut dot = self.new_element("ellipse", at);
        (dot.width, dot.height) = (PORT_SIZE as f64, PORT_SIZE as f64);
        dot.stroke_color = ink.into();
        dot.background_color = ink.into();
        dot.fill_style = "solid".into();
        dot.stroke_width = 1.0;
        dot.stroke_style = "solid".into();
        dot
    }

    /// One stroke of a picture or a mark as an ordinary element, its box starting at `at` and `k` times its size. A mark is filled.
    fn stroke_element(&mut self, stroke: &Drawn, at: Pos2, k: f32, ink: &str, part: TextLabel) -> Element {
        let place = |x: f32, y: f32| at + Vec2::new(x, y) * k;
        let mut e = match *stroke {
            Drawn::Rect(x, y, w, h) | Drawn::Ellipse(x, y, w, h) => {
                let kind = if matches!(stroke, Drawn::Rect(..)) { "rectangle" } else { "ellipse" };
                let mut e = self.new_element(kind, place(x, y));
                (e.width, e.height) = (f64::from(w * k), f64::from(h * k));
                e
            }
            Drawn::Line(points) | Drawn::Polygon(points) => {
                let mut abs: Vec<Pos2> = points.iter().map(|&[x, y]| place(x, y)).collect();
                if matches!(stroke, Drawn::Polygon(_)) {
                    abs.extend(abs.first().copied());
                }
                let mut e = self.new_element("line", at);
                set_abs_points(&mut e, &abs);
                e
            }
        };
        style_stroke(&mut e, &ink_of(ink, part == TextLabel::Mark));
        write_label(&mut e, &Label::Text(part));
        e
    }

    /// The thin line between a run's heading and its numbers (SHAPE-102): a part of the device that binds to nothing.
    pub(super) fn run_line(&mut self, corner: Pos2, [from, to]: [[f32; 2]; 2], part: TextLabel) -> Element {
        let mut e = self.new_element("line", corner + Vec2::new(from[0], from[1]));
        e.points = vec![[0.0, 0.0], [(to[0] - from[0]) as f64, (to[1] - from[1]) as f64]];
        e.width = (to[0] - from[0]) as f64;
        e.stroke_color = self.ed.style.text_color.clone();
        e.stroke_width = 1.0;
        e.stroke_style = "solid".into();
        e.roughness = 0.0;
        e.extra.insert("roundness".into(), Value::Null);
        write_label(&mut e, &Label::Text(part));
        e
    }

    pub(super) fn text_element(&mut self, label: &crate::shapes::Label, size: f32, align: &str, corner: Pos2, part: TextLabel) -> Element {
        let mut e = self.new_element("text", corner + Vec2::new(label.x, label.y));
        e.width = label.width as f64;
        e.height = label.height as f64;
        e.text = Some(label.text.clone());
        e.font_size = Some(size as f64);
        e.extra.insert("originalText".into(), json!(label.text));
        e.extra.insert("textAlign".into(), json!(align));
        write_label(&mut e, &Label::Text(part));
        e
    }
}
