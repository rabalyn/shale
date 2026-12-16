//! A page of a diagram as SVG text (EXT-392): the one translator from a display list to a picture that the exports can carry (the PDF and the other exports through their SVG or picture
//! path, the site as an SVG file), made from the **display list itself** (the egui `Shape` of the painter holds meshes that no exporter takes). It is pure: no add-on, session, vault or global, only
//! the validated page, its index, the look (`Look::paper` for print) and what became of the pictures.
//!
//! What it writes, in the order of the painter: a ground under the whole frame and the ground of the page with its thin edge; then every item of a layer the page shows, in the order of the list,
//! in a group turned about the centre of its bounds by its rotation: the paths (the inside by the nonzero rule, a gradient as a `linearGradient` or `radialGradient` across the bounds of the item,
//! the line with its width and its dash pattern, the opacity of the item multiplied into every colour), the heads of an edge (the geometry of the painter's own heads, with a hollow head cutting
//! the line back), the picture as a `data:` address of its **checked** bytes, a placeholder or a picture that is not there as the dashed box the painter shows, and the texts (`svg_text`). **A link
//! is kept only when the caller says so and only as a plain `http` or `https` address** ([`plain_web_link`]); nothing else is a link, there is no script and no external reference, and every text
//! and attribute that came from the add-on is escaped, every number finite. The bytes of the text are counted while it is written: over the limit is [`TooBig`], and nothing is returned.
//! The same page gives the same text, every time: ids count, nothing reads the time or a random number.

use super::colors::{faded, resolve, Dir, Look, Resolved};
use super::heads::{self, Flat};
use super::index::{rect_of, PageIndex};
use super::paint::{hidden_ids, is_boxed, stroke_spec};
use super::path::{flatten, Spin};
use super::stroke::StrokeSpec;
use super::svg_text::{text_box, MAX_TEXT_CHARS};
use crate::diagram_canvas::View;
use eframe::egui::epaint::ColorMode;
use eframe::egui::{Color32, Pos2, Rect, Shape, Vec2};
use shale_source_protocol as proto;
use std::collections::HashSet;
use std::fmt::{Arguments, Write as _};
use std::sync::Arc;

/// The most bytes of an SVG that is made unless the caller says another number.
pub const DEFAULT_MAX_BYTES: usize = 32 << 20;

/// The end of the text.
const TAIL: &str = "</svg>\n";

/// The margin round the page, in page units.
const FRAME_MARGIN: f32 = 8.0;

/// The largest side of the picture, in page units: a page is hostile input too.
const MAX_SIDE: f32 = 200_000.0;

/// The longest link that is kept.
const MAX_LINK_CHARS: usize = 2048;

/// The text would be larger than the limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooBig;

/// What the translator is told besides the page.
pub struct SvgOptions<'a> {
    /// `Look::paper()` for print and export.
    pub look: Look,
    /// The checked bytes of the file of a picture; none: it is painted as the dashed box of a picture that is not there.
    pub pictures: &'a dyn Fn(&proto::Picture) -> Option<Arc<Vec<u8>>>,
    /// Keep the links of items (a site does; a PDF does not).
    pub links: bool,
    /// The most bytes of the SVG.
    pub max_bytes: usize,
}

/// A page as SVG.
#[derive(Debug)]
pub struct Svg {
    pub text: String,
    /// The size of the picture in page units (a point at zoom 1).
    pub width: f32,
    pub height: f32,
}

/// The text being written, with the bytes counted.
pub(super) struct Out {
    defs: String,
    body: String,
    max: usize,
    ids: usize,
}

impl Out {
    fn new(max: usize) -> Out {
        Out { defs: String::new(), body: String::new(), max, ids: 0 }
    }

    fn check(&self) -> Result<(), TooBig> {
        if self.defs.len() + self.body.len() > self.max {
            Err(TooBig)
        } else {
            Ok(())
        }
    }

    /// Writes into the body of the picture, and counts.
    pub(super) fn put(&mut self, args: Arguments) -> Result<(), TooBig> {
        let _ = self.body.write_fmt(args);
        self.check()
    }

    /// Writes into the definitions (the gradients).
    fn define(&mut self, args: Arguments) -> Result<(), TooBig> {
        let _ = self.defs.write_fmt(args);
        self.check()
    }

    /// Whether `extra` more bytes would still fit (said before a picture's bytes are made into text).
    fn room(&self, extra: usize) -> Result<(), TooBig> {
        if (self.defs.len() + self.body.len()).saturating_add(extra) > self.max {
            Err(TooBig)
        } else {
            Ok(())
        }
    }

    fn id(&mut self) -> usize {
        self.ids += 1;
        self.ids
    }
}

/// A number as text: finite (anything else is 0), at most three decimals, no `-0`.
pub(super) fn num(v: f64) -> String {
    if !v.is_finite() {
        return "0".to_string();
    }
    let mut s = format!("{v:.3}");
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    if s == "-0" {
        "0".to_string()
    } else {
        s
    }
}

fn numf(v: f32) -> String {
    num(f64::from(v))
}

/// `s` as the content of an XML text or attribute: the five characters escaped, and what XML 1.0 does not allow left out.
pub(super) fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if c.is_control() || c == '\u{fffe}' || c == '\u{ffff}' => {}
            c => out.push(c),
        }
    }
    out
}

/// `#rrggbb` and the opacity of a colour.
fn hex_alpha(c: Color32) -> (String, f32) {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    (format!("#{r:02x}{g:02x}{b:02x}"), f32::from(a) / 255.0)
}

/// The attributes `name="…"` and `name-opacity="…"` of a colour; a clear colour is `none`. Starts with a space.
pub(super) fn color_attrs(name: &str, c: Color32) -> String {
    let (hex, alpha) = hex_alpha(c);
    if c.a() == 0 {
        format!(" {name}=\"none\"")
    } else if c.a() == 255 {
        format!(" {name}=\"{hex}\"")
    } else {
        format!(" {name}=\"{hex}\" {name}-opacity=\"{}\"", numf(alpha))
    }
}

/// A link that an export may keep: plain `http` or `https`, with a host and no credentials, at most 2,048 characters, with no space, control character, quote, angle bracket or backslash.
pub fn plain_web_link(link: &str) -> Option<String> {
    let t = link.trim();
    if t.is_empty() || t.chars().count() > MAX_LINK_CHARS || t.chars().any(|c| c.is_control() || c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '\\' | '`')) {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    let rest = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next()?;
    (!host.is_empty() && !host.contains('@')).then(|| t.to_string())
}

/// What every item needs.
struct Env<'a> {
    look: Look,
    pictures: &'a dyn Fn(&proto::Picture) -> Option<Arc<Vec<u8>>>,
    links: bool,
    detail: usize,
}

/// The page as an SVG picture, or [`TooBig`] when it would be larger than `opts.max_bytes` (or has no usable size).
pub fn page_svg(page: &proto::DisplayPage, index: &PageIndex, opts: &SvgOptions) -> Result<Svg, TooBig> {
    let frame = index.bounds().expand(FRAME_MARGIN);
    let (w, h) = (frame.width(), frame.height());
    if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0 && w <= MAX_SIDE && h <= MAX_SIDE) {
        return Err(TooBig);
    }
    let env = Env { look: opts.look, pictures: opts.pictures, links: opts.links, detail: index.detail() };
    let mut out = Out::new(opts.max_bytes);
    out.put(format_args!("<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"{}/>", numf(frame.min.x), numf(frame.min.y), numf(w), numf(h), color_attrs("fill", env.look.page)))?;
    ground(&mut out, page, &env.look)?;
    let hidden = hidden_ids(page, &HashSet::new());
    let mut left = MAX_TEXT_CHARS;
    for item in &page.items {
        if !hidden.contains(item.layer.as_str()) && item.opacity.is_finite() && item.opacity > 0.0 {
            item_svg(&mut out, item, &env, &mut left)?;
        }
    }
    let head = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"{} {} {} {}\">", numf(w), numf(h), numf(frame.min.x), numf(frame.min.y), numf(w), numf(h));
    let defs = if out.defs.is_empty() { String::new() } else { format!("<defs>{}</defs>", out.defs) };
    if head.len() + defs.len() + out.body.len() + TAIL.len() > opts.max_bytes {
        return Err(TooBig);
    }
    Ok(Svg { text: format!("{head}{defs}{}{TAIL}", out.body), width: w, height: h })
}

/// The page itself: its background and a thin edge.
fn ground(out: &mut Out, page: &proto::DisplayPage, look: &Look) -> Result<(), TooBig> {
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(page.size[0] as f32, page.size[1] as f32));
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return Ok(());
    }
    let paint = page.background.as_ref().map_or(Resolved::Solid(look.page), |p| resolve(p, look, 1.0, true));
    let fill = paint_attr(out, "fill", &paint, rect)?;
    let edge = color_attrs("stroke", look.line.gamma_multiply(0.35));
    out.put(format_args!("<rect x=\"0\" y=\"0\" width=\"{}\" height=\"{}\"{fill}{edge} stroke-width=\"1\"/>", numf(rect.width()), numf(rect.height())))
}

/// The paint as attributes; a gradient is defined and referred to.
fn paint_attr(out: &mut Out, name: &str, paint: &Resolved, b: Rect) -> Result<String, TooBig> {
    match *paint {
        Resolved::Solid(c) => Ok(color_attrs(name, c)),
        Resolved::Linear { from, to, dir } => {
            let along = if matches!(dir, Dir::Down | Dir::Up) { b.height() } else { b.width() };
            if along <= 1e-3 {
                return Ok(color_attrs(name, from));
            }
            let (x1, y1, x2, y2) = match dir {
                Dir::Down => (b.min.x, b.min.y, b.min.x, b.max.y),
                Dir::Up => (b.min.x, b.max.y, b.min.x, b.min.y),
                Dir::Right => (b.min.x, b.min.y, b.max.x, b.min.y),
                Dir::Left => (b.max.x, b.min.y, b.min.x, b.min.y),
            };
            let id = out.id();
            out.define(format_args!("<linearGradient id=\"g{id}\" gradientUnits=\"userSpaceOnUse\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\">{}</linearGradient>", numf(x1), numf(y1), numf(x2), numf(y2), stops(from, to)))?;
            Ok(format!(" {name}=\"url(#g{id})\""))
        }
        Resolved::Radial { from, to } => {
            let (hw, hh) = (b.width() / 2.0, b.height() / 2.0);
            if hw <= 1e-3 || hh <= 1e-3 {
                return Ok(color_attrs(name, from));
            }
            let id = out.id();
            let c = b.center();
            out.define(format_args!(
                "<radialGradient id=\"g{id}\" gradientUnits=\"userSpaceOnUse\" cx=\"0\" cy=\"0\" r=\"1\" gradientTransform=\"translate({} {}) scale({} {})\">{}</radialGradient>",
                numf(c.x),
                numf(c.y),
                numf(hw),
                numf(hh),
                stops(from, to)
            ))?;
            Ok(format!(" {name}=\"url(#g{id})\""))
        }
    }
}

fn stops(from: Color32, to: Color32) -> String {
    let stop = |offset: u8, c: Color32| {
        let (hex, alpha) = hex_alpha(c);
        format!("<stop offset=\"{offset}\" stop-color=\"{hex}\" stop-opacity=\"{}\"/>", numf(alpha))
    };
    format!("{}{}", stop(0, from), stop(1, to))
}

/// One item: in a group turned about the centre of its bounds, inside a link when the caller keeps links and the item has a plain web one.
fn item_svg(out: &mut Out, item: &proto::DisplayItem, env: &Env, left: &mut usize) -> Result<(), TooBig> {
    let bounds = rect_of(item.bounds);
    let link = if env.links { item.link.as_deref().and_then(plain_web_link) } else { None };
    if let Some(link) = &link {
        out.put(format_args!("<a href=\"{}\">", esc(link)))?;
    }
    let degrees = item.rotation % 360.0;
    let turned = degrees != 0.0 && degrees.is_finite();
    if turned {
        let c = bounds.center();
        out.put(format_args!("<g transform=\"rotate({} {} {})\">", num(degrees), numf(c.x), numf(c.y)))?;
    }
    if is_boxed(item) {
        dashed_box(out, bounds, faded(env.look.line, item.opacity), false)?;
    } else {
        paths(out, item, bounds, env)?;
        picture(out, item, bounds, env)?;
    }
    for tb in &item.texts {
        text_box(out, tb, (&env.look, item.opacity), left)?;
    }
    if turned {
        out.put(format_args!("</g>"))?;
    }
    if link.is_some() {
        out.put(format_args!("</a>"))?;
    }
    Ok(())
}

/// The dashed box of a placeholder (and of a picture that failed, with its two diagonals).
fn dashed_box(out: &mut Out, r: Rect, colour: Color32, crossed: bool) -> Result<(), TooBig> {
    let line = color_attrs("stroke", colour);
    out.put(format_args!("<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"none\"{line} stroke-width=\"1\" stroke-dasharray=\"4 3\"/>", numf(r.min.x), numf(r.min.y), numf(r.width()), numf(r.height())))?;
    if crossed {
        out.put(format_args!("<path d=\"M {} {} L {} {} M {} {} L {} {}\" fill=\"none\"{line} stroke-width=\"1\"/>", numf(r.min.x), numf(r.min.y), numf(r.max.x), numf(r.max.y), numf(r.max.x), numf(r.min.y), numf(r.min.x), numf(r.max.y)))?;
    }
    Ok(())
}

/// The commands of a path as the data of an SVG path (which reads `M`, `L`, `Q`, `C` and `Z` as the display list does).
fn path_data(cmds: &[proto::PathCmd]) -> String {
    let mut d = String::with_capacity(cmds.len() * 24);
    for c in cmds {
        let _ = match *c {
            proto::PathCmd::Move(x, y) => write!(d, "M{} {}", num(x), num(y)),
            proto::PathCmd::Line(x, y) => write!(d, "L{} {}", num(x), num(y)),
            proto::PathCmd::Quad(a, b, x, y) => write!(d, "Q{} {} {} {}", num(a), num(b), num(x), num(y)),
            proto::PathCmd::Cubic(a, b, c2, d2, x, y) => write!(d, "C{} {} {} {} {} {}", num(a), num(b), num(c2), num(d2), num(x), num(y)),
            proto::PathCmd::Close => write!(d, "Z"),
        };
    }
    d
}

/// The attributes of a line: its colour, width and dash pattern.
fn line_attrs(spec: &StrokeSpec) -> String {
    let mut s = format!("{} stroke-width=\"{}\"", color_attrs("stroke", spec.color), numf(spec.width_px));
    if !spec.dash_px.is_empty() {
        let dashes: Vec<String> = spec.dash_px.iter().map(|d| numf(*d)).collect();
        s.push_str(&format!(" stroke-dasharray=\"{}\"", dashes.join(" ")));
    }
    s
}

/// The paths of an item in order (the inside of a path, then its line), and the heads of an edge after them.
fn paths(out: &mut Out, item: &proto::DisplayItem, bounds: Rect, env: &Env) -> Result<(), TooBig> {
    let specs: Vec<Option<StrokeSpec>> = item.paths.iter().map(|p| p.stroke.as_ref().and_then(|s| stroke_spec(s, &env.look, item.opacity, 1.0))).collect();
    let edge = item.edge.as_ref().filter(|e| e.start_head.is_some() || e.end_head.is_some());
    let flats: Vec<Flat> = match edge {
        Some(_) => item.paths.iter().zip(&specs).map(|(p, s)| Flat { parts: flatten(&p.cmds, 1.0, env.detail), spec: s.clone(), width: p.stroke.as_ref().map_or(0.0, |s| s.width as f32) }).collect(),
        None => Vec::new(),
    };
    let placed = edge.map(|e| heads::plan(e, &flats));
    for (n, path) in item.paths.iter().enumerate() {
        if path.cmds.is_empty() {
            continue;
        }
        if let Some(fill) = &path.fill {
            let paint = resolve(fill, &env.look, item.opacity, false);
            if !paint.is_clear() {
                let attrs = paint_attr(out, "fill", &paint, bounds)?;
                out.put(format_args!("<path d=\"{}\"{attrs} stroke=\"none\"/>", path_data(&path.cmds)))?;
            }
        }
        let Some(spec) = &specs[n] else { continue };
        let line = line_attrs(spec);
        let cut = placed.as_ref().and_then(|h| flats.get(n).map(|f| (0..f.parts.len()).any(|k| h.cuts(n, k) != (0.0, 0.0)))).unwrap_or(false);
        if cut {
            // a hollow head would show the line through it: the line stops where the head starts
            for (k, part) in flats[n].parts.iter().enumerate() {
                let (cs, ce) = placed.as_ref().map_or((0.0, 0.0), |h| h.cuts(n, k));
                let pts = if cs > 0.0 || ce > 0.0 { heads::trim(&part.pts, cs, ce) } else { part.pts.clone() };
                if pts.len() >= 2 {
                    let d: Vec<String> = pts.iter().map(|p| format!("{} {}", numf(p.x), numf(p.y))).collect();
                    out.put(format_args!("<path d=\"M{}\" fill=\"none\"{line}/>", d.join(" L")))?;
                }
            }
        } else {
            out.put(format_args!("<path d=\"{}\" fill=\"none\"{line}/>", path_data(&path.cmds)))?;
        }
    }
    if let Some(placed) = placed {
        let mut shapes = Vec::new();
        placed.paint(&flats, Spin::none(), &View { origin: Pos2::ZERO, offset: Vec2::ZERO, zoom: 1.0 }, &mut shapes);
        for shape in &shapes {
            shape_svg(out, shape)?;
        }
    }
    Ok(())
}

/// A shape of a head (a polygon or a line through points, a segment, a circle) as SVG.
fn shape_svg(out: &mut Out, shape: &Shape) -> Result<(), TooBig> {
    let line = |width: f32, colour: Color32| if width > 0.0 && colour.a() > 0 { format!("{} stroke-width=\"{}\"", color_attrs("stroke", colour), numf(width)) } else { " stroke=\"none\"".to_string() };
    match shape {
        Shape::Path(p) => {
            let points: Vec<String> = p.points.iter().map(|q| format!("{},{}", numf(q.x), numf(q.y))).collect();
            let stroke = match &p.stroke.color {
                ColorMode::Solid(c) => line(p.stroke.width, *c),
                ColorMode::UV(_) => " stroke=\"none\"".to_string(),
            };
            let tag = if p.closed { "polygon" } else { "polyline" };
            out.put(format_args!("<{tag} points=\"{}\"{}{stroke}/>", points.join(" "), color_attrs("fill", p.fill)))
        }
        Shape::LineSegment { points, stroke } => out.put(format_args!("<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"{}/>", numf(points[0].x), numf(points[0].y), numf(points[1].x), numf(points[1].y), line(stroke.width, stroke.color))),
        Shape::Circle(c) => out.put(format_args!("<circle cx=\"{}\" cy=\"{}\" r=\"{}\"{}{}/>", numf(c.center.x), numf(c.center.y), numf(c.radius), color_attrs("fill", c.fill), line(c.stroke.width, c.stroke.color))),
        Shape::Vec(shapes) => {
            for s in shapes {
                shape_svg(out, s)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// The media type of a picture file, for its `data:` address; a kind this version does not know is no picture.
fn mime(media: &proto::PictureMedia) -> Option<&'static str> {
    match media {
        proto::PictureMedia::Png => Some("image/png"),
        proto::PictureMedia::Jpeg => Some("image/jpeg"),
        proto::PictureMedia::Svg => Some("image/svg+xml"),
        proto::PictureMedia::Webp => Some("image/webp"),
        proto::PictureMedia::Gif => Some("image/gif"),
        proto::PictureMedia::Other(_) => None,
    }
}

/// The picture of an item: its checked bytes as a `data:` address stretched into its rectangle, or the dashed box with its two diagonals when there are none.
fn picture(out: &mut Out, item: &proto::DisplayItem, bounds: Rect, env: &Env) -> Result<(), TooBig> {
    let Some(pic) = &item.picture else { return Ok(()) };
    let r = pic.rect.map_or(bounds, rect_of);
    let Some((bytes, mime)) = (env.pictures)(pic).and_then(|b| mime(&pic.media).map(|m| (b, m))) else {
        return dashed_box(out, r, faded(env.look.line, item.opacity), true);
    };
    out.room(bytes.len() / 3 * 4 + 256)?;
    let opacity = if item.opacity < 1.0 { format!(" opacity=\"{}\"", num(item.opacity.max(0.0))) } else { String::new() };
    out.put(format_args!(
        "<image x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" preserveAspectRatio=\"none\"{opacity} href=\"data:{mime};base64,{}\"/>",
        numf(r.min.x),
        numf(r.min.y),
        numf(r.width()),
        numf(r.height()),
        crate::encoding::base64_encode(&bytes)
    ))
}
